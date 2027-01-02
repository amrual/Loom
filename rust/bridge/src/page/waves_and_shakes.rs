use super::{interaction, stage::{Reply, Stage, packet, within}};
use loom_runtime::{display::{CodeFieldSample, Step}, model::Frame, session::Input::{self, Bool, Double, Int, List, Null, Text}};

const INSIDE: [f64; 2] = [90., 50.];
const FACE: Frame = Frame { x: 60., y: 30., width: 100., height: 40. };
const RIPPLE: &str = r#".ripple(.accent).onTap { emit("tap") }"#;

#[derive(Debug, PartialEq)]
struct Wave {
    frame: Frame,
    radii: [f64; 4],
    opacity: f64,
}

impl Wave {
    fn radius(&self) -> f64 {
        self.frame.width / 2.
    }
}

impl Stage {
    fn waves(&self) -> Vec<Wave> {
        self.page(|live| {
            let snapshot = live.page.snapshot().unwrap();
            snapshot.display.drawing().unwrap().commands.iter().filter_map(|command| match command.step {
                Step::Fill { shell, color: [red, green, blue, opacity] } if [red, green, blue].map(|part| (part * 255.).round()) == [51., 102., 255.] => {
                    Some(Wave { frame: shell.frame, radii: shell.radii, opacity })
                }
                _ => None,
            }).collect()
        })
    }

    fn only_wave(&self) -> Wave {
        let mut waves = self.waves();
        assert_eq!(waves.len(), 1, "{waves:?}");
        waves.remove(0)
    }

    fn drawing(&self) -> String {
        self.page(|live| format!("{:?}", live.page.snapshot().unwrap().display.drawing().unwrap().commands))
    }

    fn hold(&mut self, time: f64, at: [f64; 2]) {
        self.time = time;
        self.press(at);
    }

    fn let_go(&mut self, time: f64, at: [f64; 2]) -> Vec<String> {
        self.time = time;
        self.release(at)
    }

    fn drag(&self, at: [f64; 2]) {
        self.touch(6, at, &[Double(4.)]);
    }

    fn row(&self, element: u32) -> Option<String> {
        self.page(|live| {
            let s = live.page.snapshot().unwrap();
            let mut rows = (0..s.session.instances().len()).filter_map(|at| s.layout.element(at));
            rows.find(|&row| row == element).map(|row| s.layout.id(s.session, row))
        })
    }

    fn typed(&self, event: &[Input<'_>]) -> u8 {
        self.events([0., 0.], &[event]).0
    }

    fn shake(&self, name: &str, whole: bool) {
        self.page(|live| interaction::point_out(live, &[List(&[Int(1), Text(name), Bool(whole)])]).unwrap());
    }

    fn shifts(&self) -> Vec<(String, f64)> {
        self.page(|live| {
            let s = live.page.snapshot().unwrap();
            let elements = (0..s.session.instances().len()).filter_map(|at| s.layout.element(at));
            elements.filter_map(|element| Some((s.layout.id(s.session, element), s.layout.shake_offset(element)?))).collect()
        })
    }

    pub(super) fn code(&self) -> CodeFieldSample {
        let at = self.instance("code");
        self.page(|live| live.page.snapshot().unwrap().display.drawing().unwrap().code_field(at).unwrap().clone())
    }

    fn cell(&self, cell: usize) -> Vec<(u8, loom_motion::CodeDigitPose)> {
        self.code().digits.iter().filter(|digit| digit.cell == cell).map(|digit| (digit.digit, digit.pose)).collect()
    }

    fn caret(&self) -> usize {
        let packet = packet(b"LPI1", &[List(&self.surface()), List(&[]), List(&[Double(0.), Double(0.), Int(0)]), List(&[List(&[Int(17)])])]);
        let answer = interaction::dispatch(self.id, Some(&packet));
        assert_eq!(answer.state, crate::DONE);
        let data = crate::find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        Reply(&data[data.len() - 4..]).count()
    }
}

fn sized(source: &str, size: [f64; 2]) -> Stage {
    let mut stage = Stage::open(source);
    stage.size = size;
    stage.wear(&[("accent", [0.2, 0.4, 1., 1.])]);
    stage.draw(0., &[]);
    stage
}

fn request_focus_pulse(stage: &Stage, start: f64) {
    stage.page(|live| interaction::point_out(live, &[List(&[Int(0), Text("row"), Double(start)])]).unwrap());
}

fn center_alpha(stage: &Stage) -> f64 {
    use loom_render::{list::Surface, scene_drawing::SceneDrawing, software};
    stage.page(|live| {
        let snapshot = live.page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let frame = Frame { width: 40., height: 40., ..Frame::default() };
        let drawing = SceneDrawing::new(scene, frame, &(), snapshot.display).unwrap();
        let surface = Surface { width: 40., height: 40., scale: 1., effects: true };
        let image = software::paint(surface, drawing.list(), &drawing.content).unwrap();
        f64::from(image.bgra()[(20 * 40 + 20) * 4 + 3]) / 255.
    })
}

#[test]
fn a_focus_pulse_draws_the_spring_and_stops_waking() {
    let mut stage = sized(r##"Rect().fill("#000000").frame(width: 40, height: 40).opacity(0).id("row")"##, [40., 40.]);
    request_focus_pulse(&stage, 2.);
    for (elapsed, share) in [(-1., 0.), (0., 0.), (0.05, 0.23223), (0.1, 0.54478), (0.25, 0.94203), (0.5, 1.),
                             (0.75, 0.94203), (0.9, 0.54478), (0.95, 0.23223), (1., 0.), (5., 0.)] {
        let wake = stage.draw(2. + elapsed, &[]);
        within(center_alpha(&stage), 0.5 * share, 0.005);
        if elapsed == 0.25 {
            within(wake.unwrap(), 1. / 60., 0.0001);
        }
        if elapsed >= 1. {
            assert_eq!(wake, None);
        }
    }
}

#[test]
fn a_restarted_focus_pulse_begins_at_the_displayed_opacity() {
    let mut stage = sized(r##"Rect().fill("#000000").frame(width: 40, height: 40).id("row")"##, [40., 40.]);
    assert_eq!(center_alpha(&stage), 1.);
    request_focus_pulse(&stage, 1.);
    stage.draw(1.25, &[]);
    let shown = center_alpha(&stage);
    within(shown, 0.53, 0.03);
    request_focus_pulse(&stage, 1.25);
    stage.draw(1.25, &[]);
    assert_eq!(center_alpha(&stage), shown);
}

#[test]
fn a_focus_pulse_asked_for_a_row_that_just_came_plays_on_it() {
    let mut stage = sized(r##"
state shown = false
VStack {
    if shown { Rect().fill("#000000").frame(width: 40, height: 40).opacity(0).id("row") }
}
"##, [40., 40.]);
    request_focus_pulse(&stage, 1.);
    stage.draw(1.05, &[]);
    stage.set("shown", Bool(true));
    stage.draw(1.25, &[]);
    assert_eq!(center_alpha(&stage), 0.);
    stage.set("shown", Bool(false));
    stage.draw(2., &[]);
    stage.set("shown", Bool(true));
    request_focus_pulse(&stage, 3.);
    stage.draw(3.25, &[]);
    within(center_alpha(&stage), 0.5 * 0.94203, 0.005);
}

#[test]
fn removing_a_row_with_a_focus_pulse_stops_its_wake_and_pixels() {
    let mut stage = sized(r##"
state shown = true
VStack {
    if shown { Rect().fill("#000000").frame(width: 40, height: 40).opacity(0).id("row") }
}
"##, [40., 40.]);
    request_focus_pulse(&stage, 1. - 0.25);
    assert!(stage.draw(1., &[]).is_some());
    assert!(center_alpha(&stage) > 0.);
    assert_eq!(stage.draw(1.1, &[("shown", Bool(false))]), None);
    assert_eq!(center_alpha(&stage), 0.);
    assert_eq!(stage.draw(2.1, &[]), None);
}

fn face(modifiers: &str) -> Stage {
    sized(&format!(r#"
        state off = false
        ZStack(alignment: .topLeading) {{
            ZStack {{ Image("face").frame(width: 100, height: 40) }}.frame(width: 100, height: 40).background(.background).cornerRadius(12)
                .margin(leading: 60, top: 30){modifiers}
        }}
    "#), [200., 100.])
}

fn reach() -> f64 {
    70f64.hypot(20.)
}

#[test]
fn a_press_grows_a_circle_to_the_farthest_corner() {
    let mut stage = face(RIPPLE);
    stage.hold(0., INSIDE);
    assert!(stage.draw(0., &[]).is_some());
    assert_eq!(stage.waves(), []);
    for (time, part) in [(0.065, 0.4010968955188086), (0.325, 0.9613825478043176)] {
        assert!(stage.draw(time, &[]).is_some());
        let wave = stage.only_wave();
        within(wave.frame.x + wave.radius(), INSIDE[0], 1e-9);
        within(wave.frame.y + wave.radius(), INSIDE[1], 1e-9);
        within(wave.radius() / reach(), part, 1e-4);
        assert_eq!((wave.frame.height, wave.radii, wave.opacity), (wave.frame.width, [wave.radius(); 4], 1.));
    }
    assert!(stage.draw(0.6, &[]).is_some());
    for time in [0.65, 5.] {
        assert_eq!(stage.draw(time, &[]), None);
        assert_eq!(stage.only_wave(), Wave { frame: FACE, radii: [12.; 4], opacity: 1. });
    }
}

#[test]
fn a_press_starts_the_ripple_in_the_padded_views_own_frame() {
    let mut stage = sized(r#"
ZStack(alignment: .topLeading) {
    Rect().frame(width: 260, height: 400).onTap { emit("back") }
    Image("").frame(width: 80, height: 40).padding(leading: 40).ripple(.accent).onTap {}
}
"#, [260., 400.]);
    stage.hold(0., [70., 10.]);
    stage.draw(0.065, &[]);
    let wave = stage.only_wave();
    within(wave.frame.x + wave.radius() - 40., 30., 0.001);
    within(wave.frame.y + wave.radius(), 10., 0.001);
    within(wave.radius() / 0.4010968955188086, 30_f64.hypot(30.), 0.001);
}

#[test]
fn a_held_or_fading_ripple_follows_the_palette() {
    for released in [false, true] {
        let mut stage = face(RIPPLE);
        stage.wear(&[
            ("accent", [1., 0., 0., 1.]),
            ("background", [1., 0., 0., 1.]),
        ]);
        stage.draw(0., &[]);
        stage.hold(1., INSIDE);
        stage.draw(1.225, &[]);
        if released {
            assert_eq!(stage.let_go(1.225, INSIDE), ["tap"]);
        }
        stage.wear(&[("accent", [0.2, 0.4, 1., 1.])]);
        stage.draw(1.325, &[]);
        let wave = stage.only_wave();
        within(wave.opacity, if released { 0.5 } else { 1. }, 0.001);
        within(wave.radius() / reach(), 0.9613825478043176, 1e-4);
    }
}

#[test]
fn a_release_fades_while_the_circle_grows() {
    let mut stage = face(RIPPLE);
    stage.hold(0., INSIDE);
    stage.draw(0.1, &[]);
    let held = stage.only_wave();
    assert_eq!(held.opacity, 1.);
    assert_eq!(stage.let_go(0.1, INSIDE), ["tap"]);
    stage.draw(0.2, &[]);
    let wave = stage.only_wave();
    within(wave.opacity, 0.5, 0.001);
    assert!(wave.radius() > held.radius());
    stage.hold(0.2, INSIDE);
    stage.draw(0.25, &[]);
    let [old, new] = &stage.waves()[..] else { panic!("two waves") };
    within(old.opacity, 0.25, 0.001);
    assert_eq!(new.opacity, 1.);
    within(new.radius() / reach(), 0.3191825506050738, 1e-4);
    stage.draw(0.31, &[]);
    let last = stage.only_wave();
    assert_eq!(last.opacity, 1.);
    assert!(last.radius() > new.radius());
}

#[test]
fn leaving_the_view_or_losing_the_press_ends_the_wave() {
    let ends: [(&str, fn(&Stage), f64); 6] = [
        ("held", |_| {}, 1.),
        ("dragged out", |stage| stage.drag([5., 5.]), 0.5),
        ("no button", |stage| { stage.hover(INSIDE); }, 0.5),
        ("pointer left", |stage| { stage.events(INSIDE, &[&[Int(2)], &[Int(2), Null]]); }, 0.5),
        ("cancelled", |stage| { stage.events(INSIDE, &[&[Int(7), Bool(true)]]); }, 0.5),
        ("disabled", |stage| stage.set("off", Bool(true)), 0.5),
    ];
    for (name, end, opacity) in ends {
        let mut stage = face(r#".ripple(.accent).disabled(off).onTap { }"#);
        stage.hold(0., INSIDE);
        stage.drag([91., 50.]);
        end(&stage);
        stage.draw(0., &[]);
        stage.drag(INSIDE);
        stage.draw(0.1, &[]);
        within(stage.only_wave().opacity, opacity, 0.001);
        stage.draw(0.3, &[]);
        assert_eq!(stage.waves().len(), usize::from(name == "held"), "{name}");
    }
}

#[test]
fn a_reused_row_does_not_inherit_a_fading_wave() {
    let mut stage = sized(r#"
        ScrollView {
            List(spacing: 0) {
                for i in range(200) key i {
                    Rect().frame(width: 200, height: 40).ripple(.accent).onTap { emit("row", i) }.id("row-\(i)")
                }
            }
        }.grow().id("list")
    "#, [200., 100.]);
    let element = stage.element("row-1");
    stage.hold(0., INSIDE);
    assert_eq!(stage.let_go(0., INSIDE), ["row 1"]);
    stage.draw(0.02, &[]);
    assert_eq!(stage.waves().len(), 1);
    for (time, distance, offset) in [(0.04, -4000., 4000.), (0.05, 2000., 2000.)] {
        stage.wheel(INSIDE, 0., distance);
        stage.draw(time, &[]);
        assert_eq!((stage.offset("list"), stage.waves()), (offset, vec![]));
    }
    assert!(stage.row(element).is_some_and(|row| row != "row-1"));
}

#[test]
fn cancelling_a_toggle_drag_ends_the_wave_of_its_row() {
    for (cancels, opacity) in [(false, 1.), (true, 0.5)] {
        let mut stage = sized(r#"
            state on = false
            HStack { Spacer(); Toggle(value: on).frame(width: 44, height: 24) }.frame(width: 200, height: 100)
                .ripple(.accent).onTap { on = !on }.onDrag { }
        "#, [200., 100.]);
        stage.hold(0., [166., 50.]);
        if cancels {
            stage.events([166., 50.], &[&[Int(7)]]);
        }
        stage.draw(0.1, &[]);
        within(stage.only_wave().opacity, opacity, 0.001);
        stage.draw(0.21, &[]);
        assert_eq!(stage.waves().is_empty(), cancels);
    }
}

#[test]
fn a_view_with_a_ripple_does_not_dim() {
    for (modifiers, alpha) in [("", 0.6), (".ripple(.accent)", 1.), (r##".ripple("#00000000")"##, 1.)] {
        let mut stage = face(&format!("{modifiers}.onTap {{ }}"));
        stage.hold(0., INSIDE);
        stage.draw(0., &[]);
        stage.draw(0.1, &[]);
        let art = stage.art();
        assert_eq!((art.len(), art[0].alpha), (1, alpha), "{modifiers}");
    }
}

#[test]
fn other_views_do_not_ripple() {
    for (modifiers, waves) in [(".ripple(.accent)", 1), ("", 0), (".ripple(.accent).disabled()", 0), (".ripple(.accent).busy(true)", 0)] {
        let mut stage = face(&format!("{modifiers}.onTap {{ }}"));
        stage.hold(0., INSIDE);
        stage.draw(0.1, &[]);
        assert_eq!(stage.waves().len(), waves, "{modifiers}");
    }
    for control in ["Toggle(isOn: $on)", "Slider(value: $level)"] {
        let [plain, rippled] = ["", ".ripple(.accent)"].map(|ripple| {
            let mut stage = sized(&format!(r#"
                state on = false
                state level = 0.5
                ZStack(alignment: .topLeading) {{ {control}{ripple}.frame(width: 100, height: 40).margin(leading: 60, top: 30) }}
            "#), [200., 100.]);
            let values = |stage: &Stage| [stage.value("on"), stage.value("level")];
            let before = values(&stage);
            stage.hold(0., INSIDE);
            stage.draw(0.1, &[]);
            let drawing = stage.drawing();
            stage.let_go(0.1, INSIDE);
            assert_ne!(values(&stage), before, "{control}");
            drawing
        });
        assert_eq!(rippled, plain, "{control}");
    }
}

#[test]
fn frames_are_asked_only_while_the_circle_moves() {
    for (color, moves) in [(".accent", true), (r##""#00000000""##, false)] {
        let mut stage = face(&format!(r#".ripple({color}).onTap {{ emit("tap") }}"#));
        assert_eq!(stage.draw(0., &[]), None, "{color}");
        stage.hold(0., INSIDE);
        assert_eq!(stage.draw(0.1, &[]).is_some(), moves, "{color}");
        assert_eq!(stage.waves().len(), usize::from(moves), "{color}");
        assert_eq!(stage.draw(0.7, &[]), None, "{color}");
        assert_eq!(stage.let_go(0.7, INSIDE), ["tap"], "{color}");
        assert_eq!(stage.draw(0.8, &[]).is_some(), moves, "{color}");
        assert_eq!(stage.draw(0.95, &[]), None, "{color}");
        assert_eq!(stage.waves(), [], "{color}");
    }
}

#[test]
fn a_ripple_is_drawn_and_goes_away() {
    let shot = |ripple: &str, presses: bool, releases: bool| {
        let mut stage = face(&format!("{ripple}.onTap {{ }}"));
        if presses {
            stage.press(INSIDE);
        }
        if releases {
            stage.release(INSIDE);
        }
        stage.draw(1., &[]);
        stage.drawing()
    };
    let rest = shot(".ripple(.accent)", false, false);
    assert_ne!(shot(".ripple(.accent)", true, false), rest);
    assert_eq!(shot(r##".ripple("#00000000")"##, true, false), rest);
    assert_eq!(shot(".ripple(.accent)", true, true), rest);
}

#[test]
fn a_shake_moves_its_view_and_ends() {
    let mut stage = sized(r#"Rect().fill(.accent).frame(width: 40, height: 40).id("box")"#, [400., 200.]);
    stage.time = 1.;
    stage.shake("box", false);
    assert!(stage.draw(1., &[]).is_some());
    assert_eq!(stage.shifts(), [("box".to_owned(), -3.)]);
    stage.draw(1.04, &[]);
    within(stage.shifts()[0].1, 3., 0.1);
    assert_eq!(stage.draw(1.4, &[]), None);
    assert_eq!(stage.shifts(), []);
}

#[test]
fn a_shake_finds_a_wrapped_and_a_secret_field() {
    let mut stage = sized(r#"
        VStack(spacing: 0) {
            HStack { TextField("Name").id("inner") }.id("row")
            TextField("Password").secretField("auth.password").id("secret")
        }
    "#, [400., 200.]);
    for (time, name, shaken) in [(1., "row", "inner"), (2., "auth.password", "secret")] {
        stage.time = time;
        stage.shake(name, false);
        stage.draw(time, &[]);
        assert_eq!(stage.shifts(), [(shaken.to_owned(), -3.)]);
    }
}

#[test]
fn a_whole_shake_moves_the_container_and_not_its_field() {
    let mut stage = sized(r#"
        state code = "12"
        VStack(spacing: 0) {
            HStack { TextField("Password").secretField("card").id("field") }.id("card")
            CodeField(count: 4, code: $code).id("code")
            KeyEntry(text: "", selection: [0, 0]).id("shortcut")
        }
    "#, [400., 200.]);
    for (time, name, shaken) in [(1., "card", true), (2., "code", true), (3., "shortcut", true), (5., "missing", false)] {
        stage.time = time;
        stage.shake(name, true);
        stage.draw(time, &[]);
        let wanted = shaken.then(|| (name.to_owned(), -3.));
        assert_eq!(stage.shifts(), wanted.as_slice(), "{name}");
        assert_eq!(stage.code().shifts, [], "{name}");
        assert_eq!(stage.draw(time + 0.4, &[]), None);
        assert_eq!(stage.shifts(), []);
    }
}

#[test]
fn a_shake_of_an_unfinished_code_takes_its_first_empty_cell() {
    let mut stage = sized(r#"state code = "12" VStack { CodeField(count: 4, code: $code).id("code") }"#, [400., 200.]);
    stage.time = 1.;
    stage.typed(&[Int(16), Text("code"), Int(2)]);
    stage.draw(1., &[]);
    let focused = stage.page(|live| live.page.focused_identity().unwrap().0);
    assert_eq!((focused, stage.caret()), (stage.identity("code"), 2));
    assert_eq!((stage.code().outlined, stage.code().shifts), (Some(2), vec![(2, -3.)]));
    assert_eq!(stage.shifts(), []);
}

#[test]
fn a_wrong_key_and_return_shake_a_cell_of_the_code() {
    let mut stage = sized(r#"state code = "12" VStack { CodeField(count: 4, code: $code).id("code").onTap { code = "" } }"#, [400., 200.]);
    let (handled, refused) = (1, 64);
    assert_eq!(stage.typed(&[Int(16), Text("code"), Int(0)]), handled);
    stage.typed(&[Int(11), Text("left"), Null, Int(0)]);
    let cell = stage.caret();
    assert_ne!(cell, 2);
    assert_eq!(stage.typed(&[Int(12), Text("x")]) & refused, refused);
    stage.draw(0., &[]);
    assert_eq!(stage.code().shifts, [(cell, -3.)]);
    assert_eq!(stage.typed(&[Int(11), Text("enter"), Null, Int(0)]) & refused, 0);
    stage.draw(0., &[]);
    assert!(stage.code().shifts.contains(&(2, -3.)));
    assert_eq!((stage.caret(), stage.value("code")), (2, "12".to_owned()));
}

#[test]
fn digits_of_a_code_pop_in_and_fade_out() {
    let mut stage = sized(r#"state code = "12" VStack { CodeField(count: 4, code: $code).id("code") }"#, [400., 200.]);
    let [(1, pose)] = stage.cell(0)[..] else { panic!("{:?}", stage.code()) };
    assert_eq!((pose.opacity, stage.wake()), (1., None));
    assert!(stage.draw(1., &[("code", Text("132"))]).is_some());
    stage.draw(1.1, &[]);
    assert!(matches!(stage.cell(0)[..], [(1, _)]));
    let [(2, old), (3, new)] = stage.cell(1)[..] else { panic!("{:?}", stage.code()) };
    within(old.opacity + new.opacity, 1., 0.001);
    assert!(new.rise > 0. && old.scale < 1.);
    assert_eq!(stage.draw(1.3, &[]), None);
    assert!(matches!(stage.cell(1)[..], [(3, _)]));
    stage.draw(2., &[("code", Text(""))]);
    stage.draw(2.1, &[]);
    assert!(matches!(stage.cell(2)[..], [(2, _)]));
    stage.draw(2.3, &[]);
    assert!(stage.code().digits.is_empty());
}

#[test]
fn a_shake_skips_hidden_fields_and_hidden_secret_subtrees() {
    let mut stage = sized(r#"
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                TextField("Hidden").id("hidden-field").hidden(true)
                TextField("Visible").id("visible-field")
            }.id("row")
            VStack(spacing: 0) {
                HStack { TextField("HiddenOnly").id("hidden-only") }.hidden(true)
                CodeField(count: 4).secretField("fallback").id("secret-code")
            }.id("fallback")
            VStack(spacing: 0) {
                TextField("HiddenSecret").secretField("hidden.secret").id("hidden-secret")
            }.hidden(true)
            VStack(spacing: 0) {
                TextField("InsideHidden").id("inside-hidden")
            }.id("hidden-box").hidden(true)
        }
    "#, [400., 200.]);
    for (time, name, expected) in [
        (1., "row", Some("visible-field")),
        (2., "fallback", Some("secret-code")),
        (3., "hidden.secret", None),
        (4., "hidden-box", Some("hidden-box")),
    ] {
        stage.time = time;
        stage.shake(name, false);
        stage.draw(time, &[]);
        let wanted = expected.map(|id| (id.to_owned(), -3.));
        assert_eq!(stage.shifts(), wanted.as_slice(), "{name}");
        stage.draw(time + 0.4, &[]);
        assert_eq!(stage.shifts(), [], "{name}");
    }
}

#[test]
fn a_shake_and_input_lookup_pick_only_the_chosen_fits_alternative() {
    let mut stage = sized(r#"
        ViewThatFits {
            VStack(spacing: 0) {
                TextField("Wide").id("wide").frame(width: 500, height: 30)
            }.frame(minWidth: 500)
            VStack(spacing: 0) {
                TextField("Narrow").id("narrow").frame(width: 200, height: 30)
            }
        }.id("fits")
    "#, [300., 200.]);
    let focused = |stage: &Stage| stage.page(|live| live.page.focused_identity().map(|id| id.0));
    for (time, width, expected) in [(1., 300., "narrow"), (2., 600., "wide")] {
        stage.size = [width, 200.];
        stage.draw(time, &[]);
        stage.time = time;
        stage.shake("fits", false);
        stage.draw(time, &[]);
        assert_eq!(stage.shifts(), [(expected.to_owned(), -3.)], "{width}");
        assert_eq!(stage.typed(&[Int(16), Text("fits"), Int(0)]) & 1, 1, "{width}");
        assert_eq!(focused(&stage), Some(stage.identity(expected)), "{width}");
        assert_eq!(stage.typed(&[Int(16), Text(""), Int(0)]) & 1, 1, "{width}");
        assert_eq!(focused(&stage), Some(stage.identity(expected)), "{width}");
        stage.draw(time + 0.4, &[]);
    }
}

#[test]
fn a_shake_and_input_lookup_pick_only_the_selected_pager_page() {
    let mut stage = sized(r#"
        state page = 1
        VStack(spacing: 0) {
            HStack {
                TimePicker(time: ["hours": 1, "minutes": 2]).id("time").frame(width: 80, height: 30)
                Pager(selection: $page) {
                    VStack(spacing: 0) {
                        TextField("Off").id("off").frame(width: 200, height: 30)
                    }
                    VStack(spacing: 0) {
                        TextField("On").id("on").frame(width: 200, height: 30)
                    }
                }.frame(width: 200, height: 40).id("pager")
            }.id("row")
            Pager(selection: 1) {
                HStack {
                    TextField("Unused").id("unused")
                    CodeField(count: 4).secretField("shared").id("inactive-shared")
                }
                Rect().frame(width: 40, height: 20)
            }.frame(width: 200, height: 40).id("shared")
            TextField("Outer").secretField("shared").id("outer-shared")
            Pager(selection: $page) {
                for i in range(2) {
                    VStack(spacing: 0) {
                        TextField("Secret").secretField("pager.secret").id("secret-\(i)").frame(width: 200, height: 30)
                    }
                }
            }.frame(width: 200, height: 40).id("secret-pager")
        }
    "#, [400., 300.]);
    let focused = |stage: &Stage| stage.page(|live| live.page.focused_identity().map(|id| id.0));
    let write_secret = |stage: &Stage, value: &str| {
        stage.page(|live| live.page.write_secret_text("pager.secret", value).unwrap())
    };
    let read_secret = |stage: &Stage| stage.page(|live| live.page.secret_text("pager.secret"));

    stage.time = 1.;
    stage.shake("pager", false);
    stage.draw(1., &[]);
    assert_eq!(stage.shifts(), [("on".to_owned(), -3.)]);
    stage.draw(1.4, &[]);

    stage.time = 2.;
    stage.shake("shared", false);
    stage.draw(2., &[]);
    assert_eq!(stage.shifts(), [("shared".to_owned(), -3.)]);
    stage.draw(2.4, &[]);

    stage.time = 3.;
    stage.shake("pager.secret", false);
    stage.draw(3., &[]);
    assert_eq!(stage.shifts(), [("secret-1".to_owned(), -3.)]);
    stage.draw(3.4, &[]);

    assert_eq!(stage.typed(&[Int(16), Text("row"), Int(0)]) & 1, 1);
    assert_eq!(focused(&stage), Some(stage.identity("on")));
    assert_eq!(stage.typed(&[Int(16), Text("pager"), Int(0)]) & 1, 1);
    assert_eq!(focused(&stage), Some(stage.identity("on")));
    assert_eq!(stage.typed(&[Int(16), Text("time"), Int(0)]) & 1, 1);
    assert_eq!(focused(&stage), Some(stage.identity("time")));

    assert!(write_secret(&stage, "page-one"));
    assert_eq!(read_secret(&stage).as_deref(), Some("page-one"));

    stage.set("page", Int(0));
    stage.draw(4., &[]);
    assert_eq!(read_secret(&stage).as_deref(), Some(""));
    stage.time = 4.;
    stage.shake("pager", false);
    stage.draw(4., &[]);
    assert_eq!(stage.shifts(), [("off".to_owned(), -3.)]);
    stage.draw(4.4, &[]);

    stage.time = 5.;
    stage.shake("pager.secret", false);
    stage.draw(5., &[]);
    assert_eq!(stage.shifts(), [("secret-0".to_owned(), -3.)]);
    stage.draw(5.4, &[]);

    assert_eq!(stage.typed(&[Int(16), Text("row"), Int(0)]) & 1, 1);
    assert_eq!(focused(&stage), Some(stage.identity("off")));
}

#[test]
fn first_input_lookup_skips_disabled_hidden_and_inactive_pager_fields() {
    let stage = sized(r#"
        VStack(spacing: 0) {
            TextField("Disabled").id("disabled").disabled(true).frame(width: 200, height: 30)
            TextField("Hidden").id("hidden").hidden(true).frame(width: 200, height: 30)
            Pager(selection: 1) {
                TextField("Off").id("off").frame(width: 200, height: 30)
                HStack {
                    TextField("Chosen").id("chosen").frame(width: 100, height: 30)
                    TextField("Next").id("next").frame(width: 100, height: 30)
                }
            }.frame(width: 200, height: 40)
            TextField("Last").id("last").frame(width: 200, height: 30)
        }
    "#, [300., 200.]);
    assert_eq!(stage.typed(&[Int(16), Text(""), Int(0)]) & 1, 1);
    let current = stage.page(|live| live.page.focused_identity().map(|id| id.0));
    assert_eq!(current, Some(stage.identity("chosen")));
}

#[test]
fn a_disabled_row_and_a_hover_color_alone_never_start_a_wave() {
    for modifiers in [".hoverColor(.highlight)", ".ripple(.accent).disabled(true)", ".ripple(.accent)"] {
        let mut row = sized(&format!(r#"VStack(spacing: 0) {{
            HStack {{ Text("Notifications") }}.padding(h: 20).frame(height: 40).fillWidth().cornerRadius(6){modifiers}
                .onTap {{ emit("open") }}.id("row")
        }}"#), [200., 40.]);
        row.hold(0., [30., 20.]);
        row.draw(0.1, &[]);
        assert_eq!(row.waves().len(), usize::from(modifiers == ".ripple(.accent)"), "{modifiers}");
        row.let_go(0.1, [30., 20.]);
    }
}

#[test]
fn a_held_wave_never_moves_to_another_row_during_twelve_wheel_events() {
    let mut stage = sized(r#"
        state items = map(range(0, 400), i => ["id": i])
        ScrollView {
            List(spacing: 0) {
                for it in items key it.id {
                    HStack { Text("Row") }.fillWidth().frame(height: 40).background(.accent).ripple(.accent)
                        .onTap { emit("open") }.id("row-\(it.id)")
                }
            }
        }.frame(width: 200, height: 200).id("list")
    "#, [200., 200.]);
    let point = [150., 60.];
    stage.hold(0., point);
    stage.draw(0.02, &[]);
    let owners = |page: &Stage| page.page(|live| {
        let snapshot = live.page.snapshot().unwrap();
        snapshot.display.drawing().unwrap().commands.iter().filter_map(|command| match command.step {
            Step::Fill { shell, .. } if shell.frame.width == shell.frame.height && shell.radii[0] > 0. => {
                Some(snapshot.layout.id(snapshot.session, command.element))
            }
            _ => None,
        }).collect::<Vec<_>>()
    });
    assert_eq!(owners(&stage), ["row-1"]);
    for step in 0..12 {
        let phase = if step == 0 { 1 } else { 2 };
        stage.touch(3, point, &[Double(0.), Double(-160.), Int(phase), Int(0), Bool(true), Int(0), Bool(true)]);
        stage.draw(0.03 + step as f64 / 120., &[]);
        let top = (stage.offset("list") / 40.).floor() as usize;
        assert!(top > 1);
        stage.instance(&format!("row-{top}"));
        for id in owners(&stage) {
            assert_eq!(id, "row-1", "{step}");
        }
    }
    assert!(stage.let_go(0.15, point).is_empty());
    stage.draw(0.36, &[]);
    assert!(owners(&stage).is_empty());
}
