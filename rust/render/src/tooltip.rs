pub use loom_runtime::{
    controls::tooltip::{starts_right_to_left, tooltip_frame},
    display::Ink,
};

use crate::{
    Frame,
    list::{BoxShape, Command, DisplayList, Quad, Shadow, TextLine},
};

const RADII: [f32; 4] = [5.; 4];

pub struct TooltipDrawing {
    commands: Vec<Command>,
    shadow: [Shadow; 1],
    quad: [Quad; 1],
    lines: Vec<TextLine>,
}

impl TooltipDrawing {
    pub fn new(frame: Frame, fill: u32, border: u32, lines: Vec<TextLine>) -> Self {
        let shape = BoxShape {
            frame,
            radii: RADII,
            smooth: false,
        };
        let commands = [Command::Shadow(0), Command::Quad(0)]
            .into_iter()
            .chain((0..lines.len() as u32).map(Command::Text))
            .collect();
        Self {
            commands,
            shadow: [Shadow {
                shape,
                offset: [0., 2.],
                blur: 8.,
                spread: 0.,
                inset: false,
                color: 0x33,
            }],
            quad: [Quad {
                shape,
                color: fill | 0xff,
                border: 0.5,
                border_color: border,
                gradient: None,
            }],
            lines,
        }
    }

    pub fn notice(frame: Frame, fill: u32, lines: Vec<TextLine>) -> Self {
        let mut drawing = Self::new(frame, fill, 0, lines);
        let [quad] = &mut drawing.quad;
        (quad.color, quad.border, quad.shape.radii) = (fill, 0., RADII.map(|_| frame.height / 2.));
        drawing.commands.remove(0);
        drawing
    }

    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            commands: &self.commands,
            shadows: &self.shadow,
            quads: &self.quad,
            text: &self.lines,
            ..Default::default()
        }
    }
}
