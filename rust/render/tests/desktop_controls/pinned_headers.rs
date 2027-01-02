use crate::{
    desktop_input::{Screen, at},
    pointer::surface,
};
use loom_runtime::{
    access::{Allowed, ToldRole},
    controls::{Point, batch::Input as Touch},
    page::{AccessAction, Scroll},
    session::Input,
};
use std::collections::BTreeSet;

const ROW_TAP: &str = r#".onTap { emit("row", row.id) }"#;
const HEADER_TAP: &str = r#".onTap { emit("header", row.id) }"#;

fn page(loops: &[&str], tail: &str) -> String {
    let loops: Vec<_> = loops.iter().map(|body| format!("for row in rows key row.id {{ {body} }}")).collect();
    format!("state rows = []\nScrollView {{ List(spacing: 0) {{ {}\n{tail} }} }}.fillWidth().fillHeight()", loops.join("\n"))
}

fn headed(header: &str, row: &str) -> String {
    format!("if row.head {{ {header} }} else {{ Rect().fillWidth().frame(height: 40){row} }}")
}

fn sticking(modifiers: &str, header: &str, tail: &str, row: &str) -> String {
    let body = format!(
        r#"if row.head {{ ZStack {{ Image("head-\(row.id)").fillWidth().fillHeight() }}.fillWidth().frame(height: 30){header}{modifiers}.id("head-\(row.id)") }}
        else {{ ZStack {{ Image("row-\(row.id)").fillWidth().fillHeight() }}.fillWidth().frame(height: 40){ROW_TAP}{row}.id("row-\(row.id)") }}"#
    );
    page(&[&body], tail)
}

fn list(header: &str, row: &str) -> String {
    sticking(".sticky()", header, "", row)
}

fn mixed(modifiers: &str, row: &str) -> String {
    let body = format!(
        r#"if row.head {{ ZStack {{ Image("head-\(row.id)").fillWidth().fillHeight() }}.fillWidth().frame(height: 30){modifiers}.sticky().id("head-\(row.id)") }}
        ZStack {{ Image("row-\(row.id)").fillWidth().fillHeight() }}.fillWidth().frame(height: 40){row}.id("row-\(row.id)")"#
    );
    page(&[&body], "")
}

fn pull(screen: &mut Screen, x: f64, y: f64) {
    let point = Point { x, y };
    screen.input(&[Touch::DragMove { point, threshold: 3., modifiers: 0 }, Touch::MovePress { point, threshold: 3. }]);
}
fn open_rows(source: &str, sections: i64, count: i64) -> Screen {
    let fields: Vec<_> = (0..sections)
        .flat_map(|section| (0..=count).map(move |i| [("id", Input::Int(section * 100 + i)), ("head", Input::Bool(i == 0))]))
        .collect();
    let rows: Vec<_> = fields.iter().map(|row| Input::Record(row)).collect();
    let mut screen = Screen::initial(source, surface(200., 200.));
    screen.set("rows", Input::List(&rows));
    screen.frame();
    screen.take();
    screen
}

fn open(source: &str) -> Screen {
    open_rows(source, 6, 5)
}

fn jump(screen: &mut Screen, to: f64) {
    let instance = screen.page.scroll_instance(None).unwrap();
    let shown = screen.page.snapshot().unwrap();
    let element = shown.layout.element(instance as usize).unwrap();
    let distance = to - shown.layout.layout.offset(element).y;
    screen.surface.now = screen.now;
    screen.page.step(&[], &[Scroll { instance, distance }], screen.surface, &mut crate::desktop_input::Host).unwrap();
    screen.hear();
}

fn show(screen: &mut Screen, offset: f64) {
    jump(screen, offset);
    screen.frame();
}

fn clicked(screen: &mut Screen, points: &[(f64, f64)]) -> Vec<String> {
    for &(x, y) in points {
        screen.click(x, y);
    }
    screen.take()
}

fn taps(screen: &mut Screen, points: &[(f64, f64)]) -> Vec<String> {
    clicked(screen, points).into_iter().filter(|event| !event.starts_with("over")).collect()
}

#[test]
fn clicks_reach_the_header_and_not_the_rows_under_it() {
    let mut screen = open(&list(HEADER_TAP, ""));
    show(&mut screen, 100.);
    assert_eq!(clicked(&mut screen, &[(50., 10.), (50., 35.)]), ["header 0", "row 3"]);
    show(&mut screen, 215.);
    assert_eq!(clicked(&mut screen, &[(50., 10.), (50., 20.)]), ["header 0", "header 100"]);
    let mut plain = open(&list("", ""));
    show(&mut plain, 100.);
    assert_eq!(clicked(&mut plain, &[(50., 10.)]), [""; 0]);
    assert_eq!(clicked(&mut plain, &[(50., 35.)]), ["row 3"]);
}

#[test]
fn hover_reaches_the_header_and_not_the_rows_under_it() {
    let header = r#".onHover { emit("header", row.id, hovering) }"#;
    let mut screen = open(&list(header, r#".onHover { emit("over", row.id, hovering) }"#));
    show(&mut screen, 100.);
    screen.take();
    screen.move_to(50., 10.);
    assert_eq!(screen.take(), ["header 0 true"]);
    screen.move_to(50., 35.);
    assert_eq!(BTreeSet::from_iter(screen.take()), BTreeSet::from(["header 0 false", "over 3 true"].map(String::from)));
}

#[test]
fn a_click_beside_the_label_of_a_clear_header_reaches_the_row() {
    let header = "HStack(spacing: 0) { Rect().fill(.red).frame(width: 60, height: 30); Spacer() }.fillWidth().sticky()";
    let mut screen = open(&page(&[&headed(header, ROW_TAP)], ""));
    show(&mut screen, 100.);
    assert_eq!(clicked(&mut screen, &[(50., 5.)]), [""; 0]);
    assert_eq!(clicked(&mut screen, &[(150., 5.)]), ["row 2"]);
}

#[test]
fn a_click_beside_the_text_of_a_wide_pinned_header_does_not_reach_the_row() {
    let mut screen = open(&page(&[&headed("Text(\"Head\").fillWidth().frame(height: 30).sticky()", ROW_TAP)], ""));
    show(&mut screen, 100.);
    assert_eq!(clicked(&mut screen, &[(5., 15.), (150., 15.)]), [""; 0]);
    assert_eq!(clicked(&mut screen, &[(150., 35.)]), ["row 3"]);
}

#[test]
fn an_invisible_header_lets_clicks_through() {
    let mut screen = open(&list(".opacity(0)", ""));
    show(&mut screen, 100.);
    assert_eq!(clicked(&mut screen, &[(50., 5.)]), ["row 2"]);
}

#[test]
fn consecutive_loops_keep_the_topmost_header_interactive() {
    let [first, second] = [("one", "first", r#".sticky("fixed")"#), ("two", "second", ".sticky()")].map(|(image, name, sticky)| {
        headed(&format!(r#"Image("{image}").fillWidth().frame(height: 40).background(.card){sticky}.onTap {{ emit("{name}") }}.id("{name}")"#), "")
    });
    let mut screen = open_rows(&page(&[&first, &second], ""), 1, 8);
    for offset in [359., 360., 361., 390., 360., 359.] {
        show(&mut screen, offset);
        screen.take();
        assert_eq!(clicked(&mut screen, &[(50., 10.)]), [if offset <= 360. { "first" } else { "second" }], "{offset}");
    }
}

#[test]
fn a_tooltip_follows_the_pinned_header_and_then_the_row() {
    let mut screen = open(&list(r#".tooltip("Title")"#, r#".tooltip("Body")"#));
    screen.page.set_keeps_tooltip(true);
    show(&mut screen, 100.);
    screen.move_to(50., 10.);
    screen.frame_at(1.1);
    let tip = screen.page.tooltip().unwrap();
    assert_eq!((tip.text, tip.at), ("Title", at(50., 10.)));
    screen.move_to(50., 35.);
    assert_eq!(screen.page.tooltip().unwrap().text, "Body");
}

#[test]
fn only_the_visible_edge_of_an_empty_header_blocks_rows() {
    for (decoration, blocks_edge) in [
        (".border(.red, width: 2)", true),
        (".border(.red, top: 2)", true),
        (".border(.clear, width: 2)", false),
        (".hoverColor(.clear)", false),
        (".border(.red, width: 2).hoverColor(.clear)", true),
    ] {
        let header = format!("ZStack {{}}.fillWidth().frame(height: 30).background(.clear){decoration}.sticky()");
        let mut screen = open(&page(&[&headed(&header, ROW_TAP)], ""));
        show(&mut screen, 90.);
        let edge: &[&str] = if blocks_edge { &[] } else { &["row 2"] };
        assert_eq!(clicked(&mut screen, &[(50., 1.)]), edge, "{decoration}");
        assert_eq!(clicked(&mut screen, &[(50., 10.)]), ["row 2"], "{decoration}");
    }
}

#[test]
fn an_empty_header_blocks_rows_while_its_hover_color_shows() {
    for (decoration, blocks) in [(".hoverColor(.red)", true), (".border(.accent, width: 2).hoverColor(.red)", true), (".hoverColor(.clear)", false)] {
        let header = format!("ZStack {{}}.fillWidth().frame(height: 30){decoration}.sticky()");
        let mut screen = open(&page(&[&headed(&header, ROW_TAP)], ""));
        show(&mut screen, 90.);
        screen.move_to(50., 10.);
        let expected: &[&str] = if blocks { &[] } else { &["row 2"] };
        assert_eq!(clicked(&mut screen, &[(50., 10.)]), expected, "{decoration}");
    }
}

#[test]
fn clicks_and_hover_follow_a_header_and_leave_its_row_in_place() {
    let tap = format!(r#"{HEADER_TAP}.onHover {{ emit("over header", hovering) }}"#);
    let row = format!(r#"{ROW_TAP}.onHover {{ emit("over", row.id, hovering) }}"#);
    let mut screen = open(&mixed(&tap, &row));
    show(&mut screen, 35.);
    screen.take();
    assert_eq!(taps(&mut screen, &[(50., 10.), (50., 32.), (50., 37.)]), ["header 0", "row 0", "row 1"]);
    show(&mut screen, 100.);
    screen.take();
    assert_eq!(taps(&mut screen, &[(50., 10.), (50., 35.)]), ["header 0", "row 2"]);
    show(&mut screen, 35.);
    screen.move_to(50., 150.);
    screen.take();
    screen.move_to(50., 10.);
    let events = screen.take();
    assert!(events.contains(&"over header true".to_owned()), "{events:?}");
    assert!(!events.contains(&"over 0 true".to_owned()), "{events:?}");
    screen.move_to(50., 32.);
    assert_eq!(BTreeSet::from_iter(screen.take()), BTreeSet::from(["over header false", "over 0 true"].map(String::from)));
}

#[test]
fn only_the_header_of_a_row_reports_a_pinned_frame() {
    let label = |name: &str| format!(r#".onTap {{ emit("tap") }}.accessibilityLabel("{name} \(row.id)")"#);
    let mut screen = open(&mixed(&label("Head"), &label("Row")));
    show(&mut screen, 10.);
    assert_eq!([screen.place("head-0").y, screen.place("row-0").y], [0., 20.]);
    let told = screen.spoken_rows();
    let frame = |label: &str| {
        let frame = told.iter().find(|row| row.label == label).unwrap().frame;
        [frame.x, frame.y, frame.width, frame.height]
    };
    assert_eq!(frame("Head 0"), [0., 0., 200., 30.]);
    assert_eq!(frame("Row 0"), [0., 20., 200., 40.]);
}

#[test]
fn a_fixed_header_stays_over_what_follows_in_its_list() {
    let tail = r#"ZStack { Image("tail").fillWidth().fillHeight() }.fillWidth().frame(height: 900).onTap { emit("tail") }"#;
    let mut screen = open_rows(&sticking(r#".sticky("fixed")"#, HEADER_TAP, tail, ""), 1, 5);
    show(&mut screen, 400.);
    assert_eq!(clicked(&mut screen, &[(50., 10.), (50., 35.)]), ["header 0", "tail"]);
}

#[test]
fn a_header_takes_clicks_over_raised_rows() {
    let mut screen = open(&list(HEADER_TAP, ".zIndex(row.id % 3)"));
    show(&mut screen, 240.);
    assert_eq!(clicked(&mut screen, &[(50., 10.), (50., 35.)]), ["header 100", "row 101"]);
}

#[test]
fn a_header_takes_clicks_over_rows_that_bend_at_the_bottom() {
    let mut screen = open(&(list(HEADER_TAP, "") + ".bendsBottom()"));
    show(&mut screen, 240.);
    assert_eq!(clicked(&mut screen, &[(50., 10.)]), ["header 100"]);
}

#[test]
fn a_pinned_header_tilts_toward_the_pointer() {
    let header = r##"ZStack { Rect().fill("#ff0000").fillWidth().fillHeight() }.fillWidth().frame(height: 30)
        .pointerTransform(parallaxX: 40, raw: true).sticky()"##;
    let mut screen = open(&page(&[&headed(header, r##".fill("#0000ff")"##)], ""));
    screen.scroll(at(100., 100.), 0., -100., true);
    screen.frame_at(0.1);
    screen.move_to(150., 15.);
    for frame in 1..=300 {
        screen.frame_at(0.1 + f64::from(frame) / 60.);
    }
    screen.frame_at(5.2);
    let picture = screen.picture();
    let edge = 15 * picture.width + 20;
    assert_eq!(picture.pixels[edge - 1..=edge], [[255, 0, 0, 255], [0, 0, 255, 255]]);
}

#[test]
fn a_click_before_the_next_frame_uses_the_new_offset() {
    let mut screen = open(&list(HEADER_TAP, ""));
    show(&mut screen, 100.);
    jump(&mut screen, 120.);
    assert_eq!(clicked(&mut screen, &[(50., 10.)]), ["header 0"]);
}

#[test]
fn a_press_in_the_header_gets_local_points() {
    let header = r#".onTap { emit("at", x, y) }.onMenu { emit("menu", row.id) }"#;
    let mut screen = open(&list(header, ""));
    show(&mut screen, 100.);
    screen.click(50., 12.);
    screen.right_click(50., 12.);
    assert_eq!(screen.take(), ["at 50 12", "menu 0"]);
}

#[test]
fn accessibility_reports_the_pinned_frame() {
    let header = format!(r#"{HEADER_TAP}.accessibilityLabel("Section \(row.id)")"#);
    let mut screen = open(&list(&header, ""));
    show(&mut screen, 100.);
    let node = screen.spoken_rows().into_iter().find(|row| row.label == "Section 0").unwrap();
    assert_eq!([node.frame.x, node.frame.y, node.frame.width, node.frame.height], [0., 0., 200., 30.]);
    let control = screen.page.session().instances()[node.instance as usize].identity;
    assert!(screen.act_on(control, AccessAction::Press));
    assert_eq!(screen.take(), ["header 0"]);
}

#[test]
fn a_jump_updates_the_pinned_button_and_its_action() {
    let header = format!(r#"{HEADER_TAP}.accessibilityLabel("Section \(row.id)")"#);
    let mut screen = open_rows(&list(&header, "").replace("height: 30", "height: 40"), 40, 20);
    screen.move_to(50., 10.);
    for (step, section) in [0, 22, 1, 31, 0].into_iter().enumerate() {
        screen.now = step as f64 + 1.;
        show(&mut screen, f64::from(section * 840 + 300));
        let id = section * 100;
        let buttons: Vec<_> = screen.spoken_rows().into_iter().filter(|row| row.label.starts_with("Section ") && row.frame.y == 0.).collect();
        assert_eq!(buttons.len(), 1);
        let button = &buttons[0];
        assert_eq!(button.role, ToldRole::Button);
        assert_eq!(button.label, format!("Section {id}"));
        assert_eq!([button.frame.x, button.frame.y, button.frame.width, button.frame.height], [0., 0., 200., 40.]);
        assert!(button.allowed.has(Allowed::PRESS));
        screen.take();
        let control = screen.page.session().instances()[button.instance as usize].identity;
        assert!(screen.act_on(control, AccessAction::Press));
        screen.click(50., 10.);
        assert_eq!(screen.take(), [format!("header {id}"), format!("header {id}")]);
    }
}

#[test]
fn a_drag_on_the_pinned_header_does_not_move_the_row_under_it() {
    let source = r#"
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id { Rect().fillWidth().frame(height: row.head ? 30 : 40).sticky(row.head).id(row.id) }.onMove { emit("move", from, to) }
            }
        }.fillWidth().fillHeight()
    "#;
    let mut screen = open(source);
    show(&mut screen, 100.);
    screen.down(50., 10.);
    pull(&mut screen, 50., 90.);
    assert!(!screen.page.is_reordering());
    screen.up(50., 90.);
    screen.take();
    screen.down(50., 50.);
    pull(&mut screen, 50., 90.);
    assert!(screen.page.is_reordering());
}
