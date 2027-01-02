#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        characters::AsciiCharacters,
        input_keys::{System, code},
        keyboard::{COMMAND, CONTROL, OPTION, REPEAT, SHIFT},
        typing::{Found, InputTarget, Outcome, Rows, Typed},
        wheel::Phase,
    },
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input as Argument},
};

const FIXTURES: &str = include_str!("fixtures/document-key-and-paste.txt");

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let line = FIXTURES
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap();
    let hex = &line[name.len() + 1..];
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

struct Screen<'a> {
    page: Page<'a>,
    surface: Surface,
}

impl<'a> Screen<'a> {
    fn open(data: &'a [u8]) -> Self {
        let surface = Surface {
            viewport: Size {
                width: 300.,
                height: 360.,
            },
            reduces_motion: true,
            accessibility: true,
            now: 0.,
            ..Surface::default()
        };
        let mut page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        Self { page, surface }
    }

    fn slot(&self, name: &str) -> SlotId {
        let session = self.page.snapshot().unwrap().session;
        let index = session
            .document()
            .slots
            .iter()
            .position(|slot| session.values().string(slot.name) == Ok(name))
            .unwrap_or_else(|| panic!("missing slot {name}"));
        SlotId(index as u32)
    }

    fn set(&mut self, name: &str, value: Argument<'_>) {
        self.surface.now += 0.1;
        let slot = self.slot(name);
        self.page
            .step(&[Event::Set(slot, value)], &[], self.surface, &mut Host)
            .unwrap();
    }

    fn text(&self, name: &str) -> String {
        let slot = self.slot(name);
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[slot.0 as usize]).unwrap()
    }

    fn list(&self, name: &str) -> Vec<String> {
        let slot = self.slot(name);
        let session = self.page.snapshot().unwrap().session;
        let Value::List(items) = session.state()[slot.0 as usize] else {
            panic!("slot {name} is not a list");
        };
        session
            .values()
            .list(items)
            .unwrap()
            .iter()
            .map(|&v| session.values().text(v).unwrap())
            .collect()
    }

    fn number(&self, name: &str) -> f64 {
        let slot = self.slot(name);
        let session = self.page.snapshot().unwrap().session;
        session
            .values()
            .double(session.state()[slot.0 as usize])
            .unwrap()
    }

    fn instance_of(&self, id: &str) -> u32 {
        let session = self.page.snapshot().unwrap().session;
        let values = session.values();
        session
            .instances()
            .iter()
            .enumerate()
            .find_map(|(index, item)| {
                let props = item.properties.slice(session.properties())?;
                let matched = props.iter().any(|prop| {
                    prop.key == 48
                        && matches!(prop.value, Value::String(text) if values.string(text) == Ok(id))
                });
                matched.then_some(index as u32)
            })
            .unwrap_or_else(|| panic!("missing element #{id}"))
    }

    fn scroll_y(&self, id: &str) -> f64 {
        let instance = self.instance_of(id);
        let layout = self.page.snapshot().unwrap().layout;
        let e = layout.element(instance as usize).unwrap();
        layout.layout.tree.offset(e).y
    }

    fn step_inputs(&mut self, events: &[Touch<'_>]) -> Vec<Change> {
        self.surface.now += 0.1;
        let batch: Vec<_> = events
            .iter()
            .map(|&event| TimedInput {
                time: self.surface.now,
                event,
            })
            .collect();
        let (_, changes) = self
            .page
            .step_inputs(&[], &batch, self.surface, &mut Host, |_, _, _| {
                Tap::default()
            })
            .unwrap();
        changes.to_vec()
    }

    fn type_input<'t>(&mut self, input: Typed<'t>) -> Outcome<'t> {
        self.surface.now += 0.1;
        self.page
            .type_into(
                input,
                &AsciiCharacters,
                &Rows::default(),
                System::Linux,
                self.surface,
                &mut Host,
            )
            .unwrap()
    }

    fn focus_field(&mut self, id: &str) {
        self.type_input(Typed::Find(InputTarget::Name(id), Found::Caret));
    }

    fn focus_control(&mut self, id: &str) {
        let instance = self.instance_of(id);
        self.step_inputs(&[Touch::Focus(Some(instance))]);
    }

    fn takes_key(&mut self, name: &str, flags: u32) -> bool {
        self.surface.now += 0.1;
        self.page
            .takes_key(name, flags, self.surface, &mut Host)
            .unwrap()
    }

    fn takes_shortcut(&mut self, name: &str, flags: u32) -> bool {
        self.surface.now += 0.1;
        self.page
            .takes_shortcut(name, flags, self.surface, &mut Host)
            .unwrap()
    }

    fn emitted_direct(&self) -> Vec<(String, bool)> {
        let session = self.page.snapshot().unwrap().session;
        let values = session.values();
        session
            .effects()
            .iter()
            .filter_map(|effect| match effect {
                Effect::Emit {
                    name,
                    args,
                    direct,
                    next_identity: _,
                } if values.string(*name) == Ok("heard") => {
                    let key = values.text(args[0]).unwrap();
                    Some((key, *direct))
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn on_key_consumes_or_passes_scroll_and_tracks_modifiers_repeat_and_direct_input() {
    let data = fixture("key_pass_scroll");
    let mut screen = Screen::open(&data);

    let changes = screen.step_inputs(&[Touch::Key("down")]);
    assert_eq!(changes, vec![Change::Consumed]);
    assert_eq!(screen.scroll_y("feed"), 0.);
    assert_eq!(screen.list("log"), vec!["down::n"]);
    assert_eq!(screen.emitted_direct(), vec![("down".into(), true)]);

    let changes = screen.step_inputs(&[Touch::HoldShift, Touch::RepeatsKey, Touch::Key("pagedown")]);
    assert_eq!(changes, vec![Change::Consumed]);
    assert_eq!(screen.scroll_y("feed"), 0.);
    assert_eq!(screen.list("log"), vec!["down::n", "pageDown:shift:r"]);
    assert_eq!(screen.emitted_direct(), vec![("pageDown".into(), false)]);

    assert!(screen.takes_key("backspace", 0));
    assert!(screen.takes_key("delete", SHIFT));
    assert_eq!(
        screen.list("log"),
        vec![
            "down::n",
            "pageDown:shift:r",
            "delete::n",
            "forwardDelete:shift:n",
        ]
    );

    screen.set("passKey", Argument::Text("down"));
    screen.step_inputs(&[Touch::Key("down")]);
    assert!(screen.scroll_y("feed") > 0.);

    let before = screen.scroll_y("feed");
    screen.page.set_routes_keys(false);
    screen.step_inputs(&[Touch::Key("pagedown")]);
    assert!(screen.scroll_y("feed") > before);
    assert_eq!(
        screen.list("log"),
        vec![
            "down::n",
            "pageDown:shift:r",
            "delete::n",
            "forwardDelete:shift:n",
            "down::n",
        ]
    );
}

#[test]
fn focused_controls_take_their_keys_before_on_key_and_tab_respects_ui_pass() {
    let data = fixture("key_pass_scroll");
    let mut screen = Screen::open(&data);

    let changes = screen.step_inputs(&[Touch::Traverse { forward: true }]);
    assert_eq!(changes, vec![Change::Consumed]);
    assert_eq!(screen.list("log"), vec!["tab::n"]);
    screen.step_inputs(&[Touch::Key("space")]);
    assert_eq!(screen.text("picked"), "");
    assert_eq!(screen.list("log"), vec!["tab::n", "space::n"]);

    screen.step_inputs(&[Touch::Traverse { forward: false }]);
    screen.step_inputs(&[Touch::Key("right")]);
    assert!(screen.number("slider") > 5.);
    assert_eq!(screen.list("log"), vec!["tab::n", "space::n", "tab:shift:n"]);

    screen.focus_control("one");
    screen.step_inputs(&[Touch::Key("space")]);
    assert_eq!(screen.text("picked"), "one");
    assert_eq!(screen.list("log"), vec!["tab::n", "space::n", "tab:shift:n"]);

    screen.step_inputs(&[Touch::Key("down")]);
    assert_eq!(
        screen.list("log"),
        vec!["tab::n", "space::n", "tab:shift:n", "down::n"]
    );

    screen.step_inputs(&[Touch::Key("escape")]);
    assert_eq!(
        screen.list("log"),
        vec!["tab::n", "space::n", "tab:shift:n", "down::n"]
    );
    screen.step_inputs(&[Touch::Key("escape")]);
    assert_eq!(
        screen.list("log"),
        vec!["tab::n", "space::n", "tab:shift:n", "down::n", "escape::n"]
    );
}

#[test]
fn without_ui_pass_tab_traverses_and_field_keys_do_not_leak_to_on_key() {
    let data = fixture("key_no_pass");
    let mut screen = Screen::open(&data);

    assert!(!screen.takes_key("tab", 0));
    screen.step_inputs(&[Touch::Traverse { forward: true }]);
    screen.step_inputs(&[Touch::Key("space")]);
    assert_eq!(screen.text("picked"), "one");
    assert!(screen.list("log").is_empty());

    screen.focus_field("draft");
    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.text("draft"), "a");
    assert!(screen.list("log").is_empty());

    assert!(!screen.takes_shortcut("a", CONTROL));
    assert!(!screen.takes_shortcut("c", CONTROL));
    assert!(!screen.takes_shortcut("x", CONTROL));
    assert!(!screen.takes_shortcut("z", CONTROL));
    assert!(screen.takes_shortcut("k", CONTROL));
    assert_eq!(screen.list("log"), vec!["k:ctrl"]);

    screen.step_inputs(&[Touch::Focus(None)]);
    for key in ["a", "c", "x", "z"] {
        assert!(screen.takes_shortcut(key, CONTROL));
    }
    assert_eq!(
        screen.list("log"),
        vec!["k:ctrl", "a:ctrl", "c:ctrl", "x:ctrl", "z:ctrl"]
    );
}

#[test]
fn takes_shortcut_dispatches_aliases_fallbacks_and_respects_flags_and_marked_text() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);

    assert!(screen.takes_shortcut("f", CONTROL));
    assert!(screen.takes_shortcut("r", CONTROL));
    assert!(screen.takes_shortcut("t", CONTROL));
    assert!(screen.takes_shortcut("1", CONTROL));
    assert!(screen.takes_shortcut("f", CONTROL | SHIFT));
    assert!(screen.takes_shortcut("1", CONTROL | SHIFT));
    assert!(!screen.takes_shortcut("k", 0));
    assert!(!screen.takes_shortcut("k", SHIFT));
    assert!(!screen.takes_shortcut("k", OPTION));
    assert!(!screen.takes_shortcut("k", COMMAND));
    assert!(!screen.takes_shortcut("k", CONTROL | OPTION));
    assert!(!screen.takes_shortcut("k", CONTROL | COMMAND));
    assert_eq!(
        screen.list("keyLog"),
        vec![
            "search:ctrl:n",
            "cmdR:ctrl:n",
            "r:ctrl:n",
            "cmdT:ctrl:n",
            "cmd1:ctrl:n",
            "f:shift,ctrl:n",
            "1:shift,ctrl:n",
        ]
    );

    screen.page.set_routes_shortcut_keys(false);
    assert!(!screen.takes_shortcut("k", CONTROL));
    screen.page.set_routes_shortcut_keys(true);

    screen.focus_field("draft");
    let out = screen.type_input(Typed::Key {
        code: code("f").unwrap(),
        letter: Some("f"),
        flags: CONTROL,
    });
    assert!(out.handled);
    let out = screen.type_input(Typed::Key {
        code: code("r").unwrap(),
        letter: Some("r"),
        flags: CONTROL,
    });
    assert!(out.handled);
    assert_eq!(
        screen.list("fieldLog"),
        vec![
            "search:draft:keep:ctrl",
            "cmdR:draft:keep:ctrl",
            "r:draft:keep:ctrl",
        ]
    );
    assert_eq!(
        screen.list("keyLog"),
        vec![
            "search:ctrl:n",
            "cmdR:ctrl:n",
            "r:ctrl:n",
            "cmdT:ctrl:n",
            "cmd1:ctrl:n",
            "f:shift,ctrl:n",
            "1:shift,ctrl:n",
            "search:ctrl:n",
            "cmdR:ctrl:n",
        ]
    );

    screen.type_input(Typed::Marked {
        text: "ni",
        start: 2,
        end: 2,
    });
    assert!(screen.page.keeps_shortcuts());
    assert!(!screen.takes_shortcut("k", CONTROL));
}

#[test]
fn a_key_the_host_has_asked_about_is_not_offered_to_the_field_again() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);
    screen.focus_field("draft");
    let key = Typed::Key { code: code("enter").unwrap(), letter: None, flags: 0 };

    screen.page.set_host_asked_document(true);
    screen.type_input(key);
    assert!(screen.list("fieldLog").is_empty());
    screen.page.set_host_asked_document(false);
    screen.type_input(key);
    assert_eq!(screen.list("fieldLog").len(), 1);
}

#[test]
fn field_key_routes_text_search_and_key_entry_with_send_flag_pass_and_settle() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);

    screen.focus_field("draft");
    screen.type_input(Typed::Key {
        code: code("enter").unwrap(),
        letter: None,
        flags: 0,
    });
    screen.type_input(Typed::Key {
        code: code("enter").unwrap(),
        letter: None,
        flags: SHIFT,
    });
    screen.type_input(Typed::Key {
        code: code("enter").unwrap(),
        letter: None,
        flags: OPTION,
    });
    screen.type_input(Typed::Key {
        code: code("enter").unwrap(),
        letter: None,
        flags: CONTROL,
    });
    screen.type_input(Typed::Key {
        code: code("tab").unwrap(),
        letter: None,
        flags: 0,
    });
    screen.type_input(Typed::Key {
        code: code("space").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.text("draft"), "abc");
    assert_eq!(screen.number("submits"), 0.);
    assert_eq!(
        screen.list("fieldLog"),
        vec![
            "return:draft:send:",
            "return:draft:keep:shift",
            "return:draft:keep:option",
            "return:draft:send:ctrl",
            "tab:draft:keep:",
        ]
    );
    assert!(screen.list("keyLog").is_empty());

    screen.set("passField", Argument::Text("delete"));
    screen.set("passKey", Argument::Text("delete"));
    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.text("draft"), "ab");
    assert_eq!(screen.list("keyLog"), vec!["delete::n"]);

    screen.set("hideInFieldKey", Argument::Bool(true));
    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.text("draft"), "ab");
    assert_eq!(screen.text("route"), "d+d-");
    assert!(!screen.page.is_editing());

    screen.set("hideInFieldKey", Argument::Bool(false));
    screen.set("hideMain", Argument::Bool(false));
    screen.set("passField", Argument::Text(""));
    screen.focus_field("search");
    screen.type_input(Typed::Key {
        code: code("escape").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.text("query"), "xyz");
    assert_eq!(
        screen.list("fieldLog").last().unwrap(),
        "escape:search:keep:"
    );

    screen.focus_field("entry");
    screen.type_input(Typed::Key {
        code: code("enter").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.list("fieldLog").last().unwrap(), "return:entry:send:");
    assert!(screen.list("entryEvents").is_empty());
}

#[test]
fn a_passed_field_key_goes_on_to_on_key_and_then_to_the_field() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);
    let key = |name: &str| Typed::Key { code: code(name).unwrap(), letter: None, flags: 0 };
    screen.focus_field("draft");

    screen.type_input(key("home"));
    assert_eq!(screen.list("fieldLog"), vec!["home:draft:keep:"]);
    assert!(screen.list("keyLog").is_empty());
    screen.type_input(Typed::Text("x"));
    assert_eq!(screen.text("draft"), "abcx");

    screen.type_input(Typed::Select([0, 0]));
    screen.set("passField", Argument::Text("end"));
    screen.type_input(key("end"));
    assert_eq!(screen.list("fieldLog"), vec!["home:draft:keep:", "end:draft:keep:"]);
    assert_eq!(screen.list("keyLog"), vec!["end::n"]);
    screen.type_input(Typed::Text("y"));
    assert_eq!(screen.text("draft"), "yabcx");

    screen.set("passField", Argument::Text("return"));
    screen.set("passKey", Argument::Text("return"));
    screen.type_input(key("enter"));
    assert_eq!(screen.list("fieldLog"), vec!["home:draft:keep:", "end:draft:keep:", "return:draft:send:"]);
    assert_eq!(screen.list("keyLog"), vec!["end::n", "return::n"]);
    assert_eq!(screen.number("submits"), 1.);
}

#[test]
fn replacing_a_composing_field_does_not_bring_the_old_text_back_on_the_next_key() {
    let data = fixture("shortcuts_and_field_key");
    for (field, slot, replacement) in [("search", "query", ""), ("draft", "draft", "new")] {
        let mut screen = Screen::open(&data);
        screen.focus_field(field);
        screen.type_input(Typed::Marked { text: "ni", start: 2, end: 2 });
        let echo = screen.text(slot);
        screen.set(slot, Argument::Text(&echo));
        assert!(screen.page.field_edit().unwrap().marked().is_some());
        for _ in 0..2 {
            screen.set(slot, Argument::Text(replacement));
            screen.page.follow_field_text(&AsciiCharacters).unwrap();
            let view = screen.page.snapshot().unwrap();
            let (_, shown) = view.layout.focused_field().unwrap();
            assert_eq!(shown.edit.text(), replacement);
        }
        screen.type_input(Typed::Text("x"));
        assert_eq!(screen.text(slot), format!("{replacement}x"));
        assert_eq!(screen.page.field_edit().unwrap().undo_depth(), 1);
        screen.type_input(Typed::Key { code: 0, letter: Some("z"), flags: COMMAND });
        assert_eq!(screen.text(slot), replacement);
    }
}

#[test]
fn field_key_respects_ime_marked_text_and_repeats_and_skips_code_and_time_fields() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);

    screen.focus_field("draft");
    screen.type_input(Typed::Marked {
        text: "ni",
        start: 2,
        end: 2,
    });
    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: 0,
    });
    assert!(screen.list("fieldLog").is_empty());
    assert_eq!(screen.text("draft"), "abc");

    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: REPEAT,
    });
    assert!(screen.list("fieldLog").is_empty());
    assert_eq!(screen.text("draft"), "ab");

    screen.type_input(Typed::Key {
        code: code("backspace").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.list("fieldLog"), vec!["delete:draft:keep:"]);
    assert_eq!(screen.text("draft"), "ab");

    screen.focus_field("code");
    screen.type_input(Typed::Text("12"));
    for _ in 0..2 {
        screen.type_input(Typed::Key {
            code: code("backspace").unwrap(),
            letter: None,
            flags: 0,
        });
    }
    assert_eq!(screen.list("fieldLog"), vec!["delete:draft:keep:"]);
    assert_eq!(screen.text("code"), "1");

    screen.focus_field("time");
    screen.type_input(Typed::Key {
        code: code("right").unwrap(),
        letter: None,
        flags: 0,
    });
    assert_eq!(screen.list("fieldLog"), vec!["delete:draft:keep:"]);
}

#[test]
fn paste_handler_consumes_passes_redacts_secret_fields_and_settles_hidden_fields() {
    let data = fixture("paste_and_secret");
    let mut screen = Screen::open(&data);

    screen.focus_field("plain");
    screen.type_input(Typed::Paste("hello"));
    assert_eq!(screen.text("plain"), "");
    assert_eq!(screen.list("pasted"), vec!["plain:hello"]);

    screen.set("passPaste", Argument::Bool(true));
    screen.type_input(Typed::Paste("world"));
    assert_eq!(screen.text("plain"), "world");
    assert_eq!(screen.list("pasted"), vec!["plain:hello", "plain:world"]);

    screen.set("passPaste", Argument::Bool(false));
    screen.focus_field("search");
    screen.type_input(Typed::Paste("find me"));
    assert_eq!(screen.text("query"), "");
    assert_eq!(
        screen.list("pasted"),
        vec!["plain:hello", "plain:world", "search:find me"]
    );

    screen.focus_field("secret");
    screen.type_input(Typed::Paste("abandon ability"));
    assert_eq!(
        screen.list("pasted"),
        vec!["plain:hello", "plain:world", "search:find me", "secret:"]
    );

    screen.focus_field("plain");
    screen.set("hideOnPaste", Argument::Bool(true));
    screen.type_input(Typed::Paste("nope"));
    assert_eq!(screen.text("plain"), "world");
    assert!(!screen.page.is_editing());

    screen.focus_field("entry");
    let out = screen.type_input(Typed::Paste("clip"));
    assert!(out.handled);
    assert_eq!(screen.list("pasted").len(), 5);

    screen.focus_field("code");
    screen.type_input(Typed::Paste("1234"));
    assert_eq!(screen.text("code"), "1234");
    assert_eq!(screen.list("pasted").len(), 5);
}

#[test]
fn escape_cancels_active_drag_and_open_swipe_before_field_key_and_on_key() {
    let data = fixture("escape_chain");
    let mut screen = Screen::open(&data);

    let toggle = screen.instance_of("toggle");
    let frame = screen.page.inspected_frame(toggle).unwrap();
    screen.step_inputs(&[
        Touch::Press {
            point: Point {
                x: frame.x + frame.width * 0.25,
                y: frame.y + frame.height * 0.5,
            },
        },
        Touch::MovePress {
            point: Point {
                x: frame.x + frame.width * 0.75,
                y: frame.y + frame.height * 0.5,
            },
            threshold: 3.,
        },
    ]);
    assert!(screen.takes_key("escape", 0));
    assert!(screen.list("keys").is_empty());

    assert!(screen.takes_key("escape", 0));
    assert_eq!(screen.list("keys"), vec!["escape"]);

    let draft = screen.instance_of("draft");
    let draft_frame = screen.page.inspected_frame(draft).unwrap();
    let swipe_point = Point {
        x: draft_frame.x + draft_frame.width * 0.5,
        y: draft_frame.y + draft_frame.height + 20.,
    };
    screen.step_inputs(&[
        Touch::Wheel {
            point: swipe_point,
            dx: -20.,
            dy: 0.,
            phase: Phase::Began,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: true,
        },
        Touch::Wheel {
            point: swipe_point,
            dx: -80.,
            dy: 0.,
            phase: Phase::Changed,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: true,
        },
        Touch::Wheel {
            point: swipe_point,
            dx: 0.,
            dy: 0.,
            phase: Phase::Ended,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: true,
        },
    ]);
    assert!(!screen.page.swiped_rows().is_empty());

    screen.focus_field("draft");
    let escape = Typed::Key {
        code: code("escape").unwrap(),
        letter: None,
        flags: 0,
    };
    let out = screen.type_input(escape);
    assert!(out.handled);
    assert!(screen.list("fieldKeys").is_empty());
    assert_eq!(screen.list("keys"), vec!["escape"]);

    let out = screen.type_input(escape);
    assert!(out.handled);
    assert_eq!(screen.list("fieldKeys"), vec!["escape:draft"]);
}

#[test]
fn field_key_return_with_control_and_newline_modifier_keeps_instead_of_sending() {
    let data = fixture("shortcuts_and_field_key");
    let mut screen = Screen::open(&data);

    screen.focus_field("draft");
    for flags in [
        CONTROL | SHIFT,
        CONTROL | OPTION,
        CONTROL | SHIFT | OPTION,
        COMMAND | SHIFT,
        COMMAND | OPTION,
    ] {
        screen.type_input(Typed::Key {
            code: code("enter").unwrap(),
            letter: None,
            flags,
        });
    }
    let sends: Vec<bool> = screen
        .list("fieldLog")
        .into_iter()
        .map(|entry| entry.starts_with("return:draft:send:"))
        .collect();
    assert_eq!(sends, vec![false, false, false, true, true]);
}
