#[path = "../../../motion/tests/common/mod.rs"]
mod common;

use super::*;
use crate::{DONE, free};
use common::{Json, assert_bits};

fn sample(delta: [f64; 2], time: f64, phase: u64) -> WheelSample {
    let [x, y] = delta;
    WheelSample { x, y, raw_x: x + 0., raw_y: y + 0., time, phase, momentum: 0, count: 0 }
}

fn vertical_sample(delta: f64, time: f64, phase: Phase) -> WheelSample {
    WheelSample { x: 0., y: delta, raw_x: 0., raw_y: delta, time, phase: phase.0, momentum: 0, count: 0 }
}

#[test]
fn the_live_trackpad_matches_appkit_through_the_lift() {
    let fixture = Json::fixture("appkit-gesture.json");
    let cases = fixture.get("trackpadPipeline").get("cases").list();
    assert!(!cases.is_empty());
    let mut comparisons = 0;
    for recording in cases {
        let (name, setup) = (recording.get("id").text(), recording.get("setup"));
        let frame = setup.get("documentFrame").numbers();
        let height = setup.get("clippingSize").pair()[1];
        assert_eq!(frame[1], 0.);
        let track = ScrollEdges { limit: frame[3] - height, length: height, top: true, bottom: true };
        let mut shown = setup.get("startOrigin").pair()[1];
        let first = sample(setup.get("initDelta").pair(), setup.get("initTimestamp").number(), 0);
        let pad = trackpad(track, shown, 2., first);
        assert_eq!(pad.state, DONE, "{name}");
        let ticks = recording.get("ticks").list();
        for (index, expected) in ticks.iter().enumerate() {
            let event = (expected.find("eventScrollingDelta"), expected.find("eventTimestamp"), expected.find("eventPhase"));
            if let (Some(delta), Some(time), Some(phase)) = event {
                receive(pad.id, sample(delta.pair(), time.number(), phase.number() as u64), false);
            }
            let tick = step(pad.id, track, shown, index == ticks.len() - 1).unwrap();
            let place = format!("{name} tick {index}");
            let origin = expected.get("canonicalOrigin").pair()[1];
            assert_bits(tick.origin, origin, &place);
            assert_bits(tick.by, origin - shown, &place);
            assert_bits(tick.velocity, expected.get("sharedVelocity").pair()[1], &place);
            assert_eq!(observe(pad.id, |g| g.is_stretched()), expected.get("isStretched").flag(), "{place}");
            comparisons += 4;
            shown = tick.origin;
        }
        let momentum = recording.get("momentum");
        assert_bits(observe(pad.id, |g| g.origin()), momentum.get("initialOrigin").pair()[1], name);
        assert_bits(observe(pad.id, |g| g.release_velocity()), momentum.get("initialVelocity").pair()[1], name);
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
