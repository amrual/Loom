use loom_runtime::display::{Leaf, Playing};
use super::{LivePage, Output, PageHandle, frame::Writer, host, interaction, library, motion_tests::compiled, open_hosted, queries::query, step};
use crate::find;
use loom_motion::{Curve, CurveKind};
use loom_runtime::{display::Affine, layout::tree::Kind, model::Frame, session::Input};
use std::collections::BTreeMap;

pub(super) fn numbers(items: impl IntoIterator<Item = i64>) -> Vec<Input<'static>> {
    items.into_iter().map(Input::Int).collect()
}

pub(super) fn ease(duration: f64) -> Curve {
    Curve::named("easeOut", duration, 0.)
}

pub(super) fn eased(progress: f64) -> f64 {
    ease(1.).progress(progress)
}

#[track_caller]
pub(super) fn near(value: f64, wanted: f64) {
    within(value, wanted, 1e-6);
}

#[track_caller]
pub(super) fn within(value: f64, wanted: f64, accuracy: f64) {
    assert!((value - wanted).abs() <= accuracy, "{value} is not {wanted}");
}

pub(super) fn packet(head: &[u8], values: &[Input<'_>]) -> Vec<u8> {
    let mut w = Writer(head.to_vec());
    library::input(&mut w, Input::List(values)).unwrap();
    w.0
}

pub(super) struct Reply<'a>(pub(super) &'a [u8]);

impl Reply<'_> {
    pub(super) fn byte(&mut self) -> u8 {
        *self.0.split_off_first().unwrap()
    }

    pub(super) fn count(&mut self) -> usize {
        u32::from_le_bytes(*self.0.split_off(..4).unwrap().first_chunk().unwrap()) as usize
    }

    pub(super) fn number(&mut self) -> f64 {
        f64::from_le_bytes(*self.0.split_off(..8).unwrap().first_chunk().unwrap())
    }

    pub(super) fn numbers<const N: usize>(&mut self) -> [f64; N] {
        std::array::from_fn(|_| self.number())
    }

    pub(super) fn text(&mut self) -> String {
        let count = self.count();
        str::from_utf8(self.0.split_off(..count).unwrap()).unwrap().to_owned()
    }

    fn value(&mut self) -> String {
        match self.byte() {
            1 => "false".to_owned(),
            2 => "true".to_owned(),
            3 => i64::from_le_bytes(*self.0.split_off(..8).unwrap().first_chunk().unwrap()).to_string(),
            4 => self.number().to_string(),
            5 => self.text(),
            kind => panic!("a value of kind {kind}"),
        }
    }

    pub(super) fn emitted(&mut self) -> Vec<String> {
        if self.0.is_empty() {
            return Vec::new();
        }
        self.count();
        self.number();
        for _ in 0..self.count() {
            self.count();
        }
        (0..self.count()).map(|_| {
            assert_eq!(self.byte() & 127, 3);
            let mut event = self.text();
            for _ in 0..self.count() {
                event.push(' ');
                event += &self.value();
            }
            event
        }).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picture {
    pub(super) name: String,
    pub(super) alpha: f64,
    pub(super) frame: Frame,
}

pub(super) struct Stage {
    pub(super) id: u64,
    pub(super) size: [f64; 2],
    pub(super) reduces_motion: bool,
    pub(super) right_to_left: bool,
    pub(super) is_fixture: bool,
    pub(super) on_mac: bool,
    pub(super) time: f64,
    pub(super) slots: Vec<String>,
    asked: Option<Curve>,
    scrolls: Vec<(String, f64)>,
}

#[test]
fn updated_text_batches_keep_the_frames_of_a_fresh_page() {
    for (source, rows, columns, rounds) in [
        (include_str!("../../../../Tests/Fixtures/text-batch.loom"), 2, 3, 3),
        (include_str!("../../../../Tests/Fixtures/text-batch.loom"), 14, 3, 3),
        (include_str!("../../../../Tests/Fixtures/text-batch.loom"), 30, 3, 3),
        (include_str!("../../../../Tests/Fixtures/text-equal-widths.loom"), 20, 3, 2),
        (include_str!("../../../../Tests/Fixtures/text-hard-break.loom"), 20, 2, 1),
    ] {
        let source = source.replace("range(2)", &format!("range({rows})"));
        let open = |source: &str| {
            let mut page = Stage::open(source);
            page.size = [260., 900.];
            page.draw(0., &[]);
            page
        };
        let mut page = open(&source);
        for round in 1..=rounds {
            page.draw(round as f64, &[("round", Input::Int(round))]);
            let fresh = open(&source.replace("state round = 0", &format!("state round = {round}")));
            for row in 0..rows {
                for column in 0..columns {
                    let id = format!("text{column}-{row}");
                    let frame = |page: &Stage| {
                        let at = page.instance(&id);
                        page.page(|live| live.page.control_frame(at).unwrap())
                    };
                    assert_eq!(frame(&page), frame(&fresh), "{id} in round {round}");
                }
            }
        }
    }
}

#[test]
fn shader_fill_unresolved_does_not_wake() {
    let mut stage = Stage::open(r#"MetalView("packaged", animated: true).frame(width: 60, height: 60)"#);
    stage.draw(0., &[]);
    assert_eq!(query(stage.id, &[Input::Text("nextWake")]).unwrap(), Vec::<u8>::new());
}

#[test]
fn an_unresolved_fill_does_not_schedule_its_clock_start() {
    let mut stage = Stage::open(r#"MetalView("packaged", animated: true, clock: ["since": 10]).frame(width: 60, height: 60)"#);
    for now in [0., 10., 11.] {
        stage.draw(now, &[]);
        assert!(query(stage.id, &[Input::Text("nextWake")]).unwrap().is_empty());
    }
}

#[test]
fn shader_fill_declared_and_builtin_wake() {
    for name in ["ink", "blob", "packaged"] {
        let mut stage = Stage::open(&format!(r#"
            shader ink """
            LOOM_FILL(ink) {{ return half4(half(fract(u.time)), 0.0h, 0.0h, 1.0h); }}
            """
            MetalView("{name}", animated: true).frame(width: 60, height: 60)
        "#));
        stage.draw(0., &[]);
        let wake = query(stage.id, &[Input::Text("nextWake")]).unwrap();
        assert_eq!(!wake.is_empty(), name != "packaged", "{name}");
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        crate::free(self.id);
    }
}

    extern "C" fn fixed_sizes(linked: u64, kind: u32, request: u64, _: usize) {
        if kind == host::TEXT_HIT && linked != 0 {
            let hit = packet(b"LPI1", &[Input::Bool(linked == 2), Input::Text("https://example.org/a?b=1"), Input::Null]);
            assert!(host::answer(request, Some(&hit)));
        }
        if matches!(kind, host::TEXT | host::PICTURE) {
            let size = packet(b"LPI1", &[Input::Double(40.), Input::Double(16.)]);
            assert!(host::answer(request, Some(&size)));
        }
        if kind == host::TEXT_ROWS {
            let row = [Input::Int(0), Input::Int(0), Input::Int(16), Input::List(&numbers([0, 9, 18, 27, 36]))];
            assert!(host::answer(request, Some(&packet(b"LPI1", &[Input::List(&row)]))));
        }
        if kind == host::LETTER_FRAMES {
            let question = find::<Vec<u8>>(request).unwrap();
            let count = u32::from_le_bytes(question[32..36].try_into().unwrap());
            let frames: Vec<_> = (0..count).map(|at| [Input::Int(0), Input::Double(f64::from(at) * 10.), Input::Double(0.), Input::Double(9.), Input::Double(16.)]).collect();
            let frames: Vec<_> = frames.iter().map(|frame| Input::List(frame)).collect();
            assert!(host::answer(request, Some(&packet(b"LPI1", &frames))));
        }
    }

impl Stage {
    pub(super) fn open(source: &str) -> Self {
        Self::open_document(source, compiled(source), 2)
    }

    pub(super) fn ready_raw(source: &str) -> Self {
        let mut stage = Self::open_taking(source, compiled(source), 2, "rawInputs", 0, fixed_sizes);
        assert_eq!(stage.draw(0., &[]), None, "{source}");
        stage
    }

    pub(super) fn ready_measured_by(source: &str, measure: host::Call) -> Self {
        let mut stage = Self::open_taking(source, compiled(source), 2, "drawsPins", 0, measure);
        assert_eq!(stage.draw(0., &[]), None, "{source}");
        stage
    }

    pub(super) fn open_document(source: &str, document: loom_compiler::Document, access: u32) -> Self {
        Self::open_taking(source, document, access, "drawsPins", 0, fixed_sizes)
    }

    pub(super) fn ready_linked(source: &str, hidden: bool) -> Self {
        let mut stage = Self::open_taking(source, compiled(source), 2, "rawInputs", if hidden { 2 } else { 1 }, fixed_sizes);
        assert_eq!(stage.draw(0., &[]), None, "{source}");
        stage
    }

    fn open_taking(source: &str, document: loom_compiler::Document, access: u32, inputs: &str, linked: u64, measure: host::Call) -> Self {
        let slots = document.state.iter().map(|slot| slot.name.to_string()).collect();
        let bytes = document.encoded().unwrap();
        let settings = numbers([0, 0, 0, 1, 1, 0, 0, 0]);
        let config = packet(b"LPI1", &[
            Input::List(&settings), Input::List(&[]), Input::List(&[]), Input::Record(&[]), Input::Null, Input::Bool(true), Input::Text(inputs),
        ]);
        let page = open_hosted(Some(&bytes), access, Some(&config), host::Asker::new(linked, measure));
        assert_eq!(page.state, crate::DONE, "{source}");
        Self { id: page.id, size: [200.; 2], reduces_motion: false, right_to_left: false, is_fixture: false, on_mac: false, time: 0., slots, asked: None, scrolls: Vec::new() }
    }

    pub(super) fn ready(source: &str) -> Self {
        let mut stage = Self::open(source);
        assert_eq!(stage.draw(0., &[]), None, "{source}");
        stage
    }

    pub(super) fn page<T>(&self, work: impl FnOnce(&mut LivePage) -> T) -> T {
        work(find::<PageHandle>(self.id).unwrap().lock().unwrap().as_mut().unwrap())
    }

    pub(super) fn ask(&self, command: &[Input<'_>]) -> Vec<u8> {
        let answer = step(self.id, Some(&packet(b"LPS1LPI1", command)), Output::Advance);
        assert_eq!(answer.state, crate::DONE, "{command:?} {}", answer.reason);
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        data
    }

    pub(super) fn surface(&self) -> [Input<'static>; 8] {
        let flags = 16 | if self.on_mac { 1 << 24 | 1 << 25 } else { 512 | 4096 } | if self.right_to_left { 2 } else { 0 } | if self.reduces_motion { 4 } else { 0 } | if self.is_fixture { 256 } else { 0 };
        let [width, height] = self.size.map(Input::Double);
        [width, height, Input::Double(self.time), Input::Int(1), Input::Int(1), Input::Int(flags), Input::Null, Input::Int(0)]
    }

    pub(super) fn events(&self, [x, y]: [f64; 2], events: &[&[Input<'_>]]) -> (u8, Vec<String>) {
        let rows: Vec<_> = events.iter().map(|event| Input::List(event)).collect();
        let at = [Input::Double(x), Input::Double(y), Input::Int(0), Input::Bool(true)];
        let packet = packet(b"LPI1", &[Input::List(&self.surface()), Input::List(&[]), Input::List(&at), Input::List(&rows)]);
        let answer = interaction::dispatch(self.id, Some(&packet));
        assert_eq!(answer.state, crate::DONE, "{events:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        let (data, start) = data.split_last_chunk().unwrap();
        (data[4], Reply(&data[u32::from_le_bytes(*start) as usize..]).emitted())
    }

    pub(super) fn touch(&self, kind: i64, [x, y]: [f64; 2], rest: &[Input<'_>]) -> Vec<String> {
        self.events([x, y], &[&[&[Input::Int(kind), Input::Double(x), Input::Double(y)], rest].concat()]).1
    }

    pub(super) fn wheel(&self, at: [f64; 2], dx: f64, dy: f64) -> Vec<String> {
        self.touch(3, at, &[Input::Double(dx), Input::Double(dy), Input::Int(0), Input::Int(0), Input::Bool(true), Input::Int(0), Input::Bool(true)])
    }

    pub(super) fn hover(&self, at: [f64; 2]) -> Vec<String> {
        self.touch(2, at, &[Input::Null, Input::Bool(false)])
    }

    pub(super) fn press(&self, at: [f64; 2]) -> Vec<String> {
        self.touch(0, at, &[Input::Int(1)])
    }

    pub(super) fn release(&self, at: [f64; 2]) -> Vec<String> {
        self.touch(1, at, &[Input::Null, Input::Bool(false)])
    }

    pub(super) fn click(&self, at: [f64; 2]) -> Vec<String> {
        [self.press(at), self.release(at)].concat()
    }

    pub(super) fn animate(&mut self, curve: Curve) {
        self.asked = Some(curve);
    }

    pub(super) fn set(&self, name: &str, value: Input<'_>) {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap_or_else(|| panic!("no state {name}"));
        let mut event = vec![Input::Int(0), Input::Int(slot as i64), value];
        let shape;
        if let Some(curve) = self.asked {
            let (kind, shape) = if let CurveKind::Spring { mass, stiffness, damping, spring_duration } = curve.kind {
                shape = [mass, stiffness, damping, spring_duration].map(Input::Double);
                ("spring", &shape[..])
            } else {
                ("easeOut", &[][..])
            };
            event.extend([Input::Int(11), Input::Double(curve.duration), Input::Double(curve.delay), Input::Text(kind), Input::List(shape)]);
        }
        self.ask(&[Input::Text("send"), Input::Double(self.time), Input::List(&event)]);
    }

    pub(super) fn place(&mut self) {
        use Input::{Bool, Int, List, Null, Text};
        self.asked = None;
        let options = [Bool(true), Bool(true), Bool(true), Int(250), Int(16384), Int(64), Bool(true), List(&[])];
        self.ask(&[Text("place"), List(&self.surface()), List(&options), List(&[]), List(&[]), Bool(true), Int(0), Null]);
    }

    pub(super) fn draw(&mut self, time: f64, changes: &[(&str, Input<'_>)]) -> Option<f64> {
        self.time = time;
        for &(name, value) in changes {
            self.set(name, value);
        }
        self.asked = None;
        let scrolls: Vec<_> = std::mem::take(&mut self.scrolls).into_iter().map(|(name, target)| {
            [Input::Int(self.instance(&name).into()), Input::Double(target - self.offset(&name))]
        }).collect();
        let scrolls: Vec<_> = scrolls.iter().map(|scroll| Input::List(scroll)).collect();
        self.ask(&[Input::Text("render"), Input::List(&self.surface()), Input::List(&scrolls)]);
        self.wake()
    }

    pub(super) fn wear(&self, colors: &[(&str, [f64; 4])]) {
        let colors: Vec<_> = colors.iter().map(|(name, color)| (*name, color.map(Input::Double))).collect();
        let colors: Vec<_> = colors.iter().map(|(name, color)| (*name, Input::List(color))).collect();
        self.ask(&[Input::Text("theme"), Input::Record(&colors), Input::Null]);
    }

    pub(super) fn wake(&self) -> Option<f64> {
        let wake = query(self.id, &[Input::Text("frameWake"), Input::Double(self.time)]).unwrap();
        (!wake.is_empty()).then(|| Reply(&wake).number())
    }

    pub(super) fn due(&self) -> Option<f64> {
        let wake = query(self.id, &[Input::Text("nextWake"), Input::Double(self.time)]).unwrap();
        (!wake.is_empty()).then(|| Reply(&wake).number())
    }

    pub(super) fn drawn_until(&mut self, time: f64, changes: &[(&str, Input<'_>)]) -> Option<f64> {
        self.draw(time, changes);
        self.due()
    }

    /// The first loop that the renderer plays by itself, as it paints it at this time.
    pub(super) fn played(&self, time: f64) -> Option<Leaf> {
        self.page(|live| {
            let scene = live.page.snapshot().unwrap().display.drawing().unwrap();
            (0..scene.commands.len()).find_map(|at| match scene.playing_at(at) {
                Some((_, start, Playing::Leaf(leaf))) => leaf.sample(time - start),
                _ => None,
            })
        })
    }

    pub(super) fn instance(&self, name: &str) -> u32 {
        self.page(|live| live.page.named_instance(name)).unwrap_or_else(|| panic!("no view {name}"))
    }

    pub(super) fn identity(&self, name: &str) -> u64 {
        let at = self.instance(name) as usize;
        self.page(|live| live.page.session().instances()[at].identity.0)
    }

    pub(super) fn element(&self, name: &str) -> u32 {
        let at = self.instance(name) as usize;
        self.page(|live| live.page.snapshot().unwrap().layout.element(at).unwrap())
    }

    pub(super) fn value(&self, name: &str) -> String {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap_or_else(|| panic!("no state {name}"));
        self.page(|live| live.page.session().values().text(live.page.session().state()[slot]).unwrap())
    }

    pub(super) fn offset(&self, name: &str) -> f64 {
        let at = self.instance(name) as usize;
        self.page(|live| {
            let layout = live.page.snapshot().unwrap().layout;
            let (e, tree) = (layout.element(at).unwrap(), &layout.layout.tree);
            if tree.n(e).kind == Kind::HScroll { tree.offset(e).x } else { tree.offset(e).y }
        })
    }

    pub(super) fn sticks(&self, name: &str) -> bool {
        let at = self.instance(name) as usize;
        self.page(|live| {
            let layout = live.page.snapshot().unwrap().layout;
            layout.layout.tree.sticks_to_bottom(layout.element(at).unwrap())
        })
    }

    pub(super) fn scroll(&mut self, name: &str, target: f64) {
        self.scrolls.push((name.to_owned(), target));
    }

    pub(super) fn art(&self) -> Vec<Picture> {
        let data = query(self.id, &[Input::Text("presentedArt")]).unwrap();
        let (mut r, mut pictures) = (Reply(&data), Vec::new());
        while !r.0.is_empty() {
            let name = r.text();
            let [a, b, c, d, tx, ty, width, height, opacity] = r.numbers();
            r.byte();
            let frame = Affine { a, b, c, d, tx, ty }.bounds(Frame { x: 0., y: 0., width, height });
            pictures.push(Picture { name, alpha: (opacity * 1000.).round() / 1000., frame });
        }
        pictures
    }

    pub(super) fn pictures(&self) -> BTreeMap<String, Frame> {
        let mut pictures = BTreeMap::new();
        for Picture { name, frame, .. } in self.art() {
            assert_eq!(pictures.insert(name.clone(), frame), None, "{name}");
        }
        pictures
    }
}

#[test]
fn an_update_without_a_curve_eases_out() {
    for (progress, value) in [(0.1, 0.16057215423753346), (0.25, 0.37813813082510966), (0.5, 0.6846431874274606), (0.75, 0.9065353492811752)] {
        within(eased(progress), value, 1e-12);
    }
}

fn shader_fill_wakes(modifier: &str) -> bool {
    let mut stage = Stage::open(&format!(r#"ZStack {{ MetalView("blob", "red", [7], animated: true).frame(width: 60, height: 60){modifier} }}.frame(width: 200, height: 200)"#));
    stage.draw(0., &[]);
    !query(stage.id, &[Input::Text("nextWake")]).unwrap().is_empty()
}

#[test]
fn shader_fill_outside_the_window_is_idle() {
    assert!(shader_fill_wakes(""));
    assert!(shader_fill_wakes(".offset(x: 120)"));
    assert!(shader_fill_wakes(".offset(x: 135).blur(8)"));
    assert!(!shader_fill_wakes(".offset(x: 135)"));
}

#[test]
fn shader_fill_scaled_to_zero_is_idle() {
    assert!(!shader_fill_wakes(".scale(0)"));
}

#[test]
fn profile_gift_keeps_the_selected_date() {
    use Input::{Bool, Double, Int, Null, Text};
    let rows = "for n in range(1) key n { Rect().frame(height: 2) }.onMove { }";
    for tail in ["", r#"else { Rect().frame(width: 40, height: 20).onTap { }.preservesTextSelectionOnPress("daté") }"#, rows] {
        let stage = Stage::ready(&format!(r#"state date = true
            state show = true
            on key(name) {{ show = false; emit("key") }}
            VStack(spacing: 0) {{
                Text("A St").selectable().id(date ? "daté" : "note")
                Rect().frame(width: 40, height: 20).onTap {{ emit("gift") }}
                    .onPress {{ if pressed {{ date = !date }} }}.preservesTextSelectionOnPress("daté")
                Text("Note").selectable().id("other")
                Rect().frame(width: 40, height: 20).tapOnPress().onTap {{ date = !date; emit("tap") }}.preservesTextSelectionOnPress("daté")
                if show {{ Rect().frame(width: 40, height: 20).onTap {{ emit("plain") }} }} {tail}
            }}"#));
        stage.page(|live| live.display_link = true);
        let selected = || super::program::selected_text(stage.id);
        if tail != rows {
            stage.touch(0, [85., 60.], &[Int(2)]);
            stage.release([85., 60.]);
            assert_eq!(selected().as_deref(), Some("A"));
            assert_eq!(stage.events([85., 136.], &[&[Int(4), Text("right")], &[Int(0), Double(85.), Double(136.), Int(1)]]).1, ["key"]);
            assert_eq!(selected(), None);
            continue;
        }
        for (text, button, tap, kept) in [(60., 80., "gift", Some("A")), (60., 80., "gift", None), (60., 136., "plain", None), (96., 80., "gift", None)] {
            let (x, y) = (Double(85.), Double(text));
            let up = [Int(1), x, y, Null, Bool(false)];
            assert!(stage.events([85., button], &[&[Int(0), x, y, Int(2)], &up, &[Int(0), x, Double(button), Int(1)]]).1.is_empty());
            assert_eq!(stage.release([85., button]), [tap]);
            assert_eq!(selected().as_deref(), kept);
        }
        for (y, kept) in [(80., None), (80., Some("A")), (116., None), (116., Some("A"))] {
            stage.touch(0, [85., 60.], &[Int(2)]);
            assert_eq!(selected().as_deref(), Some("A"));
            if y == 116. { stage.release([85., 60.]); }
            assert_eq!(stage.press([85., y]), if y == 116. { vec!["tap"] } else { vec![] });
            stage.touch(6, [111., 60.], &[Double(4.)]);
            assert_eq!(selected().as_deref(), kept);
            stage.release([111., 60.]);
        }
    }
}

#[test]
fn profile_address_menu_offers_a_word_but_never_the_whole_address() {
    use Input::{Double, Text};
    for (rule, beside) in [("", (0, "A St")), (".selectionOnlyTextMenu()", (8, "")), (".selectionOnlyTextMenu(false)", (0, "A St"))] {
        let stage = Stage::ready(&format!(r#"Text("A St").selectable().onLink {{ emit("link") }}{rule}"#));
        stage.page(|live| live.display_link = true);
        let menu = |x| query(stage.id, &[Text("textMenuAt"), Double(x), Double(8.)]).unwrap();
        let blank = menu(38.);
        let mut reply = Reply(&blank);
        assert_eq!((reply.count(), reply.byte(), reply.text()), (0, 0, String::new()));
        assert_eq!(reply.count(), 0);
        for _ in 0..reply.count() { reply.count(); }
        assert_eq!((reply.byte(), reply.text().as_str()), beside, "{rule}");
        assert_eq!(super::program::selected_text(stage.id), None);
        menu(23.);
        assert_eq!(super::program::selected_text(stage.id).as_deref(), Some("St"), "{rule}");
        let held = menu(38.);
        let mut reply = Reply(&held);
        assert_eq!((reply.count(), reply.byte(), reply.text()), (0, 0, String::new()));
        for _ in 0..2 { assert_eq!([(); 3].map(|()| reply.count()), [2, 2, 2]); }
        assert_eq!((reply.byte() & 8, reply.text().as_str()), (beside.0, "St"), "{rule}");
    }
}

#[test]
fn a_host_resize_sets_only_declared_size_slots_before_another_draw() {
    use Input::{Double, Int, List, Null, Text};
    for (meta, expected) in [
        ("meta widthState = \"width\"\nmeta heightState = \"height\"", ["360", "500"]),
        ("meta widthState = \"width\"", ["360", "640"]),
        ("meta heightState = \"height\"", ["600", "500"]),
        ("meta widthState = \"missing\"\nmeta heightState = 3", ["600", "640"]),
        ("", ["600", "640"]),
    ] {
        let source = format!("{meta}\nstate width = 600\nstate height = 640\nRect()");
        let stage = Stage::open(&source);
        stage.ask(&[Text("send"), Double(0.), List(&[Int(0), Null, Double(360.75), Double(500.5)])]);
        assert_eq!([stage.value("width"), stage.value("height")], expected, "{meta}");
    }
}

#[test]
fn desktop_kept_size_slots_change_on_the_first_resize() {
    let source = r#"
        meta widthState = "width"
        meta heightState = "height"
        state width = 600
        state height = 640
        VStack { Rect().frame(width: width / 2, height: 10).id("bar") }
    "#;
    for (keep, slots, width) in [(true, ["600", "640"], 300.), (false, ["360", "500"], 180.)] {
        let mut stage = Stage::open(source);
        stage.size = [360., 500.];
        if keep {
            assert_eq!(query(stage.id, &[Input::Text("keepViewSize"), Input::Int(360), Input::Int(500)]).unwrap(), [1]);
        }
        stage.draw(0., &[]);
        assert_eq!([stage.value("width"), stage.value("height")], slots);
        assert_eq!(stage.look("bar").frame.width, width);
        stage.size = [320., 500.];
        stage.draw(0., &[]);
        assert_eq!([stage.value("width"), stage.value("height")], ["320", "500"]);
    }
}
