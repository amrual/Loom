use super::*;
use crate::page::stage::Stage;
use loom_runtime::session::Input;

const PHOTO: &str = r#"Media("photo").frame(width: 200, height: 120).id("photo")"#;
const ALL: u64 = IN_SCROLLS | LIFTS | MEDIA_FOLLOWS;

fn block(id: &str, x: i32, y: i32) -> String {
    format!(r#"Rect().frame(width: 40, height: 18).offset(x: {x}, y: {y}).id("{id}")"#)
}

fn open(source: &str) -> Stage {
    let mut stage = Stage::open(source);
    stage.size = [400.; 2];
    stage.place();
    stage
}

fn scrolled(state: &str, content: &str) -> Stage {
    open(&format!(r#"{state}
        ScrollView {{ {content} }}.frame(width: 400, height: 400).id("scroll")"#))
}

fn mark(stage: &Stage) {
    let photo = [InstanceId(stage.identity("photo"))];
    stage.page(|live| hosted(&mut live.page, &mut live.raised, ALL, &photo, &photo)).unwrap();
}

fn marks(stage: &Stage, names: &[&'static str]) -> Vec<&'static str> {
    names.iter().copied().filter(|name| {
        let id = InstanceId(stage.identity(name));
        stage.page(|live| live.raised.marks.contains(&id))
    }).collect()
}

fn count(stage: &Stage) -> usize {
    stage.page(|live| live.raised.marks.len())
}

fn stays(stage: &Stage, name: &str) -> bool {
    let at = stage.instance(name);
    stage.page(|live| {
        let page = live.page.snapshot().unwrap();
        stays_over_media(&page, &page.session.values(), &Tree::new(&page), at)
    })
}

#[test]
fn content_declared_after_media_is_marked_where_it_covers_the_media() {
    let stage = scrolled("", &format!(
        r#"ZStack(alignment: .topLeading) {{
            {}
            {PHOTO}
            {}
            {}
            {}.hidden()
            ZStack {{ Rect().frame(width: 10, height: 10).id("dot") }}.id("badge")
        }}"#,
        block("behind", 0, 0), block("pill", 150, 90), block("beside", 201, 0), block("hidden", 0, 0),
    ));
    mark(&stage);
    assert_eq!(marks(&stage, &["behind", "photo", "pill", "beside", "hidden", "badge", "dot"]), ["pill", "badge"]);
}

#[test]
fn the_media_is_compared_where_its_offsets_put_it() {
    let stage = scrolled("", &format!(
        r#"ZStack(alignment: .topLeading) {{
            ZStack(alignment: .topLeading) {{ {PHOTO}.offset(x: 100) }}.offset(x: 60, y: 40)
            {}
            {}
            {}
            {}
        }}"#,
        block("left", 119, 60), block("above", 170, 21), block("inside", 121, 23), block("right", 361, 60),
    ));
    mark(&stage);
    assert_eq!(marks(&stage, &["left", "above", "inside", "right"]), ["inside"]);
}

#[test]
fn the_media_is_followed_through_the_frames_around_it() {
    let stage = scrolled("", &format!(
        r#"ZStack(alignment: .topLeading) {{
            VStack(spacing: 0, alignment: .leading) {{ Rect().frame(width: 200, height: 100); ZStack {{ {PHOTO} }} }}
            {}
            {}
        }}"#,
        block("above", 0, 40), block("inside", 0, 190),
    ));
    mark(&stage);
    assert_eq!(marks(&stage, &["above", "inside"]), ["inside"]);
}

#[test]
fn hidden_views_and_other_choices_of_a_fit_are_never_marked() {
    let stage = scrolled("", &format!("ZStack(alignment: .topLeading) {{ {PHOTO}; {}.hidden() }}", block("gone", 0, 0)));
    mark(&stage);
    assert_eq!(count(&stage), 0);
    let stage = scrolled("", &format!("ViewThatFits {{ {PHOTO}; {} }}", block("smaller", 0, 0)));
    mark(&stage);
    assert_eq!(count(&stage), 0);
}

#[test]
fn a_conditional_is_marked_by_what_it_shows() {
    let mut stage = scrolled("state shown = true", &format!(
        r#"ZStack(alignment: .topLeading) {{
            {PHOTO}
            if shown {{ {} }} else {{ {} }}
            for name in ["a", "b"] key name {{ Rect().frame(width: 10, height: 10).id(name) }}
        }}"#,
        block("first", 0, 0), block("second", 0, 0),
    ));
    mark(&stage);
    assert_eq!(marks(&stage, &["first", "a", "b"]), ["first", "a", "b"]);
    stage.set("shown", Input::Bool(false));
    stage.place();
    mark(&stage);
    assert_eq!(marks(&stage, &["second"]), ["second"]);
    assert_eq!(count(&stage), 3, "the mark of the view that is gone is dropped");
}

#[test]
fn content_before_a_later_media_is_not_marked_and_loses_its_mark() {
    let mut stage = scrolled("state late = false", &format!(
        r#"ZStack(alignment: .topLeading) {{
            {PHOTO}
            {}
            if late {{ ZStack {{ Media("late").frame(width: 20, height: 20) }}.id("holder") }}
            {}
        }}"#,
        block("middle", 0, 0), block("last", 0, 40),
    ));
    mark(&stage);
    assert_eq!(marks(&stage, &["middle", "last"]), ["middle", "last"]);
    assert!(stays(&stage, "middle"));
    stage.set("late", Input::Bool(true));
    stage.place();
    assert!(!stays(&stage, "middle"));
    assert!(stays(&stage, "last"));
    mark(&stage);
    assert_eq!(marks(&stage, &["middle", "holder", "last"]), ["last"]);
}

#[test]
fn a_transformed_ancestor_keeps_its_content_but_not_what_follows_it() {
    for modifier in [
        ".opacity(faded ? 0.5 : 1)", ".scale(faded ? 0.9 : 1)", ".scaleX(faded ? 0.9 : 1)", ".scaleY(faded ? 0.9 : 1)",
        ".pressScale(faded ? 0.95 : 1)", ".rotation(faded ? 10 : 0)",
    ] {
        let mut stage = scrolled("state faded = false", &format!(
            r#"ZStack(alignment: .topLeading) {{
                ZStack(alignment: .topLeading) {{
                    ZStack(alignment: .topLeading) {{ {PHOTO}; {} }}
                    {}
                }}{modifier}
                {}
            }}"#,
            block("near", 0, 0), block("inside", 0, 0), block("after", 0, 0),
        ));
        mark(&stage);
        assert_eq!(marks(&stage, &["near", "inside", "after"]), ["near", "inside", "after"], "{modifier}");
        stage.set("faded", Input::Bool(true));
        stage.place();
        assert_eq!(["near", "inside", "after"].map(|name| stays(&stage, name)), [false, false, true], "{modifier}");
        mark(&stage);
        assert_eq!(marks(&stage, &["near", "inside", "after"]), ["after"], "{modifier}");
    }
}

#[test]
fn marks_stay_inside_the_row_of_a_list_and_need_a_scroll_that_raises_them() {
    let content = format!(
        r#"ZStack(alignment: .topLeading) {{
            List(spacing: 0) {{ for row in [1] key row {{ ZStack(alignment: .topLeading) {{ {PHOTO}; {}; {} }} }} }}
            {}
        }}"#,
        block("one", 0, 0), block("two", 0, 0), block("outside", 0, 0),
    );
    let stage = open(&content);
    mark(&stage);
    assert_eq!(count(&stage), 0);
    let stage = scrolled("", &content);
    mark(&stage);
    assert_eq!(marks(&stage, &["one", "two", "outside"]), ["one", "two"]);
    stage.page(|live| hosted(&mut live.page, &mut live.raised, 0, &[], &[])).unwrap();
    assert_eq!(count(&stage), 0, "a host that lifts nothing has no marks");
}

#[test]
fn a_mark_is_set_once_and_only_when_something_covers_the_media() {
    let stage = scrolled("", &format!("ZStack(alignment: .topLeading) {{ {PHOTO}; {} }}", block("pill", 0, 0)));
    let scroll = [Over::Scroll(InstanceId(stage.identity("scroll")))];
    let draw = || stage.page(|live| draw_in(&mut live.page, &mut live.raised, &scroll, &[])).unwrap();
    assert!(!draw());
    mark(&stage);
    assert!(draw());
    mark(&stage);
    assert_eq!(count(&stage), 1);
    assert!(!draw(), "a marked view is not drawn again");
    let stage = scrolled("", &format!("ZStack(alignment: .topLeading) {{ {PHOTO}; {}; Spacer() }}", block("pill", 300, 0)));
    mark(&stage);
    assert_eq!(count(&stage), 0);
}

fn space(source: &str, in_lists: bool) -> &'static str {
    let stage = open(source);
    let at = stage.instance("pill");
    stage.page(|live| {
        let found = {
            let page = live.page.snapshot().unwrap();
            let own = above(&page, &page.session.values(), at).unwrap();
            assert!(own.raised);
            plane(&page, at, own.in_scroll, in_lists)
        };
        named(live, found)
    })
}

fn named(live: &mut crate::page::LivePage, found: Option<Plane>) -> &'static str {
    match found {
        None => "content",
        Some(Plane::Root) => "root",
        Some(Plane::Scroll(scroll)) => ["feed", "inner", "outer"].into_iter().find(|name| live.page.named_instance(name) == Some(scroll)).unwrap(),
    }
}

fn list(kind: &str, content: &str) -> String {
    format!("{kind} {{ for n in [1] key n {{ {content} }} }}")
}

const RAISED: &str = r#"Rect().id("pill").aboveNatives()"#;
const ASKING: &str = r#"Rect().id("pill").aboveNatives(inScroll: true)"#;

#[test]
fn content_outside_a_scroll_is_raised_over_the_screen() {
    assert_eq!(space(&format!("ZStack {{ VStack {{ {RAISED} }} }}"), true), "root");
}

#[test]
fn hosted_view_uses_only_the_nearest_vertical_scroll() {
    let stage = Stage::ready(r#"ScrollView { ScrollView { Rect().id("child") }.id("inner") }"#);
    let (child, inner) = (stage.instance("child"), stage.instance("inner"));
    stage.page(|live| {
        let page = live.page.snapshot().unwrap();
        let nearest = container(&page, child, HOSTED_FOLLOWS);
        assert_eq!(nearest, Some(inner));
        assert!(!follows_scroll(MEDIA_FOLLOWS | HOSTED_FOLLOWS, false, Some(Kind::HScroll)));
        assert!(!follows_scroll(MEDIA_FOLLOWS | HOSTED_FOLLOWS, false, None));
        assert_eq!(container(&page, child, MEDIA_FOLLOWS), None);
    });
}

#[test]
fn content_of_a_vertical_scroll_moves_with_it() {
    let rows = list("List", RAISED);
    for (source, in_lists, wanted) in [
        (format!(r#"ScrollView {{ VStack {{ {RAISED} }} }}.id("feed")"#), true, "feed"),
        (format!(r#"ScrollView {{ {rows} }}.id("feed")"#), true, "feed"),
        (format!(r#"ScrollView {{ {rows} }}.id("feed")"#), false, "content"),
        (format!("VStack {{ {rows} }}"), true, "content"),
        (format!(r#"ScrollView {{ ScrollView {{ VStack {{ {RAISED} }} }}.id("inner") }}.id("outer")"#), true, "content"),
        (format!(r#"ScrollView {{ ScrollView {{ {rows} }}.id("inner") }}.id("outer")"#), true, "content"),
        (format!(r#"ScrollView {{ {} }}.id("feed")"#, list("List", &rows)), true, "content"),
        (format!("VStack {{ {} }}", list("List", &format!(r#"ScrollView {{ VStack {{ {RAISED} }} }}.id("inner")"#))), true, "content"),
    ] {
        assert_eq!(space(&source, in_lists), wanted, "{source}");
    }
}

#[test]
fn a_horizontal_scroll_keeps_its_content_unless_it_asks_to_be_raised() {
    for (source, wanted) in [
        (format!("ScrollView(.horizontal) {{ HStack {{ {RAISED} }} }}"), "content"),
        (format!("VStack {{ {} }}", list("HList", RAISED)), "content"),
        (format!("VStack {{ {} }}", list("HList", ASKING)), "root"),
        (format!("state page = 0\nVStack {{ Pager(selection: $page) {{ VStack {{ {ASKING} }} }} }}"), "content"),
        (format!("ScrollView(.horizontal) {{ HStack {{ {ASKING} }} }}"), "root"),
        (format!(r#"ScrollView {{ ScrollView(.horizontal) {{ HStack {{ {ASKING} }} }} }}.id("feed")"#), "content"),
        (format!(r#"ScrollView(.horizontal) {{ ScrollView {{ VStack {{ {ASKING} }} }}.id("feed") }}"#), "content"),
    ] {
        assert_eq!(space(&source, true), wanted, "{source}");
    }
}

#[test]
fn a_scroll_raises_its_content_only_when_the_host_allows_it() {
    let feed = format!(r#"ScrollView {{ VStack {{ {RAISED} }} }}.id("feed")"#);
    let rows = format!(r#"ScrollView {{ {} }}.id("feed")"#, list("List", RAISED));
    for (source, host, expected) in [
        (format!("VStack {{ {RAISED} }}"), 0, "root"),
        (format!("VStack {{ {RAISED} }}"), IN_SCROLLS | MEDIA_FOLLOWS, "root"),
        (feed.clone(), 0, "content"),
        (feed.clone(), IN_SCROLLS, "content"),
        (feed.clone(), MEDIA_FOLLOWS | HOSTED_FOLLOWS, "content"),
        (feed.clone(), IN_SCROLLS | MEDIA_FOLLOWS, "feed"),
        (feed, IN_SCROLLS | HOSTED_FOLLOWS, "feed"),
        (format!("ScrollView(.horizontal) {{ VStack {{ {RAISED} }} }}"), IN_SCROLLS | MEDIA_FOLLOWS, "content"),
        (rows.clone(), IN_SCROLLS | MEDIA_FOLLOWS, "content"),
        (rows.clone(), ALL, "feed"),
        (rows, LIFTS, "content"),
    ] {
        let stage = open(&source);
        let at = stage.instance("pill");
        let found = stage.page(|live| {
            let found = {
                let page = live.page.snapshot().unwrap();
                wanted(&page, &page.session.values(), at, host, &Set::default())
            };
            let kept = hosted(&mut live.page, &mut live.raised, host, &[], &[]).unwrap().unraised;
            assert_eq!(kept.len(), usize::from(found.is_none()), "{source} {host}");
            named(live, found)
        });
        assert_eq!(found, expected, "{source} {host}");
    }
}

#[test]
fn content_over_media_needs_a_plain_scroll_that_scrolls_down() {
    let pill = r#"Rect().id("pill")"#;
    for (source, expected) in [
        (format!(r#"ScrollView {{ {} }}.id("feed")"#, list("List", pill)), "feed"),
        (format!("VStack {{ {pill} }}"), "content"),
        (format!(r#"ScrollView {{ {} }}.id("feed")"#, list("HList", pill)), "content"),
        (format!(r#"ScrollView {{ ScrollView(.horizontal) {{ HStack {{ {pill} }} }} }}.id("feed")"#), "content"),
        (format!(r#"ScrollView(.horizontal) {{ ScrollView {{ VStack {{ {pill} }} }}.id("feed") }}"#), "feed"),
        (format!(r#"ScrollView {{ ScrollView {{ VStack {{ {pill} }} }}.id("inner") }}.id("outer")"#), "inner"),
        (format!(r#"ScrollView {{ VStack {{ {pill} }} }}.id("feed").aboveNatives()"#), "content"),
        (format!(r#"ZStack {{ ScrollView {{ VStack {{ {pill} }} }}.id("feed") }}.aboveNatives()"#), "content"),
        (format!(r#"ScrollView {{ VStack {{ {pill} }}.aboveNatives() }}.id("feed")"#), "feed"),
    ] {
        let stage = open(&source);
        let at = stage.instance("pill");
        let found = stage.page(|live| {
            let found = {
                let page = live.page.snapshot().unwrap();
                over_media(&page, &page.session.values(), at)
            };
            named(live, found)
        });
        assert_eq!(found, expected, "{source}");
    }
}

#[test]
fn a_view_inside_a_raised_scroll_view_lies_in_that_part() {
    let stage = open(&format!(
        r#"ZStack(alignment: .topLeading) {{
            ScrollView {{ ZStack(alignment: .topLeading) {{ {PHOTO}; {RAISED} }} }}.frame(width: 300, height: 300).id("feed").aboveNatives()
            Rect().frame(width: 40, height: 40).id("after").aboveNatives()
        }}"#,
    ));
    let [photo, feed, pill, after] = ["photo", "feed", "pill", "after"].map(|name| InstanceId(stage.identity(name)));
    let found = stage.page(|live| hosted(&mut live.page, &mut live.raised, ALL, &[photo], &[photo])).unwrap();
    assert_eq!((found.scrolls, found.parts), (vec![(feed, vec![photo])], vec![(photo, feed)]));
    let drawn = |planes: &[Over]| stage.page(|live| {
        draw_in(&mut live.page, &mut live.raised, planes, &[]).unwrap();
        live.page.snapshot().unwrap().layout.raised_in_scrolls().to_vec()
    });
    assert_eq!(drawn(&[Over::Part(feed)]), [(after, 0)]);
    assert_eq!(drawn(&[Over::Scroll(feed), Over::Part(feed)]), [(pill, 0), (after, 1)]);
}

#[test]
fn a_view_that_only_names_the_scroll_is_raised() {
    for (modifier, raised, in_scroll) in [
        ("aboveNatives()", true, false),
        ("aboveNatives(false)", false, false),
        ("aboveNatives(inScroll: true)", true, true),
        ("aboveNatives(true, inScroll: true)", true, true),
        ("aboveNatives(false, inScroll: true)", false, true),
    ] {
        let stage = open(&format!(r#"Rect().id("pill").{modifier}"#));
        let at = stage.instance("pill");
        let own = stage.page(|live| {
            let page = live.page.snapshot().unwrap();
            above(&page, &page.session.values(), at).unwrap()
        });
        assert_eq!((own.raised, own.in_scroll), (raised, in_scroll), "{modifier}");
    }
}
