#![forbid(unsafe_code)]

use crate::find;
use loom_render::text::{
    block_layout::{Backdrop, Block, Options},
    editor::Font,
    label::{Ask, Label, Line, Mark, Missing, Row},
    line_fit::Widths,
    line_geometry::{self, Placed, Run},
};
use std::cell::LazyCell;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Lay {
    pub width: f64,
    pub height: f64,
    pub box_width: f64,
    pub lines: usize,
    pub glyphs: usize,
    pub runs: usize,
    pub boxes: usize,
    pub mark_at: isize,
    pub laid: bool,
    pub truncated: bool,
    pub wants_mark: bool,
    pub mark_styled: bool,
    pub short: bool,
    pub has_source: bool,
    pub keeps: Widths,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Face {
    pub size: f64,
    pub weight: f64,
    pub family: usize,
    pub features: usize,
    pub flags: u32,
    pub monospaced: bool,
}

pub fn fonts(faces: &[Face], mut names: &str) -> Option<Vec<Font>> {
    let mut name = |length| {
        let (name, rest) = names.split_at_checked(length)?;
        names = rest;
        Some(name.to_owned())
    };
    let font = |face: &Face| {
        let &Face {
            size,
            weight,
            flags,
            monospaced,
            ..
        } = face;
        Some(Font {
            face: name(face.family)?,
            features: name(face.features).filter(|tags| !tags.contains('\0'))?,
            size,
            weight,
            flags,
            monospaced,
            ..Default::default()
        })
    };
    faces.iter().map(font).collect()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Marked {
    pub id: u64,
    pub start: isize,
    pub length: isize,
}

pub struct Blocks<'a> {
    pub options: Option<&'a Options>,
    pub items: &'a [Block],
}

pub struct Buffers<'a> {
    pub rows: &'a mut [Row],
    pub placed: &'a mut [Placed],
    pub runs: &'a mut [Run],
}

impl Buffers<'_> {
    fn write(&mut self, above: usize, lines: &[Line]) -> (usize, usize, usize, bool) {
        let (mut glyphs, mut runs, mut short) = (0, 0, above + lines.len() > self.rows.len());
        for (index, line) in lines.iter().enumerate() {
            let room = self.runs.get_mut(runs..).unwrap_or_default();
            let found = line_geometry::runs(&line.placed, room);
            match self.placed.get_mut(glyphs..glyphs + line.placed.len()) {
                Some(slot) => slot.copy_from_slice(&line.placed),
                None => short = true,
            }
            short |= found.is_none();
            let found = found.unwrap_or(line.placed.len());
            if let Some(slot) = self.rows.get_mut(above + index) {
                *slot = Row {
                    glyphs: line.placed.len(),
                    runs: found,
                    ..line.row
                };
            }
            glyphs += line.placed.len();
            runs += found;
        }
        (lines.len(), glyphs, runs, short)
    }
}

fn copied<T: Copy>(from: &[T], into: &mut [T]) -> bool {
    into.get_mut(..from.len()).map(|slots| slots.copy_from_slice(from)).is_some()
}

pub fn lay(
    id: u64,
    text: &[u8],
    ask: Ask,
    mark: Marked,
    blocks: Blocks,
    buffers: &mut Buffers,
    boxes: &mut [Backdrop],
) -> Lay {
    let Some(label) = find::<Label>(id) else { return Lay::default() };
    let units = LazyCell::new(|| {
        let text = std::str::from_utf8(text).unwrap_or_default();
        text.encode_utf16().collect::<Vec<_>>()
    });
    let mut last = None;
    loop {
        match attempt(&label, ask, mark, &blocks, buffers, boxes) {
            Ok(lay) => return lay,
            Err(Missing::Letters(wanted)) if last != Some(wanted) => {
                label.reshape(wanted, &units);
                last = Some(wanted);
            }
            Err(Missing::Letters(_)) => return Lay::default(),
            Err(Missing::Mark { at, styled }) => {
                return Lay {
                    wants_mark: true,
                    mark_at: at,
                    mark_styled: styled,
                    ..Default::default()
                };
            }
        }
    }
}

fn attempt(
    label: &Label,
    ask: Ask,
    mark: Marked,
    blocks: &Blocks,
    buffers: &mut Buffers,
    boxes: &mut [Backdrop],
) -> Result<Lay, Missing> {
    if blocks.options.is_none() && ask.length >= 0 && mark.id == 0 {
        let keeps = Some(ask.width)
            .filter(|&width| width != 0. && width.is_finite())
            .and_then(|width| label.keeps(ask.start, ask.length, width))
            .unwrap_or_default();
        if buffers.rows.is_empty() {
            return Ok(Lay {
                laid: true,
                keeps,
                ..Default::default()
            });
        }
        let line = label.line(ask.start, ask.length, !buffers.placed.is_empty())?;
        let width = line.row.width;
        let (lines, glyphs, runs, short) = buffers.write(0, &[line]);
        return Ok(Lay {
            width,
            lines,
            glyphs,
            runs,
            laid: true,
            short,
            keeps,
            ..Default::default()
        });
    }
    if blocks.options.is_none() && ask.length < 0 && ask.breaks_clusters {
        let length = label.cluster_length(ask.start, ask.width)?;
        if let Some(slot) = buffers.rows.first_mut() {
            *slot = Row {
                location: ask.start,
                length,
                ..Default::default()
            };
        }
        return Ok(Lay {
            lines: 1,
            laid: true,
            short: buffers.rows.is_empty(),
            ..Default::default()
        });
    }
    let held = (mark.id != 0).then(|| find::<Label>(mark.id)).flatten();
    let marked = held.as_ref().and_then(|held| {
        let line = held.line(mark.start, mark.length, true).ok()?;
        Some((line, held))
    });
    let mark_at = |at, styled| {
        marked
            .as_ref()
            .map(|(line, held)| Mark { line, looks: held.looks() })
            .ok_or(Missing::Mark { at, styled })
    };
    let draws = mark.id != 0 || !buffers.placed.is_empty() || !buffers.runs.is_empty();
    let (above, stacked) = match blocks.options {
        Some(options) => (
            0,
            Some(label.flow_lines(ask, options, blocks.items, draws, mark_at)?),
        ),
        None => {
            let above = ask.above as usize;
            let Some(kept) = buffers.rows.get_mut(..above) else {
                return Ok(Lay::default());
            };
            (above, label.stack_lines(ask, draws, kept, mark_at)?)
        }
    };
    let Some(stacked) = stacked else {
        return Ok(Lay::default());
    };
    let (lines, glyphs, runs, short) = buffers.write(above, &stacked.lines);
    Ok(Lay {
        width: stacked.width,
        height: stacked.height,
        box_width: stacked.box_width,
        lines,
        glyphs,
        runs,
        boxes: stacked.boxes.len(),
        laid: true,
        truncated: stacked.truncated,
        has_source: stacked.has_source,
        short: !copied(&stacked.boxes, boxes) | short,
        keeps: stacked.keeps,
        ..Default::default()
    })
}
