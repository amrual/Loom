#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{actions::Tap, batch::{Input as Key, TimedInput}},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::{Frame, Trust},
    page::{Page, Surface},
};

struct Host(f64);

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 7., height: 16. }, reusable: true }
    }

    fn segment_width(&mut self, _: &str, _: f32) -> Option<f64> {
        Some(self.0)
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const TITLES: [&str; 5] = ["Chats", "Media", "Files", "Music", "Voice"];

fn press(width: f64, rtl: bool, keys: &[&str]) -> Vec<(bool, Frame, Frame)> {
    let hex = include_str!("fixtures/segment-reveal.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host(width);
    let mut surface = Surface {
        viewport: Size { width: 270., height: 480. },
        accessibility: true,
        reduces_motion: true,
        right_to_left: rtl,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut seen = Vec::new();
    for key in [""].iter().chain(keys) {
        let event = if key.is_empty() { Key::Traverse { forward: true } } else { Key::Key(key) };
        surface.now += 0.2;
        page.step_inputs(&[], &[TimedInput { time: surface.now, event }], surface, &mut host, |_, _, _| Tap::default()).unwrap();
        surface.now += 1.;
        page.step(&[], &[], surface, &mut host).unwrap();
        let area = Frame { x: 0., y: 0., width: 270., height: 480. };
        let rows = page.told(&Host(width), area, &mut host).unwrap().unwrap();
        let group = rows.iter().find(|row| row.frame.width == 210.).unwrap().frame;
        let picked = rows.iter().find(|row| row.on == Some(true)).unwrap();
        seen.push((TITLES.contains(&&*picked.label), picked.frame, group));
    }
    seen
}

fn inside(seen: &[(bool, Frame, Frame)]) -> bool {
    seen.iter().all(|(title, slot, group)| *title && slot.x >= group.x - 0.01 && slot.x + slot.width <= group.x + group.width + 0.01)
}

#[test]
fn arrow_keys_keep_the_picked_title_of_an_overlapping_strip_in_view() {
    for (rtl, on, back) in [(false, "right", "left"), (true, "left", "right")] {
        let keys = [on, on, on, on, on, on, back, back, back, back, back, on];
        let seen = press(40., rtl, &keys);
        assert!(inside(&seen), "{rtl} {seen:?}");
        assert_ne!(seen[0].1.x, seen[4].1.x);
    }
}

#[test]
fn a_strip_that_fits_does_not_move_for_arrow_keys() {
    for (rtl, on, back) in [(false, "right", "left"), (true, "left", "right")] {
        let seen = press(10., rtl, &[on, on, on, on, back, back, back, back]);
        assert!(inside(&seen), "{rtl} {seen:?}");
        assert_eq!(seen[0].1, seen[8].1);
        for step in 1..=4 {
            let distance = (seen[step].1.x - seen[0].1.x).abs();
            assert!((distance - step as f64 * (seen[1].1.x - seen[0].1.x).abs()).abs() < 0.01, "{rtl} {seen:?}");
        }
    }
}
