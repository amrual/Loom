use super::*;
use crate::desktop::window;

type Step<'a> = &'a dyn Fn(&Page, &Heard);

fn run(source: &str, steps: &[Step<'_>]) {
    let mut next = 0;
    watched(source, [320., 480.], |_, page, heard| {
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
    };
    let lose = |page: &Page, _: &Heard| {
        assert!(is_held(page));
        cancel();
    };
    let late = |page: &Page, _: &Heard| {
        assert!(!is_held(page));
        let_go(page, start.get()[0], start.get()[1]);
    };
    let again = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), [""; 0]);
        let [x, y] = start.get();
        hold(page, x, y);
    };
    let drag = |page: &Page, _: &Heard| {
        assert!(is_held(page));
        mouse_at(page, start.get()[0] + 60., start.get()[1], true);
    };
    let lose_dragged = |_: &Page, _: &Heard| cancel();
    let check = |page: &Page, heard: &Heard| {
        assert!(!is_held(page));
        assert_eq!(*heard.borrow(), [""; 0]);
    };
    let rest = |_: &Page, _: &Heard| ();
    let mut steps: Vec<Step<'_>> = vec![&rest, &press, &lose, &late, &again, &drag];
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
    };
    let field_up = |page: &Page, _: &Heard| {
        assert!(!is_held(page));
        let [x, y] = center(page, "search");
        let_go(page, x, y);
    };
    let write = |page: &Page, _: &Heard| press(page, "z->z");
    let handle = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), ["typed"]);
        let [x, y] = center(page, "handle");
        hold(page, x, y);
    };
    let handle_up = |page: &Page, heard: &Heard| {
        assert!(is_held(page));
        assert_eq!(*heard.borrow(), ["typed", "pressed Bool(true)"]);
        let [x, y] = center(page, "handle");
        let_go(page, x, y);
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), ["typed", "pressed Bool(true)", "pressed Bool(false)"]);
    run(source, &[&rest, &field, &field_up, &write, &handle, &handle_up, &check]);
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
    };
    let button_up = |page: &Page, _: &Heard| {
        assert!(!is_held(page));
        let [x, y] = center(page, "go");
        let_go(page, x, y);
    };
    let body = |page: &Page, heard: &Heard| {
        assert_eq!(*heard.borrow(), ["go"]);
        hold(page, 120., 60.);
    };
    let body_up = |page: &Page, _: &Heard| {
        assert!(is_held(page));
        let_go(page, 120., 60.);
        click(page, 250., 300.);
    };
    let check = |_: &Page, heard: &Heard| assert_eq!(*heard.borrow(), ["go", "background"]);
    run(source, &[&rest, &button, &button_up, &body, &body_up, &check]);
}
