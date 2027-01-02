use super::*;
use super::super::super::drag_out;

const WORDS: &str = "wonderfulwonderfulwonderful";
const LINK: &str = r#"Text("[wonderful](https://example.com)").markdown().fontSize(30).selectable()"#;
const PLAIN: &str = "Rect().fillWidth().fillHeight()";
const GAME: &str = r##"
    on key(code, down) { emit("key", code, down) }
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().fill("#3a7d44").frame(width: 200, height: 40).offset(x: 0, y: 100).body(.static)
        Rect().fill("#e5484d").frame(width: 20, height: 40).offset(x: 20, y: 60).body(.platformer, speed: 100).id("hero")
    }.frame(width: 200, height: 100)
"##;

type Step<'a> = &'a dyn Fn(&Page, &Heard);

fn steps(source: &str, size: [f32; 2], list: &[Step<'_>]) -> Vec<String> {
    watched(source, size, |index, page, heard| {
        let Some(step) = list.get(index as usize) else { return false };
        page.wait(1. / 60.);
        step(page, heard);
        true
    })
}

fn pressed(page: &Page, button: MouseButton, [x, y]: [f32; 2], click_count: usize, shift: bool) {
    let (position, modifiers) = (at(x, y), Modifiers { shift, ..Default::default() });
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
}

fn chosen(page: &Page) -> Option<String> {
    loom_bridge::selected_text(page.0.id)
}

fn released(page: &Page, name: &'static str) {
    page.input(PlatformInput::KeyUp(KeyUpEvent { keystroke: Keystroke::parse(name).unwrap() }));
}

fn written(page: &Page) -> String {
    page.with(|page| page.field_edit().map(|edit| edit.text().to_owned())).unwrap().unwrap_or_default()
}

fn marked(page: &Page) -> Option<std::ops::Range<usize>> {
    page.with(|page| page.field_edit().map(|edit| edit.selection())).unwrap()
}

fn letter(page: &Page, index: i64) -> [f32; 2] {
    let [x, y, width, height] = input::Reader(&page.editor(&[Input::Int(index), Input::Int(index + 1)]).unwrap()).frame().unwrap();
    [(x + width * 0.25) as f32, (y + height / 2.) as f32]
}

#[test]
fn a_command_return_adds_no_line_to_a_field_that_sends_nothing() {
    let source = r#"state draft = ""
        TextField("Draft", text: $draft).id("draft").lineLimit(4).frame(width: 300, height: 100)"#;
    let mut seen = Vec::new();
    let seen_here = std::cell::RefCell::new(&mut seen);
    steps(source, [300., 100.], &[
        &|page, _| page.focus_field("draft", false),
        &|page, _| press(page, "a"),
        &|page, _| ["ctrl-enter", "ctrl-shift-enter", "ctrl-alt-enter", "ctrl-alt-shift-enter"].into_iter().for_each(|name| press(page, name)),
        &|page, _| seen_here.borrow_mut().push(written(page)),
        &|page, _| press(page, "shift-enter"),
        &|page, _| seen_here.borrow_mut().push(written(page)),
    ]);
    assert_eq!(seen, ["a", "a\n"]);
}

fn holding(source: &str, kid: &str, deeper: &str, mut step: impl FnMut(u32, &Page, &Page) -> bool) -> Vec<String> {
    let mut held: Option<Page> = None;
    watched(source, [400., 300.], |index, page, heard| {
        page.wait(1. / 60.);
        let Some(inside) = &held else {
            let inside = put_inside(page, "kid", kid, heard, "kid");
            if !deeper.is_empty() {
                put_inside(&inside, "deep", deeper, heard, "deep");
            }
            held = Some(inside);
            return true;
        };
        step(index - 1, page, inside)
    })
}

fn over_text() -> String {
    format!(r#"ZStack(alignment: .topLeading) {{ Text("{WORDS}").fontSize(30).selectable(); Media("kid").frame(width: 100, height: 100) }}.frame(width: 400, height: 300, alignment: .topLeading)"#)
}

#[test]
fn a_right_press_a_page_over_text_does_not_use_keeps_the_selection_below_it() {
    for kid in [PLAIN, "Text(\"\")"] {
        let mut seen = Vec::new();
        holding(&over_text(), kid, "", |index, page, _| {
            match index {
                0 => pressed(page, MouseButton::Left, [200., 18.], 2, false),
                1 => seen.push(chosen(page)),
                2 => pressed(page, MouseButton::Right, [50., 18.], 1, false),
                3 => seen.push(chosen(page)),
                _ => return false,
            }
            true
        });
        assert_eq!(seen, [Some(WORDS.to_owned()), Some(WORDS.to_owned())], "{kid}");
    }
}

#[test]
fn a_right_press_a_page_over_text_uses_ends_the_selection_around_it() {
    let around_deep = format!(r#"ZStack(alignment: .topLeading) {{ {LINK}; Media("deep").frame(width: 100, height: 100) }}"#);
    let menu = format!("{PLAIN}.onMenu {{ emit(\"menu\") }}");
    for (kid, deeper, word, wanted) in [(LINK, "", Some("wonderful"), vec![]), (&menu, "", None, vec!["kid menu"]), (&around_deep, PLAIN, Some("wonderful"), vec![])] {
        let mut seen = Vec::new();
        let heard = holding(&over_text(), kid, deeper, |index, page, inside| {
            match index {
                0 => pressed(page, MouseButton::Left, [200., 18.], 2, false),
                1 => seen.push(chosen(page)),
                2 => pressed(page, MouseButton::Right, [50., 18.], 1, false),
                3 => seen.extend([chosen(page), chosen(inside)]),
                _ => return false,
            }
            true
        });
        assert_eq!(seen, [Some(WORDS.to_owned()), None, word.map(str::to_owned)], "{kid}");
        assert_eq!(heard, wanted, "{kid}");
    }
}

#[test]
fn a_right_press_the_page_uses_ends_the_selection_of_a_page_over_it() {
    let source = format!(r#"ZStack(alignment: .topLeading) {{
        VStack(alignment: .leading, spacing: 0) {{ Rect().frame(width: 100, height: 60); {LINK} }}
        Media("kid").frame(width: 100, height: 100)
    }}.frame(width: 400, height: 300, alignment: .topLeading)"#);
    let kid = r#"VStack(alignment: .leading, spacing: 0) { Text("hosted").fontSize(20).selectable(); Rect().frame(width: 100, height: 60) }"#;
    let mut seen = Vec::new();
    holding(&source, kid, "", |index, page, inside| {
        match index {
            0 => pressed(page, MouseButton::Left, [20., 12.], 2, false),
            1 => seen.push(chosen(inside)),
            2 => pressed(page, MouseButton::Right, [50., 78.], 1, false),
            3 => seen.extend([chosen(page), chosen(inside)]),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, [Some("hosted".to_owned()), Some("wonderful".to_owned()), None]);
}

const NOTE: &str = r#"state note = "one two three"
    TextField("Note", text: $note).id("note").frame(width: 300, height: 40)"#;

fn selected_start(page: &Page) {
    page.focus_field("note", false);
    ["home", "shift-right", "shift-right", "shift-right", "shift-right"].into_iter().for_each(|name| press(page, name));
}

#[test]
fn escape_and_a_change_by_the_program_cancel_a_drag_of_field_text() {
    let mut seen = Vec::new();
    let mut places = [[0.; 2]; 2];
    film(NOTE, [300., 40.], |index, page| {
        page.wait(1.);
        let [start, end] = places;
        match index {
            0 => selected_start(page),
            1 => places = [letter(page, 1), letter(page, 8)],
            2 | 8 => {
                hold(page, start[0], start[1]);
                mouse_at(page, end[0], end[1], true);
            }
            3 => press(page, "escape"),
            4 => {
                mouse_at(page, start[0], start[1], true);
                mouse_at(page, end[0], end[1], true);
                let_go(page, end[0], end[1]);
            }
            5 => seen.push((written(page), marked(page))),
            6 => selected_start(page),
            7 => (),
            9 => assert!(page.set("note", Input::Text("four five six"))),
            10 => let_go(page, end[0], end[1]),
            11 => seen.push((written(page), None)),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, [("one two three".to_owned(), Some(0..4)), ("four five six".to_owned(), None)]);
}

#[derive(Clone, Copy, Debug)]
enum End {
    Release,
    Escape,
    TurnsSecret,
}

fn offers(source: &str, end_of_drag: End) -> Vec<bool> {
    let mut seen = Vec::new();
    let mut places = [[0.; 2]; 2];
    film(source, [300., 40.], |index, page| {
        page.wait(1.);
        let [start, end] = places;
        match index {
            0 => selected_start(page),
            1 => places = [letter(page, 1), letter(page, 8)],
            2 => {
                drag_out::pressed(at(start[0], start[1]));
                hold(page, start[0], start[1]);
            }
            3 => {
                seen.push(drag_out::holds_text());
                mouse_at(page, end[0], end[1], true);
            }
            4 => {
                seen.push(drag_out::holds_text());
                match end_of_drag {
                    End::Release => let_go(page, end[0], end[1]),
                    End::Escape => press(page, "escape"),
                    End::TurnsSecret => assert!(page.set("hidden", Input::Bool(true))),
                }
            }
            5 => (),
            6 => {
                seen.push(drag_out::holds_text());
                drag_out::released();
            }
            _ => return false,
        }
        true
    });
    seen
}

#[test]
fn dragged_field_text_is_offered_to_other_programs_until_the_drag_ends() {
    let source = format!("state hidden = false\n{}", NOTE.replace(".frame(", ".secure(hidden).frame("));
    let secret = source.replace("hidden = false", "hidden = true");
    for end in [End::TurnsSecret, End::Release, End::Escape] {
        assert_eq!(offers(&source, end), [false, true, false], "{end:?}");
        assert_eq!(offers(&secret, end), [false; 3], "{end:?}");
    }
}

#[test]
fn a_dot_and_a_letter_with_control_or_alt_are_no_keys_of_a_game() {
    let heard = steps(GAME, [200., 100.], &[
        &|page, _| {
            for name in [".", "ctrl-w", "alt-w"] {
                press(page, name);
                released(page, name);
            }
        },
        &|page, _| {
            press(page, "w");
            released(page, "w");
        },
    ]);
    assert_eq!(heard, ["key Text(\"w\") List([Text(\"ctrl\")])", "key Text(\"w\") Bool(true)", "key Text(\"w\") Bool(false)"]);
}

#[test]
fn a_shift_press_past_a_short_line_keeps_the_selection_and_more_clicks_take_words_again() {
    let source = r#"
        VStack(alignment: .leading, spacing: 0) {
            Text("one two three\nfour").selectable().id("first")
            Text("a rather long second line").selectable()
        }.frame(width: 300, height: 160, alignment: .topLeading)
    "#;
    let mut seen = Vec::new();
    let mut frame = [0.; 4];
    film(source, [300., 160.], |index, page| {
        page.wait(1.);
        let [x, y, width, height] = frame;
        let word = [x + 8., y + height / 4.];
        match index {
            0 => frame = input::Reader(&page.ask(&[Input::Text("frame"), Input::Text("first")]).unwrap()).frame().unwrap().map(|side| side as f32),
            1 => pressed(page, MouseButton::Left, word, 2, false),
            2 => pressed(page, MouseButton::Left, [x + width - 2., y + height * 0.75], 1, true),
            3 => {
                seen.push(chosen(page));
                pressed(page, MouseButton::Left, [x + width - 2., y + height / 4.], 1, true);
            }
            4 | 6 | 8 => {
                seen.push(chosen(page));
                pressed(page, MouseButton::Left, word, index as usize / 2 + 1, false);
            }
            5 | 7 | 9 => (),
            10 => seen.push(chosen(page)),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, ["one", "one two three", "one two three", "one", "one"].map(|text| Some(text.to_owned())));
}

type Act = Box<dyn Fn(&Page)>;
type Bands = &'static [[u32; 4]];

fn measured<T>(elsewhere: T, windows: T) -> T {
    if cfg!(target_os = "windows") { windows } else { elsewhere }
}

fn marks(source: &str, scale: f32, is_left: bool, acts: &[Act]) -> (Option<String>, Vec<[u32; 4]>) {
    let _guard = exclusive();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let environment = Environment::new(&[], &[]).unwrap().with_palette([("selection", [178. / 255., 206. / 255., 232. / 255., 1.]), ("text", RED)]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures: Rc::new(|_| None), models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    let mut text = None;
    let shown = picture(document, [400., 240.], scale, Told(Heard::default()), |index, page| {
        page.wait(1. / 60.);
        let index = index as usize;
        if let Some(act) = index.checked_sub(1).and_then(|step| acts.get(step)) {
            act(page);
        }
        if index == acts.len() + 1 {
            text = chosen(page);
            super::super::super::window::set_test_left(is_left);
        }
        index < acts.len() + 4
    })
    .unwrap();
    super::super::super::window::set_test_left(false);
    let fill = if is_left { [170, 170, 170] } else { [178, 206, 232] };
    let mut bands: Vec<[u32; 4]> = Vec::new();
    for y in 0..shown.height() {
        let mut row = (0..shown.width()).filter(|&x| shown.get_pixel(x, y).0[..3] == fill);
        let Some(first) = row.next() else { continue };
        let end = row.last().unwrap_or(first) + 1;
        match bands.last_mut().filter(|band| band[3] == y) {
            Some(band) => *band = [band[0].min(first), band[1], band[2].max(end), y + 1],
            None => bands.push([first, y, end, y + 1]),
        }
    }
    (text, bands)
}

#[test]
fn presses_drags_and_shift_presses_take_words_and_lines_of_selectable_text() {
    let page = |content: &str| format!("VStack(alignment: .leading, spacing: 0) {{ {content}; Spacer() }}.padding(12).frame(width: 400, height: 240)");
    let click = |point: [f32; 2], count: usize, shift: bool| -> Act { Box::new(move |page| pressed(page, MouseButton::Left, point, count, shift)) };
    let drag = |[x, y]: [f32; 2]| -> Act {
        Box::new(move |page| {
            mouse_at(page, 110., 20., false);
            hold(page, 110., 20.);
            mouse_at(page, x, y, true);
            let_go(page, x, y);
        })
    };
    let scroll: Act = Box::new(|page| page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(150., 100.), delta: gpui::ScrollDelta::Pixels(at(0., -20.)), ..Default::default() })));
    let mut wrong = Vec::new();
    let mut check = |name: &str, source: &str, acts: &[Act], is_left: bool, expected: &[(Option<&str>, [Bands; 2])]| {
        for (step, &(text, bands)) in expected.iter().enumerate() {
            for (scale, bands) in [1., 2.].into_iter().zip(bands) {
                let seen = marks(source, scale, is_left, &acts[..=step]);
                if seen.0 != text.map(str::to_owned) || seen.1 != bands {
                    wrong.push(format!("{name} {scale}x left {is_left} step {step}: {seen:?}"));
                }
            }
        }
    };
    let words = page(r#"Text("Words that can be marked").font(size: 15).selectable()"#);
    let presses = [click([40., 20.], 2, false), click([150., 20.], 1, true), click([40., 20.], 3, false), click([300., 200.], 1, false)];
    for is_left in [false, true] {
        check("words", &words, &presses, is_left, &[
            (Some("Words"), [&[[12, 11, 54, 31]], &[[24, 21, 109, 62]]]),
            (Some("Words that can be m"), measured([&[[12, 11, 150, 31]], &[[24, 21, 300, 62]]], [&[[12, 11, 149, 31]], &[[24, 21, 299, 62]]])),
            (Some("Words that can be marked"), measured([&[[12, 11, 188, 31]], &[[24, 21, 376, 62]]], [&[[12, 11, 186, 31]], &[[24, 21, 373, 62]]])),
            (None, [&[], &[]]),
        ]);
    }
    let spelled: [(&str, [f32; 2], &str, [Bands; 2]); 2] = [("Привет мир", [80., 20.], "мир", measured([&[[67, 11, 94, 31]], &[[134, 21, 189, 62]]], [&[[67, 11, 94, 31]], &[[133, 21, 188, 62]]])), ("😀 hello world", [90., 20.], "world", measured([&[[68, 11, 106, 31]], &[[136, 21, 212, 62]]], [&[[74, 11, 110, 31]], &[[147, 21, 221, 62]]]))];
    for (text, point, word, bands) in spelled {
        check(text, &page(&format!("Text(\"{text}\").font(size: 15).selectable()")), &[click(point, 2, false)], false, &[(Some(word), bands)]);
    }
    let drags = [drag([125., 40.]), drag([90., 56.])];
    let looks: [(&str, &str, [(Option<&str>, [Bands; 2]); 2]); 5] = [
        (".textAlign(.leading)", "One line and then another one that is longer than its box", [
            (Some("en another one that is longe"), [&[[12, 11, 186, 50]], &[[24, 21, 372, 100]]]),
            (Some("en another one that is longer than its box"), [&[[12, 11, 186, 69]], &[[24, 21, 372, 138]]]),
        ]),
        (".textAlign(.trailing)", "Some first line\\n\\nand after an empty line", [
            measured((Some("me first line\n"), [&[[113, 11, 192, 31]], &[[226, 21, 384, 62]]]), (Some("ome first line\n"), [&[[106, 11, 192, 31]], &[[212, 21, 384, 62]]])),
            measured((Some("me first line\n\nand afte"), [&[[37, 11, 194, 69]], &[[74, 21, 388, 138]]]), (Some("ome first line\n\nand afte"), [&[[39, 11, 194, 69]], &[[77, 21, 388, 138]]])),
        ]),
        (".textAlign(.center).lineHeight(24)", "מילים שאפשר לסמן כאן and some Latin words", [
            measured((Some("ש"), [&[[113, 0, 122, 240]], &[[225, 0, 245, 480]]]), (Some("אפ"), [&[[108, 0, 126, 240]], &[[216, 0, 253, 480]]])),
            measured((Some("ר ל"), [&[[92, 0, 112, 240]], &[[184, 0, 224, 480]]]), (Some("שר"), [&[[88, 0, 107, 240]], &[[176, 0, 215, 480]]])),
        ]),
        (".lineLimit(2)", "Words that go on for much longer than the two lines they are given here", [
            (Some("on for much longer than the t"), measured([&[[12, 11, 189, 50]], &[[24, 21, 378, 100]]], [&[[12, 11, 191, 50]], &[[24, 21, 383, 100]]])),
            (Some("on for much longer than"), measured([&[[12, 11, 189, 50]], &[[24, 21, 378, 100]]], [&[[12, 11, 191, 50]], &[[24, 21, 383, 100]]])),
        ]),
        (".markdown()", "A [link](a), **bold** and `code` over more than one line of the text", [
            (Some("d `code` over more than o"), measured([&[[12, 11, 170, 50]], &[[24, 21, 341, 100]]], [&[[12, 11, 160, 50]], &[[24, 21, 321, 100]]])),
            (Some("d `code` over more than one line of the text"), measured([&[[12, 11, 187, 69]], &[[24, 21, 374, 138]]], [&[[12, 11, 188, 69]], &[[24, 21, 376, 138]]])),
        ]),
    ];
    for (look, text, expected) in looks {
        check(look, &page(&format!("Text(\"{text}\").font(size: 15).frame(width: 180){look}.selectable()")), &drags, false, &expected);
    }
    let list = page(r#"ScrollView { LazyVStack(spacing: 6) { for i in range(30) key i { Text("Row \(i) with words").font(size: 15).textAlign(.leading).frame(width: 260, height: 24).selectable() } } }.frame(width: 300, height: 200)"#);
    let acts = [click([45., 54.], 2, false), scroll, click([45., 100.], 3, false)];
    check("list", &list, &acts, false, &[
        (Some("1"), measured([&[[45, 44, 53, 64]], &[[90, 87, 107, 128]]], [&[[45, 44, 52, 64]], &[[89, 87, 104, 128]]])),
        (Some("1"), measured([&[[45, 24, 53, 44]], &[[90, 47, 107, 88]]], [&[[45, 24, 52, 44]], &[[89, 47, 104, 88]]])),
        (Some("Row 3 with words"), measured([&[[12, 84, 131, 104]], &[[24, 167, 262, 208]]], [&[[12, 84, 128, 104]], &[[24, 167, 257, 208]]])),
    ]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const RED: [f64; 4] = [1., 0., 0., 1.];

fn swept(source: &str, size: [f32; 2], from: [f32; 2], to: [f32; 2], clicks: usize) -> image::RgbaImage {
    let _guard = exclusive();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let environment = Environment::new(&[], &[]).unwrap().with_palette([("selection", RED), ("text", RED)]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures: Rc::new(|_| None), models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    picture(document, size, 1., Told(Heard::default()), |index, page| {
        match index {
            0 if clicks > 1 => pressed(page, MouseButton::Left, from, clicks, false),
            0 => {
                hold(page, from[0], from[1]);
                mouse_at(page, to[0], to[1], true);
                let_go(page, to[0], to[1]);
            }
            _ => return false,
        }
        true
    })
    .unwrap()
}

fn is_red(picture: &image::RgbaImage, x: u32, y: u32) -> bool {
    let [red, green, blue, _] = picture.get_pixel(x, y).0;
    red > 200 && green < 60 && blue < 60
}

fn reds(picture: &image::RgbaImage) -> [u32; 3] {
    let found = |x, y| is_red(picture, x, y);
    let left = (0..picture.width()).find(|&x| (0..picture.height()).any(|y| found(x, y))).unwrap();
    let rows = (0..picture.height()).filter(|&y| (left..left + 12).any(|x| found(x, y))).collect::<Vec<_>>();
    [left, rows[0], rows[rows.len() - 1]]
}

fn unbroken(picture: &image::RgbaImage) -> bool {
    let [left, top, bottom] = reds(picture);
    (top..=bottom).all(|y| (left..left + 12).any(|x| is_red(picture, x, y)))
}

#[test]
fn selected_lines_fill_one_rounded_shape_across_the_gap_between_them() {
    let source = r##"Text("First line of text\nSecond").fontSize(20).lineHeight(1.6).selectable().frame(width: 240, height: 80).background("#ffffff")"##;
    let picture = swept(source, [240., 80.], [4., 16.], [100., 60.], 1);
    let [left, top, bottom] = reds(&picture);
    assert!(bottom - top > 40 && unbroken(&picture), "{left} {top} {bottom}");
    assert!(!is_red(&picture, left, top), "{left} {top}");
}

#[test]
fn a_selected_blank_line_joins_the_lines_around_it() {
    let source = r##"Text("some words here\n\nand more").font(size: 16).selectable().frame(width: 240, height: 80).background("#ffffff")"##;
    let picture = swept(source, [240., 80.], [1., 16.], [200., 66.], 1);
    let [left, top, bottom] = reds(&picture);
    assert!(bottom - top > 45 && unbroken(&picture), "{left} {top} {bottom}");
}

#[test]
fn a_selection_keeps_the_height_that_the_page_draws() {
    for (style, height) in [("fontSize(13)", 20), ("fontSize(14)", 20), ("fontSize(16)", 23), ("fontSize(28)", 40), ("fontSize(14).lineHeight(points: 30)", 34)] {
        let source = format!(r##"Text("some").{style}.selectable().frame(width: 120, height: 80, alignment: .leading).background("#ffffff")"##);
        let picture = swept(&source, [120., 80.], [10., 40.], [10., 40.], 2);
        let [left, top, bottom] = reds(&picture);
        assert!((bottom - top + 1).abs_diff(height) <= 1, "{style}: {left} {top} {bottom}");
    }
}

#[test]
fn the_letters_of_a_right_to_left_run_are_told_where_the_caret_puts_them() {
    let source = "state note = \"ab שלום 12\"\nTextField(\"Note\", text: $note).id(\"note\").frame(width: 300, height: 40)";
    let mut checked = 0;
    film(source, [300., 40.], |index, page| {
        match index {
            0 => page.focus_field("note", false),
            1 => {
                let area = loom_bridge::Frame { x: 0., y: 0., width: 300., height: 40. };
                let (_, items) = loom_bridge::spoken_items(page.0.id, true, area).unwrap();
                let speech = items.iter().find_map(|item| item.text.as_ref()).unwrap();
                let run = speech.runs.runs().position(|run| run.is_backwards).unwrap();
                let line = speech.lines[run].as_ref().unwrap();
                for (at, character) in line.characters.iter().take(4).enumerate() {
                    let start = 3 + at as i64;
                    let [x, _, width, _] = input::Reader(&page.editor(&[Input::Int(start), Input::Int(start + 1)]).unwrap()).frame().unwrap();
                    let right = line.frame.x + line.frame.width - character.x;
                    assert!((right - character.width - x).abs() < 0.6 && (right - x - width).abs() < 0.6, "{at}: {right} {} {x} {width}", character.width);
                    checked += 1;
                }
            }
            _ => return false,
        }
        true
    });
    assert_eq!(checked, 4);
}

#[test]
fn a_timer_first_started_while_the_window_is_hidden_runs_only_if_the_page_keeps_timers() {
    for (meta, unseen) in [("meta keepsTimers = true\n", vec!["a"]), ("", vec![])] {
        let _guard = exclusive();
        let heard = Heard::default();
        let source = format!("{meta}on run {{ after(0.05) {{ emit(\"a\") }} }} Rect().fillWidth().fillHeight()");
        let (_shown, page) = timers::started(&source, &heard);
        assert!(page.handle("run", &[]));
        std::thread::sleep(std::time::Duration::from_millis(120));
        keep_time_unseen();
        assert_eq!(heard.take(), unseen, "{meta}");
        timers::drawn(&page, window::now() + 1.);
        assert_eq!(heard.take().len(), 1 - unseen.len(), "{meta}");
    }
}

#[test]
fn a_move_with_a_held_button_asks_for_a_frame() {
    use crate::desktop::frame_log::{self, Work};
    film(r#"Rect().frame(width: 200, height: 100)"#, [200., 100.], |index, page| {
        match index {
            0 => hold(page, 20., 20.),
            1 => {
                frame_log::system::open(true);
                frame_log::moving(Work::Retained);
                page.pointer(0, [21., 20.], 1, 0, 0);
                let asked = frame_log::total(Work::Redraw);
                frame_log::system::open(false);
                assert!(asked > 0, "a held move draws what it changed");
            }
            _ => return false,
        }
        true
    });
}
