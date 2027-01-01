use super::*;
use loom_runtime::environment::{Environment, Translations};

const PERIODS: [&str; 3] = ["Shorter Period", "Longer Period", "Reset Range"];

fn strip(least: f64) -> Charts {
    Charts::open(
        400.,
        48.,
        &format!(
            r#"state range = [0, 1]
ChartPreview(type: .line, x: [1, 2, 3], series: [["values": [1, 2, 3]]], range: $range, minRange: {least})"#
        ),
    )
}

fn choose(charts: &mut Charts, [lower, upper]: [f64; 2]) {
    charts.set(
        0,
        Input::List(&[Input::Double(lower), Input::Double(upper)]),
    );
}

fn range(charts: &Charts) -> [f64; 2] {
    charts.part(0, |source, _, _| {
        source
            .target_range()
            .map(|range| [range.lower, range.upper])
            .unwrap()
    })
}

#[test]
fn a_period_keeps_its_middle_has_a_least_length_and_stays_inside_the_chart() {
    for (least, from, step, wanted) in [
        (0.05, [0.2, 0.8], 0, [0.29, 0.71]),
        (0.05, [0.29, 0.71], 1, [0.2, 0.8]),
        (0.05, [0.2, 0.3], 2, [0., 1.]),
        (0.3, [0.3, 0.7], 0, [0.35, 0.65]),
        (0.3, [0.35, 0.65], 0, [0.35, 0.65]),
        (0.05, [0., 0.35], 1, [0., 0.5]),
        (0.05, [0.65, 1.], 1, [0.5, 1.]),
        (0.05, [0.1, 0.9], 1, [0., 1.]),
        (0.05, [0., 1.], 1, [0., 1.]),
        (0.5, [0.2, 0.8], 0, [0.25, 0.75]),
    ] {
        let mut charts = strip(least);
        choose(&mut charts, from);
        assert_eq!(charts.offered(Role::Slider), PERIODS);
        charts.act(Role::Slider, step);
        let got = range(&charts);
        assert!(
            got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-12),
            "{from:?} {step} {got:?}"
        );
        assert!(!charts.act(Role::Slider, 3));
        assert_eq!(range(&charts), got);
    }
}

#[test]
fn a_range_is_told_in_whole_percent() {
    let mut charts = strip(0.05);
    assert_eq!(charts.said(Role::Slider), "Chart range: 0%–100%");
    choose(&mut charts, [0.254, 0.505]);
    assert_eq!(charts.said(Role::Slider), "Chart range: 25%–51%");
}

const THREE: &str = r#"[["name": "Joined"], ["name": "Left"], ["name": "Banned"]]"#;
const TWO: &str = r#"[["id": "joined", "name": "Joined"], ["id": "left", "name": "Left"]]"#;

#[test]
fn a_legend_tells_the_shown_series_and_offers_all_of_them() {
    let (three, two) = (&["Joined", "Left", "Banned"][..], &["Joined", "Left"][..]);
    for (list, visible, said, offered) in [
        (THREE, "", "Joined, Left, Banned", three),
        (
            THREE,
            ", visible: [true, false, true]",
            "Joined, Banned",
            three,
        ),
        (THREE, ", visible: [false, true, false]", "Left", three),
        (THREE, ", visible: [false, true]", "Left, Banned", three),
        (TWO, "", "Joined, Left", two),
        (TWO, ", visible: [false, true]", "Left", two),
    ] {
        let charts = Charts::open(400., 30., &format!("ChartLegend(series: {list}{visible})"));
        assert_eq!(charts.said(Role::Group), format!("Chart series: {said}"));
        assert_eq!(charts.offered(Role::Group), offered);
    }
}

#[test]
fn a_spoken_choice_switches_the_series_of_its_place() {
    let mut charts = Charts::open(
        400.,
        30.,
        &format!("state shown = null\nChartLegend(series: {TWO}, visible: $shown)"),
    );
    for (index, taken, shown) in [
        (0, true, "[left]"),
        (0, true, "[joined, left]"),
        (1, true, "[joined]"),
        (2, false, "[joined]"),
        (0, false, "[joined]"),
    ] {
        assert_eq!(charts.act(Role::Group, index), taken, "{index}");
        assert_eq!(charts.state(0), shown, "{index}");
    }
}

#[test]
fn an_opened_day_offers_pages_in_the_language_of_the_app() {
    let source = r#"VStack {
    Chart(type: .percent, x: [1, 2], series: [["values": [1, 2]], ["values": [3, 4]]], zoomToPie: true).frame(height: 250)
    ChartPreview(type: .percent, x: [1, 2], series: [["values": [1, 2]], ["values": [3, 4]]], zoomToPie: true).frame(height: 48)
}"#;
    let names = Translations::new([("VoiceOver.Common.Next", "Weiter")]).unwrap();
    let translated = Environment::default().with_translations(names.into());
    for (environment, next) in [(Environment::default(), "Next"), (translated, "Weiter")] {
        let surface = Surface {
            viewport: Size {
                width: 400.,
                height: 330.,
            },
            accessibility: true,
            ..Surface::default()
        };
        let page = Page::open_owned_with_environment(
            &compiled(source),
            Trust::App,
            &[],
            &[],
            environment,
            surface,
            &mut Room,
        );
        let mut charts = Charts {
            page: page.unwrap(),
            surface,
            calls: Vec::new(),
        };
        assert_eq!(charts.offered(Role::Slider), PERIODS);
        let top = charts.part(0, |_, _, frame| frame.y);
        charts.click(at(60., top + 150.));
        assert_eq!(charts.offered(Role::Slider), ["Previous", next]);
        assert_eq!(charts.said(Role::Slider), "Chart range: 0%–50%");
        assert!(!charts.act(Role::Slider, 0));
        assert!(charts.act(Role::Slider, 1));
        assert_eq!(charts.said(Role::Slider), "Chart range: 50%–100%");
        assert!(!charts.act(Role::Slider, 1) && !charts.act(Role::Slider, 2));
        assert!(charts.act(Role::Slider, 0));
        assert_eq!(charts.said(Role::Slider), "Chart range: 0%–50%");
    }
}

#[test]
fn an_error_is_told_before_the_loading_and_both_before_the_kind() {
    for (kind, count, more, said) in [
        ("stacked_bars", 3, "", "Chart: stackedBars, 3 series"),
        ("line", 2, "", "Chart: line, 2 series"),
        ("line", 3, ", title: \"Growth\"", "Growth: line, 3 series"),
        ("line", 2, ", loading: true", "Chart: Loading"),
        (
            "line",
            3,
            ", title: \"Growth\", loading: true",
            "Growth: Loading",
        ),
        (
            "line",
            2,
            ", loading: true, error: \"Offline\"",
            "Chart: Offline",
        ),
        (
            "line",
            3,
            ", title: \"Growth\", loading: true, error: \"Unavailable\"",
            "Growth: Unavailable",
        ),
    ] {
        let series = vec!["[\"values\": [1, 2]]"; count].join(", ");
        let source = format!("Chart(type: .{kind}, x: [1, 2], series: [{series}]{more})");
        let charts = Charts::open(400., 250., &source);
        assert_eq!(charts.said(Role::Image), said);
    }
}

#[test]
fn an_opened_day_is_told_as_a_pie() {
    let series = r#"[["values": [1, 2, 3]], ["values": [3, 2, 1]]]"#;
    let source = format!("Chart(type: .percent, x: [1, 2, 3], zoomToPie: true, series: {series})");
    let mut charts = Charts::open(332., 275., &source);
    for (point, said) in [
        (at(166., 140.), "Chart: pie, 2 series"),
        (at(24., 20.), "Chart: percent, 2 series"),
    ] {
        charts.click(point);
        assert_eq!(charts.said(Role::Image), said);
    }
}

#[test]
fn a_chart_that_stands_without_its_controls_tells_only_its_kind_and_the_shown_names() {
    let line = r#"Chart(type: .line, x: [1, 2], series: [["values": [1, 2]], ["values": [1, 2]]])"#;
    let source = format!("VStack {{ {line}\nChartLegend(series: {TWO}, visible: [false, true]) }}");
    let mut charts = Charts::open(400., 330., &source);
    assert_eq!(charts.said(Role::Image), "Chart: line, 2 series");
    assert_eq!(charts.said(Role::Group), "Chart series: Left");
    let rows = charts.page.spoken_nodes(&Room).unwrap();
    for (role, wanted) in [
        (Role::Image, ("Chart", "line")),
        (Role::Group, ("Chart series", "Left")),
    ] {
        let row = rows.iter().find(|row| row.role == role).unwrap();
        assert_eq!((&*row.label, row.value.as_deref().unwrap()), wanted);
    }
}

const MEMBERS: &str = r##"state days = [1704067200.0, 1704153600.0, 1704240000.0, 1704326400.0]
state series = [["id": "y0", "name": "Joined", "values": [10.0, 50.0, 20.0, 30.0]], ["id": "y1", "name": "Left", "values": [20.0, 40.0, 10.0, 30.0]]]
state range = [0.2, 0.8]
state visible = []
VStack(spacing: 0) {
    Chart(type: .KIND, series: series, x: days, range: $range, visible: $visibleMORE).fillWidth().frame(height: 250)
    ChartPreview(type: .KIND, series: series, x: days, range: $range, visible: $visible).fillWidth().frame(height: 48)
    ChartLegend(series: series, visible: $visible).fillWidth()
}"##;

fn members(kind: &str, more: &str) -> Charts {
    Charts::open(400., 380., &MEMBERS.replace("KIND", kind).replace("MORE", more))
}

#[test]
fn a_chart_its_preview_and_its_legend_are_read_in_order_and_take_no_press() {
    let charts = members("line", r#", title: "Members""#);
    let shown = charts.page.snapshot().unwrap();
    let read: Vec<_> = shown.access.iter().map(|node| (node.role, node.label.as_str(), node.value.as_deref().unwrap())).collect();
    assert_eq!(read, [(Role::Image, "Members", "line, 2 series"), (Role::Slider, "Chart range", "20%–80%"), (Role::Group, "Chart series", "Joined, Left")]);
    let names: Vec<Vec<String>> = shown.access.iter()
        .map(|node| offered_actions(shown.session, shown.layout, node.instance).unwrap().into_iter().map(|action| action.name).collect())
        .collect();
    assert_eq!(names, [vec![], PERIODS.map(str::to_owned).to_vec(), vec!["Joined".to_owned(), "Left".to_owned()]]);
    for node in shown.access {
        assert!(!allowed(shown.session, node).unwrap().has(Allowed::PRESS));
    }
}

#[test]
fn a_chart_action_from_before_a_zoom_is_ignored() {
    let mut charts = members("percent", ", zoomToPie: true");
    let (revision, row) = (charts.page.snapshot().unwrap().revision, charts.row(Role::Slider) as u32);
    charts.click(at(200., 100.));
    let value = charts.said(Role::Slider);
    let taken = charts.page.accessibility_action(revision, row, AccessAction::Chart(0), Tap::default(), &mut Room).unwrap();
    assert!(!taken);
    assert_eq!(charts.said(Role::Slider), value);
}
