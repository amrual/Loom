use super::*;

#[test]
fn a_scroll_that_rests_ends_once_by_itself() {
    let source = r#"
        on liveScroll(phase) { if phase == "began" { emit("began") } else if phase == "ended" { emit("ended") } }
        ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()
    "#;
    let heard = watched(source, [200., 100.], |index, page, heard| {
        match index {
            0 | 2 => page.wheel_by([100., 50.], [0., -20.]),
            1 => {
                window::swap(&mut window::Kept::default());
                page.frame([200., 100.], 1., 0.);
                assert!(window::wake_is_asked(), "no frame is asked for the end");
                page.wait(0.1);
            }
            3 => page.wait(0.2),
            4 => {
                assert_eq!(*heard.borrow(), ["began"]);
                page.wait(0.2);
            }
            5 => page.wait(1.),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["began", "ended"]);
}

#[test]
fn a_wheel_that_turns_in_lines_is_a_live_scroll_that_fingers_end() {
    let source = r#"
        on liveScroll(phase, y) { if phase == "began" { emit("began", y) } else if phase == "changed" { emit("changed", y) } else { emit("ended", y) } }
        Scroll { VStack { for i in range(40) key i { Rect().fillWidth().frame(height: 50) } } }.fillWidth().fillHeight()
    "#;
    let lines = || gpui::ScrollDelta::Lines(gpui::point(0., -40. / crate::desktop::scroll::DEFAULT_LINE_HEIGHT_PX));
    watched(source, [400., 600.], |index, page, heard| {
        let turn = |delta| page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(200., 300.), delta, ..Default::default() }));
        let told = || heard.borrow().iter().map(|told| told.split(' ').next().unwrap_or_default().to_owned()).collect::<Vec<_>>();
        match index {
            0 | 1 => turn(lines()),
            2 => {
                assert_eq!(told(), ["began", "changed", "changed"]);
                assert!(heard.borrow()[2].contains("80"), "{:?}", heard.borrow());
                turn(gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-20.))));
            }
            3 => {
                assert_eq!(told(), ["began", "changed", "changed", "ended", "began", "changed"]);
                return false;
            }
            _ => return false,
        }
        page.wait(0.01);
        true
    });
}
