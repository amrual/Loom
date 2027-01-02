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
