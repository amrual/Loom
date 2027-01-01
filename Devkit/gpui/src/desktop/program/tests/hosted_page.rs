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
