use super::*;

fn with_photos<T>(work: impl FnOnce() -> T) -> T {
    let colors = [[200, 40, 40], [40, 160, 60], [40, 80, 200], [230, 140, 30]];
    let photos = ["0", "1", "2", "3"].into_iter().zip(colors).fold(Pictures::new(), |photos, (name, [r, g, b])| {
        photos.bitmap(name, [800, 600], 1., |x, _| if x / 8 % 2 == 0 { [r, g, b, 255] } else { [240, 224, 208, 255] })
    });
    photos.show();
    work()
}

fn open(source: &str, scale: f32) -> Shown {
    Shown::open(source, 520., 400., scale)
}

fn click(shown: &mut Shown) {
    let point = Point { x: 260., y: 200. };
    shown.press(point.x, point.y).input(&[
        Touch::PressHandlerEnd { point: Some(point) },
        Touch::DragEnd { point, threshold: 3., modifiers: 0 },
        Touch::Release { point, window_local: None, cancelled: false },
    ]);
}

fn photo(width: &str, look: &str) -> String {
    format!("ZStack {{ Image(\"0\").frame(width: {width}, height: ({width}) * 0.75){look} }}.fillWidth().fillHeight().background(\"#ffffff\")")
}

#[test]
fn a_photo_that_grows_in_looks_like_one_that_was_there() {
    with_photos(|| {
        for scale in [1., 2.] {
            let still = open(&photo("100", ""), scale).shot();
            for from in ["0.01", "0", "0.37"] {
                let look = format!(".scale(shown ? 1 : {from}).animation(\"linear\", duration: 0.2, value: shown)");
                let page = |grows: &str| format!("state shown = false\n{grows}{}", photo("100", &look));
                let mut called = open(&page("on show() { shown = true }\n"), scale);
                assert_ne!(called.shot(), still, "from {from} at {scale}x");
                called.send("show", &[]);
                assert_ne!(called.at(0.1).shot(), still, "from {from} at {scale}x");
                assert_eq!(called.shots(&[1., 2.]), still, "from {from} at {scale}x");
                let mut appeared = open(&(page("") + ".onAppear { shown = true }"), scale);
                assert_eq!(appeared.shots(&[1., 2.]), still, "from {from} at {scale}x");
            }
        }
    });
}

#[test]
fn an_enlarged_photo_is_read_whole() {
    with_photos(|| {
        let [large, small] = ["500", "100"].map(|width| open(&photo(width, ""), 1.).shot());
        assert_ne!(large, small);
        let mut page = open(&format!("state large = false\n{}.onTap {{ large = !large }}", photo("large ? 500 : 100", "")), 1.);
        assert_eq!(page.shot(), small);
        click(&mut page);
        assert_eq!(page.at(1.).shot(), large);
    });
}

#[test]
fn photos_look_the_same_after_scrolling_away_and_back() {
    with_photos(|| {
        let page = r##"ScrollView { List(spacing: 8) { for i in range(40) key i { HStack { Image("\(i % 4)").contentMode("fill").frame(width: 200, height: 150).cornerRadius(12).clip(); Spacer() } } } }.fillWidth().fillHeight().background("#ffffff")"##;
        let scrolled = |steps: &[(usize, f64)]| {
            let mut shown = open(page, 1.);
            shown.shot();
            for &(times, by) in steps {
                for _ in 0..times {
                    shown.scroll(100., 200., by).shot();
                }
            }
            let now = shown.surface.now;
            shown.shots(&[now + 1., now + 2.])
        };
        let near = scrolled(&[(1, -500.), (1, 500.)]);
        assert_ne!(scrolled(&[(8, -500.)]), near);
        assert_eq!(scrolled(&[(8, -500.), (8, 500.)]), near);
    });
}

#[test]
fn a_photo_changes_when_grayscale_is_enabled() {
    with_photos(|| {
        let mut page = open(&format!("state gray = false\n{}.onTap {{ gray = true }}", photo("100", ".grayscale(linear: gray)")), 1.);
        let colored = page.shot();
        assert_eq!(page.at(1.).shot(), colored);
        click(&mut page);
        assert_ne!(page.at(2.).shot(), colored);
    });
}
