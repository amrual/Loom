use loom_render::text::{editor::*, line_fit::Reading};
use loom_runtime::{controls::Point, model::Frame};
use loom_strings::characters;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Arc, LazyLock},
};

const RECORD: &str = include_str!("editor_text_kit.txt");
const ITEM: &str = "\u{fffc}";
const LAID: Attachment = Attachment {
    width: 20.,
    height: 24.5,
    offset: 3.3,
};
const TYPED: Attachment = Attachment {
    width: 18.,
    height: 18.,
    offset: 4.,
};

#[derive(Default)]
struct Letters {
    font: usize,
    usual: f64,
    beside: Vec<(String, String, f64)>,
}

#[derive(Default)]
struct Table {
    fonts: Vec<Arc<Font>>,
    letters: HashMap<String, Letters>,
    pieces: HashMap<String, Vec<Letter>>,
    breaks: HashSet<String>,
    orders: HashMap<String, Vec<Reading>>,
}

fn plain(text: &str) -> String {
    let mut result = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        result.push(match letter {
            '\\' => match letters.next().unwrap() {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'o' => '\u{fffc}',
                other => other,
            },
            other => other,
        });
    }
    result
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or_else(|_| panic!("{text:?}"))
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(' ')
        .flat_map(|part| {
            let (value, times) = part.split_once('*').unwrap_or((part, "1"));
            vec![number(value); times.parse().unwrap()]
        })
        .collect()
}

fn frame(text: &str) -> Option<Frame> {
    let numbers = (text != "-").then(|| numbers(text))?;
    let [x, y, width, height] = numbers[..] else {
        panic!("{text}")
    };
    Some(Frame {
        x,
        y,
        width,
        height,
    })
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut table = Table::default();
    for line in RECORD.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "font" => table.fonts.push(Arc::new(Font {
                face: fields[1].into(),
                family: fields[2].into(),
                size: 13.,
                ascender: number(fields[3]),
                descender: number(fields[4]),
                leading: number(fields[5]),
                ..Font::default()
            })),
            "letter" => {
                let beside = fields[4..]
                    .chunks(3)
                    .map(|one| (plain(one[0]), plain(one[1]), number(one[2])));
                let letters = Letters {
                    font: fields[1].parse().unwrap(),
                    usual: number(fields[3]),
                    beside: beside.collect(),
                };
                table.letters.insert(plain(fields[2]), letters);
            }
            "piece" => {
                let letters = fields[3..]
                    .iter()
                    .enumerate()
                    .map(|(start, advance)| Letter {
                        start,
                        length: 1,
                        advance: number(advance),
                        color: false,
                    });
                table.pieces.insert(fields[2].into(), letters.collect());
            }
            "break" => table
                .breaks
                .extend(fields[1..].iter().map(|pair| plain(pair))),
            "order" => {
                let mut parts = fields[2].split(' ');
                let paragraph = parts.next().unwrap().parse().unwrap();
                let readings = parts.map(|part| {
                    let (end, level) = part.split_once(':').unwrap();
                    let [end, level] = [end, level].map(|number| number.parse().unwrap());
                    Reading {
                        end,
                        level,
                        paragraph,
                    }
                });
                table.orders.insert(plain(fields[1]), readings.collect());
            }
            _ => {}
        }
    }
    table
});

thread_local! {
    static SHAPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CUT: Cell<(usize, Range<usize>)> = const { Cell::new((usize::MAX, 0..0)) };
}

fn shape(text: &str, paragraph: ParagraphStyle, item: Attachment) -> Vec<Styled> {
    let styles = styled(text, paragraph, item);
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut at = 0;
    let mut pieces = vec![String::new()];
    let mut last: Option<&Arc<Style>> = None;
    for (length, style) in &styles {
        let letter = String::from_utf16(&units[at..at + length]).unwrap();
        at += length;
        let joined = last.is_some_and(|last| Arc::ptr_eq(&last.font, &style.font));
        if letter == ITEM || letter.starts_with(['\n', '\r']) || !joined {
            pieces.push(String::new());
        }
        if letter == ITEM || letter.starts_with(['\n', '\r']) {
            last = None;
        } else {
            pieces.last_mut().unwrap().push_str(&letter);
            last = Some(style);
        }
    }
    SHAPED.set(pieces);
    styles
}

fn letters(text: &str, font: &Font, _: f64) -> Vec<Letter> {
    SHAPED.with_borrow(|pieces| {
        if pieces.iter().any(|piece| piece == text) {
            return widths(text, font);
        }
        let (last, before) = CUT.take();
        let places = pieces.iter().enumerate().flat_map(|(index, piece)| {
            let starts = (0..piece.len()).filter(|&at| piece.is_char_boundary(at));
            starts
                .filter(|&at| piece[at..].starts_with(text))
                .map(move |at| (index, at..at + text.len()))
        });
        let cut = places.min_by_key(|(index, place)| match index == &last {
            true if place.start == before.end => 0,
            true if place.start == before.start => 1,
            _ if place.end == pieces[*index].len() => 2,
            _ if place.start == 0 => 3,
            _ => 4,
        });
        let Some((index, place)) = cut else {
            return widths(text, font);
        };
        let (piece, at) = (&pieces[index], place.start);
        CUT.set((index, place));
        let start = piece[..at].encode_utf16().count();
        let end = start + text.encode_utf16().count();
        let inside = widths(piece, font)
            .into_iter()
            .filter(|letter| (start..end).contains(&letter.start));
        inside
            .map(|letter| Letter {
                start: letter.start - start,
                ..letter
            })
            .collect()
    })
}

fn widths(text: &str, font: &Font) -> Vec<Letter> {
    if let Some(piece) = TABLE.pieces.get(text) {
        return piece.clone();
    }
    let parts: Vec<_> = characters(text).collect();
    let mut start = 0;
    let beside = |at: Option<usize>| at.and_then(|at| parts.get(at)).copied().unwrap_or("");
    (0..parts.len())
        .map(|at| {
            let length = parts[at].encode_utf16().count();
            let known = TABLE.letters.get(parts[at]);
            assert!(
                known.is_some_and(|known| TABLE.fonts[known.font].face == font.face),
                "no width of {:?} in {text:?}",
                parts[at]
            );
            let (known, before, after) = (
                known.unwrap(),
                beside(at.checked_sub(1)),
                beside(Some(at + 1)),
            );
            let special = known.beside.iter().find(|(one, other, _)| {
                (one == "*" || one == before) && (other == "*" || other == after)
            });
            start += length;
            Letter {
                start: start - length,
                length,
                advance: special.map_or(known.usual, |special| special.2),
                color: false,
            }
        })
        .collect()
}

fn breaks(text: &str) -> Vec<isize> {
    let parts: Vec<_> = characters(text).collect();
    let mut end = 0;
    let ends = parts.windows(2).filter_map(|pair| {
        end += pair[0].encode_utf16().count() as isize;
        TABLE.breaks.contains(&pair.concat()).then_some(end)
    });
    ends.collect()
}

fn readings(text: &str) -> Vec<Reading> {
    let known = TABLE.orders.get(text).cloned();
    let turns = text
        .chars()
        .any(|letter| ('\u{590}'..='\u{8ff}').contains(&letter));
    assert!(known.is_some() || !turns, "no order of {text:?}");
    known.unwrap_or_default()
}

fn install() {
    _ = HOST.set(Host {
        letters,
        breaks,
        readings,
    });
}

fn styled(text: &str, paragraph: ParagraphStyle, item: Attachment) -> Vec<Styled> {
    let arabic = |letter: &str| {
        letter
            .chars()
            .all(|letter| ('\u{620}'..='\u{64a}').contains(&letter))
    };
    let of_arabic = TABLE
        .fonts
        .iter()
        .position(|font| font.face.contains("Arabic"));
    characters(text)
        .map(|letter| {
            let font = match TABLE.letters.get(letter) {
                _ if arabic(letter) => of_arabic.unwrap(),
                known => known.map_or(0, |known| known.font),
            };
            let attachment = (letter == ITEM).then_some(item);
            let style = Style {
                font: TABLE.fonts[font].clone(),
                paragraph,
                attachment,
                ..Style::default()
            };
            (letter.encode_utf16().count(), Arc::new(style))
        })
        .collect()
}

fn opened(width: f64, padding: f64) -> Layout {
    let plain = TABLE.fonts[0].clone();
    let mut layout = Layout::new(Settings {
        width,
        padding,
        plain: Arc::new(Font {
            face: "Helvetica".into(),
            family: "Helvetica".into(),
            size: 12.,
            ascender: 9.24,
            descender: -2.76,
            ..Font::default()
        }),
        ..Settings::default()
    });
    let height = Layout::typed_height(&plain);
    layout.typing = Typing {
        style: Arc::new(Style {
            font: plain,
            ..Style::default()
        }),
        height,
        line_height: height,
        caret_width: 1.,
    };
    layout
}

struct Wrong(Vec<String>);

impl Wrong {
    fn number(&mut self, one: f64, other: f64, accuracy: f64, note: impl Fn() -> String) {
        if (one - other).abs() > accuracy {
            self.0.push(format!("{}: {one}, TextKit {other}", note()));
        }
    }

    fn frame(&mut self, one: &Frame, other: &Frame, note: &str) {
        for (name, one, other) in [
            ("left", one.x, other.x),
            ("top", one.y, other.y),
            ("right", one.x + one.width, other.x + other.width),
            ("bottom", one.y + one.height, other.y + other.height),
        ] {
            self.number(one, other, 0.05, || format!("{note} {name}"));
        }
    }
}

struct Row {
    text: String,
    gap: f64,
    height: f64,
    used: Option<Frame>,
    x: Vec<f64>,
    y: Vec<f64>,
}

#[derive(Default)]
struct Round {
    padding: f64,
    justified: bool,
    ruled: bool,
    paragraph: ParagraphStyle,
    x: f64,
    width: f64,
    rows: Vec<Row>,
}

fn rules(length: usize) -> Rules {
    let plain = Room {
        x: 9.,
        width: -24.,
        ..Room::default()
    };
    Rules {
        plain,
        first: Room {
            before: 4.,
            after: 7.,
            ..plain
        },
        following: plain,
        blocks: (0..=length).step_by(3).map(|at| at..at + 2).collect(),
    }
}

fn compare(name: &str, accuracy: f64) {
    install();
    let mut lines = RECORD
        .lines()
        .skip_while(|line| *line != format!("set\t{name}"));
    let (mut round, mut layout, mut wrong) =
        (Round::default(), Layout::default(), Wrong(Vec::new()));
    let (mut rounds, mut steps, mut places) = (0, 0, 0);
    lines.next();
    for line in lines.take_while(|line| !line.starts_with("set\t")) {
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "round" => {
                let [width, padding, indent, x, rect] =
                    [1, 2, 4, 6, 7].map(|at| number(fields[at]));
                let alignment = match fields[3] {
                    "center" => Edge::Center,
                    "right" => Edge::Right,
                    _ => Edge::Natural,
                };
                let justified = fields[3] == "justified";
                round = Round {
                    padding,
                    justified,
                    ruled: fields[5] == "1",
                    paragraph: ParagraphStyle {
                        alignment,
                        justified,
                        indent,
                        first_indent: indent * 1.5,
                        ..ParagraphStyle::default()
                    },
                    x,
                    width: rect,
                    rows: Vec::new(),
                };
                layout = opened(width, round.padding);
                rounds += 1;
            }
            "row" => {
                let used = (!round.justified).then(|| Frame {
                    x: number(fields[4]),
                    y: number(fields[5]),
                    width: number(fields[6]),
                    height: number(fields[7]),
                });
                let list = |at: usize| fields.get(at).map_or(Vec::new(), |text| numbers(text));
                round.rows.push(Row {
                    text: plain(fields[1]),
                    gap: number(fields[2]),
                    height: number(fields[3]),
                    used,
                    x: list(8),
                    y: list(9),
                });
            }
            "step" => {
                let [start, end] = [1, 2].map(|at| fields[at].parse::<usize>().unwrap());
                let shown: Vec<_> = fields[3]
                    .split(' ')
                    .map(|row| &round.rows[row.parse::<usize>().unwrap()])
                    .collect();
                let text: String = shown.iter().map(|row| row.text.as_str()).collect();
                let units: Vec<u16> = text.encode_utf16().collect();
                let old = layout.text().len();
                let put = start..end + units.len() - old;
                let all = shape(&text, round.paragraph, LAID);
                let mut at = 0;
                let styles = all.into_iter().filter(|(length, _)| {
                    at += length;
                    put.contains(&(at - length))
                });
                layout.replace(start..end, &units[put.clone()], styles.collect::<Vec<_>>());
                assert_eq!(layout.text().units(), units);
                if round.ruled {
                    let settings = layout.settings().clone();
                    layout.set(Settings {
                        rules: Some(rules(units.len())),
                        ..settings
                    });
                }
                let (mut at, mut bottom) = (0, 0.);
                for (index, row) in shown.iter().enumerate() {
                    let note = format!("{name} round {rounds} step {steps} line {index}");
                    let mine = layout.line(at);
                    let end = at + row.text.encode_utf16().count();
                    if mine.range != (at..end) {
                        wrong
                            .0
                            .push(format!("{note}: {:?}, TextKit {:?}", mine.range, at..end));
                        break;
                    }
                    let rect = Frame {
                        x: round.x,
                        y: bottom + row.gap,
                        width: round.width,
                        height: row.height,
                    };
                    wrong.frame(&mine.rect, &rect, &note);
                    if let Some(used) = row.used {
                        let used = Frame {
                            y: rect.y + used.y,
                            ..used
                        };
                        wrong.frame(&mine.used, &used, &format!("{note} used"));
                        assert_eq!([row.x.len(), row.y.len()], [end - at; 2]);
                        for unit in at..end {
                            let (place, local) = (layout.glyph(unit), unit - at);
                            wrong.number(place.x, row.x[local], accuracy, || {
                                format!("{note} x of {local} in {:?}", row.text)
                            });
                            wrong.number(place.y, row.y[local], 0.05, || {
                                format!("{note} y of {local} in {:?}", row.text)
                            });
                            places += 1;
                        }
                    }
                    (at, bottom) = (end, rect.y + rect.height);
                }
                let used = frame(fields[4]).unwrap();
                wrong.frame(
                    &layout.used().unwrap(),
                    &used,
                    &format!("{name} round {rounds} step {steps} whole"),
                );
                if let Some(extra) = frame(fields[5]) {
                    wrong.frame(
                        &layout.last_empty_line(),
                        &extra,
                        &format!("{name} round {rounds} step {steps} last"),
                    );
                }
                steps += 1;
            }
            _ => {}
        }
    }
    assert_eq!((rounds, steps), (20, 60));
    assert!(places > 3_000, "{places}");
    let few = wrong
        .0
        .iter()
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        wrong.0.is_empty(),
        "{} of {places} places differ\n{few}",
        wrong.0.len()
    );
}

#[test]
fn latin_russian_and_emoji_sit_where_the_layout_manager_puts_them() {
    compare("latin", 0.05);
}

#[test]
fn tabs_stop_where_the_layout_manager_puts_them() {
    compare("tabs", 0.05);
}

#[test]
fn ideographs_sit_where_the_layout_manager_puts_them() {
    compare("wide", 0.05);
}

#[test]
fn arabic_and_hebrew_sit_where_the_layout_manager_puts_them() {
    compare("bidi", 1.);
}

#[test]
fn a_host_moves_lines_as_it_does_with_the_layout_manager() {
    compare("ruled", 0.05);
}

#[test]
fn a_box_narrower_than_a_letter_holds_a_letter_and_its_spaces_per_line() {
    install();
    let mut boxes = 0;
    for line in RECORD.lines().filter(|line| line.starts_with("box\t")) {
        let fields: Vec<_> = line.split('\t').collect();
        let (text, used) = (plain(fields[3]), frame(fields[5]).unwrap());
        let width = number(fields[1]);
        let mut layout = opened(width, number(fields[2]));
        let units: Vec<u16> = text.encode_utf16().collect();
        layout.replace(0..0, &units, shape(&text, ParagraphStyle::default(), LAID));
        let mut start = 0;
        for end in fields[4].split(' ').map(|end| end.parse().unwrap()) {
            for at in start..end {
                assert_eq!(layout.line(at).range, start..end, "{line} {at}");
            }
            start = end;
        }
        assert_eq!(start, units.len());
        let mine = layout.used().unwrap();
        let mut wrong = Wrong(Vec::new());
        wrong.number(mine.width.min(width), used.width, 0.05, || line.into());
        wrong.number(mine.height, used.height, 0.05, || line.into());
        assert!(wrong.0.is_empty(), "{}", wrong.0.join("\n"));
        boxes += 1;
    }
    assert_eq!(boxes, 5);
}

fn moved_name(names: &[&str], kind: &str) -> Option<String> {
    let kind: usize = kind.parse().unwrap();
    Some(names[kind.checked_sub(1)?].into())
}

fn aligned(text: &str, told: &str) -> Vec<(usize, Edge)> {
    let edge = |is_right: bool| if is_right { Edge::Right } else { Edge::Natural };
    text.split_inclusive(['\n', '\r'])
        .enumerate()
        .map(|(at, paragraph)| {
            let is_right = told.chars().nth(at).map_or_else(
                || loom_runtime::controls::tooltip::starts_right_to_left(paragraph),
                |told| told == 'r',
            );
            (paragraph.encode_utf16().count(), edge(is_right))
        })
        .collect()
}

struct Played {
    editor: Editor,
    selection: Selection,
    aligns: bool,
    used: Frame,
}

impl Played {
    fn new(width: f64, aligns: bool) -> Self {
        let mut editor = Editor::new(opened(width, 0.));
        editor.editing.mac = true;
        Self {
            editor,
            selection: Selection::default(),
            aligns,
            used: Frame::default(),
        }
    }

    fn text(&self) -> String {
        let text = self.editor.layout.text();
        text.string(0..text.len())
    }

    fn change(&mut self, changes: &[(Range<usize>, String)], told: &str, typed: Edge) {
        let mut units = self.editor.layout.text().units().to_vec();
        for (range, new) in changes {
            units.splice(range.clone(), new.encode_utf16());
        }
        let whole = String::from_utf16(&units).unwrap();
        let mut styles = Vec::new();
        let plain = shape(&whole, ParagraphStyle::default(), TYPED);
        let mut plain = plain.into_iter();
        let edges = if self.aligns {
            aligned(&whole, told)
        } else {
            vec![(units.len(), Edge::Natural)]
        };
        for (length, alignment) in &edges {
            let mut left = *length;
            while left > 0 {
                let (count, style) = plain.next().unwrap();
                left -= count;
                let paragraph = ParagraphStyle {
                    alignment: *alignment,
                    ..ParagraphStyle::default()
                };
                styles.push((
                    count,
                    Arc::new(Style {
                        paragraph,
                        ..(*style).clone()
                    }),
                ));
            }
        }
        let within = |range: Range<usize>| {
            let mut end = 0;
            let found = styles.iter().filter(move |style| {
                end += style.0;
                range.contains(&(end - style.0))
            });
            found.cloned().collect::<Vec<_>>()
        };
        let layout = &mut self.editor.layout;
        if let [(range, new)] = changes {
            let put = range.start..range.start + new.encode_utf16().count();
            layout.replace(range.clone(), &units[put.clone()], within(put));
        } else if !changes.is_empty() {
            layout.replace(0..layout.text().len(), &units, styles.clone());
        }
        let mut start = 0;
        for (length, alignment) in edges {
            let range = start..start + length;
            start = range.end;
            let is_stale = |style: &Arc<Style>| style.paragraph.alignment != alignment;
            if range
                .clone()
                .any(|at| layout.text().style(at).is_some_and(is_stale))
            {
                layout.replace(range.clone(), &units[range.clone()], within(range));
            }
        }
        let paragraph = ParagraphStyle {
            alignment: typed,
            ..ParagraphStyle::default()
        };
        layout.typing.style = Arc::new(Style {
            paragraph,
            ..(*layout.typing.style).clone()
        });
    }
}

fn is_empty_line_after_a_line_on_the_right(layout: &Layout, at: usize) -> bool {
    let text = layout.text().string(0..layout.text().len());
    let (mut start, mut lines) = (0, Vec::new());
    for line in text.split_inclusive(['\n', '\r']) {
        lines.push((start, line.trim_end_matches(['\n', '\r'])));
        start += line.encode_utf16().count();
    }
    let own = lines.partition_point(|line| line.0 <= at).saturating_sub(1);
    let has_letters = |line: &str| loom_runtime::controls::tooltip::strong_direction(line).is_some();
    let above = lines[..own].iter().rev().find(|line| has_letters(line.1));
    lines[own].1.is_empty()
        && above.is_some_and(|line| layout.text().style(line.0).is_some_and(|style| style.paragraph.alignment == Edge::Right))
}

fn play(name: &str, accuracy: f64, apart: &[(usize, &str)]) {
    install();
    let names: Vec<_> = RECORD
        .lines()
        .find_map(|line| line.strip_prefix("names\t"))
        .unwrap()
        .split('\t')
        .collect();
    let mut lines = RECORD
        .lines()
        .skip_while(|line| *line != format!("set\ttyped {name}"));
    lines.next();
    let mut played = Played::new(0., false);
    let mut wrong = Wrong(Vec::new());
    let (mut rounds, mut steps) = (0, 0);
    let [mut moves, mut deletions, mut presses] = [0; 3];
    let mut differing: Vec<(usize, String)> = Vec::new();
    let is_free = |at: &str| {
        at.split(' ')
            .map(|part| part.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
    };
    for line in lines.take_while(|line| !line.starts_with("set\t")) {
        let fields: Vec<_> = line.split('\t').collect();
        let field = |at: usize| fields.get(at).copied().unwrap_or_default();
        if fields[0] == "round" {
            played = Played::new(number(fields[1]), name != "latin");
            rounds += 1;
            continue;
        }
        steps += 1;
        let before = wrong.0.len();
        let note = format!("{name} round {rounds} step {steps} in {:?}", played.text());
        let parts: Vec<_> = field(2)
            .split(' ')
            .filter(|part| !part.is_empty())
            .collect();
        let changes: Vec<_> = parts
            .chunks(3)
            .map(|one| {
                let start: usize = one[0].parse().unwrap();
                let new = if one[2] == "\\e" {
                    String::new()
                } else {
                    plain(&one[2].replace("\\s", " "))
                };
                (start..start + one[1].parse::<usize>().unwrap(), new)
            })
            .collect();
        let to = is_free(field(3));
        let expected = (to[0] as usize, to[1] as usize, to[2] != 0.);
        let mut goal = None;
        if let Some(command) = moved_name(&names, field(1)) {
            if command.starts_with("move") {
                let found = played
                    .editor
                    .moved(
                        &played.selection,
                        &command,
                        160.,
                        &Words::Dictionary(|_| Vec::new()),
                    )
                    .unwrap();
                goal = found.goal;
                moves += 1;
                if (found.anchor, found.head, found.upstream) != expected {
                    wrong.0.push(format!(
                        "{note} {command} from {:?}: {found:?}, TextKit {expected:?}",
                        played.selection
                    ));
                }
            } else {
                let found =
                    played
                        .editor
                        .erased(&played.selection, &command, &Words::Dictionary(|_| Vec::new()));
                let found = found.filter(|range| !range.is_empty());
                deletions += 1;
                let mut left = played.editor.layout.text().units().to_vec();
                let mut kept = left.clone();
                if let Some(range) = &found {
                    left.drain(range.clone());
                }
                for (range, new) in &changes {
                    kept.splice(range.clone(), new.encode_utf16());
                }
                if left != kept {
                    wrong.0.push(format!(
                        "{note} {command} from {:?}: {found:?}, TextKit {changes:?}",
                        played.selection
                    ));
                }
            }
        }
        let typed = if field(7) == "r" {
            Edge::Right
        } else {
            Edge::Natural
        };
        played.change(&changes, field(6), typed);
        played.selection = Selection {
            anchor: expected.0,
            head: expected.1,
            upstream: expected.2,
            goal,
        };
        let layout = &mut played.editor.layout;
        for press in fields.iter().skip(8) {
            let press = is_free(press);
            let point = Point {
                x: press[0],
                y: press[1],
            };
            let hit = layout.pick(point);
            let mine = [hit.index, hit.upstream.into(), hit.character];
            presses += 1;
            if mine.map(|value| value as f64) != press[2..] {
                wrong.0.push(format!(
                    "{note} press at {point:?}: {mine:?}, TextKit {:?}",
                    &press[2..]
                ));
            }
        }
        let caret = layout.caret_frame(expected.1, expected.2);
        let place = is_free(field(4));
        let after = format!("{note} caret after {changes:?} at {}", expected.1);
        let (y, height) = if let [start, end, x, y, height] = place[..] {
            let at = expected.1.min(layout.text().len() - 1);
            let row = layout.line(at).range;
            if row != (start as usize..end as usize) {
                wrong
                    .0
                    .push(format!("{after}: line {row:?}, TextKit {start}..{end}"));
            }
            let x = if is_empty_line_after_a_line_on_the_right(layout, at) { layout.settings().width } else { x };
            wrong.number(layout.glyph(at).x, x, accuracy, || {
                format!("{after} letter")
            });
            (y, height)
        } else {
            wrong.number(caret.x, place[0], accuracy, || format!("{after} x"));
            (place[1], place[2])
        };
        wrong.number(caret.y, y, 0.05, || format!("{after} top"));
        wrong.number(caret.height, height, 0.05, || format!("{after} height"));
        if let Some(used) = frame(if field(5).is_empty() { "-" } else { field(5) }) {
            played.used = used;
        }
        let used = layout.used().unwrap_or_default();
        wrong.number(used.height, played.used.height, 0.05, || {
            format!("{note} used height")
        });
        if wrong.0.len() > before {
            let found: Vec<_> = wrong.0[before..]
                .iter()
                .map(|message| message.strip_prefix(&note).unwrap_or(message))
                .collect();
            differing.push((steps, found.join("\n")));
        }
    }
    let few = wrong
        .0
        .iter()
        .take(12)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let apart: Vec<_> = apart
        .iter()
        .map(|(step, message)| (*step, (*message).to_owned()))
        .collect();
    assert_eq!(
        differing,
        apart,
        "{} differences in {steps} steps\n{few}",
        wrong.0.len()
    );
    assert_eq!(rounds, 12);
    assert!(steps > 900, "{steps}");
    assert!(
        moves > 150 && deletions > 50 && presses > 10,
        "{moves} {deletions} {presses}"
    );
}

#[test]
fn the_editor_moves_and_erases_as_over_the_layout_manager() {
    play("latin", 0.05, &[]);
}

#[test]
fn the_editor_moves_and_erases_in_aligned_paragraphs_as_over_the_layout_manager() {
    play("latin aligned", 0.05, &[]);
}

#[test]
fn the_editor_moves_and_erases_in_right_to_left_text_as_over_the_layout_manager() {
    let left_of_a_number_at_the_end = concat!(
        " moveLeftAndModifySelection: from Selection { anchor: 9, head: 9, upstream: false, goal: None }: ",
        "Selection { anchor: 9, head: 8, upstream: false, goal: None }, TextKit (9, 9, false)"
    );
    let inside_a_ligature = concat!(
        " moveRight: from Selection { anchor: 10, head: 10, upstream: false, goal: None }: ",
        "Selection { anchor: 8, head: 8, upstream: false, goal: None }, TextKit (9, 9, false)"
    );
    let a_word_split_by_another = concat!(
        " caret after [(55..55, \"مرحبا \")] at 61 letter: ",
        "25.761000000000003, TextKit 24.62"
    );
    let apart = [
        (31, left_of_a_number_at_the_end),
        (420, inside_a_ligature),
        (751, a_word_split_by_another),
    ];
    play("bidi", 1., &apart);
}

#[test]
fn the_editor_moves_and_erases_in_mixed_text_as_over_the_layout_manager() {
    play("both", 1., &[]);
}
