use super::guard;
use crate::navigation::{Header, header};
use loom_motion::pages::{Departure, Fade, HeaderDepartures, fade, slide};
use std::sync::{LazyLock, Mutex};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StageMotion {
    model: f64,
    target: f64,
    shown: f64,
    duration: f64,
    animated: bool,
    layer: bool,
    running: bool,
    fade: bool,
}

#[repr(C)]
#[derive(Default)]
struct HeaderDeparture {
    travel: f64,
    from: f64,
    to: f64,
    turn: u64,
    animate: bool,
    stop: bool,
    accepted: bool,
}

impl StageMotion {
    fn plan(self, header: u64) -> HeaderDeparture {
        let mut result = HeaderDeparture { accepted: true, ..Default::default() };
        if header != 0 {
            match headers().dismiss(header, self.model, self.target, self.animated, self.duration, self.layer) {
                Departure::Remove { stop } => result.stop = stop,
                Departure::Slide { travel, turn } => {
                    result.travel = travel;
                    result.turn = turn;
                    result.animate = true;
                }
            }
        } else if self.fade {
            match fade(self.model as f32, self.target as f32, self.layer, self.running, || Some(self.shown), self.duration, self.animated) {
                Fade::Ignore => result.accepted = false,
                Fade::Set { opacity, stop } => {
                    result.to = opacity as f64;
                    result.stop = stop;
                }
                Fade::Animate { from, to, .. } => {
                    result.from = from;
                    result.to = to;
                    result.animate = true;
                }
            }
        } else if let Some(step) = slide(self.model, self.target, self.layer, self.running, || Some(self.shown), self.duration, self.animated) {
            result.to = step.target;
            result.stop = step.stop;
            result.animate = step.offset.is_some();
            result.travel = step.offset.unwrap_or_default();
        } else {
            result.accepted = false;
        }
        result
    }
}

fn headers() -> std::sync::MutexGuard<'static, HeaderDepartures> {
    static HEADERS: LazyLock<Mutex<HeaderDepartures>> = LazyLock::new(Default::default);
    HEADERS.lock().unwrap_or_else(|e| e.into_inner())
}

control_calls! {
    fn loom_nav_header(reserved:f64,bottom:f64,height:f64,real:f64,id:u64) -> Header = Default::default(),
        header(reserved, bottom, height, real, headers().keep(id));
    fn loom_nav_header_departure(header:u64,motion:StageMotion) -> HeaderDeparture = Default::default(), motion.plan(header);
    fn loom_nav_header_done(id:u64,turn:u64) -> bool = false, headers().completed(id, turn);
}

#[test]
fn stage_motion_preserves_departure_ownership_and_retargets_only_running_layers() {
    let motion = StageMotion { model: 30., target: 80., shown: 50., duration: 1., animated: true, layer: true, ..Default::default() };
    let header = loom_nav_header_departure(901, motion);
    assert!(header.animate);
    let at_rest = loom_nav_header_departure(0, motion);
    assert!(at_rest.accepted && at_rest.animate && !at_rest.stop);
    assert_eq!((at_rest.travel, at_rest.to), (-50., 80.));
    let running = StageMotion { running: true, ..motion };
    assert_eq!(loom_nav_header_departure(0, running).travel, -30.);
    let instant = loom_nav_header_departure(0, StageMotion { duration: f64::NAN, ..running });
    assert!(instant.stop && instant.accepted && !instant.animate);
    let bare = loom_nav_header_departure(0, StageMotion { layer: false, ..running });
    assert!(bare.accepted && !bare.stop && !bare.animate);
    assert!(!loom_nav_header_departure(0, StageMotion { target: f64::INFINITY, ..running }).accepted);
    let opacity = StageMotion { model: 1., target: -1., shown: 0.375, fade: true, ..running };
    let fade = loom_nav_header_departure(0, opacity);
    assert!(fade.accepted && fade.animate && !fade.stop);
    assert_eq!((fade.from, fade.to), (0.375, 0.));
    assert!(!loom_nav_header_departure(0, StageMotion { layer: false, ..opacity }).accepted);
    assert!(!loom_nav_header_departure(0, StageMotion { shown: 1., target: 2., ..opacity }).accepted);
    let stop = loom_nav_header_departure(0, StageMotion { animated: false, target: 2., ..opacity });
    assert!(stop.stop && stop.accepted && !stop.animate);
    assert_eq!(stop.to, 1.);
    assert!(loom_nav_header_done(901, header.turn));
}
