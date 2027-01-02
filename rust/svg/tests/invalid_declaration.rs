#![forbid(unsafe_code)]

use loom_svg::{Limits, compile};

fn encoded(attrs: &str, css: &str) -> Vec<u8> {
    let svg = format!(
        "<svg viewBox='0 0 100 100'><style>{css}</style><path d='M10 10H60V60' {attrs}/>\
         <path d='M0 0H9V9'/></svg>"
    );
    compile(&svg, &Limits::APP)
        .unwrap()
        .vector
        .encoded()
        .to_vec()
}

const DECLARATIONS: [(&str, &str, &str); 24] = [
    ("stroke-width", "3", "bogus"),
    ("stroke-width", "3", "-2"),
    ("stroke-linecap", "round", "bogus"),
    ("stroke-linejoin", "round", "bogus"),
    ("stroke-miterlimit", "7", "bogus"),
    ("stroke-miterlimit", "7", ".5"),
    ("stroke-dasharray", "4 2", "bogus"),
    ("stroke-dasharray", "4 2", "4 -2"),
    ("stroke-dasharray", "4 2", "4,,2"),
    ("stroke-dashoffset", "3", "bogus"),
    ("stroke-opacity", ".5", "bogus"),
    ("fill-opacity", ".5", "bogus"),
    ("opacity", ".5", "bogus"),
    ("fill-rule", "evenodd", "bogus"),
    ("paint-order", "stroke", "stroke stroke"),
    ("visibility", "hidden", "bogus"),
    ("display", "none", "bogus"),
    ("display", "none", "block bogus"),
    ("display", "none", "none block"),
    ("display", "none", "inline block"),
    ("display", "none", "flex grid"),
    ("display", "none", "inline inline"),
    ("display", "none", "list-item flex"),
    ("display", "none", ""),
];

fn dashed(name: &str) -> &'static str {
    if name == "stroke-dasharray" {
        "stroke='red'"
    } else {
        "stroke='red' stroke-dasharray='5'"
    }
}

fn plain(name: &str, good: &str) -> Vec<u8> {
    encoded(&format!("{} {name}='{good}'", dashed(name)), "")
}

#[test]
fn an_invalid_inline_declaration_keeps_the_attribute() {
    for (name, good, bad) in DECLARATIONS {
        let attrs = format!("{} {name}='{good}' style='{name}:{bad}'", dashed(name));
        assert_eq!(encoded(&attrs, ""), plain(name, good), "{name}: {bad}");
    }
}

#[test]
fn an_invalid_inline_declaration_keeps_the_one_before_it() {
    for (name, good, bad) in DECLARATIONS {
        let attrs = format!("{} style='{name}:{good};{name}:{bad}'", dashed(name));
        assert_eq!(encoded(&attrs, ""), plain(name, good), "{name}: {bad}");
    }
}

#[test]
fn an_invalid_rule_keeps_the_rule_before_it() {
    for (name, good, bad) in DECLARATIONS {
        let attrs = format!("class='a' {}", dashed(name));
        let css = format!(".a{{{name}:{good}}}path.a{{{name}:{bad}!important}}");
        assert_eq!(encoded(&attrs, &css), plain(name, good), "{name}: {bad}");
    }
}

#[test]
fn a_valid_declaration_still_wins() {
    for (name, good, later) in [
        ("stroke-width", "3", "10%"),
        ("stroke-width", "3", ".5em"),
        ("stroke-linecap", "round", "SQUARE"),
        ("stroke-dasharray", "4 2", "none"),
        ("stroke-dasharray", "4 2", "1px, 10%"),
        ("stroke-dashoffset", "3", "-2px"),
        ("stroke-miterlimit", "7", "3"),
        ("opacity", ".5", "20%"),
        ("fill-rule", "evenodd", "nonzero"),
        ("paint-order", "stroke", "normal"),
        ("visibility", "hidden", "visible"),
        ("display", "none", "inline flow-root"),
        ("display", "none", "GRID block"),
        ("display", "none", "list-item flow-root inline"),
        ("display", "none", "inline table"),
        ("display", "none", "initial"),
    ] {
        let attrs = format!("{} {name}='{good}' style='{name}:{later}'", dashed(name));
        assert_eq!(encoded(&attrs, ""), plain(name, later), "{name}: {later}");
    }
}

#[test]
fn an_unset_linejoin_takes_the_inherited_one() {
    let drawing = |attrs: &str| {
        let svg = format!(
            "<svg viewBox='0 0 100 100'><g stroke='red' stroke-linejoin='bevel'>\
             <path d='M10 10H60V60' {attrs}/></g></svg>"
        );
        compile(&svg, &Limits::APP)
            .unwrap()
            .vector
            .encoded()
            .to_vec()
    };
    assert_eq!(
        drawing("stroke-linejoin='round' style='stroke-linejoin:unset'"),
        drawing("")
    );
}

#[test]
fn empty_comma_components_with_crlf_are_rejected_in_stroke_dasharray() {
    let base = plain("stroke-dasharray", "4 2");
    for bad in ["\r\n,4", "4,\r\n,2", "4,\r\n"] {
        let css = format!(".a{{stroke-dasharray:4 2}}path.a{{stroke-dasharray:{bad}!important}}");
        assert_eq!(encoded("class='a' stroke='red'", &css), base, "css {bad:?}");
        let escaped = bad.replace("\r\n", "&#13;&#10;");
        let attr = format!("stroke='red' stroke-dasharray='4 2' style='stroke-dasharray:{escaped}'");
        assert_eq!(encoded(&attr, ""), base, "inline {bad:?}");
        let svg = format!(
            "<svg viewBox='0 0 100 100'><g stroke='red' stroke-dasharray='4 2'>\
             <path d='M10 10H60V60' stroke-dasharray='{escaped}'/></g></svg>"
        );
        let expected = compile(
            "<svg viewBox='0 0 100 100'><g stroke='red' stroke-dasharray='4 2'>\
             <path d='M10 10H60V60'/></g></svg>",
            &Limits::APP,
        )
        .unwrap()
        .vector
        .encoded()
        .to_vec();
        assert_eq!(
            compile(&svg, &Limits::APP).unwrap().vector.encoded().to_vec(),
            expected,
            "attr {bad:?}"
        );
    }
}
