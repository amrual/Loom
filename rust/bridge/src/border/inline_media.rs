use super::{ControlRect, guard};
use loom_motion::Point;
use loom_render::inline::media::{self, Visibility};

#[repr(C)]
#[derive(Default)]
struct Placement {
    frame: ControlRect,
    bounds: ControlRect,
    concealed: bool,
}

control_calls! {
    fn loom_inline_place(rect:ControlRect, dx:f64, dy:f64, bounds:ControlRect, first:bool, spoiler:bool, revealed:bool) -> Placement = Placement::default(), {
        let placed = media::place(
            rect.menu_rect(), Point { x: dx, y: dy }, (!first).then(|| bounds.menu_rect()), spoiler, revealed,
        );
        Placement {
            frame: placed.frame.into(),
            bounds: placed.bounds.into(),
            concealed: placed.concealed,
        }
    };
    fn loom_inline_concealed(frame:ControlRect, spoiler:ControlRect) -> bool = false,
        media::concealed(frame.menu_rect(), spoiler.menu_rect());
    fn loom_inline_visibility(bounds:ControlRect, visible:ControlRect) -> Visibility = Visibility::default(),
        media::visibility(bounds.menu_rect(), visible.menu_rect());
    fn loom_inline_intersects(frame:ControlRect, visible:ControlRect) -> bool = false,
        media::intersects(frame.menu_rect(), visible.menu_rect());
}
