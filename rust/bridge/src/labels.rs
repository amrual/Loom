#![forbid(unsafe_code)]

use crate::find;
use loom_render::text::{
    block_layout::{Backdrop, Block, Options},
    label::{Ask, Label, Letter, Line, Mark, Missing, Row, Wanted},
    line_fit::Widths,
    line_geometry::{self, Placed, Run},
};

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
    pub wanted_start: isize,
    pub wanted_length: isize,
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
    fn write(&mut self, lines: &[Line]) -> (usize, usize, usize, bool) {
        let (mut glyphs, mut runs, mut short) = (0, 0, lines.len() > self.rows.len());
        for (index, line) in lines.iter().enumerate() {
            let room = self.runs.get_mut(runs..).unwrap_or_default();
            let found = line_geometry::runs(&line.placed, room);
            match self.placed.get_mut(glyphs..glyphs + line.placed.len()) {
                Some(slot) => slot.copy_from_slice(&line.placed),
                None => short = true,
            }
            short |= found.is_none();
            let found = found.unwrap_or(line.placed.len());
            if let Some(slot) = self.rows.get_mut(index) {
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
    ask: Ask,
    mark: Marked,
    blocks: Blocks,
    (wanted, letters): (Wanted, &[Letter]),
    mut buffers: Buffers,
    boxes: &mut [Backdrop],
) -> Lay {
    let Some(label) = find::<Label>(id) else { return Lay::default() };
    if wanted.length > 0 {
        label.supply(wanted, letters);
    }
    if blocks.options.is_none() && ask.length >= 0 && mark.id == 0 {
        let keeps = Some(ask.width)
            .filter(|&width| width != 0. && width.is_finite())
            .and_then(|width| label.keeps(ask.start, ask.length, width))
            .unwrap_or_default();
        if buffers.rows.is_empty() {
            return Lay { laid: true, keeps, ..Default::default() };
        }
        return match label.line(ask.start, ask.length, !buffers.placed.is_empty()) {
            Ok(line) => {
                let width = line.row.width;
                let (lines, glyphs, runs, short) = buffers.write(&[line]);
                Lay { width, lines, glyphs, runs, laid: true, short, keeps, ..Default::default() }
            }
            Err(Missing::Letters(Wanted { start, length })) => {
                Lay { wanted_start: start, wanted_length: length, ..Default::default() }
            }
            Err(Missing::Mark { .. }) => Lay::default(),
        };
    }
    if blocks.options.is_none() && ask.length < 0 && ask.breaks_clusters {
        return match label.cluster_length(ask.start, ask.width) {
            Ok(length) => {
                if let Some(slot) = buffers.rows.first_mut() {
                    *slot = Row { location: ask.start, length, ..Default::default() };
                }
                Lay { lines: 1, laid: true, short: buffers.rows.is_empty(), ..Default::default() }
            }
            Err(Missing::Letters(Wanted { start, length })) => {
                Lay { wanted_start: start, wanted_length: length, ..Default::default() }
            }
            Err(Missing::Mark { .. }) => Lay::default(),
        };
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
    let stacked = match blocks.options {
        Some(options) => label.flow_lines(ask, options, blocks.items, draws, mark_at).map(Some),
        None => {
            let Some((kept, rows)) = buffers.rows.split_at_mut_checked(ask.above as usize) else {
                return Lay::default();
            };
            buffers.rows = rows;
            label.stack_lines(ask, draws, kept, mark_at)
        }
    };
    match stacked {
        Ok(Some(stacked)) => {
            let (lines, glyphs, runs, short) = buffers.write(&stacked.lines);
            let short = !copied(&stacked.boxes, boxes) | short;
            Lay {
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
                short,
                keeps: stacked.keeps,
                ..Default::default()
            }
        }
        Ok(None) => Lay::default(),
        Err(Missing::Letters(Wanted { start, length })) => {
            Lay { wanted_start: start, wanted_length: length, ..Default::default() }
        }
        Err(Missing::Mark { at, styled }) => {
            Lay { wants_mark: true, mark_at: at, mark_styled: styled, ..Default::default() }
        }
    }
}
