use super::*;
use std::sync::{Arc, Mutex};

type Space<'a> = (&'a str, f64, i64);

struct Spaces {
    shown: Shown,
    asked: Arc<Mutex<Vec<f64>>>,
    version: i64,
    now: f64,
}

impl Spaces {
    fn open(source: &str, width: f64, height: f64) -> Self {
        Self { shown: Shown::open(source, width, height, 1.), asked: Arc::default(), version: 0, now: 0. }
    }

    fn page(body: &str) -> Self {
        let source = format!("state taller = false\non grow(value) {{ taller = value }}\nZStack(alignment: .topLeading) {{ {body} }}.fillWidth().fillHeight().background(\"#ffffff\")");
        Self::open(&source, 120., 100.)
    }

    fn set(&mut self, spaces: &[Space<'_>], color: fn(&str, f64) -> [f64; 4]) -> &mut Self {
        let asked = self.asked.clone();
        self.version += 1;
        self.shown.page.set_gradient_spaces(self.version, spaces.to_vec(), move |name, ys| {
            asked.lock().unwrap().extend_from_slice(ys);
            Some(ys.iter().map(|&y| color(name, y)).collect())
        });
        self
    }

    fn shot(&mut self) -> (Vec<f64>, Shot) {
        self.now += 1.;
        let shot = self.shown.at(self.now).shot();
        let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.sort_by(f64::total_cmp);
        (asked, shot)
    }
}

fn ramp(_: &str, y: f64) -> [f64; 4] {
    [y / 160., if y < 35. { 0. } else { 1. }, 0.5, 1.]
}

#[test]
fn a_card_and_its_button_follow_one_space_until_it_is_removed() {
    let mut page = Spaces::page(r##"VStack(spacing: 0) {
        Rect().fill("#222222").frame(width: 80, height: 12)
        Rect().fill("#ff0000").gradient(space: "card", samples: 4).frame(width: 80, height: 30)
        Rect().gradient(space: "card", samples: 8, sampleAt: 5.5).frame(width: 80, height: 18)
    }"##);
    let (_, plain) = page.shot();
    let (asked, first) = page.set(&[("card", 2.25, 1)], ramp).shot();
    assert_eq!(asked, [14.25, 24.25, 34.25, 44.25, 49.75]);
    let (asked, still) = page.shot();
    assert!(asked.is_empty(), "{asked:?}");
    let (asked, again) = page.set(&[("card", 2.25, 1)], ramp).shot();
    assert!(asked.is_empty(), "{asked:?}");
    let (asked, moved) = page.set(&[("card", 22.25, 1)], ramp).shot();
    assert_eq!(asked, [34.25, 44.25, 54.25, 64.25, 69.75]);
    let (_, removed) = page.set(&[], ramp).shot();
    assert!(plain != first && first == still && first == again && first != moved);
    assert_eq!(plain, removed);
}

#[test]
fn rows_are_sampled_again_when_they_are_laid_out_and_only_a_replaced_space_changes_its_color() {
    let mut page = Spaces::page(r#"VStack(spacing: 0) {
        Rect().gradient(space: "first", samples: 3).frame(width: 80, height: taller ? 40 : 20)
        Rect().gradient(space: "second", samples: 2).frame(width: 80, height: 24).offset(y: 3)
    }.offset(y: 4)"#);
    let blue = |name: &str, y| if name == "first" { [0., 0., 1., 1.] } else { ramp(name, y) };
    let grow = |page: &mut Spaces, taller| { page.shown.send("grow", &[StateInput::Bool(taller)]); };
    let (asked, _) = page.set(&[("first", 1., 1), ("second", 10., 2)], ramp).shot();
    assert_eq!(asked, [5., 15., 25., 37., 61.]);
    grow(page.set(&[("first", 1., 1), ("second", 14., 2)], ramp), true);
    let (asked, tall) = page.shot();
    assert_eq!(asked, [5., 25., 45., 61., 85.]);
    let (asked, replaced) = page.set(&[("first", 1., 4), ("second", 14., 2)], blue).shot();
    assert_eq!(asked, [5., 25., 45.]);
    let (asked, removed) = page.set(&[("second", 14., 2)], ramp).shot();
    assert!(asked.is_empty(), "{asked:?}");
    let (asked, back) = page.set(&[("first", 1., 5), ("second", 14., 2)], ramp).shot();
    assert_eq!(asked, [5., 25., 45.]);
    grow(page.set(&[("first", 1., 5), ("second", 34., 2)], ramp), false);
    let (asked, _) = page.shot();
    assert_eq!(asked, [5., 15., 25.]);
    assert!(tall != replaced && replaced != removed);
    assert_eq!(tall, back);
}

#[test]
fn a_row_carries_its_colors_until_its_space_moves() {
    let mut page = Spaces::page(r#"ScrollView {
        VStack(spacing: 0) {
            Rect().fill("clear").frame(width: 80, height: 24)
            Rect().gradient(space: "row", samples: 3).frame(width: 80, height: 32)
            Rect().fill("clear").frame(width: 80, height: 160)
        }
    }.frame(width: 100, height: 90).id("list")"#);
    let (asked, first) = page.set(&[("row", 2., 1)], ramp).shot();
    assert_eq!(asked, [26., 42., 58.]);
    page.shown.scroll(50., 50., -12.);
    let (asked, scrolled) = page.shot();
    assert!(asked.is_empty(), "{asked:?}");
    let (asked, moved) = page.set(&[("row", 32., 1)], ramp).shot();
    assert_eq!(asked, [44., 60., 76.]);
    assert!(first != scrolled && scrolled != moved);
}

#[test]
fn a_spaced_view_is_drawn_as_the_gradient_of_its_place() {
    let page = |look: &str| Spaces::open(&format!("VStack(spacing: 0) {{ Rect().fill(\"#00ff00\").frame(width: 40, height: 30); Rect(){look}.frame(width: 40, height: 70) }}"), 40., 100.);
    let plain = |first: i32| {
        let colors: Vec<_> = (0..8).map(|at| format!("\"#{:02x}00ff\"", first + at * 10)).collect();
        page(&format!(".gradient(colors: [{}], angle: 90)", colors.join(", "))).shot().1
    };
    let red = |_: &str, y: f64| [(y / 255.).clamp(0., 1.), 0., 1., 1.];
    let clear = page(".fill(\"clear\")").shot().1;
    let mut spaced = page(".fill(\"#ff0000\").gradient(space: \"card\", samples: 8)");
    assert_eq!(spaced.shot().1, clear);
    let near = plain(30);
    assert_ne!(near, clear);
    assert_eq!(spaced.set(&[("card", 0., 1)], red).shot().1, near);
    assert_eq!(spaced.set(&[("card", 100., 1)], red).shot().1, plain(130));
    assert_eq!(spaced.set(&[], red).shot().1, clear);
}
