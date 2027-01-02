use super::*;

const PAGE: &str = r##"
    state changed = false
    VStack(alignment: .leading, spacing: 0) {
        ChartPreview(type: .line, series: [["id": "y", "name": "Joined", "color": "#34C759", "values": [10.0, 50.0, 20.0, 30.0]]], x: [1704067200.0, 1704153600.0, 1704240000.0, 1704326400.0], range: [0.2, 0.8], visible: ["y"]).frame(width: 200, height: 48).busy(changed)
        Rect().frame(width: 100, height: 40).cursor("pointingHand").onTap {}
    }
"##;

fn cursors(steps: &[&dyn Fn(&Page)]) -> String {
    let mut seen = String::new();
    film(PAGE, [200., 200.], |index, page| {
        if index > 0 {
            match page.cursor_kind() {
                0 => seen.push('-'),
                kind => seen += &kind.to_string(),
            }
        }
        steps.get(index as usize).map(|step| step(page)).is_some()
    });
    seen
}

#[test]
fn a_chart_keeps_its_pointer_over_its_window_and_a_press_keeps_the_pointer_it_began_with() {
    let places: Vec<_> = (0..20).flat_map(|row| [10., 60., 150.].map(|x| (x, 5. + 10. * row as f32))).collect();
    let moves: Vec<Box<dyn Fn(&Page)>> = places.into_iter().map(|(x, y)| Box::new(move |page: &Page| mouse_at(page, x, y, false)) as Box<dyn Fn(&Page)>).collect();
    let steps: Vec<&dyn Fn(&Page)> = moves.iter().map(|step| &**step).collect();
    assert_eq!(cursors(&steps), "------------------".to_owned() + "-33-33-33-33" + "11-11-11-11-" + "------------------");
    for (y, is_changed) in [10., 30.].map(|y| [(y, false), (y, true)]).concat() {
        let seen = cursors(&[&|page| assert!(page.set("changed", Input::Bool(is_changed))), &|page| mouse_at(page, 20., y, false), &|_| ()]);
        assert!(seen.ends_with('-'), "{y} {is_changed} {seen}");
    }
    for (start, cursor) in [((20., 30.), "-"), ((20., 120.), "1")] {
        let seen = cursors(&[
            &|page| mouse_at(page, start.0, start.1, false),
            &|page| hold(page, start.0, start.1),
            &|page| mouse_at(page, 150., 150., true),
            &|page| let_go(page, 150., 150.),
        ]);
        assert!(seen.ends_with(&format!("{cursor}-")), "{start:?} {seen}");
    }
}
