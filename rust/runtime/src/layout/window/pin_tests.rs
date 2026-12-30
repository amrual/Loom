use super::*;
use crate::binary::DecodeProfile;
use crate::document::decode;
use crate::layout::engine::TextAnswer;
use crate::layout::page::TextItem;
use crate::model::{SlotId, Trust};
use crate::session::Input;

const COLUMN: &str = include_str!("../../../tests/fixtures/pins-column.txt");
const FLAT: &str = include_str!("../../../tests/fixtures/pins-flat.txt");
const TWO: &str = include_str!("../../../tests/fixtures/pins-two.txt");
const GRID: &str = include_str!("../../../tests/fixtures/pins-grid.txt");
const STRIP: &str = include_str!("../../../tests/fixtures/pins-strip.txt");
const END: i64 = i64::MIN;

struct Blank;

impl TextHost for Blank {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Shown {
    page: PageLayout,
    session: Session<'static>,
    viewport: Size,
    keys: Vec<Vec<i64>>,
}

struct Held {
    pin: Pin,
    keys: Vec<i64>,
}

impl Held {
    fn places(&self) -> Vec<f64> {
        self.pin.rows.iter().map(|row| row.y).collect()
    }
}

fn range(from: i64, through: i64) -> Vec<i64> {
    (from..=through).collect()
}

impl Shown {
    fn open(hex: &str, height: f64, right_to_left: bool, keys: &[Vec<i64>]) -> Self {
        let hex = hex.trim();
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let session = Session::open(decode(bytes.leak(), DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.right_to_left = right_to_left;
        page.keeps_rows = true;
        let viewport = Size { width: 200., height };
        let mut shown = Self { page, session, viewport, keys: keys.to_vec() };
        shown.measure();
        shown
    }

    fn column() -> Self {
        Self::open(COLUMN, 100., false, &[range(1, 12)])
    }

    fn strip(right_to_left: bool) -> Self {
        Self::open(STRIP, 40., right_to_left, &[range(1, 9)])
    }

    fn measure(&mut self) {
        let wide = Size { width: self.viewport.width.max(4000.), height: self.viewport.height.max(4000.) };
        let across = self.viewport.height < 100.;
        let all = if across { Size { height: self.viewport.height, ..wide } } else { Size { width: self.viewport.width, ..wide } };
        self.page.show(&mut self.session, &mut Blank, all).unwrap();
        self.page.show(&mut self.session, &mut Blank, self.viewport).unwrap();
    }

    fn lists(&self) -> Vec<u32> {
        let tree = &self.page.layout.tree;
        let mut lists = self.page.lists.clone();
        lists.sort_by(|&a, &b| list_place(tree, a).unwrap().1.total_cmp(&list_place(tree, b).unwrap().1));
        lists
    }

    fn scroll(&self) -> u32 {
        list_place(&self.page.layout.tree, self.page.lists[0]).unwrap().0
    }

    fn offsets(&self) -> Vec<f64> {
        self.page.layout.tree.rows(self.lists()[0]).offsets.clone()
    }

    fn at(&self) -> f64 {
        position(&self.page.layout.tree, self.scroll())
    }

    fn end(&self) -> f64 {
        furthest(&self.page.layout.tree, self.scroll())
    }

    fn put(&mut self, offset: f64) {
        let scroll = self.scroll();
        let tree = &mut self.page.layout.tree;
        let across = tree.n(scroll).kind == Kind::HScroll;
        let state = tree.own_scroll(scroll);
        if across {
            state.offset.x = offset;
        } else {
            state.offset.y = offset;
        }
    }

    fn loosen(&mut self, elastic: bool) {
        let scroll = self.scroll();
        self.page.layout.tree.own_scroll(scroll).elastic = elastic;
    }

    fn change(&mut self, keys: &[i64]) -> f64 {
        let rows: Vec<_> = keys.iter().map(|&key| Input::Int(key)).collect();
        self.session.step(&[Event::Set(SlotId(0), Input::List(&rows))]).unwrap();
        self.keys[0] = keys.to_vec();
        self.page.show(&mut self.session, &mut Blank, self.viewport).unwrap();
        self.at()
    }

    fn set(&mut self, keys: &[i64]) -> f64 {
        let flowed = self.change(keys);
        self.measure();
        flowed
    }

    fn top(&self, key: i64) -> f64 {
        let tree = &self.page.layout.tree;
        let list = self.lists()[0];
        let index = self.keys[0].iter().position(|&other| other == key).unwrap();
        list_place(tree, list).unwrap().1 + tree.rows(list).offsets[index]
    }

    fn key(&self, row: &PinnedRow) -> i64 {
        if row.row == row.list {
            return END;
        }
        let list = self.lists().iter().position(|&list| list == row.list).unwrap();
        self.keys[list][self.page.layout.tree.n(row.row).row as usize]
    }

    fn held(&mut self, offset: f64, limit: usize) -> Held {
        self.put(offset);
        let (mut pins, mut pool) = (Vec::new(), Vec::new());
        self.page.fill_pins(self.viewport, limit, &[], &mut pins, &mut pool);
        assert!(pins.len() <= 1);
        let scroll = self.scroll();
        let pin = pins.pop().unwrap_or_else(|| Pin::new(&self.page.layout.tree, scroll, self.page.identity(scroll), Vec::new()));
        let keys = pin.rows.iter().map(|row| self.key(row)).collect();
        Held { pin, keys }
    }

    fn pinned(&mut self, offset: f64, limit: usize) -> Vec<i64> {
        self.held(offset, limit).keys
    }

    fn hide(&mut self, key: i64) {
        let list = self.lists()[0];
        let index = self.keys[0].iter().position(|&other| other == key).unwrap();
        self.page.layout.tree.rows_mut(list).elements[index] = NIL;
    }

    fn keep(&mut self, held: &Held, gone: &[i64]) -> Option<(i64, f64)> {
        let moved: Vec<InstanceId> = held
            .keys
            .iter()
            .zip(&held.pin.rows)
            .filter(|(key, _)| gone.contains(key))
            .map(|(_, row)| row.identity)
            .collect();
        let (mut places, mut starts) = (Vec::new(), Vec::new());
        let (index, _) = self.page.survivor(&held.pin, &moved, &mut places, &mut starts)?;
        let mut pin = Pin {
            scroll: held.pin.scroll,
            identity: held.pin.identity,
            offset: held.pin.offset,
            inset: held.pin.inset,
            edge: false,
            furthest: held.pin.furthest,
            rows: held.pin.rows.clone(),
        };
        assert!(self.page.restore_with(&mut pin, &moved, &mut places, &mut starts));
        Some((held.keys[index], self.at()))
    }
}

#[test]
fn the_rows_on_screen_are_pinned() {
    let mut page = Shown::column();
    assert_eq!(page.offsets(), [0., 12., 26., 42., 60., 80., 102., 126., 152., 180., 210., 242.]);
    let pins = page.held(80., 160);
    assert_eq!(pins.keys, [4, 5, 6, 7, 8]);
    assert_eq!(pins.places(), [77., 95., 115., 137., 161.]);
    assert_eq!(page.pinned(80., 3), [4, 5, 6]);
    assert_eq!(page.pinned(160., 160), [7, 8, 9, 10, 11]);
    assert_eq!(page.pinned(0., 160), [1, 2, 3, 4, 5]);
    assert!(page.pinned(-500., 160).is_empty());
    assert!(page.pinned(5000., 160).is_empty());
}

#[test]
fn vertical_and_horizontal_lists_use_matching_scroll_axis() {
    let vertical = Shown::column();
    let vertical_list = vertical.lists()[0];
    let (vertical_scroll, vertical_top) = list_place(&vertical.page.layout.tree, vertical_list).unwrap();
    assert_eq!(vertical_scroll, vertical.scroll());
    assert_eq!(vertical_top, 35.);
    assert_eq!(vertical.page.layout.tree.n(vertical_scroll).kind, Kind::Scroll);

    let horizontal = Shown::strip(false);
    let horizontal_list = horizontal.lists()[0];
    let (horizontal_scroll, _) = list_place(&horizontal.page.layout.tree, horizontal_list).unwrap();
    assert_eq!(horizontal.page.layout.tree.n(horizontal_scroll).kind, Kind::HScroll);
}

#[test]
fn missing_and_empty_rows_are_not_pinned() {
    let mut page = Shown::column();
    assert!(PageLayout::can_pin_row(42., 18., 45., false, false));
    assert!(!PageLayout::can_pin_row(42., 18., 45., true, false));
    assert!(!PageLayout::can_pin_row(42., 18., 45., false, true));
    page.hide(5);
    assert_eq!(page.pinned(80., 2), [4, 6]);
    page.hide(4);
    assert_eq!(page.pinned(80., 2), [6, 7]);
    let mut flat = Shown::open(FLAT, 100., false, &[range(0, 11)]);
    assert_eq!(flat.pinned(30., 160), [3, 5, 7, 9, 11]);
}

#[test]
fn rows_whose_offsets_are_incomplete_are_not_pinned() {
    let mut page = Shown::column();
    let list = page.lists()[0];
    assert_eq!(page.pinned(80., 160), [4, 5, 6, 7, 8]);
    let last = page.page.layout.tree.rows_mut(list).offsets.pop().unwrap();
    assert!(page.pinned(80., 160).is_empty());
    assert!(page.pinned(80., 1).is_empty());
    page.page.layout.tree.rows_mut(list).offsets.push(last);
    assert_eq!(page.pinned(80., 160), [4, 5, 6, 7, 8]);
    let height = page.page.layout.tree.rows_mut(list).heights.pop().unwrap();
    assert!(page.pinned(80., 160).is_empty());
    page.page.layout.tree.rows_mut(list).heights.push(height);
    let rows = page.page.layout.tree.rows_mut(list);
    let placed = (rows.valid, rows.offsets_placed);
    (rows.valid, rows.offsets_placed) = (false, false);
    assert!(page.pinned(80., 160).is_empty());
    assert!(page.pinned(80., 1).is_empty());
    let rows = page.page.layout.tree.rows_mut(list);
    (rows.valid, rows.offsets_placed) = placed;
    assert_eq!(page.pinned(80., 1), [4]);
    page.set(&[]);
    assert!(page.pinned(0., 160).is_empty());
    assert!(page.pinned(0., 1).is_empty());
    page.set(&[1, 2]);
    assert_eq!(page.pinned(0., 160), [1, 2]);
    let list = page.lists()[0];
    page.page.layout.tree.rows_mut(list).offsets.pop();
    assert!(page.pinned(0., 160).is_empty());
}

#[test]
fn a_settling_pass_keeps_one_row_and_falls_back_to_the_row_under_the_edge() {
    let mut page = Shown::column();
    assert_eq!(page.pinned(80., 1), [4]);
    assert_eq!(page.pinned(94.5, 1), [5]);
    assert_eq!(page.pinned(94.4, 1), [4]);
    assert!(page.pinned(310.8, 160).is_empty());
    let under = page.held(310.8, 1);
    assert_eq!(under.keys, [12]);
    assert_eq!(under.places(), [277.]);
    page.hide(12);
    assert!(page.pinned(310.8, 1).is_empty());
    let mut page = Shown::column();
    let end = page.held(311., 1);
    assert_eq!(end.keys, [END]);
    assert_eq!(end.places(), [311.]);
    assert_eq!(page.held(5000., 1).places(), [311.]);
    assert!(page.pinned(-500., 1).is_empty());
    assert_eq!(page.pinned(34.9, 1), [1]);
    assert_eq!(page.pinned(34.9, 160), [1, 2, 3, 4, 5, 6]);
    let settled = page.held(310.8, 1);
    page.set(&range(2, 12));
    page.loosen(true);
    assert_eq!(page.keep(&settled, &[]), Some((12, 310.8 - 12.)));
    page.loosen(false);
    assert_eq!(page.keep(&settled, &[]), Some((12, 199.)));
    let mut page = Shown::column();
    let whole = page.held(311., 1);
    page.set(&range(2, 12));
    page.loosen(true);
    assert_eq!(page.keep(&whole, &[]), Some((END, 311. - 12.)));
    page.loosen(false);
    assert_eq!(page.keep(&whole, &[]), Some((END, 199.)));
}

#[test]
fn the_first_row_on_screen_stays_when_rows_above_change() {
    for limit in [1, 160] {
        let mut page = Shown::column();
        let pins = page.held(80., limit);
        assert_eq!(page.keep(&pins, &[]), Some((4, 80.)));
        let flowed = page.change(&[vec![20, 21], range(1, 12)].concat());
        assert_eq!(page.top(4) - flowed, 77. - 80.);
        page.measure();
        assert_eq!(page.keep(&pins, &[]), Some((4, 80. + 50. + 52.)));
        page.set(&range(3, 12));
        assert_eq!(page.keep(&pins, &[]), Some((4, 80. - 12. - 14.)));
    }
}

#[test]
fn the_next_row_takes_over_when_the_first_one_is_gone() {
    let mut page = Shown::column();
    let pins = page.held(80., 160);
    let single = page.held(80., 1);
    let flowed = page.set(&[range(1, 3), range(5, 12)].concat());
    assert_eq!(flowed, 80. - 18.);
    assert_eq!(page.keep(&pins, &[]), Some((5, 80. - 18.)));
    assert_eq!(page.keep(&single, &[]), None);
    assert_eq!(page.keep(&pins, &[5]), Some((6, 80. - 18.)));
    page.set(&[1, 2, 3]);
    assert_eq!(page.keep(&pins, &[]), None);
}

#[test]
fn rows_that_kept_their_order_hold_the_list_when_others_move() {
    let mut page = Shown::column();
    let pins = page.held(80., 160);
    page.set(&[1, 2, 3, 5, 6, 7, 8, 9, 4, 10, 11, 12]);
    assert_eq!(page.keep(&pins, &[]), Some((5, 80. - 18.)));
}

#[test]
fn the_offset_stays_inside_the_content_unless_it_was_beyond_it() {
    let mut page = Shown::column();
    assert_eq!(page.end(), 211.);
    let pins = page.held(200., 160);
    assert_eq!(pins.pin.furthest, 211.);
    page.set(&range(1, 9));
    assert_eq!(page.end(), 115.);
    assert_eq!(page.keep(&pins, &[]).unwrap().1, 115.);
    for (offset, free) in [(211.5, false), (241., true)] {
        page.set(&range(1, 12));
        let pins = page.held(offset, 160);
        page.set(&range(2, 12));
        assert_eq!(page.end(), 199.);
        page.loosen(true);
        assert_eq!(page.keep(&pins, &[]).unwrap().1, if free { offset - 12. } else { 199. }, "{offset}");
        page.loosen(false);
        assert_eq!(page.keep(&pins, &[]).unwrap().1, 199.);
    }
    page.set(&range(1, 12));
    let above = page.held(-20., 160);
    page.set(&[vec![30], range(1, 12)].concat());
    assert_eq!(page.end(), 281.);
    page.loosen(true);
    assert_eq!(page.keep(&above, &[]).unwrap().1, 50.);
    page.loosen(false);
    assert_eq!(page.keep(&above, &[]).unwrap().1, 50.);
    page.set(&range(1, 12));
    assert_eq!(page.keep(&above, &[]).unwrap().1, 0.);
    page.loosen(true);
    assert_eq!(page.keep(&above, &[]).unwrap().1, -20.);
}

#[test]
fn a_pin_at_the_edge_restores_nothing() {
    let mut page = Shown::column();
    let mut top = page.held(0.5, 160);
    assert!(top.pin.edge);
    assert_eq!(top.keys, [1, 2, 3, 4, 5]);
    assert_eq!(page.set(&[vec![20, 21], range(1, 12)].concat()), 0.5);
    let (mut places, mut starts) = (Vec::new(), Vec::new());
    assert!(!page.page.restore_with(&mut top.pin, &[], &mut places, &mut starts));
    assert!(!page.held(0.6, 160).pin.edge);
}

#[test]
fn rows_of_two_lists_are_kept_from_top_to_bottom() {
    let mut page = Shown::open(TWO, 100., false, &[vec![1, 2, 3], range(11, 14)]);
    let pins = page.held(30., 160);
    assert_eq!(pins.keys, [2, 3, 11, 12, 13]);
    assert_eq!(pins.places(), [20., 40., 60., 90., 120.]);
    let flowed = page.set(&[1, 4, 2, 3]);
    assert_eq!(page.keep(&pins, &[]), Some((2, 50.)));
    assert_eq!(flowed, 50.);
}

#[test]
fn a_grid_keeps_the_first_cell_that_is_left() {
    let mut page = Shown::open(GRID, 100., false, &[range(1, 18)]);
    assert_eq!(page.end(), 80.);
    let pins = page.held(45., 160);
    assert_eq!(pins.keys[0], 4);
    page.set(&[range(1, 3), range(6, 18)].concat());
    assert_eq!(page.keep(&pins, &[]), Some((6, 45.)));
    assert_eq!(page.keep(&pins, &[6]).unwrap().0, 7);
    page.set(&[range(1, 3), range(5, 12), vec![4], range(13, 18)].concat());
    let moved = page.held(45., 160);
    assert_eq!(moved.keys[0], 5);
    page.set(&[range(1, 3), range(6, 18), vec![5, 4]].concat());
    assert_eq!(page.keep(&moved, &[]), Some((5, (45f64 + 120.).min(80.))));
}

#[test]
fn a_strip_keeps_its_first_item_from_the_left_and_from_the_right() {
    for rtl in [false, true] {
        let mut page = Shown::strip(rtl);
        assert_eq!(page.offsets(), [0., 42., 86., 132., 180., 230., 282., 336., 392.]);
        let end = page.end();
        assert_eq!(end, 300.);
        let scroll = page.scroll();
        assert_eq!(starts_right(&page.page.layout.tree, scroll), rtl);
        let offset = if rtl { end - 125. } else { 125. };
        let pins = page.held(offset, 1);
        assert_eq!(pins.keys, [3]);
        assert_eq!(pins.places(), [if rtl { 111. - end } else { 111. }]);
        assert_eq!(page.keep(&pins, &[]), Some((3, offset)));
        let flowed = page.set(&[20, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(page.end() - end, 38.);
        let grown = page.keep(&pins, &[]).unwrap().1;
        assert!(((if rtl { end + 38. - grown } else { grown }) - (125. + 38.)).abs() <= 1e-9);
        assert!((flowed - grown).abs() <= 1e-9, "{rtl}");
    }
}

#[test]
fn the_item_at_the_edge_and_the_first_one_are_anchored() {
    for rtl in [false, true] {
        let mut page = Shown::strip(rtl);
        let cases = [(0., 0), (25., 0), (66.4, 0), (66.9, 1), (67., 1), (111., 2), (416.4, 7), (416.9, 8), (417., 8)];
        for (offset, row) in cases {
            assert_eq!(page.pinned(if rtl { 300. - offset } else { offset }, 1), [row + 1], "{rtl} {offset}");
        }
    }
}

#[test]
fn a_strip_stays_inside_its_content() {
    let mut page = Shown::strip(false);
    assert!(page.pinned(300., 160).is_empty());
    let last = page.held(300., 1);
    assert!(last.keys[0] > 1);
    assert_eq!(page.set(&range(1, 6)), 132.);
    assert_eq!(page.end(), 132.);
    assert_eq!(page.keep(&last, &[]).unwrap().1, 132.);
    page.set(&[30, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(page.end(), 358.);
    assert_eq!(page.pinned(30., 1), [30]);
    let second = page.held(150., 1);
    assert_eq!(second.keys, [2]);
    assert_eq!(page.set(&[-19, 2, 3, 4, 5, 6, 7, 8, 9]), 150. - 98.);
    assert_eq!(page.end(), 260.);
    assert_eq!(page.keep(&second, &[]), Some((2, 150. - 98.)));
    page.set(&range(1, 9));
    page.put(40.);
    assert_eq!(page.set(&range(2, 9)), 0.);
}
