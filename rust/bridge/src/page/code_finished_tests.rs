use super::*;

const SECRET: &str = r#"CodeField(count: 3).secretField(name).onChange { if newValue.length == 3 { ready = true } }.onTap { sent += "submitted;" }"#;
const OTHER: &str = r#"TextField("Other").onTap { sent += "other ran;" }"#;

fn entered(direct: bool, command: i64, before: &str, field: &str) -> String {
    use Input::{Bool, Int, List, Text};
    install_field_host();
    let id = open(&format!(
        r#"state sent = ""
        state ready = false
        state name = "code"
        state code = ""
        VStack {{
            {before}
            {field}
        }}"#
    ));
    find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().display_link = direct;
    type_field(id, Typed::Focus(Some(0), None));
    let mut surface = small_surface(1.);
    surface[5] = Int(0);
    let event = [Int(command), Text("123")];
    let place = [Int(100), Int(80), Int(0), Bool(true)];
    let packet = [List(&surface), List(&[]), List(&place), List(&[List(&event)])];
    let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
    assert_eq!(answer.state, crate::DONE, "{before} {field}");
    let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
    assert!(crate::free(answer.id));
    let sent = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_string()).unwrap();
    assert!(crate::free(id));
    format!("{}|{sent}", told_things(&data))
}

const HOST_FOCUS: bool = cfg!(target_os = "macos");
const RENDERER: [&str; 2] = ["0 1 123|submitted;", "1 1 123|submitted;"];
const DIRECT: [&str; 2] = if HOST_FOCUS {
    [
        "0 5 name=code text=123|submitted;",
        "1 5 name=code text=123|submitted;",
    ]
} else {
    RENDERER
};
const LEGACY: [&str; 2] = if HOST_FOCUS {
    ["0 1 123|", "1 1 123|"]
} else {
    RENDERER
};

fn secret_code_fixture() -> u64 {
    let id = hosted(include_str!("../../../../Tests/Fixtures/secret-code.loom"));
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    let live = guard.as_mut().unwrap();
    let mut surface = live.surface;
    surface.viewport = loom_runtime::layout::box_model::Size { width: 400., height: 100. };
    surface.accessibility = true;
    surface.reduces_motion = true;
    surface.renders_frames = true;
    perform(live, surface, &[], &[], Output::Advance).unwrap();
    id
}

#[test]
fn the_secret_modifier_names_the_code_field_but_not_its_plain_sibling() {
    let id = secret_code_fixture();
    crate::page::program::with_page(id, |page| {
        let name = |id| page.secret_name(page.named_instance(id).unwrap() as usize);
        assert_eq!(name("code").as_deref(), Some("code"));
        assert_eq!(name("shown"), None);
    }).unwrap();
    assert!(crate::free(id));
}

#[test]
fn a_finished_code_follows_its_field_when_on_change_moves_it() {
    let text_field = format!("if ready {{ {OTHER} }}");
    let tappable = r#"if ready { Rect().frame(height: 10).onTap { sent += "row got \(x);" } }"#;
    let code_field = r#"if ready { CodeField(count: 3).secretField("second").onTap { sent += "second ran;" } }"#;
    let shape = r#"if ready { Rect().frame(height: 10) }"#;
    let ordinary = r#"CodeField(count: 3, code: $code).onChange { if code == "123" { ready = true } }.onTap { sent += code }"#;
    for command in [12, 13] {
        for (direct, [first, second]) in [(true, DIRECT), (false, LEGACY)] {
            let enter = |before| entered(direct, command, before, SECRET);
            for before in [text_field.as_str(), tappable, shape] {
                assert_eq!(enter(before), first, "{command} {direct} {before}");
            }
            assert_eq!(enter(code_field), second, "{command} {direct}");
            let expected = if HOST_FOCUS && !direct {
                "0 1 123|"
            } else {
                "|123"
            };
            let sent = entered(direct, command, &text_field, ordinary);
            assert_eq!(sent, expected, "{command} {direct}");
        }
    }
}

#[test]
fn a_finished_code_is_dropped_when_on_change_replaces_or_renames_its_field() {
    let replaced = format!("if ready {{ {OTHER} }} else {{ {SECRET} }}");
    let renamed = SECRET.replace("ready = true", "name = \"second\"");
    let removed = format!("if !ready {{ {SECRET} }}");
    for command in [12, 13] {
        for field in [&replaced, &renamed, &removed] {
            assert_eq!(entered(true, command, "", field), "|", "{command} {field}");
        }
    }
}

#[test]
fn a_finished_code_is_still_sent_when_on_change_disables_its_field() {
    let disabled = format!("{SECRET}.disabled(ready)");
    for command in [12, 13] {
        for (direct, [first, _]) in [(true, DIRECT), (false, LEGACY)] {
            let sent = entered(direct, command, "", &disabled);
            assert_eq!(sent, first, "{command} {direct}");
        }
    }
}

#[test]
fn a_return_in_a_moved_secret_text_field_still_submits_it_once() {
    use Input::{Bool, Int, List, Null, Text};
    install_field_host();
    let id = open(&format!(
        r#"state sent = ""
        state ready = false
        VStack {{
            if ready {{ {OTHER} }}
            TextField("Word").secure().secretField("word").onChange {{ ready = true }}.onTap {{ sent += "submitted;" }}
        }}"#
    ));
    find::<PageHandle>(id).unwrap().lock().unwrap().as_mut().unwrap().display_link = true;
    type_field(id, Typed::Focus(Some(0), None));
    let mut surface = small_surface(1.);
    surface[5] = Int(0);
    let mut enter = |event: &[Input<'_>]| {
        let place = [Int(100), Int(80), Int(0), Bool(true)];
        let packet = [List(&surface), List(&[]), List(&place), List(&[List(event)])];
        let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
        assert_eq!(answer.state, crate::DONE, "{event:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        told_things(&data)
    };
    assert_eq!(enter(&[Int(12), Text("abc")]), "");
    assert_eq!(enter(&[Int(11), Int(36), Null, Int(0)]), "0 5 name=word text=abc");
    let sent = crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[0]).unwrap().to_string()).unwrap();
    assert_eq!(sent, "submitted;");
    assert!(crate::free(id));
}

#[test]
fn the_secret_code_page_reports_each_edit_length_but_keeps_the_digits_for_its_host() {
    use Input::{Bool, Int, List, Record, Text};
    install_field_host();
    for (command, kind, parts) in [(12, "type", &["1", "2", "3", "4"][..]), (13, "paste", &["4321"][..])] {
        let id = secret_code_fixture();
        assert_eq!(type_field(id, Typed::Focus(Some(0), None)) & 1, 1);
        let mut digits = String::new();
        let mut lengths = Vec::new();
        for &part in parts {
            digits.push_str(part);
            lengths.push(digits.len() as i64);
            let surface = [400, 100, 1, 1, 2, 4096 | 8 | 4, 0, 1].map(Int);
            let place = [Int(100), Int(80), Int(0), Bool(true)];
            let event = [Int(command), Text(part)];
            let packet = [List(&surface), List(&[]), List(&place), List(&[List(&event)])];
            let answer = dispatch(id, Some(&[b"LPI1", &written(&packet)[..]].concat()));
            assert_eq!(answer.state, crate::DONE, "{kind} input");
            let reply = find::<Vec<u8>>(answer.id).unwrap().to_vec();
            assert!(crate::free(answer.id));
            let sent = if digits.len() == 4 { format!("0 1 {digits}") } else { String::new() };
            assert_eq!(told_things(&reply), sent);
            assert_eq!(crate::page::program::with_page(id, |page| page.secret_text("code")).flatten().as_deref(), Some(digits.as_str()));
        }
        let state = |index| requested(id, &[Text("read"), Int(index)]);
        let edits = [b"LPI1".as_slice(), &state(1)].concat();
        packet(&edits, |value| {
            let entries = list(value)?;
            assert_eq!(entries.len(), lengths.len());
            for (&entry, &length) in entries.iter().zip(&lengths) {
                let Record(fields) = entry else { panic!("expected an edit record") };
                assert_eq!(fields.len(), 2);
                assert!(fields.iter().any(|&(key, v)| key == "kind" && matches!(v, Text(k) if k == kind)));
                assert!(fields.iter().any(|&(key, v)| key == "length" && matches!(v, Int(n) if n == length)));
            }
            Some(())
        }).unwrap();
        assert_eq!(slot(id, 2), "1");
        assert_eq!(slot(id, 0), "false");
        assert_eq!(slot(id, 3), "");
        assert!(crate::free(id));
    }
}
