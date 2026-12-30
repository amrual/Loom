use loom_code_editor::{Access, DocEntry};
use loom_compiler::language::entries::Entry;
use loom_tools::{Record, Value, editor_window::*};
use std::rc::Rc;

fn string(text: &str) -> Value {
    Value::string(text)
}

fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Record(Record::from_pairs(
        fields
            .into_iter()
            .map(|(key, value)| (Rc::from(key), value)),
    ))
}

// EditorWindowPortableTests

#[test]
fn literal_prefix_truncates_lists_and_sorted_records() {
    let list = Value::list(vec![string("alpha"), Value::Int(2)]);
    assert_eq!(literal_prefix(&list, 12), "[\"alpha\", 2]");
    assert_eq!(literal_prefix(&list, 5), "[\"alp");
    let fields = record(vec![("b", Value::Int(2)), ("a", string("x"))]);
    assert_eq!(literal_prefix(&fields, 14), "[\"a\": \"x\", \"b\"");
    assert_eq!(literal_prefix(&Value::Int(42), 0), "");
}

#[test]
fn literal_prefix_reads_the_editor_window_packets() {
    let list = b"LPI1\x06\x02\0\0\0\x05\x05\0\0\0alpha\x03\x02\0\0\0\0\0\0\0";
    let fields = b"LPI1\x07\x02\0\0\0\x01\0\0\0a\x05\x01\0\0\0x\x01\0\0\0b\x03\x02\0\0\0\0\0\0\0";
    for (packet, limit, expected) in [
        (list.as_slice(), 12, "[\"alpha\", 2]"),
        (list.as_slice(), 5, "[\"alp"),
        (fields.as_slice(), 14, "[\"a\": \"x\", \"b\""),
        (b"LPI1\x03\x2a\0\0\0\0\0\0\0".as_slice(), 0, ""),
    ] {
        assert_eq!(
            packet_literal(packet, limit).as_deref(),
            Some(expected.as_bytes())
        );
    }
}

fn check_cuts(value: &Value, limits: impl IntoIterator<Item = usize>) {
    let full = literal(value);
    for limit in limits {
        let expected = loom_strings::characters(&full)
            .take(limit)
            .collect::<String>();
        assert_eq!(
            literal_prefix(value, limit as i64),
            expected,
            "limit {limit}"
        );
    }
}

fn every_cut(value: Value) {
    check_cuts(
        &value,
        0..=loom_strings::characters(&literal(&value)).count() + 1,
    );
}

#[test]
fn every_cut_in_nested_literals_matches_the_full_text() {
    let entries = vec![
        Value::Null,
        Value::Bool(true),
        Value::Int(i64::MIN),
        Value::Double(-0.0),
        Value::list(vec![]),
        record(vec![]),
        string("quotes \" and \\ and \n and \r\n"),
        Value::list(vec![record(vec![("text", string("a 👩🏽‍🚀 b"))])]),
        record(vec![
            (
                "z",
                Value::list(vec![Value::Bool(false), string("Cafe\u{301}")]),
            ),
            ("a\"b", string("\u{301}\u{600}")),
        ]),
    ];
    let count = Value::Int(entries.len() as i64);
    let list = Value::list(entries);
    every_cut(list.clone());
    every_cut(record(vec![("items", list), ("count", count)]));
}

#[test]
fn store_and_source_limits_count_characters_across_nested_values() {
    let items = Value::list(
        (0..150)
            .map(|i| {
                record(vec![
                    ("label", string(&format!("e\u{301} 🌿 👩🏽‍🚀 \n{i}"))),
                    ("index", Value::Int(i)),
                ])
            })
            .collect(),
    );
    for value in [
        items.clone(),
        record(vec![("a", items.clone()), ("b", Value::Null)]),
        Value::list(vec![items.clone(), items.clone()]),
        string(&"🏳️‍🌈\\\"\n".repeat(160)),
        Value::list((0..250).map(Value::Int).collect()),
        record(vec![(&"e\u{301}".repeat(300), items)]),
    ] {
        check_cuts(&value, [1, 2, 89, 90, 91, 279, 280, 281, 399, 400, 401]);
    }
}

#[test]
fn long_graphemes_at_all_three_panel_limits() {
    let item = format!("a{}", "\u{301}".repeat(4096));
    let list = Value::list(vec![string(&item); 80]);
    assert_eq!(loom_strings::characters(&literal(&list)).count(), 400);
    check_cuts(&list, [89, 90, 91, 279, 280, 281, 399, 400, 401]);
    check_cuts(&record(vec![(&item, list)]), [90, 280, 400]);
    for limit in [90, 280, 400] {
        let prefix = "x".repeat(limit - 3);
        let value = Value::list(vec![string(&format!("{prefix}{item}z"))]);
        check_cuts(&value, [limit - 1, limit, limit + 1]);
    }
}

#[test]
fn quoted_keys_and_values_keep_their_grapheme_boundaries() {
    let parts = [
        "\u{301}",
        "\u{600}",
        "\u{301}key\u{600}",
        "\u{200D}",
        "\r\n",
        "🇦",
        "👩🏽‍🚀",
        "\\\"\n",
    ];
    every_cut(Value::list(
        parts
            .iter()
            .map(|key| record(vec![(key, string(key))]))
            .collect(),
    ));
}

#[test]
fn hex_parsing_and_formatting_match_editor_rules() {
    assert_eq!(
        parse_hex("#12AB34"),
        Some(ColorValue::with_alpha(0x12AB34, 1.0))
    );
    let alpha = parse_hex("#12AB3480").unwrap();
    assert_eq!(alpha.hex, 0x12AB34);
    assert!((alpha.alpha - 128.0 / 255.0).abs() < 1e-6);
    assert_eq!(parse_hex("12AB34"), None);
    assert_eq!(parse_hex("#1234"), None);
    assert_eq!(parse_hex("#ZZZZZZ"), None);

    assert_eq!(format_hex(1.0, 0.0, 0.5, 1.0), "#FF0080");
    assert_eq!(format_hex(1.0, 0.0, 0.5, 0.996), "#FF0080");
    assert_eq!(format_hex(1.0, 0.0, 0.5, 0.5), "#FF0080 (50%)");
    assert_eq!(format_hex(-0.2, 1.5, 0.0, 1.0), "#00FF00");
}

#[test]
fn chrome_palette_contains_light_and_dark_tokens() {
    let dark = chrome_colors(true);
    let light = chrome_colors(false);
    assert_eq!(dark.len(), 37);
    assert_eq!(light.len(), 37);
    assert_eq!(dark["background"], chrome_background(true));
    assert_eq!(light["background"], chrome_background(false));
    assert_eq!(dark["accent"], accent(true));
    assert_eq!(light["accent"], accent(false));
    assert_eq!(dark["gutter"], gutter_background(true));
    assert_eq!(light["currentLine"], current_line(false));
}

// LibraryBrowserDocumentTests

fn entry(name: &str, kind: &str, access: Option<Access>) -> BrowserEntry {
    BrowserEntry {
        doc: DocEntry {
            name: name.into(),
            kind: kind.into(),
            parameters: vec![],
            return_type: None,
            access,
            permission: None,
            summary: format!("{name} summary"),
            ..DocEntry::default()
        },
        qualified_name: name.into(),
        insert_template: None,
    }
}

#[test]
fn browser_rows_tell_headers_from_entries() {
    let header = |library: Option<&str>, imported| Row::Header {
        title: "Feed".into(),
        count: 1,
        imported,
        library_name: library.map(Into::into),
    };
    assert_eq!(
        header(Some("Feed"), true).badge(),
        Some(Badge {
            text: "imported".into(),
            tint: Tint::Green,
        })
    );
    assert_eq!(header(Some("Feed"), false).badge(), None);
    assert_eq!(header(None, true).badge(), None);

    let mut load = entry("load", "pure", None);
    load.doc.summary = "Loads rows".into();
    load.qualified_name = "feed.load".into();
    let row = Row::Entry {
        entry: load,
        library_name: Some("Feed".into()),
        imported: true,
    };
    assert_eq!(row.badge(), None);
    assert_eq!(
        [header(None, false).is_header(), row.is_header()],
        [true, false]
    );
    assert_eq!(insert_title(None), "Insert");
    assert_eq!(insert_title(Some("Feed")), "Insert + import Feed");
}

#[test]
fn a_filter_without_a_tab_keeps_the_chosen_tab() {
    let mut browser = LibraryBrowserState::default();
    assert_eq!(browser.filter_tab(), Some(0));
    assert!(!browser.clear_search());
    assert!(browser.select_filter(2));
    assert_eq!(browser.filter, Filter::Prelude);
    assert!(!browser.select_filter(-1));
    assert!(!browser.select_filter(FILTER_TABS.len() as i64));
    browser.filter = Filter::Timers;
    assert_eq!(browser.filter_tab(), None);
    browser.query = "load".into();
    assert!(browser.clear_search());
    assert_eq!(browser.filter, Filter::All);
    assert_eq!(browser.query, "");
}

fn section(
    title: &str,
    library: Option<&str>,
    imported: bool,
    items: Vec<BrowserEntry>,
) -> Section {
    Section {
        title: title.into(),
        library_name: library.map(Into::into),
        imported,
        items,
    }
}

fn document_rows(names: &[&str]) -> Vec<Section> {
    let rows = names
        .iter()
        .map(|name| entry(name, "state", None))
        .collect();
    vec![section("Document", None, false, rows)]
}

fn sections(_: &str, _: &str, filter: Filter) -> Vec<Section> {
    match filter {
        Filter::All => document_rows(&["probeLeft", "probeRight"]),
        Filter::Libraries => vec![section(
            "sample",
            Some("sample"),
            false,
            vec![entry("group.call", "pure", None)],
        )],
        _ => vec![],
    }
}

fn page(entry: &BrowserEntry) -> DocPage {
    DocPage {
        title: entry.qualified_name.clone(),
        kind: Badge {
            text: entry.doc.kind.clone(),
            tint: tint_of_kind(&entry.doc.kind),
        },
        trust: None,
        category: String::new(),
        signature: String::new(),
        body: entry.doc.summary.clone(),
        parameters: None,
        returns: None,
        example: None,
        snippet: None,
    }
}

fn model() -> LibraryBrowserState {
    let mut model = LibraryBrowserState::with_source(
        "state probeLeft = 1\nstate probeRight = 2\nText(probeLeft)",
    );
    model.reload(false, false, None, sections);
    model
}

fn value_of(values: &[(&'static str, Value)], name: &str) -> Value {
    values
        .iter()
        .find(|(key, _)| *key == name)
        .unwrap()
        .1
        .clone()
}

#[test]
fn reloading_the_same_rows_keeps_selection_and_respects_the_resolver() {
    let mut browser = model();
    let right = browser.find_row("probeRight", None).unwrap();
    let pinned = browser.selection_at(right).unwrap().0;
    assert!(!browser.reload(true, false, Some(&pinned), sections));
    assert_eq!(browser.selected().unwrap().0, pinned);
    browser.has_module_resolver = true;
    assert!(browser.reload(true, false, Some(&pinned), sections));
    assert_eq!(browser.selected().unwrap().0, pinned);
}

#[test]
fn inserted_modifiers_have_one_dot_at_a_utf16_offset() {
    loom_tools::docs::catalog::with(|catalog| {
        let mut modifiers = 0;
        let mut text = None;
        for value in &catalog.entries {
            let item = Entry::bundled(value);
            let mut row = entry(&item.name, item.kind, None);
            row.insert_template = item.insert;
            if item.kind == "modifier" {
                modifiers += 1;
                for source in ["Text(\"🍓\")", "Text(\"🍓\")."] {
                    let inserted = snippet(&row, source, source.encode_utf16().count());
                    assert!(
                        format!("{source}{inserted}")
                            .starts_with(&format!("Text(\"🍓\").{}", item.name)),
                        "{inserted}"
                    );
                }
            } else if item.kind == "view" && item.name == "Text" {
                text = Some(row);
            }
        }
        assert!(modifiers > 0);
        let text = text.unwrap();
        assert_eq!(snippet(&text, "", 0), text.insert_template.unwrap());
    });
}

#[test]
fn pending_source_refresh_keeps_the_pin_and_reads_only_the_latest_source() {
    let mut browser =
        LibraryBrowserState::with_source("state pinned = 1\nstate previous = 2\nText(pinned)");
    browser.reload(false, false, None, |_, _, _| {
        document_rows(&["pinned", "previous"])
    });
    let pinned = browser.selected().unwrap().0;
    let previous = browser
        .selection_at(browser.find_row("previous", None).unwrap())
        .unwrap()
        .0;
    browser.source = "state pinned = 1\nstate temporary = 2\nText(pinned)".into();
    browser.source = "state pinned = 1\nstate latest = 2\nText(pinned)".into();
    assert_eq!(browser.visible_entry_names(), ["pinned", "previous"]);
    let latest = |source: &str, _: &str, _: Filter| {
        assert_eq!(source, "state pinned = 1\nstate latest = 2\nText(pinned)");
        document_rows(&["pinned", "latest"])
    };
    assert!(browser.reload(true, true, Some(&pinned), latest));
    assert_eq!(browser.visible_entry_names(), ["pinned", "latest"]);
    assert_eq!(browser.selected().unwrap().0.qualified_name, "pinned");
    assert!(
        browser
            .insertion(&previous, browser.find_row("latest", None).unwrap())
            .is_none()
    );
    assert!(browser.selection_at(-1).is_none());
    assert!(browser.selection_at(browser.rows().len() as i64).is_none());
    assert!(browser.reload(true, true, Some(&pinned), latest));
}

#[test]
fn importing_a_library_keeps_identity_and_changes_the_import_decision() {
    let mut browser = LibraryBrowserState::default();
    browser.filter = Filter::Libraries;
    let rows = |imported| {
        let mut item = entry("group.publicCall", "pure", None);
        item.qualified_name = "sample.group.publicCall".into();
        vec![section(
            "sample · group",
            Some("sample"),
            imported,
            vec![item],
        )]
    };
    browser.reload(false, false, None, |_, _, _| rows(false));
    assert_eq!(browser.rows().len(), 2);
    assert_eq!(
        browser.rows()[0],
        Row::Header {
            title: "sample · group".into(),
            count: 1,
            imported: false,
            library_name: Some("sample".into()),
        }
    );
    assert!(browser.selection_at(0).is_none());
    let requested = browser.selected().unwrap().0;
    assert_eq!(requested.qualified_name, "sample.group.publicCall");
    let row = browser.selected_row();
    assert_eq!(
        browser.find_row(&requested.doc.name, Some(&requested.doc.kind)),
        Some(row)
    );
    assert_eq!(
        browser.insertion(&requested, row).unwrap().1.as_deref(),
        Some("sample")
    );
    browser.reload(false, true, Some(&requested), |_, _, _| rows(true));
    assert_eq!(
        browser.insertion(&requested, browser.selected_row()),
        Some((requested, None))
    );
}

#[test]
fn selection_skips_headers_and_double_click_inserts() {
    let mut model = model();
    let entries: Vec<i64> = (0..model.rows().len() as i64)
        .filter(|&row| !model.rows()[row as usize].is_header())
        .collect();
    assert_eq!(model.selected_row(), entries[0]);
    assert_eq!(
        model.handle("select", &[Value::Int(entries[1])], false, sections),
        Outcome::Changed
    );
    assert_eq!(model.selected().unwrap().0.doc.name, "probeRight");
    let Outcome::Insert { entry, .. } = model.handle("insert", &[], false, sections) else {
        panic!("no insertion")
    };
    assert_eq!(entry.doc.name, "probeRight");
    assert_eq!(
        model.handle("select", &[Value::Int(0)], false, sections),
        Outcome::None
    );
    assert_eq!(model.selected_row(), entries[1]);
}

#[test]
fn search_tabs_and_close_drive_the_model() {
    let mut model = model();
    assert_eq!(
        model.handle("query", &[string("probeR")], false, |_, query, filter| {
            assert_eq!((query, filter), ("probeR", Filter::All));
            document_rows(&["probeRight"])
        }),
        Outcome::Changed
    );
    assert_eq!(model.visible_entry_names(), ["probeRight"]);
    assert_eq!(
        value_of(&model.list_values(false), "countText"),
        string("1 items")
    );
    for (index, tab) in FILTER_TABS.iter().enumerate() {
        model.handle("filter", &[Value::Int(index as i64)], false, sections);
        assert_eq!(model.filter, tab.1);
    }
    assert_eq!(model.handle("close", &[], false, sections), Outcome::Close);
}

#[test]
fn insert_names_a_missing_import_and_is_off_without_a_selection() {
    let mut model = model();
    model.filter = Filter::Libraries;
    model.reload(false, false, None, sections);
    assert_eq!(
        value_of(&model.document_values(false, page), "insertTitle"),
        string("Insert + import sample")
    );
    let Outcome::Insert { missing_import, .. } = model.handle("insert", &[], false, sections)
    else {
        panic!("no import")
    };
    assert_eq!(missing_import.as_deref(), Some("sample"));
    assert_eq!(
        model.handle(
            "query",
            &[string("nothing has this name")],
            false,
            |_, query, filter| {
                assert_eq!(
                    (query, filter),
                    ("nothing has this name", Filter::Libraries)
                );
                vec![]
            }
        ),
        Outcome::Changed
    );
    let values = model.document_values(false, page);
    assert_eq!(value_of(&values, "detail"), Value::Null);
    assert_eq!(value_of(&values, "insertEnabled"), Value::Bool(false));
    assert_eq!(model.handle("insert", &[], false, sections), Outcome::None);
}

#[test]
fn dark_changes_the_colours() {
    let model = model();
    for (dark, plate) in [(false, "#F7F7F8"), (true, "#141E28")] {
        assert_eq!(
            value_of(&model.document_values(dark, page), "plate"),
            string(plate)
        );
    }
}

// EditorTreeModelTests

fn tree() -> (Rc<Element>, Rc<Element>, Rc<Element>) {
    let root = Element::new("vstack", "");
    let branch = Element::new("vstack", "");
    let selected = Element::new("text", "selected");
    Element::add_child(&root, &branch);
    Element::add_child(&branch, &selected);
    (root, branch, selected)
}

#[test]
fn refresh_uses_root_generation_and_viewport() {
    let root = Element::new("vstack", "");
    let mut model = EditorTreeModel::new();
    assert_eq!(
        model.reload(Some(&root), Some(1), || true),
        Reload::Hierarchy
    );
    assert!(Rc::ptr_eq(
        &model.initial_expansion(Some(&root)).unwrap(),
        &root
    ));
    assert_eq!(model.reload(Some(&root), Some(1), || true), Reload::Cells);
    assert_eq!(
        model.reload(Some(&root), Some(1), || false),
        Reload::Hierarchy
    );
    assert!(model.initial_expansion(Some(&root)).is_none());

    assert_eq!(
        model.reload(Some(&root), Some(2), || true),
        Reload::Hierarchy
    );
    assert!(model.initial_expansion(Some(&root)).is_none());

    let replacement = Element::new("vstack", "");
    assert_eq!(
        model.reload(Some(&replacement), Some(2), || true),
        Reload::Hierarchy
    );
    assert!(Rc::ptr_eq(
        &model.initial_expansion(Some(&replacement)).unwrap(),
        &replacement
    ));
}

#[test]
fn selection_follows_the_attached_element_and_its_ancestors() {
    let (root, branch, selected) = tree();
    assert_eq!(label(&selected), "text #selected");
    let parents = ancestors(&selected);
    assert!(
        parents.len() == 2 && Rc::ptr_eq(&parents[0], &root) && Rc::ptr_eq(&parents[1], &branch)
    );
    assert!(Rc::ptr_eq(
        &retained_selection(Some(&selected), Some(&root)).unwrap(),
        &selected
    ));
    assert!(Rc::ptr_eq(
        &retained_selection(Some(&root), Some(&root)).unwrap(),
        &root
    ));

    Element::detach(&selected);
    assert!(retained_selection(Some(&selected), Some(&root)).is_none());
}

#[test]
fn rows_use_preorder_with_an_exact_limit_and_shared_flags() {
    let root = Element::new("vstack", "");
    let first = Element::with("text", "first", true, true, None);
    let nested_row = Element::new("hstack", "");
    let nested = Element::new("text", "nested");
    let last = Element::new("text", "last");
    Element::add_child(&root, &first);
    Element::add_child(&root, &nested_row);
    Element::add_child(&nested_row, &nested);
    Element::add_child(&root, &last);
    let found = rows(&root, 4, |element, index, depth| {
        (element.clone(), index, depth)
    });
    let labels: Vec<_> = found.iter().map(|row| label(&row.0)).collect();
    assert_eq!(labels, ["vstack", "text #first", "hstack", "text #nested"]);
    assert_eq!(
        found.iter().map(|row| row.1).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(
        found.iter().map(|row| row.2).collect::<Vec<_>>(),
        [0, 1, 1, 2]
    );
    assert!(rows(&root, 0, |element, _, _| element.clone()).is_empty());

    first.set_rendered(false);
    assert_eq!(flags(&first), "hidden");
    nested.set_rendered(false);
    assert_eq!(flags(&nested), "culled");
    nested.set_rendered(true);
    assert_eq!(flags(&nested), "");
    assert_eq!(
        flags(&Element::with("list", "", false, true, Some(500))),
        "lazy 500"
    );
    assert_eq!(
        flags(&Element::with("list", "", true, false, Some(3))),
        "hidden lazy 3"
    );
}

#[test]
fn the_expanded_root_is_held_weakly() {
    let mut model = EditorTreeModel::new();
    let root = Element::new("vstack", "");
    model.initial_expansion(Some(&root));
    drop(root);
    // The root of the Swift model is `weak`: with no root and none expanded the two are the same.
    assert_eq!(model.reload(None, Some(1), || true), Reload::Hierarchy);
    assert_eq!(model.reload(None, Some(1), || true), Reload::Cells);
}
