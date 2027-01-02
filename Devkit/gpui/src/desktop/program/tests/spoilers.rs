use super::*;

const PAGE: &str = r#"
    state word = "MMMMMMMM"
    VStack(alignment: .leading, spacing: 0) {
        Text { Span(word).link("https://example.com").spoiler() }.font(size: 20).frame(width: 200, height: 40, alignment: .leading).onLink { emit("link", url) }
        for row in [1, 2, 3] key row {
            HStack(spacing: 0) { Text { Span("WWWW \(row)").spoiler() }.font(size: 20) }.frame(width: 200, height: 40, alignment: .leading)
        }
        Spacer()
    }.fillWidth().fillHeight()
"#;

fn shot(source: &str, steps: &[&dyn Fn(&Page)]) -> image::RgbaImage {
    film(source, [200., 200.], |index, page| steps.get(index as usize).map(|step| step(page)).is_some()).1
}

fn band(image: &image::RgbaImage, row: u32) -> Vec<u8> {
    image::imageops::crop_imm(image, 0, row * 40, 200, 40).to_image().into_raw()
}

#[test]
fn hidden_words_fade_in_after_a_click() {
    let plain = shot(&PAGE.replace(".spoiler()", ""), &[]);
    let at = |is_clicked: bool, seconds: f64| shot(PAGE, &[
        &|page| if is_clicked { click(page, 100., 100.) },
        &|page| page.wait(seconds),
    ]);
    for seconds in [0.05, 0.12] {
        let (covered, fading) = (at(false, seconds), at(true, seconds));
        assert_ne!(band(&fading, 2), band(&covered, 2), "{seconds}");
        assert_ne!(band(&fading, 2), band(&plain, 2), "{seconds}");
    }
    let shown = at(true, 1.);
    assert_eq!(band(&shown, 2), band(&plain, 2));
    for row in [0, 1, 3] {
        assert_ne!(band(&shown, row), band(&plain, row), "{row}");
    }
}

#[test]
fn other_words_are_hidden_again() {
    let heard = |changes: &[&str], clicks: u32| film(PAGE, [200., 200.], |index, page| {
        let turn = index as usize;
        match (turn, turn.checked_sub(2)) {
            (0, _) => click(page, 30., 20.),
            (1, _) => page.wait(1.),
            (_, Some(at)) if at / 2 < changes.len() => {
                if at % 2 == 0 { assert!(page.set("word", Input::Text(changes[at / 2]))) } else { page.wait(1.) }
            }
            (_, Some(at)) if at - changes.len() * 2 < clicks as usize * 2 => {
                if at % 2 == 0 { click(page, 30., 20.) } else { page.wait(1.) }
            }
            _ => return false,
        }
        true
    }).0;
    assert_eq!(heard(&[], 1).len(), 1);
    for changes in [&["WWWW"][..], &["WWWW", "MMMMMMMM"]] {
        assert_eq!(heard(changes, 1), Vec::<String>::new(), "{changes:?}");
        assert_eq!(heard(changes, 2).len(), 1, "{changes:?}");
    }
}

#[test]
fn a_link_in_hidden_words_opens_with_the_second_click() {
    let heard = |clicks: u32| film(PAGE, [200., 200.], |index, page| {
        if index % 2 == 0 { click(page, 30., 20.) } else { page.wait(0.5) }
        index + 1 < clicks * 2
    }).0;
    assert_eq!(heard(1), Vec::<String>::new());
    let second = heard(2);
    assert_eq!(second.len(), 1, "{second:?}");
    assert!(second[0].starts_with("link "), "{second:?}");
}
