#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        actions::Tap,
        batch::{Input as Key, TimedInput},
    },
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 7., height: 16. }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn surface(right_to_left: bool) -> Surface {
    Surface {
        viewport: Size { width: 320., height: 480. },
        accessibility: true,
        right_to_left,
        ..Surface::default()
    }
}

fn bytes() -> Vec<u8> {
    let hex = include_str!("fixtures/volume-slider.txt").trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn press(page: &mut Page<'_>, event: Key<'static>, right_to_left: bool) -> Option<f64> {
    page.step_inputs(&[], &[TimedInput { time: 0., event }], surface(right_to_left), &mut Host, |_, _, _| Tap::default()).unwrap();
    let session = page.snapshot().unwrap().session;
    session.effects().iter().find_map(|effect| match effect {
        Effect::Emit { name, args, .. } if session.values().string(*name) == Ok("sliderChange") => session.values().double(args[1]),
        _ => None,
    })
}

fn publish(page: &mut Page<'_>, value: f64, right_to_left: bool) {
    let host = f64::from(value as f32);
    page.step(&[Event::Set(SlotId(0), Input::Double(host))], &[], surface(right_to_left), &mut Host).unwrap();
}

fn walk(right_to_left: bool, start: f64, keys: &[&'static str]) -> Vec<Option<f32>> {
    let data = bytes();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(right_to_left), &mut Host).unwrap();
    publish(&mut page, start, right_to_left);
    press(&mut page, Key::Traverse { forward: true }, right_to_left);
    keys.iter()
        .map(|key| {
            let value = press(&mut page, Key::Key(key), right_to_left);
            if let Some(value) = value {
                publish(&mut page, value, right_to_left);
            }
            value.map(|value| value as f32)
        })
        .collect()
}

#[test]
fn left_after_right_returns_to_mute() {
    assert_eq!(walk(false, 0., &["right", "left"]), [Some(0.05), Some(0.)]);
}

#[test]
fn repeated_keys_stop_at_mute() {
    let values = walk(false, 0., &["right", "right", "right", "left", "left", "left", "left"]);
    assert_eq!(values[5..], [Some(0.), None]);
}

#[test]
fn a_host_value_between_keys_reaches_both_ends() {
    assert_eq!(walk(false, 0.05, &["left", "left"]), [Some(0.), None]);
    assert_eq!(walk(false, 0.95, &["right", "right"]), [Some(1.), None]);
}

#[test]
fn right_to_left_returns_to_mute() {
    assert_eq!(walk(true, 0., &["left", "right"]), [Some(0.05), Some(0.)]);
}

#[test]
fn a_quiet_value_off_the_end_stays() {
    assert!(walk(false, 0.051, &["left"])[0].is_some_and(|value| (value - 0.001).abs() < 1e-6));
}
