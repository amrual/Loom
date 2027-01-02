#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_motion::{Point, Rect, Size, scale};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    host::Effect,
    model::{Trust, Value},
    session::{Event, Input, Session},
};

type Frame = [f64; 4];

#[derive(Debug, PartialEq)]
enum Report {
    Zoom(f64),
    Size([f64; 2]),
}

#[derive(Clone, Copy)]
struct Wheel {
    moved: [f64; 2],
    command: bool,
    momentum: bool,
    inverted: bool,
    precise: bool,
    offered: bool,
}

const WHEEL: Wheel = Wheel {
    moved: [0.; 2],
    command: false,
    momentum: false,
    inverted: false,
    precise: true,
    offered: false,
};

struct Picture {
    session: Session<'static>,
    now: f64,
    room: [f64; 2],
    scale: f64,
    flipped: bool,
    body: Frame,
}

impl Picture {
    fn new(content: [f64; 2]) -> Self {
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let source = include_str!("../../compiler/plans/MagnifyLayout.loom");
        let bytes = loom_compiler::compile(source, &options)
            .unwrap()
            .document
            .encoded()
            .unwrap();
        let session = Session::open(
            decode(bytes.leak(), DecodeProfile::Bundled).unwrap(),
            Trust::App,
        )
        .unwrap();
        let mut picture = Self {
            session,
            now: 0.,
            room: [240., 160.],
            scale: 2.,
            flipped: false,
            body: [0.; 4],
        };
        let size = content.map(Input::Double);
        picture.set("content", Input::List(&size));
        picture.set("toldSize", Input::List(&size));
        picture.reset();
        picture
    }

    fn slot(&self, name: &str) -> usize {
        let document = self.session.document();
        document
            .slots
            .iter()
            .position(|slot| document.constants.string(slot.name) == Some(name))
            .unwrap()
    }

    fn set(&mut self, name: &str, value: Input<'_>) {
        let slot = loom_runtime::model::SlotId(self.slot(name) as u32);
        self.session.step(&[Event::Set(slot, value)]).unwrap();
    }

    fn zoom(&self) -> f64 {
        self.session
            .values()
            .double(self.session.state()[self.slot("zoom")])
            .unwrap()
    }

    fn field(&self, name: &str) -> Value {
        let values = self.session.values();
        let Value::Record(record) = self.session.state()[self.slot("plan")] else {
            return Value::Null;
        };
        let (keys, fields) = values.record(record).unwrap();
        keys.iter()
            .position(|&key| values.string(key).unwrap() == name)
            .map_or(Value::Null, |at| fields[at])
    }

    fn frame(&self, name: &str) -> Option<Frame> {
        let Value::List(frame) = self.field(name) else {
            return None;
        };
        let values = self.session.values();
        Some(
            <[Value; 4]>::try_from(values.list(frame).unwrap())
                .unwrap()
                .map(|side| values.double(side).unwrap()),
        )
    }

    fn ask(&mut self, question: &str, arguments: &[Input<'_>]) -> Option<Frame> {
        let ([w, h], body) = (self.room, self.body.map(Input::Double));
        let room = [
            Input::Double(w),
            Input::Double(h),
            Input::Double(self.scale),
            Input::Bool(self.flipped),
        ];
        let arguments = [&[Input::List(&room), Input::List(&body)], arguments].concat();
        self.session
            .step_at(
                self.now,
                vec![Event::Handler(question, &arguments)],
                false,
                false,
                false,
            )
            .unwrap();
        let frame = self.frame("frame");
        self.body = frame.unwrap_or(self.body);
        frame
    }

    fn reset(&mut self) -> Frame {
        self.ask("reset", &[]).unwrap()
    }

    fn resize(&mut self, size: [f64; 2]) -> Option<Frame> {
        self.ask("resize", &size.map(Input::Double))
    }

    fn layout(&mut self, [w, h]: [f64; 2]) -> Option<Frame> {
        self.ask(
            "layout",
            &[Input::Double(w), Input::Double(h), Input::Bool(false)],
        )
    }

    fn add(&mut self, by: f64, [x, y]: [f64; 2]) -> Option<Frame> {
        self.ask(
            "add",
            &[
                Input::Double(by),
                Input::Bool(false),
                Input::Double(x),
                Input::Double(y),
            ],
        )
    }

    fn step(&mut self, by: f64) -> Option<Frame> {
        self.ask("step", &[Input::Double(by)])
    }

    fn smart(&mut self, [x, y]: [f64; 2]) -> Option<Frame> {
        self.ask(
            "smart",
            &[Input::Bool(true), Input::Double(x), Input::Double(y)],
        )
    }

    fn pinch(&mut self, by: f64, [x, y]: [f64; 2], phase: &str) -> Option<Frame> {
        self.ask(
            "pinch",
            &[
                Input::Double(by),
                Input::Text(phase),
                Input::Double(x),
                Input::Double(y),
            ],
        )
    }

    fn press(&mut self, at: [f64; 2]) -> Option<Frame> {
        self.ask("press", &at.map(Input::Double))
    }

    fn drag(&mut self, to: [f64; 2]) -> Option<Frame> {
        self.ask("drag", &to.map(Input::Double))
    }

    fn release(&mut self) {
        self.ask("release", &[]);
    }

    fn wheel(&mut self, turn: Wheel) -> (Option<Frame>, bool) {
        let flags = [
            turn.command,
            turn.momentum,
            turn.inverted,
            turn.precise,
            turn.offered,
        ]
        .map(Input::Bool);
        let frame = self.ask(
            "wheel",
            &[
                &turn.moved.map(Input::Double),
                flags.as_slice(),
                &MIDDLE.map(Input::Double),
            ]
            .concat(),
        );
        (frame, matches!(self.field("passes"), Value::Bool(true)))
    }

    fn leave(&mut self) {
        self.ask("leave", &[]);
    }

    fn tick(&mut self, clock: f64, heard: &mut impl FnMut(&mut Self, &Report)) -> Vec<Report> {
        self.session.step(&[Event::WindowClock(clock)]).unwrap();
        self.now = clock;
        let values = self.session.values();
        let mut due = Vec::new();
        for effect in self.session.effects() {
            if let Effect::Emit { args, .. } = effect {
                due.push(values.double(args[0]).unwrap());
            }
        }
        let mut told = Vec::new();
        for ticket in due {
            self.ask("report", &[Input::Double(ticket)]);
            let values = self.session.values();
            let report = match (self.field("zoom"), self.field("size")) {
                (Value::Null, Value::Null) => continue,
                (Value::Null, Value::List(size)) => {
                    let sides = <[Value; 2]>::try_from(values.list(size).unwrap()).unwrap();
                    Report::Size(sides.map(|side| values.double(side).unwrap()))
                }
                (zoom, _) => Report::Zoom(values.double(zoom).unwrap()),
            };
            heard(self, &report);
            told.push(report);
        }
        told
    }

    fn wait_and(&mut self, seconds: f64, mut heard: impl FnMut(&mut Self, &Report)) -> Vec<Report> {
        let end = self.now + seconds;
        let mut told = Vec::new();
        while let Some(due) = self.session.next_deadline().filter(|&due| due <= end) {
            told.extend(self.tick(due, &mut heard));
        }
        self.now = end;
        told
    }

    fn wait(&mut self, seconds: f64) -> Vec<Report> {
        self.wait_and(seconds, |_, _| {})
    }

    fn stall(&mut self, seconds: f64, mut heard: impl FnMut(&mut Self, &Report)) -> Vec<Report> {
        self.tick(self.now + seconds, &mut heard)
    }
}

const MIDDLE: [f64; 2] = [120., 80.];

fn magnified(by: f64) -> Picture {
    let mut picture = Picture::new([160., 100.]);
    picture.add(by, MIDDLE);
    picture
}

#[test]
fn the_picture_is_centered_at_whole_pixels() {
    let mut picture = Picture::new([101.3, 79.7]);
    assert_eq!(picture.body, [70., 40., 101., 79.5]);
    picture.scale = 0.;
    assert_eq!(picture.reset(), [70., 41., 101., 79.]);
    assert_eq!(Picture::new([0., 0.]).body, [120., 80., 0., 0.]);
}

#[test]
fn content_is_centered_and_magnified_around_the_point() {
    for scale in [1., 2.] {
        let mut picture = Picture::new([160., 100.]);
        picture.scale = scale;
        picture.body = [0., 0., 160., 100.];
        assert_eq!(picture.layout([240., 160.]), Some([40., 30., 160., 100.]));
        assert_eq!(picture.body, [40., 30., 160., 100.]);
        picture.add(1., [60., 50.]);
        assert_eq!(picture.zoom(), 2.);
        assert_eq!(picture.body, [0., 0., 320., 200.]);
        picture.add(20., [100., 60.]);
        assert_eq!(picture.zoom(), 8.);
        picture.reset();
        assert_eq!(picture.body, [40., 30., 160., 100.]);
    }
}

#[test]
fn a_pinch_at_its_zoom_limit_keeps_the_current_origin() {
    for scale in [1., 2.] {
        let mut picture = Picture::new([160., 100.]);
        picture.scale = scale;
        picture.set("most", Input::Double(2.));
        picture.add(1., [60., 50.]);
        let pinched = picture.body;
        assert_eq!(picture.add(0.5, [60., 50.]), None);
        assert_eq!(picture.body, pinched);
        assert_eq!(picture.add(0., [-1., 50.]), None);
        assert_eq!(picture.body, pinched);
    }
}

#[test]
fn zoom_keeps_the_point_under_the_pointer_and_stops_at_the_edges() {
    let mut picture = magnified(1.);
    assert_eq!(picture.body, [-40., -20., 320., 200.]);
    assert_eq!(picture.add(1., MIDDLE), Some([-120., -70., 480., 300.]));
    picture.ask("fitted", &[]);
    assert_eq!(picture.frame("fitted"), Some([-40., -70. / 3., 160., 100.]));

    let mut corner = Picture::new([160., 100.]);
    for (at, origin) in [
        ([60., 50.], [0., 0.]),
        ([199., 129.], [-80., -40.]),
        ([10., 50.], [-40., -20.]),
        ([40., 30.], [0., 0.]),
    ] {
        assert_eq!(corner.reset(), [40., 30., 160., 100.]);
        assert_eq!(corner.add(1., at), Some([origin[0], origin[1], 320., 200.]));
    }
}

#[test]
fn an_axis_that_still_fits_stays_centered() {
    let mut picture = Picture::new([160., 20.]);
    assert_eq!(picture.add(2., MIDDLE), Some([-120., 50., 480., 60.]));
    assert_eq!(
        picture.wheel(Wheel {
            moved: [30., 30.],
            ..WHEEL
        }),
        (Some([-90., 50., 480., 60.]), false)
    );
}

#[test]
fn zoom_stays_between_the_limits() {
    let mut picture = magnified(20.);
    assert_eq!(picture.zoom(), 8.);
    assert_eq!(picture.add(1., MIDDLE), None);
    assert_eq!(picture.add(-20., MIDDLE), Some([40., 30., 160., 100.]));
    assert_eq!(picture.zoom(), 1.);
    assert_eq!(picture.add(f64::NAN, [0., 0.]), None);
    picture.set("least", Input::Double(0.25));
    assert_eq!(picture.add(-20., MIDDLE), Some([100., 68., 40., 25.]));
}

#[test]
fn a_limit_without_a_size_never_loses_the_picture() {
    for (least, most) in [
        (1., 0.),
        (0., 0.),
        (1., f64::NAN),
        (1., f64::INFINITY),
        (f64::NEG_INFINITY, 8.),
        (-3., 8.),
    ] {
        for content in [[160., 100.], [0., 0.], [0., 50.]] {
            let mut picture = Picture::new(content);
            picture.set("least", Input::Double(least));
            picture.set("most", Input::Double(most));
            for by in [0.5, -9., 0.5] {
                picture.step(by);
                picture.smart([60., 50.]);
                picture.wheel(Wheel {
                    moved: [0., 30.],
                    command: true,
                    ..WHEEL
                });
                picture.press(MIDDLE);
                picture.drag([157., 51.]);
                picture.ask("fitted", &[]);
                let shown = [picture.body, picture.frame("fitted").unwrap()].concat();
                assert!(
                    picture.zoom() >= 0. && shown.iter().all(|side| side.is_finite()),
                    "{least} {most} {content:?} {shown:?}"
                );
            }
        }
    }
}

#[test]
fn a_smart_zoom_fills_the_room_and_goes_back() {
    for (content, zoom) in [
        ([160., 100.], 2.),
        ([20., 100.], 3.),
        ([480., 320.], 1.),
        ([0., 0.], 3.),
    ] {
        let mut picture = Picture::new(content);
        picture.smart(MIDDLE);
        assert_eq!(picture.zoom(), zoom);
    }
    let mut picture = magnified(2.5);
    picture.smart(MIDDLE);
    assert_eq!(picture.zoom(), 1.);
}

#[test]
fn only_a_real_change_of_the_size_moves_the_picture() {
    let mut picture = Picture::new([160., 100.]);
    assert_eq!(picture.resize([161., 99.]), None);
    assert_eq!(picture.resize([161., 101.]), Some([40., 30., 161., 101.]));
}

#[test]
fn layout_centers_once_in_a_new_size_and_keeps_the_place_of_a_pinch() {
    let mut picture = Picture::new([160., 100.]);
    assert_eq!(picture.layout([240., 160.]), Some([40., 30., 160., 100.]));
    assert_eq!(picture.layout([240., 160.]), None);
    picture.add(1., [60., 50.]);
    assert_eq!(picture.layout([240., 160.]), None);
    assert_eq!(picture.layout([400., 240.]), Some([40., 20., 320., 200.]));
    assert_eq!(magnified(1.).layout([240., 160.]), None);
}

#[test]
fn a_drag_moves_the_picture_within_its_edges() {
    let mut picture = magnified(2.);
    let start = picture.body;
    assert_eq!(picture.drag([157., 51.]), None);
    picture.press(MIDDLE);
    assert_eq!(picture.drag([157., 51.]), Some([-83., -99., 480., 300.]));
    assert_eq!(picture.drag([400., -200.]), Some([0., -140., 480., 300.]));
    picture.release();
    assert_eq!(picture.drag([157., 51.]), None);
    picture.body = start;
    let fitted = picture.add(-2., MIDDLE);
    assert_eq!(picture.press(MIDDLE), fitted);
    assert_eq!(picture.drag([157., 51.]), None);
}

#[test]
fn a_drag_can_start_on_the_left_or_bottom_edge() {
    let mut picture = magnified(2.);
    picture.press([0., 80.]);
    assert_eq!(picture.drag([30., 80.]), Some([-90., -70., 480., 300.]));
    picture.press([0., 0.]);
    assert_eq!(picture.drag([0., 25.]), Some([-90., -45., 480., 300.]));
}

#[test]
fn the_wheel_scrolls_only_the_axis_that_it_turns() {
    let turned = |body: Option<[f64; 2]>, moved: [f64; 2], flipped: bool| {
        let mut picture = magnified(2.);
        picture.flipped = flipped;
        if let Some([x, y]) = body {
            picture.body = [x, y, 480., 300.];
        }
        let (frame, passes) = picture.wheel(Wheel { moved, ..WHEEL });
        assert!(!passes);
        frame.map(|[x, y, ..]| [x, y]).unwrap()
    };
    assert_eq!(turned(None, [-23., 17.], false), [-143., -87.]);
    assert_eq!(turned(None, [5000., 0.], false), [0., -70.]);
    assert_eq!(
        turned(Some([-120.3, -50.3]), [0., -10.], false),
        [-120.3, -40.5]
    );
    assert_eq!(
        turned(Some([-120.3, -50.3]), [0., 0.], false),
        [-120.3, -50.3]
    );
    assert_eq!(turned(None, [-23., 17.], true), [-143., -53.]);
}

#[test]
fn the_wheel_zooms_with_command_and_passes_on_at_the_smallest_size() {
    let zoomed = |start: f64, turn: Wheel| {
        let mut picture = magnified(start - 1.);
        picture.set("least", Input::Double(0.25));
        let (_, passes) = picture.wheel(turn);
        assert!(!passes);
        picture.zoom()
    };
    let turn = |dy: f64| Wheel {
        moved: [0., dy],
        command: true,
        ..WHEEL
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-12, "{a} {b}");
    assert_eq!(
        zoomed(
            1.,
            Wheel {
                momentum: true,
                ..turn(10.)
            }
        ),
        1.
    );
    assert_eq!(zoomed(1., turn(0.)), 1.);
    near(zoomed(1., turn(10.)), 0.1_f64.exp());
    near(
        zoomed(
            1.,
            Wheel {
                inverted: true,
                ..turn(-10.)
            },
        ),
        0.1_f64.exp(),
    );
    near(
        zoomed(
            1.,
            Wheel {
                precise: false,
                ..turn(2.)
            },
        ),
        0.3_f64.exp(),
    );
    near(zoomed(1., turn(0.5)), 0.005_f64.exp());
    near(zoomed(1.5, turn(-1.)), 1.5 * (-0.01_f64).exp());
    assert_eq!(zoomed(1.5, turn(-100.)), 1.);
    assert_eq!(zoomed(1.05, turn(-4.4)), 1.);
    assert_eq!(zoomed(1.05, turn(-10.)), 1.);

    let mut fitted = Picture::new([160., 100.]);
    let body = fitted.body;
    assert_eq!(
        fitted.wheel(Wheel {
            moved: [0., 10.],
            ..WHEEL
        }),
        (Some(body), true)
    );
    assert_eq!(
        fitted.wheel(Wheel {
            moved: [0., 10.],
            offered: true,
            ..WHEEL
        }),
        (None, true)
    );
    assert_eq!(
        magnified(0.5)
            .wheel(Wheel {
                moved: [0., 10.],
                offered: true,
                ..WHEEL
            })
            .1,
        false
    );
}

#[test]
fn each_new_zoom_and_size_is_told_once() {
    let mut picture = Picture::new([160., 100.]);
    picture.smart(MIDDLE);
    assert_eq!(picture.wait(0.19), []);
    assert_eq!(
        picture.wait(0.02),
        [Report::Size([320., 200.]), Report::Zoom(2.)]
    );
    picture.pinch(0., MIDDLE, "ended");
    assert_eq!(picture.wait(1.), []);
    picture.reset();
    picture.pinch(0., MIDDLE, "ended");
    assert_eq!(picture.wait(1.), []);
    picture.smart(MIDDLE);
    assert_eq!(
        picture.wait(1.),
        [Report::Size([320., 200.]), Report::Zoom(2.)]
    );
}

#[test]
fn the_size_of_the_app_is_not_told_back_on_any_screen() {
    for scale in [1., 2.] {
        let mut picture = Picture::new([100., 100.]);
        picture.scale = scale;
        picture.resize([260., 220.]);
        picture.reset();
        picture.smart(MIDDLE);
        assert_eq!(picture.wait(1.), []);
        let whole = Some(picture.body);
        assert_eq!(picture.press(MIDDLE), whole);
        assert_eq!(picture.drag([90., 60.]), Some([-20., -50., 260., 220.]));
        assert_eq!(picture.drag([90., 60.]), None);
    }
}

#[test]
fn steps_around_the_center_are_told_together() {
    let mut picture = Picture::new([160., 100.]);
    picture.step(0.5);
    assert_eq!(picture.field("animated"), Value::Bool(true));
    assert_eq!(picture.wait(0.1), []);
    assert_eq!(picture.step(0.5), Some([-40., -20., 320., 200.]));
    assert_eq!(picture.wait(0.15), []);
    assert_eq!(picture.wait(0.1), [Report::Zoom(2.)]);
    picture.set("most", Input::Double(2.));
    assert_eq!(picture.step(0.5), None);
    assert_eq!(picture.wait(1.), []);
}

#[test]
fn a_pinch_tells_the_size_at_its_end_and_the_zoom_of_the_moment() {
    let mut picture = Picture::new([160., 100.]);
    picture.pinch(0., MIDDLE, "began");
    picture.pinch(1., MIDDLE, "");
    assert_eq!(picture.wait(1.), []);
    picture.pinch(0., MIDDLE, "ended");
    picture.add(1., MIDDLE);
    assert_eq!(picture.wait(0.25), [Report::Zoom(3.)]);
    assert_eq!(picture.wait(0.1), [Report::Size([320., 200.])]);
}

#[test]
fn a_new_pinch_drops_only_the_size_that_waits() {
    let mut picture = Picture::new([160., 100.]);
    picture.smart(MIDDLE);
    picture.pinch(0., MIDDLE, "began");
    picture.pinch(0., MIDDLE, "");
    assert_eq!(picture.wait(1.), [Report::Zoom(2.)]);
    picture.pinch(0., MIDDLE, "ended");
    assert_eq!(picture.wait(1.), [Report::Size([320., 200.])]);
}

#[test]
fn a_reset_and_a_closed_window_drop_what_waits() {
    let mut picture = Picture::new([160., 100.]);
    picture.smart(MIDDLE);
    assert_eq!(picture.reset(), [40., 30., 160., 100.]);
    assert_eq!(picture.wait(1.), []);
    picture.smart(MIDDLE);
    picture.leave();
    assert_eq!(picture.wait(1.), []);
    picture.pinch(0., MIDDLE, "ended");
    assert_eq!(
        picture.wait(1.),
        [Report::Zoom(2.), Report::Size([320., 200.])]
    );
    picture.pinch(1., MIDDLE, "ended");
    assert_eq!(picture.wait(0.25), [Report::Zoom(3.)]);
    picture.leave();
    assert_eq!(picture.wait(1.), []);
}

#[test]
fn a_scroll_pans_the_picture_and_command_scroll_zooms() {
    use Input::{Bool, Double};
    let mut picture = Picture::new([100., 100.]);
    picture.room = [200., 200.];
    picture.flipped = true;
    picture.reset();
    let scroll = |picture: &mut Picture, dx, dy, command| {
        let turn = [
            Double(dx), Double(dy), Bool(command), Bool(false), Bool(false),
            Bool(true), Bool(true), Double(100.), Double(100.),
        ];
        picture.ask("wheel", &turn);
        assert!(!matches!(picture.field("passes"), Value::Bool(true)));
    };
    scroll(&mut picture, 0., 40., true);
    assert_ne!(picture.zoom(), 1.);
    picture.reset();
    picture.set("most", Double(8.));
    for _ in 0..3 {
        picture.add(1., [100., 100.]);
    }
    let [x, y, _, _] = picture.body;
    scroll(&mut picture, 15., 0., false);
    assert_eq!(picture.body[..2], [x + 15., y]);
    scroll(&mut picture, 0., -12., false);
    assert_eq!(picture.body[..2], [x + 15., y - 12.]);
}

#[test]
fn a_nonfinite_limit_or_width_keeps_the_picture() {
    let mut picture = Picture::new([100., 100.]);
    picture.room = [200., 200.];
    picture.flipped = true;
    let check_width = |picture: &mut Picture| {
        picture.ask("fitted", &[]);
        assert!(picture.frame("fitted").unwrap()[2].is_finite());
        assert!(picture.body[2].is_finite());
    };
    for limit in [0., f64::INFINITY, f64::NAN] {
        picture.reset();
        picture.set("most", Input::Double(limit));
        picture.step(0.5);
        picture.wait(1.);
        check_width(&mut picture);
    }
    picture.resize([f64::NAN, 100.]);
    check_width(&mut picture);
}

#[test]
fn detaching_on_zoom_cancels_the_pending_pinch_size() {
    for wait in [0., 0.4] {
        let mut picture = Picture::new([100., 100.]);
        picture.room = [200., 200.];
        picture.flipped = true;
        picture.reset();
        picture.pinch(1., [100., 100.], "ended");
        let mut reports = picture.stall(wait, |picture, _| picture.leave());
        reports.extend(picture.wait_and(0.4, |picture, _| picture.leave()));
        assert_eq!(reports, [Report::Zoom(2.)]);
    }
}

#[test]
fn the_size_callback_decides_which_zoom_is_reported() {
    for action in ["leave", "reset", "add"] {
        let mut picture = Picture::new([100., 100.]);
        picture.room = [200., 200.];
        picture.flipped = true;
        picture.reset();
        picture.smart([100., 100.]);
        let reports = picture.wait_and(0.3, |picture, report| {
            if let Report::Size(_) = report {
                match action {
                    "leave" => picture.leave(),
                    "reset" => { picture.reset(); }
                    "add" => { picture.add(1., [0., 0.]); }
                    _ => unreachable!(),
                }
            }
        });
        let size = Report::Size([300., 300.]);
        if action == "add" {
            assert_eq!(reports, [size, Report::Zoom(4.)]);
        } else {
            assert_eq!(reports, [size]);
        }
    }
}

#[test]
fn a_call_of_the_app_decides_about_the_report_after_it() {
    for late in [false, true] {
        let hear = |picture: &mut Picture, call: fn(&mut Picture, &Report)| {
            if late {
                picture.stall(0.4, call)
            } else {
                picture.wait_and(0.4, call)
            }
        };
        let size = || Report::Size([320., 200.]);
        let mut picture = Picture::new([160., 100.]);
        picture.pinch(1., MIDDLE, "ended");
        assert_eq!(
            hear(&mut picture, |picture, _| picture.leave()),
            [Report::Zoom(2.)]
        );

        let smart = || {
            let mut picture = Picture::new([160., 100.]);
            picture.smart(MIDDLE);
            picture
        };
        assert_eq!(hear(&mut smart(), |picture, _| picture.leave()), [size()]);
        assert_eq!(
            hear(&mut smart(), |picture, _| drop(picture.reset())),
            [size()]
        );
        let grown = |picture: &mut Picture, report: &Report| {
            if let Report::Size(_) = report {
                picture.add(1., MIDDLE);
            }
        };
        assert_eq!(hear(&mut smart(), grown), [size(), Report::Zoom(3.)]);

        let mut picture = Picture::new([160., 100.]);
        picture.pinch(1., MIDDLE, "ended");
        assert_eq!(
            hear(&mut picture, |picture, report| {
                if let Report::Zoom(_) = report {
                    picture.pinch(0., MIDDLE, "began");
                }
            }),
            [Report::Zoom(2.)]
        );
    }
}

#[test]
fn a_step_in_a_report_starts_the_wait_anew() {
    let mut picture = Picture::new([160., 100.]);
    picture.smart(MIDDLE);
    let told = picture.stall(0.2, |picture, _| drop(picture.step(0.5)));
    assert_eq!(told, [Report::Size([320., 200.])]);
    assert_eq!(picture.wait(0.19), []);
    assert_eq!(picture.wait(0.02), [Report::Zoom(2.5)]);
}

#[test]
fn the_place_of_the_pointer_agrees_with_the_shared_zoom_rule() {
    let mut seed = 7_u64;
    let mut pick = |low: f64, high: f64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        low + (high - low) * ((seed >> 33) % 10_000) as f64 / 10_000.
    };
    let mut picture = Picture::new([160., 100.]);
    picture.set("least", Input::Double(0.1));
    let mut inside = 0;
    for _ in 0..3_000 {
        let content = [pick(20., 500.), pick(20., 400.)];
        let past = [
            pick(-300., 100.),
            pick(-200., 90.),
            pick(20., 700.),
            pick(20., 500.),
        ];
        let at = [
            past[0] + past[2] * pick(-0.1, 1.1),
            past[1] + past[3] * pick(-0.1, 1.1),
        ];
        let by = pick(-0.8, 4.);
        picture.room = [pick(100., 400.), pick(100., 300.)];
        picture.scale = pick(1., 4.).floor();
        picture.set("content", Input::List(&content.map(Input::Double)));
        picture.set("zoom", Input::Double(1.));
        picture.body = past;
        let shown = picture.add(by, at).unwrap();
        let size = |[width, height]: [f64; 2]| Size { width, height };
        let next = scale::magnified_size(size(content), picture.zoom(), picture.scale);
        let (frame, point) = (
            Rect::new(past[0], past[1], past[2], past[3]),
            Point { x: at[0], y: at[1] },
        );
        let origin = scale::zoomed_origin(point, frame, size(picture.room), next, picture.scale);
        assert_eq!(
            shown,
            [origin.x, origin.y, next.width, next.height],
            "{content:?} {past:?} {at:?} {by}"
        );
        inside += usize::from(frame.contains(point));
    }
    assert!((1_500..2_900).contains(&inside), "{inside}");
}
