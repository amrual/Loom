use super::walk::LineSource;
use crate::text::block_layout::{Backdrop, Block, Flow, Options};

#[derive(Clone)]
pub struct Row<L> {
    pub line: L,
    pub x: f64,
    pub y: f64,
    pub boxed: bool,
    pub marked: bool,
}

pub struct Flowed<L> {
    pub rows: Vec<Row<L>>,
    pub boxes: Vec<Backdrop>,
    pub truncated: bool,
    pub source: Option<L>,
    pub flow: Flow,
}

impl<L> Flowed<L> {
    pub fn new(options: &Options, blocks: &[Block]) -> Self {
        let flow = Flow::new(options, blocks);
        Self { rows: Vec::new(), boxes: Vec::new(), truncated: false, source: None, flow }
    }
}

struct Last<L> {
    line: L,
    truncated: bool,
    marked: bool,
}

pub fn flow<S: LineSource>(
    source: &mut S,
    options: &Options,
    blocks: &[Block],
    reserve: f64,
    truncation: u8,
    out: &mut Flowed<S::Line>,
) -> Result<(), S::Stop> {
    while !out.flow.done {
        let slot = out.flow.slot;
        let count = if slot.skip_break { 1 } else { source.suggested(slot.start, slot.room)? };
        if count <= 0 {
            advance(out, options, blocks, count, 0.);
            break;
        }
        let last = if slot.fit {
            let rest = source.closing(slot.start, source.len() - slot.start)?;
            let last = last(source, &rest, options, reserve, truncation, slot.start, slot.room)?;
            out.truncated |= last.truncated;
            out.source = last.truncated.then_some(rest);
            last
        } else {
            let line = source.line(slot.start, count)?;
            Last { line, truncated: false, marked: false }
        };
        let width = source.measure(&last.line).ink();
        if slot.fit && !options.quote && source.contains_rtl(&last.line) {
            out.flow.slot.extra = 0.;
        }
        advance(out, options, blocks, count, width);
        out.rows.push(Row {
            line: last.line,
            x: slot.leading,
            y: slot.baseline,
            boxed: slot.index >= 0,
            marked: last.marked,
        });
    }
    out.truncated |= out.flow.truncated;
    Ok(())
}

fn last<S: LineSource>(
    source: &mut S,
    rest: &S::Line,
    options: &Options,
    reserve: f64,
    truncation: u8,
    start: isize,
    free: f64,
) -> Result<Last<S::Line>, S::Stop> {
    let whole = if options.quote && free > 0. { free } else { options.width };
    let near = if options.quote { whole } else { free };
    let room = whole - reserve;
    if truncation == 0 {
        let (contents_end, end) = source.paragraph(start)?;
        if contents_end < end && end < source.len() {
            let mark = mark(source, start, near)?;
            let line = source.broken(start, contents_end, room, mark)?;
            return Ok(Last { line, truncated: true, marked: false });
        }
    }
    if source.measure(rest).ink() <= whole {
        return Ok(Last { line: rest.clone(), truncated: false, marked: false });
    }
    let mark = mark(source, start, near)?;
    let refused = options.quote && source.refuses(mark, room);
    let cut = if refused { None } else { source.cut(rest, room, truncation)? };
    let marked = cut.is_none();
    let line = match cut {
        Some(cut) => cut,
        None => source.marked()?,
    };
    Ok(Last { line, truncated: true, marked })
}

fn mark<S: LineSource>(source: &mut S, start: isize, width: f64) -> Result<f64, S::Stop> {
    let at = if width > 0. { source.cluster_end(start, width)? } else { start };
    source.mark(at.min(source.len() - 1), false)
}

fn advance<L>(
    out: &mut Flowed<L>,
    options: &Options,
    blocks: &[Block],
    count: isize,
    width: f64,
) {
    out.flow.advance(options, blocks, count, width);
    if out.flow.merged {
        out.boxes.pop();
    }
    if out.flow.changed {
        out.boxes.push(out.flow.backdrop);
    }
}

#[cfg(test)]
pub(super) mod tests;
