use super::{Input, LoomBridgeAnswer, Reason, bytes, frame::Writer, list, number, packet};
use loom_runtime::controls::haptics::{Budget, Gate};
use std::sync::Mutex;

pub(super) fn ask(state: &Mutex<Gate>, data: &[u8]) -> LoomBridgeAnswer {
    let Ok(mut gate) = state.try_lock() else { return Reason::Busy.refused() };
    let mut out = Writer(Vec::new());
    match packet(data, |root| command(&mut gate, list(root)?, &mut out)) {
        Some(()) => bytes(|| Some(out.0)),
        None => Reason::Invalid.refused(),
    }
}

fn command(gate: &mut Gate, request: &[Input<'_>], out: &mut Writer) -> Option<()> {
    use Input::*;
    match *request {
        [window, Int(calls), Int(taps), Int(limit), seconds, gap] if gate.budget.is_none() => {
            gate.budget = Some(Budget {
                action_seconds: match window { Null => None, _ => Some(number(window)?) },
                calls_per_action: calls,
                taps_per_second: taps,
                pattern_taps: limit,
                pattern_seconds: number(seconds)?,
                gap: number(gap)?,
            });
            out.byte(1)
        }
        [Bool(direct), Int(action), age, now, Bool(pattern), List(args)] => {
            out.u64(0)?;
            let mut written = Some(());
            gate.call(direct, action as u64, number(age)?, number(now)?, pattern, args, |tap| {
                written = written.and_then(|()| {
                    out.byte(tap.kind)?;
                    out.byte(tap.after_draw.into())?;
                    out.floats(&[tap.delay])
                });
            });
            out.0[..8].copy_from_slice(&gate.pattern.to_le_bytes());
            written
        }
        [Int(pattern), now] => out.byte(gate.play(pattern as u64, number(now)?).into()),
        [Text("refusedTaps")] => out.u64(gate.refused_taps),
        _ => None,
    }
}
