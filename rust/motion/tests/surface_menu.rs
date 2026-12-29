#![forbid(unsafe_code)]
use loom_motion::{
    Point, Rect,
    surface::{Menu, MenuFrame, MenuSettings, Morph, MorphSettings},
};

const BUTTON: (f64, f64) = (341., 305.);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Event {
    Opened,
    Dismissed,
    Selected(isize),
}
use Event::*;

struct Host {
    menu: Menu,
    events: Vec<Event>,
}

impl Host {
    fn new(presented: bool, reduced: bool) -> Self {
        let source = Rect::new(314., 278., 54., 54.);
        let destination = Rect::new(118., 278., 250., 230.);
        let morph = Morph::new(source, destination, 32., MorphSettings::default(), presented);
        Self {
            menu: Menu::new(morph, 5, reduced, MenuSettings::default()),
            events: Vec::new(),
        }
    }
    fn act(&mut self, action: u8, at: (f64, f64), row: isize, delta: f64) {
        self.menu.act(action, Point { x: at.0, y: at.1 }, row, delta);
        if self.menu.opened {
            self.events.push(Opened);
        }
        if self.menu.selection >= 0 {
            self.events.push(Selected(self.menu.selection));
        }
        if self.menu.dismissed {
            self.events.push(Dismissed);
        }
    }
    fn open(&mut self) {
        self.act(0, (0., 0.), -1, 0.);
    }
    fn dismiss(&mut self) {
        self.act(1, (0., 0.), -1, 0.);
    }
    fn toggle(&mut self) {
        self.act(2, (0., 0.), -1, 0.);
    }
    fn down(&mut self, at: (f64, f64)) {
        self.act(4, at, -1, 0.);
    }
    fn moved(&mut self, at: (f64, f64)) {
        self.act(5, at, -1, 0.);
    }
    fn up(&mut self, at: (f64, f64)) {
        self.act(6, at, -1, 0.);
    }
    fn advance(&mut self, delta: f64) {
        self.act(8, (0., 0.), -1, delta);
    }
    fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    fn frame(&self) -> MenuFrame {
        self.menu.frame()
    }
    fn presented(&self) -> bool {
        self.menu.presented
    }
    fn row(&self) -> Option<isize> {
        (self.menu.highlighted_row >= 0).then_some(self.menu.highlighted_row)
    }
}

fn closed() -> Host {
    Host::new(false, false)
}

fn shown() -> Host {
    Host::new(true, false)
}

fn near(value: f64, expected: f64, accuracy: f64) {
    assert!((value - expected).abs() <= accuracy, "{value} is not {expected} within {accuracy}");
}

#[test]
fn a_quick_tap_opens_on_release_at_the_unpressed_anchor() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.059);
    value.up(BUTTON);
    assert_eq!(value.take(), [Opened]);
    value.advance(3.);
    assert!(value.menu.at_rest());
    near(value.frame().morph.shape.rect().min_x(), 118., 0.01);
    near(value.frame().morph.shape.rect().min_y(), 278., 0.01);
}

#[test]
fn the_press_starts_25_milliseconds_after_the_touch() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.024);
    assert_eq!(value.frame().morph.source.scale, 1.);
    value.advance(0.036);
    assert!(value.frame().morph.source.scale > 1.01);
}

#[test]
fn the_press_stops_growing_when_the_menu_is_requested() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.059);
    value.up(BUTTON);
    let requested = value.frame().morph.source.scale;
    value.advance(0.039);
    assert!(requested > 1.01);
    near(value.frame().morph.source.scale, requested, 0.001);
}

#[test]
fn the_touch_glow_widens_only_after_the_finger_leaves_the_slop() {
    for (finger, size, opacity) in [((243., 393.), 160., 0.5), ((243., 404.), 320., 0.25)] {
        let mut value = shown();
        value.down((243., 393.));
        value.advance(0.1);
        value.moved(finger);
        value.advance(3.);
        near(value.frame().touch_glow_size, size, 0.5);
        near(value.frame().touch_glow_opacity, opacity, 0.005);
    }
}

#[test]
fn reopening_keeps_the_closing_kick_running() {
    let mut reopened = shown();
    let mut closed = shown();
    reopened.dismiss();
    closed.dismiss();
    reopened.advance(0.12);
    closed.advance(0.12);
    reopened.open();
    for duration in [0.04, 0.1] {
        reopened.advance(duration);
        closed.advance(duration);
    }
    let settings = MorphSettings::default();
    let opening = settings.kick_ejectee.offset(0.1, settings.speed);
    assert!(opening.abs() > 5.);
    near(reopened.frame().morph.kick, closed.frame().morph.kick + opening, 0.5);
}

#[test]
fn a_hold_opens_at_150_milliseconds_at_the_pressed_anchor() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.149);
    assert!(!value.presented());
    value.advance(0.002);
    assert_eq!(value.take(), [Opened]);
    value.advance(0.04);
    near(value.frame().morph.source.scale, 1.29, 0.03);
    value.advance(3.);
    value.up(BUTTON);
    value.advance(3.);
    assert!(value.presented());
    assert_eq!(value.take(), []);
    near(value.frame().morph.shape.rect().min_x(), 126., 0.01);
    near(value.frame().morph.shape.rect().min_y(), 270., 0.01);
}

#[test]
fn releasing_outside_the_button_before_the_hold_does_nothing() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.1);
    value.up((100., 700.));
    value.advance(3.);
    assert!(!value.presented());
    assert_eq!(value.take(), []);
    near(value.frame().morph.source.size.width, 54., 0.01);
}

#[test]
fn moving_past_the_slop_before_the_hold_cancels_it() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.033);
    value.moved((325., 305.));
    value.advance(1.);
    assert!(!value.presented());
    value.up((325., 305.));
    value.advance(3.);
    assert!(!value.presented());
    assert_eq!(value.take(), []);
    near(value.frame().morph.source.size.width, 54., 0.1);
}

#[test]
fn the_slop_is_a_square() {
    let cases = [
        ((351., 305.), true),
        ((351., 315.), true),
        ((332., 314.), true),
        ((352., 305.), false),
        ((341., 316.), false),
        ((352., 316.), false),
    ];
    for (point, opens) in cases {
        let mut value = closed();
        value.down(BUTTON);
        value.advance(0.033);
        value.moved(point);
        value.advance(0.5);
        assert_eq!(value.presented(), opens, "{point:?}");
    }
}

#[test]
fn returning_within_the_slop_and_releasing_opens() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.033);
    value.moved((325., 305.));
    value.advance(0.033);
    value.moved(BUTTON);
    value.advance(1.);
    assert!(!value.presented());
    value.up(BUTTON);
    assert_eq!(value.take(), [Opened]);
}

#[test]
fn a_release_just_off_the_button_but_within_the_slop_opens() {
    let mut value = closed();
    value.down((366., 305.));
    value.advance(0.033);
    value.up((374., 305.));
    assert_eq!(value.take(), [Opened]);
}

#[test]
fn the_held_button_stretches_toward_a_finger_that_moved_away() {
    let native = [
        ((341., 605.), (62.45, 77.55), (341., 315.85)),
        ((181., 305.), (73.77, 66.23), (335.85, 305.)),
        ((341., 225.), (68.39, 71.61), (341., 302.86)),
    ];
    for (finger, size, center) in native {
        let mut value = closed();
        value.down(BUTTON);
        value.advance(0.033);
        value.moved(finger);
        value.advance(2.);
        let shape = value.frame().morph.source;
        near(shape.size.width, size.0, 0.2);
        near(shape.size.height, size.1, 0.2);
        near(shape.center.x, center.0, 0.2);
        near(shape.center.y, center.1, 0.2);
        value.up(finger);
        value.advance(3.);
        assert!(value.menu.at_rest());
        near(value.frame().morph.source.size.height, 54., 0.1);
        near(value.frame().morph.source.center.y, 305., 0.1);
    }
}

#[test]
fn the_held_button_stretch_counts_the_drag_from_where_the_touch_started() {
    let mut value = closed();
    value.down((320., 305.));
    value.advance(0.033);
    value.moved((300., 305.));
    value.advance(2.);
    near(value.frame().morph.source.center.x, 340.5, 0.2);
    near(value.frame().morph.source.size.width, 70.4, 0.2);
}

#[test]
fn the_menu_gives_to_a_drag_by_its_distance_from_the_start_and_past_the_edge() {
    let native = [
        ((243., 309.), (243., 477.), (0.9951, 1.0049), (0., 1.14)),
        ((243., 309.), (243., 600.), (0.9788, 1.0212), (0., 4.97)),
        ((243., 477.), (243., 600.), (0.9837, 1.0163), (0., 3.81)),
        ((243., 477.), (243., 309.), (0.9953, 1.0048), (0., -1.14)),
        ((243., 393.), (40., 393.), (1.0158, 0.984), (-4.15, 0.)),
    ];
    for (start, finger, scale, shift) in native {
        let mut value = shown();
        value.down(start);
        value.moved(finger);
        value.advance(3.);
        near(value.frame().stretch.width, scale.0, 6e-4);
        near(value.frame().stretch.height, scale.1, 6e-4);
        near(value.frame().morph.shape.center.x - 243., shift.0, 0.15);
        near(value.frame().morph.shape.center.y - 393., shift.1, 0.15);
    }
}

fn watch(value: &mut Host, highest: &mut f64, duration: f64) {
    for _ in 0..(duration * 1000.).round() as usize {
        value.advance(0.001);
        *highest = highest.max(value.frame().stretch.height);
    }
}

#[test]
fn a_fast_drag_across_rows_gives_as_much_as_native_does() {
    for (step, interval, peak) in [
        (6., 0.0327, 1.0082),
        (14., 0.0394, 1.0114),
        (28., 0.0433, 1.0172),
        (56., 0.0417, 1.0219),
    ] {
        let mut value = shown();
        value.down((243., 309.));
        value.advance(0.6);
        let mut y = 309.;
        let mut highest = 1.;
        while y + step <= 477. {
            y += step;
            value.moved((243., y));
            watch(&mut value, &mut highest, interval);
        }
        watch(&mut value, &mut highest, 0.4);
        near(highest, peak, 0.0012);
        value.advance(2.);
        near(value.frame().stretch.height, 1. + (y - 309.) / (148. * 230.), 2e-4);
    }
}

#[test]
fn the_highlight_slides_through_a_fast_drag_and_the_release_row_wins() {
    let mut value = shown();
    value.down((243., 309.));
    value.advance(0.5);
    let mut centers = Vec::new();
    for y in [365., 421., 477.] {
        value.moved((243., y));
        value.advance(1. / 60.);
        centers.push(value.frame().highlight.mid_y());
    }
    for (center, native) in centers.into_iter().zip([39.4, 70.5, 114.4]) {
        near(center, native, 2.);
    }
    value.take();
    value.up((243., 477.));
    assert_eq!(value.take(), [Selected(4), Dismissed]);
}

#[test]
fn the_highlight_waits_while_the_finger_stays_within_the_slop() {
    let mut value = shown();
    value.down((243., 309.));
    value.moved((251., 317.));
    assert_eq!(value.row(), None);
    value.moved((243., 321.));
    assert_eq!(value.row(), Some(0));
}

#[test]
fn rows_react_to_a_held_finger_once_it_leaves_the_slop() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.5);
    value.moved((333., 313.));
    assert_eq!(value.row(), None);
    value.moved((325., 305.));
    assert_eq!(value.row(), Some(0));
    value.take();
    value.up((325., 305.));
    assert_eq!(value.take(), [Selected(0), Dismissed]);
}

#[test]
fn a_touch_outside_the_open_menu_dismisses_as_soon_as_it_moves() {
    for (still, moved) in [((60., 690.), (60., 688.)), ((67., 707.), (69., 709.))] {
        let mut value = shown();
        value.down((60., 700.));
        value.advance(0.4);
        value.moved(still);
        assert!(value.presented());
        value.moved(moved);
        assert!(!value.presented());
        assert_eq!(value.take(), [Dismissed]);
        value.moved((243., 393.));
        value.up((243., 393.));
        assert_eq!(value.row(), None);
        assert_eq!(value.take(), []);
    }
}

#[test]
fn a_still_press_outside_stops_being_a_tap_after_a_while() {
    for (duration, dismisses) in [(1.4, true), (1.65, false)] {
        let mut value = shown();
        value.down((60., 700.));
        value.advance(duration);
        value.up((60., 700.));
        assert_eq!(value.presented(), !dismisses, "held {duration} s");
    }
}

#[test]
fn dragging_from_the_button_highlights_and_selects_a_row() {
    let mut value = closed();
    value.down(BUTTON);
    value.advance(0.5);
    value.moved((340., 304.));
    assert_eq!(value.row(), None);
    value.moved((240., 301.));
    assert_eq!(value.row(), Some(0));
    value.advance(1.);
    near(value.frame().highlight_opacity, 1., 0.01);
    near(value.frame().highlight.min_y(), 10., 0.01);
    value.moved((240., 370.));
    value.advance(1.);
    assert_eq!(value.row(), Some(2));
    near(value.frame().highlight.min_y(), 94., 0.01);
    value.take();
    value.up((240., 370.));
    assert_eq!(value.take(), [Selected(2), Dismissed]);
    assert_eq!(value.frame().highlight_opacity, 0.);
}

#[test]
fn a_quick_tap_on_a_row_selects_it_without_showing_the_highlight() {
    let mut value = shown();
    value.down((243., 393.));
    value.advance(0.08);
    assert_eq!(value.frame().highlight_opacity, 0.);
    value.up((243., 393.));
    assert_eq!(value.take(), [Selected(2), Dismissed]);
}

#[test]
fn release_outside_keeps_the_menu_and_a_tap_outside_dismisses_it() {
    let mut value = shown();
    value.down((243., 393.));
    value.moved((243., 800.));
    assert_eq!(value.row(), None);
    value.up((243., 800.));
    assert!(value.presented());
    value.down((60., 700.));
    assert!(value.presented());
    value.up((60., 700.));
    assert!(!value.presented());
}

#[test]
fn the_stretch_follows_the_finger_and_settles_back() {
    let mut value = shown();
    value.down((243., 393.));
    value.moved((243., 908.));
    value.advance(1.);
    let ey = 420. / 6000.;
    near(value.frame().stretch.height, 1. + ey, 1e-3);
    near(value.frame().stretch.width, 1. - ey, 1e-3);
    near(value.frame().morph.shape.center.y, 393. + 230. * ey * (1. + ey), 0.1);
    value.up((243., 908.));
    value.advance(3.);
    assert!(value.menu.at_rest());
    near(value.frame().stretch.height, 1., 1e-3);
    near(value.frame().morph.shape.center.y, 393., 0.1);
}

#[test]
fn dismissing_mid_open_keeps_value_and_velocity() {
    let mut value = closed();
    value.open();
    value.advance(0.14);
    let before = value.frame().morph.progress;
    value.advance(0.001);
    let rate = (value.frame().morph.progress - before) / 0.001;
    value.dismiss();
    value.advance(0.039);
    let at_retarget = value.frame().morph.progress;
    value.advance(0.002);
    assert!(rate > 0.);
    assert!(value.frame().morph.progress > at_retarget);
}

#[test]
fn one_large_step_ends_where_many_small_steps_do() {
    let mut once = closed();
    let mut often = closed();
    once.down(BUTTON);
    often.down(BUTTON);
    once.advance(0.3);
    for _ in 0..300 {
        often.advance(0.001);
    }
    near(once.frame().morph.progress, often.frame().morph.progress, 1e-6);
    near(once.frame().morph.source.scale, often.frame().morph.source.scale, 1e-6);
}

#[test]
fn the_caption_never_jumps_when_the_direction_reverses() {
    let mut reversals = 0;
    for opening in [true, false] {
        for milliseconds in 1..=600 {
            let mut value = Host::new(!opening, false);
            value.toggle();
            value.advance(f64::from(milliseconds) / 1000.);
            let progress = value.frame().morph.progress;
            if !(0.75..=1.).contains(&progress) {
                continue;
            }
            reversals += 1;
            value.toggle();
            let mut seen = value.frame().caption_opacity;
            for _ in 0..90 {
                value.advance(1. / 60.);
                let caption = value.frame().caption_opacity;
                assert!((caption - seen).abs() <= 0.2 + 1e-9, "opening {opening} after {milliseconds} ms");
                seen = caption;
            }
        }
    }
    assert!(reversals > 100);
}

#[test]
fn the_caption_follows_the_measured_fades_when_uninterrupted() {
    for opening in [true, false] {
        let mut value = Host::new(!opening, false);
        value.toggle();
        for _ in 0..90 {
            value.advance(1. / 60.);
            let frame = value.frame();
            let progress = frame.morph.progress;
            let expected = if value.menu.morph.presented { (0.94 - progress) / 0.06 } else { (0.97 - progress) / 0.19 };
            if !frame.shows_menu {
                continue;
            }
            near(frame.caption_opacity, expected.clamp(0., 1.), 1e-9);
        }
    }
}

#[test]
fn reduced_motion_fades_in_place_without_scaling() {
    let mut value = Host::new(false, true);
    value.down(BUTTON);
    value.advance(0.1);
    near(value.frame().morph.source.size.width, 54., 1e-9);
    value.advance(0.2);
    let frame = value.frame();
    assert_eq!(frame.morph.shape.rect(), Rect::new(118., 278., 250., 230.));
    assert!(frame.menu_opacity > 0.);
    assert!(frame.menu_opacity < 1.);
    value.up(BUTTON);
    value.advance(3.);
    near(value.frame().menu_opacity, 1., 0.01);
    assert!(!value.frame().shows_source);
    value.dismiss();
    value.advance(3.);
    assert!(!value.frame().shows_menu);
    near(value.frame().source_opacity, 1., 0.01);
}
