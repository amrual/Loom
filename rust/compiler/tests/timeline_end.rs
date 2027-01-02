#![forbid(unsafe_code)]

use loom_compiler::{Options, Prelude, Trust, compile, compile_with_performance_checks, libraries::Libraries};
use std::path::Path;

const START: &str = "these keyframes end at";

fn options(libraries: &Libraries) -> Options<'_> {
    Options { trust: Trust::App, prelude: None, libraries, resolver: None, source_id: None, lints: true, pixels: false }
}

fn warnings(source: &str, prelude: Option<&str>) -> Vec<(u32, String)> {
    let libraries = Libraries::standard();
    let prelude = prelude.map(|text| Prelude::parse(text).unwrap());
    let options = Options { prelude: prelude.as_ref(), ..options(&libraries) };
    let plain = compile(source, &options).unwrap();
    let checked = compile_with_performance_checks(source, &options).unwrap();
    assert_eq!(plain.document.encoded().unwrap(), checked.document.encoded().unwrap());
    assert!(!plain.warnings.iter().any(|warning| warning.message.starts_with(START)));
    let found = checked.warnings.iter().filter(|warning| warning.message.starts_with(START));
    found.map(|warning| (warning.line, warning.message.clone())).collect()
}

fn lines(source: &str, prelude: Option<&str>) -> Vec<u32> {
    warnings(source, prelude).into_iter().map(|(line, _)| line).collect()
}

fn view(modifiers: &str) -> String {
    format!("state on = false\nstate run = 0\nstate shown = 1\nVStack {{\n    Text(\"Saved\")\n        {modifiers}\n}}")
}

#[test]
fn timeline_ends_match_the_resting_view_or_offer_its_modifier() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    for (modifiers, repair) in [
        (".keyframes(scale: [1, 1.4], duration: 0.2)", Some(".scale(1.4)")),
        (".keyframes(x: [0, 300], duration: 0.2)", Some(".offset(x: 300)")),
        (".offset(y: 12).keyframes(y: [12, -8], duration: 0.2)", Some(".offset(y: -8)")),
        (".keyframes(rotation: [0, 45], duration: 0.2)", Some(".rotation(45)")),
        (".keyframes(blur: [0, 6], duration: 0.2)", Some(".blur(6)")),
        (".opacity(0).keyframes(opacity: [0, 1], duration: 0.2)", Some(".opacity(1)")),
        (".keyframes(opacity: [0, 1], duration: 0.2, autoreverse: true)", Some(".opacity(0)")),
        (".keyframes(opacity: [1, 0], duration: 0.2, repeat: 3)", Some(".opacity(0)")),
        (".keyframes(opacity: [shown, 0], duration: 0.2)", Some(".opacity(0)")),
        (".opacity(0).keyframes(opacity: [1, 0], duration: 0.2)", None),
        (".keyframes(opacity: [1, 0], duration: 0.2).opacity(0)", None),
        (".keyframes(opacity: [0, 1], duration: 0.2, curve: \"easeOut\")", None),
        (".keyframes(opacity: on ? [0, 1] : [], duration: 0.2, restart: run)", None),
        (
            ".keyframes(scale: [1, 1.14, 1], times: [0, 0.45, 1], curves: [\"easeOut\", \"easeInOut\"], duration: 0.4)",
            None,
        ),
        (".keyframes(rotation: [0, 360], duration: 0.4)", None),
        (".keyframes(rotation: [0, -15, 15, 0], duration: 0.4)", None),
        (".offset(x: 40).keyframes(x: [0, 40], duration: 0.4)", None),
        (".keyframes(x: [100, 0], y: [20, 0], duration: 0.4)", None),
        (".keyframes(opacity: [1, 0], duration: 0.4, autoreverse: true)", None),
        (".keyframes(opacity: [1, 0.3], duration: 1, repeat: true)", None),
        (".keyframes(opacity: [1, 0.3], duration: 1, repeat: on)", None),
        (".keyframes(y: [-130, -26], duration: 0.7, repeat: true, curve: \"linear\")", None),
        (".keyframes(opacity: [1, 0.3], duration: 1, repeat: 1.5)", None),
        (".keyframes(opacity: [1, 0], duration: 1, autoreverse: on)", None),
        (".keyframes(opacity: [1, 0], duration: 1).scrub(by: shown)", None),
        (".keyframes(opacity: [1, shown], duration: 1)", None),
        (".keyframes(opacity: map([1, 0], v => v * shown), duration: 1)", None),
        (".opacity(shown).keyframes(opacity: [1, 0], duration: 1)", None),
        (".opacity(on ? 0 : 1).keyframes(opacity: on ? [1, 1, 0] : [], times: [0, 0.625, 1], duration: 0.4)", None),
        (".opacity(0).keyframes(opacity: [1, 0], scale: [1, 0.4, 0.12], y: [0, -20], duration: 0.4)", None),
        (".opacity(shown).keyframes(scale: [1, 2], duration: 0.4)", None),
        (".hidden(on).keyframes(scale: [1, 2], duration: 0.4)", None),
        (".keyframes(shadowOpacity: [0, 0.9, 0], duration: 0.4)", None),
        (".keyframes(opacity: [1], duration: 0.4)", None),
        (".keyframes(opacity: on ? shown : nil, duration: 0.4)", None),
        (".keyframes(opacity: on ? [1, 0] : [], duration: 0.2)", Some(".opacity(condition ? 0 : 1)")),
    ] {
        let source = format!(
            "state on = false\nstate run = 0\nstate shown = 1\nVStack {{\n    Text(\"Saved\")\n        {modifiers}\n}}"
        );
        let plain = compile(&source, &options).unwrap();
        let checked = compile_with_performance_checks(&source, &options).unwrap();
        assert_eq!(plain.document.encoded().unwrap(), checked.document.encoded().unwrap());
        assert!(!plain.warnings.iter().any(|w| w.message.starts_with("these keyframes end at")));
        let found: Vec<_> =
            checked.warnings.iter().filter(|w| w.message.starts_with("these keyframes end at")).collect();
        if let Some(repair) = repair {
            assert_eq!(found.len(), 1, "{modifiers}");
            assert_eq!(found[0].line, 6);
            assert!(found[0].message.contains(repair), "{modifiers}");
        } else {
            assert!(found.is_empty(), "{modifiers}");
        }
    }
}

#[test]
fn a_fade_out_without_its_last_opacity_warns_at_the_keyframes() {
    let found = warnings(&view(".keyframes(opacity: [1, 0], duration: 0.2, restart: run)"), None);
    let message = "these keyframes end at opacity 0, but the view itself has opacity 1, so the view is visible again as soon as they end. Add .opacity(0) to the view (the keyframes play as before) (loom docs specialised)";
    assert_eq!(found, [(6, message.to_string())]);
}

#[test]
fn every_track_that_ends_away_from_the_view_warns_until_its_modifier_is_added() {
    for (modifiers, fix) in [
        (".keyframes(scale: [1, 1.4], duration: 0.2)", ".scale(1.4)"),
        (".keyframes(x: [0, 300], duration: 0.2)", ".offset(x: 300)"),
        (".offset(y: 12).keyframes(y: [12, -8], duration: 0.2)", ".offset(y: -8)"),
        (".keyframes(rotation: [0, 45], duration: 0.2)", ".rotation(45)"),
        (".keyframes(blur: [0, 6], duration: 0.2)", ".blur(6)"),
        (".opacity(0).keyframes(opacity: [0, 1], duration: 0.2)", ".opacity(1)"),
        (".keyframes(opacity: [0, 1], duration: 0.2, autoreverse: true)", ".opacity(0)"),
        (".keyframes(opacity: [1, 0], duration: 0.2, repeat: 3)", ".opacity(0)"),
        (".keyframes(opacity: [shown, 0], duration: 0.2)", ".opacity(0)"),
    ] {
        let found = warnings(&view(modifiers), None);
        assert_eq!(found.len(), 1, "{modifiers}");
        assert!(found[0].1.contains(&format!("Add {fix} to the view")), "{modifiers}: {found:?}");
        let rest = modifiers.replace(".opacity(0).key", ".key").replace(".offset(y: 12)", "");
        assert_eq!(warnings(&view(&format!("{fix}{rest}")), None).len(), 0, "{modifiers}");
    }
}

#[test]
fn a_computed_last_value_that_misses_the_view_offers_both_repairs() {
    let source = "func settle(t) = 0.9 + 0.1 * (1 - pow(2.718281828459045, 0 - 2 * t))\nVStack { Text(\"Code\").keyframes(scale: map(range(31), k => settle(k / 60)), duration: 0.5) }";
    let message = "these keyframes end at scale 0.963, but the view itself has scale 1, so the view jumps as soon as they end. Add .scale(0.963) to the view (the keyframes play as before) or end them at 1 (loom docs specialised)";
    let found = warnings(source, None);
    assert_eq!(found.into_iter().map(|(_, message)| message).collect::<Vec<String>>(), [message]);
    assert_eq!(warnings(&source.replace("duration: 0.5", "duration: 0.5, repeat: true"), None).len(), 0);
}

#[test]
fn a_timeline_that_runs_only_at_times_asks_for_the_same_condition() {
    let found = warnings(&view(".keyframes(opacity: on ? [1, 0] : [], duration: 0.2)"), None);
    assert_eq!(found.len(), 1);
    assert!(found[0].1.contains(".opacity(condition ? 0 : 1)"));
    assert_eq!(
        warnings(&view(".opacity(on ? 0 : 1).keyframes(opacity: on ? [1, 0] : [], duration: 0.2)"), None).len(),
        0
    );
}

#[test]
fn a_short_circuit_in_the_other_branch_keeps_the_earlier_timeline_end() {
    let found = warnings(
        "state on = false\nstate fallback = nil\nVStack {\n    Text(\"Saved\")\n        .keyframes(opacity: on ? [1, 0] : (fallback ?? [1, 1]), duration: 0.2)\n}",
        None,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, 5);
    assert!(found[0].1.contains(".opacity(condition ? 0 : 1)"), "{found:?}");
    let safe = warnings(
        "state on = false\nstate fallback = nil\nVStack {\n    Text(\"Saved\")\n        .keyframes(opacity: on ? [1, 1] : (fallback ?? [1, 1]), duration: 0.2)\n}",
        None,
    );
    assert!(safe.is_empty(), "{safe:?}");
}

#[test]
fn a_component_call_warns_at_the_modifier_of_the_document_and_the_prelude_stays_quiet() {
    let prelude = "component Badge(t) { Text(t).padding(4) }\ncomponent Ghost(t) { Text(t).keyframes(opacity: [1, 0], duration: 0.2) }\ncomponent Hidden(t, alpha = 1) { Text(t).opacity(alpha) }";
    let badge = "VStack {\n    Badge(t: \"a\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}";
    assert_eq!(lines(badge, Some(prelude)), [3]);
    assert_eq!(warnings("VStack { Ghost(t: \"a\") }", Some(prelude)).len(), 0);
    let hidden = "VStack { Hidden(t: \"a\", alpha: 0).keyframes(opacity: [1, 0], duration: 0.2) }";
    assert_eq!(warnings(hidden, Some(prelude)).len(), 0);
}

#[test]
fn a_component_used_twice_warns_once() {
    let source = "component Ghost(t) { Text(t).keyframes(opacity: [1, 0], duration: 0.2) }\nVStack { Ghost(t: \"a\"); Ghost(t: \"b\") }";
    assert_eq!(lines(source, None), [1]);
}

#[test]
fn keyframes_of_the_call_replace_those_of_the_component() {
    let page = |inner: &str, outer: &str| {
        format!(
            "component Pulse(t) {{ Text(t).keyframes({inner}, duration: 0.2) }}\nVStack {{\n    Pulse(t: \"a\").keyframes({outer}, duration: 0.2)\n}}"
        )
    };
    assert_eq!(lines(&page("scale: [1, 1.2, 1]", "opacity: [1, 0]"), None), [3]);
    assert_eq!(lines(&page("opacity: [1, 0]", "scale: [1, 1.2]"), None), [3]);
    assert_eq!(warnings(&page("opacity: [1, 0]", "scale: [1, 1.2, 1]"), None).len(), 0);
}

#[test]
fn keyframes_of_the_prelude_over_those_of_the_document_stay_quiet() {
    let prelude = "component Holder() { content }\ncomponent Fade() { Holder { content }.keyframes(opacity: [1, 0], duration: 0.2) }\ncomponent Plain() { Holder { content }.padding(4) }";
    let source = "VStack { Fade { Text(\"a\").keyframes(scale: [1, 1.2, 1], duration: 0.2) } }";
    assert_eq!(warnings(source, Some(prelude)).len(), 0);
    let open = source.replace("1.2, 1]", "1.2]");
    assert_eq!(warnings(&open, Some(prelude)).len(), 0);
    assert_eq!(warnings(&open.replace("Fade", "Plain"), Some(prelude)).len(), 1);
}

#[test]
fn every_use_of_a_repeated_component_is_checked() {
    let card = "component Card() { VStack { Text(\"a\"); Text(\"b\"); Text(\"c\") }.keyframes(opacity: [1, 0], duration: 0.2) }\n";
    let page = |body: &str| format!("{card}{body}");
    assert_eq!(lines(&page("VStack { Card().opacity(0); Card() }"), None), [1]);
    assert_eq!(lines(&page("VStack { Card().keyframes(scale: [1, 1.2, 1], duration: 0.2); Card() }"), None), [1]);
    let fourth = "VStack {\n    Card().opacity(0)\n    Card().keyframes(scale: [1, 1.2], duration: 0.2)\n}";
    assert_eq!(lines(&page(fourth), None), [4]);
    assert_eq!(warnings(&page("VStack { Card().opacity(0); Card().opacity(0) }"), None).len(), 0);
}

#[test]
fn views_that_show_nothing_stay_quiet() {
    for body in [
        "Spacer().frame(width: 0, height: 0).keyframes(opacity: [1, 0], y: [0, -5], duration: 0.28).id(\"motion\")",
        "ZStack {}.id(\"dismiss\").keyframes(opacity: on ? [1, 0] : [], duration: 0.2)",
        "ZStack { Text(\"a\").keyframes(scale: [1, 0], duration: 0.2) }.opacity(on ? 1 : 0)",
        "ZStack { Text(\"a\").keyframes(scale: [1, 0], duration: 0.2) }.opacity(0).keyframes(opacity: [1, 0], duration: 0.2)",
    ] {
        assert_eq!(warnings(&format!("state on = false\nVStack {{ {body} }}"), None).len(), 0, "{body}");
    }
    let card =
        "VStack { ZStack {}.frame(width: 9, height: 9).background(.card).keyframes(opacity: [1, 0], duration: 0.2) }";
    assert_eq!(warnings(card, None).len(), 1);
}

fn documents(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            documents(&path, found);
        } else if name.ends_with(".loom") && !name.ends_with(".test.loom") {
            found.push(path);
        }
    }
}

#[test]
fn documents_of_the_repository_stay_quiet() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let libraries = Libraries::standard();
    let mut timelines = 0;
    for folder in ["Sources", "Devkit", "Tests"] {
        let mut found = Vec::new();
        documents(&root.join(folder), &mut found);
        for file in found {
            let Ok(source) = std::fs::read_to_string(&file) else {
                continue;
            };
            if !source.contains(".keyframes(") {
                continue;
            }
            let Ok(checked) = compile_with_performance_checks(&source, &options(&libraries)) else {
                continue;
            };
            timelines += source.split(".keyframes(").count() - 1;
            let ends: Vec<&str> = checked
                .warnings
                .iter()
                .map(|warning| warning.message.as_str())
                .filter(|message| message.starts_with(START))
                .collect();
            assert!(ends.is_empty(), "{}: {ends:?}", file.display());
        }
    }
    assert!(timelines >= 6, "{timelines}");
}
