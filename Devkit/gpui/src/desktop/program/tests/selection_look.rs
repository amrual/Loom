use super::*;
use super::super::super::window::set_test_left;
use super::super::super::stage::runtime_render::DesktopMeasurer;

fn hex(value: u32) -> [f64; 4] {
    value.to_be_bytes().map(|part| f64::from(part) / 255.)
}

fn palette(colors: &[(&str, u32)]) -> Vec<(String, [f64; 4])> {
    colors.iter().map(|&(name, value)| (name.to_owned(), hex(value))).collect()
}

fn button(page: &Page, x: f32, y: f32, click_count: usize, shift: bool) {
    let modifiers = Modifiers { shift, ..Modifiers::default() };
    let (button, position) = (MouseButton::Left, at(x, y));
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
}

fn drag(page: &Page, from: [f32; 2], to: [f32; 2], click_count: usize) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position: at(from[0], from[1]), modifiers, click_count, first_mouse: false }));
    page.input(PlatformInput::MouseMove(MouseMoveEvent { position: at(to[0], to[1]), pressed_button: Some(button), modifiers }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position: at(to[0], to[1]), modifiers, click_count }));
}

fn selected(page: &Page) -> Option<String> {
    loom_bridge::selected_text(page.0.id).filter(|text| !text.is_empty())
}

fn letters(page: &Page, nth: usize) -> Vec<(std::ops::Range<usize>, loom_runtime::model::Frame, usize)> {
    page.with(|page| {
        let snapshot = page.snapshot().unwrap();
        let text = snapshot.session.instances().iter().enumerate().filter(|(_, item)| item.kind == loom_render::Kind::Text as u8).nth(nth).unwrap();
        let shown = page.shown_text(text.0 as u32, &mut DesktopMeasurer::new(1.)).unwrap().unwrap();
        shown.letters.into_iter().map(|letter| (letter.units, letter.frame, letter.line)).collect()
    })
    .unwrap()
}

struct Press {
    at: [f32; 2],
    clicks: usize,
    shift: bool,
    taken: Option<&'static str>,
}

fn pressed(source: &str, size: [f32; 2], mut plan: impl FnMut(&Page) -> Vec<Press>) -> Vec<String> {
    let mut presses = Vec::new();
    let mut checked = 0;
    let (heard, _) = film(source, size, |index, page| {
        let index = index as usize;
        if index == 1 {
            presses = plan(page);
        }
        if index >= 2 {
            let done: &Press = &presses[index - 2];
            assert_eq!(selected(page).as_deref(), done.taken, "{} at {:?}", done.clicks, done.at);
            checked += 1;
        }
        match presses.get(index.wrapping_sub(1)) {
            Some(next) => button(page, next.at[0], next.at[1], next.clicks, next.shift),
            None => return index == 0,
        }
        true
    });
    assert!(checked > 0 && checked == presses.len(), "{checked} of {}", presses.len());
    heard
}

#[derive(Clone, Copy)]
struct Selected<'a> {
    source: &'a str,
    size: [f32; 2],
    from: [f32; 2],
    to: [f32; 2],
    clicks: usize,
    is_dark: bool,
    is_left: bool,
}

struct Seen {
    picture: image::RgbaImage,
    text: Option<String>,
    rects: usize,
    lines: Vec<loom_runtime::model::Frame>,
}

fn seen(ask: Selected<'_>, colors: &[(&str, u32)]) -> Seen {
    let (mut text, mut rects, mut lines) = (None, 0, Vec::new());
    let colors = palette(colors);
    let (_, picture) = film(ask.source, ask.size, |index, page| {
        match index {
            0 => {
                page.wear(ask.is_dark, &colors, Rc::new(|_| None));
            }
            1 => drag(page, ask.from, ask.to, ask.clicks),
            2 => {
                set_test_left(ask.is_left);
                text = selected(page);
                rects = loom_bridge::with_page_snapshot(page.0.id, |page| {
                    let at = page.session.instances().iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap();
                    page.layout.marked_rects(page.layout.element(at).unwrap()).len()
                })
                .unwrap();
                let mut last = None;
                lines = letters(page, 0).into_iter().filter(|letter| last.replace(letter.2) != Some(letter.2)).map(|letter| letter.1).collect();
            }
            _ => return index < 5,
        }
        true
    });
    set_test_left(false);
    Seen { picture, text, rects, lines }
}

const ONE_TWO: &str = r#"Text("one two three").selectable().frame(width: 200, height: 40)"#;

#[test]
fn the_selection_takes_the_colour_of_the_theme_and_turns_grey_in_an_inactive_window() {
    const ACCENT: (&str, u32) = ("accent", 0x0000ffff);
    for is_dark in [false, true] {
        let shot = |colors: &[(&str, u32)], is_left| {
            let ask = Selected { source: ONE_TWO, size: [200., 40.], from: [10., 20.], to: [10., 20.], clicks: 2, is_dark, is_left };
            let found = seen(ask, colors);
            assert_eq!(found.text.as_deref(), Some("one"));
            found.picture
        };
        assert_eq!(shot(&[ACCENT], false), shot(&[ACCENT, ("selection", 0x0000ff4d)], false), "{is_dark}");
        assert_eq!(shot(&[ACCENT, ("selection", 0xff0000ff)], false), shot(&[("accent", 0x00ff00ff), ("selection", 0xff0000ff)], false), "{is_dark}");
        for colors in [&[ACCENT][..], &[ACCENT, ("selection", 0xff0000ff)]] {
            assert_eq!(shot(colors, true), shot(&[("selection", 0xaaaaaaff)], false), "{is_dark}");
        }
    }
}

fn reds(picture: &image::RgbaImage) -> Vec<[u32; 2]> {
    let is_red = |pixel: &image::Rgba<u8>| pixel.0[0] > 200 && pixel.0[1] < 40;
    picture.enumerate_pixels().filter(|(_, _, pixel)| is_red(pixel)).map(|(x, y, _)| [x, y]).collect()
}

fn filled(source: &str, from: [f32; 2], to: [f32; 2], colors: &[(&str, u32)]) -> Seen {
    seen(Selected { source, size: [240., 80.], from, to, clicks: 1, is_dark: false, is_left: false }, colors)
}

#[test]
fn multi_line_selected_text_fills_one_rounded_shape_across_the_line_gap() {
    let source = r##"Text("First line of text\nSecond").fontSize(20).lineHeight(1.6).selectable().frame(width: 240, height: 80).background("#ffffff")"##;
    let found = filled(source, [4., 16.], [100., 60.], &[("text", 0x000000ff), ("selection", 0xff0000ff)]);
    assert_eq!((found.rects, found.lines.len()), (2, 2), "{:?}", found.lines);
    let [first, second] = [found.lines[0], found.lines[1]];
    assert!(second.y - (first.y + first.height) > 2., "{:?}", found.lines);
    let gap = ((first.y + first.height + second.y) / 2.).round() as u32;
    let [r, g, b, _] = found.picture.get_pixel((first.x + 10.).round() as u32, gap).0;
    assert!(r > 200 && g < 40 && b < 40, "{r} {g} {b}");
    let red = reds(&found.picture);
    let [left, top] = [0, 1].map(|axis| red.iter().map(|at| at[axis]).min().unwrap());
    let [_, g, b, _] = found.picture.get_pixel(left, top).0;
    assert!(g > 200 && b > 200, "{g} {b}");
}

#[test]
fn a_selected_blank_line_joins_the_lines_around_it() {
    let source = r##"Text("some words here\n\nand more").font(size: 16).selectable().frame(width: 240, height: 80).background("#ffffff")"##;
    let found = filled(source, [1., 10.], [200., 70.], &[("selection", 0xff0000ff)]);
    assert_eq!(found.text.as_deref(), Some("some words here\n\nand more"));
    let (first, last) = (found.lines[0], *found.lines.last().unwrap());
    let band = ((first.y + first.height + last.y) / 2.) as u32;
    let [r, g, b, _] = found.picture.get_pixel(first.x.round() as u32, band).0;
    assert_eq!([r, g, b], [255, 0, 0]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_selection_keeps_the_height_that_the_page_draws() {
    for (style, height) in [("fontSize(13)", 20), ("fontSize(14)", 20), ("fontSize(16)", 23), ("fontSize(28)", 40), ("fontSize(14).lineHeight(points: 30)", 34)] {
        let source = format!(r##"Text("some").{style}.selectable().frame(width: 120, height: 80).background("#ffffff")"##);
        let ask = Selected { source: &source, size: [120., 80.], from: [10., 40.], to: [10., 40.], clicks: 2, is_dark: false, is_left: false };
        let found = seen(ask, &[("text", 0xff0000ff), ("selection", 0xff0000ff)]);
        assert_eq!(found.text.as_deref(), Some("some"), "{style}");
        let rows = (0..80).filter(|&y| found.picture.get_pixel(10, y).0[1] < 128).count() as i64;
        assert!((rows - height).abs() <= 1, "{style}: {rows}");
    }
}

fn bounds(letters: &[(std::ops::Range<usize>, loom_runtime::model::Frame, usize)], units: std::ops::Range<usize>) -> [f32; 4] {
    let found: Vec<_> = letters.iter().filter(|letter| units.contains(&letter.0.start)).map(|letter| letter.1).collect();
    let left = found.iter().map(|frame| frame.x).fold(f64::MAX, f64::min);
    let right = found.iter().map(|frame| frame.x + frame.width).fold(f64::MIN, f64::max);
    [left, right, (left + right) / 2., found[0].y + found[0].height / 2.].map(|value| value as f32)
}

#[test]
fn a_shift_press_never_loses_the_selection() {
    let source = r#"
        VStack(alignment: .leading, spacing: 0) {
            Text("one two three\nfour").selectable().id("first").frame(height: 60)
            Text("a rather long second line").selectable().id("second").frame(height: 40)
            Rect().frame(width: 300, height: 60).onTap { emit("tap") }
        }.frame(width: 300, height: 160, alignment: .topLeading)
    "#;
    let heard = pressed(source, [300., 160.], |page| {
        let (first, second) = (letters(page, 0), letters(page, 1));
        let [_, _, one, one_y] = bounds(&first, 0..3);
        let [_, later, _, later_y] = bounds(&first, 8..13);
        let [_, short, _, short_y] = bounds(&first, 14..18);
        let [_, other, middle, other_y] = bounds(&second, 0..25);
        let press = |x, y, clicks, shift, taken| Press { at: [x, y], clicks, shift, taken };
        let select = || press(one, one_y, 2, false, Some("one"));
        let mut presses = Vec::new();
        for [x, y] in [[other - 2., other_y], [290., 150.], [short + 6., short_y]] {
            presses.extend([select(), press(x, y, 1, true, Some("one"))]);
        }
        presses.extend([select(), press(later - 1., later_y, 1, true, Some("one two three")), press(middle, other_y, 1, false, None)]);
        for (clicks, taken) in [(2, "one"), (3, "one two three"), (4, "one"), (5, "one")] {
            presses.push(press(one, one_y, clicks, false, Some(taken)));
        }
        presses
    });
    assert_eq!(heard, ["tap"]);
}

#[test]
fn a_double_click_selects_the_word_under_each_part_of_each_letter_in_both_directions() {
    for words in [["one", "two", "three"], ["שלום", "עולם", "טוב"], ["שלום", "abc", "עולם"], ["one", "שלום", "two"]] {
        let source = format!(r#"Text("{}").selectable().frame(width: 400, height: 100)"#, words.join(" "));
        pressed(&source, [400., 100.], |page| {
            let letters = letters(page, 0);
            let mut unit = 0;
            let mut presses = Vec::new();
            for word in words {
                for letter in word.chars() {
                    let frame = letters.iter().find(|found| found.0.start == unit).unwrap().1;
                    unit += letter.len_utf16();
                    for part in [0.1, 0.4, 0.6, 0.9] {
                        let at = [(frame.x + frame.width * part) as f32, (frame.y + frame.height / 2.) as f32];
                        presses.push(Press { at, clicks: 2, shift: false, taken: Some(word) });
                    }
                }
                unit += 1;
            }
            presses
        });
    }
}
