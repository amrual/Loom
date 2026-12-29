use super::*;
use crate::{DONE, free};
use loom_compiler::{Value, json};

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.as_record().unwrap().get(name).unwrap()
}

fn vertical(value: &Value, name: &str) -> f64 {
    field(value, name).as_list().unwrap()[1].as_double().unwrap()
}

fn sample(delta: &[Value], time: f64, phase: u64) -> WheelSample {
    let (x, y) = (delta[0].as_double().unwrap(), delta[1].as_double().unwrap());
    WheelSample { x, y, raw_x: x + 0., raw_y: y + 0., time, phase, momentum: 0, count: 0 }
}

fn vertical_sample(delta: f64, time: f64, phase: Phase) -> WheelSample {
    WheelSample { x: 0., y: delta, raw_x: 0., raw_y: delta, time, phase: phase.0, momentum: 0, count: 0 }
}

fn assert_bits(value: f64, expected: f64, place: &str) {
    assert_eq!(value.to_bits(), expected.to_bits(), "{place} {value} expected {expected}");
}

#[test]
fn the_live_trackpad_matches_appkit_through_the_lift() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Tests/Fixtures/appkit-gesture.json");
    let fixture = json::read(&std::fs::read(path).unwrap(), usize::MAX, 64, false).unwrap();
    let cases = field(field(&fixture, "trackpadPipeline"), "cases").as_list().unwrap();
    assert!(!cases.is_empty());
    let mut comparisons = 0;
    for recording in cases {
        let name = field(recording, "id").as_str().unwrap();
        let setup = field(recording, "setup");
        let frame = field(setup, "documentFrame").as_list().unwrap();
        let height = vertical(setup, "clippingSize");
        assert_eq!(frame[1].as_double(), Some(0.));
        let track = ScrollEdges { limit: frame[3].as_double().unwrap() - height, length: height, top: true, bottom: true };
        let mut shown = vertical(setup, "startOrigin");
        let first = sample(field(setup, "initDelta").as_list().unwrap(), field(setup, "initTimestamp").as_double().unwrap(), 0);
        let pad = trackpad(track, shown, 2., first);
        assert_eq!(pad.state, DONE, "{name}");
        let ticks = field(recording, "ticks").as_list().unwrap();
        for (index, expected) in ticks.iter().enumerate() {
            let record = expected.as_record().unwrap();
            let delta = record.get("eventScrollingDelta").and_then(Value::as_list);
            let time = record.get("eventTimestamp").and_then(Value::as_double);
            let phase = record.get("eventPhase").and_then(Value::as_int);
            if let (Some(delta), Some(time), Some(phase)) = (delta, time, phase) {
                receive(pad.id, sample(delta, time, phase as u64), false);
            }
            let tick = step(pad.id, track, shown, index == ticks.len() - 1).unwrap();
            let place = format!("{name} tick {index}");
            let origin = vertical(expected, "canonicalOrigin");
            assert_bits(tick.origin, origin, &place);
            assert_bits(tick.by, origin - shown, &place);
            assert_bits(tick.velocity, vertical(expected, "sharedVelocity"), &place);
            let stretched = matches!(field(expected, "isStretched"), Value::Bool(true));
            assert_eq!(observe(pad.id, |g| g.is_stretched()), stretched, "{place}");
            comparisons += 4;
            shown = tick.origin;
        }
        let momentum = field(recording, "momentum");
        assert_bits(observe(pad.id, |g| g.origin()), vertical(momentum, "initialOrigin"), name);
        assert_bits(observe(pad.id, |g| g.release_velocity()), vertical(momentum, "initialVelocity"), name);
        assert!(free(pad.id));
    }
    assert!(comparisons > 0);
}

#[test]
fn the_end_of_the_momentum_judges_the_stretch_at_the_shown_origin() {
    let track = ScrollEdges { limit: 1600., length: 400., top: true, bottom: true };
    let pad = trackpad(track, 1590., 2., vertical_sample(0., 100., Phase(0)));
    assert_eq!(pad.state, DONE);
    step(pad.id, track, 1590., false).unwrap();
    for (delta, time) in [(-30., 100.01), (-4., 100.02)] {
        receive(pad.id, vertical_sample(delta, time, Phase::CHANGED), false);
        step(pad.id, track, observe(pad.id, |g| g.origin()), false).unwrap();
    }
    let origin = observe(pad.id, |g| g.origin());
    assert_eq!(origin, 1624.);
    assert!(!observe(pad.id, |g| g.is_stretched()));
    let frozen = [origin, 1600.5, 1600.25, 1500., -3.].map(|shown| freezes(pad.id, shown));
    assert_eq!(frozen, [false, false, true, true, false]);
    assert!(free(pad.id));
}
