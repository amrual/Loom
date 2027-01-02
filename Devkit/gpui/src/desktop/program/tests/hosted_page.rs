use super::*;

const PLAIN: &str = r##"Rect().fill("#00ff00").fillWidth().fillHeight()"##;
const BUSY: &str = r#"
    VStack(spacing: 0) {
        Rect().frame(width: 100, height: 50).onHover { emit("hover", hovering) }.onMenu { emit("menu") }.cursor("crosshair").tooltip("kid tip")
        Rect().frame(width: 100, height: 50).onTap { emit("tap") }
    }
"#;
const DEEPER: &str = r#"Media("deep").fillWidth().fillHeight()"#;
const ROW: &str = r#"
    VStack(spacing: 0) {
        HStack(spacing: 0) { Media("kid").frame(width: 100, height: 100); Rect().frame(width: 300, height: 100) }
            .onHover { emit("hover", hovering) }.onMenu { emit("context", x, y, rootX, rootY) }.cursor("pointer").tooltip("row tip")
        Rect().frame(width: 400, height: 50)
    }.fillWidth().fillHeight()
"#;

#[derive(Default)]
struct Hosted {
    kid: Heard,
    deep: Heard,
    pages: Vec<Page>,
}

impl Hosted {
    fn open(&mut self, page: &Page, kid: &str, deep: &str) {
        let held = put_inside(page, "kid", kid, &self.kid, "kid");
        if kid.contains("Media") {
            self.pages = vec![held.clone(), put_inside(&held, "deep", deep, &self.deep, "deep")];
        } else {
            self.pages = vec![held];
        }
    }
}

fn row(kid: &str, deep: &str, mut act: impl FnMut(usize, bool, &Page, &Hosted) -> bool) -> (Vec<String>, Hosted) {
    let mut hosted = Hosted::default();
    let (outer, _) = film(ROW, [400., 150.], |index, page| {
        if index == 0 {
            hosted.open(page, kid, deep);
            return true;
        }
        let (step, phase) = ((index as usize - 1) / 3, (index - 1) % 3);
        phase == 1 || act(step, phase == 2, page, &hosted)
    });
    (outer, hosted)
}

fn tip(page: &Page) -> Option<String> {
    page.with(|page| page.tooltip().map(|tip| tip.text.to_owned())).unwrap()
}

#[test]
fn a_row_keeps_its_hover_over_the_page_it_holds() {
    const AT: [(f32, f32); 7] = [(50., 50.), (150., 50.), (50., 50.), (60., 60.), (150., 50.), (50., 120.), (50., 50.)];
    for kid in [PLAIN, DEEPER] {
        let (outer, _) = row(kid, PLAIN, |step, is_checked, page, _| {
            if !is_checked {
                match AT.get(step) {
                    Some(&(x, y)) => mouse_at(page, x, y, false),
                    None if step == AT.len() => page.pointer(3, [0.; 2], 0, 0, 0),
                    None => return false,
                }
            }
            true
        });
        assert_eq!(outer, ["hover Bool(true)", "hover Bool(false)", "hover Bool(true)", "hover Bool(false)"], "{kid}");
    }
    let (outer, hosted) = row(BUSY, PLAIN, |step, is_checked, page, _| {
        const AT: [(f32, f32); 4] = [(50., 25.), (50., 75.), (50., 25.), (50., 120.)];
        let Some(&(x, y)) = AT.get(step) else { return false };
        if !is_checked {
            mouse_at(page, x, y, false);
        }
        true
    });
    assert_eq!(outer, ["hover Bool(true)", "hover Bool(false)"]);
    assert_eq!(hosted.kid.take(), ["kid hover Bool(true)", "kid hover Bool(false)", "kid hover Bool(true)", "kid hover Bool(false)"]);
}

#[test]
fn the_cursor_of_the_row_stays_over_a_page_that_names_none() {
    const AT: [(f32, f32); 6] = [(50., 75.), (150., 50.), (50., 75.), (50., 25.), (150., 50.), (200., 120.)];
    for (kid, deep) in [(BUSY, PLAIN), (DEEPER, BUSY)] {
        let mut seen = Vec::new();
        row(kid, deep, |step, is_checked, page, _| {
            let Some(&(x, y)) = AT.get(step) else { return false };
            if is_checked {
                seen.push(page.cursor_kind());
            } else {
                mouse_at(page, x, y, false);
            }
            true
        });
        let [pointer, crosshair] = [seen[1], seen[3]];
        assert!(pointer != 0 && crosshair != 0 && pointer != crosshair, "{seen:?}");
        assert_eq!(seen, [pointer, pointer, pointer, crosshair, pointer, 0], "{kid}");
    }
}

#[test]
fn the_tooltip_of_the_row_shows_over_a_page_without_one() {
    const AT: [(f32, f32); 5] = [(150., 50.), (50., 75.), (50., 25.), (50., 75.), (200., 120.)];
    for (kid, deep) in [(BUSY, PLAIN), (DEEPER, BUSY)] {
        let mut seen = Vec::new();
        row(kid, deep, |step, is_checked, page, hosted| {
            let Some(&(x, y)) = AT.get(step / 2) else { return false };
            let tips = || std::iter::once(page).chain(&hosted.pages).filter_map(tip).collect::<Vec<_>>();
            match (step % 2, is_checked) {
                (0, false) => mouse_at(page, x, y, false),
                (1, false) => page.wait(2.),
                (1, true) => seen.push(tips()),
                (0, true) if step == 4 => assert_eq!(tips(), Vec::<String>::new()),
                _ => (),
            }
            true
        });
        assert_eq!(seen, [&["row tip"][..], &["row tip"], &["kid tip"], &["row tip"], &[]], "{kid}");
    }
}

#[test]
fn a_press_or_a_wheel_over_a_held_page_ends_the_tooltip_of_the_row() {
    for is_wheel in [false, true] {
        let mut seen = Vec::new();
        row(BUSY, PLAIN, |step, is_checked, page, _| {
            match (step, is_checked) {
                (0, false) => mouse_at(page, 50., 75., false),
                (1, false) => page.wait(2.),
                (1, true) => seen.push(tip(page)),
                (2, false) if is_wheel => {
                    let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(-40.)));
                    page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(50., 75.), delta, ..Default::default() }));
                }
                (2, false) => click(page, 50., 75.),
                (3, false) => page.wait(2.),
                (3, true) => seen.push(tip(page)),
                (4, _) => return false,
                _ => (),
            }
            true
        });
        assert_eq!(seen, [Some("row tip".to_owned()), None], "{is_wheel}");
    }
}

#[test]
fn a_right_press_a_held_page_does_not_use_opens_the_menu_of_the_row() {
    const AT: [(f64, f64); 3] = [(50., 75.), (150., 75.), (50., 125.)];
    for (kid, deep) in [(PLAIN, PLAIN), (BUSY, PLAIN), (DEEPER, PLAIN)] {
        let (mut outer, _) = row(kid, deep, |step, is_checked, page, _| {
            let Some(&(x, y)) = AT.get(step) else { return false };
            if !is_checked {
                page.click([x, y], true);
            }
            true
        });
        outer.retain(|heard| !heard.starts_with("hover"));
        let menu = |x: f64| format!("context Double({x:?}) Double(75.0) Double({x:?}) Double(75.0)");
        assert_eq!(outer, [menu(50.), menu(150.)], "{kid}");
    }
    let (mut outer, hosted) = row(r#"Media("deep").fillWidth().fillHeight().onMenu { emit("menu") }"#, BUSY, |step, is_checked, page, _| {
        let Some(&y) = [25., 75.].get(step) else { return false };
        if !is_checked {
            page.click([50., y], true);
        }
        true
    });
    outer.retain(|heard| !heard.starts_with("hover"));
    assert_eq!(outer, Vec::<String>::new());
    let menus = |heard: &Heard| heard.take().into_iter().filter(|heard| heard.contains("menu")).collect::<Vec<_>>();
    assert_eq!((menus(&hosted.deep), menus(&hosted.kid)), (vec!["deep menu".to_owned()], vec!["kid menu".to_owned()]));
}

#[test]
fn a_wheel_gesture_of_the_outer_list_stays_with_it_when_an_inner_list_comes_under_the_pointer() {
    let source = r##"
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill("#0000ff").frame(width: 100, height: 100)
                Media("inner").frame(width: 100, height: 100)
                Rect().fill("#ffff00").frame(width: 100, height: 300)
            }
        }.frame(width: 100, height: 100)
    "##;
    let inner = r##"
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill("#ff0000").frame(width: 100, height: 40)
                Rect().fill("#00ff00").frame(width: 100, height: 160)
            }
        }.fillWidth().fillHeight()
    "##;
    for (is_moved, pauses, seen) in [(false, false, ["red", "white"]), (true, false, ["red", "white"]), (false, true, ["green", "white"])] {
        let (_, picture) = film(source, [100., 100.], |index, page| {
            let wheel = || {
                let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(-40.)));
                page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(50., 50.), delta, ..Default::default() }));
            };
            match index {
                0 => _ = put_inside(page, "inner", inner, &Heard::default(), "inner"),
                1 | 2 => wheel(),
                3 if is_moved => mouse_at(page, 50., 50., false),
                4 => wheel(),
                5 if pauses => page.wait(1.),
                6 if pauses => wheel(),
                3 | 5..=8 => (),
                _ => return false,
            }
            true
        });
        assert_eq!([color(&picture, [50, 10]), color(&picture, [50, 90])], seen, "{is_moved} {pauses}");
    }
}

pub(super) fn words(events: Vec<String>) -> Vec<String> {
    events.iter().map(|event| event.replace("Double(", "").replace("Int(", "").replace("Bool(", "").replace(".0)", "").replace(')', "")).collect()
}

fn dragged(window: &str, child: &str, from: [f32; 2], to: [f32; 2], tapped: Option<[f32; 2]>) -> (Vec<String>, Vec<String>) {
    let heard = Heard::default();
    let (outer, _) = film(window, [200., 200.], |index, page| {
        match (index, tapped) {
            (0, _) => _ = put_inside(page, "screen:child", child, &heard, "child"),
            (1, _) => hold(page, from[0], from[1]),
            (2, _) => mouse_at(page, to[0], to[1], true),
            (3, _) => let_go(page, to[0], to[1]),
            (4, Some([x, y])) => click(page, x, y),
            _ => return false,
        }
        true
    });
    (words(outer), words(heard.take()))
}

#[test]
fn an_inner_page_takes_the_drag_over_it_at_its_own_place() {
    let window = r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media("screen:child").frame(width: 200, height: 150) }"#;
    let child = r#"Rect().fillWidth().fillHeight().onTap { emit("tap") }.onDrag { emit("drag", dx, dy, x, y, ended) }"#;
    let (outer, inner) = dragged(window, child, [30., 60.], [30., 20.], None);
    assert_eq!(outer, [""; 0]);
    assert_eq!(inner, ["child drag 0 -40 30 10 false", "child drag 0 -40 30 10 true"]);
}

#[test]
fn a_handle_above_an_inner_page_takes_the_drag_and_a_disabled_one_leaves_the_tap() {
    let window = r#"ZStack(alignment: .topLeading) { Media("screen:child").frame(width: 200, height: 200); Rect().frame(width: 8, height: 200).onDrag { emit("resize", dx, ended) }; Rect().frame(width: 8, height: 200).margin(leading: 100).onDrag { emit("off") }.disabled() }"#;
    let child = r#"Rect().fillWidth().fillHeight().onTap { emit("tap") }"#;
    let (outer, inner) = dragged(window, child, [4., 100.], [60., 100.], Some([104., 100.]));
    assert_eq!(outer, ["resize 56 false", "resize 56 true"]);
    assert_eq!(inner, ["child tap"]);
}

#[test]
fn a_screen_reader_hears_the_controls_of_the_window_and_of_a_page_inside_and_no_nameless_slot() {
    use super::super::super::access;
    const OUTER: &str = r#"
        state query = ""
        VStack(spacing: 0) {
            SearchField("Search", text: $query).id("find").frame(width: 100, height: 20)
            Rect().frame(width: 100, height: 20).accessibility("Load", role: "button").onTap { emit("loaded") }
            for row in ["Ann", "Bob"] key row { Text(row).frame(width: 100, height: 20) }
            Media("app").frame(width: 100, height: 20)
            Media("kid").frame(width: 100, height: 20)
        }.frame(width: 100, height: 120, alignment: .top)
    "#;
    const INNER: &str = r#"Rect().fillWidth().fillHeight().accessibility("Inside", role: "button").onTap { emit("inside") }"#;
    let kid = Heard::default();
    let (heard, _) = film(OUTER, [100., 120.], |index, page| {
        match index {
            0 => drop(put_inside(page, "kid", INNER, &kid, "kid")),
            1 => page.focus_field("find", false),
            2 => {}
            _ => {
                access::set_active_for_test(true);
                page.describe();
                let told = access::told_for_test();
                let named = told.iter().map(|(_, _, frame, _, [label, value, _])| (if label.is_empty() { value.as_str() } else { label.as_str() }, frame[1])).collect::<Vec<_>>();
                assert_eq!(named, [("Search", 0.), ("Load", 20.), ("Ann", 40.), ("Bob", 60.), ("Inside", 100.)]);
                assert_eq!(told.iter().map(|row| row.3 >> 10 & 1).collect::<Vec<_>>(), [1, 0, 0, 0, 0]);
                for name in ["Load", "Inside"] {
                    let row = told.iter().find(|row| row.4[0] == name).unwrap();
                    page.perform(row.0, row.1, 0, f64::NAN, "");
                }
                access::set_active_for_test(false);
            }
        }
        index < 3
    });
    assert_eq!(heard, ["loaded"]);
    assert_eq!(kid.take(), ["kid inside"]);
}
