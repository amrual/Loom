use super::{motion_tests::test_document, pointer_tests::{Host, Pointer, at}};
use loom_runtime::{
    access::{Allowed, Told, ToldRole},
    controls::{actions::Tap, batch::Input as Touch, wheel::Phase},
    host::Effect,
    layout::box_model::Size,
    model::{Frame, Trust},
    page::AccessAction,
};

const EDITABLE: [Allowed; 3] = [Allowed::ADJUST, Allowed::EDIT, Allowed::REVEAL];
const HIDDEN: Frame = Frame { x: 0., y: 0., width: 0., height: 0. };

fn rules(source: &str, trust: Trust) -> Pointer {
    Pointer::load(test_document(source), trust, 300., 200.)
}

fn framed(source: &str, trust: Trust) -> Pointer {
    Pointer::load(test_document(source), trust, 200., 100.)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

impl Pointer {
    fn spoken(&mut self, label: &str) -> Told {
        let Size { width, height } = self.surface.viewport;
        let rows = self.page.told(&Host, rect(0., 0., width, height), &mut Host).unwrap().unwrap();
        rows.into_iter().find(|row| row.label == label).unwrap_or_else(|| panic!("no {label}"))
    }

    fn perform(&mut self, label: &str, action: AccessAction) -> bool {
        let instance = self.spoken(label).instance;
        let shown = self.page.snapshot().unwrap();
        let row = shown.access.iter().position(|node| node.instance == instance).unwrap() as u32;
        let revision = shown.revision;
        self.page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
    }

    fn sent(&self) -> Vec<String> {
        let session = self.page.snapshot().unwrap().session;
        session.effects().iter().filter_map(|effect| match effect {
            Effect::Emit { name, .. } => Some(session.values().string(*name).unwrap().to_owned()),
            _ => None,
        }).collect()
    }
}

#[test]
fn a_trusted_press_action_is_offered_and_performed() {
    let source = r#"
        state taps = 0
        VStack { Rect().frame(width: 80, height: 40).accessibilityLabel("Action").onAccessibilityPress { taps += 1 } }
    "#;
    let mut page = rules(source, Trust::App);
    let action = page.spoken("Action");
    assert!(action.allowed.has(Allowed::PRESS));
    assert_eq!(action.role, ToldRole::Button);
    assert!(page.perform("Action", AccessAction::Press));
    assert_eq!(page.state(), ["1"]);
    let guarded = rules(source, Trust::User).spoken("Action");
    assert!(!guarded.allowed.has(Allowed::PRESS));
    assert_ne!(guarded.role, ToldRole::Button);
}

fn an_untrusted_press_runs_on_tap(source: &str) {
    let mut page = rules(source, Trust::User);
    assert!(page.spoken("Both").allowed.has(Allowed::PRESS));
    assert!(page.perform("Both", AccessAction::Press));
    assert_eq!(page.state()[..2], ["1", "0"]);
}

#[test]
fn an_untrusted_press_action_falls_back_to_on_tap() {
    let source = r#"
        state taps = 0
        state presses = 0
        VStack { Rect().frame(width: 80, height: 40).accessibilityLabel("Both").onTap { taps += 1 }.onAccessibilityPress { presses += 1 } }
    "#;
    let mut page = rules(source, Trust::App);
    assert!(page.spoken("Both").allowed.has(Allowed::PRESS));
    assert!(page.perform("Both", AccessAction::Press));
    assert_eq!(page.state(), ["0", "1"]);
    an_untrusted_press_runs_on_tap(source);
}

#[test]
fn an_interactive_slider_without_a_tap_offers_adjust_and_edit_but_not_press() {
    let mut page = rules(r#"
        state volume = 40
        state step = 1
        VStack(spacing: 0) {
            Slider(value: $volume, min: 0, max: 100, step: 10).frame(width: 200, height: 30).accessibilityLabel("Volume")
            StepSlider(value: step, steps: ["S", "M", "L"]).frame(width: 200, height: 30).onChange { step = newValue }.accessibilityLabel("Size")
            StepSlider(value: 1, steps: ["S", "M", "L"]).frame(width: 200, height: 30).accessibilityLabel("Fixed")
            Slider(value: $volume).frame(width: 200, height: 30).accessibilityLabel("Off").disabled(true)
        }
    "#, Trust::App);
    for name in ["Volume", "Size"] {
        let allowed = page.spoken(name).allowed;
        assert!(EDITABLE.iter().all(|&right| allowed.has(right)), "{name} {allowed:?}");
        assert!(!allowed.has(Allowed::PRESS), "{name} {allowed:?}");
    }
    for name in ["Fixed", "Off"] {
        assert_eq!(page.spoken(name).allowed, Allowed::REVEAL, "{name}");
    }
}

#[test]
fn an_adjustable_view_offers_adjust_only_when_it_is_enabled() {
    let mut page = rules(r#"
        state on = false
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 40).accessibilityLabel("Adjust").accessibilityAdjustable(increment: { on = true }, decrement: { on = false })
            Rect().frame(width: 40, height: 40).accessibilityLabel("Locked").accessibilityAdjustable(increment: { on = true }, decrement: { on = false }).disabled(true)
        }
    "#, Trust::App);
    let allowed = page.spoken("Adjust").allowed;
    assert!(allowed.has(Allowed::ADJUST) && !allowed.has(Allowed::PRESS));
    assert_eq!(page.spoken("Locked").allowed, Allowed::REVEAL);
}

#[test]
fn a_disabled_view_does_not_run_a_press_or_focus_a_field() {
    let source = r#"
        state taps = 0
        state presses = 0
        state query = ""
        VStack(spacing: 0) {
            Rect().frame(width: 80, height: 40).accessibilityLabel("Both").onTap { taps += 1 }.onAccessibilityPress { presses += 1 }.disabled(true)
            SearchField("Find", text: $query).frame(width: 120, height: 32).accessibilityLabel("Search").onTap { taps += 1 }.disabled(true)
        }
    "#;
    let mut page = rules(source, Trust::App);
    assert!(!page.spoken("Both").allowed.has(Allowed::PRESS));
    for name in ["Both", "Search"] {
        assert!(!page.perform(name, AccessAction::Press), "{name}");
        assert_eq!(page.state(), ["0", "0", ""], "{name}");
        assert!(page.page.snapshot().unwrap().layout.focused_field().is_none(), "{name}");
    }
    an_untrusted_press_runs_on_tap(source);
}

const LIST: &str = r#"
    VStack(spacing: 0) {
        Rect().frame(width: 200, height: 20)
        ScrollView {
            VStack(spacing: 0) {
                Button { Text("One") }.frame(width: 200, height: 30).onTap { emit("one") }.id("one")
                Button { Text("Two") }.frame(width: 200, height: 30).onTap { emit("two") }
                Button { Text("Three") }.frame(width: 200, height: 30).onTap { emit("three") }
                Rect().frame(width: 200, height: 300)
            }
        }.id("list").frame(width: 200, height: 40)
        Rect().frame(width: 200, height: 40)
    }
"#;

#[test]
fn a_scroll_view_cuts_its_rows_and_keeps_those_out_of_sight() {
    let mut page = framed(LIST, Trust::App);
    assert_eq!(page.spoken("One").frame, rect(0., 20., 200., 30.));
    assert_eq!(page.spoken("Two").frame, rect(0., 50., 200., 10.));
    assert_eq!(page.spoken("Three").frame, HIDDEN);
    let (phase, momentum) = (Phase::None, Phase::None);
    page.send(&[Touch::Wheel { point: at(100., 40.), dx: 0., dy: -20., phase, momentum, precise: true, modifiers: 0, inverted: false }]);
    page.surface.now += 1.;
    page.send(&[Touch::ReportSteps]);
    assert_eq!(page.spoken("One").frame, rect(0., 20., 200., 10.));
    assert_eq!(page.spoken("Two").frame, rect(0., 30., 200., 30.));
}

#[test]
fn a_row_out_of_sight_can_be_pressed_and_shown() {
    let mut page = framed(LIST, Trust::App);
    let allowed = page.spoken("Three").allowed;
    assert!(allowed.has(Allowed::PRESS) && allowed.has(Allowed::REVEAL));
    assert!(page.perform("Three", AccessAction::Press));
    assert_eq!(page.sent(), ["three"]);
    assert!(page.perform("Three", AccessAction::Reveal(None)));
    for _ in 0..4 {
        page.surface.now += 1.;
        page.send(&[Touch::ReportSteps]);
    }
    assert_eq!(page.spoken("Three").frame.height, 30.);
}

#[test]
fn a_clip_and_the_window_cut_a_view() {
    let mut page = framed(r#"
        ZStack(alignment: .topLeading) {
            HStack { Text("Wide").frame(width: 120, height: 20) }.frame(width: 50, height: 20, alignment: .leading).clip()
            Button { Text("Edge") }.frame(width: 60, height: 20).offset(x: 180, y: 50).onTap { emit("edge") }
            Button { Text("Gone") }.frame(width: 60, height: 20).offset(x: 220, y: 50).onTap { emit("gone") }
        }.frame(width: 200, height: 100, alignment: .topLeading)
    "#, Trust::App);
    assert_eq!(page.spoken("Wide").frame.width, 50.);
    assert_eq!(page.spoken("Edge").frame, rect(180., 50., 20., 20.));
    assert_eq!(page.spoken("Gone").frame, HIDDEN);
}

#[test]
fn only_an_app_document_gives_the_whole_frame() {
    let source = r#"
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 200, height: 80)
                Button { Text("Half") }.frame(width: 200, height: 40).onTap { emit("half") }.accessibilityUnclippedFrame()
                Button { Text("Gone") }.frame(width: 200, height: 40).onTap { emit("gone") }.accessibilityUnclippedFrame()
            }
        }
    "#;
    let mut app = framed(source, Trust::App);
    assert_eq!(app.spoken("Half").frame, rect(0., 80., 200., 40.));
    assert_eq!(app.spoken("Gone").frame, HIDDEN);
    assert_eq!(framed(source, Trust::Untrusted).spoken("Half").frame, rect(0., 80., 200., 20.));
}

#[test]
fn the_segments_of_an_app_document_keep_their_frames() {
    let source = r#"
        state tab = 0
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 150); Segments(titles: ["Day", "Night"], binding: $tab) } }
    "#;
    assert!(framed(source, Trust::App).spoken("Night").frame.y > 100.);
    assert_eq!(framed(source, Trust::Untrusted).spoken("Night").frame, HIDDEN);
}

#[test]
fn a_dimmed_control_takes_a_voice_press_as_it_takes_a_click() {
    let source = r##"
        state why = 0
        state on = false
        state kept = false
        state presses = 0
        state color = "#FF0000"
        VStack(spacing: 0) {
            Rect().frame(width: 80, height: 40).accessibilityLabel("Locked").onTap { why += 1 }.disabled(true)
            Toggle(isOn: $on).frame(width: 80, height: 40).accessibilityLabel("Proxy").onTap { why += 10 }.disabled(true)
            Toggle(isOn: $kept).frame(width: 80, height: 40).accessibilityLabel("Quiet").disabled(true)
            ColorPicker(color: $color).frame(width: 80, height: 40).accessibilityLabel("Color").disabled(true)
            Rect().frame(width: 80, height: 40).accessibilityLabel("Handled").onAccessibilityPress { presses += 1 }.disabled(true)
            Rect().frame(width: 80, height: 40).accessibilityLabel("Open").onTap { why += 100 }
        }
    "##;
    for trust in [Trust::App, Trust::User] {
        for (label, why) in [("Locked", "1"), ("Proxy", "10"), ("Quiet", "0"), ("Color", "0"), ("Handled", "0"), ("Open", "100")] {
            let mut clicked = Pointer::load(test_document(source), trust, 300., 400.);
            let Frame { x, y, width, height } = clicked.spoken(label).frame;
            clicked.click(at(x + width / 2., y + height / 2.));
            assert_eq!(clicked.state()[..4], [why, "false", "false", "0"], "click {label} {trust:?}");

            let mut spoken = Pointer::load(test_document(source), trust, 300., 400.);
            let offered = spoken.spoken(label).allowed.has(Allowed::PRESS);
            for _ in 0..2 {
                spoken.perform(label, AccessAction::Press);
            }
            let twice = (why.parse::<u32>().unwrap() * 2).to_string();
            let expected = if offered { twice.as_str() } else { "0" };
            assert_eq!(spoken.state()[..4], [expected, "false", "false", "0"], "press {label} {trust:?}");
            assert_eq!(offered, why != "0" || label == "Color", "offer {label} {trust:?}");
            assert!(spoken.menus.is_empty() && spoken.sent().is_empty(), "{label} {trust:?}");
        }
    }
}

#[test]
fn a_disabled_view_offered_a_press_takes_it() {
    let source = r#"
        state why = 0
        VStack(spacing: 0) {
            Rect().frame(width: 80, height: 40).accessibilityLabel("Locked").onTap { why += 1 }.disabled(true)
        }
    "#;
    let mut page = rules(source, Trust::App);
    assert!(page.spoken("Locked").allowed.has(Allowed::PRESS));
    assert!(page.perform("Locked", AccessAction::Press), "offered, then refused");
    assert_eq!(page.state(), ["1"]);
}
