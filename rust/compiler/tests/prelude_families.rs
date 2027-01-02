#![forbid(unsafe_code)]

use loom_compiler::{Options, Prelude, Record, Trust, Value, compile, json, libraries::Libraries, service};
use std::collections::BTreeSet;

const CORE: &str = "let pageInset = 20\ncomponent Card(title) { Text(title).padding(pageInset) }";
const CHAT: &str = "component ChatBubble(text) { Card(title: text).id(\"bubble\") }";
const STARS: &str = "let starInk = \"accent\"\ncomponent StarBadge(count) { Text(\"\\(count)\").color(starInk) }";
const STAR: &str = "component StarBadge(count) { Text(\"★\") }";

fn bundle(chat: &str, stars: &str) -> String {
    format!("{CORE}\n//@family chat\n{chat}\n//@family stars\n{stars}")
}

fn built(source: &str, prelude: &str) -> Result<Vec<u8>, String> {
    let prelude = Prelude::parse(prelude).map_err(|error| error.message)?;
    let libraries = Libraries::standard();
    let options =
        Options { trust: Trust::App, prelude: Some(&prelude), libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    Ok(compile(source, &options).map_err(|error| error.message)?.document.encoded().unwrap())
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(fields.map(|(key, value)| (key.into(), value))))
}

fn asked(request: Value, answer: &str) -> Result<Record, String> {
    let reply = |kind, question: Vec<u8>| {
        assert_eq!(kind, 3);
        let is_size = json::read(&question, 8, 2, true)?.as_record()?.get("bytes").is_some();
        Some(json::encode(&if is_size { Value::Null } else { answer.into() })?.into_bytes())
    };
    let bytes = service::request(json::encode(&request).unwrap().as_bytes(), &reply).unwrap();
    let line = bytes.iter().position(|&byte| byte == b'\n').unwrap();
    let reply = json::read(&bytes[..line], 1 << 20, 16, true).unwrap().as_record().unwrap().clone();
    match reply.get("failure").and_then(Value::as_record) {
        Some(failure) => Err(failure.get("message").unwrap().text()),
        None => Ok(reply),
    }
}

fn composed(base: &str, name: &str, definition: &str) -> String {
    let layer = record([
        ("id", "custom".into()),
        ("official", false.into()),
        ("components", record([(name, definition.into())])),
        ("versions", record([])),
    ]);
    let request = record([
        ("operation", "compose".into()),
        ("source", base.into()),
        ("protectedBase", base.into()),
        ("contracts", record([])),
        ("layers", Value::list(vec![layer])),
        ("checking", true.into()),
    ]);
    let reply = asked(request, definition).unwrap();
    let composition = reply.get("composition").and_then(Value::as_record).unwrap();
    assert_eq!(composition.get("failures"), Some(&record([])));
    composition.get("prelude").unwrap().text()
}

fn appended(base: &str, definition: &str) -> Result<(String, Value), String> {
    let request = record([("operation", "prepare".into()), ("source", base.into()), ("append", definition.into())]);
    let reply = asked(request, "")?;
    Ok((reply.get("text").unwrap().text(), reply.get("families").unwrap().clone()))
}

#[test]
fn build_inputs_include_core_and_transitive_family_dependencies_in_declaration_order() {
    let core = "component Core() { Required() }";
    let required = "component Required() { Text(\"needed\") }\n";
    let unused = "component Unused() { Text(\"unused\") }";
    let first = "component First() { Second() }";
    let second = "component Second() { First() }\n";
    let source = format!("{core}\n//@family base family\n{required}\n//@family unused\n{unused}\n//@family first \n{first}\n//@family second\n{second}");
    let prelude = Prelude::parse(&source).unwrap();
    assert_eq!(prelude.families_referencing(["Text(\"plain\")"]), [("base family", required)]);
    assert_eq!(
        prelude.families_referencing(["Text(\"plain\")", "First() Second()"]),
        [("base family", required), ("first ", first), ("second", second)]
    );
}

#[test]
fn a_change_reaches_every_caller_also_in_a_circle_and_not_another_spelling() {
    let spaces = " ".repeat(1 << 20);
    let calls = "func a() { b() }\nfunc b() { a(); c() }\nfunc c() { title }";
    let base = format!("{spaces}\nlet title = \"café\"\n{calls}\n//@family 🐈\ncomponent Card() {{ Text(a()) }}");
    assert_eq!(Prelude::sources(&base).nth(1).unwrap().0, "🐈");
    let after = base.replace('é', "e\u{301}").replace("func c() { title }", "  ");
    let (changed, reaching) = Prelude::changes(&base, &after);
    assert_eq!(changed, BTreeSet::from(["c"]));
    assert_eq!(reaching, BTreeSet::from(["Card", "a", "b", "c"]));

    let base = bundle("component ChatBubble(text) { HStack { Card(title: text); StarBadge(count: 2) } }", STARS);
    let starred = composed(&base, "StarBadge", STAR);
    assert_eq!(Prelude::changes(&base, &starred), (BTreeSet::from(["StarBadge"]), BTreeSet::from(["ChatBubble", "StarBadge"])));
    let narrow = base.replace("pageInset = 20", "pageInset = 16");
    assert_eq!(Prelude::changes(&base, &narrow), (BTreeSet::from(["pageInset"]), BTreeSet::from(["Card", "ChatBubble", "pageInset"])));
    assert_eq!(Prelude::changes(&base, &base), (BTreeSet::new(), BTreeSet::new()));
}

#[test]
fn the_text_with_its_families_is_one_document() {
    let text = bundle(CHAT, STARS);
    assert_eq!(Prelude::sources(&text).collect::<Vec<_>>(), [("", CORE), ("chat", CHAT), ("stars", STARS)]);
    assert_eq!(Prelude::declared(STARS).collect::<Vec<_>>(), ["starInk", "StarBadge"]);
    let whole = text.replace("//@family ", "// ");
    assert_eq!(built("StarBadge(count: 3)", &text).unwrap(), built("StarBadge(count: 3)", &whole).unwrap());
}

#[test]
fn a_tab_between_a_family_declaration_keyword_and_its_name_is_whitespace() {
    let caption = "let \twordOfTab = \"tab\"\nfunc\tcaptionOfTab() = wordOfTab";
    let card = "component\t TabCard() { Text(captionOfTab()) }";
    let text = format!("//@family caption\n{caption}\n//@family card\n{card}\n//@family unused\ncomponent Unused() {{ Text(unknownName) }}");
    let wanted = built("Text(\"tab\")", "").unwrap();
    assert!(built(&format!("{caption}\n{card}\nTabCard()"), "").is_ok());
    let direct = "component\t TabCard() { Text(\"tab\") }";
    assert_eq!(built("TabCard()", direct).unwrap(), wanted);
    assert_eq!(built("TabCard()", &format!("//@family card\n{direct}")).unwrap(), wanted);
    assert_eq!(built("TabCard()", &text).unwrap(), wanted);
    let prelude = Prelude::parse(&text).unwrap();
    assert_eq!(prelude.families_referencing(["TabCard()"]).iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["caption", "card"]);
    assert_eq!(Prelude::declared(caption).collect::<Vec<_>>(), ["wordOfTab", "captionOfTab"]);
    assert_eq!(Prelude::declared(card).collect::<Vec<_>>(), ["TabCard"]);
    assert_eq!(Prelude::declared("  let inner = 1\n\tlet other = 2").count(), 0);
}

#[test]
fn unicode_spaces_separate_family_declarations_from_their_names() {
    let card = "component\u{a0}Card() { Text(\"hello\") }";
    let expected = built("Card()", card).unwrap();
    assert_eq!(built("Card()", &format!("//@family cards\r\n{card}")).unwrap(), expected);
    assert_eq!(Prelude::declared(card).collect::<Vec<_>>(), ["Card"]);
}

#[test]
fn comments_do_not_supply_the_name_of_a_family_declaration() {
    for gap in [" /* shared */ ", "/* first *//* second */"] {
        let card = format!("component{gap}Card() {{ Text(\"hello\") }}");
        let expected = built("Card()", &card).unwrap();
        assert_eq!(built("Card()", &format!("//@family cards\n{card}")).unwrap(), expected);
        assert_eq!(Prelude::declared(&card).collect::<Vec<_>>(), ["Card"]);
    }
}

#[test]
fn the_words_of_a_text_are_its_names() {
    let many: Vec<_> = (0..9000).map(|n| format!("Row{}({n}, k{}: .id{n})", n * 7919 % 5000, n % 13)).collect();
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (spaced, joined) = (many.join(" "), many.concat());
    let texts =
        ["", "a", "9", "12px", "0x1F_a", "_a1 a1_ __", "Row(a: 12px,b:0x1F)Row", "caf\u{e9}s \u{430}b\u{430}", "x\0y\n\nz", &spaced, &joined];
    for text in texts {
        let names: BTreeSet<_> = text.split(|c| !part(c)).filter(|word| word.starts_with(|c: char| !c.is_ascii_digit())).collect();
        assert_eq!(Prelude::identifiers(text).collect::<BTreeSet<_>>(), names);
        assert_eq!(Prelude::identifiers(text).count(), names.len());
    }
    assert_eq!(Prelude::identifiers(&"one ".repeat(500)).collect::<Vec<_>>(), ["one"]);
}

#[test]
fn a_component_of_a_skin_takes_its_place_inside_its_family() {
    let text = composed(&bundle(CHAT, STARS), "StarBadge", STAR);
    let parts: Vec<_> = Prelude::sources(&text).collect();
    assert_eq!(parts[..2], [("", CORE), ("chat", CHAT)]);
    assert_eq!(parts[2], ("stars", format!("{STARS}\n{STAR}\n").as_str()));
    assert_eq!(built("StarBadge(count: 1)", &text).unwrap(), built("Text(\"★\")", "").unwrap());
    let card = "component Card(title) { Text(\"y\") }";
    assert_eq!(composed(CORE, "Card", card), format!("{CORE}\n{card}\n"));
}

#[test]
fn an_appended_definition_joins_its_family() {
    let base = bundle(CHAT, STARS);
    let star = "component StarBadge(count) { HStack { Text(\"★\"); ChatBubble(text: \"in\") } }";
    let (text, _) = appended(&base, star).unwrap();
    assert_eq!(built("StarBadge(count: 1)", &text).unwrap(), built("StarBadge(count: 1)", &composed(&base, "StarBadge", star)).unwrap());
    let ink = "type StarInk { tone: string }";
    let (typed, families) = appended(&text, ink).unwrap();
    assert_eq!(families, Value::list(vec!["chat".into(), "stars".into()]));
    assert!(appended(&typed, ink).is_err());

    let names = |text: &str, used: &[&str]| -> Vec<String> {
        let prelude = Prelude::parse(text).unwrap();
        prelude.families_referencing(used.iter().copied()).into_iter().map(|(name, _)| name.into()).collect()
    };
    let (first, _) = appended(&base, "component Counter { StarBadge(count: 1) }").unwrap();
    let (second, _) = appended(&first, "component Entry { ChatBubble(text: \"Hi\") }").unwrap();
    assert!(names(&base, &[]).is_empty());
    assert_eq!(names(&first, &[]), ["stars"]);
    assert_eq!(names(&second, &[]), ["chat", "stars"]);
    assert_eq!(names(&first, &["ChatBubble(text: \"Hi\")"]), ["chat", "stars"]);
    built("VStack { Entry(); Counter() }", &second).unwrap();

    let sums = "func base(n) = n + 1\n//@family sums\nfunc total(n) = base(n) + 10\ncomponent Sum() { Text(\"\\(total(1)) \\(added(2))\") }";
    built("Sum()", sums).unwrap_err();
    for (added, expected) in [("func added(n) = base(n) * 2", "12 6"), ("func added(n) = n\nfunc base(n) = n + 3", "14 2")] {
        let (text, _) = appended(sums, added).unwrap();
        assert_eq!(built("Sum()", &text).unwrap(), built(&format!("Text(\"{expected}\")"), "").unwrap());
    }
}

#[test]
fn a_new_definition_reaches_existing_callers_and_invalidates_their_cache() {
    use loom_compiler::changes::prelude_cache::{Build, Changes, Found, PreludeCache, Screen};

    let base = "component Outer() { Inner() }\ncomponent Inner() { Added() }";
    let after = format!("{base}\ncomponent Added() {{ Text(\"new\") }}");
    assert_eq!(
        Prelude::changes(base, &after),
        (BTreeSet::from(["Added"]), BTreeSet::from(["Added", "Inner", "Outer"]))
    );
    let cache = PreludeCache::new(
        Build { abi: "abi-1".into(), version: 3, trust: 2, refuses_sensitive: false },
        None,
        None,
        None,
    );
    let screen = Screen { id: "screen", source: "Outer()", folder: "", prelude: "p", keeps_sensitive: false };
    assert!(matches!(cache.find(&screen, Changes::Between { base, prelude: &after }), Found::Nothing { .. }));
}
