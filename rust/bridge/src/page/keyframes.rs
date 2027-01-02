use super::frame::Writer;
use crate::clock::ParsedCurve;
use loom_runtime::{
    display::{
        frame_plan::{Plan, with_plan},
        layer_tracks::{self, LayerPose, LayerSurface, LayerTrack},
    },
    model::Value,
    session::packet,
    values::Values,
};

pub(crate) fn tracks(data: &[u8], surface: LayerSurface) -> Option<Vec<u8>> {
    let (shown, tracks) = packet::page(data, |input| layer_tracks::tracks(input, surface))??;
    let mut w = Writer(Vec::with_capacity(256));
    w.count(shown)?;
    w.count(tracks.len())?;
    for track in &tracks {
        w.layer_track(track)?;
    }
    Some(w.0)
}

pub(crate) fn hosted(mut data: &[u8], pose: &LayerPose) -> Option<Vec<u8>> {
    fn count(data: &mut &[u8]) -> Option<usize> {
        Some(u32::from_le_bytes(data.split_off(..4)?.try_into().ok()?) as usize)
    }
    fn number(data: &mut &[u8]) -> Option<f64> {
        Some(f64::from_le_bytes(data.split_off(..8)?.try_into().ok()?))
    }
    let total = count(&mut data)?;
    let mut w = Writer(Vec::with_capacity(data.len()));
    w.count(total)?;
    for _ in 0..total {
        let kind = *data.split_off_first()?;
        let span = data.split_off(..40)?;
        let duration = f64::from_le_bytes(span[8..16].try_into().ok()?);
        let rows = count(&mut data)?;
        let width = count(&mut data)?;
        if width != if matches!(kind, 10 | 11) { 2 } else { 1 } { return None }
        let stride = 8 * (width + 1);
        let (samples, next) = data.split_at_checked(rows.checked_mul(stride)?)?;
        data = next;
        let mut track = pose.track(kind, duration, rows)?;
        for mut row in samples.chunks_exact(stride) {
            track.times.push(number(&mut row)?);
            let value = number(&mut row)?;
            match kind {
                6 => track.values.extend(pose.scale(value).0),
                9 => track.values.push(value * pose.opacity),
                _ => {
                    let y = number(&mut row)?;
                    track.values.extend([value, if pose.flipped { y } else { -y }]);
                }
            }
        }
        w.layer_track(&track)?;
    }
    data.is_empty().then_some(w.0)
}

pub(crate) fn mirrored(plan: &layer_tracks::LayerMirror, values: [&[f64]; 10]) -> Option<Vec<u8>> {
    let (playback, flags) = plan.playback();
    let tracks = plan.tracks(values);
    let mut w = Writer(Vec::with_capacity(256));
    w.floats(&playback)?;
    w.byte(flags)?;
    w.count(tracks.len())?;
    for track in &tracks { w.layer_track(track)?; }
    Some(w.0)
}

pub(crate) fn frames(data: &[u8]) -> Option<Vec<u8>> {
    packet::page(data, |input| {
        if let loom_runtime::session::Input::List([loom_runtime::session::Input::Text(op), rest @ ..]) = input {
            return match *op {
                "maskPlan" => mask_plan(rest),
                "controlStep" => control_step(rest),
                _ => None,
            };
        }
        with_plan(input, encode)?
    })?
}

fn input_number(v: &loom_runtime::session::Input<'_>) -> Option<f64> {
    match v {
        loom_runtime::session::Input::Double(n) => Some(*n),
        loom_runtime::session::Input::Int(n) => Some(*n as f64),
        _ => None,
    }
}

fn input_numbers(v: &loom_runtime::session::Input<'_>) -> Option<Vec<f64>> {
    let loom_runtime::session::Input::List(items) = v else { return None };
    items.iter().map(input_number).collect()
}

fn input_timing(v: &loom_runtime::session::Input<'_>) -> Option<loom_motion::Timing> {
    match v {
        loom_runtime::session::Input::Text(name) => Some(loom_motion::Timing::named(name)),
        loom_runtime::session::Input::List([a, b, c, d]) => Some(loom_motion::Timing::Bezier([
            input_number(a)?,
            input_number(b)?,
            input_number(c)?,
            input_number(d)?,
        ])),
        _ => None,
    }
}

fn mask_plan(args: &[loom_runtime::session::Input<'_>]) -> Option<Vec<u8>> {
    use loom_motion::{KeyframeOptions, Rect, layer_motion::mirror::{MASK_TRACKS, MaskPlan}};
    use loom_runtime::session::Input;
    if args.len() != 11 {
        return None;
    }
    let layer = Rect::new(input_number(&args[0])?, input_number(&args[1])?, input_number(&args[2])?, input_number(&args[3])?);
    let y_sign = input_number(&args[4])?;
    let limit = input_number(&args[5])?;
    let Input::Int(flags) = args[6] else { return None };
    let times = input_numbers(&args[7])?;
    let timing = input_timing(&args[8])?;
    let Input::List(curve_items) = args[9] else { return None };
    let curves = curve_items.iter().map(input_timing).collect::<Option<Vec<_>>>()?;
    let Input::List(track_items) = args[10] else { return None };
    if track_items.len() != 5 {
        return None;
    }
    let mut tracks = [const { None }; 5];
    for (slot, item) in tracks.iter_mut().zip(track_items.iter()) {
        if let Input::List([values, own]) = item {
            let values = input_numbers(values)?;
            let own = if matches!(own, Input::Null) { None } else { Some(input_timing(own)?) };
            *slot = Some((values, own));
        }
    }
    let options = KeyframeOptions {
        times: (!times.is_empty()).then_some(times),
        timing,
        curves,
        ..KeyframeOptions::default()
    };
    let plan = MaskPlan::new(tracks, &options, layer, y_sign, limit, flags & 1 != 0, flags & 2 != 0, flags & 4 != 0)?;
    let bounds = plan.bounds();
    let position = plan.position();
    let rest = plan.shown(f64::INFINITY, None, false);
    let samples: Vec<_> = plan
        .samples
        .iter()
        .enumerate()
        .filter_map(|(i, channel)| channel.as_ref().map(|c| (MASK_TRACKS[i], c.values.as_slice())))
        .collect();
    let out_tracks = plan.tracks();
    let reveal = plan.reveal_frames();
    let mut w = Writer(Vec::with_capacity(256));
    w.floats(&[
        plan.ring(),
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
        position.x,
        position.y,
        plan.radius(),
        rest.rect.origin.x,
        rest.rect.origin.y,
        rest.rect.size.width,
        rest.rect.size.height,
        rest.radius,
    ])?;
    w.count(samples.len())?;
    for (name, values) in samples {
        w.string(name)?;
        w.series(values)?;
    }
    w.count(out_tracks.len())?;
    for track in out_tracks {
        w.string(track.name)?;
        w.string(track.path)?;
        w.byte(track.additive as u8)?;
        w.series(&track.values)?;
    }
    w.count(reveal.len())?;
    for (time, rect) in reveal {
        w.floats(&[time, rect.origin.x, rect.origin.y, rect.size.width, rect.size.height])?;
    }
    Some(w.0)
}

fn control_step(args: &[loom_runtime::session::Input<'_>]) -> Option<Vec<u8>> {
    use loom_motion::{ControlTimeline, KeyframeOptions};
    use loom_runtime::session::Input;
    if args.len() != 13 {
        return None;
    }
    let start = input_number(&args[0])?;
    let now = input_number(&args[1])?;
    let duration = input_number(&args[2])?;
    let repeat_count = input_number(&args[3])? as f32;
    let offset = input_number(&args[4])?;
    let Input::Int(flags) = args[5] else { return None };
    let Input::Int(fired) = args[6] else { return None };
    let times = input_numbers(&args[7])?;
    let timing = input_timing(&args[8])?;
    let Input::List(curve_items) = args[9] else { return None };
    let curves = curve_items.iter().map(input_timing).collect::<Option<Vec<_>>>()?;
    let Input::List(param_items) = args[10] else { return None };
    let mut params = Vec::with_capacity(param_items.len());
    for item in param_items {
        let Input::List([Input::Text(name), values]) = item else { return None };
        params.push(((*name).to_owned(), input_numbers(values)?));
    }
    let event_times = input_numbers(&args[11])?;
    let delivered = if matches!(args[12], Input::Null) { None } else { Some(input_numbers(&args[12])?) };
    let options = KeyframeOptions {
        times: (!times.is_empty()).then_some(times),
        duration,
        repeat_count,
        autoreverse: flags & 1 != 0,
        offset,
        timing,
        curves,
        ..KeyframeOptions::default()
    };
    let mut timeline = ControlTimeline::from_state(
        &options,
        start,
        params,
        event_times,
        usize::try_from(fired).ok()?,
        delivered,
        flags & 4 != 0,
    );
    let step = timeline.step(now, flags & 2 != 0);
    let mut w = Writer(Vec::with_capacity(64));
    w.byte(timeline.finished() as u8)?;
    w.count(timeline.fired())?;
    w.count(step.events.len())?;
    if let Some(values) = step.values {
        w.byte(1)?;
        let raw: Vec<f64> = values.into_iter().map(|(_, value)| value).collect();
        w.series(&raw)?;
    } else {
        w.byte(0)?;
    }
    Some(w.0)
}

fn encode(values: Values<'_>, plan: Plan<'_>) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::with_capacity(256));
    if plan.numeric {
        w.byte(2)?;
        let o = plan.options;
        w.floats(&[o.duration, o.delay])?;
        w.byte(o.autoreverse as u8)?;
        w.frame_timing(o.timing)?;
        w.series(o.times.as_deref().unwrap_or_default())?;
        w.frame_numbers(plan.numbers)?;
        return Some(w.0);
    }
    w.byte(plan.copies.is_some() as u8)?;
    for tracks in [plan.numbers, plan.params] {
        w.frame_numbers(tracks)?;
    }
    for tracks in [plan.colors, plan.lists] {
        w.count(tracks.len())?;
        for (name, items) in tracks {
            w.string(name)?;
            w.frame_items(values, &items)?;
        }
    }
    w.count(plan.texts.len())?;
    for text in plan.texts {
        w.string(&text)?;
    }
    w.count(plan.events.len())?;
    for e in plan.events {
        w.floats(&[e.at])?;
        w.string(e.name)?;
        w.frame_items(values, e.arguments)?;
    }
    w.value(values, plan.restart.unwrap_or(Value::Null), 0)?;
    let o = plan.options;
    w.floats(&[
        o.duration,
        o.repeat_count as f64,
        o.delay,
        o.since.unwrap_or(0.),
        o.offset,
        plan.settle,
    ])?;
    for flag in [
        o.autoreverse,
        o.is_global,
        plan.continuous,
        plan.circular,
        plan.invert,
        plan.sampled,
        o.times.is_some(),
    ] {
        w.byte(flag as u8)?;
    }
    if let Some(times) = o.times {
        w.series(&times)?;
    }
    w.frame_timing(o.timing)?;
    w.count(o.curves.len())?;
    for timing in o.curves {
        w.frame_timing(timing)?;
    }
    w.count(plan.timing.len())?;
    for (name, timing) in plan.timing {
        w.string(name)?;
        w.frame_timing(timing)?;
    }
    Some(w.0)
}

impl Writer {
    fn layer_track(&mut self, track: &LayerTrack) -> Option<()> {
        self.string(track.name)?;
        self.string(track.path)?;
        self.floats(&[track.duration, track.delay, track.offset])?;
        let options = u8::from(track.additive) << 1
            | u8::from(track.stays) << 2
            | u8::from(track.repeats) << 3
            | u8::from(track.discrete) << 4
            | u8::from(track.fills_before) << 5
            | u8::from(track.fills_after) << 6;
        self.byte(options)?;
        self.byte(match track.path {
            "position" => 1,
            "bounds" => 2,
            "transform" => 3,
            "backgroundColor" | "fillColor" => 4,
            "endPoint" => 5,
            "locations" => 6,
            _ => 0,
        })?;
        self.byte(track.since.is_some().into())?;
        self.byte(track.whole.is_some().into())?;
        self.floats(track.since.as_slice())?;
        self.floats(track.whole.as_ref().map_or(&[], |curve| curve))?;
        self.series(&track.times)?;
        self.count(track.curves.len())?;
        self.floats(track.curves.as_flattened())?;
        self.count(track.width)?;
        self.series(&track.values)
    }

    fn frame_numbers(&mut self, tracks: Vec<(&str, Vec<f64>)>) -> Option<()> {
        self.count(tracks.len())?;
        for (name, numbers) in tracks {
            self.string(name)?;
            self.series(&numbers)?;
        }
        Some(())
    }

    fn frame_items(&mut self, values: Values<'_>, items: &[Value]) -> Option<()> {
        self.count(items.len())?;
        for &item in items {
            self.value(values, item, 0)?;
        }
        Some(())
    }
    fn series(&mut self, items: &[f64]) -> Option<()> {
        self.count(items.len())?;
        self.floats(items)
    }
    fn frame_timing(&mut self, timing: loom_motion::Timing) -> Option<()> {
        let parsed = ParsedCurve::timing(timing);
        self.u32(parsed.kind)?;
        if parsed.kind == 6 {
            self.floats(&parsed.points)?;
        }
        Some(())
    }
}

#[test]
fn layer_tracks_tell_the_host_which_values_to_install_and_how_to_play_them() {
    for (path, kind) in [("opacity", 0), ("position", 1), ("bounds", 2), ("transform", 3), ("fillColor", 4),
                         ("backgroundColor", 4), ("endPoint", 5), ("locations", 6)] {
        let track = LayerTrack { path, additive: true, stays: true, fills_after: true, ..Default::default() };
        let mut writer = Writer(Vec::new());
        writer.layer_track(&track).unwrap();
        let start = 8 + path.len() + 24;
        assert_eq!(&writer.0[start..start + 4], &[70, kind, 0, 0]);
    }
}
