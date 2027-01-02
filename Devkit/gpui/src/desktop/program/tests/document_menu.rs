use super::{*, hovered_submenu::{Real, part}};
use loom_tools::{json, runner::menus::{self, Menu}};

fn opened(page: &Page, items: &str) {
    let rows = Rc::new(Real(Menu::read(json::parse(items).unwrap().as_list().unwrap(), &|_| false)));
    assert_eq!(page.open_menu(rows, None, true), Ok(true));
}

fn chosen(source: &str, size: [f32; 2], step: impl FnMut(u32, &Page) -> bool) -> (Vec<String>, image::RgbaImage) {
    let menu = MenuPage { bytes: menus::chrome().unwrap().into(), environment: Rc::new(|_| menus::environment(&[])) };
    film_with(source, size, Some(menu), step)
}

fn middle(page: &Page, row: usize) -> [f32; 2] {
    let [x, y, width, height] = part(page, 0, row).unwrap();
    [(x + width / 2.) as f32, (y + height / 2.) as f32]
}

fn choose(page: &Page, row: usize) {
    let [x, y] = middle(page, row);
    click(page, x, y);
}

const ACTIONS: &str = r#"["Reply",{"title":"Info","header":true},{"title":"Pin","id":"pin","enabled":false},{"title":"Mute","id":"mute"},{"title":"Delete","id":"delete"}]"#;

#[test]
fn a_header_and_a_disabled_row_keep_the_menu_and_a_pick_closes_it() {
    let (heard, _) = chosen("Rect().fill(.blue).fillWidth().fillHeight()", [480., 400.], |index, page| {
        match index {
            0 | 5 => page.mouse(Mouse::Moved, [40., 30.], false, 1),
            1 | 6 => opened(page, ACTIONS),
            2 => choose(page, 1),
            3 => {
                assert!(page.has_popup(), "header");
                choose(page, 2);
            }
            4 => {
                assert!(page.has_popup(), "disabled");
                choose(page, 4);
            }
            7 => {
                assert!(page.has_popup(), "again");
                choose(page, 0);
            }
            8 => assert!(!page.has_popup()),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["picked 0 4", "picked 0 0"]);
}

#[test]
fn an_open_menu_takes_the_text_and_the_keys_from_the_field_under_it() {
    let source = r#"
        state text = ""
        VStack(spacing: 0) {
            TextField("Name", text: $text).id("name").frame(width: 200, height: 40).onChange { emit("typed", newValue) }
            Rect().fill(.blue).fillWidth().fillHeight()
        }
    "#;
    let (heard, _) = chosen(source, [300., 300.], |index, page| {
        match index {
            0 => page.focus_field("name", false),
            1 => page.type_character("a"),
            2 => page.mouse(Mouse::Moved, [200., 200.], false, 1),
            3 => opened(page, r#"["One","Two"]"#),
            4 => page.type_character("t"),
            5 => ["backspace", "delete", "escape"].into_iter().for_each(|key| press(page, key)),
            6 => {
                assert!(!page.has_popup());
                page.type_character("b");
            }
            _ => return false,
        }
        true
    });
    assert_eq!(heard, [r#"typed Text("a")"#, "closed", r#"typed Text("ab")"#]);
}

#[test]
fn a_long_menu_stays_in_the_window_scrolls_and_closes_when_the_size_changes() {
    let items = format!("[{}]", (0..40).map(|row| format!(r#""Row {row}""#)).collect::<Vec<_>>().join(","));
    let (heard, _) = chosen("Rect().fill(.blue).fillWidth().fillHeight()", [480., 400.], |index, page| {
        let inside = |page: &Page| {
            let (level, [x, y]) = page.levels()[0].clone();
            let [width, height] = level.0.view.get().size;
            assert!(x >= 0. && y >= 0. && x + width <= 480. + 2. * 10. && y + height <= 400. + 2. * 10., "{x} {y} {width} {height}");
            assert!(height > 300., "{height}");
        };
        match index {
            0 | 5 => page.mouse(Mouse::Moved, [470., 390.], false, 1),
            1 | 6 => opened(page, &items),
            2 => {
                inside(page);
                press(page, "up");
            }
            3 => page.wait(1.),
            4 => {
                let [_, y, _, height] = part(page, 0, 39).unwrap();
                let (level, [_, top]) = page.levels()[0].clone();
                assert!(y >= top && y + height <= top + level.0.view.get().size[1], "{y} {height}");
                press(page, "enter");
            }
            7 => {
                assert!(page.has_popup());
                page.frame([480., 300.], 1., page.0.view.get().now);
                assert!(!page.has_popup());
            }
            _ => return false,
        }
        true
    });
    assert_eq!(heard.iter().filter(|line| !line.starts_with("more ")).collect::<Vec<_>>(), ["picked 0 39", "closed"]);
}

#[test]
fn a_menu_closes_when_its_window_stops_being_key() {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile("Rect().fillWidth().fillHeight()", &options).unwrap().document.encoded().unwrap();
    let menu = MenuPage { bytes: menus::chrome().unwrap().into(), environment: Rc::new(|_| menus::environment(&[])) };
    let document = Document {
        bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, background: None, glass: None,
        state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(), pictures: Rc::new(|_| None),
        models: Vec::new(), sounds: None, fonts: None, menu: Some(menu), is_fixture: false, checks_words: false,
    };
    let heard = Heard::default();
    let _shown = Shown;
    let page = Page::start(document, [300., 300.], 1., false, Box::new(Told(heard.clone()))).unwrap();
    show(&page);
    let active = window::ACTIVE.replace(true);
    page.frame([300., 300.], 1., 1.);
    opened(&page, r#"["One"]"#);
    page.frame([300., 300.], 1., 2.);
    assert!(page.has_popup());
    window::ACTIVE.set(false);
    page.frame([300., 300.], 1., 3.);
    window::ACTIVE.set(active);
    assert!(!page.has_popup());
    assert_eq!(heard.take(), ["closed"]);
}

#[test]
fn a_control_keeps_the_focus_after_its_menu_and_opens_it_again_at_its_middle() {
    let source = r#"ZStack(alignment: .topLeading) { Rect().frame(width: 60, height: 40).margin(leading: 20, top: 10).onTap { emit("long") } }.fillWidth().fillHeight()"#;
    let mut corners = Vec::new();
    let (heard, _) = film(source, [300., 300.], |index, page| {
        match index {
            0 => click(page, 50., 30.),
            1 => corners.push(page.levels()[0].1),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["long", "more 0"]);
    let mut focused = None;
    let mut keyed = Vec::new();
    let (heard, _) = film(source, [300., 300.], |index, page| {
        let mut same = || {
            let now = page.with(|page| page.focused_identity()).unwrap();
            assert!(now.is_some() && focused.is_none_or(|before| now == Some(before)), "{now:?} {focused:?}");
            focused = now;
        };
        match index {
            0 => press(page, "tab"),
            1 => {
                same();
                press(page, "space");
            }
            2 | 4 => {
                keyed.push(page.levels()[0].1);
                ["down", "down", "down", "enter"].into_iter().for_each(|key| press(page, key));
            }
            3 => {
                assert!(!page.has_popup());
                same();
                press(page, "enter");
            }
            5 => {
                assert!(!page.has_popup());
                same();
            }
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["long", "more 0", "picked 0 2", "long", "more 0", "picked 0 2"]);
    assert_eq!(keyed, [corners[0]; 2]);
}

#[test]
fn a_menu_ends_a_drag_of_the_page_and_keeps_the_wheel_from_it() {
    let source = r#"
        state value = 0
        VStack(spacing: 0) {
            Slider(value, min: 0, max: 100, lineWidth: 3).linear(["live": false]).frame(width: 400, height: 40).onChange { value = newValue }.onScrub { emit("scrub", phase) }
            ScrollView { VStack(spacing: 0) { Rect().frame(width: 400, height: 100).id("top"); Rect().frame(width: 400, height: 3000) } }
        }
    "#;
    let items = format!("[{}]", (0..60).map(|row| format!(r#""Row {row}""#)).collect::<Vec<_>>().join(","));
    let top = |page: &Page| page.element_frame("top").unwrap();
    let mut rested = 0.;
    let (heard, _) = chosen(source, [480., 400.], |index, page| {
        match index {
            0 => hold(page, 100., 20.),
            1 => mouse_at(page, 200., 20., true),
            2 => {
                rested = top(page).height;
                assert_eq!(rested, 100.);
                opened(page, &items);
            }
            3 => mouse_at(page, 300., 20., true),
            4 => let_go(page, 300., 20.),
            5 => {
                let (level, [x, y]) = page.levels()[0].clone();
                let [width, height] = level.0.view.get().size;
                page.wheel_by([x + width / 2., y + height / 2.], [0., -40.]);
                page.wheel_by([460., 200.], [0., -40.]);
            }
            6 => {
                assert_eq!(top(page).height, rested);
                press(page, "escape");
            }
            7 => page.wait(1.),
            8 => page.wheel_by([300., 200.], [0., -40.]),
            9 => assert_ne!(top(page).height, rested),
            _ => return false,
        }
        true
    });
    let heard = heard.into_iter().filter(|line| line != r#"scrub Text("hover")"#).collect::<Vec<_>>();
    assert_eq!(heard, [r#"scrub Text("start")"#, r#"scrub Text("move")"#, r#"scrub Text("move")"#, r#"scrub Text("end")"#, "closed"]);
}

#[test]
fn a_screen_reader_reads_the_menu_instead_of_the_page() {
    let items = r#"["Reply",{"title":"Delete","enabled":false},{"title":"More","id":"more","checked":true},{"title":"Reactions","header":true}]"#;
    let source = r#"HStack { Text("Ann") }.onTap { }.onMenu { emit("own") }"#;
    let told = |page: &Page| {
        let (level, _) = page.levels()[0].clone();
        let [width, height] = level.0.view.get().size;
        let (_, items) = loom_bridge::spoken_items(level.0.id, false, loom_bridge::Frame { x: 0., y: 0., width, height }).unwrap();
        items.into_iter().map(|item| item.told).filter(|told| !told.label.is_empty()).collect::<Vec<_>>()
    };
    let (heard, _) = chosen(source, [300., 300.], |index, page| {
        match index {
            0 => {
                let rows = read_aloud(page);
                assert_eq!(labels(&rows), ["Ann"]);
                act(page, row(&rows, "Ann"), 1, f64::NAN, "");
                opened(page, items);
            }
            1 => {
                let rows = read_aloud(page);
                assert_eq!(labels(&rows), ["Reply", "Delete", "More", "Reactions"]);
                let told = told(page);
                let roles = told.iter().map(|told| format!("{:?}", told.role)).collect::<Vec<_>>();
                assert_eq!(roles, ["MenuItem", "MenuItem", "MenuItem", "Text"]);
                assert_eq!(told.iter().map(|told| told.is_enabled).collect::<Vec<_>>(), [true, false, true, true]);
                assert_eq!(told[2].is_selected, Some(true));
            }
            2 => {
                let rows = read_aloud(page);
                act(page, row(&rows, "More"), PRESSES, f64::NAN, "");
                assert!(!page.has_popup());
            }
            3 => assert_eq!(labels(&read_aloud(page)), ["Ann"]),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["own", "picked 0 2"]);
}
