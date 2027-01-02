use super::{look::Look, queries::query, stage::{Stage, eased, near, within}};
use loom_motion::Curve;
use loom_runtime::{access::AccessHost, model::Frame, session::{Input, Input::{Bool, Int, Text}}};
use std::collections::{BTreeMap, BTreeSet};

const DAY: [f64; 4] = [1.; 4];
const NIGHT: [f64; 4] = [36. / 255., 36. / 255., 38. / 255., 1.];
const RED: [f64; 4] = [1., 0., 0., 1.];
const GREEN: [f64; 4] = [0., 1., 0., 1.];
const BLUE: [f64; 4] = [0., 0., 1., 1.];
const TURNS: &str = "state on = false\nstate gone = false\non turn() { withAnimation(1) { on = !on } }\n";
const BOX: &str = r#"ZStack(alignment: .topLeading) { Rect().frame(width: 40, height: 40).offset(x: on ? 100 : 0).id("box") }.fillWidth().fillHeight()"#;

impl Stage {
    fn paint(&mut self, time: f64, changes: &[(&str, Input<'_>)]) -> (Look, Option<f64>) {
        let wake = self.draw(time, changes);
        (self.look("box"), wake)
    }

    fn send(&self, handler: &str) {
        assert!(self.page(|live| live.page.session().has_handler(handler)), "{handler}");
        self.ask(&[Input::Text("send"), Input::Double(self.time), Input::List(&[Input::Int(1), Input::Text(handler), Input::List(&[])])]);
    }

    fn turn(&self) {
        self.send("turn");
    }

    fn drawn_instance(&self) -> f32 {
        self.page(|live| live.page.snapshot().unwrap().display.drawing().unwrap().shaders[0].instances.as_ref().unwrap()[0].values[0])
    }
}

fn turning(view: &str) -> Stage {
    Stage::open(&format!("{TURNS}{view}"))
}

fn entering_below(height: u32) -> Stage {
    let mut stage = turning(&format!(r##"VStack {{ Spinner() ScrollView {{ VStack(spacing: 0) {{
        Rect().fill("#00ff00").frame(width: 60, height: {height})
        if on {{ Rect().fill("#ff0000").frame(width: 20, height: 20) }}
    }} }}.scrollIndicators(false).frame(width: 100, height: 100) }}.frame(width: 200, height: 200)"##));
    stage.draw(0., &[]);
    stage.turn();
    stage
}

#[test]
fn a_view_that_enters_out_of_sight_leaves_a_spinner_to_the_window() {
    let mut stage = entering_below(240);
    for time in [0., 0.3, 0.7] {
        assert_eq!(stage.draw(time, &[]), None, "{time}");
        assert!(stage.page(|live| live.page.snapshot().unwrap().layout.has_entrances()), "{time}");
        assert!(!stage.page(|live| live.page.host_motion_schedule().0), "{time}");
        assert_eq!(crate::page_wait(stage.id, time, true), Some(f64::INFINITY), "{time}");
    }
}

#[test]
fn an_effect_with_a_rate_tells_its_host_when_it_is_due() {
    for (rate, wait, wake) in [("", 0., 1. / 60.), (", fps: 30", 0.025, 0.025), (", fps: 4", 0.1875, 0.1875)] {
        let mut stage = Stage::open(&format!(r#"Rect().frame(width: 62, height: 62).distortionEffect("wave", animated: true{rate})"#));
        let told = stage.draw(1., &[]).unwrap();
        let waits = [crate::page_wait(stage.id, 1., true).unwrap(), crate::page_wait(stage.id, 1., false).unwrap(), told, stage.due().unwrap()];
        for (found, wanted) in waits.into_iter().zip([wait, wait, wake, wake]) {
            assert!((found - wanted).abs() < 1e-9, "{rate}: {waits:?}");
        }
    }
}

#[test]
fn a_view_that_enters_in_sight_beside_a_spinner_gets_its_frames() {
    let mut stage = entering_below(40);
    for time in [0., 0.3, 0.7] {
        assert!(stage.draw(time, &[]).is_some(), "{time}");
        assert!(stage.page(|live| live.page.host_motion_schedule().0), "{time}");
        assert_eq!(crate::page_wait(stage.id, time, true), Some(0.), "{time}");
    }
    assert_eq!(stage.draw(1.2, &[]), None);
    assert_eq!(crate::page_wait(stage.id, 1.2, true), Some(f64::INFINITY));
}

#[test]
fn a_recycled_row_starts_with_its_own_look() {
    let mut stage = Stage::ready(r##"
        ScrollView { List(spacing: 0) { for row in range(400) key row {
            ZStack(alignment: row % 2 == 0 ? .leading : .trailing) {
                Rect().fill(row % 2 == 0 ? "#ff0000" : "#0000ff").frame(width: 20, height: 20).animation(duration: 1, curve: "linear")
                MetalView("quad", "red", instances: [["x": 2 + row % 180, "y": 10, "width": 4, "height": 4]])
                    .frame(width: 200, height: 20).animation(duration: 1, curve: "linear")
            }.frame(height: 20).fillWidth().opacity(row % 3 == 0 ? 0.5 : 1).animation(duration: 1, curve: "linear").id("\(row)")
        } } }.fillWidth().fillHeight().scrollIndicators(false).id("scroll")
    "##);
    let mut names: BTreeMap<u32, BTreeSet<i64>> = BTreeMap::new();
    for frame in 1..=20 {
        stage.scroll("scroll", f64::from(frame) * 210.);
        assert_eq!(stage.draw(f64::from(frame) / 60., &[]), None, "{frame}");
        let rows = stage.page(|live| {
            let s = live.page.snapshot().unwrap();
            let elements = (0..s.session.instances().len()).filter_map(|at| s.layout.element(at));
            elements.filter_map(|element| Some((element, s.layout.id(s.session, element).parse().ok()?))).collect::<Vec<(u32, i64)>>()
        });
        for (element, row) in rows {
            names.entry(element).or_default().insert(row);
            let look = stage.look(&row.to_string());
            assert_eq!((look.opacity, look.moves), (if row % 3 == 0 { 0.5 } else { 1. }, false), "{row}");
        }
    }
    assert!(names.values().any(|rows| rows.len() > 1));
}

#[test]
fn rows_moved_together_with_the_scroll_offset_stay_in_place() {
    let mut stage = Stage::open(r#"
        state lead = 0
        ScrollView { List { Rect().frame(height: 50 + lead).fillWidth()
            Rect().frame(height: 50).fillWidth().animation(duration: 1, curve: "linear").id("box")
            Rect().frame(height: 900).fillWidth() } }.fillWidth().fillHeight().scrollIndicators(false).id("scroll")
    "#);
    stage.paint(0., &[]);
    stage.scroll("scroll", 40.);
    stage.paint(1., &[]);
    stage.scroll("scroll", 70.);
    let (carried, wake) = stage.paint(2., &[("lead", Int(30))]);
    assert_eq!((carried.frame.y, wake), (80., None));
    assert_eq!(stage.paint(3., &[("lead", Int(0))]).0.frame.y, 80.);
    assert_eq!(stage.paint(3.5, &[]).0.frame.y, 65.);
    stage.scroll("scroll", 100.);
    assert_eq!(stage.paint(3.5, &[("lead", Int(30))]).0.frame.y, 95.);
    assert_eq!(stage.paint(4., &[]).0.frame.y, 80.);
}

#[test]
fn an_edit_and_the_whole_list_leave_the_other_rows_as_they_are() {
    use Input::{Double, List, Null, Record, Text};
    let records = |rows: &[(i64, i64)]| rows.iter().map(|&(key, height)| [("k", Int(key)), ("h", Int(height))]).collect::<Vec<_>>();
    let rows: Vec<_> = (0..60).map(|key| (key, 20)).collect();
    for (at, removed, inserted) in [(24, 1, Some((24, 30))), (50, 1, Some((50, 30))), (5, 1, Some((5, 30))), (60, 0, Some((60, 20))), (0, 0, Some((60, 20))), (59, 1, None), (5, 1, None)] {
        let mut changed = rows.clone();
        changed.splice(at..at + removed, inserted);
        let looks = [false, true].map(|whole| {
            let mut stage = Stage::open(r#"
                state rows = []
                state on = false
                ScrollView { List(spacing: 0) { for row in rows key row.k {
                    Rect().frame(width: 40, height: row.h).opacity(on ? 1 : 0.5).animation(duration: 1, curve: "linear").id("r\(row.k)")
                } } }.fillWidth().fillHeight().scrollIndicators(false).id("scroll")
            "#);
            let set = |stage: &mut Stage, time, rows: &[(i64, i64)]| {
                let records = records(rows);
                stage.draw(time, &[("rows", List(&records.iter().map(|row| Record(row)).collect::<Vec<_>>()))]);
            };
            let anchor = |stage: &Stage, known| {
                let revision = stage.page(|live| live.page.snapshot().unwrap().revision);
                assert!(super::page_presented(stage.id, revision));
                query(stage.id, &[Text("popoverAnchor"), Text("r26"), Null, Int(0), known])
            };
            let known = |stage: &Stage| (20..29).filter(|&key| key != at as i64).map(|key| {
                let name = format!("r{key}");
                (stage.identity(&name), stage.element(&name))
            }).collect::<Vec<_>>();
            set(&mut stage, 0., &rows);
            stage.scroll("scroll", 400.);
            stage.draw(1., &[]);
            stage.draw(2., &[("on", Bool(true))]);
            stage.draw(2.25, &[]);
            let before = known(&stage);
            let opened = anchor(&stage, Null).unwrap();
            let receipt = [Int(stage.id as i64), Int(i64::from_le_bytes(opened[8..16].try_into().unwrap()))];
            if whole {
                set(&mut stage, 2.5, &changed);
            } else {
                let record = inserted.map(|row| records(&[row]).remove(0));
                let key = Int(at as i64);
                let place = Int(at as i64);
                let edit = match &record {
                    None => vec![Int(3), key, place],
                    Some(record) if removed == 0 => vec![Int(0), place, Record(record)],
                    Some(record) => vec![Int(1), key, Record(record), place],
                };
                stage.ask(&[Text("send"), Double(2.5), List(&[Int(7), Int(0), Null, Null, List(&[List(&edit)])])]);
                stage.draw(2.5, &[]);
            }
            assert_eq!(known(&stage), before, "{at} {whole}");
            let menu = anchor(&stage, List(&receipt)).unwrap();
            assert_eq!(menu[8..16], opened[8..16], "{at} {whole}");
            let looks: Vec<_> = (20..29).map(|key| stage.look(&format!("r{key}"))).collect();
            assert!(looks.iter().all(|look| look.opacity == 0.75), "{at} {whole} {looks:?}");
            (looks, stage.offset("scroll"), menu[16..].to_vec())
        });
        assert_eq!(looks[0], looks[1], "{at}");
        assert_eq!(looks[0].0[0].frame.y - looks[0].1, 0., "{at}");
    }
}

#[test]
fn drawn_instances_take_the_curve_of_the_update_unless_they_have_their_own() {
    let view = r#"MetalView("quad", "red", instances: [["x": on ? 72 : 12, "y": 10, "width": 4, "height": 4]]).frame(width: 100, height: 20)"#;
    for own in [false, true] {
        let mut stage = turning(&format!("{view}{}", if own { ".animation(duration: 2)" } else { "" }));
        assert_eq!(stage.draw(0., &[]), None);
        stage.turn();
        assert!(stage.draw(1., &[]).is_some());
        assert_eq!(stage.drawn_instance(), 12.);
        assert!(stage.draw(1.5, &[]).is_some());
        assert!(stage.drawn_instance() > 12. && stage.drawn_instance() < 72.);
        assert_eq!(stage.draw(2.1, &[]).is_some(), own);
        assert_eq!(stage.drawn_instance() < 72., own);
        assert_eq!(stage.draw(3.1, &[]), None);
        assert_eq!(stage.drawn_instance(), 72.);
        stage.reduces_motion = true;
        stage.turn();
        assert_eq!(stage.draw(4., &[]), None);
        assert_eq!(stage.drawn_instance(), 12.);
    }
}

#[test]
fn gradient_tracks_wake_only_for_rows_that_fit_the_gradient() {
    let gradient = r##".gradient(colors: ["#ffffff", "#000000"])"##;
    let places = "gradientStops: [[0], [1]]";
    let colors = r##"gradientColors: [["#ff0000", "#000000", "#ffffff"], ["#0000ff", "#000000", "#ffffff"]]"##;
    let valid_places = "gradientStops: [[0, 0.5], [0.5, 1]]";
    let valid_colors = r##"gradientColors: [["#ff0000", "#000000"], ["#0000ff", "#000000"]]"##;
    for (base, rows, moves) in [
        (gradient, places.to_owned(), false),
        (gradient, colors.to_owned(), false),
        (gradient, format!("{places}, {colors}"), false),
        (gradient, valid_places.to_owned(), true),
        (gradient, valid_colors.to_owned(), true),
        (gradient, format!("{places}, {valid_colors}"), true),
        (gradient, format!("{valid_places}, {colors}"), true),
        (r##".gradient(colors: ["#ffffff"])"##, r##"gradientColors: [["#ff0000"], ["#0000ff"]]"##.to_owned(), true),
    ] {
        let mut stage = Stage::open(&format!(r#"Rect().frame(width: 40, height: 40){base}.keyframes({rows}, duration: 1, curve: "linear").id("box")"#));
        let stops = |stage: &Stage| stage.page(|live| {
            let snapshot = live.page.snapshot().unwrap();
            snapshot.display.drawing().unwrap().stops.clone()
        });
        let started = stage.draw(2., &[]);
        let first = stops(&stage);
        let middle = stage.draw(2.5, &[]);
        let halfway = stops(&stage);
        assert_eq!(stage.draw(3.1, &[]), None, "{rows}");
        let end = stops(&stage);
        assert_eq!(first != halfway, moves, "{rows}");
        assert_eq!(first != end, moves, "{rows}");
        assert_eq!(started.is_some(), moves, "{rows}");
        assert_eq!(middle.is_some(), moves, "{rows}");
    }
}

#[test]
fn an_animated_update_moves_resizes_fades_and_recolors() {
    let mut stage = turning(r##"
        ZStack(alignment: .topLeading) {
            Rect().fill(on ? "#0000ff" : "#ff0000").frame(width: on ? 80 : 40, height: 40).margin(leading: on ? 60 : 0).cornerRadius(on ? 20 : 0)
                .opacity(on ? 0.5 : 1).scale(on ? 2 : 1).blur(on ? 4 : 0).border("#00ff00", on ? 4 : 2).id("box")
        }.fillWidth().fillHeight()
    "##);
    assert_eq!(stage.draw(0., &[]), None);
    stage.turn();
    let (first, wake) = stage.paint(1., &[]);
    assert_eq!((first.frame, first.opacity), (Frame { x: 0., y: 0., width: 40., height: 40. }, 1.));
    assert!(wake.is_some());
    let (look, half) = (stage.paint(1.5, &[]).0, eased(0.5));
    near(look.frame.x, 60. * half);
    near(look.frame.width, 40. + 40. * half);
    near(look.opacity, 1. - 0.5 * half);
    near(look.scale, 1. + half);
    near(look.radii[0], 20. * half);
    near(look.border, 2. + 2. * half);
    near(look.blur.unwrap(), 4. * half);
    within(look.fill[2], half, 0.01);
    let (last, wake) = stage.paint(2., &[]);
    assert_eq!((last.frame, wake), (Frame { x: 60., y: 0., width: 80., height: 40. }, None));
    assert_eq!(stage.draw(3., &[]), None);
    assert!(!stage.look("box").covers);
}

#[test]
fn stroke_changes_only_wake_a_drawable_line() {
    for (shape, draws) in [
        ("Rect()", false),
        (r##"Rect().border("#ff0000", 2)"##, false),
        (r##"Rect().border("#ff0000", 2, dash: [4, 4])"##, true),
        (r##"Path("M0 0 H100").border("#ff0000", 2)"##, true),
        (r##"Svg("""<svg viewBox="0 0 100 10"><path d="M0 5 H100" stroke="#ff0000"/></svg>""")"##, true),
    ] {
        let mut stage = Stage::open(&format!(r#"state on = false
            {shape}.animation(duration: 1, curve: "linear").stroke(end: on ? 1 : 0.25).frame(width: 100, height: 10).id("box")"#));
        assert_eq!(stage.draw(2., &[]), None, "{shape}");
        assert_eq!(stage.draw(3., &[("on", Bool(true))]).is_some(), draws, "{shape}");
        assert_eq!(stage.draw(3.5, &[]).is_some(), draws, "{shape}");
        if draws {
            assert_eq!(stage.look("box").trim, Some(0.625), "{shape}");
        }
        assert_eq!(stage.draw(4.1, &[]), None, "{shape}");
    }
}

#[test]
fn an_animated_update_morphs_paths_draws_lines_and_casts_shadows() {
    let mut stage = turning(r##"
        state more = false
        ZStack(alignment: .topLeading) {
            Path(on ? (more ? "M0 0 L80 0" : "M0 0 L40 0") : "M0 0 L0 40").contentMode("original").border("#000000", 2).stroke(start: 0, end: on ? (more ? 0.75 : 1) : 0.25).frame(width: 40, height: 40).id("line")
            Path(on ? (more ? "M0 0 L10 20" : "M0 0 L10 10") : "M0 0 L10 5").border("#000000", 2).frame(width: 100, height: 100).id("fitted")
            Rect().fill("#ffffff").frame(width: 40, height: 40).border("#000000", top: on ? (more ? 30 : 20) : 4)
                .shadow(color: "#000000", radius: on ? (more ? 20 : 12) : 4, x: on ? (more ? 16 : 8) : 0, y: 0, opacity: on ? (more ? 1 : 0.75) : 0.25).id("box")
            Rect().frame(width: 40, height: 40).border("#000000", top: on ? 20 : 4, bottom: more ? 8 : 0).id("switched")
        }.fillWidth().fillHeight()
    "##);
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    let part = |from: f64, to: f64| from + (to - from) * eased(0.5);
    let steps = [
        (false, [20., 12., 8., 0.75, 1.], 40., [0., 2.5, 10., 7.5, 0., 0., 10., 10.]),
        (true, [30., 20., 16., 1., 0.75], 80., [-5., 5., 15., 15., 0., 0., 10., 20.]),
    ];
    for (more, ends, line, fitted) in steps {
        let (look, wake) = stage.paint(1.5, &[("more", Bool(more))]);
        assert!(wake.is_some());
        assert_eq!(stage.look("switched").side.is_none(), more);
        let values = [look.side, look.shadow_radius, look.shadow_x, look.shadow_opacity, stage.look("line").trim].map(Option::unwrap);
        for ((value, from), to) in values.into_iter().zip([4., 4., 0., 0.25, 0.25]).zip(ends) {
            within(value, part(from, to), 1e-5);
        }
        let outlines = [("line", [0., 0., part(0., line), part(40., 0.)]), ("fitted", std::array::from_fn(|at| part(fitted[at], fitted[at + 4])))];
        for (name, wanted) in outlines {
            let points = stage.look(name).path.unwrap();
            assert_eq!(points.len(), 4, "{name}");
            for (point, value) in points.into_iter().zip(wanted) {
                within(point, value, 1e-5);
            }
        }
    }
    let ((last, wake), line) = (stage.paint(2., &[]), stage.look("line"));
    assert_eq!((last.side, last.shadow_radius, wake), (None, Some(20.), None));
    assert_eq!((line.path, line.trim), (None, None));
}

#[test]
fn corners_follow_a_view_that_only_its_parent_resizes() {
    let mut stage = turning(r##"ZStack(alignment: .topLeading) { ZStack { Rect().fill("#ff0000").cornerRadius(50).fillWidth().fillHeight().id("box") }.frame(width: 100, height: on ? 20 : 60) }.fillWidth().fillHeight()"##);
    stage.draw(0., &[]);
    stage.turn();
    near(stage.paint(1., &[]).0.radii[0], 30.);
    let half = stage.paint(1.5, &[]).0;
    near(half.radii[0], 30. - 20. * eased(0.5));
    near(half.frame.height, 60. - 40. * eased(0.5));
}

#[test]
fn a_view_with_a_mask_is_drawn_while_an_update_moves_another() {
    let mut stage = turning(r#"
        ZStack(alignment: .topLeading) {
            Image("masked").frame(width: 20, height: 20).keyframes(maskWidth: [10, 10], duration: 10, curve: "linear").id("masked")
            Image("moved").frame(width: 20, height: 20).margin(leading: on ? 100 : 0).id("box")
        }.fillWidth().fillHeight()
    "#);
    stage.draw(0., &[]);
    stage.turn();
    stage.draw(1., &[]);
    stage.draw(1.5, &[]);
    let drawn = stage.pictures();
    assert_eq!(drawn["masked"], Frame { x: 0., y: 0., width: 20., height: 20. });
    near(drawn["moved"].x, 100. * eased(0.5));
    assert_eq!(stage.look("masked").mask_width, Some(10.));
}

#[test]
fn only_an_animated_update_that_changes_something_moves_a_view() {
    let mut stage = turning(&format!("on jump() {{ on = !on }}\non idle() {{ withAnimation(1) {{ on = on }} }}\n{BOX}"));
    stage.draw(0., &[]);
    stage.instance("box");
    stage.send("jump");
    assert!(!stage.look("box").covers);
    assert_eq!(stage.draw(1., &[]), None);
    stage.send("idle");
    assert_eq!(stage.draw(2., &[]), None);
    assert!(!stage.look("box").covers);
    assert_eq!(stage.paint(2., &[]).0.offset[0], 100.);
    stage.turn();
    assert!(stage.paint(3., &[]).1.is_some());
}

#[test]
fn a_numeric_animation_uses_the_duration_limit_of_the_document() {
    use loom_compiler::Trust;
    let source = r##"state on = false
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 40, height: 40).offset(x: on ? 100 : 0).animation(1000).id("box")
        }.fillWidth().fillHeight()"##;
    for (trust, access, limit) in [(Trust::Untrusted, 0, 10.), (Trust::User, 1, 600.), (Trust::App, 2, 600.)] {
        let document = super::form_tests::compiled(source, trust).unwrap().document;
        let mut stage = Stage::open_document(source, document, access);
        assert_eq!(stage.draw(0., &[]), None);
        assert!(stage.draw(1., &[("on", Bool(true))]).is_some());
        let (after, wake) = stage.paint(12., &[]);
        if limit == 10. {
            within(after.offset[0], 100., 0.01);
            assert_eq!(wake, None);
        } else {
            assert!(after.offset[0] < 50.);
            assert!(wake.is_some());
        }
        let (end, wake) = stage.paint(1. + limit, &[]);
        within(end.offset[0], 100., 0.01);
        assert_eq!(wake, None);
    }
}

#[test]
fn the_animation_of_a_view_wins_over_the_update() {
    let mut stage = turning(r##"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).offset(x: on ? 100 : 0).animation(duration: 2, curve: "linear").id("box")
            Rect().frame(width: 40, height: 40).offset(x: on ? 100 : 0).fill(on ? "#0000ff" : "#ff0000").colorAnimation(duration: 2, curve: "linear").id("color")
        }.fillWidth().fillHeight()
    "##);
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    near(stage.paint(1.5, &[]).0.offset[0], 25.);
    let color = stage.look("color");
    near(color.offset[0], 100. * eased(0.5));
    assert_eq!(color.fill, [0.75, 0., 0.25, 1.]);
}

#[test]
fn an_update_during_another_one_goes_on_from_what_is_shown() {
    for color in ["", ".colorAnimation(duration: 1)"] {
        let mut stage = turning(&format!(r#"state x = 0
            ZStack(alignment: .topLeading) {{ Rect().frame(width: 40, height: 40).offset(x: on ? 100 : x).opacity(x == 0 ? 1 : 0.5){color}.id("box") }}.fillWidth().fillHeight()"#));
        stage.draw(0., &[]);
        stage.turn();
        stage.paint(1., &[]);
        let shown = 100. * eased(0.5);
        stage.turn();
        near(stage.paint(1.5, &[]).0.offset[0], shown);
        let (redirected, wake) = stage.paint(2., &[("x", Int(40))]);
        near(redirected.offset[0], shown + (40. - shown) * eased(0.5));
        assert_eq!(redirected.opacity, 0.5);
        assert!(wake.is_some());
        let (last, wake) = stage.paint(2.5, &[]);
        assert_eq!((last.offset[0], wake), (40., None));
        assert_eq!(stage.paint(3., &[("x", Int(60))]).0.offset[0], 60.);
    }
}

#[test]
fn updates_between_two_frames_share_the_longer_animation() {
    let mut stage = turning(r#"state wide = false
        on widen() { withAnimation(0.5) { wide = true } }
        ZStack(alignment: .topLeading) { Rect().frame(width: wide ? 80 : 40, height: 40).offset(x: on ? 100 : 0).id("box") }.fillWidth().fillHeight()"#);
    stage.draw(0., &[]);
    for action in ["turn", "widen"] {
        stage.send(action);
        stage.place();
    }
    assert_eq!(stage.paint(1., &[]).0.offset[0], 0.);
    let look = stage.paint(1.5, &[]).0;
    near(look.offset[0], 100. * eased(0.5));
    near(look.offset[0] / 100., (look.frame.width - 40.) / 40.);
}

#[test]
fn the_host_can_give_the_update_a_spring() {
    let mut stage = turning(r#"ZStack { Rect().frame(width: 40, height: 40).offset(x: on ? 100 : 0).id("box") }.fillWidth().fillHeight()"#);
    stage.draw(0., &[]);
    stage.animate(Curve { duration: 1., ..Curve::spring(0.4, 0.4, 0.) });
    stage.paint(1., &[("on", Bool(true))]);
    let highest = (0..120).map(|step| stage.paint(1. + f64::from(step) / 120., &[]).0.offset[0]).fold(0., f64::max);
    assert!(highest > 101., "{highest}");
}

#[test]
fn new_views_appear_in_place_during_an_animated_update() {
    let mut stage = turning(r#"
        ZStack(alignment: .topLeading) { VStack(spacing: 0, alignment: .leading) {
            if on { Rect().frame(width: 40, height: 20).id("new") }
            Rect().frame(width: 40, height: 20).offset(x: on ? 50 : 0).hidden(!on).id("shown")
            Rect().frame(width: 40, height: 20).id("box")
        } }.fillWidth().fillHeight()
    "#);
    stage.draw(0., &[]);
    stage.turn();
    assert_eq!(stage.paint(1., &[]).0.frame.y, 0.);
    assert_eq!(["new", "shown"].map(|name| stage.look(name).covers), [false; 2]);
    assert_eq!(stage.paint(2., &[]).0.frame.y, 40.);
}

#[test]
fn an_animated_update_before_the_first_frame_starts_in_place() {
    let mut stage = turning(BOX);
    stage.place();
    stage.turn();
    let (first, wake) = stage.paint(1., &[]);
    assert_eq!((first.offset[0], wake), (100., None));
}

#[test]
fn a_new_window_size_lands_an_animated_update() {
    let mut stage = turning(r##"ZStack(alignment: .leading) { Rect().fill("#ff0000").frame(width: on ? "100%" : "50%", height: 20).id("box") }.fillWidth().fillHeight()"##);
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    stage.size = [300., 200.];
    assert_eq!(stage.draw(1.5, &[]), None);
    assert_eq!(stage.look("box").frame.width, 300.);
    stage.turn();
    stage.size = [200., 200.];
    assert_eq!(stage.draw(2., &[]), None);
    assert_eq!(stage.look("box").frame.width, 100.);
}

#[test]
fn rows_made_by_scrolling_do_not_join_an_animated_update() {
    let mut stage = turning(r##"
        ScrollView { List(spacing: 0) { for row in range(400) key row {
            ZStack(alignment: .leading) { Rect().fill("#ff0000").frame(width: 20, height: 20).offset(x: on ? 30 : 0).id("inner-\(row)") }.frame(height: 20).fillWidth().opacity(row % 3 == 0 ? 0.5 : 1).id("\(row)")
        } } }.fillWidth().fillHeight().scrollIndicators(false).id("scroll")
    "##);
    stage.draw(0., &[]);
    stage.turn();
    assert!(stage.draw(1., &[]).is_some());
    for frame in 1..=10 {
        stage.scroll("scroll", f64::from(frame) * 410.);
        stage.draw(1. + f64::from(frame) / 60., &[]);
        let row = frame * 21;
        assert!(!stage.look(&row.to_string()).moves, "{frame}");
        assert!(!stage.look(&format!("inner-{row}")).moves, "{frame}");
    }
    assert_eq!(stage.draw(1.5, &[]), None);
}

#[test]
fn an_animated_update_follows_the_clock_of_its_container_and_runs_with_reduced_motion() {
    let mut stage = turning(&format!("{BOX}.speed(0.5)"));
    stage.reduces_motion = true;
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    near(stage.paint(2., &[]).0.offset[0], 100. * eased(0.5));
    assert_eq!(stage.paint(3., &[]).1, None);
}

#[test]
fn the_same_palette_does_not_interrupt_a_running_move() {
    let source = r#"state on = false
        on turn() { withAnimation(1) { on = !on } }
        Rect().fill("card").frame(width: 40, height: 40).offset(x: on ? 50 : 0).id("box")"#;
    let palette = [("card", DAY)];
    let mut stage = Stage::open(source);
    stage.wear(&palette);
    stage.draw(0., &[]);
    stage.turn();
    stage.wear(&palette);
    assert!(stage.draw(1., &[]).is_some());
    assert_eq!(stage.look("box").offset[0], 0.);
    stage.wear(&palette);
    assert!(stage.draw(1.5, &[]).is_some());
    let offset = stage.look("box").offset[0];
    assert!(offset > 0. && offset < 50.);
    assert_eq!(stage.draw(2.1, &[]), None);
    assert_eq!(stage.look("box").offset[0], 50.);
    assert_eq!(stage.look("box").fill, DAY);
    stage.wear(&[("card", NIGHT)]);
    stage.draw(3., &[]);
    assert_eq!(stage.look("box").fill, NIGHT);
}

#[test]
fn a_moving_view_shows_a_new_theme_press_hover_size_and_style() {
    let mut stage = turning(r##"
        state low = false
        ZStack(alignment: .topLeading) {
            Rect().fill("card").hoverColor("#0000ff").pressColor("#00ff00").frame(width: 40, height: low ? 20 : 40).cornerRadius(999).opacity(low ? 0.5 : 1).margin(leading: on ? 100 : 0).onTap { }.id("box")
        }.fillWidth().fillHeight()
    "##);
    stage.wear(&[("card", DAY)]);
    let look = |stage: &mut Stage, time: f64, changes: &[(&str, Input<'_>)]| {
        stage.paint(time, changes);
        let look = stage.paint(time + 0.01, &[]).0;
        near(look.frame.x, 100. * eased(time - 0.99));
        look
    };
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    assert_eq!(look(&mut stage, 1.1, &[]).fill, DAY);
    stage.wear(&[("card", NIGHT)]);
    assert_eq!(look(&mut stage, 1.2, &[]).fill, NIGHT);
    stage.hover([120., 20.]);
    assert_eq!(look(&mut stage, 1.3, &[]).fill, BLUE);
    stage.press([120., 20.]);
    assert_eq!(look(&mut stage, 1.4, &[]).fill, GREEN);
    stage.release([120., 20.]);
    stage.hover([141., 20.]);
    let round = look(&mut stage, 1.5, &[]);
    assert_eq!((round.fill, round.radii, round.opacity), (NIGHT, [20.; 4], 1.));
    let low = look(&mut stage, 1.6, &[("low", Bool(true))]);
    assert_eq!((low.frame.height, low.radii, low.opacity), (20., [10.; 4], 0.5));
    assert_eq!(stage.paint(2., &[]).1, None);
}

#[test]
fn a_color_starts_from_the_theme_that_came_while_the_view_rested() {
    let mut stage = turning(r##"Rect().fill(on ? "#ff0000" : "card").frame(width: 40, height: 40).animation(duration: 1, curve: "linear").id("box")"##);
    stage.wear(&[("card", DAY)]);
    stage.draw(0., &[]);
    stage.wear(&[("card", NIGHT)]);
    stage.draw(1., &[]);
    stage.turn();
    stage.paint(2., &[]);
    assert_eq!(stage.paint(2.5, &[]).0.fill, std::array::from_fn(|at| NIGHT[at] + (RED[at] - NIGHT[at]) * 0.5));
}

#[test]
fn a_new_theme_recolors_the_page_behind_a_literal_color() {
    let mut stage = Stage::open(r##"
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 20).background("#ff0000").id("box")
            HStack { Spacer() }.frame(height: 10)
        }.fillWidth().fillHeight().background("background").id("page")
    "##);
    for (time, page) in [(0., DAY), (1., NIGHT), (2., DAY)] {
        stage.wear(&[("background", page)]);
        stage.draw(time, &[]);
        assert_eq!([stage.look("page").fill, stage.look("box").fill], [page, RED], "{time}");
    }
}

#[test]
fn a_literal_color_stays_until_the_view_takes_a_theme_color_again() {
    let mut stage = Stage::open(r#"
        state color = "accent"
        VStack {
            Rect().frame(width: 20, height: 20).background(color).id("first")
            Rect().frame(width: 20, height: 20).background("surface").id("second")
        }
    "#);
    let fills = |stage: &Stage| [stage.look("first").fill, stage.look("second").fill];
    stage.wear(&[("accent", GREEN), ("surface", DAY)]);
    stage.draw(0., &[]);
    assert_eq!(fills(&stage), [GREEN, DAY]);
    stage.draw(1., &[("color", Text("#ff0000"))]);
    assert_eq!(fills(&stage), [RED, DAY]);
    stage.wear(&[("accent", BLUE), ("surface", NIGHT)]);
    stage.draw(2., &[]);
    assert_eq!(fills(&stage), [RED, NIGHT]);
    stage.draw(3., &[("color", Text("accent"))]);
    assert_eq!(fills(&stage), [BLUE, NIGHT]);
}

#[test]
fn only_views_under_shown_parents_start_from_their_last_place() {
    for hidden in [[false, true, false, true], [true, false, true, false], [true, true, false, false]] {
        let rows: String = hidden.into_iter().enumerate().map(|(at, hidden)| {
            let gone = if hidden { ".hidden(gone)" } else { "" };
            format!(r#"ZStack {{ ZStack {{ HStack(spacing: 0) {{ Rect().frame(width: wide ? 60 : 10, height: 10); Rect().frame(width: 20, height: 10).id("box{at}"); Rect().frame(width: 20, height: 10).id("box{at}2") }} }} }}{gone}
            "#)
        }).collect();
        let mut stage = Stage::open(&format!("state wide = false\nstate gone = false\non back() {{ withAnimation(1) {{ wide = true; gone = false }} }}\nVStack(spacing: 0, alignment: .leading) {{ {rows} }}.fillWidth().fillHeight()"));
        stage.draw(0., &[]);
        stage.draw(1., &[("gone", Bool(true))]);
        stage.send("back");
        stage.draw(2., &[]);
        for (at, hidden) in hidden.into_iter().enumerate() {
            let shown = [format!("box{at}"), format!("box{at}2")].map(|name| stage.look(&name).frame.x);
            assert_eq!(shown, if hidden { [60., 80.] } else { [10., 30.] }, "{at}");
        }
    }
}

#[test]
fn mask_and_reveal_keyframes_run_while_their_view_moves() {
    let mut stage = turning(r##"
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 40, height: 40).margin(leading: on ? 100 : 0).mask(path: "M0 20 H40", stroke: 4)
                .keyframes(strokeEnd: [0, 1], path: ["M0 0 H40", "M0 40 H40"], duration: 4, curve: "linear").id("box")
            Text("Hello world").margin(leading: on ? 100 : 0).keyframes(reveal: [0, 11], duration: 4, curve: "linear").id("text")
        }.fillWidth().fillHeight()
    "##);
    stage.draw(0., &[]);
    stage.turn();
    stage.paint(1., &[]);
    stage.instance("text");
    for time in [1.25, 1.5, 1.75, 2.5, 3.] {
        let (look, shown) = (stage.paint(time, &[]).0, stage.look("text"));
        near(look.frame.x, 100. * eased((time - 1.).min(1.)));
        assert_eq!(shown.frame.x, look.frame.x);
        within(look.mask_end.unwrap(), time / 4., 1e-9);
        within(look.mask.unwrap()[1], 10. * time, 1e-4);
        within(shown.reveal.unwrap(), time / 4., 1e-9);
    }
    stage.turn();
    stage.paint(3.5, &[]);
    assert!(stage.paint(3.75, &[]).0.mask.is_some());
    let ended = stage.paint(4.25, &[]).0;
    near(ended.frame.x, 100. * (1. - eased(0.75)));
    assert_eq!(ended.mask, None);
    assert_eq!(stage.letters("text", 11).letters, Some(11.));
}

#[test]
fn clicks_and_screen_readers_use_the_final_place_at_once() {
    struct Reader;
    impl AccessHost for Reader {}
    let mut stage = Stage::open(r#"
        state on = false
        ZStack(alignment: .topLeading) { Rect().frame(width: 40, height: 40).margin(leading: on ? 100 : 0).id("box").accessibilityLabel("box").onTap { withAnimation(1) { on = !on } } }.fillWidth().fillHeight()
    "#);
    stage.size = [200., 100.];
    let spoken = |stage: &Stage| stage.page(|live| {
        let area = Frame { x: 0., y: 0., width: 200., height: 100. };
        let rows = live.page.told(&Reader, area, &mut live.metrics).unwrap().unwrap();
        rows.iter().find(|row| row.label == "box").unwrap().frame.x
    });
    stage.draw(0., &[]);
    assert_eq!(spoken(&stage), 0.);
    for (x, time, place) in [(20., 1., 100.), (20., 1.1, 100.), (120., 1.2, 0.)] {
        stage.time = time;
        stage.click([x, 20.]);
        stage.draw(time, &[]);
        assert_eq!(spoken(&stage), place, "{time}");
        assert!(stage.look("box").moves, "{time}");
    }
}

#[test]
fn a_click_goes_through_a_leaving_view() {
    let exits = ["fade/1/linear", "slideRight/1/linear"];
    for (exit, fill) in exits.into_iter().flat_map(|exit| [(exit, ""), (exit, r##".fill("#ff0000")"##)]) {
        let mut stage = Stage::open(&format!(r#"
            state on = true
            ZStack {{
                Rect().frame(width: 200, height: 100).onTap {{ emit("under") }}
                if on {{ Rect(){fill}.frame(width: 200, height: 100).onTap {{ emit("over") }}.transition("|{exit}") }}
            }}"#));
        stage.size = [200., 100.];
        stage.draw(0., &[]);
        assert_eq!(stage.click([100., 50.]), ["over"], "{exit}");
        stage.draw(1., &[("on", Bool(false))]);
        assert_eq!(query(stage.id, &[Input::Text("transitioning")]).unwrap()[0] != 0, !fill.is_empty(), "{exit}");
        stage.time = 0.;
        assert_eq!(stage.click([100., 50.]), ["under"], "{exit}");
    }
}

#[test]
fn an_instance_stops_under_reduced_motion_while_its_opacity_follows_the_document() {
    for (before, wake) in [(1., None), (0.9, Some(1. / 60.))] {
        let source = format!(r#"
            state position = 12
            MetalView("quad", "red", instances: [["x": position, "y": 30, "width": 10, "height": 10]])
                .frame(width: 96, height: 96).animation(duration: 1, curve: "linear").speed(1)
                .opacity(env.reduceMotion ? 1 : {before}).id("box")
        "#);
        let mut stage = Stage::open(&source);
        stage.size = [96.; 2];
        assert_eq!(stage.draw(0., &[]), None);
        assert_eq!(stage.draw(1., &[("position", Int(48))]), Some(1. / 60.));
        assert_eq!(stage.draw(1.5, &[]), Some(1. / 60.));
        assert_eq!(stage.drawn_instance(), 30.);
        assert_eq!(stage.draw(2.1, &[]), None);
        assert_eq!(stage.draw(3., &[("position", Int(80))]), Some(1. / 60.));
        stage.set("env.reduceMotion", Bool(true));
        stage.reduces_motion = true;
        assert_eq!(stage.draw(3.1, &[]), wake);
        assert_eq!(stage.drawn_instance(), 80.);
        near(stage.look("box").opacity, before);
        assert_eq!(stage.draw(3.6, &[]), wake);
        assert_eq!(stage.drawn_instance(), 80.);
        near(stage.look("box").opacity, (1. + before) * 0.5);
        assert_eq!(stage.draw(4.2, &[]), None);
        near(stage.look("box").opacity, 1.);
    }
}

#[test]
fn a_selection_that_travels_out_of_view_leaves_its_old_row_after_a_late_frame() {
    let mut stage = Stage::open(r#"
        state selected = 1
        ScrollView {
            List(spacing: 0) {
                for row in range(0, 12) key row {
                    ZStack(alignment: .topLeading) {
                        Image("topic\(row)").frame(width: 72, height: 60)
                        if row == selected {
                            Image("selection").frame(width: 8, height: 60)
                                .matchedGeometry("mfv.selection").animation(duration: 0.15, curve: "easeOut")
                        }
                    }.frame(width: 72).padding(bottom: 8)
                }
            }
        }.frame(width: 72, height: 200)
    "#);
    stage.size = [72., 200.];
    let shown = |stage: &Stage| -> Vec<_> {
        stage.art().into_iter().filter(|picture| picture.name == "selection").map(|picture| picture.frame.y).collect()
    };
    stage.draw(0., &[]);
    stage.draw(2., &[]);
    assert_eq!(shown(&stage), [68.]);
    stage.draw(4.1, &[("selected", Int(4))]);
    stage.draw(4.35, &[]);
    assert_eq!(shown(&stage), [0.; 0]);
    stage.draw(6., &[("selected", Int(2))]);
    stage.draw(8., &[]);
    assert_eq!(shown(&stage), [136.]);
}

#[test]
fn a_flight_and_a_move_of_the_same_view_end_together() {
    use loom_runtime::page::flights::{FlightDelivery, FlightDeliveryRequest};
    let mut stage = Stage::open(r##"
        state on = false
        ZStack(alignment: .topLeading) {
            if on { Rect().fill("#0000ff").frame(width: 80, height: 60).margin(leading: 100, top: 40).matchedGeometry("m").flightTarget("m", hold: 0.3).animation("linear", duration: 0.5).id("new") }
            else { Rect().fill("#0000ff").frame(width: 40, height: 20).matchedGeometry("m").flightSource("m").id("old") }
        }.fillWidth().fillHeight()
    "##);
    stage.size = [200., 160.];
    stage.draw(0., &[]);
    let old = stage.identity("old");
    stage.draw(1., &[("on", Bool(true))]);
    let new = stage.identity("new");
    let source = Frame { width: 40., height: 20., ..Frame::default() };
    let known = [old].into();
    let request = FlightDeliveryRequest {
        name: "m", since: 1., source, snapshot: source, corner_radius: 0., ghost: None, anchors: &[],
        visible: Frame { width: 200., height: 160., ..Frame::default() }, known: &known, deadline: Some(2.), reduces_motion: false, limit: 8,
    };
    let FlightDelivery::Landed { spots, .. } = stage.page(|live| live.page.deliver_flight(&request)).unwrap() else { panic!("the flight must land") };
    assert_eq!(spots.iter().map(|spot| (spot.identity.0, spot.hold)).collect::<Vec<_>>(), [(new, 0.3)]);
    assert!(stage.page(|live| live.page.place_flights([], [spots[0].identity], [0.; 2], Vec::new())));
    let drawn = |stage: &Stage| {
        stage.page(|live| {
            let at = live.page.named_instance("new").unwrap();
            let snapshot = live.page.snapshot().unwrap();
            let (index, layer) = snapshot.display.layers.iter().enumerate().find(|(_, layer)| layer.instance == at).unwrap();
            let group = snapshot.display.flight_groups().iter().find(|group| (group.start..group.start + group.count).contains(&(index as u32)));
            group.map_or(layer.frame, |group| group.transform.bounds(layer.frame))
        })
    };
    for tick in 11..=30 {
        let time = f64::from(tick) / 10.;
        if tick == 13 {
            assert!(stage.page(|live| live.page.place_flights([], [], [0.; 2], Vec::new())));
        }
        let wake = stage.drawn_until(time, &[]);
        let moves = stage.page(|live| live.page.snapshot().unwrap().moves_on);
        assert_eq!(moves, tick < 15, "at {time}");
        assert!(tick < 15 || wake.is_none(), "at {time}: {wake:?}");
        let part = ((time - 1.) / 0.5).min(1.);
        let (shown, wanted) = (drawn(&stage), [100. * part, 40. * part, 40. + 40. * part, 20. + 40. * part]);
        let near = [shown.x, shown.y, shown.width, shown.height].iter().zip(wanted).all(|(got, wanted)| (got - wanted).abs() < 0.01);
        assert!(near, "at {time}: {shown:?}, expected {wanted:?}");
    }
}

#[test]
fn what_a_resized_view_holds_moves_from_right_to_left_as_in_a_mirror() {
    let picture = |name: &str, width: &str| format!("Image(\"{name}\").frame(width: {width}, height: 10)");
    let (start, end, wide) = (picture("start", "20"), picture("end", "10"), picture("wide", "on ? 60 : 16"));
    let card = ".background(\"#0000ff\").id(\"box\")";
    let slow = ".animation(\"linear\", duration: 1)";
    for (view, is_asked) in [
        (format!("HStack(spacing: 4) {{ {start}\nif on {{ {wide} }}\n{end} }}.padding(6){card}"), true),
        (format!("HStack(spacing: 4) {{ {start}\nif !on {{ {wide} }}\n{end} }}.padding(6){card}"), true),
        (format!("HStack(spacing: 4) {{ if !on {{ {start} }}\nVStack(alignment: .leading) {{ {end} }}.grow() }}"), true),
        (format!("VStack(spacing: 0, alignment: .leading) {{ {wide}\n{end} }}{card}"), true),
        (format!("ZStack(alignment: .trailing) {{ {end} }}.frame(width: on ? 60 : 20){card}"), true),
        (format!("ZStack(alignment: .leading) {{ {end}{slow} }}.frame(width: on ? 60 : 20){card}{slow}"), false),
        (format!("ZStack(alignment: .trailing) {{ {end}{slow} }}.frame(width: on ? 60 : 20){card}{slow}"), false),
    ] {
        let [plain, turned] = [false, true].map(|right_to_left| {
            let mut stage = Stage::open(&format!("state on = false\nZStack(alignment: .topLeading) {{ {view} }}.fillWidth().fillHeight()"));
            stage.right_to_left = right_to_left;
            stage.draw(0., &[]);
            stage.draw(0.5, &[]);
            let before = stage.pictures();
            if is_asked {
                stage.animate(Curve::named("linear", 1., 0.));
            }
            [1., 1.25, 1.5, 2.].map(|time| {
                stage.draw(time, if time == 1. { &[("on", Bool(true))] } else { &[] });
                let mut pictures = stage.pictures();
                pictures.retain(|name, _| before.contains_key(name));
                for (name, old) in before.iter().filter(|_| time == 1.) {
                    near(pictures[name].x, old.x);
                }
                for frame in pictures.values_mut().filter(|_| right_to_left) {
                    frame.x = stage.size[0] - frame.x - frame.width;
                }
                pictures
            })
        });
        let stays = plain.last().unwrap();
        assert!(!stays.is_empty() && stays.keys().eq(turned.last().unwrap().keys()), "{view}");
        for (plain, turned) in plain.iter().zip(&turned) {
            for name in stays.keys() {
                let (plain, turned) = (plain[name], turned[name]);
                assert!((plain.x - turned.x).abs() < 0.01 && (plain.width - turned.width).abs() < 0.01, "{view} {name}: {plain:?} {turned:?}");
            }
        }
    }
}

#[test]
fn every_frame_of_a_resizing_view_from_right_to_left_is_the_mirror_of_left_to_right() {
    let picture = |name: &str, width: &str| format!("Image(\"{name}\").frame(width: {width}, height: 10)");
    let (start, end, new) = (picture("start", "20"), picture("end", "10"), picture("new", "30"));
    let card = ".background(\"#0000ff\").id(\"box\")";
    let slow = ".animation(\"linear\", duration: 1)";
    let grows = ".frame(width: on ? 120 : 60, height: 40)";
    let views = [
        format!("HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end} }}{card}"),
        format!("HStack(spacing: 4) {{ {start}\nif !on {{ {new} }}\n{end} }}{card}"),
        format!("HStack(spacing: 4) {{ {start}{slow}\nif on {{ {new} }}\n{end} }}{card}"),
        format!("VStack(spacing: 0, alignment: .leading) {{ {end}\nif on {{ {new} }} }}{card}"),
        format!("VStack(spacing: 0, alignment: .trailing) {{ {end}\nif !on {{ {new} }} }}{card}"),
        format!("ZStack(alignment: .topLeading) {{ {start}.offset(x: 7)\nif on {{ {new}.offset(x: 40) }} }}{grows}{card}"),
        format!("ZStack(alignment: .topTrailing) {{ {start}\n{end}{slow}.offset(y: 20) }}{grows}{card}"),
        format!("ZStack(alignment: .center) {{ {start} }}{grows}{card}"),
        format!("ZStack(alignment: .leading) {{ ZStack(alignment: .leading) {{ {start} }}.fillWidth()\nif on {{ {new} }} }}{grows}{card}"),
        format!("HStack(spacing: 4) {{ {start}\nHStack(spacing: 4) {{ if on {{ {new} }}\n{end} }}.background(\"#ff0000\") }}{card}"),
        format!("ScrollView(.horizontal) {{ HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end} }}{card} }}.frame(width: 160, height: 20)"),
    ];
    let modes = [(false, false, false), (true, false, false), (false, true, false), (true, true, false), (true, false, true)];
    for (view, (is_asked, again, reduces_motion)) in views.iter().flat_map(|view| modes.map(|mode| (view, mode))) {
        let moving = if is_asked { view.clone() } else { format!("{view}{slow}") };
        let [plain, turned] = [false, true].map(|right_to_left| {
            let mut stage = Stage::open(&format!("state on = false\nZStack(alignment: .topLeading) {{ {moving} }}.fillWidth().fillHeight()"));
            stage.right_to_left = right_to_left;
            stage.reduces_motion = reduces_motion;
            stage.draw(0., &[]);
            stage.draw(0.5, &[]);
            if is_asked {
                stage.animate(Curve::named("linear", 1., 0.));
            }
            [1., 1.25, 1.5, 1.75, 2., 2.5, 3.].map(|time| {
                let change = if time == 1. { Some(true) } else { (again && time == 1.5).then_some(false) };
                stage.draw(time, change.map(|on| ("on", Bool(on))).as_slice());
                let mut pictures = stage.pictures();
                for frame in pictures.values_mut().filter(|_| right_to_left) {
                    frame.x = stage.size[0] - frame.x - frame.width;
                }
                pictures
            })
        });
        for (at, (plain, turned)) in plain.iter().zip(&turned).enumerate() {
            assert!(!plain.is_empty() && plain.keys().eq(turned.keys()), "{view} at {at}: {plain:?} {turned:?}");
            for (name, f) in plain {
                let other = turned[name];
                assert!((f.x - other.x).abs() < 0.01 && (f.width - other.width).abs() < 0.01,
                    "{name} asked={is_asked} again={again} reduced={reduces_motion} frame={at} {view}: {f:?} {other:?}");
            }
        }
    }
    for (view, width) in [("ZStack(alignment: .topLeading) { ", "60"), ("HStack(spacing: 0) { ", "90")] {
        let moving = format!("{view}{start} }}.frame(width: {width}, height: 20){card}.keyframes(width: [60, 120, 60], duration: 2)");
        let [plain, turned] = [false, true].map(|right_to_left| {
            let mut stage = Stage::open(&format!("ZStack(alignment: .topLeading) {{ {moving} }}.fillWidth().fillHeight()"));
            stage.right_to_left = right_to_left;
            [0., 0.5, 1., 1.5].map(|time| {
                stage.draw(time, &[]);
                let f = stage.pictures().into_values().next().unwrap();
                if right_to_left { stage.size[0] - f.x - f.width } else { f.x }
            })
        });
        for (x, other) in plain.into_iter().zip(turned) {
            near(x, other);
        }
    }
}

#[test]
fn a_row_from_right_to_left_moves_at_every_change_as_in_a_mirror() {
    let picture = |name: &str, width: &str| format!("Image(\"{name}\").frame(width: {width}, height: 10)");
    let (start, new, end, late) = (picture("start", "20"), picture("new", "30"), picture("end", "10"), picture("late", "12"));
    let slow = ".animation(\"linear\", duration: 1)";
    for (view, is_asked) in [
        (format!("HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end}\nif late {{ {late} }} }}"), true),
        (format!("HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end} }}"), true),
        (format!("VStack(alignment: .leading) {{ HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end} }} }}"), true),
        (format!("HStack(spacing: 4) {{ {start}\nif !on {{ {new} }}\n{end} }}.background(\"#0000ff\")"), true),
        (format!("HStack(spacing: 4) {{ {}{slow}\n{end}{slow} }}", picture("start", "on ? 60 : 20")), false),
        (format!("ZStack(alignment: .trailing) {{ {end}{slow} }}.frame(width: on ? 60 : 20){slow}"), false),
    ] {
        let [plain, turned] = [false, true].map(|right_to_left| {
            let mut stage = Stage::open(&format!("state on = false\nstate late = false\nZStack(alignment: .topLeading) {{ {view} }}.fillWidth().fillHeight()"));
            stage.right_to_left = right_to_left;
            stage.draw(0., &[]);
            (1..16).map(|step| {
                let changes: &[_] = match step {
                    1 | 9 => &[("on", Bool(true))],
                    5 => &[("on", Bool(false)), ("late", Bool(true))],
                    13 => &[("on", Bool(false))],
                    _ => &[],
                };
                if is_asked && !changes.is_empty() {
                    stage.animate(Curve::named("linear", 1., 0.));
                }
                stage.draw(f64::from(step) / 2., changes);
                stage.pictures().into_iter().map(|(name, f)| {
                    (name, if right_to_left { stage.size[0] - f.x - f.width } else { f.x })
                }).collect::<Vec<_>>()
            }).collect::<Vec<_>>()
        });
        for (step, (plain, turned)) in plain.iter().zip(&turned).enumerate() {
            assert!(!plain.is_empty() && plain.len() == turned.len(), "{view} at {step}: {plain:?} {turned:?}");
            for (one, other) in plain.iter().zip(turned) {
                assert!(one.0 == other.0 && (one.1 - other.1).abs() < 0.01, "{view} at {step}: {one:?} {other:?}");
            }
        }
    }
}

#[test]
fn a_tap_that_names_another_animation_shows_only_that_one() {
    let mut stage = Stage::open(r#"
        state name = "lottie:pin"
        ZStack { Media(name).frame(width: 64, height: 48) }.id("box").onTap { name = "gif:wave" }
    "#);
    let shown = |stage: &mut Stage, time| {
        stage.draw(time, &[]);
        stage.art().into_iter().map(|picture| picture.name).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut stage, 0.), ["lottie:pin"]);
    stage.click([32., 24.]);
    assert_eq!(shown(&mut stage, 1.), ["gif:wave"]);
}

#[test]
fn a_picture_leaving_a_growing_box_stays_at_its_leading_inset() {
    for right_to_left in [false, true] {
        let mut stage = Stage::open(r##"
            state wide = false
            state visible = true
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Image("icon").frame(width: 16, height: 16).offset(x: 7)
                    if visible {
                        Image("avatar").frame(width: 20, height: 20).offset(x: 27)
                            .transition("|fade/1/linear").animation("linear", duration: 1)
                    }
                }.frame(width: wide ? 72 : 56, height: 24).background("#0000ff").animation("linear", duration: 1)
            }.fillWidth().fillHeight()
        "##);
        stage.right_to_left = right_to_left;
        stage.draw(0., &[]);
        stage.draw(0.5, &[]);
        let before = stage.pictures();
        stage.draw(1., &[("wide", Bool(true))]);
        for time in [1., 1.25, 1.5, 1.75, 2.] {
            stage.draw(time, if time == 1.5 { &[("visible", Bool(false))] } else { &[] });
            let pictures = stage.pictures();
            for name in ["icon", "avatar"] {
                assert_eq!(pictures[name], before[name], "{name} at {time}, right to left: {right_to_left}");
            }
        }
        stage.draw(2.6, &[]);
        assert!(!stage.pictures().contains_key("avatar"));
    }
}

#[test]
fn a_press_in_the_middle_of_a_move_from_right_to_left_lands_on_the_mirror_of_what_is_drawn() {
    let tap = |name: &str, width: &str| format!("Rect().fill(\"#00ff00\").frame(width: {width}, height: 10).onTap {{ emit(\"{name}\") }}");
    let (start, new, end) = (tap("start", "20"), tap("new", "30"), tap("end", "10"));
    let view = format!("HStack(spacing: 4) {{ {start}\nif on {{ {new} }}\n{end} }}.background(\"#0000ff\")");
    let [plain, turned] = [false, true].map(|right_to_left| {
        let mut stage = Stage::open(&format!("state on = false\nZStack(alignment: .topLeading) {{ {view} }}.fillWidth().fillHeight()"));
        stage.right_to_left = right_to_left;
        stage.size = [200., 100.];
        stage.draw(0., &[]);
        stage.animate(Curve::named("linear", 1., 0.));
        stage.draw(1., &[("on", Bool(true))]);
        stage.draw(1.5, &[]);
        (0..40).map(|step| {
            let x = f64::from(step) * 2. + 1.;
            stage.click([if right_to_left { 200. - x } else { x }, 5.])
        }).collect::<Vec<_>>()
    });
    assert!(plain.iter().any(|hit| hit == &["end"]), "{plain:?}");
    assert_eq!(plain, turned);
}

#[test]
fn a_page_can_close_in_the_middle_of_a_move() {
    let mut stage = Stage::open(r##"
        state on = false
        ZStack(alignment: .topLeading) {
            if on { ZStack(alignment: .topLeading) { Rect().fill("#0000ff").frame(width: 80, height: 60).cornerRadius(20).matchedGeometry("m").animation("linear", duration: 1).id("new") }.margin(leading: 100, top: 40) }
            else { Rect().fill("#0000ff").frame(width: 40, height: 20).cornerRadius(4).margin(leading: 10, top: 20).matchedGeometry("m").animation("linear", duration: 1).id("old") }
        }.fillWidth().fillHeight()
    "##);
    stage.size = [200., 160.];
    stage.draw(0., &[]);
    stage.draw(1., &[("on", Bool(true))]);
    assert!(stage.drawn_until(1.3, &[]).is_some());
    let page = std::sync::Arc::downgrade(&crate::find::<super::PageHandle>(stage.id).unwrap());
    assert!(page.upgrade().is_some());
    assert!(crate::free(stage.id));
    assert!(page.upgrade().is_none());
    assert!(query(stage.id, &[Input::Text("nextWake")]).is_none());
    assert!(!crate::free(stage.id));
}
