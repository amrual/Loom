use super::*;
use crate::desktop::media::{
    loom_image_close, loom_image_create, loom_image_push,
    named_pictures::{HostPicture, loom_host_page_image_relation, loom_host_page_image_source, loom_host_page_registered_image_changed},
};
use safer_ffi::prelude::char_p;
use std::collections::BTreeMap;

const AREA: [f64; 2] = [112., 48.];
const RED: [u8; 4] = [220, 30, 20, 255];
const GREEN: [u8; 4] = [30, 180, 20, 255];
const HOSTED: &str = ".crossfade(0.2, hosted: true)";

struct Load {
    name: &'static str,
    scale: f64,
    images: Vec<u32>,
    answer: HostPicture,
}

impl Load {
    fn arrive(&mut self, picture: Option<([u8; 4], [u32; 2])>, animated: bool) {
        self.answer = HostPicture { miss: 2, waiting: 0, ..self.answer };
        let Some((color, [width, height])) = picture else { return };
        if self.answer.id != 0 {
            self.images.push(loom_image_create());
        }
        let id = self.images[self.images.len() - 1];
        assert!(loom_image_push(id, width, height, Some(color.repeat((width * height) as usize).as_slice().into())));
        self.answer = HostPicture { id, miss: 0, borrowed: true, scale: self.scale, animated, ..self.answer };
    }
}

#[derive(Default)]
struct App {
    name: &'static str,
    shapes: Vec<[u32; 2]>,
    asked: Vec<String>,
    loads: BTreeMap<u64, Load>,
}

thread_local! {
    static APP: RefCell<App> = RefCell::default();
    static SAME: Cell<bool> = const { Cell::new(true) };
}

extern "C" fn image(_: char_p::Raw, _: char_p::Raw, width: f64, _: f64, scale: f64, _: u32, number: u64) -> HostPicture {
    APP.try_with(|app| {
        let mut app = app.borrow_mut();
        let App { name, shapes, asked, loads } = &mut *app;
        if scale == 0. {
            loads.remove(&number).into_iter().flat_map(|load| load.images).for_each(|id| loom_image_close(id));
            return HostPicture::default();
        }
        loads.entry(number).or_insert_with(|| {
            asked.push(format!("{name} {width}"));
            let waiting = loom_image_create();
            let mut load = Load { name, scale, images: vec![waiting], answer: HostPicture { waiting, source: 1, is_hosted: true, ..HostPicture::default() } };
            if let Some(shape) = shapes.pop() {
                load.arrive(Some((RED, shape)), false);
            }
            load
        }).answer
    }).unwrap_or_default()
}

extern "C" fn relation(_: char_p::Raw, _: char_p::Raw) -> u8 {
    1 + u8::from(SAME.get())
}

struct Peers(std::sync::MutexGuard<'static, ()>);

impl Peers {
    fn open() -> Self {
        let guard = exclusive();
        APP.take();
        SAME.set(true);
        loom_host_page_image_source(Some(image));
        loom_host_page_image_relation(Some(relation));
        Self(guard)
    }
}

impl Drop for Peers {
    fn drop(&mut self) {
        loom_host_page_image_source(None);
        loom_host_page_image_relation(None);
        window::set_test_time(None);
    }
}

fn asks(name: &'static str, side: i64) -> Step {
    Box::new(move |page| {
        let before = APP.with_borrow_mut(|app| std::mem::replace(&mut app.name, name));
        SAME.set(before.is_empty() || before == name);
        page.set("name", text(name));
        page.set("side", int(side));
    })
}

fn arrives_at(scale: f64, name: &'static str, color: Option<[u8; 4]>, animated: bool) -> Step {
    Box::new(move |_| {
        APP.with_borrow_mut(|app| {
            let loads = app.loads.values_mut().filter(|load| load.name == name && load.scale == scale);
            loads.for_each(|load| load.arrive(color.map(|color| (color, [48, 24])), animated));
        });
        loom_host_page_registered_image_changed();
    })
}

fn arrives(name: &'static str, color: Option<[u8; 4]>) -> Step {
    arrives_at(2., name, color, false)
}

fn passes(seconds: f64) -> Step {
    Box::new(move |page| {
        page.next += seconds;
        window::set_test_time(Some(page.next));
    })
}

fn named(color: [u8; 4]) -> &'static str {
    match color {
        RED => "red",
        GREEN => "green",
        [230..=255, 230..=255, 230..=255, _] => "empty",
        [60..=200, 50..=160, 0..=40, _] => "mixed",
        color => panic!("{color:?}"),
    }
}

fn played(name: &'static str, source: &str, scale: f64, steps: Vec<Step>) -> (image::RgbaImage, Vec<String>) {
    APP.with_borrow_mut(|app| (app.name, app.asked) = (name, Vec::new()));
    let mut page = Page::open(source, AREA);
    (page.scale, page.next) = (scale, 1.);
    window::set_test_time(Some(page.next));
    let picture = play(page, steps).1;
    (pixels(&picture), APP.with_borrow(|app| app.asked.clone()))
}

fn shown(look: &str, in_row: bool, steps: Vec<Step>) -> (&'static str, Vec<String>) {
    let image = format!("Image(name).contentMode(\"stretch\").frame(width: side, height: 40){look}");
    let body = if in_row {
        format!("ScrollView {{ List(spacing: 0) {{ for i in range(9) key i {{ HStack(spacing: 0) {{ {image}; Spacer() }} }} }} }}")
    } else {
        format!("ZStack(alignment: .topLeading) {{ {image} }}")
    };
    let (picture, asked) = played("peer:1", &format!("state name = \"peer:1\"\nstate side = 40\n{body}.fillWidth().fillHeight()"), 2., steps);
    (named(picture.get_pixel(28, 48).0), asked)
}

#[test]
fn a_picture_that_comes_after_an_empty_answer_is_shown() {
    let _peers = Peers::open();
    for in_row in [false, true] {
        let steps = vec![passes(0.), arrives("peer:1", None), passes(0.)];
        assert_eq!(shown("", in_row, steps).0, "empty", "in a row: {in_row}");
        let steps = vec![passes(0.), arrives("peer:1", None), passes(0.), arrives("peer:1", Some(RED))];
        assert_eq!(shown("", in_row, steps).0, "red", "in a row: {in_row}");
    }
}

#[test]
fn a_hosted_crossfade_waits_for_the_next_picture_and_then_fades() {
    let _peers = Peers::open();
    for in_row in [false, true] {
        let color = |steps: Vec<Step>| {
            let waiting = vec![arrives("peer:1", Some(RED)), asks("peer:2", 40), passes(1.)];
            shown(HOSTED, in_row, waiting.into_iter().chain(steps).collect()).0
        };
        let green = || arrives("peer:2", Some(GREEN));
        assert_eq!(color(vec![]), "red", "in a row: {in_row}");
        assert_eq!(color(vec![green()]), "red", "in a row: {in_row}");
        assert_eq!(color(vec![green(), passes(0.1)]), "mixed", "in a row: {in_row}");
        assert_eq!(color(vec![green(), passes(0.3)]), "green", "in a row: {in_row}");
        assert_eq!(color(vec![arrives("peer:2", None)]), "empty", "in a row: {in_row}");
    }
    assert_eq!(shown(HOSTED, false, vec![arrives("peer:1", Some(RED)), asks("peer:2", 0)]).1, ["peer:1 40"]);
    assert_eq!(shown(HOSTED, false, vec![asks("peer:2", 40), arrives("peer:2", Some(GREEN))]).0, "green");
}

#[test]
fn a_new_tint_of_the_same_picture_does_not_fade() {
    let _peers = Peers::open();
    let tinted = format!("{HOSTED}.tint(side == 40 ? \"#1eb414\" : \"#dc1e14\")");
    assert_eq!(shown(&tinted, false, vec![arrives("peer:1", Some(RED))]).0, "green");
    let steps = vec![arrives("peer:1", Some(RED)), asks("peer:1", 48), arrives("peer:1", Some(RED)), passes(0.1)];
    assert_eq!(shown(&tinted, false, steps).0, "red");
}

#[test]
fn only_an_animated_picture_fades_in_over_the_one_before_it() {
    let _peers = Peers::open();
    for in_row in [false, true] {
        let after = |animated: bool, times: &[f64]| {
            let mut steps = vec![arrives("peer:1", Some(RED))];
            steps.extend((0..4).map(|_| passes(0.25)));
            steps.push(arrives_at(2., "peer:1", Some(GREEN), animated));
            steps.extend(times.iter().map(|&time| passes(time)));
            shown("", in_row, steps).0
        };
        let times = [&[][..], &[0.1], &[0.1, 0.2]];
        assert_eq!(times.map(|times| after(true, times)), ["red", "mixed", "green"], "in a row: {in_row}");
        assert_eq!(times.map(|times| after(false, times)), ["green"; 3], "in a row: {in_row}");
    }
}

#[test]
fn a_picture_whose_content_changes_is_shown_until_the_next_one_arrives() {
    let _peers = Peers::open();
    for (arrival, color) in [(None, "red"), (Some(GREEN), "green")] {
        let mut steps = vec![arrives("peer:1", Some(RED)), asks("peer:1", 44)];
        if let Some(green) = arrival {
            steps.push(arrives("peer:1", Some(green)));
        }
        let (seen, asked) = shown("", false, steps);
        assert_eq!((seen, asked), (color, vec!["peer:1 40".to_owned(), "peer:1 44".to_owned()]));
    }
}

fn scaled(scale: f64) -> Step {
    Box::new(move |page| page.scale = scale)
}

#[test]
fn a_row_keeps_a_picture_of_another_scale_at_its_size_in_points() {
    let _peers = Peers::open();
    let row = "HStack(spacing: 0) { Image(name).contentMode(\"center\").frame(width: 48, height: 40); Spacer() }";
    let source = format!("state name = \"\"\nstate side = 0\nScrollView {{ List(spacing: 0) {{ for i in range(9) key i {{ {row} }} }} }}.fillWidth().fillHeight()");
    let colors = |scale: f64, arrives_sharp: bool| {
        let mut steps = vec![scaled(1.), asks("peer:1", 0), arrives_at(1., "peer:1", Some(RED), false), scaled(scale)];
        if arrives_sharp {
            steps.push(arrives_at(scale, "peer:1", Some(GREEN), false));
        }
        let picture = played("", &source, scale, steps).0;
        [[4., 10.], [24., 20.], [24., 4.]].map(|point| {
            let [x, y] = point.map(|side| (side * scale) as u32);
            named(picture.get_pixel(x, y).0)
        })
    };
    for scale in [1., 2., 1.5] {
        assert_eq!(colors(scale, false), ["red", "red", "empty"], "{scale}");
    }
    assert_eq!(colors(1.5, true), ["empty", "green", "empty"]);
}

#[test]
fn each_content_mode_keeps_its_own_picture_while_another_scale_loads() {
    let _peers = Peers::open();
    let source = r#"state name = ""
        state side = 0
        ZStack(alignment: .topLeading) {
            Image(name).contentMode("fit").frame(width: 48, height: 48)
            Image(name).contentMode("fill").frame(width: 48, height: 48).margin(leading: 56)
        }.fillWidth().fillHeight()"#;
    APP.with_borrow_mut(|app| app.shapes = vec![[48, 48], [48, 24]]);
    let (picture, asked) = played("", source, 2., vec![scaled(1.), asks("portrait", 0), scaled(2.)]);
    assert_eq!(asked, ["portrait 48"; 4]);
    assert_eq!([[48, 48], [48, 8], [160, 8]].map(|[x, y]| named(picture.get_pixel(x, y).0)), ["red", "empty", "red"]);
}
