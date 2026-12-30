use crate::border::{guard, lend, lend_written};
use crate::{FAILED_ANSWER, LoomBridgeAnswer, find, keep, scroll::SwipeMotionObject};
use loom_motion::{SwipeMotion, SwipeParameters};
use loom_runtime::controls::{
    gesture::SwipeSamples,
    swipe::{Report, Resume, Run},
};
use std::sync::Mutex;

#[repr(C)]
#[derive(Default)]
struct History {
    count: usize,
    translation: f64,
    interval: f64,
    velocity: f64,
    idle: f64,
}

#[repr(C)]
#[derive(Default)]
struct Drag {
    progress: f64,
    translation: f64,
    velocity: f64,
}

#[repr(C)]
#[derive(Default)]
struct Step {
    motion: u64,
    samples: u64,
    rest: u64,
    rest_time: f64,
    time: f64,
    now: f64,
    direction: f64,
    value: f64,
    velocity: f64,
    sampled: f64,
    supplied: bool,
    flag: bool,
    animated: bool,
    waiting: bool,
    action: u8,
}

#[repr(C)]
#[derive(Default)]
struct Outcome {
    time: f64,
    waiting: bool,
    clear_rest: bool,
    result: u8,
}

fn step(s: &Step, parameters: SwipeParameters) -> Option<Outcome> {
    if s.action == 0 && parameters.count > 16_384 {
        return None;
    }
    let rest = if s.rest != 0 && s.now >= s.rest_time {
        let saved = find::<SwipeMotionObject>(s.rest)?;
        Some((saved.motion.lock().ok()?.clone(), s.rest_time))
    } else {
        None
    };
    let driver = find::<SwipeMotionObject>(s.motion)?;
    let history = find::<Mutex<SwipeSamples>>(s.samples)?;
    let mut motion = driver.motion.lock().ok()?;
    let mut samples = history.lock().ok()?;
    if s.action == 3 {
        Run::<SwipeMotion>::begin_gesture(&mut motion, &mut samples);
        return Some(Outcome { time: s.time, waiting: s.waiting, ..Outcome::default() });
    }
    let mut run = Run::new(s.direction, s.time, std::mem::take(&mut *motion));
    run.samples = std::mem::take(&mut *samples);
    run.rest = rest;
    run.awaits_update = s.waiting;
    let speed = s.supplied.then_some(s.velocity);
    let mut result = 0;
    let mut clear_rest = true;
    match s.action {
        0 => {
            run.configure(parameters, s.animated);
            clear_rest = false;
        }
        1 => run.catch_up(s.now),
        2 => match run.resume(s.value, s.now) {
            Resume::Refused => clear_rest = false,
            Resume::Ended => result = 1,
            Resume::Continues => result = 2,
        },
        4 => result = run.drag(s.value, speed, s.sampled, s.now, s.flag) as u8,
        5 => result = run.lift(s.value, speed, s.sampled, s.now, s.flag, s.animated) as u8,
        6 => run.close(s.now, s.animated),
        7 => run.fill(s.value, s.now, s.animated),
        _ => clear_rest = false,
    }
    *motion = run.motion;
    *samples = run.samples;
    Some(Outcome {
        time: run.time,
        waiting: run.awaits_update,
        clear_rest,
        result,
    })
}

control_calls! {
    fn loom_swipe_step(s:Step,parameters:SwipeParameters) -> Outcome = Outcome::default(),
        step(&s, parameters).unwrap_or(Outcome { time: s.time, waiting: s.waiting, ..Outcome::default() });
    fn loom_swipe_samples(source:u64,values:*const f64,count:usize) -> LoomBridgeAnswer = FAILED_ANSWER,
        keep(|_| 0, || {
            let samples = if source != 0 {
                find::<Mutex<SwipeSamples>>(source)?.lock().ok()?.clone()
            } else if count == 0 {
                SwipeSamples::default()
            } else {
                if !count.is_multiple_of(2) { return None; }
                lend(values, count, |data| Some(data?.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect()))?
            };
            Some(Mutex::new(samples))
        });
    fn loom_swipe_samples_copy(id:u64,out:*mut f64,count:usize) -> bool = false,
        lend_written(out, count, |output| {
            let output = output?;
            let samples = find::<Mutex<SwipeSamples>>(id)?;
            let samples = samples.lock().ok()?;
            if output.len() != samples.all().len().checked_mul(2)? { return None }
            for (target, &(time, distance)) in output.chunks_exact_mut(2).zip(samples.all()) {
                target.copy_from_slice(&[time, distance]);
            }
            Some(())
        }).is_some();
    fn loom_swipe_samples_add(id:u64,distance:f64,time:f64) -> () = (), {
        if let Some(samples) = find::<Mutex<SwipeSamples>>(id)
            && let Ok(mut samples) = samples.lock()
        {
            samples.add(distance, time);
        }
    };
    fn loom_swipe_history(id:u64,time:f64) -> History = History::default(),
        find::<Mutex<SwipeSamples>>(id).and_then(|s| {
            let samples = s.lock().ok()?;
            let interval = samples.last_interval();
            Some(History {
                count: samples.all().len(),
                translation: samples.translation(),
                interval: interval.unwrap_or_default(),
                velocity: samples.velocity(time),
                idle: loom_runtime::controls::swipe::idle_delay(interval),
            })
        }).unwrap_or_else(|| History { idle: loom_runtime::controls::swipe::idle_delay(None), ..History::default() });
    fn loom_swipe_report(distance:f64,speed:f64,width:f64,rtl:bool) -> Drag = Drag::default(), {
        let report = Report::new("", distance, speed, width, rtl);
        Drag { progress: report.progress, translation: report.translation, velocity: report.velocity }
    };
}

#[cfg(test)]
pub(super) fn catch_up(motion: u64, time: f64, now: f64) {
    let samples = loom_swipe_samples(0, std::ptr::null(), 0).id;
    let step = Step {
        motion,
        samples,
        time,
        now,
        action: 1,
        ..Step::default()
    };
    let result = loom_swipe_step(step, SwipeParameters::default());
    assert!(result.clear_rest && result.time == now);
    assert!(crate::free(samples));
}

#[test]
fn swipe_samples_retain_the_snapshot_and_preserve_report_signs() {
    let initial = [1., 0., 1.05, 50.];
    let id = loom_swipe_samples(0, initial.as_ptr(), initial.len()).id;
    let copy = loom_swipe_samples(id, std::ptr::null(), 0).id;
    assert_ne!(id, copy);
    assert!((loom_swipe_history(id, 1.06).velocity - 1000.).abs() < 1e-8);
    loom_swipe_samples_add(id, 90., 1.2);
    assert_eq!(loom_swipe_history(id, 1.2).count, 1);
    let mut output = [0.; 4];
    assert!(!loom_swipe_samples_copy(copy, output.as_mut_ptr(), 3));
    assert!(loom_swipe_samples_copy(copy, output.as_mut_ptr(), 4));
    assert_eq!(output, initial);
    assert_eq!(
        loom_swipe_samples(0, initial.as_ptr(), 3),
        crate::REFUSED_ANSWER
    );
    assert!(crate::free(id) && crate::free(copy));
    let report = loom_swipe_report(100., -200., 50., true);
    assert_eq!(
        (report.translation, report.velocity, report.progress),
        (-100., 200., -1.)
    );
}

#[test]
fn swipe_run_rejects_an_oversized_button_list_before_it_resizes() {
    let motion = SwipeMotionObject::keep(SwipeMotion::default(), None).id;
    let samples = loom_swipe_samples(0, std::ptr::null(), 0).id;
    let config = |count| SwipeParameters {
        count,
        ..Default::default()
    };
    let input = Step {
        motion,
        samples,
        ..Default::default()
    };
    assert!(step(&input, config(3)).is_some());
    assert!(step(&input, config(16_385)).is_none());
    let active = find::<SwipeMotionObject>(motion).unwrap();
    assert_eq!(active.motion.lock().unwrap().buttons().len(), 3);
    assert!(crate::free(motion) && crate::free(samples));
}
