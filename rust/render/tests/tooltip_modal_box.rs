#![forbid(unsafe_code)]

pub mod desktop_input;

use desktop_input::{Screen, at};
use loom_render::tooltip::tooltip_frame as render_tooltip_frame;
use loom_runtime::{
    controls::{
        Point,
        batch::Input as Touch,
        tooltip::tooltip_frame,
    },
    display::Step,
    layout::box_model::Size,
    page::Surface,
    session::Input,
};

fn surface(width: f64, height: f64) -> Surface {
    Surface {
        viewport: Size { width, height },
        renders_frames: true,
        accessibility: true,
        ..Surface::default()
    }
}

fn open_tip(source: &str, width: f64, height: f64) -> Screen {
    let mut screen = Screen::open(source, surface(width, height));
    screen.page.set_keeps_tooltip(true);
    screen.page.set_scene_only(true);
    screen.frame();
    screen
}

fn pass(screen: &mut Screen, seconds: f64) {
    screen.now += seconds;
    screen.frame();
}

fn move_to(screen: &mut Screen, x: f64, y: f64, held: bool) {
    let point = at(x, y);
    if held {
        screen.input(&[
            Touch::DragMove { point, threshold: 3., modifiers: 0 },
            Touch::MovePress { point, threshold: 3. },
            Touch::Hover { point, leave_local: None, content_changed: false },
        ]);
    } else {
        screen.input(&[Touch::Hover { point, leave_local: None, content_changed: false }]);
    }
}

fn down(screen: &mut Screen, x: f64, y: f64, button: u32) {
    let point = at(x, y);
    if button != 0 {
        screen.input(&[Touch::ContextMenu { point, segments: None }]);
        return;
    }
    screen.input(&[
        Touch::DragBegin { point },
        Touch::PressHandlerBegin { point, replacing: true },
        Touch::ClickPress { point, clicks: 1 },
    ]);
}

fn up(screen: &mut Screen, x: f64, y: f64, button: u32) {
    if button != 0 {
        return;
    }
    let point = at(x, y);
    screen.input(&[
        Touch::DragEnd { point, threshold: 3., modifiers: 0 },
        Touch::PressHandlerEnd { point: Some(point) },
        Touch::Release { point, window_local: None, cancelled: false },
    ]);
}

fn click(screen: &mut Screen, x: f64, y: f64) {
    down(screen, x, y, 0);
    up(screen, x, y, 0);
}

fn tip_text(screen: &Screen) -> Option<String> {
    screen.page.tooltip().map(|tip| tip.text.to_owned())
}

fn tip_at(screen: &Screen) -> Option<Point> {
    screen.page.tooltip().map(|tip| tip.at)
}

fn hover_red_tooltip(screen: &Screen) -> Option<String> {
    let snap = screen.page.snapshot().unwrap();
    let scene = snap.display.drawing()?;
    let red = snap.layout.theme.token("red");
    let instances = snap.session.instances();
    for command in &scene.commands {
        if let Step::Fill { color, .. } = command.step
            && (color[0] - red[0]).abs() < 0.05
            && (color[1] - red[1]).abs() < 0.05
            && (color[2] - red[2]).abs() < 0.05
            && color[3] > 0.9
            && let Some(item) = instances.get(command.instance as usize)
            && let Some(props) = item.properties.slice(snap.session.properties())
        {
            for prop in props.iter().rev() {
                if prop.action.is_none()
                    && (prop.key == 189 || prop.key == 190)
                    && let Ok(text) = snap.session.values().text(prop.value)
                    && !text.is_empty()
                {
                    return Some(text);
                }
            }
        }
    }
    None
}

fn buttons() -> Screen {
    let source = r#"
VStack(spacing: 0) {
    Rect().frame(width: 200, height: 50).tooltip("First").onTap { emit("tap") }
    Rect().frame(width: 200, height: 50).help("Second")
    Rect().frame(width: 200, height: 100)
}
"#;
    let mut screen = open_tip(source, 200., 200.);
    move_to(&mut screen, 20., 20., false);
    screen
}

#[test]
fn a_tooltip_starts_to_wait_once_and_moves_over_its_view_change_nothing() {
    let mut screen = open_tip(r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 100).tooltip("Tip"); Rect().frame(width: 200, height: 100) }"#, 200., 200.);
    move_to(&mut screen, 20., 150., false);
    assert_eq!(screen.page.tooltip_due(), None);
    screen.frame_at(0.05);
    move_to(&mut screen, 20., 20., false);
    let due = screen.page.tooltip_due();
    assert!(due.is_some());
    let shown = screen.page.revision().unwrap();
    screen.frame_at(0.1);
    move_to(&mut screen, 25., 20., false);
    assert!(due.is_some() && screen.page.tooltip_due().is_some());
    assert_eq!(screen.page.revision().unwrap(), shown);
    screen.frame_at(1.5);
    assert_eq!(tip_text(&screen).as_deref(), Some("Tip"));
    let shown = screen.page.revision().unwrap();
    move_to(&mut screen, 30., 20., false);
    assert_eq!(screen.page.revision().unwrap(), shown);
    screen.frame_at(1.6);
    move_to(&mut screen, 30., 150., false);
    assert_eq!((tip_text(&screen), screen.page.tooltip_due()), (None, None));
    let gone = screen.page.revision().unwrap();
    screen.frame_at(1.7);
    move_to(&mut screen, 40., 150., false);
    assert_eq!(screen.page.revision().unwrap(), gone);
}

#[test]
fn tooltip_shows_after_pointer_rests() {
    let mut screen = buttons();
    screen.frame_at(0.8);
    move_to(&mut screen, 22., 20., false);
    screen.frame_at(1.5);
    assert_eq!(tip_text(&screen), None);
    screen.frame_at(1.9);
    assert_eq!(tip_text(&screen).as_deref(), Some("First"));
    assert_eq!(tip_at(&screen), Some(at(22., 20.)));
    move_to(&mut screen, 20., 70., false);
    assert_eq!(tip_text(&screen).as_deref(), Some("Second"));
    move_to(&mut screen, 20., 150., false);
    assert_eq!(tip_text(&screen), None);
}

#[test]
fn shown_tooltip_stays_where_it_appeared() {
    let mut screen = buttons();
    let start = at(20., 20.);
    screen.frame_at(1.1);
    assert_eq!(tip_at(&screen), Some(start));
    move_to(&mut screen, 150., 40., false);
    screen.frame_at(1.2);
    assert_eq!(tip_text(&screen).as_deref(), Some("First"));
    assert_eq!(tip_at(&screen), Some(start));
    move_to(&mut screen, 150., 70., false);
    assert_eq!(tip_text(&screen).as_deref(), Some("Second"));
    assert_eq!(tip_at(&screen), Some(at(150., 70.)));
}

#[test]
fn tooltip_leaves_with_view_that_moves_away_or_hides_with_its_container() {
    for call in ["move", "hide"] {
        let source = r#"
state down = 0
state gone = false
on move() { down = 100 }
on hide() { gone = true }
VStack(spacing: 0) { Rect().frame(width: 200, height: down); Rect().frame(width: 200, height: 50).tooltip("First"); Spacer() }.hidden(gone)
"#;
        let mut screen = open_tip(source, 200., 200.);
        move_to(&mut screen, 20., 20., false);
        pass(&mut screen, 1.1);
        assert_eq!(tip_text(&screen).as_deref(), Some("First"), "{call}");
        screen.send(call, &[]);
        pass(&mut screen, 0.1);
        assert_eq!(tip_text(&screen), None, "{call}");
    }
}

#[test]
fn view_that_comes_under_resting_pointer_has_tooltip_and_hover_color() {
    for opens in [false, true] {
        for (change, name) in [("added", "New"), ("gone", "Second"), ("down", "First")] {
            let source = r#"
state row = ""
VStack(spacing: 0) {
    if row == "down" { Rect().frame(width: 200, height: 10) }
    if row == "added" { Rect().frame(width: 200, height: 50).tooltip("New").hoverColor(.red).onHover { emit("hover") } }
    if row != "gone" { Rect().frame(width: 200, height: 50).tooltip("First").hoverColor(.red) }
    Rect().frame(width: 200, height: 50).tooltip("Second").hoverColor(.red)
    Spacer()
}
"#;
            let mut screen = open_tip(source, 200., 200.);
            move_to(&mut screen, 20., 20., false);
            pass(&mut screen, if opens { 1.1 } else { 0.5 });
            assert_eq!(tip_text(&screen).as_deref(), opens.then_some("First"), "{opens} {change}");
            screen.surface.now = screen.now;
            screen.set("row", Input::Text(change));
            pass(&mut screen, 0.02);
            let shown = tip_text(&screen);
            assert!(shown.is_none() || shown.as_deref() == Some(name), "{opens} {change}: {shown:?}");
            pass(&mut screen, 0.02);
            assert_eq!(tip_text(&screen).as_deref(), opens.then_some(name), "{opens} {change}");
            assert_eq!(hover_red_tooltip(&screen).as_deref(), Some(name), "{opens} {change}");
            pass(&mut screen, if name == "First" { 0.5 } else { 1.1 });
            assert_eq!(tip_text(&screen).as_deref(), Some(name), "{opens} {change}");
            pass(&mut screen, 0.02);
            assert!(!screen.page.snapshot().unwrap().moves_on, "{opens} {change}");
            assert_eq!(screen.take(), Vec::<String>::new(), "{opens} {change}");
        }
    }
}

#[test]
fn scrolling_under_pointer_never_projects_the_list() {
    let source = r#"
ScrollView { List(spacing: 0) { for i in range(10000) key i {
    Rect().frame(height: 30).fillWidth().tooltip(str(i)).hoverColor(.red).cursor("pointingHand")
} } }.fillWidth().fillHeight()
"#;
    let mut screen = open_tip(source, 200., 200.);
    let point = at(50., 45.);
    move_to(&mut screen, point.x, point.y, false);
    for _ in 1..=12 {
        screen.scroll(point, 0., -30., true);
        pass(&mut screen, 1. / 60.);
        assert!(screen.page.session().instances().len() < 200);
    }
    let evals = screen.page.session().evaluations();
    let updates = screen.page.session().row_updates();
    pass(&mut screen, 1.1);
    assert_eq!(tip_text(&screen).as_deref(), Some("13"));
    assert_eq!(screen.page.session().evaluations(), evals);
    assert_eq!(screen.page.session().row_updates(), updates);
}

#[test]
fn content_that_jumps_under_resting_pointer_has_tooltip_and_hover_color() {
    for (call, jumped, grown) in [
        (r#"toOffset("list", 80"#, "2", "2"),
        (r#"by("list", 80"#, "2", "2"),
        (r#"to("row7", "top""#, "7", "7"),
        (r#"reveal("row7", 0"#, "7", "7"),
        (r#"toOffset("page", 20"#, "1", "0"),
    ] {
        let source = format!(
            r#"import scroll
on jump() {{ scroll.{call}, false) }}
ScrollView {{ VStack(spacing: 0) {{
    ScrollView {{ VStack(spacing: 0) {{ for i in range(20) key i {{ Rect().frame(width: 200, height: 40).id("row" + i).tooltip("" + i).hoverColor(.red) }} }} }}.frame(width: 200, height: 120).id("list")
    Rect().frame(width: 200, height: 100)
}} }}.id("page")"#
        );
        let mut screen = open_tip(&source, 200., 200.);
        move_to(&mut screen, 20., 30., false);
        pass(&mut screen, 1.1);
        for (step, name, height) in [("rest", "0", 200.), ("jump", jumped, 200.), ("grow", grown, 240.)] {
            if step == "jump" {
                screen.send("jump", &[]);
            }
            screen.surface.viewport.height = height;
            pass(&mut screen, 0.1);
            assert_eq!(
                [tip_text(&screen).as_deref(), hover_red_tooltip(&screen).as_deref()],
                [Some(name), Some(name)],
                "{call} {step}"
            );
        }
    }
}

#[test]
fn view_that_slides_under_resting_pointer_has_tooltip() {
    let source = r#"
state top = 0
on slide() { withAnimation(0.5) { top = -50 } }
VStack(spacing: 0) { Rect().frame(width: 200, height: 50).tooltip("First"); Rect().frame(width: 200, height: 50).tooltip("Second"); Spacer() }.offset(y: top)
"#;
    let mut screen = open_tip(source, 200., 200.);
    move_to(&mut screen, 20., 20., false);
    pass(&mut screen, 0.8);
    screen.send("slide", &[]);
    for _ in 0..12 {
        pass(&mut screen, 0.05);
    }
    assert_eq!(tip_text(&screen), None);
    pass(&mut screen, 1.0);
    assert_eq!(tip_text(&screen).as_deref(), Some("Second"));
}

#[test]
fn changing_only_tooltip_text_requests_another_frame() {
    let source = r#"
state covered = false
ZStack { Rect().tooltip("First"); if covered { Rect().tooltip("Second") } }.frame(width: 200, height: 200)
"#;
    let mut screen = open_tip(source, 200., 200.);
    move_to(&mut screen, 100., 100., false);
    pass(&mut screen, 1.1);
    assert_eq!(tip_text(&screen).as_deref(), Some("First"));
    screen.surface.now = screen.now;
    screen.set("covered", Input::Bool(true));
    pass(&mut screen, 0.1);
    assert_eq!(tip_text(&screen).as_deref(), Some("Second"));
    pass(&mut screen, 0.1);
    assert!(!screen.page.snapshot().unwrap().moves_on);
}

#[test]
fn press_hides_tooltip_until_pointer_leaves() {
    let mut screen = buttons();
    screen.frame_at(1.1);
    assert!(tip_text(&screen).is_some());
    click(&mut screen, 20., 20.);
    move_to(&mut screen, 25., 20., false);
    screen.frame_at(3.);
    assert_eq!(tip_text(&screen), None);
    move_to(&mut screen, 20., 150., false);
    move_to(&mut screen, 20., 20., false);
    screen.frame_at(4.1);
    assert!(tip_text(&screen).is_some());
    screen.frame_at(14.2);
    assert_eq!(tip_text(&screen), None);
}

#[test]
fn tooltip_frame_stays_in_the_window() {
    let text = Size { width: 80., height: 12. };
    let bounds = Size { width: 200., height: 200. };
    let first = tooltip_frame(text, at(10., 10.), bounds);
    assert_eq!([first.x, first.y, first.width, first.height], [10., 30., 96., 20.]);
    let second = tooltip_frame(text, at(190., 190.), bounds);
    assert_eq!([second.x, second.y, second.width, second.height], [100., 164., 96., 20.]);
    assert_eq!(render_tooltip_frame(text, at(10., 10.), bounds), first);
    assert_eq!(render_tooltip_frame(text, at(190., 190.), bounds), second);
}

#[test]
fn popover_anchor_tracks_horizontal_scroll_and_clears_when_clipped() {
    let source = r#"
import scroll
on shift(points) { scroll.toOffset("strip", points, false) }
ZStack(alignment: .topLeading) {
    ScrollView(.horizontal) {
        HStack(spacing: 0) {
            Rect().fill(.accent).frame(width: 40, height: 40)
                .onTap { emit("open", "popover") }.id("anchor")
            Rect().frame(width: 200, height: 40)
        }
    }.frame(width: 100, height: 100).margin(leading: 96, top: 80).id("strip")
}.fillWidth().fillHeight()
"#;
    let mut screen = Screen::open(source, surface(320., 240.));
    screen.page.set_scene_only(true);
    screen.frame();
    let anchor_id = screen.page.named_instance("anchor").unwrap();
    let anchor = |s: &mut Screen| s.page.anchor(anchor_id, None).unwrap();

    let initial = anchor(&mut screen).unwrap();
    assert_eq!([initial.x, initial.y, initial.width, initial.height], [96., 80., 40., 40.]);

    screen.send("shift", &[20]);
    pass(&mut screen, 1. / 60.);
    pass(&mut screen, 1. / 60.);
    let shifted = anchor(&mut screen).unwrap();
    assert_eq!([shifted.x, shifted.y, shifted.width, shifted.height], [96., 80., 20., 40.]);
    assert_eq!(shifted.x + shifted.width / 2., (initial.x + initial.width / 2.) - 10.);

    screen.send("shift", &[52]);
    pass(&mut screen, 1. / 60.);
    pass(&mut screen, 1. / 60.);
    assert_eq!(anchor(&mut screen), None);

    screen.send("shift", &[0]);
    pass(&mut screen, 1. / 60.);
    pass(&mut screen, 1. / 60.);
    assert_eq!(anchor(&mut screen), Some(initial));
}

#[test]
fn an_invisible_tooltip_does_not_hide_a_visible_one_under_it() {
    let mut found = Vec::new();
    for (suffix, parent) in [(".opacity(shown ? 1 : 0)", ""), ("", ".opacity(shown ? 1 : 0)")] {
        let mut screen = open_tip(&format!(r#"
state shown = true
ZStack {{
    Rect().frame(width: 200, height: 200).tooltip("Below")
    ZStack {{ Rect().frame(width: 200, height: 200).tooltip("Above"){suffix} }}{parent}
}}
"#), 200., 200.);
        move_to(&mut screen, 20., 20., false);
        pass(&mut screen, 1.1);
        assert_eq!(tip_text(&screen).as_deref(), Some("Above"));
        screen.set("shown", Input::Bool(false));
        pass(&mut screen, 0.1);
        move_to(&mut screen, 21., 20., false);
        pass(&mut screen, 1.1);
        found.push((tip_text(&screen), screen.page.tooltip_at(at(21., 20.)).unwrap().map(str::to_owned)));
    }
    assert_eq!(found, vec![(Some("Below".to_owned()), Some("Below".to_owned())); 2]);
}
