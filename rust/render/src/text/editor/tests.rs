mod flow;
mod direction;
mod selection;

use super::{lines::Paragraph, *};
use loom_runtime::{controls::Point, layout::host_text::HostTextStep, model::Frame};
use std::{ops::Range, sync::Arc};

const PLAIN: Words = Words::Dictionary(|_| Vec::new());

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 ^ (self.0 >> 29)
    }

    fn below(&mut self, bound: usize) -> usize {
        let bound = bound as u64;
        let mut wide = u128::from(self.next()) * u128::from(bound);
        while (wide as u64) < bound.wrapping_neg() % bound {
            wide = u128::from(self.next()) * u128::from(bound);
        }
        (wide >> 64) as usize
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

fn system(size: f64) -> Arc<Font> {
    Arc::new(Font {
        size,
        ascender: size * 0.967,
        descender: -size * 0.211,
        underline: -size * 0.1,
        thickness: size * 0.05,
        ..Font::default()
    })
}

fn style(size: f64) -> Style {
    Style {
        font: system(size),
        ..Style::default()
    }
}

#[derive(Clone, Default)]
struct Sample(Vec<(String, Style)>);

impl Sample {
    fn plain(text: &str, size: f64) -> Self {
        Self(vec![(text.into(), style(size))])
    }

    fn paragraph(text: &str, change: impl FnOnce(&mut ParagraphStyle)) -> Self {
        let mut style = style(13.);
        change(&mut style.paragraph);
        Self(vec![(text.into(), style)])
    }

    fn inline(width: f64, height: f64, offset: f64) -> Self {
        Self(vec![(
            "\u{fffc}".into(),
            Style {
                attachment: Some(Attachment {
                    width,
                    height,
                    offset,
                }),
                ..style(13.)
            },
        )])
    }

    fn joined(parts: impl IntoIterator<Item = Self>) -> Self {
        Self(parts.into_iter().flat_map(|part| part.0).collect())
    }

    fn random(random: &mut Random, words: usize, breaks: bool) -> Self {
        const LATIN: &[&str] = &[
            "The",
            "quick",
            "brown",
            "fox,",
            "well-known",
            "(note)",
            "3.14",
            "Съешь",
            "ещё",
            "мягких",
            "булок.",
        ];
        const WIDE: &[&str] = &[
            "👍🏽",
            "👨‍👩‍👧",
            "🇫🇷",
            "❤️",
            "今天天气很好，",
            "公园散步",
            "日本語",
            "e\u{301}te\u{301}",
        ];
        const BIDI: &[&str] = &[
            "مرحبا",
            "سلام",
            "لا",
            "١٢٣",
            "שלום",
            "עולם",
            "(בדיקה)",
            "123",
            "abc",
        ];
        let mut result = Vec::new();
        for _ in 0..words {
            let words = random.pick(&[LATIN, LATIN, WIDE, BIDI]);
            let word = random.pick(words);
            let space = random.pick(&[" ", " ", "  ", ""]);
            let end = if breaks && random.below(8) == 0 {
                random.pick(&["\n", "\r\n", "\n\n"])
            } else {
                ""
            };
            result.push((
                format!("{word}{space}{end}"),
                style(random.pick(&[13., 13., 17.])),
            ));
            if random.below(12) == 0 {
                result.extend(Self::inline(20., 24., 4.).0);
            }
        }
        Self(result)
    }

    fn put(&self, layout: &mut Layout, range: Range<usize>) {
        let units: Vec<_> = self
            .0
            .iter()
            .flat_map(|part| part.0.encode_utf16())
            .collect();
        layout.replace(
            range,
            &units,
            self.0
                .iter()
                .map(|(text, style)| (text.encode_utf16().count(), Arc::new(style.clone()))),
        );
    }
}

fn settings(width: f64, padding: f64) -> Settings {
    Settings {
        width,
        padding,
        plain: system(12.),
        ..Settings::default()
    }
}

fn laid(sample: &Sample, width: f64, padding: f64) -> Layout {
    let mut layout = Layout::new(settings(width, padding));
    sample.put(&mut layout, 0..0);
    layout
}

fn plain(text: &str, width: f64) -> Layout {
    laid(&Sample::plain(text, 13.), width, 0.)
}

fn styled(
    text: &str,
    width: f64,
    padding: f64,
    change: impl FnOnce(&mut ParagraphStyle),
) -> Layout {
    laid(&Sample::paragraph(text, change), width, padding)
}

fn width(text: &str) -> f64 {
    plain(text, 0.).used().unwrap().width
}

fn rows(layout: &mut Layout) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut end = 0;
    while end < layout.text().len() {
        let row = layout.line(end);
        end = row.range.end;
        rows.push(row);
    }
    rows
}

fn pieces(layout: &mut Layout) -> Vec<String> {
    rows(layout)
        .into_iter()
        .map(|row| layout.text().string(row.range))
        .collect()
}

fn right(frame: &Frame) -> f64 {
    frame.x + frame.width
}

fn bottom(frame: &Frame) -> f64 {
    frame.y + frame.height
}

fn near(one: f64, other: f64) {
    assert!((one - other).abs() <= 0.01, "{one} {other}");
}

#[test]
fn words_wrap_and_their_spaces_hang() {
    let mut laid = plain("aaa bbb   ccc", width("aaa bbb") + 1.);
    assert_eq!(pieces(&mut laid), ["aaa bbb   ", "ccc"]);
    let lines = rows(&mut laid);
    assert_eq!(right(&lines[0].used), laid.settings().width);
    assert_eq!(lines[1].rect.y, bottom(&lines[0].rect));
    assert_eq!(laid.trailing(9), laid.settings().width);
    assert_eq!(laid.line(10).range, 10..13);
}

#[test]
fn every_line_break_ends_a_line_and_the_last_one_opens_an_empty_line() {
    let mut laid = plain("a\r\nb\n\nc\u{2028}d\n", 200.);
    assert_eq!(
        pieces(&mut laid),
        ["a\r\n", "b\n", "\n", "c\u{2028}", "d\n"]
    );
    let lines = rows(&mut laid);
    assert_eq!(
        laid.last_empty_line(),
        Frame {
            x: 0.,
            y: bottom(&lines[4].rect),
            width: 200.,
            height: lines[2].rect.height
        }
    );
    assert_eq!(
        bottom(&laid.used().unwrap()),
        bottom(&laid.last_empty_line())
    );
    assert_eq!(plain("a", 200.).last_empty_line().height, 0.);
}

#[test]
fn an_empty_text_has_one_empty_line() {
    let mut laid = Layout::new(settings(80., 5.));
    let last = laid.last_empty_line();
    assert!(last.height > 0.);
    assert_eq!(last.width, 80.);
    assert_eq!(
        laid.used(),
        Some(Frame {
            x: 0.,
            y: 0.,
            width: 10.,
            height: last.height
        })
    );
    assert_eq!(laid.segments(&(0..0)), []);
    assert_eq!(laid.hit(Point { x: 9., y: 9. }).0, 0);
}

#[test]
fn a_newline_reaches_the_right_edge_and_segments_follow_lines() {
    let mut laid = laid(&Sample::plain("ab\ncd", 13.), 100., 5.);
    let segments = laid.segments(&(1..4));
    assert_eq!(
        segments
            .iter()
            .map(|segment| segment.range.clone())
            .collect::<Vec<_>>(),
        [1..3, 3..4]
    );
    assert_eq!(
        segments
            .iter()
            .map(|segment| segment.continues)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(right(&segments[0].bounds), 95.);
    near(segments[0].bounds.x, laid.trailing(0));
    assert_eq!(segments[1].bounds.x, 5.);
    assert_eq!(
        laid.glyph(3),
        Point {
            x: 5.,
            y: laid.glyph(1).y
        }
    );
    near(right(&laid.line(0).used), laid.trailing(1) + 5.);
}

#[test]
fn alignment_places_the_ink_of_a_line() {
    let ink = width("ab");
    for (edge, x) in [
        (Edge::Left, 5.),
        (Edge::Center, 5. + (90. - ink) / 2.),
        (Edge::Right, 95. - ink),
    ] {
        let mut laid = styled("ab\ncd   ", 100., 5., |style| style.alignment = edge);
        near(laid.glyph(0).x, x);
        near(laid.line(0).used.x, x - 5.);
        assert!(right(&laid.line(3).used) <= 100.);
    }
    assert_eq!(
        right(
            &styled("ab\n", 100., 5., |style| style.alignment = Edge::Right)
                .used()
                .unwrap()
        ),
        100.
    );
}

#[test]
fn a_justified_line_reaches_both_edges_except_the_last() {
    let mut laid = styled("aaa bbb ccc ddd", width("aaa bbb ccc") + 6., 0., |style| {
        style.justified = true
    });
    assert_eq!(pieces(&mut laid), ["aaa bbb ccc ", "ddd"]);
    near(laid.trailing(10), laid.settings().width);
    near(
        laid.trailing(3) - laid.glyph(3).x,
        laid.trailing(7) - laid.glyph(7).x,
    );
    near(laid.trailing(14), width("ddd"));
    let mut steps = Vec::new();
    let area = Frame {
        width: 200.,
        height: 1.,
        ..Frame::default()
    };
    assert_eq!(
        laid.draw(area, 1., Point::default(), &[], &[], &mut steps)
            .unwrap()
            .0,
        3
    );
    let starts: Vec<_> = steps
        .iter()
        .map(|step| {
            let HostTextStep::Letters(piece) = step else {
                panic!()
            };
            piece.x
        })
        .collect();
    assert_eq!(starts, [0., laid.glyph(4).x, laid.glyph(8).x]);
    let rows = laid.frame_segments(&(0..15), true);
    assert_eq!(
        rows[0].words,
        [(0..3, starts[0]), (4..7, starts[1]), (8..12, starts[2])]
    );
    assert!(rows[1].words.is_empty());
    assert!(
        laid.segments(&(0..15))
            .iter()
            .all(|row| row.words.is_empty())
    );
}

#[test]
fn a_paragraph_style_moves_and_spaces_lines() {
    let height =
        |change: fn(&mut ParagraphStyle)| styled("a", 200., 0., change).line(0).rect.height;
    let line = height(|_| ());
    let mut laid = styled("aaa bbb\nccc", width("aaa") + 20., 0., |style| {
        (style.first_indent, style.indent, style.tail_indent) = (10., 4., -5.);
        (style.line_spacing, style.before, style.after) = (3., 7., 9.);
    });
    assert_eq!(pieces(&mut laid), ["aaa ", "bbb\n", "ccc"]);
    let lines = rows(&mut laid);
    assert_eq!(
        lines.iter().map(|row| row.used.x).collect::<Vec<_>>(),
        [10., 4., 10.]
    );
    assert_eq!(
        lines.iter().map(|row| row.rect.height).collect::<Vec<_>>(),
        [line + 3., line + 12., line + 7.]
    );
    assert_eq!(lines[2].used.y, lines[2].rect.y + 7.);
    assert_eq!(height(|style| style.multiple = 1.5), line * 1.5);
    assert_eq!(height(|style| style.minimum = 40.), 40.);
    assert_eq!(height(|style| style.maximum = 9.), 9.);
}

#[test]
fn the_tallest_font_of_a_line_sets_its_height() {
    let (small, large) = (
        Layout::typed_height(&system(13.)),
        Layout::typed_height(&system(30.)),
    );
    let mut laid = laid(
        &Sample::joined([
            Sample::plain("a", 13.),
            Sample::plain("b", 30.),
            Sample::plain("\nc\n", 13.),
        ]),
        200.,
        0.,
    );
    assert!(large > small);
    assert_eq!(
        rows(&mut laid)
            .iter()
            .map(|row| row.rect.height.round())
            .collect::<Vec<_>>(),
        [large, small]
    );
    assert_eq!(laid.glyph(0).y, laid.glyph(1).y);
}

#[test]
fn the_later_units_of_an_emoji_sit_at_its_end() {
    let mut laid = plain("a👨‍👩‍👧b", 200.);
    let (left, right) = (laid.glyph(1).x, laid.glyph(9).x);
    assert!(right > left);
    for index in 2..=8 {
        near(laid.glyph(index).x, right);
    }
    let hit = laid.hit(Point {
        x: left + (right - left) * 0.75,
        y: 1.,
    });
    assert_eq!(hit.0, 1);
    near(hit.1, 0.75);
    assert_eq!(laid.segments(&(3..4))[0].range, 1..9);
}

#[test]
fn points_outside_the_lines_go_to_the_nearest_character() {
    let mut laid = plain("ab\ncd", 200.);
    let second = laid.line(3).rect.y + laid.line(3).rect.height / 2.;
    assert_eq!(laid.hit(Point { x: 50., y: -4. }).0, 0);
    assert_eq!(laid.hit(Point { x: -9., y: second }), (3, 0.));
    assert_eq!(laid.hit(Point { x: 150., y: 1. }).0, 2);
    assert_eq!(laid.hit(Point { x: 0., y: 900. }), (4, 1.));
}

#[test]
fn hit_ignores_nan_coordinates() {
    let mut laid = plain("ab\ncd", 200.);
    assert_eq!(laid.hit(Point { x: 0., y: f64::NAN }), (0, 0.));
    assert_eq!(laid.hit(Point { x: f64::NAN, y: 1. }), (0, 0.));
    assert_eq!(laid.hit(Point { x: f64::NAN, y: f64::NAN }), (0, 0.));
    assert_eq!(laid.hit(Point { x: f64::INFINITY, y: 1. }).0, 2);
    assert_eq!(laid.hit(Point { x: 0., y: f64::INFINITY }), (4, 1.));
    assert_eq!(laid.hit(Point { x: 0., y: f64::NEG_INFINITY }), (0, 0.));
}

#[test]
fn a_right_to_left_line_runs_from_the_right() {
    let mut laid = styled("שלום abc", 200., 0., |style| {
        style.alignment = Edge::Right
    });
    assert!(laid.is_right_to_left(0));
    assert!(!plain("abc שלום", 200.).is_right_to_left(0));
    assert!(laid.glyph(0).x > laid.glyph(3).x);
    assert!(laid.glyph(7).x > laid.glyph(5).x);
    assert!(laid.glyph(0).x > laid.glyph(7).x);
    near(laid.trailing(0), 200.);
}

#[test]
fn attachments_take_their_box() {
    let mut laid = laid(
        &Sample::joined([
            Sample::plain("a", 13.),
            Sample::inline(30., 40., 6.),
            Sample::plain("b", 13.),
        ]),
        200.,
        0.,
    );
    let (line, origin) = (laid.line(0), laid.glyph(1));
    assert_eq!(line.rect.height, 40.);
    near(laid.trailing(1) - origin.x, 30.);
    assert_eq!(origin.y, 40.);
    assert_eq!(laid.glyph(0).y, 34.);
}

#[test]
fn a_picture_in_the_lines_of_a_host_keeps_its_offset() {
    let picture = Sample::inline(22., 20., 4.5);
    let sample = Sample::joined([
        Sample::plain("a", 13.),
        picture.clone(),
        Sample::plain("\n", 13.),
        picture,
        Sample::plain("b", 13.),
    ]);
    let mut laid = laid(&sample, 100., 0.);
    let line = |range: Range<usize>, y: f64| {
        let rect = Frame {
            x: 0.,
            y,
            width: 100.,
            height: 24.,
        };
        let cells = range.clone().enumerate().map(|(index, start)| Cell {
            start,
            length: 1,
            min: index as f64 * 22.,
            max: (index + 1) as f64 * 22.,
            rtl: false,
        });
        Given {
            cells: cells.collect(),
            range,
            rect,
            used: rect,
            baseline: 16.,
            ..Given::default()
        }
    };
    let used = Frame {
        x: 0.,
        y: 0.,
        width: 66.,
        height: 48.,
    };
    laid.give(used, Frame::default(), &[line(0..3, 0.), line(3..5, 24.)]);
    let places: Vec<_> = (0..5).map(|at| laid.glyph(at).y).collect();
    assert_eq!(places, [16., 20.5, 16., 20.5, 16.]);
    let baselines: Vec<_> = laid
        .segments(&(3..4))
        .iter()
        .map(|part| part.baseline)
        .collect();
    assert_eq!(baselines, [44.5]);
    let tops: Vec<_> = laid
        .attachments()
        .iter()
        .map(|item| (item.0, item.1.y, item.2.y))
        .collect();
    assert_eq!(tops, [(1, 0., 20.5), (3, 24., 20.5)]);
}

fn room(x: f64, width: f64, before: f64, after: f64) -> Room {
    Room {
        x,
        width,
        before,
        after,
    }
}

fn ruled(layout: &mut Layout, rooms: [Room; 3], blocks: &[Range<usize>]) {
    let [plain, first, following] = rooms;
    let rules = Rules {
        plain,
        first,
        following,
        blocks: blocks.to_vec(),
    };
    layout.set(Settings {
        rules: Some(rules),
        ..layout.settings().clone()
    });
}

#[test]
fn a_host_moves_lines_and_spaces_paragraphs() {
    let mut laid = laid(&Sample::plain("aaa\nbbb\n", 13.), 100., 0.);
    let height = laid.line(0).rect.height;
    let rooms = [
        room(1., -1., 3., 2.),
        room(10., -30., 5., 6.),
        room(40., -60., 11., 11.),
    ];
    ruled(&mut laid, rooms, std::slice::from_ref(&(4..8)));
    let rects: Vec<_> = rows(&mut laid).iter().map(|row| row.rect).collect();
    assert_eq!(
        rects,
        [
            Frame {
                x: 1.,
                y: 0.,
                width: 99.,
                height: height + 5.
            },
            Frame {
                x: 10.,
                y: height + 5.,
                width: 70.,
                height: height + 11.
            }
        ]
    );
    assert_eq!(laid.line(4).used.x, 10.);
    assert_eq!(laid.line(4).used.y, height + 10.);
    let ending = laid.last_empty_line();
    assert_eq!((ending.x, ending.width), (1., 99.));
    near(ending.y, height * 2. + 16.);
    laid.set(Settings {
        rules: None,
        ..laid.settings().clone()
    });
    assert_eq!(laid.line(4).rect.y, height);
}

#[test]
fn a_block_opens_and_closes_only_once() {
    let rooms = [
        Room::default(),
        room(4., -30., 8., 8.),
        room(6., -20., 1., 1.),
    ];
    let mut laid = plain("a\nb\nc\nd\ne", 200.);
    let height = laid.line(0).rect.height;
    let places = |laid: &mut Layout| -> Vec<_> {
        let rows = rows(laid);
        rows.iter()
            .map(|row| (row.rect.x, row.rect.width, row.rect.height - height))
            .collect()
    };
    let plain = (0., 200., 0.);
    ruled(&mut laid, rooms, std::slice::from_ref(&(2..8)));
    assert_eq!(
        places(&mut laid),
        [plain, (4., 170., 9.), (6., 180., 2.), (6., 180., 9.), plain]
    );
    ruled(&mut laid, rooms, &[2..6, 6..8]);
    assert_eq!(
        places(&mut laid),
        [
            plain,
            (4., 170., 9.),
            (6., 180., 9.),
            (4., 170., 16.),
            plain
        ]
    );
}

#[test]
fn a_paragraph_that_moves_takes_the_rules_of_its_new_place() {
    let rooms = [room(0., 0., 4., 4.), room(0., 0., 9., 9.), Room::default()];
    let new = |text: &str| {
        let mut laid = laid(&Sample::plain(text, 13.), 100., 0.);
        ruled(&mut laid, rooms, std::slice::from_ref(&(3..6)));
        laid
    };
    let mut edited = new("a\nbbb");
    let height = edited.line(2).rect.height;
    edited.replace(0..1, &[97, 97], [(2, Arc::new(style(13.)))]);
    edited.set(edited.settings().clone());
    assert_eq!(edited.line(3).rect.height, height + 5.);
    assert_eq!(rows(&mut edited), rows(&mut new("aa\nbbb")));
}

#[test]
fn a_tab_stops_where_its_line_is_indented() {
    let text = "\tb\n\tb";
    let mut laid = laid(
        &Sample::paragraph(text, |style| style.first_indent = 12.),
        200.,
        5.,
    );
    assert_eq!(laid.glyph(1).x, 33.);
    assert_eq!(laid.glyph(4).x, 33.);
}

#[test]
fn one_line_ends_with_an_ellipsis_and_keeps_the_whole_text_in_reach() {
    let cut = width("aaa bb") + width("…");
    let mut laid = laid(&Sample::plain("aaa bb WWWW\nddd\n", 13.), cut + 1., 0.);
    laid.set(Settings {
        one_line: true,
        ..laid.settings().clone()
    });
    near(laid.used().unwrap().width, cut);
    assert_eq!(laid.used().unwrap().height, laid.line(0).rect.height);
    assert_eq!(
        laid.segments(&(0..16))
            .iter()
            .map(|segment| segment.range.clone())
            .collect::<Vec<_>>(),
        [0..12]
    );
    let area = laid.used().unwrap();
    let mut steps = Vec::new();
    laid.draw(area, 1., Point::default(), &[], &[], &mut steps)
        .unwrap();
    let [HostTextStep::Letters(prefix), HostTextStep::Letters(token)] = &steps[..] else {
        panic!()
    };
    assert_eq!((prefix.text.as_str(), token.text.as_str()), ("aaa bb", "…"));
    let (letters, _) = laid.picture_frames(area, 1., &[]).unwrap();
    assert_eq!(letters[0].0, 0..6);
    assert_eq!(letters.len(), 2);
    assert!(!letters[0].2);
    assert!(letters[1].2);
    assert_eq!(letters[1].0.start, 0);
    near(letters[0].1.x, prefix.x);
    near(letters[1].1.x, token.x);
    near(letters[1].1.y, token.baseline);
    laid.replace(3..12, &[], []);
    assert_eq!(laid.used().unwrap().width, width("aaaddd"));
}

#[test]
fn a_word_ends_with_its_paragraph() {
    let mut editor = Editor::new(plain("one two\n\nthree", 200.));
    let erased =
        |editor: &mut Editor, at, name: &str| editor.erased(&selected(at..at), name, &PLAIN);
    assert_eq!(erased(&mut editor, 4, "deleteWordForward:"), Some(4..7));
    assert_eq!(erased(&mut editor, 7, "deleteWordBackward:"), Some(4..7));
}

fn selected(range: Range<usize>) -> Selection {
    Selection {
        anchor: range.start,
        head: range.end,
        ..Selection::default()
    }
}

#[test]
fn a_line_takes_the_room_of_its_start() {
    let wide = width("abcd") + 1.;
    let narrow = width("ef") + 1. - wide;
    let rooms = [
        Room::default(),
        room(3., 0., 0., 0.),
        room(10., narrow, 0., 0.),
    ];
    let mut laid = plain("abcdefgh\n", wide);
    let mut places = |blocks: &[Range<usize>]| -> Vec<_> {
        ruled(&mut laid, rooms, blocks);
        rows(&mut laid)
            .into_iter()
            .map(|row| (row.range, row.rect.x))
            .collect()
    };
    assert_eq!(places(&[]), [(0..4, 0.), (4..9, 0.)]);
    assert_eq!(places(&[4..9]), [(0..4, 0.), (4..9, 3.)]);
    assert_eq!(places(&[5..9]), [(0..4, 0.), (4..9, 0.)]);
    let inside = [(0..4, 0.), (4..6, 10.), (6..9, 10.)];
    assert_eq!(places(&[2..9]), inside);
    assert_eq!(places(&[2..5, 5..9]), inside);
    assert_eq!(places(&[0..6]), [(0..4, 3.), (4..6, 10.), (6..9, 0.)]);
}

#[test]
fn a_room_wider_than_the_container_turns_over() {
    let mut layout = laid(&Sample::plain("ab", 13.), 20., 5.);
    let first = room(4., -39., 8., 8.);
    ruled(&mut layout, [Room::default(), first, first], &[0..2]);
    let rect = rows(&mut layout)[0].rect;
    assert_eq!((rect.x, rect.width), (-15., 19.));
}

#[test]
fn letters_too_wide_for_the_container_go_one_to_a_line() {
    let mut narrow = plain("WW", 3.);
    assert_eq!(pieces(&mut narrow), ["W", "W"]);
    assert_eq!(narrow.line(0).used.width, 3.);
    assert_eq!(laid(&Sample::plain("ab", 13.), 10., 8.).glyph(0).x, 8.);
}

fn check(layout: &mut Layout, note: &str) {
    let mut fresh = Layout::new(layout.settings().clone());
    let text = layout.text().clone();
    let styles = text
        .runs(0..text.len())
        .map(|(range, style)| (range.len(), style.clone()))
        .collect::<Vec<_>>();
    fresh.replace(0..0, text.units(), styles);
    let lines = rows(layout);
    assert_eq!(lines, rows(&mut fresh), "{note}");
    assert_eq!(layout.used(), fresh.used(), "{note}");
    assert_eq!(layout.last_empty_line(), fresh.last_empty_line(), "{note}");
    assert_eq!(
        lines.iter().map(|row| row.range.len()).sum::<usize>(),
        text.len(),
        "{note}"
    );
    for index in (0..text.len()).step_by(7) {
        assert_eq!(layout.glyph(index), fresh.glyph(index), "{note}");
    }
}

fn restyle(layout: &mut Layout, range: Range<usize>, change: impl Fn(&mut Style)) {
    let units = layout.text().units()[range.clone()].to_vec();
    let runs: Vec<_> = layout
        .text()
        .runs(range.clone())
        .map(|(part, style)| {
            let mut style = Style::clone(style);
            change(&mut style);
            (part.len(), Arc::new(style))
        })
        .collect();
    layout.replace(range, &units, runs);
}

fn align(layout: &mut Layout, at: usize) {
    let (start, _, end) = layout.text().paragraph(at);
    let edge = if layout.is_right_to_left(at) {
        Edge::Right
    } else {
        Edge::Natural
    };
    restyle(layout, start..end, |style| style.paragraph.alignment = edge);
}

#[test]
fn an_edited_layout_equals_a_fresh_one() {
    for seed in 0..16 {
        let mut random = Random((seed as u64 + 1).wrapping_mul(7919));
        let padding = if seed % 2 == 0 { 0. } else { 5. };
        let mut layout = laid(
            &Sample::random(&mut random, 40, true),
            [40., 120., 300.][seed % 3],
            padding,
        );
        for step in 0..12 {
            let start = random.below(layout.text().len() + 1);
            let length = random.below(9.min(layout.text().len() - start) + 1);
            let sample = if step % 3 == 0 {
                Sample::default()
            } else {
                Sample::random(&mut random, step % 4, true)
            };
            sample.put(&mut layout, start..start + length);
            if step % 2 == 0 {
                align(&mut layout, start);
            }
            if step % 3 != 1 {
                check(&mut layout, &format!("seed {seed} step {step}"));
            }
        }
    }
}

#[test]
fn a_long_paragraph_keeps_its_untouched_lines() {
    for seed in 0..3 {
        let mut random = Random((seed + 1u64).wrapping_mul(104_729));
        let mut layout = laid(&Sample::random(&mut random, 450, false), 240., 0.);
        for step in 0..12 {
            layout.used();
            let start = random.below(layout.text().len());
            let length = if step % 3 == 0 {
                2.min(layout.text().len() - start)
            } else {
                0
            };
            Sample::random(&mut random, step % 3, false).put(&mut layout, start..start + length);
            if step % 2 == 1 {
                check(&mut layout, &format!("seed {seed} step {step}"));
            }
        }
    }
}

#[test]
fn carriage_returns_join_and_split_around_edits() {
    let mut laid = plain("a\rb", 200.);
    let mut step = |range: Range<usize>, text: &str, expected: &[&str]| {
        Sample::plain(text, 13.).put(&mut laid, range);
        assert_eq!(pieces(&mut laid), expected);
    };
    step(2..2, "\n", &["a\r\n", "b"]);
    step(2..2, "x", &["a\r", "x\n", "b"]);
    step(2..3, "", &["a\r\n", "b"]);
    step(2..3, "", &["a\r", "b"]);
    step(0..3, "", &[]);
}

#[test]
fn an_edit_inside_a_letter_keeps_the_rest_of_it() {
    for (text, range, left) in [
        ("e\u{301}x", 1..2, "ex"),
        ("👍🏽x", 2..4, "👍x"),
        ("🇫🇷x", 2..4, "🇫x"),
        ("👨‍👩‍👧x", 3..6, "👨‍👧x"),
    ] {
        let mut layout = laid(
            &Sample::joined([Sample::plain(text, 13.), Sample::plain("\nb", 20.)]),
            200.,
            0.,
        );
        layout.replace(range, &[], []);
        assert!(
            layout
                .text()
                .units()
                .iter()
                .copied()
                .eq(format!("{left}\nb").encode_utf16())
        );
        check(&mut layout, text);
        Sample::plain("a", 30.).put(&mut layout, 1..1);
        assert_eq!(layout.text().style(1).unwrap().font.size, 30.);
        check(&mut layout, text);
    }
}

#[test]
fn letter_spacing_is_laid_out() {
    let mut layout = plain("aaaa", 200.);
    restyle(&mut layout, 0..4, |style| style.kern = 2.);
    near(layout.used().unwrap().width, width("aaaa") + 8.);
}

#[test]
fn marked_text_is_underlined_in_the_visible_lines() {
    let mut laid = plain("abc\ndef\nghi", 200.);
    let rect = laid.line(4).rect;
    let lines = [(1..5, Underline::Marked), (5..6, Underline::Clause)];
    let area = Frame {
        y: rect.y + 1.,
        height: rect.height - 2.,
        ..rect
    };
    let mut steps = Vec::new();
    let metrics = laid
        .draw(area, 2., Point::default(), &lines, &[], &mut steps)
        .unwrap();
    let baseline = rect.y + laid.glyph(4).y;
    assert_eq!(metrics, (1, Some(baseline)));
    let [
        HostTextStep::Letters(piece),
        HostTextStep::Fill { rect: a, .. },
        HostTextStep::Fill { rect: b, .. },
    ] = &steps[..]
    else {
        panic!()
    };
    assert_eq!(
        (piece.text.as_str(), piece.x, piece.baseline),
        ("def", 0., baseline)
    );
    assert_eq!([a.x, b.x], [0., laid.glyph(5).x]);
    assert!(b.height > a.height);
    let (letters, fills) = laid.picture_frames(area, 2., &lines).unwrap();
    assert_eq!(letters, [(4..7, Point { x: 0., y: baseline }, false)]);
    assert_eq!(fills.len(), 2);
    assert_eq!((fills[0].0, fills[0].1), (4, *a));
    assert_eq!((fills[1].0, fills[1].1), (5, *b));
    let used = laid.used().unwrap();
    steps.clear();
    laid.draw(
        Frame {
            x: 0.,
            y: 0.,
            ..used
        },
        2.,
        Point::default(),
        &lines,
        &[],
        &mut steps,
    )
    .unwrap();
    assert_eq!(
        steps
            .iter()
            .filter(|s| matches!(s, HostTextStep::Fill { .. }))
            .count(),
        3
    );
    steps.clear();
    laid.draw(rect, 2., Point::default(), &[], &[], &mut steps)
        .unwrap();
    assert!(matches!(&steps[..], [HostTextStep::Letters(_)]));
    steps.clear();
    let outside = Frame {
        x: 0.,
        y: 900.,
        width: 10.,
        height: 10.,
    };
    assert_eq!(
        laid.draw(outside, 2., Point::default(), &[], &[], &mut steps),
        Some((0, None))
    );
    assert!(steps.is_empty());
}

#[test]
fn a_drawing_keeps_the_colors_of_the_text() {
    let mut laid = plain("abcd", 200.);
    let red = [1., 0., 0., 1.];
    let blue = [0., 0., 1., 1.];
    restyle(&mut laid, 0..3, |style| style.color = Some(red));
    let area = laid.used().unwrap();
    let mut colors = |inks: &[(Range<usize>, [f64; 4])]| {
        let mut steps = Vec::new();
        laid.draw(area, 1., Point::default(), &[], inks, &mut steps)
            .unwrap();
        steps
            .iter()
            .flat_map(|step| {
                let HostTextStep::Letters(piece) = step else {
                    panic!()
                };
                piece.text.chars().map(|_| piece.color)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        colors(&[(1..2, blue)]),
        [Some(red), Some(blue), Some(red), None]
    );
    assert_eq!(colors(&[]), [Some(red), Some(red), Some(red), None]);
}

#[test]
fn a_color_break_keeps_adjacent_arabic_letters_in_one_shaping_run() {
    let text = "مستشفى";
    let mut layout = plain(text, 200.);
    let bounds = layout.used().unwrap();
    let ink = [0., 0., 1., 1.];
    let mut steps = Vec::new();
    layout.draw(bounds, 1., Point::default(), &[], &[(1..3, ink)], &mut steps).unwrap();
    let [HostTextStep::Letters(word)] = &steps[..] else { panic!() };
    assert_eq!((word.text.as_str(), word.color), (text, None));
    assert_eq!(word.ink_changes, [(text.char_indices().nth(1).unwrap().0, Some(ink)), (text.char_indices().nth(3).unwrap().0, None)]);
}

#[test]
fn every_paragraph_is_drawn_with_its_own_text() {
    let text = "one two three\nsecond paragraph that is long enough to wrap\n\nשלום\nlast";
    let mut laid = plain(text, width("one two three") + 5.);
    let mut steps = Vec::new();
    let area = laid.used().unwrap();
    let (count, _) = laid
        .draw(area, 1., Point::default(), &[], &[], &mut steps)
        .unwrap();
    assert!(count > 4);
    let letters = |steps: &[HostTextStep]| {
        steps
            .iter()
            .map(|step| {
                let HostTextStep::Letters(piece) = step else {
                    panic!()
                };
                piece.text.as_str()
            })
            .collect::<String>()
    };
    assert_eq!(letters(&steps), text.replace('\n', ""));
    laid.replace(0..14, &[], []);
    steps.clear();
    laid.draw(area, 1., Point::default(), &[], &[], &mut steps)
        .unwrap();
    assert!(matches!(&steps[0],HostTextStep::Letters(piece) if piece.text.starts_with("second")));
    assert_eq!(letters(&steps), text[14..].replace('\n', ""));
}

#[test]
fn a_scrolled_editor_shows_the_lines_in_sight() {
    let text = (0..40)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut laid = plain(&text, 200.);
    let bottom = bottom(&laid.used().unwrap());
    for (y, expected) in [(0., "line 0"), (bottom - 100., "line 39")] {
        let mut steps = Vec::new();
        let area = Frame {
            x: 0.,
            y,
            width: 200.,
            height: 100.,
        };
        let (count, first) = laid
            .draw(area, 1., Point::default(), &[], &[], &mut steps)
            .unwrap();
        assert!(count < 12);
        assert!(first.unwrap() < y + 20.);
        let at = if y == 0. { 0 } else { steps.len() - 1 };
        let HostTextStep::Letters(piece) = &steps[at] else {
            panic!()
        };
        assert_eq!(piece.text, expected);
        if y != 0. {
            assert!((piece.baseline - bottom).abs() <= 8.);
        }
    }
}

#[test]
fn a_right_to_left_letter_is_drawn_from_its_left_edge() {
    let mut laid = styled("ab \u{5d0}\u{5d1}\u{5b8}\u{5d2}", 200., 0., |_| {});
    let left = |laid: &mut Layout, at: usize| laid.frame(&(at..at + 1)).unwrap().x;
    for at in [3, 4, 5, 6] {
        near(laid.glyph(at).x, left(&mut laid, at));
    }
    assert!(laid.glyph(3).x > laid.glyph(4).x);
}

#[test]
fn a_point_right_of_the_middle_belongs_to_the_next_letter() {
    let mut laid = plain("ae\u{301} b", width("ae\u{301} "));
    let nearest = |laid: &mut Layout, at: usize, part: f64| {
        let letter = laid.frame(&(at..at + 1)).unwrap();
        laid.pick(Point {
            x: letter.x + letter.width * part,
            y: letter.y + 1.,
        }).nearest
    };
    assert_eq!(nearest(&mut laid, 0, 0.4), 0);
    assert_eq!(nearest(&mut laid, 0, 0.6), 1);
    assert_eq!(nearest(&mut laid, 1, 0.4), 1);
    assert_eq!(nearest(&mut laid, 1, 0.6), 3);
    assert_eq!(nearest(&mut laid, 3, 0.9), 4);
    assert_eq!(laid.line(4).range, 4..5);
    assert_eq!(plain("", 100.).pick(Point { x: 5., y: 5. }).nearest, 0);
}

#[test]
fn a_stem_stands_in_the_used_height_of_its_line() {
    let mut laid = styled("ab\ncd\n", 200., 0., |style| style.before = 7.);
    let used = laid.line(3).used;
    let stem = laid.stem(4);
    assert_eq!((stem.y, stem.width, stem.height), (used.y, 0., used.height));
    near(stem.x, laid.trailing(3));
    near(laid.stem(2).x, laid.trailing(1));
    let ending = laid.ending().unwrap().1;
    near(laid.stem(6).x, ending.x + ending.width / 2.);
    assert_eq!(laid.stem(6).y, ending.y);
    let mut laid = plain("ab", 200.);
    near(laid.stem(2).x, width("ab"));
    assert_eq!(plain("", 200.).stem(0).width, 0.);
}

#[test]
fn rules_move_only_the_paragraphs_that_they_change() {
    let rooms = [
        Room::default(),
        room(30., -30., 4., 4.),
        room(9., -9., 0., 0.),
    ];
    let mut layout = plain("ab\ncd\nef", 200.);
    ruled(&mut layout, rooms, std::slice::from_ref(&(3..6)));
    let first = rows(&mut layout);
    assert_eq!(
        [first[0].rect.x, first[1].rect.x, first[2].rect.x],
        [0., 30., 0.]
    );
    near(first[2].rect.y, first[0].rect.height * 2. + 8.);
    let kept = [1, 2].map(|index| layout.paragraph_known(index).unwrap());
    Sample::plain("x", 13.).put(&mut layout, 0..0);
    ruled(&mut layout, rooms, std::slice::from_ref(&(4..7)));
    let moved = rows(&mut layout);
    assert_eq!(moved[1].range, 4..7);
    assert_eq!(
        [moved[0].rect.x, moved[1].rect.x, moved[2].rect.x],
        [0., 30., 0.]
    );
    assert_eq!(moved[2].rect, first[2].rect);
    let same = |layout: &Layout, index: usize| {
        Arc::ptr_eq(&kept[index - 1], &layout.paragraph_known(index).unwrap())
    };
    assert!(same(&layout, 1) && same(&layout, 2));
    let mut fresh = plain("xab\ncd\nef", 200.);
    ruled(&mut fresh, rooms, std::slice::from_ref(&(4..7)));
    assert_eq!(rows(&mut fresh), moved);
    ruled(&mut layout, rooms, std::slice::from_ref(&(4..9)));
    assert_eq!(rows(&mut layout)[2].rect.x, 9.);
    assert!(!same(&layout, 1) && !same(&layout, 2));
}

#[test]
fn an_edited_layout_with_rules_equals_a_fresh_one() {
    let rooms = [
        room(-5., -5., 0., 0.),
        room(4., -39., 8., 8.),
        room(6., -21., 1., 1.),
    ];
    for seed in 0..12 {
        let mut random = Random((seed as u64 + 1).wrapping_mul(15_485_863));
        let breaks = seed % 3 > 0;
        let sample = Sample::random(&mut random, if breaks { 40 } else { 300 }, breaks);
        let mut layout = laid(&sample, 240., 5.);
        for step in 0..12 {
            let start = random.below(layout.text().len() + 1);
            Sample::random(&mut random, step % 3, breaks).put(&mut layout, start..start);
            let length = layout.text().len();
            let mut blocks = Vec::new();
            let mut at = random.below(2) * random.below(length);
            while at < length && random.below(5) > 0 {
                let end = if random.below(3) == 0 {
                    length
                } else {
                    at + 1 + random.below(length - at)
                };
                blocks.push(at..end);
                at = end + random.below(2) * random.below(20);
            }
            ruled(&mut layout, rooms, &blocks);
            check(&mut layout, &format!("seed {seed} step {step}"));
        }
    }
}

#[test]
fn a_letter_in_a_long_block_keeps_the_lines_far_from_it() {
    let rooms = [
        Room::default(),
        room(4., -39., 8., 8.),
        room(6., -21., 0., 0.),
    ];
    let text = "one two three four ".repeat(150);
    let mut layout = plain(&text, 240.);
    let mut put = |block: Range<usize>, letter: bool| {
        if letter {
            Sample::plain("x", 13.).put(&mut layout, 1500..1500);
        }
        ruled(&mut layout, rooms, std::slice::from_ref(&block));
        check(&mut layout, &format!("{block:?}"));
        layout.paragraph_known(0).unwrap()
    };
    let shares = |one: &Paragraph, other: &Paragraph| {
        let last = |it: &Paragraph| it.windows[it.windows.len() - 1].lines.clone();
        [
            Arc::ptr_eq(&one.windows[0].lines, &other.windows[0].lines),
            Arc::ptr_eq(&last(one), &last(other)),
        ]
    };
    let end = text.len();
    let first = put(0..end, false);
    let typed = put(0..end + 1, true);
    assert_eq!(shares(&first, &typed), [true, true]);
    let cut = put(0..end - 40, true);
    assert_eq!(shares(&typed, &cut), [false, false]);
}

#[test]
fn the_visible_line_keeps_the_placed_glyphs() {
    let font = Font {
        size: 10. / 0.62,
        weight: 400.,
        ascender: 15.,
        descender: -5.,
        underline: -2.,
        thickness: 1.,
        monospaced: true,
        ..Font::default()
    };
    let sample = Sample(vec![(
        "ab\ncd".into(),
        Style {
            font: Arc::new(font),
            ..Style::default()
        },
    )]);
    let mut laid = laid(&sample, 40., 0.);
    let row = laid.line(3).rect;
    assert_eq!(row.height, 20.);
    let mut count = 0;
    laid.drawn(row, |_, line, start, top| {
        assert_eq!(line.rect.y + top, row.y);
        assert_eq!(line.used.height, row.height);
        for part in line.pieces() {
            count += 1;
            assert_eq!(start + part.range.start..start + part.range.end, 3..5);
            let glyphs: Vec<_> = part
                .shown
                .glyphs
                .iter()
                .map(|glyph| {
                    assert!(!glyph.rtl && !glyph.token && !glyph.color);
                    (
                        glyph.location + start as isize - line.offset as isize,
                        glyph.length,
                        glyph.x,
                        glyph.advance,
                    )
                })
                .collect();
            assert_eq!(glyphs, [(3, 1, 0., 10.), (4, 1, 10., 10.)]);
        }
    });
    assert_eq!(count, 1);
}

#[test]
fn the_paint_holds_the_lines_at_their_place() {
    let mut laid = plain("one\ntwo", 300.);
    let mut steps = Vec::new();
    let area = laid.used().unwrap();
    let point = Point { x: 7., y: 9. };
    let (lines, _) = laid.draw(area, 1., point, &[], &[], &mut steps).unwrap();
    assert_eq!(lines, 2);
    let [HostTextStep::Letters(one), HostTextStep::Letters(two)] = &steps[..] else {
        panic!()
    };
    assert_eq!((one.text.as_str(), two.text.as_str()), ("one", "two"));
    assert_eq!([one.x, two.x], [7., 7.]);
    near(one.baseline, 9. + laid.glyph(0).y);
    near(two.baseline, 9. + laid.line(4).rect.y + laid.glyph(4).y);
}

#[test]
fn an_attachment_leaves_a_gap_between_decorated_runs() {
    let sample = Sample::joined([
        Sample::plain("a", 13.),
        Sample::inline(22., 20., 4.),
        Sample::plain("b", 13.),
    ]);
    let mut laid = laid(&sample, 200., 0.);
    restyle(&mut laid, 0..1, |style| style.decorations = 2);
    restyle(&mut laid, 2..3, |style| style.decorations = 4);
    let area = laid.used().unwrap();
    let mut steps = Vec::new();
    laid.draw(area, 1., Point::default(), &[], &[], &mut steps)
        .unwrap();
    let [HostTextStep::Letters(a), HostTextStep::Letters(b)] = &steps[..] else {
        panic!()
    };
    assert_eq!(
        (a.text.as_str(), a.flags, b.text.as_str(), b.flags),
        ("a", 2, "b", 4)
    );
    near(b.x - a.x, width("a") + 22.);
    let (letters, fills) = laid.picture_frames(area, 1., &[]).unwrap();
    assert!(fills.is_empty());
    assert_eq!(letters.len(), 2);
    assert_eq!(letters[0].0, 0..1);
    assert_eq!(letters[1].0, 2..3);
    near(letters[0].1.x, a.x);
    near(letters[1].1.x, b.x);
}

#[test]
fn span_marks_split_shift_and_join_across_all_edits() {
    for start in 0..=8 {
        for end in start..=8 {
            for inserted in 0..=4 {
                let mut spans = Spans::default();
                spans.set(1..7, Underline::Marked);
                spans.set(3..5, Underline::Clause);
                let mut expected = vec![
                    None,
                    Some(Underline::Marked),
                    Some(Underline::Marked),
                    Some(Underline::Clause),
                    Some(Underline::Clause),
                    Some(Underline::Marked),
                    Some(Underline::Marked),
                    None,
                ];
                expected.splice(start..end, std::iter::repeat_n(None, inserted));
                spans.edit(start..end, inserted);
                let actual: Vec<_> = (0..expected.len())
                    .map(|at| {
                        spans
                            .runs()
                            .iter()
                            .find(|(range, _)| range.contains(&at))
                            .map(|(_, value)| *value)
                    })
                    .collect();
                assert_eq!(actual, expected, "{start}..{end} -> {inserted}");
                let runs = expected.chunk_by(|a, b| a == b).filter(|run| run[0].is_some()).count();
                assert_eq!(spans.runs().len(), runs);
            }
        }
    }
}

#[test]
fn random_spans_equal_a_value_for_each_character() {
    let mut random = Random(104_729);
    for round in 0..60 {
        let mut flags = Spans::<u8>::default();
        let mut values = vec![0u8; 60];
        for step in 0..40 {
            let start = random.below(values.len() + 1);
            let end = values.len().min(start + random.below(13));
            let value = random.below(4) as u8;
            match value {
                0 => flags.clear(start..end),
                3 => flags.edit(start..end, 6),
                _ => flags.set(start..end, value),
            }
            let count = if value == 3 { 6 } else { end - start };
            values.splice(start..end, std::iter::repeat_n(value % 3, count));
            let actual: Vec<u8> = (0..values.len())
                .map(|at| {
                    flags
                        .runs()
                        .iter()
                        .find(|(range, _)| range.contains(&at))
                        .map_or(0, |(_, value)| *value)
                })
                .collect();
            assert_eq!(actual, values, "round {round} step {step}");
            let runs = values
                .chunk_by(|a, b| a == b)
                .filter(|run| run[0] != 0)
                .count();
            assert_eq!(flags.runs().len(), runs, "round {round} step {step}");
        }
    }
}

#[test]
fn a_full_width_comma_or_stop_lets_a_latin_word_start_the_next_line() {
    for text in ["请打开设置，iPhone", "请打开设置。iPhone", "请打开设置！iPhone", "設定です、iPhone"] {
        let mark = text.len() - "iPhone".len();
        let lines = pieces(&mut plain(text, 100.));
        assert_eq!(lines, [&text[..mark], "iPhone"], "{text}");
    }
}

#[test]
fn french_marks_after_a_space_never_start_a_line() {
    for width in 60..300 {
        let lines = pieces(&mut plain("Tu viens ce soir ? Oh oui ! Alors : viens ; merci", f64::from(width)));
        assert!(!lines.iter().any(|line| line.starts_with(['?', '!', ':', ';'])), "{width}: {lines:?}");
    }
}

fn registration(
    number: u32,
    link: u32,
    next: u32,
    without_link: u32,
) -> (
    u32,
    loom_runtime::controls::numbers::Attribute,
    loom_runtime::controls::numbers::Look<Arc<Style>>,
) {
    use loom_runtime::controls::numbers::{Attribute, Look};
    let marks = Attribute {
        indivisible: next != number,
        code: false,
        link,
        next,
        without_link,
    };
    let look = Look {
        size: Some(14.),
        family: Some("Body".into()),
        weight: Some(400.),
        italic: Some(false),
        style: Arc::new(style(14.)),
    };
    (number, marks, look)
}

fn numbered_change(
    range: Range<usize>,
    text: &str,
    parts: &[(usize, u32)],
    remember: bool,
) -> NumberedStep {
    NumberedStep::Replace {
        range,
        units: text.encode_utf16().collect(),
        runs: parts
            .iter()
            .map(|&(text, number)| loom_runtime::controls::numbers::Run { text, number })
            .collect(),
        typing: None,
        remember,
    }
}

fn numbered(text: &str, parts: &[(usize, u32)]) -> Layout {
    let mut layout = Layout::new(settings(300., 0.));
    let registrations = vec![
        registration(0, 0, 0, 0),
        registration(1, 0, 1, 1),
        registration(2, 7, 2, 1),
        registration(3, 7, 2, 1),
    ];
    layout
        .numbered_step(
            Some(Default::default()),
            registrations,
            numbered_change(0..0, text, parts, false),
        )
        .unwrap();
    layout
}

#[test]
fn equal_looks_keep_different_numbers_through_a_utf16_edit() {
    let mut layout = numbered("a🦆b", &[(1, 1), (2, 3), (1, 2)]);
    let numbers = |layout: &Layout| {
        (0..layout.text().len())
            .map(|i| layout.text().number(i).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(&layout), [1, 3, 3, 2]);
    assert_eq!(layout.typing_number(), Some(1));
    let edit = numbered_change(3..3, "hi", &[(2, 2)], true);
    assert_eq!(layout.numbered_step(None, vec![], edit), Some(vec![]));
    assert_eq!(numbers(&layout), [1, 3, 3, 2, 2, 2]);
    assert_eq!(layout.typing_number(), Some(2));
    assert_eq!(
        layout.numbered_step(None, vec![], NumberedStep::Undo),
        Some(vec![])
    );
    assert_eq!(numbers(&layout), [1, 3, 3, 2]);
    assert_eq!(layout.typing_number(), Some(1));
    assert_eq!(
        layout.numbered_step(None, vec![], NumberedStep::Redo),
        Some(vec![])
    );
    assert_eq!(layout.typing_number(), Some(2));
    assert_eq!(layout.text().string(0..6), "a🦆hib");
}

#[test]
fn undo_and_redo_keep_both_references_until_the_branch_is_lost() {
    let mut layout = numbered("", &[]);
    let edits = vec![
        registration(1, 0, 1, 1),
        registration(2, 7, 2, 1),
        registration(3, 7, 2, 1),
    ];
    assert_eq!(
        layout.numbered_step(None, edits, numbered_change(0..0, "🦆", &[(2, 3)], true)),
        Some(vec![])
    );
    assert_eq!(layout.typing_number(), Some(1));
    assert_eq!(
        layout.numbered_step(None, vec![], numbered_change(0..2, "", &[], true)),
        Some(vec![])
    );
    for action in [
        NumberedStep::Undo,
        NumberedStep::Redo,
        NumberedStep::Undo,
        NumberedStep::Undo,
    ] {
        assert_eq!(layout.numbered_step(None, vec![], action), Some(vec![]));
    }
    assert!(layout.text().is_empty());
    assert_eq!(
        layout.numbered_step(None, vec![], numbered_change(0..0, "a", &[(1, 0)], true)),
        Some(vec![1, 2, 3])
    );
    assert_eq!(layout.numbered_step(None, vec![], NumberedStep::Redo), None);
}

#[test]
fn a_bad_number_or_incomplete_run_never_partly_applies() {
    let mut layout = numbered("a", &[(1, 0)]);
    for edit in [
        numbered_change(0..1, "b", &[(1, 9)], true),
        numbered_change(0..1, "🦆", &[(1, 1)], true),
    ] {
        assert_eq!(
            layout.numbered_step(None, vec![registration(1, 0, 1, 1)], edit),
            None
        );
    }
    assert_eq!(layout.text().string(0..1), "a");
    assert_eq!(layout.numbered_step(None, vec![], NumberedStep::Undo), None);
    assert_eq!(
        layout.numbered_step(
            None,
            vec![registration(1, 0, 1, 1)],
            numbered_change(0..1, "b", &[(1, 1)], true)
        ),
        Some(vec![])
    );
}

#[test]
fn numbered_natural_lines_and_the_next_empty_caret_follow_the_paragraph() {
    let mut layout = numbered("שלום\n", &[(5, 0)]);
    assert!((right(&rows(&mut layout)[0].used) - 300.).abs() < 0.1);
    assert!(layout.stem(5).x > 299.);
    assert!(layout.caret_frame(5, false).x > 298.);
    layout
        .numbered_step(None, vec![], numbered_change(0..4, "ab", &[(2, 0)], true))
        .unwrap();
    assert_eq!(layout.stem(3).x, 0.);
    assert_eq!(layout.caret_frame(3, false).x, 0.);
}

#[test]
fn explicit_direction_wins_over_the_first_strong_letter() {
    for (text, rtl) in [("abc\n", true), ("אבג\n", false)] {
        let mut layout = Layout::new(settings(300., 0.));
        let mut item = registration(0, 0, 0, 0);
        Arc::make_mut(&mut item.2.style).paragraph.base = Some(rtl);
        let step = numbered_change(0..0, text, &[(4, 0)], false);
        layout
            .numbered_step(Some(Default::default()), vec![item], step)
            .unwrap();
        assert_eq!(rows(&mut layout)[0].used.x > 150., rtl);
        assert_eq!(layout.caret_frame(4, false).x > 150., rtl);
        assert_eq!(layout.stem(4).x > 150., rtl);
    }
}

#[test]
fn empty_kinds_and_explicit_typing_hold_their_own_numbers() {
    let mut layout = Layout::new(settings(300., 0.));
    let empty = loom_runtime::controls::numbers::EmptyTexts {
        paragraph: 1,
        code: 2,
        quote: 3,
        author: 4,
        caption: 5,
    };
    let mut registrations: Vec<_> = (1..=7).map(|id| registration(id, 0, id, id)).collect();
    registrations[1].1.code = true;
    registrations[5].2.style = Arc::new(style(27.));
    let step = NumberedStep::Replace {
        range: 0..0,
        units: vec![],
        runs: vec![],
        typing: Some(6),
        remember: false,
    };
    assert_eq!(
        layout.numbered_step(Some(empty), registrations, step),
        Some(vec![7])
    );
    assert_eq!(layout.typing_number(), Some(6));
    assert_eq!(layout.typing.style.font.size, 27.);
    assert_eq!(
        layout.numbered_step(Some(empty), vec![], numbered_change(0..0, "", &[], false)),
        None
    );
    assert_eq!(
        layout.numbered_step(None, vec![], numbered_change(0..0, "a", &[(1, 1)], true)),
        Some(vec![])
    );
    assert_eq!(
        layout.numbered_step(None, vec![], NumberedStep::Undo),
        Some(vec![])
    );
    assert_eq!(layout.typing_number(), Some(6));
    assert_eq!(layout.typing.style.font.size, 27.);
    assert_eq!(
        layout.numbered_step(None, vec![], numbered_change(0..0, "", &[], false)),
        Some(vec![6])
    );
    assert_eq!(layout.typing_number(), Some(1));
}

#[test]
fn numbered_text_honours_explicit_alignment_and_justification() {
    for edge in [Edge::Left, Edge::Right, Edge::Center, Edge::Natural] {
        let text = if edge == Edge::Natural {
            "one two three four five six seven eight"
        } else {
            "ab"
        };
        let mut layout = Layout::new(settings(120., 0.));
        let mut entry = registration(0, 0, 0, 0);
        let paragraph = &mut Arc::make_mut(&mut entry.2.style).paragraph;
        paragraph.alignment = edge;
        paragraph.justified = edge == Edge::Natural;
        let step = numbered_change(0..0, text, &[(text.len(), 0)], false);
        layout
            .numbered_step(Some(Default::default()), vec![entry], step)
            .unwrap();
        let lines = rows(&mut layout);
        assert_eq!(lines.len() > 1, edge == Edge::Natural);
        let first = &lines[0].used;
        match edge {
            Edge::Left => near(first.x, 0.),
            Edge::Right => near(right(first), 120.),
            Edge::Center => near(first.x, 120. - right(first)),
            Edge::Natural => near(layout.trailing(lines[0].range.end - 2), 120.),
        }
    }
}

#[test]
fn justified_rtl_keeps_the_first_letters_hittable_and_aligns_the_last_line() {
    let text = "אבג דהו זחט יכל מנס עפצ קרש";
    let length = text.encode_utf16().count();
    let mut layout = Layout::new(settings(120., 0.));
    let mut entry = registration(0, 0, 0, 0);
    let mut look = style(13.);
    look.paragraph.justified = true;
    entry.2.style = Arc::new(look);
    let step = numbered_change(0..0, text, &[(length, 0)], false);
    layout
        .numbered_step(Some(Default::default()), vec![entry], step)
        .unwrap();
    let lines = layout.frame_segments(&(0..length), true);
    assert!(lines.len() > 1);
    for at in 0..3 {
        let letter = layout.frame(&(at..at + 1)).unwrap();
        assert!(letter.width > 0., "{at}: {letter:?}");
        assert!(letter.x >= 0. && right(&letter) <= 120.);
        let hit = layout.hit(Point {
            x: letter.x + letter.width / 2.,
            y: letter.y + letter.height / 2.,
        });
        assert_eq!(hit.0, at);
        near(hit.1, 0.5);
    }
    let last = &lines.last().unwrap().bounds;
    assert!(last.x > 0.);
    near(right(last), 120.);
}
