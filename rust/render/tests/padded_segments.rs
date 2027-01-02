#![forbid(unsafe_code)]

mod desktop_input;

use desktop_input::{Host, Screen, at};
use loom_runtime::{
    access::ToldRole, controls::batch::Input as Touch, layout::box_model::Size, model::Frame,
    page::{AccessAction, Surface},
};

fn open(modifiers: &str, right_to_left: bool) -> Screen {
    let source = format!(
        r#"Segments(titles: ["One", "Two", "Three"], selected: -1).fillWidth(){modifiers}.onChange {{ emit("pick", newValue) }}"#
    );
    let viewport = Size { width: 306., height: 40. };
    Screen::open(&source, Surface { viewport, right_to_left, accessibility: true, ..Surface::default() })
}

impl Screen {
    fn pick(&mut self, x: f64) -> String {
        let point = at(x, 20.);
        self.input(&[Touch::ClickPress { point, clicks: 1 }]);
        self.input(&[Touch::Release { point, window_local: None, cancelled: false }]);
        self.take().pop().unwrap_or("none".to_owned())
    }

    fn slots(&mut self) -> Vec<Frame> {
        let area = Frame { width: 306., height: 40., ..Frame::default() };
        let told = self.page.told(&Host, area, &mut Host).unwrap().unwrap();
        told.into_iter().filter(|row| row.role == ToldRole::RadioButton).map(|row| row.frame).collect()
    }
}

#[test]
fn a_click_in_a_padded_control_picks_the_title_that_is_drawn_there() {
    let padding = ".padding(leading: 40, trailing: 20)";
    let left = [
        (20., "none"),
        (39., "none"),
        (42., "pick 0"),
        (122., "pick 0"),
        (124., "pick 1"),
        (202., "pick 1"),
        (204., "pick 2"),
        (282., "pick 2"),
        (290., "none"),
    ];
    let right = [
        (286., "none"),
        (264., "pick 0"),
        (184., "pick 0"),
        (182., "pick 1"),
        (104., "pick 1"),
        (102., "pick 2"),
        (24., "pick 2"),
        (18., "none"),
    ];
    for (right_to_left, places) in [(false, &left[..]), (true, &right)] {
        let mut screen = open(padding, right_to_left);
        for &(x, picked) in places {
            assert_eq!(screen.pick(x), picked, "{x} {right_to_left}");
        }
    }
    let mut pressed = open(&format!("{padding}.tapOnPress()"), false);
    assert_eq!([20., 42., 290.].map(|x| pressed.pick(x)), ["none", "pick 0", "none"]);
}

#[test]
fn a_screen_reader_hears_the_titles_of_a_padded_control_where_they_are_drawn() {
    let slots = open(".padding(leading: 40, top: 4, trailing: 20)", false).slots();
    let slot = |x| Frame { x, y: 7., width: 80., height: 30. };
    assert_eq!(slots, [slot(43.), slot(123.), slot(203.)]);
}

#[test]
fn padded_images_keep_their_full_hit_area_and_report_the_drawn_access_frame() {
    let open = |view: &str, right_to_left| {
        let source = format!(r#"
            ZStack(alignment: .topLeading) {{
                Rect().frame(width: 260, height: 400).onTap {{ emit("back") }}
                {view}
            }}"#);
        Screen::open(&source, Surface { viewport: Size { width: 260., height: 400. }, right_to_left, accessibility: true, ..Surface::default() })
    };
    let image = r#"Image("").frame(width: 80, height: 40).padding(leading: 40)"#;
    for (modifiers, right_to_left, clicks) in [
        ("", false, &[(5., "tap"), (45., "tap"), (75., "tap"), (85., "back")][..]),
        (".flipsForRightToLeft()", true, &[(170., "back"), (185., "tap"), (215., "tap"), (255., "tap"), (145., "back")]),
    ] {
        let mut screen = open(&format!(r#"{image}{modifiers}.onTap {{ emit("tap") }}"#), right_to_left);
        for &(x, event) in clicks {
            assert_eq!(screen.pick(x), event, "{x} {right_to_left}");
        }
    }
    for (modifiers, right_to_left, expected) in [
        ("", false, [40., 0., 40., 40.]),
        (".rotation(180)", false, [40., 0., 40., 40.]),
        (".scale(0.5)", false, [50., 10., 20., 20.]),
        (".flipsForRightToLeft()", true, [180., 0., 40., 40.]),
    ] {
        let mut screen = open(&format!(r#"{image}{modifiers}.accessibilityLabel("Face")"#), right_to_left);
        let area = Frame { width: 260., height: 400., ..Frame::default() };
        let told = screen.page.told(&Host, area, &mut Host).unwrap().unwrap();
        let Frame { x, y, width, height } = told.iter().find(|row| row.label == "Face").unwrap().frame;
        for (found, wanted) in [x, y, width, height].into_iter().zip(expected) {
            assert!((found - wanted).abs() <= 0.001, "{modifiers}: {found} versus {wanted}");
        }
    }
}

fn padded(view: &str) -> Screen {
    let source = format!(
        r#"state amount = 25
ZStack(alignment: .topLeading) {{
    Rect().frame(width: 260, height: 400).onTap {{ emit("back") }}
    {view}
}}"#
    );
    let viewport = Size { width: 260., height: 400. };
    Screen::open(&source, Surface { viewport, accessibility: true, ..Surface::default() })
}

impl Screen {
    fn spoken(&mut self, label: &str, action: impl FnOnce(u32) -> AccessAction) {
        let area = Frame { width: 260., height: 400., ..Frame::default() };
        let (nodes, rows) = self.page.told_nodes(&Host, area, &mut Host, None).unwrap().unwrap();
        let told = rows.iter().find(|row| row.label == label).unwrap();
        let row = nodes.iter().position(|node| node.instance == told.instance).unwrap();
        assert!(self.page.act_on_told(nodes, row, action(told.part), self.now, &mut Host).unwrap(), "{label}");
        self.hear();
    }
}

fn assert_frame(frame: Frame, wanted: [f64; 4], message: &str) {
    for (found, wanted) in [frame.x, frame.y, frame.width, frame.height].into_iter().zip(wanted) {
        assert!((found - wanted).abs() <= 0.001, "{message}: {found} versus {wanted}");
    }
}

#[test]
fn turned_segments_are_picked_where_they_are_drawn() {
    let mut screen = padded(
        r#"Segments(titles: ["One", "Two"], selected: -1).frame(width: 240, height: 40).padding(leading: 80).rotation(180)
        .onChange { emit("pick", newValue) }.onMenu { emit("menu", segment) }"#,
    );
    let area = Frame { width: 260., height: 400., ..Frame::default() };
    let told = screen.page.told(&Host, area, &mut Host).unwrap().unwrap();
    let nodes: Vec<_> = told.into_iter().filter(|row| row.role == ToldRole::RadioButton).collect();
    assert_eq!(nodes.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
    assert_frame(nodes[0].frame, [160., 3., 77., 34.], "One");
    assert_frame(nodes[1].frame, [83., 3., 77., 34.], "Two");
    assert_eq!(screen.pick(170.), "pick 0");
    assert_eq!(screen.pick(150.), "pick 1");
    for (x, event) in [(170., "menu 0"), (150., "menu 1")] {
        screen.input(&[Touch::ContextMenu { point: at(x, 20.), segments: None }]);
        assert_eq!(screen.take(), [event]);
    }
    for label in ["One", "Two"] {
        screen.spoken(label, AccessAction::Segment);
        screen.spoken(label, |part| AccessAction::Menu(Some(part as usize)));
    }
    assert_eq!(screen.take(), ["pick 0", "menu 0", "pick 1", "menu 1"]);
}

#[test]
fn a_screen_reader_scrolls_to_the_segment_it_reads() {
    let mut screen = padded(r#"ScrollView(.horizontal) { Segments(titles: ["One", "Two"], selected: 0).frame(width: 600, height: 40).padding(leading: 200) }.frame(width: 260, height: 40).id("scroll")"#);
    screen.spoken("Two", |part| AccessAction::Reveal(Some(part)));
    let scroll = screen.page.named_instance("scroll").unwrap() as usize;
    let layout = screen.page.snapshot().unwrap().layout;
    let offset = layout.layout.tree.offset(layout.element(scroll).unwrap()).x;
    assert!((offset - 337.).abs() <= 0.001, "{offset}");
}
