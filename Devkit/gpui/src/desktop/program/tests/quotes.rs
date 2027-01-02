use super::{text_menus::{drag, left, right, selected}, *};

const SIZE: [f32; 2] = [200., 200.];
const CODE: &str = r#"["text": "site", "quote": ["id": "c", "code": true, "header": "Swift", "link": "copy"]]"#;

type Steps<'a> = [&'a dyn Fn(&Page)];

fn run(source: &str, size: [f32; 2], steps: &Steps<'_>) -> (Vec<String>, image::RgbaImage) {
    let colors = [("a", [0, 0, 255]), ("b", [0, 255, 0]), ("c", [255, 0, 255]), ("d", [255, 255, 0])];
    let files = colors.map(|(name, [red, green, blue])| {
        let path = std::env::temp_dir().join(format!("loom-quotes-{name}-{}-{:?}.png", std::process::id(), std::thread::current().id()));
        image::RgbaImage::from_pixel(4, 4, image::Rgba([red, green, blue, 255])).save(&path).unwrap();
        (name, path)
    });
    let named = files.clone();
    let pictures: PictureSource = Rc::new(move |name| {
        named.iter().find(|file| file.0 == name).map(|file| NamedPicture::File { path: file.1.clone(), scale: 1. })
    });
    let shown = shown_with(source, size, pictures, |index, page, _| {
        let Some(step) = steps.get(index as usize) else { return false };
        step(page);
        true
    });
    files.iter().for_each(|file| std::fs::remove_file(&file.1).unwrap());
    shown
}

fn text(spans: &str, modifiers: &str) -> String {
    format!(r#"VStack {{ Text(spans: [{spans}]).font(size: 13){modifiers}.fillWidth() }}.onLink {{ emit("open", url) }}"#)
}

fn found(picture: &image::RgbaImage, matches: impl Fn(u8, u8, u8) -> bool) -> Option<[u32; 4]> {
    picture.enumerate_pixels().filter(|(_, _, pixel)| matches(pixel[0], pixel[1], pixel[2])).fold(None, |found, (x, y, _)| {
        let [left, top, right, bottom] = found.unwrap_or([x, y, x, y]);
        Some([left.min(x), top.min(y), right.max(x), bottom.max(y)])
    })
}

fn links(page: &Page) -> Vec<(String, String, loom_bridge::Frame)> {
    let area = loom_bridge::Frame { x: 0., y: 0., width: 200., height: 200. };
    let (_, items) = loom_bridge::spoken_items(page.0.id, false, area).unwrap();
    items.into_iter().filter_map(|item| Some((item.told.label, item.told.link?, item.told.frame))).collect()
}

fn clicked(source: &str, x: f32, y: f32) -> Vec<String> {
    run(source, SIZE, &[&|page| left(page, [x, y], 1)]).0
}

fn picked(source: &str, from: [f32; 2], to: [f32; 2], clicks: usize) -> Option<String> {
    let picked = RefCell::new(None);
    run(source, SIZE, &[
        &|page| drag(page, from, &[to], clicks, Modifiers::default()),
        &|page| *picked.borrow_mut() = selected(page),
    ]);
    picked.into_inner()
}

#[test]
fn a_quote_moves_its_lines_in_and_takes_room_around_them() {
    let rows = |quote: &str| {
        let spans = format!(r#"["image": "a", "text": "*"], ["text": "\n"], ["image": "b", "text": "*"{quote}], ["text": "\n"{quote}], ["image": "c", "text": "*"{quote}], ["text": "\n"], ["image": "d", "text": "*"]"#);
        let (_, picture) = run(&text(&spans, ""), SIZE, &[]);
        let colors: [fn(u8, u8, u8) -> bool; 4] = [
            |red, green, blue| red < 40 && green < 40 && blue > 200,
            |red, green, blue| red < 40 && green > 200 && blue < 40,
            |red, green, blue| red > 200 && green < 40 && blue > 200,
            |red, green, blue| red > 200 && green > 200 && blue < 40,
        ];
        let places = colors.map(|color| found(&picture, color).unwrap_or_else(|| panic!("a picture is not drawn for {quote}")));
        places.map(|[left, top, ..]| [f64::from(left), f64::from(top) - f64::from(places[0][1])])
    };
    let plain = rows("");
    let narrow = rows(r#", "quote": ["id": "q", "space": 4]"#);
    let wide = rows(r#", "quote": ["id": "q", "space": 10]"#);
    assert_eq!(plain.map(|place| place[0] - plain[0][0]), [0.; 4]);
    assert!((plain[0][0] - 1.25).abs() <= 0.25, "{plain:?}");
    assert_eq!(std::array::from_fn::<_, 4, _>(|at| narrow[at][0] - plain[at][0]), [0., 8., 8., 0.]);
    assert_eq!(std::array::from_fn::<_, 4, _>(|at| wide[at][0] - plain[at][0]), [0., 20., 20., 0.]);
    assert_eq!(narrow[2][1] - narrow[1][1], plain[2][1] - plain[1][1]);
    assert_eq!(narrow[3][1] - narrow[2][1], plain[3][1] - plain[2][1] + 6.);
    assert_eq!(std::array::from_fn::<_, 4, _>(|at| wide[at][1] - narrow[at][1]), [0., 6., 6., 15.]);
}

#[test]
fn a_link_in_a_quote_opens_where_it_is_drawn() {
    let source = text(r#"["text": "site", "link": "home", "quote": ["id": "q"]]"#, "");
    assert_eq!(clicked(&source, 5., 100.), Vec::<String>::new());
    assert_eq!(clicked(&source, 12., 100.), [r#"open Text("home")"#]);
}

#[test]
fn the_header_of_a_code_block_opens_its_link() {
    for (side, x) in [("start", 20.), ("center", 100.), ("end", 180.)] {
        let source = text(CODE, &format!(r#".textAlign("{side}")"#));
        let seen = RefCell::new(Vec::new());
        let (heard, _) = run(&source, SIZE, &[&|page| left(page, [x, 90.], 1), &|page| *seen.borrow_mut() = links(page)]);
        assert_eq!(heard, [r#"open Text("copy")"#], "{side}");
        assert_eq!(clicked(&source, x, 112.), Vec::<String>::new(), "{side}");
        let (label, link, frame) = seen.into_inner().into_iter().next().unwrap();
        assert_eq!([label.as_str(), link.as_str()], ["Swift", "copy"]);
        assert!(frame.x <= f64::from(x) && f64::from(x) < frame.x + frame.width && frame.y <= 90. && 90. < frame.y + frame.height, "{side} {frame:?}");
        assert_eq!(frame.height, 22.);
    }
}

#[test]
fn a_press_on_the_header_leaves_the_code_unselected() {
    let source = text(CODE, ".selectable()");
    let linked = source.replace(r#""text": "site""#, r#""text": "site", "link": "copy""#);
    assert_eq!(picked(&source, [20., 90.], [20., 90.], 2), None);
    assert_eq!(picked(&source, [20., 112.], [20., 112.], 2).as_deref(), Some("site"));
    let (heard, _) = run(&source, SIZE, &[&|page| drag(page, [10., 90.], &[[13., 90.]], 1, Modifiers::default())]);
    assert_eq!(heard, [r#"open Text("copy")"#]);
    let picked = RefCell::new(None);
    run(&linked, SIZE, &[&|page| right(page, [20., 112.]), &|page| *picked.borrow_mut() = selected(page)]);
    assert_eq!(picked.into_inner().as_deref(), Some("site"));
}

#[test]
fn a_header_stays_reachable_beside_a_link_over_the_whole_text() {
    let linked = CODE.replace(r#""text": "site""#, r#""text": "site", "link": "home""#);
    let source = format!(r#"ZStack {{ {} Image("probe").frame(width: 1, height: 1) }}"#, text(&linked, ""));
    let seen = RefCell::new(Vec::new());
    run(&source, SIZE, &[&|page| *seen.borrow_mut() = links(page)]);
    assert_eq!(seen.into_inner().into_iter().map(|link| link.1).collect::<Vec<_>>(), ["copy", "home"]);
}

#[test]
fn the_last_quote_of_a_line_is_shown() {
    let spans = r#"["text": "one ", "quote": ["id": "a", "header": "First", "link": "first"]], ["text": "two", "quote": ["id": "b", "header": "Second", "link": "second"]]"#;
    let source = text(spans, "");
    let seen = RefCell::new(Vec::new());
    run(&source, SIZE, &[&|page| *seen.borrow_mut() = links(page)]);
    let seen = seen.into_inner();
    assert_eq!(seen.iter().map(|link| link.0.as_str()).collect::<Vec<_>>(), ["Second"]);
    let frame = seen[0].2;
    assert_eq!(clicked(&source, (frame.x + frame.width / 2.) as f32, (frame.y + frame.height / 2.) as f32), [r#"open Text("second")"#]);
}

#[test]
fn every_style_of_the_bar_has_its_own_stripes() {
    let shot = |colors: &str| {
        let source = format!(r##"Text(spans: [["text": "one\ntwo", "quote": ["id": "q", "color": "#2481cc"{colors}]]]).font(size: 13)"##);
        run(&source, [80., 60.], &[]).1.into_raw()
    };
    let (red, faint, green) = (r##", "secondary": "#ff0000""##, r##", "secondary": "#2481cc33""##, r##", "tertiary": "#00aa00""##);
    let plain = shot("");
    let shots = [plain.clone(), shot(red), shot(faint), shot(&format!("{red}{green}")), shot(&format!("{faint}{green}"))];
    for (at, first) in shots.iter().enumerate() {
        assert!(shots[at + 1..].iter().all(|second| second != first), "{at}");
    }
    assert_eq!(shot(green), plain);
}

#[test]
fn the_bar_of_a_turned_quote_stays_at_its_edge() {
    let shot = |color: &str, stripes: &str, covered: bool| {
        let quote = format!(r##"["id": "q", "code": true, "color": "{color}", "tertiary": "#808080"{stripes}]"##);
        let cover = if covered { r##"Rect().fill("#000000").frame(width: 5, height: 70).offset(x: -1, y: 0)"## } else { "" };
        let source = format!(r#"ZStack(alignment: .leading) {{ Text(spans: [["text": "one\ntwo", "quote": {quote}]]).font(size: 13) {cover} }}.rotation(30)"#);
        run(&source, [120., 120.], &[]).1.into_raw()
    };
    for stripes in ["", r##", "secondary": "#00ff00""##] {
        assert_ne!(shot("#ff0000", stripes, false), shot("#0000ff", stripes, false), "{stripes}");
        assert_eq!(shot("#ff0000", stripes, true), shot("#0000ff", stripes, true), "{stripes}");
    }
}

#[test]
fn selection_follows_a_quote_in_every_alignment() {
    for (side, x) in [("start", 20.), ("center", 94.), ("end", 168.)] {
        let source = text(r#"["text": "word", "quote": ["id": "q"]]"#, &format!(r#".textAlign("{side}").selectable()"#));
        assert_eq!(picked(&source, [x, 100.], [x, 100.], 2).as_deref(), Some("word"), "{side}");
    }
}

#[test]
fn selection_crosses_the_edges_of_a_quote() {
    let source = text(r#"["text": "before\n"], ["text": "quoted", "quote": ["id": "q"]], ["text": "\nafter"]"#, ".selectable()");
    assert_eq!(picked(&source, [1., 70.], [199., 130.], 1).as_deref(), Some("before\nquoted\nafter"));
    assert_eq!(picked(&source, [20., 100.], [20., 100.], 3).as_deref(), Some("quoted"));
}
