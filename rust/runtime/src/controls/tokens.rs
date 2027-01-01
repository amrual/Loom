use super::{Point, swift_max, swift_min};
use crate::{
    model::{Frame, StringId, Value},
    values::{Result, Values},
};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Backspace,
    Newline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Keep,
    Select(Option<usize>),
    Edit,
    Remove(usize),
    RemoveAtStart,
}

pub fn step(
    key: Option<Key>,
    enabled: bool,
    text: Range<usize>,
    selected: Option<usize>,
    count: usize,
    removes_at_start: bool,
) -> (Action, bool) {
    use Action::*;
    use Key::*;
    if !enabled || key == Some(Newline) {
        return (Keep, true);
    }
    if !text.is_empty() {
        return (Select(None), false);
    }
    if text.start > 0 {
        return (Keep, false);
    }
    match (key, selected) {
        (Some(Left), Some(i)) => (Select(Some(i.saturating_sub(1))), true),
        (Some(Left | Backspace), None) if count > 0 => (Select(Some(count - 1)), true),
        (Some(Left), None) => (Keep, true),
        (Some(Right), Some(i)) => {
            let next = i.saturating_add(1);
            (
                if next == count {
                    Edit
                } else {
                    Select(Some(next))
                },
                true,
            )
        }
        (Some(Backspace), Some(i)) => (Remove(i), true),
        (Some(Backspace), None) if removes_at_start => (RemoveAtStart, true),
        _ => (Keep, false),
    }
}

pub fn after_removing(index: usize, count: usize) -> Action {
    if count == 0 || index == count {
        Action::Edit
    } else {
        Action::Select(Some(index.min(count - 1)))
    }
}

#[derive(Default)]
pub struct Caret {
    pub forward: bool,
}
impl Caret {
    pub fn moved(&mut self, previous: Option<Range<usize>>, selection: Range<usize>) {
        self.forward = previous.is_some_and(|p| p.start == selection.start);
    }
    pub fn character(&self, selection: Range<usize>, focused: bool, length: usize) -> Range<usize> {
        let caret = if !focused {
            0
        } else if self.forward {
            selection.end
        } else {
            selection.start
        };
        let location = caret.saturating_sub(1);
        location..location + length.min(1)
    }
    pub fn line_width(text: f64, width: f64, padding: f64) -> f64 {
        swift_max(width, text.ceil() + 2. * padding)
    }
    pub fn offset(character: Frame, padding: f64, from: f64, width: f64, line: f64) -> f64 {
        let left = character.x - padding;
        let right = left + (character.width + padding * 2.);
        swift_min(
            swift_max(0., swift_min(left, swift_max(from, right - width))),
            line - width,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ink {
    Accent,
    AccentSelected,
    Failed,
    FailedSelected,
}
impl Ink {
    pub fn new(selected: bool, failed: bool) -> Self {
        match (selected, failed) {
            (false, false) => Self::Accent,
            (true, false) => Self::AccentSelected,
            (false, true) => Self::Failed,
            (true, true) => Self::FailedSelected,
        }
    }
    pub fn lighter(component: f64) -> f64 {
        swift_min(component + 0.1, 1.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<T = StringId> {
    pub id: i64,
    pub title: T,
}

pub fn read(
    values: Values<'_>,
    value: Value,
) -> Result<impl ExactSizeIterator<Item = Result<Token<Value>>> + '_> {
    let list = match value {
        Value::List(range) => values.list(range)?,
        _ => &[],
    };
    Ok(list.iter().enumerate().map(move |(index, &v)| {
        let mut id = index as i64;
        let Value::Record(record) = v else {
            return Ok(Token { id, title: v });
        };
        let mut title = None;
        let mut name = Value::Null;
        let (keys, items) = values.record(record)?;
        for (&k, &v) in keys.iter().zip(items) {
            match values.string(k)? {
                "id" => id = values.integer(v).unwrap_or(id),
                "title" => title = Some(v),
                "name" => name = v,
                _ => (),
            }
        }
        Ok(Token {
            id,
            title: title.unwrap_or(name),
        })
    }))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub token: u64,
    pub clear: bool,
}
fn contains(rect: Frame, p: Point) -> bool {
    p.x >= rect.x && p.y >= rect.y && p.x < rect.x + rect.width && p.y < rect.y + rect.height
}
pub fn hit(
    point: Point,
    tokens: &[u64],
    frame: impl Fn(u64) -> Frame,
    clear: impl Fn(u64) -> Frame,
    local: bool,
    active: impl Fn(u64) -> bool,
) -> Option<Hit> {
    for &token in tokens.iter().rev() {
        let rect = frame(token);
        if contains(rect, point) && active(token) {
            let p = if local {
                Point {
                    x: point.x - rect.x,
                    y: point.y - rect.y,
                }
            } else {
                point
            };
            return Some(Hit {
                token,
                clear: contains(clear(token), p),
            });
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scroll {
    pub offset: f64,
    pub content: f64,
    pub size: Point,
}
impl Scroll {
    pub fn overflows(&self) -> bool {
        self.content > self.size.y
    }
    pub fn knob(&self) -> Option<Frame> {
        if !self.overflows() {
            return None;
        }
        let track = self.size.y - 6.;
        let length = (track * self.size.y / self.content).round();
        let progress = self.offset / (self.content - self.size.y);
        Some(Frame {
            x: self.size.x - 9.,
            y: self.offset + 3. + ((track - length) * progress).round(),
            width: 6.,
            height: length,
        })
    }
}

pub fn failed_ids(values: Values<'_>, value: Value) -> Result<impl Iterator<Item = i64> + '_> {
    let list = match value {
        Value::List(range) => values.list(range)?,
        _ => &[],
    };
    Ok(list.iter().filter_map(move |&v| values.integer(v)))
}

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;

pub fn empty_input(width: f64, leading: f64, trailing: f64, top: f64, rtl: bool) -> Frame {
    let room = (width - leading - trailing).max(0.);
    let area = input(Point { x: 5., y: 4. }, room, top, rtl);
    Frame {
        x: leading + area.x,
        ..area
    }
}

#[test]
fn input_reserves_the_extra_gap_after_the_last_token() {
    let field = empty_input(190., 3., 7., 2., false);
    assert_eq!(
        field,
        Frame {
            x: 13.,
            y: 6.,
            width: 165.,
            height: 22.
        }
    );
    assert_eq!(empty_input(190., 3., 7., 2., true).x, 8.);
}

pub const CHROME: f64 = 34.;

pub struct Flow {
    pub origins: Vec<Point>,
    pub end: Point,
    pub height: f64,
}

pub fn advance(mut end: Point, item: f64, next: Option<f64>, width: f64) -> Point {
    end.x += item + 5.;
    let next = next.unwrap_or_else(|| 80f64.min(width / 3.));
    if width - (end.x + next + 5.) < 5. {
        end.x = 5.;
        end.y += 26.;
    }
    end
}

pub fn content_height(end: Point) -> f64 {
    (end.y + 26.).max(30.)
}

fn walk<T>(
    items: impl Iterator<Item = T>,
    width: f64,
    measure: bool,
    size: impl Fn(&T) -> f64,
    mut place: impl FnMut(T, Point),
) -> Point {
    let mut items = items.peekable();
    let mut end = Point { x: 5., y: 4. };
    while let Some(item) = items.next() {
        let w = size(&item);
        if !measure {
            place(item, end);
        }
        end = advance(end, w, items.peek().map(&size), width);
        if measure && content_height(end) >= 108. {
            break;
        }
    }
    end
}

pub fn flow(widths: &[f64], width: f64, measure: bool) -> Flow {
    let mut origins = Vec::with_capacity(if measure { 0 } else { widths.len() });
    let end = walk(widths.iter().copied(), width, measure, |w| *w, |_, at| origins.push(at));
    Flow { origins, end, height: content_height(end) }
}

pub struct Chip {
    pub size: Point,
    pub title: Frame,
    pub clear: Frame,
}

pub fn chip(title: Point, clear: Point, rasterized: bool) -> Chip {
    let size = Point { x: title.x + CHROME, y: 22. };
    let clear_y = (size.y - clear.y) / 2.;
    Chip {
        size,
        title: Frame {
            x: 9.,
            y: ((size.y - title.y) / 2.).round() - if rasterized { 1. } else { 0. },
            width: title.x,
            height: title.y,
        },
        clear: Frame {
            x: size.x - 8. - clear.x,
            y: if rasterized { clear_y.round() } else { clear_y },
            width: clear.x,
            height: clear.y,
        },
    }
}

pub fn editor(end: Point, width: f64) -> (Frame, Point) {
    let y = end.y + 3.;
    (
        Frame { x: end.x, y, width: width - end.x - 5., height: 16. },
        Point { x: end.x + 6., y },
    )
}

pub fn title(raw: &str) -> String {
    raw.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ])
    .filter(|row| !row.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

pub fn input(end: Point, width: f64, y: f64, rtl: bool) -> Frame {
    let size = (width - end.x - 10.).max(0.);
    Frame {
        x: if rtl {
            width - (end.x + 5. + size)
        } else {
            end.x + 5.
        },
        y: end.y + y,
        width: size,
        height: 22.,
    }
}

pub(crate) fn measure(
    session: &crate::session::Session<'_>,
    props: &[crate::session::EvaluatedProperty],
    width: f64,
    native: bool,
    host: &mut impl crate::layout::page::TextHost,
) -> Option<crate::layout::box_model::Size> {
    let steps = props
        .iter()
        .rev()
        .find(|p| p.key == 65 && p.action.is_none())?
        .value;
    let values = session.values();
    let tokens = read(values, steps).ok()?;
    let room = if native { width - 40. } else { (width - 10. - CHROME).max(0.) };
    let mut is_measured = true;
    let widths = tokens.map_while(|item| {
        let size = item.and_then(|item| values.text(item.title)).ok().and_then(|text| {
            let text = title(&text);
            host.line_size(if text.is_empty() { "\u{200b}" } else { &text }, 14., 400., Some(room))
        });
        is_measured &= size.is_some();
        Some(size?.width.min(room) + CHROME)
    });
    let height = content_height(walk(widths, width, true, |w| *w, |_, _| ())).min(108.);
    is_measured.then_some(crate::layout::box_model::Size { width, height })
}

#[test]
fn flow_reserves_an_editor_and_wraps_at_the_next_chip() {
    let single = flow(&[50.], 150., false);
    assert_eq!(single.origins, [Point { x: 5., y: 4. }]);
    assert_eq!(single.height, 30.);
    assert_eq!(input(single.end, 150., 0., false).x, 65.);
    assert_eq!(input(single.end, 150., 0., true).x, 5.);
    let split = flow(&[84., 76.], 150., false);
    assert_eq!(split.origins[1], Point { x: 5., y: 30. });
    assert_eq!(split.height, 56.);
    assert_eq!(flow(&[100.; 10], 150., true).height, 108.);
    assert_eq!(title("\nA\r\nB\u{2028}"), "A B");
}

#[cfg(test)]
fn laid(widths: &[f64], width: f64) -> (Vec<Point>, Point, f64) {
    let placed = flow(widths, width, false);
    (placed.origins, placed.end, placed.height)
}

#[test]
fn an_empty_field_keeps_one_row_for_the_editor_and_its_placeholder() {
    let (origins, end, height) = laid(&[], 340.);
    assert!(origins.is_empty());
    assert_eq!(end, Point { x: 5., y: 4. });
    assert_eq!(height, 30.);
    let (frame, placeholder) = editor(end, 340.);
    assert_eq!(frame, Frame { x: 5., y: 7., width: 330., height: 16. });
    assert_eq!(placeholder, Point { x: 11., y: 7. });
}

#[test]
fn tokens_wrap_when_the_next_token_or_the_editor_does_not_fit() {
    let (origins, end, height) = laid(&[60., 90., 120., 200.], 340.);
    assert_eq!(
        origins,
        [Point { x: 5., y: 4. }, Point { x: 70., y: 4. }, Point { x: 165., y: 4. }, Point { x: 5., y: 30. }]
    );
    assert_eq!(end, Point { x: 210., y: 30. });
    assert_eq!(height, 56.);
    assert_eq!(laid(&[60., 90., 120.], 340.).1, Point { x: 5., y: 30. });
}

#[test]
fn a_row_ends_where_the_next_token_or_the_editor_no_longer_fits() {
    let first = [Point { x: 5., y: 4. }, Point { x: 70., y: 4. }, Point { x: 155., y: 4. }];
    for (width, origins, end) in [
        (340., first, Point { x: 250., y: 4. }),
        (339., first, Point { x: 5., y: 30. }),
        (254., [first[0], first[1], Point { x: 5., y: 30. }], Point { x: 100., y: 30. }),
    ] {
        let placed = laid(&[60., 80., 90.], width);
        assert_eq!((placed.0, placed.1), (origins.to_vec(), end), "{width}");
    }
    assert_eq!(laid(&[], 0.).1, Point { x: 5., y: 4. });
    assert_eq!(laid(&[500., 500.], 100.).0, [Point { x: 5., y: 4. }, Point { x: 5., y: 30. }]);
}

#[test]
fn a_height_is_measured_up_to_its_limit_and_no_further() {
    let mut seed = 7u64;
    let mut next = |from: f64, to: f64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        from + (to - from) * (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    for _ in 0..2000 {
        let width = next(60., 700.);
        let widths = (0..next(0., 31.) as usize).map(|_| next(34., 240.)).collect::<Vec<_>>();
        let (short, whole) = (flow(&widths, width, true), flow(&widths, width, false));
        assert!(short.origins.is_empty());
        let mut measured = 0;
        walk(widths.iter().inspect(|_| measured += 1), width, true, |w| **w, |_, _| ());
        assert!(measured <= widths.len());
        assert_eq!(short.height.min(108.), whole.height.min(108.), "{width} {widths:?}");
    }
    let mut measured = 0;
    let many = [300.; 100].iter().inspect(|_| measured += 1);
    walk(many, 320., true, |w| **w, |_, _| ());
    assert_eq!(measured, 4);
}

#[test]
fn the_public_layout_includes_space_for_the_editor() {
    let (origins, end, height) = laid(&[100.], 179.);
    assert_eq!(origins, [Point { x: 5., y: 4. }]);
    assert_eq!(end, Point { x: 5., y: 30. });
    assert_eq!(height, 56.);
    assert_eq!(laid(&[100.], 180.).2, 30.);
}

#[test]
fn the_editor_needs_a_third_of_a_narrow_field_and_eighty_points_of_a_wide_one() {
    for (token, width) in [(100., 180.), (300., 400.)] {
        assert_eq!(laid(&[token], width).2, 30.);
        assert_eq!(laid(&[token], width - 1.).2, 56.);
    }
}

#[test]
fn the_title_and_the_clear_button_are_centered_in_the_token() {
    let title = Point { x: 40., y: 18. };
    let clear = Point { x: 13., y: 13. };
    let token = chip(title, clear, true);
    assert_eq!(token.size, Point { x: 74., y: 22. });
    assert_eq!(token.title, Frame { x: 9., y: 1., width: 40., height: 18. });
    assert_eq!(token.clear, Frame { x: 53., y: 5., width: 13., height: 13. });
    let desktop = chip(title, clear, false);
    assert_eq!(desktop.size, token.size);
    assert_eq!(desktop.title, Frame { x: 9., y: 2., width: 40., height: 18. });
    assert_eq!(desktop.clear, Frame { x: 53., y: 4.5, width: 13., height: 13. });
}

#[test]
fn the_scroll_knob_reaches_both_ends() {
    let size = Point { x: 340., y: 108. };
    assert_eq!(Scroll { offset: 0., content: 108., size }.knob(), None);
    assert_eq!(
        Scroll { offset: 0., content: 216., size }.knob(),
        Some(Frame { x: 331., y: 3., width: 6., height: 51. })
    );
    assert_eq!(
        Scroll { offset: 108., content: 216., size }.knob(),
        Some(Frame { x: 331., y: 162., width: 6., height: 51. })
    );
}
