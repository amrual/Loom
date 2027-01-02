use loom_runtime::page::flights;

#[repr(C)]
#[derive(Default)]
pub struct DropLook {
    duration: f64,
    fade: f64,
    pub span: f64,
    pub opacity: f64,
    pub scale: f64,
    zoom: bool,
}

pub fn drop_look(scale: f64, duration: f64, fade: f64, spring: bool, elapsed: f64) -> DropLook {
    let look = flights::drop_look(scale, duration, fade, spring, elapsed);
    DropLook {
        duration: look.duration,
        fade: look.fade,
        span: look.span,
        opacity: look.opacity,
        scale: look.scale,
        zoom: look.zoom,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Track {
    launch: crate::scroll::ControlRect,
    snapshot: crate::scroll::ControlRect,
    radius: f64,
    now: f64,
    until: f64,
    next: f64,
    duration: f64,
    uses_overlay: bool,
    animating: bool,
    release_overlay: bool,
    has_snapshot: bool,
    mask: bool,
    covered: bool,
    drawn: bool,
    sample: bool,
    fade: bool,
    sampled: bool,
    polling: bool,
    drop: bool,
}

impl Track {
    pub(crate) fn plan(&mut self) {
        self.release_overlay = !self.uses_overlay && !self.animating;
        self.snapshot = flights::parked_frame(self.has_snapshot.then_some(self.snapshot.into()), self.launch.into()).into();
        self.mask = self.radius > 0.;
        self.duration = flights::STAND_IN_FADE_DURATION;
        self.drop = !self.covered;
        self.fade = self.covered && (self.now >= self.until || self.sampled && self.drawn);
        self.sample = self.covered && !self.fade && !self.sampled;
        if self.covered && self.sampled && !self.fade && !self.polling {
            self.polling = true;
            self.next = flights::STAND_IN_POLL_INTERVAL;
        }
    }
}

#[cfg(test)]
mod landing_tests {
    use super::*;

    #[test]
    fn frames_and_lifecycles() {
        use crate::scroll::ControlRect;
        let mut t = Track {
            snapshot: ControlRect { x: 1., y: 2., width: 3., height: 4. },
            launch: ControlRect { x: 5., y: 6., width: 7., height: 8. },
            has_snapshot: true,
            radius: 4.,
            covered: true,
            now: 1.,
            until: 2.,
            ..Track::default()
        };
        let frame = |r: ControlRect| [r.x, r.y, r.width, r.height];
        t.plan();
        assert_eq!(frame(t.snapshot), [1., 2., 3., 4.]);
        assert!(t.mask && t.release_overlay && !t.fade && t.sample);
        t.has_snapshot = false;
        t.radius = 0.;
        t.uses_overlay = true;
        t.now = 2.;
        t.plan();
        assert_eq!(frame(t.snapshot), [5., 6., 7., 8.]);
        assert!(!t.mask && !t.release_overlay && t.fade && !t.sample);
        t.uses_overlay = false;
        t.animating = true;
        t.now = 1.;
        t.sampled = true;
        t.drawn = true;
        t.plan();
        assert!(!t.release_overlay && t.fade);
    }

    #[test]
    fn target_clipping_and_normalized_ghost_crop() {
        let bounds = flights::target_inset(&[10., 20., 100., 50.]);
        assert!(flights::accepts(flights::target_inset(&[9., 19., 102., 52.]), bounds));
        assert!(!flights::accepts(flights::target_inset(&[9., 19., 103., 52.]), bounds));
        let clipped = flights::crop(flights::target_inset(&[0., 45., 60., 50.]), bounds).unwrap_or_default();
        assert_eq!(
            (clipped.x, clipped.y, clipped.width, clipped.height),
            (0., 0.5, 0.5, 0.5)
        );
        assert!(!flights::visible(flights::target_inset(&[0., 0., 1., f64::INFINITY])));
        assert_eq!(flights::content(flights::target_inset(&[5., 6., 3., 4.]), bounds).x, 15.);
    }

    #[test]
    fn drop_uses_independent_opacity_and_scale_clocks() {
        let start = drop_look(0.5, 0.4, 0.2, false, 0.);
        assert_eq!((start.span, start.opacity, start.scale), (0.4, 1., 1.));
        let midway = drop_look(0.5, 0.4, 0.2, false, 0.2);
        assert_eq!(midway.opacity, 0.);
        assert!((midway.scale - 0.75).abs() < 0.00001);
    }
}
