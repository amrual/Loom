use super::{Point, swift_max, swift_min};
use crate::model::Frame;

pub fn join(previous: &mut Frame, next: Frame) -> bool {
    if next.x > previous.x + previous.width + 0.5 {
        return false;
    }
    let bottom = (previous.y + previous.height).max(next.y + next.height);
    previous.y = previous.y.min(next.y);
    previous.height = bottom - previous.y;
    previous.width = previous.width.max(next.x + next.width - previous.x);
    true
}

#[derive(Clone, Copy)]
pub struct Band {
    pub line: Frame,
    pub origin: Point,
    pub continues: bool,
    pub rtl: bool,
}

impl Band {
    fn extension(self, content: Frame) -> Frame {
        let (x, edge) = if self.rtl {
            (self.line.x, content.x)
        } else {
            (content.x + content.width, self.line.x + self.line.width)
        };
        Frame { x, width: swift_max(0., edge - x), ..content }
    }

    fn place(self, span: Frame) -> Frame {
        let limit = if self.continues && !self.rtl {
            self.line.x + self.line.width
        } else {
            f64::MAX
        };
        Frame {
            x: span.x + self.origin.x,
            y: self.line.y + self.origin.y,
            width: swift_max(0., swift_min(span.x + span.width, limit) - span.x),
            height: self.line.height,
        }
    }

    pub fn single(self, bounds: Frame) -> (Frame, Option<Frame>) {
        if !self.continues {
            return (self.place(bounds), None);
        }
        let mut parts = [bounds, bounds];
        let count = self.parts(&mut parts);
        (parts[0], (count == 2).then_some(parts[1]))
    }

    pub fn parts<T: Copy + Into<Frame> + From<Frame>>(self, parts: &mut [T]) -> usize {
        if self.continues && let Some(content) = parts.last_mut() {
            *content = self.extension((*content).into()).into();
        }
        parts.sort_unstable_by(|a, b| {
            let a: Frame = (*a).into();
            let b: Frame = (*b).into();
            a.x.total_cmp(&b.x)
        });
        let Some(first) = parts.first() else { return 0 };
        let mut span: Frame = (*first).into();
        let mut count = 0;
        for i in 1..parts.len() {
            let next = parts[i].into();
            if !join(&mut span, next) {
                parts[count] = self.place(span).into();
                count += 1;
                span = next;
            }
        }
        parts[count] = self.place(span).into();
        count + 1
    }
}

pub enum Caret {
    Wrap(f64),
    Glyph(f64),
    Trailing(f64),
    Bidi { primary: f64, secondary: f64, upstream: bool },
}

impl Caret {
    pub fn frame(self, line: Frame, width: f64) -> Frame {
        let x = match self {
            Self::Wrap(end) => swift_min(end, line.x + line.width - width),
            Self::Glyph(offset) => line.x + offset,
            Self::Trailing(end) => end,
            Self::Bidi { primary, secondary, upstream } => if upstream { secondary } else { primary },
        };
        Frame { x, width, ..line }
    }
}

pub fn past_end(y: f64, bottom: f64, empty: Frame) -> bool {
    y >= bottom || empty.width > 0. && empty.height > 0. && y >= empty.y
}

pub fn snap(start: usize, length: usize, fraction: f64) -> usize {
    if fraction > 0.5 { start.saturating_add(length) } else { start }
}

pub fn upstream(point: Point, caret: Point, other_x: f64, soft: bool) -> bool {
    if soft {
        point.y < caret.y
    } else {
        (point.x - other_x).abs() < (point.x - caret.x).abs()
    }
}
