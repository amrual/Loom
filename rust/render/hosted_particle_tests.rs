use super::*;

const ACTIVE: i64 = 512;
const ROUNDED: usize = 424;
const FLYING: &str = "Particles(birthRate: 30, lifetime: 1, velocity: 40, emissionRange: 180).frame(width: 160, height: 140)";
const PAUSED: &str = "testParticlesPauseInAnInactiveWindowAndGoOnWhereTheyStood";

type Known = [image::RgbaImage; 2];
type Change = (usize, &'static str, Vec<u8>);

fn known(name: &str) -> Vec<Known> {
    const PICTURES: &str = include_str!("../../Devkit/desktop/Tests/LoomDesktopTests/CheckScreens/RustParticles.json");
    let Some(Value::Record(cases)) = json::read(PICTURES.as_bytes(), usize::MAX, 9, true) else { panic!() };
    let picture = |value: &Value| match value {
        Value::String(text) => pixels(&loom_wire_bytes::decode_base64(text.as_bytes()).unwrap()),
        value => panic!("{value:?}"),
    };
    let [first, second] = ["", "windows."].map(|machine| match cases.get(&format!("{machine}RustParticlesTests.{name}")) {
        Some(Value::List(pictures)) => pictures.iter().map(picture).collect::<Vec<_>>(),
        _ => panic!("{machine}{name}"),
    });
    assert_eq!(first.len(), second.len());
    first.into_iter().zip(second).map(Known::from).collect()
}

fn compare(known: &Known, limit: usize, source: &str, active: &[bool], changes: &[Change]) {
    for known in known {
        let colors: std::collections::HashSet<_> = known.pixels().map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        assert!(colors.len() > 1, "nothing is drawn: {source}");
    }
    for states in ["", "state on = true\nstate x = 0.5\n"] {
        if states.is_empty() && !changes.is_empty() {
            continue;
        }
        let mut page = Page::open(&format!("{states}ZStack {{ {source} }}.fillWidth().fillHeight().background(\"#203040\")"), SIZE);
        let window = |index: usize| HELD | if active[index.min(active.len() - 1)] { ACTIVE } else { 0 };
        (page.next, page.flags) = (0.05, window(0));
        let steps = (0..active.len()).map(|index| {
            let flags = window(index + 1);
            let changes: Vec<_> = changes.iter().filter(|change| change.0 == index).cloned().collect();
            Box::new(move |page: &mut Page| {
                for (_, name, value) in &changes {
                    page.set(name, value.clone());
                }
                (page.next, page.flags) = (page.now + 0.05, flags);
            }) as Step
        });
        let shown = pixels(&play(page, steps.collect()).1);
        let off = known.each_ref().map(|known| {
            assert_eq!(shown.dimensions(), known.dimensions());
            shown.iter().zip(known.iter()).map(|(shown, known)| shown.abs_diff(*known)).filter(|off| *off > 0).collect::<Vec<_>>()
        });
        let nearest = off.iter().min_by_key(|off| off.len()).unwrap();
        assert!(nearest.len() <= limit && nearest.iter().all(|off| *off == 1), "{states}{source}: {:?}", off.each_ref().map(|off| (off.len(), off.iter().max())));
    }
}

#[test]
fn particles_are_drawn_as_they_were_recorded() {
    let _guard = exclusive();
    let mut known = known("testRustDrawsTheSameParticlesAsSwift").into_iter();
    for particles in [
        r##"birthRate: 30, lifetime: 1.5, velocity: 60, emissionRange: 180, color: "#ffcc00""##,
        "birthRate: 40, lifetime: 1, lifetimeRange: 0.5, velocity: 30, velocityRange: 20, emissionRange: 360, yAcceleration: 80, size: 5, color: .accent",
        r##"birthRate: 40, velocity: 0, shape: "circle", mode: "outline", width: 0.8, height: 0.8, color: "#ff3355""##,
        r##"birthRate: 40, velocity: 0, shape: "circle", width: 0.8, height: 0.8, scale: 0.5, scaleRange: 0.4, scaleSpeed: -0.2"##,
        r##"birthRate: 40, velocity: 0, shape: "rectangle", mode: "outline", width: 0.9, height: 0.6, colorRange: 0.4, color: "#808080""##,
        r##"birthRate: 40, velocity: 20, shape: "line", x: 0.5, y: 0.9, width: 1, alphaSpeed: -0.5, alphaRange: 0.3"##,
        r##"birthRate: 50, velocity: 40, emissionRange: 180, colors: ["#ff0000", "#00ff00", "#0000ff00"], times: [0, 0.3, 1]"##,
        "duration: 0.6, birthRate: 60, lifetime: 2, velocity: 50, emissionRange: 360",
        r##"cells: [["birthRate": 10, "color": "#ff0000"], ["birthRate": 20, "direction": 90, "size": 12]], velocity: 35, emissionRange: 40"##,
    ] {
        compare(&known.next().unwrap(), ROUNDED, &format!("Particles({particles}).frame(width: 160, height: 140)"), &[true; 24], &[]);
        compare(&known.next().unwrap(), ROUNDED, &format!("Rect().fill(\"#405060\").frame(width: 100, height: 60).particles({particles})"), &[true; 24], &[]);
    }
    assert!(known.next().is_none());
}

#[test]
fn particles_pause_in_an_inactive_window_and_go_on_where_they_stood() {
    let _guard = exclusive();
    let active: [bool; 24] = std::array::from_fn(|index| !(8..16).contains(&index));
    let known = known(PAUSED);
    assert_eq!(known.len(), 2);
    for (known, active) in known.iter().zip([&active[..], &active[..14]]) {
        compare(known, 0, FLYING, active, &[]);
    }
}

#[test]
fn particles_move_in_a_picture_though_no_window_is_active() {
    let _guard = exclusive();
    compare(&known(PAUSED)[0], 0, FLYING, &[false; 24], &[]);
}

#[test]
fn particles_stop_move_and_go_on_with_the_state_of_their_page() {
    let _guard = exclusive();
    let source = r#"Particles(playing: on, birthRate: 30, lifetime: 1, velocity: 40, emissionRange: 180, x: x).frame(width: 160, height: 140).id("dots")"#;
    let known = known("testParticlesStopMoveAndGoOnWithTheStateOfTheirPage");
    assert_eq!(known.len(), 2);
    compare(&known[0], 0, source, &[true; 24], &[(4, "on", flag(false)), (12, "on", flag(true))]);
    compare(&known[1], 0, source, &[true; 24], &[(6, "x", num(0.8))]);
}
