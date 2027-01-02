use super::super::desktop_field::{clusters, drawn, laid_rows, laid_spot, words};
use super::*;
use loom_render::{
    page_text::{
        field::TextEdit,
        field_display::{FieldGeometry, FieldSpot},
        input_keys::System,
        keyboard,
        typing::Typing,
        typing::{Caret, Rows, Segmented, Typed},
    },
    runtime::{InstanceId, Page, PageEvent, PageSurface, Point, Size, SlotId, StateInput},
};

pub(super) const RULES: Segmented = Segmented { clusters, words };
pub(super) const LEFT: u16 = 123;
const RIGHT: u16 = 124;
const PAGE_UP: u16 = 116;
const PAGE_DOWN: u16 = 121;
pub(super) const HOME: u16 = 115;
pub(super) const END: u16 = 119;
pub(super) const BACKSPACE: u16 = 51;

fn compiled(source: &str) -> Vec<u8> {
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

pub(super) fn key(code: u16, flags: u32) -> Typed<'static> {
    Typed::Key {
        code,
        letter: None,
        flags,
    }
}

pub(super) struct Seat {
    pub(super) page: Page<'static>,
    native: NativePage,
    pub(super) measure: DesktopMeasurer,
    capture: Capture,
    pub(super) surface: PageSurface,
    identity: Option<InstanceId>,
    system: System,
}

impl Seat {
    pub(super) fn open(kind: &str, modifiers: &str, width: f64, text: &str, right_to_left: bool) -> Self {
        Self::open_on(System::Linux, kind, modifiers, width, text, right_to_left)
    }

    fn open_on(
        system: System,
        kind: &str,
        modifiers: &str,
        width: f64,
        text: &str,
        right_to_left: bool,
    ) -> Self {
        let source = format!("state note = \"\"\nVStack {{ {kind}(\"Note\", text: $note){modifiers}.id(\"note\").frame(width: {width}) }}");
        Self::page_on(system, &source, [width + 40., 240.], text, right_to_left)
    }

    pub(super) fn from_source(source: &str, size: [f64; 2], text: &str, right_to_left: bool) -> Self {
        Self::page_on(System::Linux, source, size, text, right_to_left)
    }

    fn page_on(system: System, source: &str, size: [f64; 2], text: &str, right_to_left: bool) -> Self {
        let mut capture = Capture::open(size[0] as f32, size[1] as f32, 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let surface = PageSurface {
            viewport: Size {
                width: size[0],
                height: size[1],
            },
            right_to_left,
            now: 1.,
            ..Default::default()
        };
        let mut page = Page::open_bytes(
            compiled(source).leak(),
            Trust::App,
            &[],
            &[],
            surface,
            &mut measure,
        )
        .unwrap();
        let mut native = NativePage::default();
        let snapshot = page
            .step(
                &[PageEvent::Set(SlotId(0), StateInput::Text(text))],
                &[],
                surface,
                &mut measure,
            )
            .unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture
            .render(scene.revision(), Input::Runtime(scene.frame()))
            .unwrap();
        let mut seat = Self {
            page,
            native,
            measure,
            capture,
            surface,
            identity: None,
            system,
        };
        seat.send(Typed::Focus(Some(0), None));
        seat.identity = seat.page.focused_identity();
        // A search field slides its icon aside when it gets the focus.
        seat.surface.now += 1.;
        seat.frame();
        seat
    }

    pub(super) fn frame(&mut self) {
        self.surface.now += 0.1;
        self.page
            .step(&[], &[], self.surface, &mut self.measure)
            .unwrap();
        self.page.ensure_field_labels().unwrap();
        let scene = self
            .native
            .proof_scene(&self.page.snapshot().unwrap())
            .unwrap();
        self.capture
            .render(scene.revision(), Input::Runtime(scene.frame()))
            .unwrap();
    }

    pub(super) fn rows(&self) -> Rows {
        laid_rows(self.page.snapshot().unwrap().layout)
    }

    pub(super) fn send(&mut self, input: Typed<'_>) {
        let rows = self.rows();
        self.page
            .type_into(
                input,
                &RULES,
                &rows,
                self.system,
                self.surface,
                &mut self.measure,
            )
            .unwrap();
        self.frame();
    }

    pub(super) fn press(&mut self, code: u16) {
        self.send(key(code, 0));
    }

    pub(super) fn type_text(&mut self, text: &str) {
        let mut at = 0;
        for end in clusters(text) {
            self.send(Typed::Text(&text[at..end]));
            at = end;
        }
    }

    pub(super) fn edit(&self) -> &TextEdit {
        self.page.field_edit().unwrap()
    }

    pub(super) fn at(&self) -> usize {
        self.edit().caret()
    }

    pub(super) fn selection(&self) -> std::ops::Range<usize> {
        self.edit().selection()
    }

    pub(super) fn place(&mut self, index: usize) {
        self.send(Typed::Place {
            caret: Caret {
                index,
                upstream: false,
            },
            extends: false,
        });
    }

    pub(super) fn frame_of_field(&self) -> loom_render::Frame {
        let snapshot = self.page.snapshot().unwrap();
        let identity = self.identity.unwrap();
        let instance = snapshot
            .session
            .instances()
            .iter()
            .position(|found| found.identity == identity)
            .unwrap();
        snapshot
            .display
            .layers
            .iter()
            .find(|layer| layer.instance == instance as u32)
            .unwrap()
            .frame
    }

    /// The caret from the left and top edges of the field, as it is drawn.
    fn spot_of(&self, edit: &TextEdit) -> [f64; 2] {
        let frame = self.frame_of_field();
        let layout = self.page.snapshot().unwrap().layout;
        let caret = drawn(layout, edit, |field| field.caret(edit.caret(), None)).unwrap();
        [caret.x - frame.x, caret.y - frame.y]
    }

    fn caret(&self) -> [f64; 2] {
        self.spot_of(self.edit())
    }

    pub(super) fn x(&self, index: usize) -> f64 {
        let mut edit = TextEdit::new(self.edit().text(), 0, self.edit().multiline);
        edit.select(index, index);
        self.spot_of(&edit)[0]
    }

    /// The left and right edges of the text area, from the left edge of the field.
    fn area(&self) -> [f64; 2] {
        let (rows, frame) = (self.rows(), self.frame_of_field());
        [
            rows.area.x - frame.x,
            rows.area.x + rows.area.width - frame.x,
        ]
    }

    /// What is highlighted for these units, from the left edge of the field.
    pub(super) fn rects(&self, units: std::ops::Range<usize>) -> Vec<loom_render::Frame> {
        let (frame, layout) = (self.frame_of_field(), self.page.snapshot().unwrap().layout);
        let mut found = Vec::new();
        drawn(layout, self.edit(), |field| {
            field.rects(units, |rect| {
                found.push(loom_render::Frame {
                    x: rect.x - frame.x,
                    y: rect.y - frame.y,
                    ..rect
                })
            })
        })
        .unwrap();
        found
    }

    /// The left and right ends of the drawn text.
    fn text_ends(&self) -> [f64; 2] {
        let rects = self.rects(0..self.edit().length());
        let left = rects.iter().map(|rect| rect.x).fold(f64::MAX, f64::min);
        let right = rects
            .iter()
            .map(|rect| rect.x + rect.width)
            .fold(f64::MIN, f64::max);
        [left, right]
    }

    fn pointer(&mut self, x: f64, dragging: bool) {
        let (rows, frame) = (self.rows(), self.frame_of_field());
        let y = rows.rows[0].y + rows.rows[0].height / 2.;
        let hit = laid_spot(
            self.page.snapshot().unwrap().layout,
            Point { x: x + frame.x, y },
            false,
        )
        .unwrap();
        self.send(Typed::hit(hit, 1, dragging));
    }

    /// The same field edited over the rows it has now, with no new frame between the keys.
    fn walker(&self, text: &str, lines: bool) -> Walker<'_> {
        let identity = self.identity.unwrap();
        Walker {
            field: Typing::new(identity, text, lines, 0, System::Linux),
            rows: self.rows(),
            seat: self,
        }
    }
}

fn line_of(rows: &Rows, caret: Caret) -> usize {
    let found = if caret.upstream {
        rows.rows
            .iter()
            .position(|row| row.units.end >= caret.index)
    } else {
        rows.rows
            .iter()
            .rposition(|row| row.units.start <= caret.index)
    };
    found.unwrap_or(rows.rows.len().saturating_sub(1))
}

fn place_in(rows: &Rows, caret: Caret) -> [f64; 2] {
    let row = &rows.rows[line_of(rows, caret)];
    [
        row.places.place(caret.index).map_or(0., |place| place.x),
        row.y,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    offset: usize,
    x: i64,
    y: i64,
}

impl Seen {
    fn is_spot_of(self, other: Self) -> bool {
        self.y == other.y && (self.x - other.x).abs() <= 1
    }
}

struct Walker<'a> {
    field: Typing,
    rows: Rows,
    seat: &'a Seat,
}

impl Walker<'_> {
    fn apply(&mut self, input: Typed<'_>) {
        self.field
            .apply(&RULES, &self.rows, System::Linux, input)
            .unwrap();
    }

    fn stand(&mut self, index: usize) {
        self.apply(Typed::Place {
            caret: Caret {
                index,
                upstream: false,
            },
            extends: false,
        });
    }

    fn drawn(&self) -> [f64; 2] {
        self.seat.spot_of(&self.field.editor.edit)
    }

    fn seen(&self) -> Seen {
        let [x, y] = self.drawn();
        Seen {
            offset: self.field.editor.edit.caret(),
            x: (x * 2.).round() as i64,
            y: y.round() as i64,
        }
    }

    fn walk(&mut self, code: u16) -> Vec<Seen> {
        let limit = clusters(self.field.editor.edit.text()).len() + 2;
        let mut found = vec![self.seen()];
        while found.len() <= limit {
            self.apply(key(code, 0));
            let next = self.seen();
            if found.last() == Some(&next) {
                break;
            }
            found.push(next);
        }
        found
    }

    fn faults(&mut self, from_every_place: bool, plain: bool) -> Option<String> {
        let text = self.field.editor.edit.text().to_owned();
        let letters = clusters(&text).len();
        let mut offsets = vec![0];
        let mut at = 0;
        for end in clusters(&text) {
            offsets.push(offsets.last().unwrap() + text[at..end].encode_utf16().count());
            at = end;
        }
        let length = *offsets.last().unwrap();
        self.stand(0);
        self.walk(LEFT);
        let right = self.walk(RIGHT);
        let left = self.walk(LEFT);
        if right.len() > letters + 1 {
            return Some(format!(
                "right does not end: {:?}",
                &right[..right.len().min(12)]
            ));
        }
        if !left.iter().eq(right.iter().rev()) {
            return Some(format!("left is not right backwards: {right:?} / {left:?}"));
        }
        if right
            .iter()
            .map(|seen| seen.offset)
            .collect::<std::collections::HashSet<_>>()
            .len()
            != right.len()
        {
            return Some(format!("a place twice: {right:?}"));
        }
        for pair in right.windows(2) {
            if pair[0].y == pair[1].y && pair[1].x < pair[0].x {
                return Some(format!("right goes left: {:?} {:?}", pair[0], pair[1]));
            }
        }
        let mut lines: Vec<i64> = right.iter().map(|seen| seen.y).collect();
        lines.dedup();
        if lines.iter().collect::<std::collections::HashSet<_>>().len() != lines.len() {
            return Some(format!("a line is left and entered again: {right:?}"));
        }
        let (first, last) = (right[0], right[right.len() - 1]);
        for &offset in &offsets {
            self.stand(offset);
            let spot = self.seen();
            let byte = text.char_indices().scan(0, |units, (byte, letter)| {
                let start = *units;
                *units += letter.len_utf16();
                Some((start, byte, letter))
            });
            let before_a_mark = byte
                .filter(|found| found.0 == offset)
                .any(|found| matches!(found.2, '\u{200C}' | '\u{200E}' | '\u{200F}'));
            if !before_a_mark && !right.iter().any(|seen| seen.is_spot_of(spot)) {
                return Some(format!("{spot:?} is passed by: {right:?}"));
            }
            if !from_every_place {
                continue;
            }
            for (code, end) in [(RIGHT, last), (LEFT, first)] {
                self.stand(offset);
                let walked = self.walk(code);
                if !walked[walked.len() - 1].is_spot_of(end) {
                    return Some(format!(
                        "{code} from {offset} ends at {:?}, not {end:?}",
                        walked[walked.len() - 1]
                    ));
                }
            }
        }
        let rtl =
            |line: &str| unicode_bidi::get_base_direction(line) == unicode_bidi::Direction::Rtl;
        let starts_right = rtl(&text);
        let one_direction = text
            .split(['\n', '\r', '\u{2028}', '\u{2029}', '\u{85}'])
            .filter(|line| !line.is_empty())
            .all(|line| rtl(line) == starts_right);
        let ends = [first.offset.min(last.offset), first.offset.max(last.offset)];
        if plain && one_direction && ends != [0, length] && right.len() > 1 {
            return Some(format!("does not end at the ends of the text: {right:?}"));
        }
        None
    }
}

fn faults(
    modifiers: &str,
    width: f64,
    text: &str,
    from_every_place: bool,
    plain: bool,
) -> Option<String> {
    let seat = Seat::open("TextField", modifiers, width, text, false);
    seat.walker(text, modifiers.contains("lineLimit"))
        .faults(from_every_place, plain)
}

pub(super) fn exclusive() -> impl Sized {
    let guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    guard
}

pub(super) fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

#[test]
fn a_right_to_left_field_starts_at_the_right() {
    let _guard = exclusive();
    for (options, start) in [
        ("", 10.),
        (".lineLimit(3)", 10.),
        (".padding(leading: 30)", 30.),
        (".padding(trailing: 30)", 10.),
    ] {
        let mut seat = Seat::open(
            "TextField",
            &format!("{options}.background(.surface)"),
            160.,
            "one",
            true,
        );
        assert!(
            (seat.caret()[0] + 1. - (160. - start)).abs() <= 1.,
            "{options} {:?}",
            seat.caret()
        );
        seat.press(HOME);
        assert!(seat.caret()[0] > 80., "{options} {:?}", seat.caret());
        seat.pointer(seat.caret()[0], false);
        assert_eq!(seat.at(), 0, "{options}");
        seat.send(Typed::Select([0, 3]));
        seat.press(BACKSPACE);
        assert!(
            (seat.caret()[0] + 1. - (160. - start)).abs() <= 1.,
            "{options} {:?}",
            seat.caret()
        );
    }
}

#[test]
fn a_paragraph_starts_at_the_edge_of_its_language_and_the_arrows_follow_it() {
    let _guard = exclusive();
    let mut seat = Seat::open(
        "TextField",
        ".lineLimit(4).background(.surface)",
        160.,
        "",
        false,
    );
    seat.type_text("שלום\nabc\nמה");
    assert!((seat.x(0) - 149.).abs() <= 1.5, "{}", seat.x(0));
    assert!(seat.x(4) < seat.x(1));
    assert!((seat.x(5) - 10.).abs() <= 1.5, "{}", seat.x(5));
    assert!((seat.x(9) - 149.).abs() <= 1.5, "{}", seat.x(9));
    assert_eq!(seat.at(), 11);
    seat.press(LEFT);
    assert_eq!(seat.at(), 11);
    seat.press(RIGHT);
    assert_eq!(seat.at(), 10);
    seat.send(key(RIGHT, keyboard::SHIFT));
    assert_eq!(seat.selection(), 9..10);
    let selected = seat.rects(9..10)[0];
    assert!((selected.x - seat.x(10)).abs() <= 0.6, "{selected:?}");
    assert!(
        (selected.x + selected.width - 151.).abs() <= 1.5,
        "{selected:?}"
    );
    seat.place(6);
    seat.press(LEFT);
    assert_eq!(seat.at(), 5);
}

#[test]
fn a_search_text_starts_at_the_edge_its_first_letter_asks_for() {
    let _guard = exclusive();
    for right_to_left in [false, true] {
        for (kind, text, starts_right) in [
            ("SearchField", "שלום", true),
            ("SearchField", "مرحبا", true),
            ("SearchField", "سلام hi", true),
            ("SearchField", "12 שלום", true),
            ("SearchField", "hello", false),
            ("SearchField", "hi שלום", false),
            ("SearchField", "123", false),
            ("TextField", "שלום", right_to_left),
            ("TextField", "hello", right_to_left),
        ] {
            let mut seat = Seat::open(kind, "", 300., "", right_to_left);
            let name = format!("{kind} {text} {right_to_left}");
            assert_eq!(
                seat.caret()[0] + 0.5 > 150.,
                right_to_left,
                "{name} {:?}",
                seat.caret()
            );
            seat.type_text(text);
            assert_eq!(seat.edit().text(), text);
            let ([left, right], [from, to]) = (seat.area(), seat.text_ends());
            if starts_right {
                assert!((to - right).abs() <= 3., "{name} {to} {right}");
            } else {
                assert!((from - left).abs() <= 3., "{name} {from} {left}");
            }
        }
    }
}

#[test]
fn the_caret_of_an_empty_search_field_is_seen_beside_a_long_prompt() {
    let _guard = exclusive();
    let (latin, hebrew) = ("Search messages, people, groups and channels", "חיפוש הודעות, אנשים, קבוצות וערוצים");
    for (prompt, right_to_left, expected) in [(latin, false, 37.), (hebrew, false, 158.), (latin, true, 39.), (hebrew, true, 163.)] {
        let source = format!("state note = \"\"\nVStack {{ SearchField(\"{prompt}\", text: $note).id(\"note\").frame(width: 200) }}");
        let caret = Seat::from_source(&source, [240., 240.], "", right_to_left).caret()[0];
        assert!((caret - expected).abs() < 1., "{prompt} {right_to_left} {caret}");
    }
}

#[test]
fn the_caret_the_pointer_and_marked_text_follow_a_search_text_to_the_right() {
    let _guard = exclusive();
    let mut seat = Seat::open("SearchField", "", 300., "", false);
    let empty = seat.x(0);
    seat.type_text("שלום");
    let [left, right] = seat.area();
    assert!((empty - left).abs() <= 3., "{empty} {left}");
    assert!((seat.x(0) - right).abs() <= 3., "{} {right}", seat.x(0));
    assert!(seat.x(4) < seat.x(0) - 10.);
    let behind = seat.x(4) - 20.;
    seat.pointer(right - 1., false);
    assert_eq!(seat.at(), 0);
    seat.pointer(behind, true);
    assert_eq!(&seat.edit().text()[..], "שלום");
    assert_eq!(seat.selection(), 0..4);
    assert!((seat.text_ends()[1] - right).abs() <= 3.);
    seat.press(END);
    seat.send(Typed::Marked {
        text: "ab",
        start: 2,
        end: 2,
    });
    assert_eq!(seat.edit().marked(), Some(4..6));
    assert!((seat.x(0) - right).abs() <= 3., "{}", seat.x(0));
    let marked = seat.rects(4..6)[0];
    assert!(marked.x + marked.width < seat.x(1), "{marked:?}");
    seat.send(Typed::Unmark);
    assert!((seat.x(0) - right).abs() <= 3.);
    seat.send(Typed::Select([0, 6]));
    seat.press(BACKSPACE);
    assert_eq!(seat.edit().text(), "");
    assert!((seat.x(0) - left).abs() <= 3., "{}", seat.x(0));
    seat.send(Typed::Marked {
        text: "של",
        start: 2,
        end: 2,
    });
    assert!(
        (seat.text_ends()[0] - left).abs() <= 3.,
        "{:?}",
        seat.text_ends()
    );
    seat.send(Typed::Unmark);
    assert!(
        (seat.text_ends()[1] - right).abs() <= 3.,
        "{:?}",
        seat.text_ends()
    );
    seat.send(Typed::Select([0, 2]));
    seat.send(Typed::Marked {
        text: "ab",
        start: 2,
        end: 2,
    });
    assert!((seat.x(0) - left).abs() <= 3., "{}", seat.x(0));
    seat.press(BACKSPACE);
    assert_eq!(seat.edit().marked(), None);
    assert_eq!(seat.edit().text(), "של");
    assert_eq!(seat.selection(), 0..2);
    assert!((seat.text_ends()[1] - right).abs() <= 3.);
    seat.press(BACKSPACE);
    assert_eq!(seat.edit().text(), "");
    let long = "של".to_owned() + &" שלום".repeat(20);
    seat.type_text(&long);
    let [from, to] = seat.text_ends();
    assert!(to - from > right - left);
    assert!(
        (seat.x(units(&long)) - left).abs() <= 3.,
        "{}",
        seat.x(units(&long))
    );
    seat.press(HOME);
    assert!((seat.x(0) - right).abs() <= 3., "{}", seat.x(0));
    seat.send(Typed::Select([0, units(&long)]));
    seat.type_text("hi");
    assert!((seat.x(0) - left).abs() <= 3., "{}", seat.x(0));
}

#[test]
fn the_arrows_follow_what_is_seen_in_a_text_of_two_directions() {
    let _guard = exclusive();
    for kind in ["TextField", "SearchField"] {
        for (text, starts_right) in [
            ("Meet שלום כהן at 10:30 ok", false),
            ("שלום לכולם", true),
            ("سلام دوستان", true),
            ("שלום David, 10:30 (חדר 5)", true),
            ("Hello שלום", false),
            ("a 👨‍👩‍👧 ב", false),
            ("plain text", false),
        ] {
            let mut seat = Seat::open(kind, "", 300., text, false);
            seat.place(if starts_right { units(text) } else { 0 });
            let (mut places, mut offsets) = (vec![seat.caret()[0]], vec![seat.at()]);
            while places.len() < 60 {
                seat.press(RIGHT);
                if Some(&seat.at()) == offsets.last() {
                    break;
                }
                places.push(seat.caret()[0]);
                offsets.push(seat.at());
            }
            assert_eq!(
                seat.at(),
                if starts_right { 0 } else { units(text) },
                "{kind} {text}"
            );
            assert!(
                places.windows(2).all(|pair| pair[0] < pair[1]),
                "{kind} {text} {places:?}"
            );
            assert_eq!(places.len(), clusters(text).len() + 1, "{kind} {text}");
            for &x in places.iter().rev().skip(1) {
                seat.press(LEFT);
                assert!((seat.caret()[0] - x).abs() <= 0.6, "{kind} {text}");
            }
            assert_eq!(seat.at(), offsets[0], "{kind} {text}");
            seat.send(key(RIGHT, keyboard::SHIFT));
            assert_eq!(
                seat.selection(),
                offsets[0].min(offsets[1])..offsets[0].max(offsets[1]),
                "{kind} {text}"
            );
            seat.press(RIGHT);
            assert_eq!(
                seat.at(),
                if starts_right {
                    seat.selection().start
                } else {
                    seat.selection().end
                },
                "{kind} {text}"
            );
        }
    }
}

#[test]
fn the_arrows_go_on_in_the_next_line_of_a_text_of_two_directions() {
    let _guard = exclusive();
    for (text, forward) in [
        ("שלום לכולם זו הודעה ארוכה with English inside שנמשכת", LEFT),
        ("A long message שלום לכולם זו הודעה that goes on", RIGHT),
    ] {
        let mut seat = Seat::open("TextField", ".lineLimit(8)", 130., text, false);
        seat.place(0);
        let (mut seen, mut last) = (Vec::new(), usize::MAX);
        while seat.at() != last && seen.len() < 90 {
            seen.push(seat.caret());
            last = seat.at();
            seat.press(forward);
        }
        assert_eq!(seat.at(), units(text), "{text}");
        let mut lines: Vec<_> = seen.iter().map(|place| place[1]).collect();
        lines.dedup();
        assert!(lines.len() > 2, "{text} {lines:?}");
        for pair in seen[..seen.len() - 1].windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let onward = if forward == RIGHT {
                b[0] > a[0]
            } else {
                b[0] < a[0]
            };
            assert!(b[1] > a[1] || b[1] == a[1] && onward, "{text} {a:?} {b:?}");
        }
        seat.press(if forward == RIGHT { LEFT } else { RIGHT });
        assert!(seat.at() < units(text), "{text}");
    }
}

#[test]
fn the_caret_stays_beside_the_typed_text_before_a_word_of_the_other_direction() {
    let _guard = exclusive();
    let mut seat = Seat::open("TextField", "", 300., "Meet שלום at", false);
    seat.place(0);
    for _ in 0..5 {
        seat.press(RIGHT);
    }
    let before = seat.caret()[0];
    seat.type_text("x");
    assert_eq!(seat.edit().text(), "Meet xשלום at");
    let typed = seat.caret()[0];
    assert!((typed - (before + 9.)).abs() <= 6., "{before} {typed}");
    seat.press(RIGHT);
    assert_eq!(seat.at(), 9);
    assert!((seat.caret()[0] - (typed + 9.)).abs() <= 9.);
}

#[test]
fn an_arrow_after_a_click_starts_where_the_click_was() {
    let _guard = exclusive();
    let mut seat = Seat::open("TextField", "", 300., "Meet שלום at 10:30", false);
    for x in (12..110).step_by(3) {
        seat.pointer(f64::from(x), false);
        let clicked = seat.caret()[0];
        seat.press(RIGHT);
        let moved = seat.caret()[0];
        assert!(
            moved > clicked && moved < clicked + 20.,
            "{x}: {clicked} {moved}"
        );
    }
}

#[test]
fn the_arrows_pass_marks_and_ligatures() {
    let _guard = exclusive();
    for (text, starts_right) in [
        ("سلام لا أعرف", true),
        ("می\u{200C}روم خانه", true),
        ("a \u{200E}שלום\u{200E} b", false),
        ("say لا\u{200F} ok", false),
    ] {
        let mut seat = Seat::open("TextField", "", 300., text, false);
        for (code, end) in [
            (RIGHT, if starts_right { 0 } else { units(text) }),
            (LEFT, if starts_right { units(text) } else { 0 }),
        ] {
            seat.place(units(text) - end);
            let (mut places, mut last) = (vec![seat.caret()[0]], usize::MAX);
            while seat.at() != last && places.len() < 40 {
                last = seat.at();
                seat.press(code);
                if seat.at() != last {
                    places.push(seat.caret()[0]);
                }
            }
            assert_eq!(seat.at(), end, "{text} {code}");
            assert!(places.len() > text.chars().count() - 3, "{text}");
            assert!(
                places.windows(2).all(|pair| if code == RIGHT {
                    pair[0] < pair[1]
                } else {
                    pair[0] > pair[1]
                }),
                "{text} {code} {places:?}"
            );
        }
    }
}

#[test]
fn the_arrows_stay_between_the_prefix_and_the_suffix() {
    let _guard = exclusive();
    for modifiers in ["", ".lineLimit(3)"] {
        let text = "Meet שלום at";
        let mut seat = Seat::open(
            "TextField",
            &format!(".prefix(\"שם: \").suffix(\" ok\"){modifiers}"),
            300.,
            text,
            false,
        );
        seat.place(0);
        let mut offsets = std::collections::BTreeSet::from([0]);
        let mut places = std::collections::BTreeSet::from([(seat.caret()[0] * 4.).round() as i64]);
        for code in [LEFT, RIGHT] {
            for _ in 0..20 {
                seat.press(code);
                offsets.insert(seat.at());
                places.insert((seat.caret()[0] * 4.).round() as i64);
            }
        }
        assert_eq!(offsets.len(), clusters(text).len() + 1, "{modifiers}");
        assert_eq!(
            places.len(),
            clusters(text).len() + 1,
            "{modifiers} {places:?}"
        );
    }
}

#[test]
fn a_drop_beside_a_word_of_the_other_direction_is_shown_where_the_pointer_is() {
    let _guard = exclusive();
    let mut seat = Seat::open("TextField", "", 300., "Meet שלום at 10:30", false);
    seat.place(0);
    for _ in 0..5 {
        seat.press(RIGHT);
    }
    let spot = FieldSpot {
        offset: 5,
        line: 0,
        at_glyph: true,
    };
    let [drop, caret] = drawn(seat.page.snapshot().unwrap().layout, seat.edit(), |field| {
        [field.caret(5, Some(spot)).x, field.caret(5, None).x]
    })
    .unwrap();
    assert!(drop > caret + 10., "{drop} {caret}");
}

#[test]
fn word_steps_follow_the_direction_of_a_one_line_field() {
    let _guard = exclusive();
    for (system, left) in [(System::Linux, 4), (System::Windows, 5)] {
        let mut seat = Seat::open_on(system, "TextField", "", 300., "שלום לכולם", false);
        seat.place(0);
        seat.send(key(LEFT, keyboard::COMMAND));
        assert_eq!(seat.at(), left, "{system:?}");
        seat.send(key(RIGHT, keyboard::COMMAND));
        assert_eq!(seat.at(), 0, "{system:?}");
    }
}

#[test]
fn page_selection_covers_visible_lines_and_keeps_the_column() {
    let _guard = exclusive();
    let text = "abcd\n".repeat(20);
    let mut seat = Seat::open("TextField", ".lineLimit(5)", 300., &text, false);
    seat.place(2);
    seat.send(key(PAGE_DOWN, keyboard::SHIFT));
    assert!(seat.at() > 7 && seat.at() < 27, "{}", seat.at());
    assert_eq!(seat.at() % 5, 2);
    assert_eq!(seat.edit().anchor(), 2);
    seat.send(key(PAGE_UP, keyboard::SHIFT));
    assert_eq!(seat.selection(), 2..2);
}

#[test]
fn the_arrows_stay_in_lines_that_end_with_return() {
    let _guard = exclusive();
    let text = "שלום לכולם\nab שלום cd\r\nworld שלום\u{2028}a\tשלום\tb\n\nשלום";
    let seat = Seat::open("TextField", ".lineLimit(8)", 300., text, false);
    let mut walker = seat.walker(text, true);
    let mut offsets = vec![0];
    let mut at = 0;
    for end in clusters(text) {
        offsets.push(offsets.last().unwrap() + units(&text[at..end]));
        at = end;
    }
    let height = walker.rows.rows[0].height;
    let stand = |walker: &mut Walker, offset| {
        walker.stand(offset);
        walker.drawn()
    };
    let places: Vec<_> = offsets
        .iter()
        .map(|&offset| stand(&mut walker, offset))
        .collect();
    let mut strayed = Vec::new();
    for &offset in &offsets {
        for (code, way) in [(LEFT, -1.), (RIGHT, 1.)] {
            let from = stand(&mut walker, offset);
            walker.apply(key(code, 0));
            if walker.field.editor.edit.caret() == offset {
                continue;
            }
            let to = walker.drawn();
            let onward = if (to[1] - from[1]).abs() < 1. {
                (to[0] - from[0]) * way > 0.
            } else {
                (to[1] - from[1]).abs() < height * 1.6
                    && places.iter().all(|place| {
                        (place[1] - from[1]).abs() >= 1. || (place[0] - from[0]) * way < 1.
                    })
            };
            if !onward {
                strayed.push(format!(
                    "{offset} {code} {}",
                    walker.field.editor.edit.caret()
                ));
            }
        }
    }
    assert!(strayed.is_empty(), "{strayed:?}");
}

#[test]
fn the_arrows_pass_spaces_that_hang_over_the_end_of_a_line() {
    let _guard = exclusive();
    let text = "ab שלום                              cd ef";
    let seat = Seat::open("TextField", ".lineLimit(8)", 130., text, false);
    let mut walker = seat.walker(text, true);
    for (code, from, end) in [(RIGHT, 0, units(text)), (LEFT, units(text), 0)] {
        walker.stand(from);
        for _ in 0..80 {
            walker.apply(key(code, 0));
        }
        assert_eq!(walker.field.editor.edit.caret(), end, "{code}");
    }
}

#[test]
fn a_click_goes_to_the_place_nearest_to_it_where_the_direction_turns() {
    let _guard = exclusive();
    for (text, width) in [
        ("אbc", 300.),
        (" aא", 90.),
        ("abc שלום def", 300.),
        ("שלום 12 (abc)", 300.),
    ] {
        let mut seat = Seat::open("TextField", "", width, text, false);
        for offset in 0..=units(text) {
            seat.place(offset);
            let caret = seat.caret()[0];
            for x in [caret - 0.4, caret + 0.4] {
                seat.pointer(x, false);
                assert!(
                    (seat.caret()[0] - caret).abs() <= 1.,
                    "{text} {offset} {x} {:?}",
                    seat.caret()
                );
            }
        }
    }
}

#[test]
fn a_double_click_on_either_letter_of_a_ligature_takes_its_word() {
    let _guard = exclusive();
    let mut seat = Seat::open("TextField", "", 130., "لا ", false);
    for letter in 0..2 {
        let (rows, frame) = (seat.rows(), seat.frame_of_field());
        let area = rows.frame(letter..letter + 1, false);
        let point = Point {
            x: area.x + area.width / 2.,
            y: area.y + area.height / 2.,
        };
        assert!(area.width > 0. && point.x > frame.x);
        let hit = laid_spot(seat.page.snapshot().unwrap().layout, point, true).unwrap();
        seat.send(Typed::Caret {
            offset: hit.index,
            clicks: 2,
        });
        assert_eq!(seat.selection(), 0..2, "letter {letter}");
    }
}

fn double_click(seat: &mut Seat, point: Point) -> String {
    let hit = laid_spot(seat.page.snapshot().unwrap().layout, point, true).unwrap();
    seat.send(Typed::Caret { offset: hit.index, clicks: 2 });
    let units: Vec<u16> = seat.edit().text().encode_utf16().collect();
    String::from_utf16(&units[seat.selection()]).unwrap()
}

#[test]
fn any_part_of_a_letter_takes_its_word_in_both_directions() {
    let _guard = exclusive();
    let lines: &[&[&str]] = &[
        &["one", " ", "two", ",", " ", "three"],
        &["שלום", " ", "עולם"],
        &["שלום", " ", "abc", " ", "עולם"],
        &["one", " ", "שלום", " ", "two"],
        &["我们", "明天", "去", "北京", "大学", "图书", "馆", "看书"],
        &["新しい", "写真", "を", "送", "って", "くだ", "さい"],
        &["ฉัน", "ชอบ", "อ่าน", "หนังสือ"],
        &["ကျွန်တော်", "စာအုပ်", "ဖတ်", "တယ်"],
        &["អាន", "សៀវភៅ"],
    ];
    for words in lines {
        let text = words.concat();
        let mut seat = Seat::from_source("state note = \"\"\nVStack { TextField(\"Note\", text: $note).fillWidth() }", [300., 100.], &text, false);
        let mut unit = 0;
        let letters = words.iter().flat_map(|word| clusters(word).into_iter().scan(0, move |from, end| Some((word, &word[std::mem::replace(from, end)..end]))));
        for (word, letter) in letters {
            let place = unit..unit + letter.encode_utf16().count();
            unit = place.end;
            for part in [0.1, 0.4, 0.6, 0.9] {
                for level in 0..3 {
                    let (rows, frame) = (seat.rows(), seat.frame_of_field());
                    let area = rows.frame(place.clone(), false);
                    let y = [frame.y + 3., area.y + area.height / 2., frame.y + frame.height - 3.][level];
                    let point = Point { x: area.x + area.width * part, y };
                    assert_eq!(double_click(&mut seat, point), *word, "{text} {place:?} {part} {level}");
                }
            }
        }
    }
}

#[test]
fn the_room_after_a_wrapped_line_takes_its_last_space() {
    let _guard = exclusive();
    let source = "state note = \"\"\nVStack { TextField(\"Note\", text: $note).lineLimit(4).frame(width: 170) }";
    let mut seat = Seat::from_source(source, [300., 100.], "hello wonderful world of things", false);
    for (unit, word) in [(0, " "), (30, "things")] {
        let (rows, frame) = (seat.rows(), seat.frame_of_field());
        let area = rows.frame(unit..unit + 1, false);
        let point = Point { x: frame.x + frame.width - 11., y: area.y + area.height / 2. };
        assert_eq!(double_click(&mut seat, point), word, "{unit}");
    }
}

#[test]
fn a_title_too_long_for_its_field_is_shortened_on_a_row_of_its_own() {
    let _guard = exclusive();
    let long = "A long title ".repeat(20);
    let source = format!("state query = \"\"\nVStack(spacing: 0, alignment: .leading) {{ TokenField(\"Find\", text: $query, tokens: [\"A\", \"A longer title\", \"{long}\"]).id(\"find\"); Spacer() }}");
    let seat = Seat::from_source(&source, [300., 200.], "", false);
    let frames: Vec<_> = seat.page.snapshot().unwrap().layout.token_state(seat.page.named_instance("find").unwrap()).unwrap().chips.iter().map(|chip| chip.frame).collect();
    let widths: Vec<_> = frames.iter().map(|frame| frame.width).collect();
    assert!(widths[0] < widths[1] && widths[1] < widths[2], "{widths:?}");
    assert_eq!(frames.iter().map(|frame| frame.height).collect::<Vec<_>>(), [22.; 3]);
    assert_eq!(frames[2].y, 30.);
    assert!(widths[2] > 200. && frames[2].x + frames[2].width <= 295., "{frames:?}");
}

#[test]
fn the_text_of_a_token_field_moves_back_when_a_removed_token_makes_room() {
    let _guard = exclusive();
    let source = r#"state query = ""
state gone = 0
state people = [["id": 1, "title": "P1"], ["id": 2, "title": "P2"], ["id": 3, "title": "P3"]]
VStack(spacing: 0, alignment: .leading) { TokenField("Find", text: $query, tokens: filter(people, p => p.id > gone)); Spacer() }"#;
    let mut seat = Seat::from_source(source, [300., 200.], &"m".repeat(12), false);
    seat.press(END);
    let before = seat.x(0) - seat.area()[0];
    assert!(before < 0., "{before}");
    seat.page.step(&[PageEvent::Set(SlotId(1), StateInput::Int(1))], &[], seat.surface, &mut seat.measure).unwrap();
    seat.frame();
    seat.frame();
    let after = seat.x(0) - seat.area()[0];
    assert!(after > before && after >= 0., "{before} {after}");
}

#[test]
fn end_stays_on_a_line_that_ends_with_a_line_separator() {
    let _guard = exclusive();
    let mut seat = Seat::open(
        "TextField",
        ".font(.system(size: 11, design: .monospaced)).lineLimit(8)",
        130.,
        "  \u{2028}א",
        false,
    );
    seat.place(1);
    let line = seat.caret()[1];
    seat.press(END);
    assert_eq!(seat.at(), 2);
    assert_eq!(seat.caret()[1], line);
}

#[test]
fn the_place_after_a_line_end_belongs_to_the_new_line() {
    let _guard = exclusive();
    let cases: &[(&str, usize, usize)] = &[
        ("ab\ncd", 2, 3),
        ("ab\r\ncd", 2, 4),
        ("ab\rcd", 2, 3),
        ("ab\u{2028}cd", 2, 3),
        ("ab\u{2029}cd", 2, 3),
        ("ab\u{85}cd", 2, 3),
        ("ab\nשלום", 2, 3),
        ("שלום\nab", 4, 5),
        ("שלום\r\nעולם", 4, 6),
        ("مرحبا\u{2028}abc", 5, 6),
        ("ab\r\nمرحبا", 2, 4),
        ("ab\n\ncd", 2, 3),
        ("ab\n\ncd", 3, 4),
        ("ab\r\n\r\ncd", 2, 4),
        ("שלום\n\nעולם", 4, 5),
        ("ab\n   \ncd", 2, 3),
        ("ab\r\n   ", 2, 4),
        ("שלום\r\n   \r\nab", 4, 6),
        ("ab\n\tcd", 2, 3),
        ("שלום\r\n\tעולם", 4, 6),
        ("ab\n \tשלום", 2, 3),
        ("ab\n", 2, 3),
        ("ab\r\n", 2, 4),
        ("שלום\n", 4, 5),
        ("ab\u{2028}", 2, 3),
        ("\n", 0, 1),
        ("\r\n", 0, 2),
        ("bc\r\n א\t(\u{200C})         aلا", 2, 4),
        ("ab\r\n\u{0B}שלום", 2, 4),
        ("שלום\r\n\u{0C}ab", 4, 6),
        ("ab\u{2028}\u{2029}cd", 2, 3),
        ("ab\r\n\u{85}cd", 2, 4),
    ];
    let mut wrong = Vec::new();
    for &(text, before, after) in cases {
        for width in [300., 130., 60.] {
            let seat = Seat::open("TextField", ".lineLimit(8)", width, text, false);
            let mut walker = seat.walker(text, true);
            let rows = &walker.rows;
            let layout = seat.page.snapshot().unwrap().layout;
            let [end, start] = [before, after].map(|index| {
                let mut edit = TextEdit::new(text, 0, true);
                edit.select(index, index);
                seat.spot_of(&edit)
            });
            let left = seat.frame_of_field().x;
            let row = &rows.rows[line_of(
                rows,
                Caret {
                    index: after,
                    upstream: false,
                },
            )];
            let (area, middle) = (rows.area, row.y + row.height / 2.);
            let mut fault =
                |what: &str| wrong.push(format!("{text:?} {before} {after} {width}: {what}"));
            if start[1] <= end[1] + 1. {
                fault("the same line");
                continue;
            }
            let mut selected = TextEdit::new(text, 0, true);
            selected.select(before, after);
            let mut covered = Vec::new();
            drawn(layout, &selected, |field| {
                field.rects(before..after, |rect| covered.push(rect))
            });
            let top = start[1] + seat.frame_of_field().y;
            if covered.iter().any(|rect| rect.y + rect.height / 2. >= top) {
                fault("the selected line break is marked on the new line");
            }
            let click = |x| laid_spot(layout, Point { x, y: middle }, false).map(|hit| hit.index);
            if after < units(text) && row.y >= area.y && row.units.contains(&after) {
                let letter = rows.frame(after..after + 1, false);
                if letter.width > 0. {
                    let edge = if row.right_to_left {
                        letter.x + letter.width
                    } else {
                        letter.x
                    };
                    if (start[0] + left - edge.min(area.x + area.width - 1.)).abs() > 1.5 {
                        fault(&format!(
                            "the caret at {} is not at the letter at {edge}",
                            start[0]
                        ));
                    }
                    let x = if row.right_to_left {
                        edge - 0.1
                    } else {
                        edge + 1.
                    };
                    if click(x) != Some(after) {
                        fault(&format!(
                            "a click on the first letter goes to {:?}",
                            click(x)
                        ));
                    }
                }
            }
            let x = if row.right_to_left {
                area.x + area.width - 0.1
            } else {
                area.x + 1.
            };
            if click(x) != Some(after) {
                fault(&format!(
                    "a click at the start of the line goes to {:?}",
                    click(x)
                ));
            }
            if let Some(found) = walker.faults(true, true) {
                fault(&found);
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_arrows_end_in_texts_that_are_hard_to_walk() {
    let _guard = exclusive();
    let spaces = " ".repeat(30);
    let s = spaces.as_str();
    let cases: Vec<(String, &str, f64)> = vec![
        (format!("שלום עולם{s}ואחר כך"), ".lineLimit(8)", 130.),
        (format!("مرحبا بكم{s}في العالم"), ".lineLimit(8)", 130.),
        (format!("שלום{s}{s}"), ".lineLimit(8)", 130.),
        (format!("{s}{s}שלום"), ".lineLimit(8)", 130.),
        (s.into(), ".lineLimit(8)", 130.),
        (s.into(), "", 130.),
        ("     ".into(), "", 300.),
        (" ".into(), "", 300.),
        ("שלום a ב c".into(), ".lineLimit(8)", 30.),
        ("שלום a ב c".into(), ".lineLimit(8)", 8.),
        ("שלום a ב c".into(), "", 8.),
        ("ab שלום".into(), ".lineLimit(8)", 4.),
        ("שָׁלוֹם עוֹלָם".into(), "", 300.),
        ("שָׁלוֹם עוֹלָם a".into(), ".lineLimit(8)", 60.),
        ("مَرْحَبًا بِكُم".into(), "", 300.),
        ("مَرْحَبًا بِكُم and ٣٤".into(), ".lineLimit(8)", 60.),
        ("🇮🇱 שלום 🇺🇸 a 🇩🇪".into(), "", 300.),
        ("🇮🇱🇺🇸🇩🇪🇫🇷שלום".into(), ".lineLimit(8)", 60.),
        ("\u{200F}\u{200F}\u{200F}".into(), "", 300.),
        ("\u{200E}\u{200F}\u{200E}".into(), "", 300.),
        ("\u{200F}".into(), ".lineLimit(8)", 300.),
        ("\u{202B}\u{202C}\u{2067}\u{2069}".into(), "", 300.),
        ("a\u{200F}\u{200F}b".into(), ".lineLimit(8)", 300.),
        ("\u{200F}שלום\u{200E}\u{200F}".into(), "", 300.),
        (
            "שלום\r\nab\u{2028}\tשלום\t\n\n".into(),
            ".lineLimit(8)",
            300.,
        ),
        ("ab\nשלום\ncd".into(), ".lineLimit(8)", 300.),
        ("שלום\nab\nשלום".into(), ".lineLimit(8)", 300.),
        ("ab\n\nשלום לכולם זו הודעה\n".into(), ".lineLimit(8)", 90.),
        ("123\nשלום\n456".into(), ".lineLimit(8)", 300.),
        (
            "bc\r\n\u{2028}א\t(\u{200C})         aلا".into(),
            ".lineLimit(8)",
            130.,
        ),
        ("ם\u{2028}  )\ta\tafi".into(), ".lineLimit(8)", 90.),
        (
            "\r שלום\u{2028}  )\ta\tمرحباafi".into(),
            ".lineLimit(8)",
            90.,
        ),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|(text, modifiers, width)| {
            faults(modifiers, *width, text, true, true)
                .map(|found| format!("{text:?} {modifiers} {width}: {found}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_arrows_go_from_a_paragraph_to_the_next_as_the_first_one_reads() {
    let _guard = exclusive();
    for (text, offsets) in [
        ("ab\nשלום\ncd", &[0, 1, 2, 7, 6, 5, 4, 3, 8, 9, 10][..]),
        ("שלום\nab", &[5, 6, 7, 4, 3, 2, 1, 0]),
    ] {
        let mut seat = Seat::open("TextField", ".lineLimit(8)", 300., text, false);
        seat.place(offsets[0]);
        let mut found = vec![seat.at()];
        for _ in 1..offsets.len() {
            seat.press(RIGHT);
            found.push(seat.at());
        }
        assert_eq!(found, offsets, "{text}");
        for &offset in offsets.iter().rev().skip(1) {
            seat.press(LEFT);
            assert_eq!(seat.at(), offset, "{text}");
        }
    }
}

#[test]
fn the_arrows_end_in_lines_around_the_longest_one_seen() {
    let _guard = exclusive();
    let unit = "😀שלום a ";
    for bytes in [4094, 4096, 4097] {
        let mut text = unit.repeat(bytes / unit.len());
        while text.len() < bytes {
            text.push('x');
        }
        assert_eq!(text.len(), bytes);
        let seat = Seat::open("TextField", "", 300., &text, false);
        let mut walker = seat.walker(&text, false);
        walker.stand(0);
        for code in [LEFT, RIGHT, LEFT] {
            let found = walker.walk(code);
            assert!(found.len() <= clusters(&text).len() + 1, "{bytes} {code}");
            assert_eq!(
                found
                    .iter()
                    .map(|seen| seen.offset)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                found.len(),
                "{bytes} {code}"
            );
            let last = found[found.len() - 1].offset;
            assert!(last == 0 || last == units(&text), "{bytes} {code} {last}");
        }
    }
}

#[test]
fn the_arrows_walk_random_texts_once_and_back_the_same_way() {
    let _guard = exclusive();
    let mut state = 100u64;
    let mut next = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % limit
    };
    let letters = [
        "a",
        "bc",
        " ",
        "שלום",
        "א",
        "مرحبا",
        "لا",
        "12",
        "٣٤",
        "(",
        ")",
        ".",
        "-",
        "👨‍👩‍👧",
    ];
    let spaces = " ".repeat(25);
    let rare = [
        "        ",
        spaces.as_str(),
        "\t",
        "\u{200F}",
        "\u{200E}",
        "\u{200C}",
    ];
    let breaks = ["\n", "\n", "\n\n", "\r\n", "\u{2028}"];
    let prefixed = ".prefix(\"שם: \").suffix(\" ok\")";
    let suffixed = ".prefix(\"$ \").suffix(\" שח\")";
    let looks = [
        (String::new(), 300., 60),
        (String::new(), 60., 30),
        (prefixed.into(), 300., 30),
        (".lineLimit(8)".into(), 300., 60),
        (".lineLimit(8)".into(), 130., 90),
        (".lineLimit(8)".into(), 45., 60),
        (format!("{prefixed}.lineLimit(6)"), 150., 40),
        (format!("{suffixed}.lineLimit(3)"), 90., 40),
    ];
    let mut wrong = Vec::new();
    for (modifiers, width, count) in looks {
        for _ in 0..count {
            let mut text = String::new();
            for _ in 0..1 + next(12) {
                if next(5) == 0 {
                    text += rare[next(rare.len())];
                } else if modifiers.contains("lineLimit") && next(7) == 0 {
                    text += breaks[next(breaks.len())];
                } else {
                    text += letters[next(letters.len())];
                }
            }
            if let Some(found) = faults(
                &modifiers,
                width,
                &text,
                units(&text) < 20,
                !modifiers.contains("prefix"),
            ) {
                wrong.push(format!(
                    "{text:?} {modifiers} {width}: {}",
                    found.chars().take(300).collect::<String>()
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of 410:\n{}",
        wrong.len(),
        wrong
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn a_key_in_a_very_long_text_is_answered_at_once() {
    let _guard = exclusive();
    for (modifiers, piece, count) in [("", "שלום ", 20_000), (".lineLimit(8)", "hi 😀\n", 60_000)] {
        let text = piece.repeat(count);
        let seat = Seat::open("TextField", modifiers, 300., &text, false);
        let started = std::time::Instant::now();
        let rows = seat.rows();
        let spent = started.elapsed();
        assert!(spent.as_secs() < 2, "{modifiers} {spent:?}");
        assert_eq!(rows.rows.last().unwrap().units.end, units(&text));
    }
}

#[test]
fn a_drop_lands_between_letters_wherever_it_is_carried_over_both_directions() {
    let _guard = exclusive();
    let text = "ab 👨\u{200D}👩\u{200D}👧 שלום עולם end";
    let mut whole = std::collections::BTreeSet::from([0]);
    let mut units = 0;
    for end in clusters(text) {
        units = text[..end].encode_utf16().count();
        whole.insert(units);
    }
    for modifiers in ["", ".lineLimit(4)"] {
        let seat = Seat::open("TextField", modifiers, 300., text, false);
        let (rows, frame) = (seat.rows(), seat.frame_of_field());
        let y = rows.area.y + 8.;
        let found: std::collections::BTreeSet<_> = (1..frame.width as usize)
            .step_by(2)
            .filter_map(|x| rows.caret_at(Point { x: frame.x + x as f64, y }))
            .collect();
        assert!(found.is_subset(&whole), "{modifiers} {:?}", found.difference(&whole).collect::<Vec<_>>());
        assert!(found.len() > 12, "{modifiers} {found:?}");
        assert_eq!(rows.caret_at(Point { x: frame.x + frame.width - 1., y }), Some(units), "{modifiers}");
    }
}
