use super::*;

const PLAIN: &str = r##"Rect().fill("#00ff00").fillWidth().fillHeight()"##;
const TIPPED: &str = r#"Rect().fillWidth().fillHeight().onTap { emit("tap") }.tooltip("kid tip")"#;

struct Stage<'a> {
    page: &'a Page,
    kids: &'a [(String, Page)],
    heard: &'a Heard,
}

impl Stage<'_> {
    fn take(&self) -> Vec<String> {
        let plain = |event: &String| event.replace("Double(", "").replace("Bool(", "").replace("Int(", "").replace([')', '"'], "").replace(".0", "");
        self.heard.take().iter().map(plain).collect()
    }

    fn tips(&self) -> Vec<String> {
        std::iter::once(self.page).chain(self.kids.iter().map(|(_, kid)| kid)).filter_map(tip).collect()
    }

    fn pointer(&self, x: f32, y: f32) {
        mouse_at(self.page, x, y, false);
    }

    fn wheel(&self, x: f32, y: f32, by: f32) {
        let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(by)));
        self.page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(x, y), delta, ..Default::default() }));
    }

    fn leave(&self) {
        let exit = MouseExitEvent { position: at(-1., -1.), pressed_button: None, modifiers: Modifiers::default() };
        self.page.input(PlatformInput::MouseExited(exit));
    }
}

fn tip(page: &Page) -> Option<String> {
    page.with(|page| page.tooltip().map(|tip| tip.text.to_owned())).unwrap()
}

fn stage(source: &str, size: [f32; 2], kids: &[(&str, &str)], steps: &[&dyn Fn(&Stage)]) -> image::RgbaImage {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let compiled = |source: &str| loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let bytes = compiled(source);
    let pictures: PictureSource = Rc::new(|_| None);
    let environment = Environment::new(&[], &[]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    let heard = Heard::default();
    let (mut held, mut next) = (Vec::new(), 0);
    let picture = picture(document, size, 1., Inner(heard.clone(), "window"), |index, page| {
        if index == 0 {
            held = kids.iter().map(|&(slot, source)| {
                let name: &'static str = Box::leak(slot.to_owned().into_boxed_str());
                (slot.to_owned(), put_inside(page, slot, source, &heard, name))
            }).collect();
            return true;
        }
        page.wait(1. / 60.);
        if index % 4 != 0 {
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(&Stage { page, kids: &held, heard: &heard });
        true
    }).unwrap();
    assert_eq!(next, steps.len());
    picture
}

#[test]
fn scrolling_an_inner_page_under_the_resting_pointer_moves_the_hover_to_it() {
    let source = r#"
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 200, height: 40).onHover { emit("hover", hovering, x, y) }
                Media("child").frame(width: 200, height: 80)
                Rect().frame(width: 200, height: 400)
            }
        }.frame(width: 200, height: 200)
    "#;
    let child = r#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering, x, y) }"#;
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(10., 20.),
        &|w| w.wheel(10., 20., -60.),
        &|w| assert_eq!(w.take(), ["window hover true 10 20", "window hover false 10 80", "child hover true 10 40"]),
    ]);
}

#[test]
fn an_inner_page_taken_away_from_under_the_pointer_hands_the_hover_over_before_a_move() {
    let source = r#"
        state shown = true
        ZStack(alignment: .topLeading) {
            Rect().fillWidth().fillHeight().onHover { emit("hover", hovering, x, y) }
            if shown { Media("child").padding(10).frame(width: 200, height: 200) }
        }.fillWidth().fillHeight()
    "#;
    let child = r#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering, x, y) }"#;
    stage(source, [300., 300.], &[("child", child)], &[
        &|w| w.pointer(20., 30.),
        &|w| assert!(w.page.set("shown", Input::Bool(false))),
        &|w| {
            let heard = w.take();
            assert_eq!(heard.iter().filter(|event| event.starts_with("child")).collect::<Vec<_>>(), ["child hover true 10 20", "child hover false 10 20"]);
            assert!(heard.contains(&"window hover true 20 30".to_owned()), "{heard:?}");
            w.leave();
        },
        &|w| assert_eq!(w.take(), ["window hover false 20 30"]),
    ]);
}

#[test]
fn scrolling_the_outer_page_moves_the_hover_between_the_rows_of_one_inner_page() {
    let source = r#"
        ScrollView {
            VStack(spacing: 0) {
                Media("child").frame(width: 200, height: 80)
                Rect().frame(width: 200, height: 400)
            }
        }.frame(width: 200, height: 200)
    "#;
    let child = r#"
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onHover { emit("first", hovering, x, y) }
            Rect().frame(width: 200, height: 40).onHover { emit("second", hovering, x, y) }
        }
    "#;
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(10., 20.),
        &|w| assert_eq!(w.take(), ["child first true 10 20"]),
        &|w| w.wheel(10., 20., -30.),
        &|w| {
            assert_eq!(w.take(), ["child first false 10 50", "child second true 10 10"]);
            hold(w.page, 10., 20.);
            mouse_at(w.page, 12., 22., true);
            let_go(w.page, 12., 22.);
        },
        &|w| assert_eq!(w.take(), ["child second true 12 12"]),
    ]);
}

#[test]
fn the_hover_crosses_the_edge_of_an_inner_page_with_the_current_point() {
    let source = r#"
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onHover { emit("hover", hovering, x, y) }
            Media("child").padding(10).frame(width: 200, height: 160)
        }.fillWidth().fillHeight()
    "#;
    let child = r#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering, x, y) }"#;
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(10., 20.),
        &|w| w.pointer(20., 60.),
        &|w| w.pointer(30., 25.),
        &|w| w.pointer(40., 70.),
        &|w| w.leave(),
        &|w| assert_eq!(w.take(), [
            "window hover true 10 20", "window hover false 20 60", "child hover true 10 10",
            "child hover false 20 -25", "window hover true 30 25", "window hover false 40 70",
            "child hover true 30 20", "child hover false 30 20",
        ]),
    ]);
}

#[test]
fn a_press_inside_an_inner_page_without_a_move_hovers_it() {
    let child = r#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering, x, y) }"#;
    stage(r#"Media("child").frame(width: 200, height: 100)"#, [200., 100.], &[("child", child)], &[
        &|w| click(w.page, 10., 20.),
        &|w| w.leave(),
        &|w| assert_eq!(w.take(), ["child hover true 10 20", "child hover false 10 20"]),
    ]);
}

#[test]
fn a_wheel_that_enters_an_inner_page_leaves_the_outer_one_first() {
    let source = r#"
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onHover { emit("hover", hovering, x, y) }
            Media("child").frame(width: 200, height: 160)
        }.fillWidth().fillHeight()
    "#;
    let child = r#"
        ScrollView {
            Rect().frame(width: 200, height: 400).onHover { emit("hover", hovering, x, y) }
        }.elastic("none").fillWidth().fillHeight()
    "#;
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(10., 20.),
        &|w| w.wheel(20., 60., -5.),
        &|w| {
            assert_eq!(w.take(), ["window hover true 10 20", "window hover false 20 60", "child hover true 20 25"]);
            w.wheel(10., 20., 5.);
        },
        &|w| {
            assert_eq!(w.take(), ["child hover false 10 -20", "window hover true 10 20"]);
            w.wheel(20., 60., 5.);
        },
        &|w| assert_eq!(w.take(), ["window hover false 20 60", "child hover true 20 20"]),
    ]);
}

#[test]
fn an_inner_page_that_swallows_the_wheel_hears_the_hover_as_it_enters() {
    let child = r#"Rect().fillWidth().fillHeight().swallowsScroll().onHover { emit("hover", hovering, x, y) }"#;
    stage(r#"Media("child").fillWidth().fillHeight()"#, [200., 200.], &[("child", child)], &[
        &|w| w.wheel(15., 30., -10.),
        &|w| w.wheel(15., 30., -10.),
        &|w| w.leave(),
        &|w| assert_eq!(w.take(), ["child hover true 15 30", "child hover false 15 30"]),
    ]);
}

const LIST: &str = r#"
    ScrollView { VStack(spacing: 0) {
        for i in range(8) key i {
            HStack(spacing: 0) { Media("kid\(i)").frame(width: 100, height: 60); Rect().frame(width: 300, height: 60) }
                .onHover { emit("hover", i, hovering) }.tooltip("row \(i)")
        }
    } }.frame(width: 400, height: 300)
"#;

fn list(first: &str, rest: &str, steps: &[&dyn Fn(&Stage)]) {
    let slots = (0..8).map(|i| format!("kid{i}")).collect::<Vec<_>>();
    let kids = slots.iter().enumerate().map(|(i, slot)| (slot.as_str(), if i == 0 { first } else { rest })).collect::<Vec<_>>();
    stage(LIST, [400., 300.], &kids, steps);
}

fn rests(w: &Stage) {
    w.page.wait(2.);
}

#[test]
fn a_release_over_another_row_shows_only_the_tooltip_of_its_inner_page() {
    list(TIPPED, TIPPED, &[
        &|w| w.pointer(50., 30.),
        &rests,
        &|w| hold(w.page, 50., 30.),
        &|w| mouse_at(w.page, 50., 90., true),
        &|w| let_go(w.page, 50., 90.),
        &rests,
        &|w| assert_eq!(w.tips(), ["kid tip"]),
    ]);
}

#[test]
fn a_wheel_over_an_inner_page_with_a_tooltip_shows_none_of_the_row() {
    let none_of_the_row = |w: &Stage| {
        let tips = w.tips();
        assert!(!tips.iter().any(|tip| tip.starts_with("row")), "{tips:?}");
        w.page.wait(0.5);
    };
    list(TIPPED, TIPPED, &[
        &|w| w.pointer(50., 30.),
        &rests,
        &|w| {
            assert_eq!(w.tips(), ["kid tip"]);
            w.wheel(50., 30., -20.);
        },
        &none_of_the_row, &none_of_the_row, &none_of_the_row, &none_of_the_row, &none_of_the_row,
    ]);
}

#[test]
fn an_inner_page_scrolled_under_the_resting_pointer_is_hovered_instead_of_its_row() {
    let not_the_row = |w: &Stage| {
        assert!(!w.tips().contains(&"row 1".to_owned()), "{:?}", w.tips());
        w.page.wait(0.5);
    };
    list(PLAIN, TIPPED, &[
        &|w| w.pointer(50., 30.),
        &rests,
        &|w| {
            assert_eq!(w.tips(), ["row 0"]);
            w.wheel(50., 30., -40.);
        },
        &not_the_row, &not_the_row, &not_the_row, &not_the_row,
        &|w| assert_eq!(w.tips(), ["kid tip"]),
    ]);
}

#[test]
fn an_inner_page_glided_under_the_resting_pointer_is_hovered_instead_of_its_row() {
    let not_the_row = |w: &Stage| {
        assert!(!w.tips().contains(&"row 1".to_owned()), "{:?}", w.tips());
        w.page.wait(0.5);
    };
    let offset = |w: &Stage| loom_bridge::scroll_places(w.page.0.id, loom_bridge::Point { x: 50., y: 30. })[0][1];
    list(PLAIN, TIPPED, &[
        &|w| w.pointer(50., 30.),
        &rests,
        &|w| {
            assert_eq!(w.tips(), ["row 0"]);
            w.wheel(50., 30., -6.);
            assert!(w.page.glide([50., 30.], [0., -34.]));
            w.page.glide([50., 30.], [0., 0.]);
        },
        &not_the_row, &not_the_row, &not_the_row, &not_the_row,
        &|w| assert_eq!((offset(w), w.tips()), (40., vec!["kid tip".to_owned()])),
    ]);
}

#[test]
fn a_press_keeps_its_inner_page_while_the_rows_move_under_it() {
    let first = r##"Rect().fill("#00ff00").fillWidth().fillHeight().onHover { emit("hover", hovering) }.onTap { emit("tap") }"##;
    list(first, TIPPED, &[
        &|w| w.pointer(50., 30.),
        &|w| {
            assert_eq!(w.take(), ["window hover 0 true", "kid0 hover true"]);
            hold(w.page, 50., 30.);
        },
        &|w| w.wheel(50., 30., -40.),
        &|w| assert!(!w.take().iter().any(|event| event.starts_with("kid"))),
        &|w| let_go(w.page, 50., 30.),
        &rests,
        &|w| {
            assert_eq!(w.take().into_iter().filter(|event| event.starts_with("kid")).collect::<Vec<_>>(), ["kid0 hover false"]);
            assert_eq!(w.tips(), ["kid tip"]);
        },
    ]);
}

#[test]
fn rows_that_move_under_a_press_are_not_hovered_until_it_ends() {
    let kid = r##"Rect().fill("#00ff00").fillWidth().fillHeight().onTap { emit("tap") }"##;
    let quiet = |w: &Stage| {
        assert_eq!(w.take(), Vec::<String>::new());
        assert_eq!(w.tips(), Vec::<String>::new());
    };
    list(kid, kid, &[
        &|w| w.pointer(50., 30.),
        &|w| {
            assert_eq!(w.take(), ["window hover 0 true"]);
            hold(w.page, 50., 30.);
        },
        &|w| {
            w.take();
            w.wheel(50., 30., -40.);
        },
        &rests, &quiet,
        &|w| w.wheel(50., 30., -10.),
        &rests, &quiet,
        &|w| let_go(w.page, 50., 30.),
        &rests,
        &|w| {
            assert_eq!(w.take().into_iter().filter(|event| event.contains("hover")).collect::<Vec<_>>(), ["window hover 0 false", "window hover 1 true"]);
            assert_eq!(w.tips(), ["row 1"]);
        },
    ]);
}

#[test]
fn an_inner_page_moved_under_the_resting_pointer_shows_the_tooltip_there() {
    let source = r#"
        state space = 0
        VStack(spacing: 0) { Rect().frame(width: 400, height: space).tooltip("New"); Media("kid").frame(width: 400, height: 80); Spacer() }
    "#;
    let kid = r#"VStack(spacing: 0) { Rect().fillWidth().frame(height: 40).tooltip("high"); Rect().fillWidth().frame(height: 40).tooltip("low") }"#;
    for (space, expected) in [(20, "low"), (40, "high"), (80, "New")] {
        stage(source, [400., 300.], &[("kid", kid)], &[
            &|w| w.pointer(50., 70.),
            &rests,
            &|w| {
                assert_eq!(w.tips(), ["low"]);
                assert!(w.page.set("space", Input::Int(space)));
            },
            &rests,
            &rests,
            &|w| assert_eq!(w.tips(), [expected], "{space}"),
        ]);
    }
}

#[test]
fn an_inner_page_that_takes_the_place_of_another_under_the_resting_pointer_takes_its_tooltip() {
    let source = r#"
        state gap = 80
        VStack(spacing: 0) { Rect().frame(width: 400, height: gap); Media("a").frame(width: 400, height: 80); Media("b").frame(width: 400, height: 80); Spacer() }
    "#;
    let kid = |name: &str| format!(r#"Rect().fillWidth().fillHeight().tooltip("{name}").hoverColor(.red).onHover {{ emit("hover", hovering) }}"#);
    let [a, b] = [kid("a"), kid("b")];
    let picture = stage(source, [400., 300.], &[("a", &a), ("b", &b)], &[
        &|w| w.pointer(50., 110.),
        &rests,
        &|w| {
            assert_eq!(w.tips(), ["a"]);
            w.take();
            assert!(w.page.set("gap", Input::Int(0)));
        },
        &rests,
        &rests,
        &|w| {
            assert_eq!(w.tips(), ["b"]);
            w.pointer(51., 110.);
        },
        &|w| assert_eq!(w.take(), ["a hover false", "b hover true"]),
        &|_| (),
    ]);
    assert_eq!([color(&picture, [200, 40]), color(&picture, [200, 120])].map(|seen| seen == "red"), [false, true]);
}

#[test]
fn rows_of_inner_pages_hear_their_hover_as_the_page_scrolls_under_the_pointer() {
    let source = r#"
        ScrollView { VStack(spacing: 0) {
            for i in range(10) key i { HStack { Media("kid\(i)").fillWidth().fillHeight() }.fillWidth().frame(height: 100).onHover { emit("hover", i, hovering) } }
        } }.fillWidth().fillHeight()
    "#;
    let slots = (0..10).map(|i| format!("kid{i}")).collect::<Vec<_>>();
    let kids = slots.iter().map(|slot| (slot.as_str(), PLAIN)).collect::<Vec<_>>();
    stage(source, [400., 300.], &kids, &[
        &|w| w.pointer(100., 50.),
        &|w| {
            assert_eq!(w.take(), ["window hover 0 true"]);
            w.wheel(100., 50., -100.);
        },
        &|w| {
            assert_eq!(w.take(), ["window hover 0 false", "window hover 1 true"]);
            w.pointer(101., 50.);
        },
        &|w| assert_eq!(w.take(), Vec::<String>::new()),
    ]);
}

#[test]
fn held_text_lights_up_no_button_that_moves_under_it() {
    let source = r#"
        state note = "one two three"
        state other = "x"
        VStack(spacing: 0, alignment: .leading) {
            TextField("Note", text: $note).frame(width: 300, height: 30)
            if other != "" { Rect().frame(width: 300, height: 90) }
            Rect().frame(width: 300, height: 150).hoverColor(.red).onTap {}
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let shot = |releases: bool| {
        let picture = stage(source, [300., 300.], &[], &[
            &|w| hold(w.page, 4., 15.),
            &|w| mouse_at(w.page, 150., 60., true),
            &|w| assert!(w.page.set("other", Input::Text(""))),
            &|_| (),
            &|w| {
                if releases {
                    let_go(w.page, 150., 60.);
                }
            },
            &|_| (),
        ]);
        color(&picture, [200, 60])
    };
    assert_ne!(shot(false), "red");
    assert_eq!(shot(true), "red");
}

#[test]
fn a_held_handle_of_an_inner_page_keeps_its_pointer_over_the_outer_page() {
    let source = r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 40).cursor("pointer"); Media("child").frame(width: 200, height: 160) }"#;
    let child = r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 50).cursor("crosshair").onDrag {}; Rect().frame(width: 200, height: 110) }"#;
    let kinds = std::cell::RefCell::new(Vec::new());
    let look = |w: &Stage| kinds.borrow_mut().push(w.page.cursor_kind());
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(20., 60.),
        &look,
        &|w| hold(w.page, 20., 60.),
        &|w| mouse_at(w.page, 20., 20., true),
        &look,
        &|w| let_go(w.page, 20., 20.),
        &|w| w.pointer(21., 20.),
        &look,
    ]);
    let kinds = kinds.into_inner();
    assert!(kinds[0] != 0 && kinds[2] != 0 && kinds[0] != kinds[2], "{kinds:?}");
    assert_eq!(kinds[1], kinds[0], "{kinds:?}");
}

#[test]
fn a_view_beneath_an_inner_page_beside_it_is_not_hovered_through_it() {
    let source = r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onHover { emit("under", hovering) }
            Media("child").frame(width: 100, height: 100)
        }
    "#;
    let child = r#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering) }"#;
    stage(source, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(150., 150.),
        &|w| assert_eq!(w.take(), ["window under true"]),
        &|w| w.pointer(50., 50.),
        &|w| assert_eq!(w.take(), ["window under false", "child hover true"]),
        &|w| w.pointer(150., 150.),
        &|w| assert_eq!(w.take(), ["child hover false", "window under true"]),
    ]);
}

#[test]
fn a_slot_that_lets_the_pointer_through_and_a_view_around_an_inner_page_keep_their_hover() {
    let through = r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onHover { emit("under", hovering) }
            Media("child").frame(width: 100, height: 100)
        }
    "#;
    let around = r#"VStack(spacing: 0) { Media("child").frame(width: 200, height: 200) }.onHover { emit("around", hovering) }"#;
    let child = r#"Rect().fillWidth().fillHeight()"#;
    let bytes = loom_compiler::compile(child, &Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false })
        .unwrap().document.encoded().unwrap();
    stage(through, [200., 200.], &[], &[
        &|w| {
            let environment = Environment::new(&[], &[]).unwrap();
            let within = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment, passes_through: true };
            w.page.embed("child", within, Inner(w.heard.clone(), "child")).unwrap();
        },
        &|w| w.pointer(50., 50.),
        &|w| assert_eq!(w.take(), ["window under true"]),
    ]);
    stage(around, [200., 200.], &[("child", child)], &[
        &|w| w.pointer(50., 50.),
        &|w| assert_eq!(w.take(), ["window around true"]),
    ]);
}

#[test]
fn the_row_that_a_glide_brings_under_the_pointer_is_hovered() {
    let source = r#"ScrollView { VStack(spacing: 0) { for i in range(10) key i { Media("r\(i)").fillWidth().frame(height: 200) } } }.fillWidth().fillHeight()"#;
    let kid = r#"Rect().fillWidth().fillHeight().onHover { emit("over", hovering) }"#;
    let slots = (0..10).map(|i| format!("r{i}")).collect::<Vec<_>>();
    let kids = slots.iter().map(|slot| (slot.as_str(), kid)).collect::<Vec<_>>();
    let glide = |w: &Stage| assert!(w.page.glide([100., 100.], [0., -30.]));
    stage(source, [400., 300.], &kids, &[
        &|w| w.pointer(100., 100.),
        &|w| {
            assert_eq!(w.take(), ["r0 over true"]);
            w.wheel(100., 100., -120.);
        },
        &|w| {
            assert_eq!(w.take(), ["r0 over false", "r1 over true"]);
            w.wheel(100., 100., -20.);
            let delta = gpui::ScrollDelta::Pixels(gpui::Point::default());
            w.page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(100., 100.), delta, touch_phase: gpui::TouchPhase::Ended, ..Default::default() }));
            w.take();
        },
        &glide, &glide, &glide, &glide, &glide, &glide,
        &|w| assert_eq!(w.take(), ["r1 over false", "r2 over true"]),
    ]);
}
