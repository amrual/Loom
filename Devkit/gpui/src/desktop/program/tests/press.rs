use super::*;

#[test]
fn a_filter_in_an_inner_page_leaves_the_keys_with_the_field() {
    let source = r#"
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40).id("search").onChange { emit("typed", newValue) }
            Media("filters").fillWidth().frame(height: 40)
        }
    "#;
    let mut inner = None;
    let told = Heard::default();
    let (heard, _) = film(source, [200., 80.], |index, page| {
        match index {
            0 => inner = Some(put_inside(page, "filters", r#"Rect().fillWidth().fillHeight().takesFocus(false).onTap { emit("filter") }"#, &told, "filters")),
            1 => {
                click(page, 100., 20.);
                click(page, 100., 60.);
            }
            2 => press(page, "a"),
            _ => return false,
        }
        true
    });
    assert_eq!(*told.borrow(), ["filters filter"]);
    assert_eq!(heard, [r#"typed Text("a")"#]);
}
