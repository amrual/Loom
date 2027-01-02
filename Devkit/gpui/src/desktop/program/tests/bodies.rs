use super::*;
use crate::desktop::window;

type Step<'a> = &'a dyn Fn(&Page, &Heard);

fn size(source: &str) -> [f32; 2] {
    if source.contains("sticky") { [200., 200.] } else { [320., 480.] }
}

fn run(source: &str, steps: &[Step<'_>]) {
    let mut next = 0;
    watched(source, size(source), |_, page, heard| {
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        page.wait(1. / 60.);
        step(page, heard);
        true
    });
    assert_eq!(next, steps.len());
}

fn center(page: &Page, id: &str) -> [f32; 2] {
    page.with(|page| {
        let instance = page.named_instance(id).unwrap();
        let frame = page.inspected_frame(instance).unwrap();
        [(frame.x + frame.width / 2.) as f32, (frame.y + frame.height / 2.) as f32]
    }).unwrap()
}

fn is_held(page: &Page) -> bool {
    page.read(|page| page.display.drawing().and_then(|scene| scene.physics_stats()).unwrap().4).unwrap()
}

fn cancel() {
    window::loom_host_send_mouse(4, 0., 0., false, 0);
}

#[test]
fn a_press_goes_to_a_scene_or_to_a_physics_container_never_to_both() {
    let source = r#"
        import p2d
        on tap3d(id, x, y, z) { emit("tap3d") }
        ZStack(align: .topLeading) {
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.frame(width: 320, height: 480)
            Physics(gravity: [0, 0]) {
                Circle().frame(width: 80, height: 80).offset(x: 20, y: 20).body(.dynamic, drag: true).id("a")
            }.frame(width: 320, height: 150)
        }.frame(width: 320, height: 480)
    "#;
    let (start, dropped) = (Cell::new([0f32; 2]), Cell::new([0f32; 2]));
    let mut steps: Vec<Step<'_>> = Vec::new();
    let press = |page: &Page, _: &Heard| {
        start.set(center(page, "a"));
        let [x, y] = start.get();
        hold(page, x, y);
    };
    let drag = |page: &Page, _: &Heard| mouse_at(page, start.get()[0] + 120., start.get()[1], true);
    let release = |page: &Page, _: &Heard| let_go(page, start.get()[0] + 120., start.get()[1]);
    let tap = |page: &Page, heard: &Heard| {
        dropped.set(center(page, "a"));
        assert!(dropped.get()[0] > start.get()[0] + 60.);
        assert_eq!(*heard.borrow(), [""; 0]);
        click(page, 160., 240.);
    };
    let check = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), ["tap3d"]);
        assert!((center(page, "a")[0] - dropped.get()[0]).abs() <= 40.);
    };
    let rest = |_: &Page, _: &Heard| ();
    steps.extend([&rest as Step<'_>, &press, &drag]);
    steps.extend([&rest as Step<'_>; 30]);
    steps.extend([&release as Step<'_>, &tap, &check]);
    run(source, &steps);
}

#[test]
fn a_cancelled_press_runs_no_tap_and_no_drop() {
    let source = r#"
        on drop(id, x, y, vx, vy) { emit("drop") }
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 80, height: 40).onTap { emit("tap") }.offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
        }.frame(width: 320, height: 480)
    "#;
    let start = Cell::new([0f32; 2]);
    let press = |page: &Page, _: &Heard| {
        start.set(center(page, "card"));
        let [x, y] = start.get();
        hold(page, x, y);
        assert!(is_held(page));
    };
    let lose = |page: &Page, _: &Heard| {
        cancel();
        assert!(!is_held(page));
        let_go(page, start.get()[0], start.get()[1]);
    };
    let again = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), [""; 0]);
        let [x, y] = start.get();
        hold(page, x, y);
        assert!(is_held(page));
        mouse_at(page, x + 60., y, true);
    };
    let lose_dragged = |page: &Page, _: &Heard| {
        cancel();
        assert!(!is_held(page));
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), [""; 0]);
    let rest = |_: &Page, _: &Heard| ();
    let mut steps: Vec<Step<'_>> = vec![&rest, &press, &lose, &again];
    steps.extend([&rest as Step<'_>; 6]);
    steps.extend([&lose_dragged as Step<'_>, &check]);
    run(source, &steps);
}

#[test]
fn fields_and_press_handlers_work_on_a_draggable_body() {
    let source = r#"
        state query = ""
        Physics(gravity: [0, 0]) {
            VStack(spacing: 0) {
                SearchField("Search", text: $query).onChange { emit("typed") }.frame(width: 160, height: 30).id("search")
                Rect().frame(width: 160, height: 40).onPress { emit("pressed", pressed) }.id("handle")
            }.offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
        }.frame(width: 320, height: 480)
    "#;
    let rest = |_: &Page, _: &Heard| ();
    let field = |page: &Page, _: &Heard| {
        let [x, y] = center(page, "search");
        hold(page, x, y);
        assert!(!is_held(page));
        let_go(page, x, y);
    };
    let write = |page: &Page, _: &Heard| press(page, "z->z");
    let handle = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), ["typed"]);
        let [x, y] = center(page, "handle");
        hold(page, x, y);
        assert!(is_held(page));
        assert_eq!(*heard.borrow(), ["typed", "pressed Bool(true)"]);
        let_go(page, x, y);
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), ["typed", "pressed Bool(true)", "pressed Bool(false)"]);
    run(source, &[&rest, &field, &write, &handle, &check]);
}

#[test]
fn a_body_under_another_view_does_not_take_the_press() {
    let source = r##"
        on tap(x, y) { emit("background") }
        ZStack(align: .topLeading) {
            Rect().fill("#222222").frame(width: 320, height: 480)
            Physics(gravity: [0, 0]) {
                Rect().frame(width: 120, height: 60).offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
            }.frame(width: 320, height: 480)
            Button("Go") { emit("go") }.frame(width: 60, height: 30).offset(x: 30, y: 30).id("go")
        }.frame(width: 320, height: 480)
    "##;
    let rest = |_: &Page, _: &Heard| ();
    let button = |page: &Page, _: &Heard| {
        let [x, y] = center(page, "go");
        hold(page, x, y);
        assert!(!is_held(page));
        let_go(page, x, y);
    };
    let body = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), ["go"]);
        hold(page, 120., 60.);
        assert!(is_held(page));
        let_go(page, 120., 60.);
        click(page, 250., 300.);
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), ["go", "background"]);
    run(source, &[&rest, &button, &body, &check]);
}

#[test]
fn a_click_beside_the_text_of_a_wide_pinned_header_reaches_the_row() {
    let source = r#"
        ScrollView { List(spacing: 0) { for i in range(0, 36) key i {
            if i % 6 == 0 { Text("Head").fillWidth().frame(height: 30).sticky() } else { Rect().fillWidth().frame(height: 40).onTap { emit("row", i) } }
        } } }.fillWidth().fillHeight()
    "#;
    let rest = |_: &Page, _: &Heard| ();
    let roll = |page: &Page, _: &Heard| page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(50., 100.), delta: gpui::ScrollDelta::Pixels(at(0., -100.)), ..Default::default() }));
    let on_text = |page: &Page, _: &Heard| click(page, 5., 15.);
    let beside = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), [""; 0]);
        click(page, 150., 15.);
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), ["row Int(3)"]);
    run(source, &[&rest, &roll, &rest, &on_text, &beside, &check]);
}
