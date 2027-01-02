#![forbid(unsafe_code)]
use loom_tools::{
    Value,
    elements::query::{DEFAULT_SPACING, composite, contrast, find, validate},
    json,
    protocol::Fields,
    runner::{Fonts, drive::query},
};
use std::{fs, process::Command};

const ROWS: &str = r##"[
{"kind":"vstack","id":"page","depth":0,"frame":[0,0,200,100],"visible":true},
{"kind":"text","id":"title","depth":1,"frame":[10,10,80,20],"text":"Clip me","visible":true,
 "style":{"foreground":"#2481CC","opacity":0.5},"measurement":{"truncated":true},"components":["Header@12"]},
{"kind":"button","path":"0.1","depth":1,"frame":[70,20,60,24],"text":"Send","visible":true,"disabled":true,"clippedBy":["mask"]},
{"kind":"text","id":"label","depth":2,"frame":[75,24,40,16],"text":"Send","visible":true},
{"kind":"text","id":"terms","depth":0,"text":"Terms and Conditions"},
{"kind":"text","id":"sum","depth":0,"text":"a=b, 5 > 3"},
{"kind":"text","id":"street","depth":0,"text":"Stra\u00dfe caf\u00e9"}
]"##;

fn rows() -> Vec<Value> {
    json::parse(ROWS).unwrap().as_list().unwrap().to_vec()
}

#[test]
fn selectors_read_geometry_ancestry_style_and_state() {
    let rows = rows();
    let page = Value::Record(find(&rows[..4], "kind=text", 2000).unwrap());
    let ids: Vec<_> = page.field("matches").as_list().unwrap().iter().map(|row| row.string("id")).collect();
    assert_eq!(ids, [Some("title"), Some("label")]);
    for (selector, expected) in [
        ("kind=text", &["title", "label", "terms", "sum", "street"][..]),
        ("kind=text and width>0", &["title", "label"][..]),
        ("kind=text and truncated", &["title"]),
        ("ancestor=page and width<=60", &["0.1", "label"]),
        ("x=0x0p1024 and width>0x1.4p6", &["page"]),
        ("parent=button", &["label"]),
        ("component=Header", &["title"]),
        ("overlaps=title", &["0.1"]),
        ("color=#2481ccff", &["title"]),
        ("style.opacity=0.5", &["title"]),
        ("text~SEND", &["0.1", "label"]),
        ("text~nDiTiOnS", &["terms"]),
        ("text~Sending", &[]),
        ("state.disabled", &["0.1"]),
        ("clipped and kind!=text", &["0.1"]),
        ("y >= 20 and x < 75", &["0.1"]),
        ("role=heading", &[]),
        ("text=\"Terms and Conditions\"", &["terms"]),
        (
            "kind=text and text~\"terms and cond\" and id=terms",
            &["terms"],
        ),
        ("text~\"a=b\"", &["sum"]),
        ("text~\"5 > 3\" and kind=text", &["sum"]),
        ("text~STRASSE", &["street"]),
        ("text~\"CAFE\u{301}\"", &["street"]),
        ("text~cafe", &[]),
        ("text~\"\"", &[]),
    ] {
        let answer = Value::Record(find(&rows, selector, 2000).unwrap());
        let matches = answer.field("matches").as_list().unwrap();
        let name = |row: &Value| row.string("id").or(row.string("path")).unwrap().to_owned();
        let names = matches.iter().map(name).collect::<Vec<_>>();
        assert_eq!(names, expected, "{selector}");
        assert_eq!(answer.integer("count"), Some(expected.len() as i64));
        assert_eq!(answer.field("more"), &Value::Bool(false));
    }
}

#[test]
fn component_selectors_match_equivalent_names_at_call_sites() {
    let rows = json::parse(
        r#"[{"depth":0,"id":"first","components":["Café@page.loom:2:10"]},
            {"depth":1,"id":"caption"},
            {"depth":0,"id":"second","components":["Cafe\u0301@page.loom:3:10"]},
            {"depth":0,"id":"other","components":["Caféteria@page.loom:4:10"]}]"#,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    for (selector, expected) in [
        ("component=Cafe\u{301}", &["first", "second"][..]),
        ("component=Café", &["first", "second"]),
        ("component!=Cafe\u{301}", &["caption", "other"]),
        ("component=Cafe\u{301}@page.loom:2:10", &["first"]),
        ("component=Cafe", &[]),
        ("parent=Cafe\u{301}", &["caption"]),
        ("ancestor=Cafe\u{301}", &["caption"]),
    ] {
        let result = Value::Record(find(rows, selector, 2000).unwrap());
        let matches = result.field("matches").as_list().unwrap();
        let ids = matches
            .iter()
            .map(|row| row.string("id").unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected, "{selector}");
        assert_eq!(result.integer("count"), Some(expected.len() as i64));
    }
}

#[test]
fn wrong_selectors_are_named() {
    let rows = rows();
    let many = ["visible"; 17].join(" and ");
    for (selector, expected) in [
        ("unknown", "Unknown selector unknown"),
        ("kind=text and unknown", "Unknown selector unknown"),
        ("width=wide", "Expected a number after width"),
        ("width~10", "Expected a number after width"),
        ("kind<text", "Unsupported comparison kind<text"),
        ("id=a=b", "Invalid comparison id=a=b"),
        (&many, "Selector too long"),
    ] {
        assert_eq!(find(&rows, selector, 2000).unwrap_err(), expected);
    }
}

#[test]
fn matches_over_the_token_limit_are_only_counted() {
    let row = |y: i64| format!(r#"{{"kind":"text","frame":[0,{y},10,10],"text":"Row {y}"}}"#);
    let rows = (0..400).map(row).collect::<Vec<_>>().join(",");
    let rows = json::parse(&format!("[{rows}]")).unwrap();
    let answer = Value::Record(find(rows.as_list().unwrap(), "kind=text", 256).unwrap());
    let shown = answer.field("matches").as_list().unwrap().len();
    assert_eq!(answer.integer("count"), Some(400));
    assert_eq!(answer.field("more"), &Value::Bool(true));
    assert_eq!(shown, 13);
    assert!(json::printed(answer.field("matches")).len() <= 256 * 3);
}

#[test]
fn query_finds_the_elements_of_a_played_page() {
    let root = std::env::temp_dir().join(format!("loom-query-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let page = root.join("page.loom");
    let source = r#"state open = false
component Badge(title) { Text(title).lineLimit(1).frame(width: 40) }
VStack(spacing: 4) {
    Badge(title: "One and two")
    Button("Go") { open = true }.id("go")
    if open { Rect().width(30).height(20).opacity(0.5).id("box") }
}
"#;
    fs::write(&page, source).unwrap();
    let mock = r#"{"scenarios":{"open":{"actions":[{"tap":"go"}]}}}"#;
    fs::write(page.with_extension("mock.json"), mock).unwrap();
    let ask = |words: &[&str]| {
        let page = page.to_str().unwrap();
        let words = [page].into_iter().chain(words.iter().copied());
        let words = words.map(str::to_owned);
        query(&words.collect::<Vec<_>>(), Fonts::Fixed)
    };
    assert_eq!(
        ask(&["component=Badge and truncated"]).unwrap(),
        r#"{"count":1,"matches":[{"components":["Badge@page.loom:4:5"],"frame":[180,326,40,16],"kind":"text","measurement":{"availableWidth":40,"fullWidth":77,"lines":1,"truncated":true},"path":"@0.0","source":"page.loom:2:26","text":"One and two"}],"more":false}"#
    );
    assert_eq!(
        ask(&["style.opacity=0.5"]).unwrap(),
        r#"{"count":0,"matches":[],"more":false}"#
    );
    assert_eq!(
        ask(&[
            "style.opacity=0.5",
            "--scenario",
            "open",
            "--width",
            "200",
            "--json"
        ])
        .unwrap(),
        r#"{"count":1,"matches":[{"frame":[85,366,30,20],"id":"box","kind":"rect","path":"@0.2.0","source":"page.loom:6:15"}],"more":false,"ok":true}"#
    );
    for (words, expected) in [
        (&["none", "--tokens", "x"][..], "--tokens takes an integer"),
        (&["none", "--width", "0"], "width must be 1...4096"),
        (&["none"], "Unknown selector none"),
        (
            &[],
            "wrong number of arguments for loomc query. Run loomc help.",
        ),
    ] {
        assert_eq!(ask(words).unwrap_err(), expected);
    }
    for (selector, expected) in [
        ("none", "Unknown selector none\n"),
        ("none\n", "Unknown selector none\n"),
        ("none\r\n", "Unknown selector none\r\n\n"),
    ] {
        let mut tools = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
        let done = tools.arg("query").arg(&page).arg(selector).output();
        assert_eq!(String::from_utf8_lossy(&done.unwrap().stderr), expected);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn query_finds_text_in_the_documented_recipes() {
    let recipes = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Sources/LoomCompiler/Docs/recipes");
    for name in ["chat", "media", "profile"] {
        let file = recipes.join(format!("{name}.recipe.loom"));
        let args = [file.to_str().unwrap(), "kind=text"].map(str::to_owned);
        let output = query(&args, Fonts::Fixed).unwrap();
        assert!(json::parse(&output).unwrap().integer("count").unwrap() > 0, "{name}");
    }
}

#[test]
fn layout_rules_and_overlaps_validate_element_rows() {
    let rows = json::parse(
        r##"[
            {"kind":"vstack","depth":0,"frame":[0,0,100,80],"layout":{"align":"leading","spacing":13},"visible":true},
            {"kind":"text","depth":1,"frame":[1,5,50,14],"style":{"foreground":"#999999FF"},"measurement":{"truncated":true},"visible":true},
            {"kind":"text","depth":1,"frame":[7,8,50,18],"visible":true,"tappable":true,"clippedBy":["mask"]}
        ]"##,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    let area = [5., 0., 90., 80.];
    let issues = validate(rows, area, false, &DEFAULT_SPACING);
    let mut rules: Vec<_> = issues
        .iter()
        .filter_map(|issue| issue.string("rule"))
        .collect();
    rules.sort_unstable();
    rules.dedup();
    assert_eq!(
        rules,
        [
            "alignment",
            "clipping",
            "contrast",
            "overflow",
            "overlap",
            "spacing",
            "target",
            "truncation",
        ]
    );
    let dark_issues = validate(rows, area, true, &DEFAULT_SPACING);
    assert!(!dark_issues.iter().any(|issue| issue.string("rule") == Some("contrast")));
    assert_eq!(find(rows, "overlaps", 2000).unwrap().get("count"), Some(&Value::Int(2)));
}

#[test]
fn contrast_composites_translucent_layers_and_respects_font_thresholds() {
    let rows = json::parse(
        r##"[
            {"kind":"vstack","depth":0,"frame":[0,0,100,40],"style":{"background":"#000000"},"visible":true},
            {"kind":"text","depth":1,"frame":[0,0,50,20],"style":{"foreground":"#FFFFFF","background":"#FFFFFF80"},"visible":true},
            {"kind":"text","depth":1,"frame":[0,20,50,20],"style":{"foreground":"#FFFFFF","background":"#FFFFFF80","font":"System 24"},"visible":true}
        ]"##,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    assert_eq!(composite([255, 255, 255, 128], [0, 0, 0, 255]), [128, 128, 128, 255]);
    let ratio = contrast(rows, 1, [255, 255, 255, 255]).unwrap();
    assert!((ratio - 3.95).abs() < 0.01, "{ratio}");
    assert_eq!(contrast(rows, 0, [255, 255, 255, 255]), None);
    let issues = validate(rows, [0., 0., 100., 40.], false, &DEFAULT_SPACING);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].string("rule"), Some("contrast"));
    assert_eq!(issues[0].string("detail"), Some("3.95 below 4.5"));
}

#[test]
fn field_insets_scrolling_and_incomplete_rows_are_validated() {
    let rows = json::parse(
        r##"[
            {"kind":"scroll","id":"sc","depth":0,"frame":[0,0,100,50],"visible":true},
            {"kind":"textField","id":"field","depth":1,"frame":[10,0,80,30],"visible":true,"clippedBy":["viewport","scroll@1"],"more":true}
        ]"##,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    let issues = validate(rows, [0., 0., 100., 50.], false, &DEFAULT_SPACING);
    let rules: Vec<_> = issues
        .iter()
        .filter_map(|issue| issue.string("rule"))
        .collect();
    assert_eq!(rules, ["incomplete"]);

    let skewed = json::parse(
        r##"[
            {"kind":"textField","id":"field","depth":0,"frame":[12,0,80,30],"visible":true}
        ]"##,
    )
    .unwrap();
    let issues = validate(skewed.as_list().unwrap(), [0., 0., 100., 50.], false, &DEFAULT_SPACING);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].string("rule"), Some("fieldInsets"));
    assert_eq!(
        issues[0].string("detail"),
        Some("Single field has 12.0 pt left and 8.0 pt right")
    );
}

#[test]
fn quoted_values_keep_the_word_and_operators() {
    let rows = json::parse(
        r#"[
            {"kind":"text","depth":0,"id":"terms","text":"Terms and Conditions"},
            {"kind":"text","depth":0,"id":"sum","text":"a=b, 5 > 3"},
            {"kind":"text","depth":0,"id":"title","text":"Hello \"you\""},
            {"kind":"button","depth":0,"id":"and","text":"Terms"}
        ]"#,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    for (selector, expected) in [
        ("text=\"Terms and Conditions\"", &["terms"][..]),
        ("kind=text and text~\"terms and cond\" and id=terms", &["terms"]),
        ("text~\"a=b\"", &["sum"]),
        ("text~\"5 > 3\" and kind=text", &["sum"]),
        ("text~Terms and kind!=text", &["and"]),
        ("text=\"Terms\" and kind=button", &["and"]),
        (r#"text=Hello "you""#, &["title"]),
        (r#"text="Hello "you"""#, &["title"]),
        (r#"id=title and text!=Hello "you""#, &[]),
        (r#"text~"Terms"""#, &[]),
        (r#"text=Terms""#, &[]),
        (r#"text="Terms"#, &[]),
    ] {
        let answer = Value::Record(find(rows, selector, 2000).unwrap());
        let ids: Vec<_> = answer
            .field("matches")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(|row| row.string("id"))
            .collect();
        assert_eq!(ids, expected, "{selector}");
    }
    assert!(find(rows, "kind=text and unknown", 2000).is_err());
}
