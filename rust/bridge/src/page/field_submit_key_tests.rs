use super::*;
use loom_runtime::controls::keyboard::{COMMAND, CONTROL, OPTION, SHIFT};

fn page(field: &str) -> u64 {
    install_field_host();
    hosted(&format!("state name = \"\"\nstate sent = \"\"\n{field}.onTap {{ sent = sent + \"s\" }}.frame(height: 80)"))
}

fn state(id: u64, slot: usize) -> String {
    crate::with_page_snapshot(id, |s| s.session.values().text(s.session.state()[slot]).unwrap().to_string()).unwrap()
}

fn pressed(field: &str, flags: u32) -> (String, String) {
    let id = page(field);
    type_field(id, Typed::Focus(Some(0), None));
    type_field(id, Typed::Text("a"));
    type_field(id, Typed::Key { code: 36, letter: None, flags });
    let result = (state(id, 0), state(id, 1));
    assert!(crate::free(id));
    result
}

const KEYS: [u32; 6] = [0, SHIFT, OPTION, CONTROL, COMMAND, CONTROL | COMMAND];

fn check(modifiers: &str, expected: [(&str, &str); 6]) {
    let field = format!("TextField(\"Message\", text: $name){modifiers}");
    for (flags, (name, sent)) in KEYS.into_iter().zip(expected) {
        assert_eq!(pressed(&field, flags), (name.to_owned(), sent.to_owned()), "{modifiers} {flags:#x}");
    }
}

#[test]
fn with_return_only_return_alone_sends() {
    let (sent, line, nothing) = (("a", "s"), ("a\n", ""), ("a", ""));
    check(".lineLimit(4).submitKey(\"return\")", [sent, line, line, line, line, line]);
    check(".submitKey(\"return\")", [sent, nothing, nothing, nothing, nothing, nothing]);
}

#[test]
fn with_command_only_command_return_sends() {
    let (sent, line, nothing) = (("a", "s"), ("a\n", ""), ("a", ""));
    check(".lineLimit(4).submitKey(\"command\")", [line, line, line, line, sent, sent]);
    check(".submitKey(.command)", [nothing, nothing, nothing, nothing, sent, sent]);
}

#[test]
fn without_the_modifier_return_works_as_before() {
    let (sent, line) = (("a", "s"), ("a\n", ""));
    check(".lineLimit(4)", [sent, line, line, sent, sent, sent]);
    check("", [sent; 6]);
}

#[test]
fn a_word_from_a_value_that_is_not_known_counts_as_return() {
    let field = "TextField(\"Message\", text: $name).lineLimit(4).submitKey(name == \"a\" ? \"other\" : \"command\")";
    assert_eq!(pressed(field, 0), ("a".to_owned(), "s".to_owned()));
    assert_eq!(pressed(field, COMMAND), ("a\n".to_owned(), String::new()));
}

#[test]
fn a_secret_field_ignores_it_and_return_submits() {
    let id = page("TextField(\"Password\").secretField(\"name\").submitKey(\"command\")");
    type_field(id, Typed::Focus(Some(0), None));
    type_field(id, Typed::Text("a"));
    assert_ne!(asked(id, &[Input::Int(11), Input::Int(36), Input::Null, Input::Int(0)])[4] & 16, 0);
    assert!(crate::free(id));
    assert_eq!(pressed("TextField(\"Password\").secure().submitKey(\"command\")", 0).1, "s");
}

#[test]
fn on_field_key_is_told_by_the_same_rule() {
    install_field_host();
    for (flags, told) in [(0, "no"), (COMMAND, "yes")] {
        let id = hosted("state name = \"\"\nTextField(\"Message\", text: $name).id(\"field\").submitKey(\"command\").frame(height: 80)\non fieldKey(key, id, send, modifiers) { name = send ? \"yes\" : \"no\" }");
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Key { code: 36, letter: None, flags });
        assert_eq!(state(id, 0), told, "{flags:#x}");
        assert!(crate::free(id));
    }
}

const COMMAND_WITH_MORE: [u32; 4] = [SHIFT | COMMAND, SHIFT | CONTROL | COMMAND, CONTROL | OPTION | COMMAND, SHIFT | COMMAND | 8];

fn enter(flags: u32) -> Typed<'static> {
    Typed::Key { code: 36, letter: None, flags }
}

fn field_text(id: u64) -> String {
    let handle = find::<PageHandle>(id).unwrap();
    let guard = handle.lock().unwrap();
    guard.as_ref().unwrap().page.field_edit().unwrap().text().to_owned()
}

#[test]
fn return_with_command_and_more_keys_sends_and_adds_no_line() {
    for flags in COMMAND_WITH_MORE {
        assert_eq!(pressed("TextField(\"Draft\", text: $name).lineLimit(4)", flags), ("a".to_owned(), "s".to_owned()), "{flags:#x}");
    }
}

#[test]
fn on_field_key_hears_that_return_with_command_and_more_keys_sends() {
    use loom_compiler::libraries::{Libraries, Library};
    install_field_host();
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"app"}]}"#).unwrap());
    let options = loom_compiler::Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let source = "import ui\nstate name = \"\"\nstate told = \"\"\nTextField(\"Draft\", text: $name).id(\"draft\").lineLimit(4).onTap { told = told + \"s\" }.frame(height: 80)\non fieldKey(key, id, send) { told = told + (send ? \"y\" : \"n\"); ui.pass() }";
    let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let id = crate::page::host::tests::hosted(&document.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), 1);
    type_field(id, Typed::Focus(Some(0), None));
    for flags in COMMAND_WITH_MORE {
        type_field(id, enter(flags));
    }
    assert_eq!(state(id, 1), "ysysysys");
    type_field(id, enter(OPTION));
    assert_eq!((state(id, 0), state(id, 1)), ("\n".to_owned(), "ysysysysn".to_owned()));
    assert!(crate::free(id));
}

#[test]
fn a_password_never_takes_a_line_from_return_or_paste() {
    install_field_host();
    let id = hosted("state password = \"\"\nTextField(\"Password\", text: $password).secure(true).lineLimit(4).frame(height: 80)");
    type_field(id, Typed::Focus(Some(0), None));
    for flags in [0, SHIFT, OPTION, SHIFT | CONTROL | COMMAND] {
        type_field(id, enter(flags));
        assert_eq!(state(id, 0), "", "{flags:#x}");
    }
    type_field(id, Typed::Paste("a\nb"));
    assert_eq!(state(id, 0), "a b");
    type_field(id, enter(0));
    assert_eq!(state(id, 0), "a b");
    assert!(crate::free(id));
}

#[test]
fn shift_return_adds_a_line_to_a_secret_field_unless_it_is_a_password() {
    for (secure, line) in [(false, "\n"), (true, "")] {
        let id = page(&format!("TextField(\"Note\").secretField(\"name\").secure({secure}).lineLimit(4)"));
        type_field(id, Typed::Focus(Some(0), None));
        let returned = |flags| asked(id, &[Input::Int(11), Input::Int(36), Input::Null, Input::Int(flags)])[4] & 16 != 0;
        assert_eq!(returned(SHIFT.into()), secure, "{secure}");
        assert_eq!(field_text(id), line, "{secure}");
        assert!(returned(0), "{secure}");
        assert_eq!(field_text(id), line, "{secure}");
        assert!(crate::free(id));
    }
}

#[test]
fn a_paste_handler_of_a_secret_field_sees_no_text_and_can_pass_it_in() {
    use loom_compiler::libraries::{Libraries, Library};
    install_field_host();
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"app"}]}"#).unwrap());
    let options = loom_compiler::Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let source = "import ui\nstate told = \"\"\nTextField(\"Code\").secretField(\"code\").id(\"code\").frame(height: 80)\non paste(id, text) { told = \"\\(id):\\(text)\"; if text != \"take\" { ui.pass() } }";
    let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let id = crate::page::host::tests::hosted(&document.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), 1);
    type_field(id, Typed::Focus(Some(0), None));
    type_field(id, Typed::Paste("take"));
    assert_eq!((state(id, 0), field_text(id)), ("code:".to_owned(), "take".to_owned()));
    assert!(crate::free(id));
}

#[test]
fn a_word_written_out_that_is_not_known_is_refused() {
    let options = loom_compiler::Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let error = loom_compiler::compile("TextField(\"Message\").submitKey(\"enter\")", &options).err().map(|error| format!("{error:?}")).unwrap_or_default();
    assert!(error.contains(".submitKey is .return or .command"), "{error}");
}
