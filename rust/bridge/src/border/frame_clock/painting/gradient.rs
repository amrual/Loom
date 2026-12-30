use crate::border::{guard, lend};
use crate::vectors::LoomVectorPoint as Point;
use loom_runtime::display::Shape;

#[repr(C)]
struct Gradient {
    start: Point,
    end: Point,
    angle: f64,
    kind: u8,
}

fn point([x, y]: [f64; 2]) -> Point { Point { x, y } }

fn coords(p: Point) -> Option<[f64; 2]> {
    (p.x.is_finite() && p.y.is_finite()).then_some([p.x, p.y])
}

control_calls! {
    fn loom_gradient_shape(kind:*const u8,length:usize,start:Point,end:Point,center:Point,angle:f64,turned:bool,turn:f64)
        -> Gradient = Gradient { start: point([0.; 2]), end: point([1.; 2]), angle: 0., kind: 0 },
        lend(kind, length, |bytes| {
            let kind = bytes.and_then(|b| str::from_utf8(b).ok()).unwrap_or("");
            let end = coords(end);
            let shape = Shape::gradient(
                kind,
                |key| Ok(match key { "start" => coords(start), "end" => end, _ => coords(center) }),
                || Ok(Some(angle)),
                || Ok(turned.then_some(turn)),
            ).unwrap_or(Shape::Axial { start: [0.; 2], end: [1.; 2] });
            let (start, end, angle, kind) = match shape {
                Shape::Axial { start, end } => (start, end, 0., 0),
                Shape::Radial { start, end } => (start, end, 0., 1),
                Shape::Conic { center, angle } => {
                    let end = end.filter(|_| !turned).unwrap_or_else(||
                        [center[0] + angle.cos() / 2., center[1] + angle.sin() / 2.]);
                    (center, end, angle, 2)
                }
            };
            Gradient { start: point(start), end: point(end), angle, kind }
        });
    fn loom_gradient_turn(angle:f64) -> f64 = 0., Shape::turn(angle);
    fn loom_gradient_stretch(x:f64,y:f64,u:f64,v:f64,w:f64,h:f64) -> Point = point([u, v]),
        point(Shape::stretched([x, y], [u, v], [w, h]));
}
