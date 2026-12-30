use crate::scroll::ControlRect;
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

pub fn visible(r: ControlRect) -> bool {
    flights::visible(r.into())
}

#[cfg(test)]
mod landing_tests {
    use super::*;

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
        assert!(!visible(flights::target_inset(&[0., 0., 1., f64::INFINITY]).into()));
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
