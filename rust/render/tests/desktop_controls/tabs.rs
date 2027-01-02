use crate::{
    desktop_input::{Host, Screen, near},
    picture::Picture,
    pointer::surface,
};
use loom_motion::{Curve, slide_curve};
use loom_render::{Kind, page_paint::PagePaint};
use loom_runtime::{
    controls::tabs::{Frames, Geometry, lifted},
    display::{Effect, Step},
    model::Frame,
    page::{AccessAction, Surface},
    session::{Event, Input},
};
use std::collections::BTreeMap;

const BAR: &str = r#"
meta tabGroup = "tabs"
meta tabGroupState = "group"
state tabs = ["a", "b", "c", "d"]
state group = ["selected": 0, "reorder": false, "hidden": false]
state shown = true
state locked = false
state waiting = false
state log = ""
on tabPreview(index, animated) { log = log + "p" + str(index) + (animated ? "a" : "") + ";" }
on tabSelect(index, dragged) {
    log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
    group = ["selected": index, "reorder": group.reorder, "hidden": group.hidden]
}
on tabRepeat(index) { log = log + "r" + str(index) + ";" }
on tabReorder(from, to) {
    log = log + "m" + str(from) + str(to) + ";"
    emit("reorder", from, to)
}
ZStack(alignment: .topLeading) {
    if shown {
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(count(tabs)) key tabs[i] {
                    Rect().frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                }
            }.id("tabs.items").frame(width: 400, height: 48)
        }.id("tabs").frame(width: 400, height: 48).margin(leading: 20, top: 10).disabled(locked).busy(waiting)
    }
}.fillWidth().fillHeight()
"#;
const META: &str = "meta tabGroup = \"tabs\"\n";
const TILE: &str = "Rect().fill(\"#00c000\").frame(width: 98, height: 20)";

pub fn swapped(source: &str, old: &str, new: &str) -> String {
    assert!(source.contains(old), "{old}");
    source.replace(old, new)
}

pub fn chosen(source: &str, selected: i64, reorder: bool, hidden: bool) -> String {
    let start = source.find("state group = ").unwrap();
    let end = start + source[start..].find('\n').unwrap();
    let group = format!("state group = [\"selected\": {selected}, \"reorder\": {reorder}, \"hidden\": {hidden}]");
    format!("{}{group}{}", &source[..start], &source[end..])
}

pub fn slot(index: usize) -> Frame {
    Frame { x: 4. + 98. * index as f64, y: 4., width: 98., height: 40. }
}

pub fn places(count: usize, overlap: f64) -> Vec<Frame> {
    let mut frames = Frames::default();
    frames.update(Geometry { width: 400., height: 48., scale: 1., rtl: false, overlap }, count);
    frames.layout().item_frames.to_vec()
}

pub fn moved(frame: Frame, x: f64, y: f64) -> Frame {
    Frame { x: frame.x + x, y: frame.y + y, ..frame }
}

pub fn shut(marks: &[f64; 13]) -> [f64; 2] {
    [marks[6], marks[12]]
}

fn wide() -> Surface {
    surface(440., 100.)
}

fn mirrored() -> Surface {
    Surface { right_to_left: true, ..wide() }
}

fn still() -> Surface {
    Surface { reduces_motion: true, ..wide() }
}

fn flat(source: &str, surface: Surface) -> Screen {
    let mut screen = Screen::open(source, surface);
    screen.lens(false);
    screen.frame();
    screen
}

fn item(index: usize) -> f64 {
    20. + 4. + 98. * index as f64 + 49.
}

fn pictured() -> String {
    swapped(BAR, "Rect().frame(width: 98", "Image(tabs[i]).frame(width: 98")
}

fn slots(names: &str) -> BTreeMap<String, Frame> {
    names.chars().enumerate().map(|(index, name)| (name.to_string(), slot(index))).collect()
}

fn eased(time: f64) -> f64 {
    Curve::named("easeOut", 0.22, 0.).progress(time)
}

impl Screen {
    pub fn lens(&mut self, shows: bool) {
        self.page.set_flat_tabs(!shows);
    }

    pub fn marks(&self) -> Option<[f64; 13]> {
        self.page.snapshot().unwrap().layout.tab_marker()
    }

    pub fn marker(&mut self, time: f64) -> Frame {
        self.frame_at(time);
        let [x, y, width, height, ..] = self.marks().unwrap();
        Frame { x, y, width, height }
    }

    pub fn asks(&self) -> bool {
        self.page.snapshot().unwrap().display.drawing().unwrap().wake.is_some()
    }

    pub fn choose(&mut self, time: f64, selected: i64, reorder: bool, hidden: bool) {
        let group = [("selected", Input::Int(selected)), ("reorder", Input::Bool(reorder)), ("hidden", Input::Bool(hidden))];
        self.set_at(time, "group", Input::Record(&group));
    }

    pub fn told_log(&self) -> String {
        let session = self.page.session();
        session.values().text(self.value("log")).unwrap().to_string()
    }

    fn tap_tab(&mut self, index: usize) {
        self.click(item(index), 34.);
    }

    fn drawn_tabs(&mut self, time: f64) -> Vec<(String, Frame)> {
        self.frame_at(time);
        let shown = self.page.snapshot().unwrap();
        let paint = PagePaint::new(shown.session);
        let mut tabs = Vec::new();
        let scene = shown.display.drawing().unwrap();
        paint
            .visit_controls(
                shown.layout,
                scene,
                true,
                |kind| kind == Kind::Image,
                |_, _, layer, place, _, _, _| {
                    let name = paint.shown_image_name(shown.layout, &layer)?.to_string();
                    tabs.push((name, moved(place.bounds(layer.frame), -20., -10.)));
                    Ok(())
                },
            )
            .unwrap();
        tabs
    }

    fn drawn_tab(&mut self, time: f64, name: &str) -> Frame {
        self.drawn_tabs(time).into_iter().find(|tab| tab.0 == name).unwrap().1
    }

    fn placed_tabs(&mut self, time: f64) -> BTreeMap<String, Frame> {
        self.drawn_tabs(time).into_iter().collect()
    }

    fn lift_tab(&mut self, index: usize, x: f64, y: f64) {
        self.down(item(index), 34.);
        self.frame_at(1.);
        self.drag_to(x, y);
    }

    fn drop_tab(&mut self, x: f64, y: f64) {
        self.up(x, y);
        let Some(order) = self.take().pop() else { return };
        let places: Vec<usize> = order.split(' ').skip(1).map(|place| place.parse().unwrap()).collect();
        let mut tabs = ["a", "b", "c", "d"];
        let selected = self.selected();
        let held = tabs[selected];
        match places[0] < places[1] {
            true => tabs[places[0]..=places[1]].rotate_left(1),
            false => tabs[places[1]..=places[0]].rotate_right(1),
        }
        let selected = tabs.iter().position(|&tab| tab == held).unwrap() as i64;
        let group = [("selected", Input::Int(selected)), ("reorder", Input::Bool(true)), ("hidden", Input::Bool(false))];
        let tabs = tabs.map(Input::Text);
        self.answer(&[("tabs", Input::List(&tabs)), ("group", Input::Record(&group))]);
    }

    fn answer(&mut self, values: &[(&str, Input<'_>)]) {
        let events: Vec<_> = values.iter().map(|&(name, value)| Event::Set(self.slot(name), value)).collect();
        self.page.step(&events, &[], self.surface, &mut Host).unwrap();
    }

    fn selected(&self) -> usize {
        let session = self.page.session();
        let record = session.values().text(self.value("group")).unwrap().to_string();
        let digits = record.split("selected").nth(1).unwrap();
        digits.chars().find(char::is_ascii_digit).unwrap().to_digit(10).unwrap() as usize
    }
}

fn movable(selected: i64, surface: Surface) -> Screen {
    flat(&chosen(&pictured(), selected, true, false), surface)
}

#[test]
fn the_marker_rests_under_the_selected_tab() {
    for selected in 0..4 {
        let mut screen = flat(&chosen(BAR, selected, false, false), wide());
        assert_eq!(screen.marker(1.), slot(selected as usize));
        assert!(!screen.asks());
    }
    assert_eq!(flat(&chosen(BAR, 9, false, false), wide()).marker(1.), slot(3));
    assert_eq!(flat(&chosen(BAR, -1, false, false), wide()).marker(1.), slot(0));
    assert_eq!(flat(BAR, mirrored()).marker(1.), slot(3));
    let screen = flat(BAR, wide());
    let layout = screen.page.snapshot().unwrap().layout;
    let at = |id: &str| layout.tab_item(screen.element(id)).map(|[x, _]| x);
    assert_eq!(["a", "b", "c", "d"].map(|name| at(&format!("tabs.item.{name}"))), [4., 102., 200., 298.].map(Some));
    assert_eq!(at("tabs.items"), None);
}

#[test]
fn the_marker_slides_to_the_tab_that_the_document_selects() {
    let mut screen = flat(BAR, wide());
    screen.choose(1., 2, false, false);
    assert_eq!(screen.marker(1.), slot(0));
    assert!(screen.asks());
    let there = 4. + 196. * slide_curve(0.4).progress(0.1);
    assert!(near(screen.marker(1.1).x, there, 1e-6));
    screen.choose(1.1, 1, false, false);
    assert!(near(screen.marker(1.1).x, there, 1e-6));
    assert_eq!(screen.marker(1.6), slot(1));
    assert!(!screen.asks());
}

#[test]
fn reduced_motion_moves_the_marker_at_once() {
    let mut screen = flat(BAR, still());
    screen.choose(1., 3, false, false);
    assert_eq!(screen.marker(1.), slot(3));
    assert!(!screen.asks());
}

#[test]
fn a_new_tab_moves_the_marker_at_once() {
    let mut screen = flat(&chosen(BAR, 3, false, false), wide());
    screen.set("tabs", Input::List(&["a", "b", "c", "d", "e"].map(Input::Text)));
    assert_eq!(screen.marker(1.), places(5, 0.)[3]);
    assert!(!screen.asks());
    let mut gliding = flat(&format!("on fewer() {{ withAnimation(1) {{ tabs = [\"a\", \"b\"] }} }}\n{BAR}"), wide());
    gliding.send("fewer", &[]);
    assert_eq!(gliding.marker(1.), Frame { x: 4., y: 4., width: 196., height: 40. });
}

fn shifted() -> String {
    swapped(&swapped(BAR, "4 + i * 98", "i * 90"), "Rect().frame(width: 98", "Image(tabs[i]).frame(width: 80")
}

#[test]
fn tabs_beside_their_slot_are_drawn_in_it() {
    let mut screen = flat(&shifted(), wide());
    for (index, (_, frame)) in screen.drawn_tabs(1.).into_iter().enumerate() {
        assert_eq!(frame, Frame { x: slot(index).x + 9., width: 80., ..slot(index) });
    }
}

#[test]
fn tabs_stay_in_their_slot_while_their_group_fades_out() {
    let fading = swapped(&shifted(), ".disabled(locked)", ".transition(\"|fade/1/linear\").disabled(locked)");
    let mut screen = flat(&fading, wide());
    let tabs = screen.drawn_tabs(0.5);
    let entered = screen.page.snapshot().unwrap().display.drawing().unwrap().exits.sources[0].entered;
    screen.set_at(1., "shown", Input::Bool(false));
    screen.frame_at(1.5);
    let shown = screen.page.snapshot().unwrap();
    let [leaving] = &shown.display.drawing().unwrap().exits.samples[..] else { panic!("one group leaves") };
    let (pose, by) = leaving.since(entered);
    assert!(near(pose.opacity, 0.5, 1e-9), "{pose:?}");
    assert_eq!(tabs.len(), 4);
    for (index, (_, frame)) in tabs.into_iter().enumerate() {
        assert_eq!(by.bounds(frame), Frame { x: slot(index).x + 9., width: 80., ..slot(index) });
    }
}

#[test]
fn a_group_that_leaves_takes_its_marker_along() {
    let mut screen = flat(BAR, wide());
    screen.set("shown", Input::Bool(false));
    screen.frame_at(1.);
    assert_eq!(screen.marks(), None);
    let chosen = [("selected", Input::Int(2)), ("reorder", Input::Bool(false)), ("hidden", Input::Bool(false))];
    screen.answer(&[("shown", Input::Bool(true)), ("group", Input::Record(&chosen))]);
    assert_eq!(screen.marker(2.), slot(2));
    assert!(!screen.asks());
    assert_eq!(flat(&swapped(BAR, META, ""), wide()).marks(), None);
}

#[test]
fn a_click_previews_then_selects() {
    let mut screen = flat(BAR, wide());
    screen.tap_tab(2);
    assert_eq!(screen.told_log(), "p2a;s2;p-1a;");
    assert_eq!(screen.marker(1.), slot(2));
    screen.tap_tab(2);
    assert_eq!(screen.told_log(), "p2a;s2;p-1a;p2a;r2;p-1a;");
    let mut screen = flat(BAR, mirrored());
    screen.tap_tab(0);
    assert_eq!(screen.told_log(), "p3a;s3;p-1a;");
    assert_eq!(screen.marker(2.), slot(0));
}

#[test]
fn a_move_under_three_points_stays_a_click() {
    let mut screen = flat(BAR, wide());
    screen.down(item(1), 34.);
    screen.drag_to(item(1) + 2., 34.);
    screen.up(item(1) + 2., 34.);
    assert_eq!(screen.told_log(), "p1a;s1;p-1a;");
}

#[test]
fn a_drag_previews_each_tab_and_selects_the_nearest() {
    let mut screen = flat(BAR, wide());
    screen.down(item(0), 34.);
    screen.drag_to(item(0) + 50., 34.);
    assert_eq!(screen.marker(1.), lifted(moved(slot(0), 50., 0.), false));
    assert!(!screen.asks());
    screen.drag_to(item(2), 34.);
    screen.drag_to(item(2), 34.);
    screen.up(item(3), 99.);
    assert_eq!(screen.told_log(), "p0a;p1;p2;p3;s3d;p-1a;");
    assert_eq!(screen.marker(2.), slot(3));
}

#[test]
fn the_pressed_tab_grows_and_the_marker_rises() {
    let mut screen = flat(&pictured(), wide());
    let grown = Frame { x: slot(1).x - 98. * 0.075, y: 1., width: 98. * 1.15, height: 46. };
    screen.down(item(1), 34.);
    screen.frame_at(0.1);
    assert!(screen.asks());
    let early = screen.drawn_tab(0.1, "b");
    assert!(early.width > 98. && early.width < grown.width, "{early:?}");
    assert_eq!(screen.marker(1.), lifted(slot(1), false));
    assert_eq!(shut(&screen.marks().unwrap()), [1., 0.]);
    let full = screen.drawn_tab(1., "b");
    assert!(near(full.x, grown.x, 1e-9) && near(full.height, grown.height, 1e-9), "{full:?}");
    assert_eq!(screen.drawn_tab(1., "c"), slot(2));
    assert!(!screen.asks());
    screen.up(item(1), 34.);
    assert_eq!(screen.marker(2.), slot(1));
    assert_eq!(shut(&screen.marks().unwrap()), [0., 0.]);
    assert_eq!(screen.drawn_tab(2., "b"), slot(1));
    assert!(!screen.asks());
}

#[test]
fn the_marker_keeps_gliding_to_a_pressed_tab_across_a_render() {
    let mut screen = flat(BAR, wide());
    let middle = |frame: Frame| frame.x + frame.width / 2.;
    let goal = middle(slot(2));
    let mut last = middle(screen.marker(0.));
    screen.down(item(2), 34.);
    for (time, render, lift) in [(0.05, false, false), (0.1, true, false), (0.15, false, true)] {
        if render {
            screen.set("log", Input::Text(""));
        }
        if lift {
            screen.up(item(2), 34.);
        }
        let now = middle(screen.marker(time));
        assert!(now > last && now < goal, "{time}: {now} after {last}");
        last = now;
    }
    assert_eq!(screen.marker(2.), slot(2));
}

#[test]
fn reduced_motion_neither_grows_nor_rises() {
    let mut screen = flat(&pictured(), still());
    screen.down(item(2), 34.);
    assert_eq!(screen.drawn_tab(0.1, "c"), slot(2));
    assert_eq!(screen.drawn_tab(1., "c"), slot(2));
    assert_eq!(screen.marker(1.), slot(2));
    assert_eq!(shut(&screen.marks().unwrap()), [0., 0.]);
    screen.up(item(2), 34.);
    assert_eq!(screen.told_log(), "p2;s2;p-1a;");
}

#[test]
fn reduced_motion_ends_a_press_at_once() {
    let mut screen = flat(BAR, wide());
    screen.down(item(0), 34.);
    screen.drag_to(item(2), 34.);
    screen.frame_at(1.);
    screen.surface.reduces_motion = true;
    assert_eq!(screen.marker(1.), slot(0));
    assert_eq!(shut(&screen.marks().unwrap()), [0., 0.]);
    assert!(!screen.asks());
    screen.surface.reduces_motion = false;
    screen.up(item(2), 34.);
    assert_eq!(screen.told_log(), "p0a;p2;p-1;");
}

#[test]
fn escape_and_a_lost_window_keep_the_old_tab() {
    let mut screen = flat(BAR, wide());
    screen.frame_at(0.5);
    screen.down(item(0), 34.);
    screen.drag_to(item(2), 34.);
    screen.escape();
    screen.frame_at(1.);
    screen.up(item(2), 34.);
    assert_eq!(screen.told_log(), "p0a;p2;p-1a;");
    assert_eq!(screen.marker(2.), slot(0));
}

#[test]
fn disabled_busy_and_hidden_groups_let_presses_through_and_end_a_drag() {
    let closes: [(&str, fn(&mut Screen)); 3] = [
        ("locked", |screen| screen.set("locked", Input::Bool(true))),
        ("waiting", |screen| screen.set("waiting", Input::Bool(true))),
        ("hidden", |screen| screen.choose(screen.now, 0, false, true)),
    ];
    for (name, close) in closes {
        let mut closed = flat(BAR, wide());
        close(&mut closed);
        closed.frame();
        closed.tap_tab(2);
        assert_eq!(closed.told_log(), "", "{name}");
        let mut screen = flat(BAR, wide());
        screen.down(item(0), 34.);
        screen.drag_to(item(2), 34.);
        close(&mut screen);
        screen.frame_at(1.);
        screen.up(item(2), 34.);
        assert_eq!(screen.told_log(), "p0a;p2;p-1;", "{name}");
    }
}

#[test]
fn a_tab_that_joins_during_a_press_leaves_no_tab_marked() {
    let rect = "Rect().frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4)";
    let image = "ZStack(alignment: .topLeading) { Image(tabs[i]).frame(width: 40, height: i == (preview >= 0 ? preview : group.selected) ? 30 : 20) }.frame(width: 78, height: 40).margin(leading: 4 + i * 78, top: 4)";
    let source = swapped(BAR, rect, image);
    let source = swapped(&source, "state shown = true", "state shown = true\nstate preview = -1");
    let source = swapped(&source, "on tabPreview(index, animated) {", "on tabPreview(index, animated) { preview = index;");
    let marked = |screen: &mut Screen, time: f64| -> String {
        screen.drawn_tabs(time).into_iter().filter(|tab| tab.1.height > 26.).map(|tab| tab.0).collect()
    };
    let mut screen = flat(&source, wide());
    assert_eq!(marked(&mut screen, 0.1), "a");
    screen.down(item(2), 34.);
    assert_eq!(marked(&mut screen, 0.2), "c");
    let tabs = ["a", "b", "c", "d", "e"].map(Input::Text);
    screen.set_at(0.3, "tabs", Input::List(&tabs));
    let held = marked(&mut screen, 0.4);
    screen.up(item(2), 34.);
    let released = marked(&mut screen, 1.);
    assert_eq!(screen.told_log(), "p2a;p-1;");
    assert_eq!([held, released, marked(&mut screen, 2.)], ["a", "a", "a"]);
}

#[test]
fn a_field_in_a_tab_takes_the_press_before_the_group() {
    let pressed = |content: &str, bar: &str| {
        let mut screen = flat(&swapped(bar, "Rect().frame(", &format!("ZStack {{ {content} }}.frame(")), wide());
        screen.tap(item(2), 34.);
        screen
    };
    assert_eq!(pressed("SearchField(\"Find\").fillWidth().fillHeight()", BAR).told_log(), "");
    let mut field = pressed("TimePicker(time: [\"hours\": 12, \"minutes\": 34]).fillWidth().fillHeight()", BAR);
    assert_eq!(field.told_log(), "");
    assert!(field.edits());
    let button = "Button(\"Go\") { log = log + \"button;\" }.fillWidth().fillHeight()";
    assert_eq!(pressed(button, BAR).told_log(), "p2a;s2;p-1a;");
    let hidden = "Text { Span(\"MM\").spoiler() }.frame(width: 98, height: 40).onTextAction { log = log + phase + \";\" }";
    assert_eq!(pressed(hidden, BAR).told_log(), "p2a;s2;p-1a;");
    assert_eq!(pressed(hidden, &swapped(BAR, META, "")).told_log(), "reveal;");
}

#[test]
fn presses_beside_the_round_ends_fall_through() {
    let mut screen = flat(BAR, wide());
    screen.click(21., 11.);
    assert_eq!(screen.told_log(), "");
    screen.click(21., 34.);
    assert_eq!(screen.told_log(), "p0a;r0;p-1a;");
}

#[test]
fn a_held_tab_follows_the_pointer_and_moves_when_it_lands() {
    let mut screen = movable(0, wide());
    screen.lift_tab(0, item(1) + 30., 34.);
    let held = moved(slot(1), 30., 0.);
    let tabs = screen.drawn_tabs(1.1);
    assert_eq!(tabs.iter().map(|tab| &tab.0[..]).collect::<String>(), "bcda");
    assert_eq!(tabs[3].1, held);
    assert!(screen.asks());
    assert!(near(tabs[0].1.x, 4. + 98. * (1. - eased(0.1)), 1e-6), "{:?}", tabs[0]);
    let marks = screen.marks().unwrap();
    assert_eq!((marks[5], shut(&marks)), (0., [0., 1.]));
    assert_eq!(Frame { x: marks[7], y: marks[8], width: marks[9], height: marks[10] }, lifted(held, false));
    assert_eq!(marks[11], 28.);
    assert_eq!(screen.drawn_tab(2., "b"), slot(0));
    assert!(!screen.asks());
    assert_eq!(screen.told_log(), "p0a;p-1;");

    screen.drop_tab(item(1) + 30., 34.);
    assert_eq!(screen.told_log(), "p0a;p-1;m01;");
    let tabs = screen.drawn_tabs(2.);
    assert_eq!(tabs[3], ("a".to_owned(), held));
    let mut expected = slots("bacd");
    expected.insert("a".to_owned(), held);
    assert_eq!(tabs.into_iter().collect::<BTreeMap<_, _>>(), expected);
    let landing = screen.drawn_tab(2.1, "a");
    assert!(near(landing.x, 4. + 98. + 30. * (1. - eased(0.1)), 1e-6), "{landing:?}");
    let marks = screen.marks().unwrap();
    assert!(near(marks[5], eased(0.1), 1e-6) && near(marks[12], 1. - eased(0.1), 1e-6), "{marks:?}");
    let tabs = screen.drawn_tabs(2.3);
    assert_eq!(tabs.iter().map(|tab| &tab.0[..]).collect::<String>(), "bacd");
    assert_eq!(tabs.into_iter().collect::<BTreeMap<_, _>>(), slots("bacd"));
    assert_eq!(screen.marker(2.3), slot(1));
    assert!(!screen.asks());
}

#[test]
fn the_marker_stays_with_the_selected_tab() {
    let mut screen = movable(1, wide());
    screen.lift_tab(0, item(2), 34.);
    screen.drop_tab(item(2), 34.);
    assert_eq!(screen.told_log(), "p0a;p-1;m02;");
    assert_eq!(screen.marker(3.), slot(0));
    assert_eq!(screen.placed_tabs(3.), slots("bcad"));
}

#[test]
fn a_refused_order_settles_back() {
    let mut screen = movable(0, wide());
    screen.lift_tab(0, item(2), 34.);
    screen.up(item(2), 34.);
    assert_eq!(screen.placed_tabs(3.), slots("abcd"));
    assert_eq!(screen.marker(3.5), slot(0));
    assert!(!screen.asks());
}

#[test]
fn a_short_hold_or_a_fixed_order_selects() {
    let mut quick = movable(0, wide());
    quick.down(item(0), 34.);
    quick.frame_at(0.25);
    quick.drag_to(item(2), 34.);
    quick.up(item(2), 34.);
    assert_eq!(quick.told_log(), "p0a;p2;s2d;p-1a;");
    for (hold, told) in [(0.1, "p0a;p3;s3d;p-1a;"), (0.3, "p0a;p-1;m03;")] {
        let mut screen = movable(0, wide());
        screen.down(item(0), 34.);
        screen.frame_at(hold);
        screen.drag_to(item(3), 34.);
        screen.up(item(3), 34.);
        assert_eq!(screen.told_log(), told, "{hold}");
    }
    let mut fixed = flat(BAR, wide());
    fixed.lift_tab(0, item(2), 34.);
    fixed.up(item(2), 34.);
    assert_eq!(fixed.told_log(), "p0a;p2;s2d;p-1a;");
}

#[test]
fn a_reorder_ends_far_outside_or_by_escape_without_a_move() {
    let grabs = |screen: &Screen| screen.page.snapshot().unwrap().layout.holds_tab();
    let far = 10. + 48. + 21.;
    let ends: [(&str, fn(&mut Screen, f64)); 4] = [
        ("", |screen, far| screen.drop_tab(item(2), far)),
        ("", |screen, _| screen.drop_tab(item(2), -70.)),
        ("", |screen, _| screen.escape()),
        ("m02;", |screen, far| screen.drop_tab(item(2), far - 2.)),
    ];
    for (moves, end) in ends {
        let mut screen = movable(0, wide());
        assert!(!grabs(&screen));
        screen.lift_tab(0, item(2), 34.);
        assert!(grabs(&screen));
        end(&mut screen, far);
        assert!(!grabs(&screen));
        screen.up(item(2), 34.);
        assert_eq!(screen.told_log(), format!("p0a;p-1;{moves}"));
        assert_eq!(screen.placed_tabs(3.), slots(if moves.is_empty() { "abcd" } else { "bcad" }));
        assert_eq!(screen.marker(3.), slot(if moves.is_empty() { 0 } else { 2 }));
    }
}

#[test]
fn a_tab_that_returns_to_its_slot_reports_no_move() {
    let mut screen = movable(0, wide());
    screen.lift_tab(1, item(2), 34.);
    screen.drag_to(item(1), 34.);
    screen.up(item(1), 34.);
    assert_eq!(screen.told_log(), "p1a;p-1;");
}

#[test]
fn right_to_left_tabs_move_towards_the_pointer() {
    let mut screen = movable(0, mirrored());
    screen.lift_tab(0, item(2), 34.);
    screen.drop_tab(item(2), 34.);
    assert_eq!(screen.told_log(), "p3a;p-1;m31;");
    assert_eq!(screen.placed_tabs(3.), slots("cbda"));
}

#[test]
fn reduced_motion_reorders_without_a_plate() {
    let mut screen = movable(0, still());
    screen.lift_tab(0, item(2), 34.);
    assert_eq!(screen.placed_tabs(1.), slots("bcad"));
    assert_eq!(screen.marker(1.), slot(2));
    let marks = screen.marks().unwrap();
    assert_eq!((marks[5], shut(&marks)), (1., [0., 0.]));
    assert!(!screen.asks());
}

fn shot(source: &str, dark: bool, play: impl FnOnce(&mut Screen)) -> Picture {
    let source = if source.contains("state group = nil") { source.to_owned() } else { chosen(source, 1, true, false) };
    let mut screen = flat(&source, Surface { dark, ..wide() });
    play(&mut screen);
    screen.picture()
}

fn plain(marker: &str, tiles: &[(f64, f64)]) -> String {
    let tiles: Vec<_> = tiles.iter().map(|(x, scale)| format!("{TILE}.scale({scale}).offset(x: {x}, y: 24)")).collect();
    let tiles = tiles.join("\n");
    format!("state group = nil\nZStack(alignment: .topLeading) {{\n{marker}\n{tiles}\n}}.fillWidth().fillHeight()")
}

fn pill(Frame { x, y, width, height }: Frame, opacity: f64) -> String {
    let fill = format!("Rect().fill(color(.text, opacity: {opacity})).frame(width: {width}, height: {height})");
    format!("{fill}.cornerRadius({}, curve: \"continuous\").offset(x: {x}, y: {y})", height / 2.)
}

fn plate(Frame { x, y, width, height }: Frame, opacity: f64) -> String {
    let card = format!("ZStack {{ }}.frame(width: {width}, height: {height}).background(color(.card, opacity: 0.85))");
    let edge = "cornerRadius(28, curve: \"continuous\").border(color(.text, opacity: 0.1), width: 0.5)";
    let shadow = "shadow(color: .black, radius: 10, x: 0, y: 2, opacity: 0.2, path: false)";
    format!("{card}.{edge}.{shadow}.opacity({opacity}).offset(x: {x}, y: {y})")
}

fn tiled() -> String {
    swapped(BAR, "Rect().frame(", &format!("ZStack {{ {TILE} }}.frame("))
}

#[test]
fn the_marker_has_the_look_of_the_mac() {
    let bar = tiled();
    let marker = moved(slot(1), 20., 10.);
    let (raised, carried) = (lifted(marker, false), moved(lifted(marker, false), 98., 0.));
    let press = |screen: &mut Screen| {
        screen.down(item(1), 34.);
        screen.frame_at(1.);
    };
    for dark in [false, true] {
        let ink = if dark { 0.12 } else { 0.08 };
        let rest = shot(&bar, dark, |_| ());
        assert_eq!(rest, shot(&plain(&pill(marker, ink), &[(24., 1.), (122., 1.), (220., 1.), (318., 1.)]), dark, |_| ()));
        let pressed = shot(&bar, dark, press);
        let twin = format!("{}\n{}", pill(raised, ink), plate(raised, 1.));
        assert_eq!(pressed, shot(&plain(&twin, &[(24., 1.), (122., 1.15), (220., 1.), (318., 1.)]), dark, |_| ()));
        let moving = shot(&bar, dark, |screen| {
            press(screen);
            screen.drag_to(item(2), 34.);
            screen.frame_at(2.);
        });
        assert_eq!(moving, shot(&plain(&plate(carried, 1.), &[(24., 1.), (122., 1.), (318., 1.), (220., 1.)]), dark, |_| ()));
        assert!(rest != pressed && pressed != moving && rest != moving);
    }
    let mut twin = String::new();
    let landing = shot(&bar, false, |screen| {
        press(screen);
        screen.drag_to(item(1) + 5., 34.);
        screen.frame_at(2.);
        screen.up(item(1) + 5., 34.);
        screen.frame_at(2.1);
        let marks = screen.marks().unwrap();
        assert!(near(marks[5], 1. - marks[12], 0.001), "{marks:?}");
        assert!(near(marks[12], 0.35, 0.25), "{marks:?}");
        let tabs = ["a", "c", "d", "b"].map(|tab| {
            let e = screen.element(&format!("tabs.item.{tab}"));
            let [x, scale] = screen.page.snapshot().unwrap().layout.tab_item(e).unwrap();
            (x + 20., scale)
        });
        let place = |at: usize| Frame { x: marks[at] + 20., y: marks[at + 1] + 10., width: marks[at + 2], height: marks[at + 3] };
        twin = plain(&format!("{}\n{}", pill(place(0), 0.08 * marks[5]), plate(place(7), marks[12])), &tabs);
    });
    assert_eq!(landing, shot(&twin, false, |_| ()));
    for container in ["", ".id(\"tabs.items\").margin(leading: 6)"] {
        let other = swapped(&bar, ".id(\"tabs.items\")", container);
        assert_eq!(shot(&other, false, |_| ()), shot(&bar, false, |_| ()), "{container}");
    }
}

#[test]
fn the_marker_goes_along_once_when_an_update_moves_the_bar() {
    let glide = "state far = false\non glide() { withAnimation(1) { far = true } }\n";
    let place = "margin(leading: far ? 60 : 20, top: 10)";
    let bar = format!("{glide}{}", swapped(&tiled(), "margin(leading: 20, top: 10)", place));
    let row = format!("for i in range(4) {{ {TILE}.margin(leading: 4 + i * 98, top: 14) }}");
    let twin = format!(
        "{glide}state group = nil\nZStack(alignment: .topLeading) {{ ZStack(alignment: .topLeading) {{\n{}\n{row}\n}}.frame(width: 400, height: 48).{place} }}.fillWidth().fillHeight()",
        pill(slot(1), 0.08)
    );
    let wait = |time: f64| {
        move |screen: &mut Screen| {
            if time > 0. {
                screen.send("glide", &[]);
                screen.frame();
                screen.frame_at(time);
            }
        }
    };
    let shots = [0., 0.4, 2.].map(|time| {
        let shown = shot(&bar, false, wait(time));
        assert_eq!(shown, shot(&twin, false, wait(time)), "{time}");
        shown
    });
    assert!(shots[0] != shots[1] && shots[1] != shots[2] && shots[0] != shots[2]);
}

#[test]
fn copies_of_a_bar_share_its_one_marker() {
    let group = ".id(\"tabs\").frame(width: 400, height: 48)";
    let copied = |source: &str| {
        let copies = swapped(source, group, &format!("{group}.replicate(count: 2, y: 40)"));
        [&copies, source].map(|source| {
            let screen = flat(source, wide());
            let shown = screen.page.snapshot().unwrap();
            let commands = &shown.display.drawing().unwrap().commands;
            let is_copied = commands.iter().enumerate().any(|(at, command)| match command.step {
                Step::Group { effect: Effect::Replicate { .. }, end } => {
                    commands[at..end as usize].iter().any(|command| matches!(command.step, Step::Fill { .. }))
                }
                _ => false,
            });
            (screen.fills(), is_copied)
        })
    };
    let [bars, bar] = copied(&swapped(BAR, ".id(\"tabs.items\")", ""));
    assert_eq!((bars.0.len(), &bars), (1, &bar));
    let [lists, list] = copied(BAR);
    assert_eq!((&lists.0, lists.1, list.1), (&list.0, true, false));
}

#[test]
fn a_screen_reader_sees_the_tabs_and_presses_their_own_handlers() {
    let read = |handler: &str| {
        let item = ".id(\"tabs.item.\" + tabs[i])";
        let label = "accessibility(tabs[i], role: \"radioButton\", value: i == group.selected)";
        let bar = swapped(BAR, item, &format!("{item}{handler}.{label}"));
        swapped(&bar, ".id(\"tabs\")", ".id(\"tabs\").accessibility(\"Tabs\", role: \"tabGroup\")")
    };
    let own = ".onTap { group = [\"selected\": i, \"reorder\": false, \"hidden\": false] }";
    for (handler, pressed) in [("", false), (own, true)] {
        let mut screen = flat(&chosen(&read(handler), 1, false, false), wide());
        let rows = screen.spoken_rows();
        assert_eq!(rows.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["Tabs", "a", "b", "c", "d"]);
        assert_eq!(rows.iter().map(|row| row.on).collect::<Vec<_>>(), [None, Some(false), Some(true), Some(false), Some(false)]);
        let e = screen.page.named_instance("tabs.item.d").unwrap();
        let tab = screen.page.session().instances()[e as usize].identity;
        screen.frame_at(1.);
        assert_eq!(screen.act_on(tab, AccessAction::Press), pressed);
        assert_eq!(screen.told_log(), "");
        assert_eq!(screen.marker(1.), slot(1));
        assert_eq!(screen.marker(1.2).x > slot(1).x, pressed);
        assert_eq!(screen.marker(2.), slot(if pressed { 3 } else { 1 }));
        let on: Vec<_> = screen.spoken_rows().iter().map(|row| row.on).collect();
        assert_eq!(on, [None, Some(false), Some(!pressed), Some(false), Some(pressed)]);
    }
}

#[test]
fn a_document_reorder_during_a_drag_does_not_move_a_different_tab() {
    let mut screen = movable(0, wide());
    screen.lift_tab(0, item(2), 34.);
    assert!(screen.page.snapshot().unwrap().layout.holds_tab());
    let order = ["d", "b", "c", "a"].map(Input::Text);
    let group = [("selected", Input::Int(3)), ("reorder", Input::Bool(true)), ("hidden", Input::Bool(false))];
    screen.answer(&[("tabs", Input::List(&order)), ("group", Input::Record(&group))]);
    screen.frame_at(1.5);
    screen.up(item(2), 34.);
    let events = screen.take();
    assert!(!events.iter().any(|event| event.starts_with("reorder ")), "{events:?}");
    assert_eq!(screen.placed_tabs(3.), slots("dbca"));
    assert!(!screen.page.snapshot().unwrap().layout.holds_tab());
    screen.down(item(0), 34.);
    screen.frame_at(4.);
    screen.drag_to(item(1), 34.);
    screen.up(item(1), 34.);
    assert_eq!(screen.take(), ["reorder 0 1"]);
}

#[test]
fn a_document_reorder_during_a_click_does_not_select_a_different_tab() {
    for reorder in [false, true] {
        let mut screen = flat(&chosen(&pictured(), 0, reorder, false), wide());
        // Press b, then let the host select its original a at the new slot.
        screen.down(item(1), 34.);
        let order = ["b", "d", "c", "a"].map(Input::Text);
        let group = [("selected", Input::Int(3)), ("reorder", Input::Bool(reorder)), ("hidden", Input::Bool(false))];
        screen.answer(&[("tabs", Input::List(&order)), ("group", Input::Record(&group))]);
        screen.up(item(1), 34.);
        assert_eq!(screen.selected(), 3, "{reorder}: {}", screen.told_log());
        assert_eq!(screen.marker(2.), slot(3));
        assert_eq!(screen.placed_tabs(2.), slots("bdca"));
        screen.tap_tab(1);
        assert_eq!(screen.selected(), 1);
    }
}

#[test]
fn a_press_survives_a_render_that_still_names_a_missing_tab() {
    let source = r#"meta tabGroup = "tabs"
meta tabGroupState = "group"
meta structuralAnimation = 0
meta tabGroupElasticSelection = true
state group = ["selected": 9, "reorder": false, "hidden": false]
state tabs = range(4)
state width = 333.0
state log = ""
on tabPreview(index, animated) { log = log + "p" + str(index) + ";" }
on tabSelect(index, dragged) {
    log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
    group = ["selected": index, "reorder": group.reorder, "hidden": group.hidden]
}
on tabRepeat(index) { log = log + "r" + str(index) + ";" }
on tabReorder(from, to) { log = log + "m" + str(from) + str(to) + ";" }
func left(i) = floor((4 + (width - 8) * i / max(1, count(tabs))) * 2) / 2
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            for i in range(count(tabs)) key tabs[i] {
                Rect().background(.text).frame(width: left(i + 1) - left(i), height: 40)
                    .margin(leading: left(i), top: 4).id("tabs.item." + str(tabs[i]))
                    .accessibility(str(tabs[i]), role: "radioButton", value: i == group.selected)
            }
        }.id("tabs.items").frame(width: width, height: 48).background(.surface)
    }.id("tabs").frame(width: width, height: 48).background(.surface)
        .margin(leading: 20, top: 100).accessibility("Tabs", role: "tabGroup")
}.frame(width: 560, height: 200)"#;
    let mut device = surface(560., 200.);
    device.grid.backing = 2.;
    let mut screen = flat(source, device);
    assert_eq!(screen.marker(1.), Frame { x: 247.5, y: 4., width: 81.5, height: 40. });
    let x = 20. + (85. + 166.5) / 2.;
    let y = 100. + 24.;
    screen.down(x, y);
    screen.set_at(1., "group", Input::Record(&[("selected", Input::Int(9)), ("badge", Input::Int(1))]));
    screen.frame_at(1.);
    assert!(screen.page.snapshot().unwrap().layout.tab_pressed());
    screen.up(x, y);
    screen.frame_at(1.);
    assert_eq!(screen.told_log(), "p1;s1;p-1;");
}
