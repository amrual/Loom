use crate::{
    desktop_input::{Host, Screen, compiled},
    picture::Picture,
    pointer::surface,
};
use loom_runtime::{
    access::{AccessHost, Allowed, Told, ToldRole},
    controls::{
        Point,
        pickers::{TimeLayout, TimeValue},
    },
    environment::{Environment, Translations},
    identity::InstanceId,
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}, tree::Kind},
    model::{Frame, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input},
};
use std::sync::Arc;

const NINE: &str = r#"["hours": 9, "minutes": 5]"#;
const NINE_AND_SECONDS: &str = r#"["hours": 9, "minutes": 5, "seconds": 7]"#;
const REPORT: &str = r#"emit("time", newValue.hours, newValue.minutes, newValue.seconds)"#;

fn page(time: &str, modifiers: &str, keeps: bool) -> String {
    let keep = if keeps { "; time = newValue" } else { "" };
    format!(
        r#"
        state time = {time}
        state on = false
        VStack(spacing: 0, alignment: .leading) {{
            TimePicker(time: time).frame(width: 120, height: 30){modifiers}.onChange {{ {REPORT}{keep} }}
            TextField("Name").frame(width: 120, height: 30).id("name")
        }}"#
    )
}

fn open_with(time: &str, modifiers: &str) -> Screen {
    show(&page(time, modifiers, true))
}

fn open(time: &str) -> Screen {
    open_with(time, "")
}

fn show(source: &str) -> Screen {
    Screen::open(source, surface(200., 60.))
}

impl Screen {
    fn times(&mut self) -> Vec<String> {
        let time = |event: &String| event.strip_prefix("time ").unwrap().trim_end().replace(' ', ":");
        self.take().iter().map(time).collect()
    }

    fn fields(&mut self) -> Vec<Told> {
        self.time_rows().into_iter().skip(1).collect()
    }

    fn time_rows(&mut self) -> Vec<Told> {
        let session = self.page.session();
        let pickers = session.instances().iter().map(|node| node.kind == Kind::TimePicker as u8).collect::<Vec<_>>();
        self.spoken_rows().into_iter().filter(|row| pickers[row.instance as usize]).collect()
    }

    fn tap_field(&mut self, field: usize) {
        let frame = self.fields()[field].frame;
        self.tap(frame.x + frame.width / 2., frame.y + frame.height / 2.);
    }

    pub fn turn_on(&mut self, on: bool) {
        self.set("on", Input::Bool(on));
        self.frame();
    }

    fn name(&mut self) -> String {
        self.spoken_rows().into_iter().find(|row| row.label == "Name").unwrap().value
    }

    fn picker(&self) -> InstanceId {
        let mut instances = self.page.session().instances().iter();
        instances.find(|node| node.kind == Kind::TimePicker as u8).unwrap().identity
    }

    fn change(&mut self, action: AccessAction) -> bool {
        let done = self.act_on(self.picker(), action);
        self.frame();
        done
    }

    fn shown_time(&mut self, time: TimeValue) {
        let slot = self.slot("time");
        let Self { page, surface, .. } = self;
        time.with_record(|time| page.step(&[Event::Set(slot, time)], &[], *surface, &mut Host).map(|_| ())).unwrap();
        self.frame();
    }
}

fn laid_out(time: TimeValue) -> TimeLayout {
    let line = |text: &str| Host.line_size(text, TimeLayout::FONT_SIZE, TimeLayout::FONT_WEIGHT, None).ok_or(());
    TimeLayout::measured(time, Point { x: 120., y: 30. }, line).unwrap()
}

fn shot(body: &str) -> Picture {
    let source = format!("ZStack {{ {body} }}.frame(width: 100, height: 40)");
    Screen::open(&source, surface(100., 40.)).picture()
}

#[test]
fn a_clipped_picker_is_drawn_only_in_its_frame() {
    let picker = r#"TimePicker(time: ["hours": 12, "minutes": 34]).frame(width: 30, height: 30)"#;
    let cover = r#"Rect().background("red").frame(width: 30, height: 30)"#;
    let covered = shot(cover);
    assert_ne!(shot(&format!("{picker} {cover}")), covered);
    assert_eq!(shot(&format!("{picker}.clip() {cover}")), covered);
    let at = |minutes| shot(&format!(r#"TimePicker(time: ["hours": 12, "minutes": {minutes}]).frame(width: 90, height: 30)"#));
    assert_ne!(at(34), at(35));
}

#[test]
fn fields_and_colons_keep_their_distances() {
    let layout = |time: TimeValue, source: &str| {
        let layout = laid_out(time);
        let shown: Vec<_> = open(source).fields().into_iter().map(|field| field.frame).collect();
        assert_eq!(shown, layout.fields);
        layout
    };
    let end = |frame: Frame| frame.x + frame.width;

    let short = layout(TimeValue { hours: 9, minutes: 5, seconds: None }, NINE);
    let [hours, minutes] = short.fields[..] else { panic!() };
    assert_eq!(end(minutes), 90.);
    assert_eq!(minutes.y, ((30. - minutes.height) / 2.).round());
    assert_eq!(end(short.separators[0]), minutes.x - 2.);
    assert_eq!(end(hours), short.separators[0].x - 3.);

    let time = TimeValue { hours: 1, minutes: 2, seconds: Some(3) };
    let long = layout(time, r#"["hours": 1, "minutes": 2, "seconds": 3]"#);
    let [_, minutes, seconds] = long.fields[..] else { panic!() };
    assert_eq!(minutes.x, ((120. - minutes.width) / 2.).round());
    assert_eq!(long.separators[1].x, end(minutes) + 3.);
    assert_eq!(seconds.x, end(long.separators[1]) + 2.);
}

#[test]
fn digits_replace_then_append_and_move_on() {
    let mut screen = open(NINE);
    screen.tap_field(0);
    for digits in ["17", "39", "29"] {
        screen.write(digits);
    }
    assert_eq!(screen.times(), ["1:5", "17:5", "17:3", "17:39", "2:39", "23:39"]);
    screen.write("68");
    assert_eq!(screen.take(), ["time 23 6 ", "time 23 59 "]);
}

#[test]
fn a_digit_after_zero_fills_the_field() {
    let mut screen = open(NINE);
    screen.tap_field(0);
    screen.write("047");
    assert_eq!(screen.times(), ["0:5", "4:5", "4:7"]);
}

#[test]
fn tab_and_arrows_move_among_the_fields() {
    let mut screen = open(r#"["hours": 11, "minutes": 12, "seconds": 13]"#);
    screen.tap_field(1);
    for key in ["tab", "tab", "back", "right", "left", "left"] {
        match key {
            "tab" => screen.traverse(true),
            "back" => screen.traverse(false),
            _ => screen.press_key(key),
        }
        screen.write("0");
    }
    assert_eq!(screen.times(), ["11:12:0", "11:12:0", "0:12:0", "0:12:0", "0:0:0"]);
    assert_eq!(screen.name(), "0");
}

#[test]
fn other_keys_and_text_leave_the_time_alone() {
    let mut screen = open(NINE);
    screen.tap_field(0);
    for key in ["backspace", "delete", "up", "down", "home", "enter", "a", "x"] {
        screen.press_key(key);
    }
    for text in ["", "a", "-", "½", "12", "12:30", &"7".repeat(100_000)] {
        screen.enter(text);
    }
    assert!(screen.times().is_empty());
    screen.write("٤");
    assert_eq!(screen.times(), ["4:5"]);
}

#[test]
fn a_digit_starts_again_after_the_document_changes_the_field() {
    let mut screen = show(&page(NINE_AND_SECONDS, "", false));
    screen.tap_field(0);
    screen.write("1");
    screen.write("2");
    assert_eq!(screen.times(), ["1:5:7", "2:5:7"]);
    screen.tap_field(2);
    screen.shown_time(TimeValue { hours: 9, minutes: 5, seconds: None });
    screen.write("3");
    assert_eq!(screen.times(), ["9:3"]);
}

#[test]
fn escape_and_clicks_elsewhere_end_editing() {
    let mut screen = open(NINE);
    screen.tap(4., 15.);
    assert!(!screen.edits());
    screen.tap_field(0);
    screen.tap(4., 15.);
    assert!(screen.edits());
    screen.press_key("escape");
    assert!(!screen.edits());
    screen.tap_field(0);
    screen.tap(190., 50.);
    assert!(!screen.edits());
    screen.write("1");
    assert!(screen.times().is_empty());
}

#[test]
fn focus_moves_between_a_picker_and_a_text_field() {
    let mut screen = open(NINE);
    screen.tap_field(0);
    screen.tap(60., 45.);
    screen.write("1");
    screen.tap_field(1);
    screen.write("2");
    assert_eq!(screen.name(), "1");
    assert_eq!(screen.times(), ["9:2"]);
}

#[test]
fn tab_reaches_the_picker() {
    let mut screen = open(NINE);
    screen.tap(60., 45.);
    screen.traverse(false);
    screen.write("1");
    screen.press_key("escape");
    screen.traverse(true);
    screen.write("2");
    assert_eq!(screen.times(), ["9:1", "2:1"]);
    assert_eq!(screen.name(), "");
    for (modifiers, y) in [(".disabled(true)", 45.), (".hidden(true)", 15.)] {
        let mut screen = open_with(NINE, modifiers);
        screen.tap(60., y);
        screen.traverse(true);
        screen.write("3");
        assert_eq!(screen.name(), "3", "{modifiers}");
        assert!(screen.times().is_empty(), "{modifiers}");
    }
}

#[test]
fn tab_goes_round_a_picker_that_is_the_only_stop() {
    for (forward, expected) in [(true, [1, 2, 0, 1]), (false, [2, 1, 0, 2])] {
        let mut screen = show(&format!("TimePicker(time: {NINE_AND_SECONDS}).frame(width: 120, height: 30)"));
        screen.traverse(true);
        for part in expected {
            let drawn = screen.page.revision().unwrap();
            screen.traverse(forward);
            assert_ne!(screen.page.revision().unwrap(), drawn, "{forward} {part}");
            assert_eq!(screen.fields().iter().position(|field| field.is_focused), Some(part), "{forward}");
        }
    }
}

#[test]
fn tab_scrolls_the_picker_into_view() {
    let mut screen = show(
        r#"
        ScrollView {
            VStack(spacing: 0, alignment: .leading) {
                TextField("Name").frame(width: 120, height: 30)
                Rect().frame(width: 120, height: 300)
                TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30)
            }
        }"#,
    );
    screen.tap(60., 15.);
    screen.traverse(true);
    screen.frame();
    let shown = screen.time_rows()[0].frame;
    assert!((shown.y + shown.height - 60.).abs() < 0.001, "{shown:?}");
}

#[test]
fn focused_field_names_the_picker() {
    let mut screen = show(
        r#"
        on check() { emit("current", focusedField) }
        VStack(spacing: 0, alignment: .leading) {
            VStack { TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30) }.id("alarm")
            TextField("Name").frame(width: 120, height: 30).id("name")
        }"#,
    );
    let check = |screen: &mut Screen| {
        screen.send("check", &[]);
        screen.settle();
        screen.take().pop().unwrap()
    };
    screen.tap_field(0);
    assert_eq!(check(&mut screen), "current alarm");
    screen.tap(60., 45.);
    assert_eq!(check(&mut screen), "current name");
    screen.tap_field(1);
    assert_eq!(check(&mut screen), "current alarm");
    screen.press_key("escape");
    assert_eq!(check(&mut screen), "current ");
}

#[test]
fn a_disabled_picker_keeps_its_clicks() {
    for (disabled, x, expected) in [(true, 80., 0), (true, 150., 1), (false, 80., 0)] {
        let source = format!(
            r#"
            HStack(spacing: 0) {{
                TimePicker(time: ["hours": 9, "minutes": 5]).disabled({disabled}).frame(width: 120, height: 30)
                Rect().frame(width: 60, height: 30)
            }}.onTap {{ emit("row") }}"#
        );
        let mut screen = Screen::open(&source, surface(180., 30.));
        screen.tap(x, 15.);
        assert_eq!(screen.take().len(), expected, "{disabled} {x}");
        assert_eq!(screen.edits(), !disabled, "{disabled} {x}");
    }
}

#[test]
fn disabled_time_picker_does_not_focus_an_explicit_field() {
    let mut screen = open_with(NINE, ".disabled(on)");
    screen.turn_on(true);
    screen.tap_field(1);
    assert!(!screen.edits());
    screen.write("7");
    assert!(screen.times().is_empty());
    screen.turn_on(false);
    screen.tap_field(1);
    assert!(screen.edits());
    screen.write("7");
    assert_eq!(screen.times(), ["9:7"]);
}

#[test]
fn a_busy_picker_only_moves_with_tab() {
    let mut screen = open_with(NINE, ".busy(on)");
    screen.tap_field(0);
    for (key, time) in [("right", "0:5"), ("tab", "0:0")] {
        screen.turn_on(true);
        match key {
            "tab" => screen.traverse(true),
            _ => screen.press_key(key),
        }
        screen.turn_on(false);
        screen.write("0");
        assert_eq!(screen.times(), [time]);
    }
    screen.turn_on(true);
    screen.press_key("escape");
    assert!(!screen.edits());
}

#[test]
fn screen_reader_edits_before_a_frame_add_up() {
    let mut screen = open(r#"["hours": 23, "minutes": 0]"#);
    let picker = screen.picker();
    screen.act_on(picker, AccessAction::StepField(0, true));
    screen.act_on(picker, AccessAction::StepField(1, false));
    assert_eq!(screen.times(), ["0:0", "0:59"]);
    let mut refused = show(&page(r#"["hours": 5, "minutes": 0]"#, "", false));
    let picker = refused.picker();
    for _ in 0..2 {
        refused.act_on(picker, AccessAction::StepField(0, true));
        refused.frame();
    }
    assert_eq!(refused.times(), ["6:0", "6:0"]);
}

#[test]
fn a_picker_that_stops_taking_input_loses_the_keyboard() {
    for modifiers in [".disabled(on)", ".hidden(on)"] {
        let mut screen = open_with(NINE, modifiers);
        screen.tap_field(0);
        assert!(screen.edits(), "{modifiers}");
        screen.turn_on(true);
        assert!(!screen.edits(), "{modifiers}");
        screen.write("1");
        assert!(screen.times().is_empty(), "{modifiers}");
    }
    let mut busy = open_with(NINE, ".busy(on)");
    busy.tap_field(0);
    busy.turn_on(true);
    busy.write("1");
    assert!(busy.times().is_empty());
    busy.turn_on(false);
    busy.write("1");
    assert_eq!(busy.times(), ["1:5"]);
}

#[test]
fn leaving_a_pager_page_ends_time_editing() {
    let mut screen = show(
        r#"
        state page = 0
        Pager(selection: $page) {
            VStack { TimePicker(time: ["hours": 9, "minutes": 5]).onChange { emit("changed") } }
            VStack { TextField("Name").id("name") }
        }"#,
    );
    screen.traverse(true);
    screen.frame();
    assert!(screen.edits());
    screen.set("page", Input::Int(1));
    screen.frame();
    assert!(!screen.edits());
    screen.write("4");
    screen.traverse(true);
    screen.write("5");
    let rows = screen.spoken_rows();
    let focused: Vec<_> = rows.iter().filter(|row| row.role == ToldRole::Field && row.is_focused).collect();
    assert_eq!(focused.iter().map(|row| (row.label.as_str(), row.value.as_str())).collect::<Vec<_>>(), [("Name", "5")]);
    assert!(screen.take().is_empty());
}

#[test]
fn bad_times_are_shown_and_edited() {
    let endless = r#"["hours": 0.0 / 0.0, "minutes": 1.0 / 0.0, "seconds": 0.0 / 0.0]"#;
    let huge = r#"["hours": 4000000000000000000, "minutes": -4000000000000000000, "seconds": 99]"#;
    let cases = [("nil", 2, "1:0"), (r#""noon""#, 2, "1:0"), (endless, 2, "1:0"), (huge, 3, "1:-4000000000000000000:99")];
    for (time, count, edited) in cases {
        let mut screen = open(time);
        let fields = screen.fields();
        assert_eq!(fields.len(), count, "{time}");
        assert!(fields.iter().all(|field| field.frame.x.is_finite() && field.frame.width < 300.), "{time}");
        screen.tap(fields[1].frame.x + fields[1].frame.width / 2., 15.);
        screen.press_key("left");
        screen.write("1");
        assert_eq!(screen.times(), [edited], "{time}");
    }
}

#[test]
fn a_screen_reader_gets_the_picker_and_every_field() {
    let mut screen = open_with(NINE_AND_SECONDS, r#".accessibilityLabel("Alarm")"#);
    let rows = screen.time_rows();
    let told: Vec<_> = rows.iter().map(|row| (row.part, row.role, row.label.as_str(), row.value.as_str(), row.range)).collect();
    assert_eq!(told, [
        (0, ToldRole::Group, "Alarm", "09:05:07", None),
        (1, ToldRole::Slider, "Hours", "9", Some([9., 0., 23.])),
        (2, ToldRole::Slider, "Minutes", "5", Some([5., 0., 59.])),
        (3, ToldRole::Slider, "Seconds", "7", Some([7., 0., 59.])),
    ]);
    assert_eq!(rows[0].frame, Frame { width: 120., height: 30., ..Frame::default() });
    let frames = laid_out(TimeValue { hours: 9, minutes: 5, seconds: Some(7) }).fields;
    assert_eq!(rows[1..].iter().map(|row| row.frame).collect::<Vec<_>>(), frames);
    let adjusts = Allowed(Allowed::FOCUS.0 | Allowed::ADJUST.0 | Allowed::EDIT.0 | Allowed::REVEAL.0);
    assert!(rows[1..].iter().all(|row| row.is_enabled && row.allowed == adjusts));
    assert_eq!(rows[0].allowed, Allowed::REVEAL);
}

#[test]
fn field_names_come_from_the_hosts_strings() {
    let mut screen = open(NINE);
    let labels = |screen: &mut Screen| screen.time_rows().into_iter().map(|row| row.label).collect::<Vec<_>>();
    assert_eq!(labels(&mut screen), ["Time", "Hours", "Minutes"]);
    let strings = [("VoiceOver.Common.Time", "Zeit"), ("VoiceOver.Common.Hours", "Stunden")];
    let table = Environment::default().with_translations(Arc::new(Translations::new(strings).unwrap()));
    let asked = Environment::default().with_translation_lookup(move |key| {
        Some(strings.iter().find(|known| known.0 == key).map_or(key, |known| known.1).to_owned())
    });
    let document = compiled(&page(NINE, "", true));
    for environment in [table, asked] {
        screen.page = Page::open_owned_with_environment(&document, Trust::App, &[], &[], environment, screen.surface, &mut Host).unwrap();
        screen.frame();
        assert_eq!(labels(&mut screen), ["Zeit", "Stunden", "Minutes"]);
    }
}

#[test]
fn a_busy_button_loads_in_the_words_of_the_app_and_a_field_keeps_its_text() {
    let mut screen = open(NINE);
    let environment = Environment::default().with_translation_lookup(|key| {
        Some(if key == "VoiceOver.Common.Loading" { "Lädt" } else { key }.to_owned())
    });
    let document = compiled(
        r#"state name = "Ann"
        VStack {
            Button("Send").onTap { }
            TextField("Name", text: $name).onTap { }
        }.busy(true)"#,
    );
    screen.page = Page::open_owned_with_environment(&document, Trust::App, &[], &[], environment, screen.surface, &mut Host).unwrap();
    screen.frame();
    let read = screen.spoken_rows().into_iter().map(|row| [row.label, row.value]).collect::<Vec<_>>();
    assert_eq!(read, [["Send", "Lädt"], ["Name", "Ann"]]);
}

#[test]
fn a_screen_reader_steps_a_field_around_its_ends() {
    let mut screen = open(r#"["hours": 22, "minutes": 1]"#);
    for (field, up) in [(0, true), (0, true), (0, false), (1, false), (1, false), (1, true)] {
        assert!(screen.change(AccessAction::StepField(field, up)));
    }
    assert_eq!(screen.take(), ["23 1", "0 1", "23 1", "23 0", "23 59", "23 0"].map(|time| format!("time {time} ")));
    assert!(!screen.edits());
}

#[test]
fn a_screen_reader_sets_a_field_within_its_range() {
    let mut screen = open(NINE);
    for value in [12., 12., f64::NAN, f64::INFINITY, 1e300, -4.] {
        screen.change(AccessAction::SetField(0, value));
    }
    assert!(!screen.change(AccessAction::Increment));
    assert!(!screen.change(AccessAction::SetSlider(3.)));
    assert_eq!(screen.times(), ["12:5", "23:5", "0:5"]);
}

#[test]
fn a_screen_reader_adjustment_ends_the_digit_pair_even_when_the_clock_skips_an_hour() {
    for action in [AccessAction::StepField(0, false), AccessAction::SetField(0, 2.)] {
        let mut screen = show(r#"
            state time = ["hours": 9, "minutes": 30]
            TimePicker(time: time).frame(width: 120, height: 30).onChange {
                emit("time", newValue.hours, newValue.minutes)
                time = newValue.hours == 2 ? ["hours": 3, "minutes": newValue.minutes] : newValue
            }
        "#);
        screen.tap_field(0);
        screen.write("3");
        assert!(screen.change(action));
        assert_eq!(screen.times(), ["3:30", "2:30"]);
        assert_eq!(screen.time_rows()[0].value, "03:30");
        screen.write("4");
        assert_eq!(screen.times(), ["4:30"]);
        assert_eq!(screen.time_rows()[0].value, "04:30");
        assert!(screen.fields()[0].is_focused);
    }
}

#[test]
fn a_screen_reader_leaves_a_pending_digit_in_other_or_unchanged_fields() {
    let mut screen = open(NINE);
    screen.tap_field(0);
    screen.write("1");
    assert!(!screen.change(AccessAction::SetField(0, 1.)));
    assert!(screen.change(AccessAction::StepField(1, true)));
    screen.write("7");
    assert_eq!(screen.times(), ["1:5", "1:6", "17:6"]);
    assert!(screen.fields()[1].is_focused);
}

#[test]
fn a_screen_reader_focuses_a_field_for_typing() {
    let mut screen = open(NINE);
    let focused = |screen: &mut Screen| screen.time_rows().iter().map(|row| row.is_focused).collect::<Vec<_>>();
    screen.tap_field(1);
    assert_eq!(focused(&mut screen), [false, false, true]);
    screen.write("4");
    screen.change(AccessAction::StepField(1, true));
    screen.write("3");
    assert_eq!(screen.times(), ["9:4", "9:5", "9:3"]);
    screen.tap_field(0);
    assert_eq!(focused(&mut screen), [false, true, false]);
    screen.write("1");
    let picker = screen.picker();
    screen.enter("8");
    screen.act_on(picker, AccessAction::StepField(1, true));
    assert_eq!(screen.times(), ["1:3", "18:3", "18:4"]);
}

#[test]
fn a_picker_that_stops_taking_input_refuses_a_screen_reader() {
    for modifiers in [".disabled(on)", ".busy(on)", ".hidden(on)"] {
        let mut screen = open_with(NINE, modifiers);
        let picker = screen.picker();
        screen.turn_on(true);
        for field in 0..2 {
            for action in [AccessAction::StepField(field, true), AccessAction::StepField(field, false), AccessAction::SetField(field, 3.)] {
                screen.act_on(picker, action);
            }
        }
        screen.frame();
        assert!(screen.times().is_empty(), "{modifiers}");
        assert!(!screen.edits(), "{modifiers}");
    }
    let mut disabled = open_with(NINE, ".disabled(true)");
    assert!(disabled.time_rows().iter().all(|row| !row.is_enabled && row.allowed == Allowed::REVEAL));
}

#[test]
fn a_removed_seconds_field_refuses_a_screen_reader() {
    let mut screen = open(NINE_AND_SECONDS);
    let picker = screen.picker();
    screen.shown_time(TimeValue { hours: 9, minutes: 5, seconds: None });
    for action in [AccessAction::StepField(2, true), AccessAction::SetField(2, 3.)] {
        assert!(!screen.act_on(picker, action));
    }
    assert!(screen.times().is_empty());
    assert!(!screen.edits());
}

#[test]
fn a_removed_time_field_does_not_take_focus_from_another_field() {
    let mut screen = open(NINE_AND_SECONDS);
    let old = screen.fields();
    assert_eq!(old.len(), 3);
    let picker = screen.picker();
    screen.tap(60., 45.);
    let name = screen.page.focused_identity().unwrap();
    assert_ne!(name, picker);
    screen.shown_time(TimeValue { hours: 9, minutes: 5, seconds: None });
    let remaining = screen.fields();
    assert_eq!(remaining.len(), 2);
    assert!(!screen.page.focus_spoken(picker, old[2].part, screen.surface, &mut Host).unwrap());
    assert_eq!(screen.page.focused_identity(), Some(name));
    assert!(screen.page.focus_spoken(picker, remaining[1].part, screen.surface, &mut Host).unwrap());
    assert_eq!(screen.page.focused_identity(), Some(picker));
    screen.write("3");
    assert_eq!(screen.times(), ["9:3"]);
}

#[test]
fn command_and_control_shortcuts_do_not_move_time_fields() {
    use loom_runtime::controls::{input_keys::code, keyboard::{COMMAND, CONTROL, SHIFT}, typing::Typed};
    for flags in [COMMAND, CONTROL, COMMAND | SHIFT, CONTROL | SHIFT] {
        for key in ["tab", "left", "right"] {
            let mut screen = open(NINE);
            screen.tap_field(0);
            let outcome = screen.outcome(Typed::Key { code: code(key).unwrap(), letter: None, flags });
            assert!(!outcome.handled, "modified {key} {flags} was consumed");
            assert!(screen.times().is_empty());
            assert!(screen.edits());
            assert_eq!(screen.time_rows().iter().map(|row| row.is_focused).collect::<Vec<_>>(), [false, true, false]);
            screen.write("7");
            assert_eq!(screen.times(), ["7:5"]);
        }
    }
}

#[test]
fn unmodified_navigation_and_shift_tab_still_move_time_fields() {
    use loom_runtime::controls::{input_keys::code, keyboard::SHIFT, typing::Typed};
    let mut screen = open(NINE);
    screen.tap_field(0);
    for (key, flags, expected) in [("tab", 0, [false, false, true]), ("tab", SHIFT, [false, true, false]), ("right", 0, [false, false, true]), ("left", 0, [false, true, false])] {
        assert!(screen.outcome(Typed::Key { code: code(key).unwrap(), letter: None, flags }).handled);
        assert_eq!(screen.time_rows().iter().map(|row| row.is_focused).collect::<Vec<_>>(), expected);
    }
    assert!(screen.outcome(Typed::Key { code: code("escape").unwrap(), letter: None, flags: 0 }).handled);
    assert!(!screen.edits());
    assert!(screen.times().is_empty());
}

#[test]
fn an_unavailable_spoken_time_field_does_not_take_the_keyboard() {
    for (modifiers, parent) in [(".disabled(on)", ""), (".hidden(on)", ""), ("", ".hidden(on)"), (".busy(on)", ""), ("", ".busy(on)"), (".opacity(on ? 0 : 1)", "")] {
        let source = format!(r#"state time = {NINE}
            state on = false
            VStack(spacing: 0, alignment: .leading) {{
                VStack(spacing: 0) {{ TimePicker(time: time).frame(width: 120, height: 30){modifiers}.onChange {{ {REPORT}; time = newValue }} }}{parent}
                TextField("Name").frame(width: 120, height: 30).id("name")
            }}"#);
        let mut screen = show(&source);
        let picker = screen.picker();
        let old_field = screen.fields()[0].part;
        screen.tap(60., 45.);
        let name = screen.page.focused_identity().unwrap();
        assert_ne!(name, picker);
        screen.turn_on(true);
        let accepted = screen.page.focus_spoken(picker, old_field, screen.surface, &mut Host).unwrap();
        assert_eq!((accepted, screen.page.focused_identity()), (false, Some(name)), "{modifiers}/{parent}");
        screen.write("3");
        assert_eq!(screen.name(), "3", "{modifiers}");
        assert!(screen.times().is_empty(), "{modifiers}");
        screen.turn_on(false);
        assert!(screen.page.focus_spoken(picker, old_field, screen.surface, &mut Host).unwrap(), "{modifiers}");
        screen.write("7");
        assert_eq!(screen.times(), ["7:5"], "{modifiers}");
    }
}

struct Media(f64);

impl AccessHost for Media {}

impl TextHost for Media {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        Host.text(item, width)
    }

    fn image(&mut self, name: &str) -> Size {
        Host.image(name)
    }

    fn media_time(&mut self) -> Option<f64> {
        Some(self.0)
    }
}

#[test]
fn a_fill_that_starts_at_a_media_time_follows_the_media_clock_and_not_its_own_speed() {
    let bytes = compiled(r#"MetalView("blob", animated: true, clock: ["since": 100, "from": 3, "speed": 0]).frame(width: 60, height: 60)"#);
    let surface = |now| Surface { now, ..surface(200., 200.) };
    let mut page = Page::open_owned(&bytes, Trust::App, &[], &[], surface(1.), &mut Media(99.)).unwrap();
    for (now, media, expected) in [(1., 99., 3.), (2., 101.5, 4.5)] {
        let shown = page.step(&[], &[], surface(now), &mut Media(media)).unwrap();
        assert_eq!(shown.display.drawing().unwrap().shaders[0].seconds, expected);
    }
}
