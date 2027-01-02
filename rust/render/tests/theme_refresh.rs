#![forbid(unsafe_code)]

pub mod desktop_input;

use desktop_input::Host;
use loom_compiler::{Options, libraries::{Libraries, Library}};
use loom_runtime::{
    environment::Environment,
    host::{Binding, Effect, Kind},
    layout::{box_model::Size, tree},
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

const SOURCE: &str = r#"import probe
state converting = false
state feed = 0 from probe.feed()
state typed = ""
on ask() { converting = true; probe.ask() }
on done(ok) { converting = false; typed = ok }
VStack(spacing: 0) {
    Text(l10n("Title"))
    Text(converting ? "converting" : "idle").id("status")
    Text("feed \(feed)")
    ScrollView { VStack(spacing: 0) { for i in range(60) { Text("Row \(i)").frame(height: 30) } } }.frame(height: 200)
}"#;

fn surface(dark: bool) -> Surface {
    Surface { viewport: Size { width: 300., height: 320. }, dark, ..Surface::default() }
}

fn environment(title: &'static str) -> Environment<'static> {
    Environment::new(&[("Title", title)], &[]).unwrap()
}

fn open() -> (Page<'static>, SlotId, u64) {
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(r#"{"name":"probe","functions":[{"name":"ask","kind":"action","access":"app"},{"name":"feed","kind":"source","access":"app"}]}"#).unwrap());
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(SOURCE, &options).unwrap().document.encoded().unwrap();
    let bindings = [("probe.ask", Kind::Action), ("probe.feed", Kind::Source)].map(|(name, kind)| Binding {
        name, kind, access: Trust::App, min_arguments: 0, max_arguments: 0, replies: &[],
    });
    let page = Page::open_owned_with_environment(&bytes, Trust::App, &[], &bindings, environment("Title"), surface(false), &mut Host).unwrap();
    let [Effect::Subscribe { slot, generation, .. }] = page.session().effects() else { panic!("expected one subscription") };
    let subscription = (*slot, *generation);
    (page, subscription.0, subscription.1)
}

fn text(page: &Page<'_>, n: usize) -> String {
    let shown = page.snapshot().unwrap();
    let (at, _) = shown.session.instances().iter().enumerate()
        .filter(|(_, instance)| instance.kind == tree::Kind::Text as u8).nth(n).unwrap();
    shown.layout.content(shown.session, at as u32).unwrap().0
}

#[test]
fn the_original_feed_stays_live_and_the_scroll_stays_put_across_theme_switches() {
    let (mut page, slot, generation) = open();
    let publish = |n| Event::Source { slot, generation, value: Input::Int(n) };
    page.step(&[publish(3)], &[], surface(false), &mut Host).unwrap();
    let scroll = page.session().instances()[page.scroll_instance(None).unwrap() as usize].identity;
    page.scroll_by_key(scroll, 240., false).unwrap();
    for dark in [true, false] {
        let shown = page.refresh_environment(environment("Title"), surface(dark), &mut Host).unwrap();
        assert_eq!(shown.session.active_subscriptions(), 1);
        assert!(shown.session.effects().is_empty());
    }
    assert_eq!(text(&page, 2), "feed 3");
    assert_eq!(page.scroll_offsets(scroll).unwrap().0.y, 240.);
    page.step(&[publish(4)], &[], surface(false), &mut Host).unwrap();
    assert_eq!(text(&page, 2), "feed 4");
}

#[test]
fn a_new_language_reaches_the_open_page_without_restarting_its_feed() {
    let (mut page, _, _) = open();
    assert_eq!(text(&page, 0), "Title");
    let shown = page.refresh_environment(environment("Заголовок"), surface(false), &mut Host).unwrap();
    assert_eq!(shown.session.active_subscriptions(), 1);
    assert!(shown.session.effects().is_empty());
    assert_eq!(text(&page, 0), "Заголовок");
}
