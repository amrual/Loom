use super::{PointerPage, ask, int, list, text};

pub(super) fn picker(color: &str) -> String {
    include_str!("../../../../Tests/Fixtures/color-picker-gesture.loom")
        .replace("__color__", color)
        .replace("__width__", "350")
        .replace("__height__", "122")
        .replace("__keep__", "color = newValue; ")
}

#[test]
fn pressing_the_plane_sets_hue_and_saturation_and_reports_both_events() {
    let page = PointerPage::at_size(&picker("#ff0000"), 0, [350, 122], 1., 0);
    page.send(0, [175., 41.], &[int(1)]);
    page.send(1, [175., 41.], &[vec![0], vec![1]]);
    assert_eq!(ask(page.0, &[text("read"), int(0)]).unwrap(), text("#80ffff"));
    assert_eq!(ask(page.0, &[text("read"), int(1)]).unwrap(), list(&[text("#80ffff"), text("#80ffff")]));
}
