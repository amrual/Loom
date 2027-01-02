use super::*;

#[test]
fn a_click_and_a_double_click_meet_the_words_of_an_indented_line_where_they_are_drawn() {
    let _guard = exclusive();
    let mut page = opened(
        r#"VStack(alignment: .leading) { Text(spans: [["text": "one", "link": "open"], ["text": " two\nthree"]]).selectable().firstLineIndent(39).frame(width: 220).font(size: 13).id("text") }.onLink { emit("open", url) }"#,
        vec![0],
    );
    page.flags |= 2;
    page.frame(1.);
    let [x, y, width, _] = places(&page)[0];
    let right = x + width - 39.;
    assert_eq!(clicked(&mut page, [right - 4., y + 8.], 2), "two");
    let left = (0..width as usize).map(|step| x + step as f64).find(|&at| clicked(&mut page, [at, y + 8.], 2) == "one").unwrap();
    page.frame(2.);
    page.click([left + 4., y + 8.]);
    assert_eq!(page.calls, ["open open"]);
}
