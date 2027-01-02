mod common;

use common::*;
use loom_compiler::{Node, NodeKind, Options, PropKey, Trust, Value, libraries::Libraries};

const UNSUPPORTED: &str = "Document uses unsupported views, timers or exceeds its complexity budget";
const SETS: [&str; 3] = ["plugin", "pluginBackground", "overlay"];

fn reason(set: &str, document: &loom_compiler::Document) -> String {
    refusal(set, document).map(|refusal| refusal.reason).unwrap_or_default()
}

fn compiled(source: &str) -> loom_compiler::Document {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document
}

fn action(body: &str) -> loom_compiler::Document {
    compiled(&format!("state n = 0\nVStack {{ Text(\"\\(n)\").onTap {{\n{body}\n}} }}"))
}

fn steps(count: usize) -> String {
    "n = n + 1\n".repeat(count)
}

#[test]
fn a_block_holds_128_operations() {
    for set in SETS {
        for (count, expected) in [(128, ""), (129, UNSUPPORTED)] {
            let steps = steps(count);
            assert_eq!(reason(set, &action(&steps)), expected, "{set} flat {count}");
            assert_eq!(reason(set, &action(&format!("animate(0.2) {{\n{steps}}}"))), expected, "{set} animate {count}");
            assert_eq!(reason(set, &action(&format!("if n > 0 {{\n{steps}}}"))), expected, "{set} if {count}");
            let otherwise = format!("if n > 0 {{ n = 0 }} else {{\n{steps}}}");
            assert_eq!(reason(set, &action(&otherwise)), expected, "{set} else {count}");
        }
    }
}

#[test]
fn a_background_entry_starts_no_timer() {
    for body in ["after(1) { n = 1 }", "animate(0.2) { after(1) { n = 1 } }", "if n > 0 { after(1) { n = 1 } }"] {
        let document = action(body);
        assert_eq!(reason("plugin", &document), "", "{body}");
        assert_eq!(reason("overlay", &document), "", "{body}");
        assert_eq!(reason("pluginBackground", &document), UNSUPPORTED, "{body}");
    }
}

#[test]
fn a_timer_body_holds_128_operations() {
    for set in ["plugin", "overlay"] {
        for (count, expected) in [(128, ""), (129, UNSUPPORTED)] {
            let steps = steps(count);
            assert_eq!(reason(set, &action(&format!("after(1) {{\n{steps}}}"))), expected, "{set} timer {count}");
            assert_eq!(
                reason(set, &action(&format!("after(1) {{ animate(0.2) {{\n{steps}}} }}"))),
                expected,
                "{set} timer animate {count}"
            );
            assert_eq!(
                reason(set, &action(&format!("after(1) {{ if n > 0 {{\n{steps}}} }}"))),
                expected,
                "{set} timer if {count}"
            );
            assert_eq!(
                reason(set, &action(&format!("after(1) {{ after(1) {{\n{steps}}} }}"))),
                expected,
                "{set} nested timer {count}"
            );
        }
    }
}

#[test]
fn no_compiled_vector_paths() {
    let mut document = compiled(r#"Svg("<svg viewBox='0 0 2 2'><path d='M0 0L2 2Z'/></svg>")"#);
    assert!(!document.vectors().is_empty());
    for node in &mut document.nodes {
        *node = Node::new(NodeKind::Text, vec![], node.children.clone());
    }
    for set in SETS {
        assert_eq!(reason(set, &document), UNSUPPORTED, "{set}");
    }
}

#[test]
fn first_values_of_the_state_stay_within_512_kib() {
    let held = |bytes: usize| {
        let mut document = action("n = 1");
        document.state[0].initial = Value::string(&"a".repeat(bytes));
        document
    };
    for set in SETS {
        assert_eq!(reason(set, &held(512 * 1024 - 32)), "", "{set}");
        assert_eq!(reason(set, &held(512 * 1024 - 31)), UNSUPPORTED, "{set}");
    }
}

#[test]
fn views_and_overlay_limits_answer_first() {
    let mut media = action(&steps(129));
    media.nodes.push(node(NodeKind::Media));
    for set in SETS {
        assert!(reason(set, &media).starts_with("Media is one of"), "{set}");
    }
    let mut shaders = action(&steps(129));
    shaders.nodes.extend((0..3).map(|_| with(NodeKind::Rect, PropKey::Shader, Value::string("plasma"))));
    assert_eq!(reason("overlay", &shaders), "Overlays use at most 2 views with .shader");
}

#[test]
fn a_page_over_these_limits_is_over_budget_and_a_forbidden_view_is_not() {
    let over = |set: &str, document: &loom_compiler::Document| refusal(set, document).map(|refusal| refusal.over_budget);
    let long = action(&steps(129));
    for set in SETS {
        assert_eq!(over(set, &long), Some(true), "{set}");
    }
    assert_eq!(over("pluginBackground", &action("after(1) { n = 1 }")), Some(true));
    let mut media = long;
    media.nodes.push(node(NodeKind::Media));
    for set in SETS {
        assert_eq!(over(set, &media), Some(false), "{set}");
    }
}
