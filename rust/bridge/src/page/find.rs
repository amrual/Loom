use super::{
    LivePage, Session, Size,
    frame::Writer,
    input::{integer, list, number, text},
    library, queries,
};
use loom_runtime::{
    controls::shown_text,
    identity::InstanceId,
    layout::{page::PageLayout, style::flag, tree::Kind},
    model::{Frame, SlotId},
    page::Snapshot,
    session::Input,
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

const MOST_GLYPHS: usize = 1 << 20;
const MOST_MATCHES: usize = 16_384;
const MOST_ROWS: u32 = 64;
const MOST_NODES: usize = 2048;
const MOST_TEXTS: usize = 65_536;
const KEPT_BYTES: usize = 1 << 20;
const BATCH: Duration = Duration::from_millis(8);

const UNREALIZED: u8 = 1;
const UNSUPPORTED: u8 = 2;
const LIMIT: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
struct Glyph {
    units: Range<usize>,
    frame: Frame,
    line: i64,
}

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    start: usize,
    string: String,
    length: usize,
    glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug, PartialEq)]
struct Spot {
    list: InstanceId,
    key: Vec<u8>,
    path: Vec<u32>,
}

struct Leaf {
    instance: u32,
    identity: InstanceId,
    spot: Option<Spot>,
    is_whole: bool,
    clip: Frame,
}

struct Segment {
    text: usize,
    piece: Arc<Piece>,
}

#[derive(Default)]
struct Texts {
    leaves: Vec<Leaf>,
    segments: Vec<Segment>,
    omitted: u8,
    revisions: [u64; 2],
}

#[derive(PartialEq)]
struct Scope {
    list: InstanceId,
    count: u32,
    width: f64,
    order: Option<Vec<u32>>,
    inputs: Vec<(SlotId, u64)>,
}

#[derive(Clone)]
struct RowText {
    path: Vec<u32>,
    pieces: Vec<Piece>,
}

#[derive(Clone)]
struct Row {
    key: Vec<u8>,
    texts: Vec<RowText>,
    /// The texts with a line limit, counted once their row is built.
    limited: Vec<RowText>,
    cost: usize,
    is_whole: bool,
}

struct Found {
    id: u32,
    row: u32,
    spot: Spot,
    units: Range<usize>,
    string: String,
}

/// A row with a match in a text of which only the host's lines can tell what is shown.
struct Pending {
    row: u32,
    key: Vec<u8>,
    paths: Vec<Vec<u32>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Searching,
    Complete,
    Incomplete,
}

struct Search {
    kept: Option<u32>,
    id: u32,
    node: u32,
    query: String,
    scope: Scope,
    values: Vec<u8>,
    basis: Option<Vec<u8>>,
    has_trees: bool,
    status: Status,
    processed: u32,
    glyphs: usize,
    omitted: bool,
    found: Vec<Found>,
    pending: Vec<Pending>,
    next: u32,
    /// How many rows of the list this search read itself.
    read: u32,
    /// The texts whose spoiler the user has opened.
    open: Vec<Spot>,
}

#[derive(Default)]
struct Kept {
    basis: Vec<u8>,
    rows: HashMap<u32, Row>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Find {
    generation: u32,
    texts: Texts,
    searches: Vec<Search>,
    last: u32,
    kept: Kept,
    #[cfg(test)]
    read: Vec<u32>,
}

impl Row {
    fn bytes(&self) -> usize {
        let pieces = self.texts.iter().chain(&self.limited).flat_map(|text| &text.pieces);
        pieces.fold(64, |sum, piece| sum + piece.length + 64)
    }
}

impl Kept {
    fn begin(&mut self, basis: &[u8]) {
        if self.basis != basis {
            *self = Self { basis: basis.to_vec(), ..Self::default() };
        }
    }

    fn row(&self, index: u32, glyphs: usize) -> Option<&Row> {
        self.rows.get(&index).filter(|row| row.cost <= glyphs)
    }

    fn keep(&mut self, index: u32, row: &Row) {
        if let Some(old) = self.rows.remove(&index) {
            self.bytes -= old.bytes();
        }
        let bytes = row.bytes();
        if row.is_whole && self.bytes + bytes <= KEPT_BYTES {
            self.bytes += bytes;
            self.rows.insert(index, row.clone());
        }
    }
}

fn cut(glyph: Glyph, clip: Frame) -> Option<Glyph> {
    let Frame { x, y, width, height } = glyph.frame;
    if width == 0. {
        let middle = y + height / 2.;
        let is_inside = x >= clip.x && x < clip.x + clip.width && middle >= clip.y && middle < clip.y + clip.height;
        return is_inside.then_some(glyph);
    }
    let (left, top) = (x.max(clip.x), y.max(clip.y));
    let frame = Frame {
        x: left,
        y: top,
        width: (x + width).min(clip.x + clip.width) - left,
        height: (y + height).min(clip.y + clip.height) - top,
    };
    (frame.width > 0. && frame.height > 0.).then_some(Glyph { frame, ..glyph })
}

fn pieces(string: &[u16], glyphs: Vec<Glyph>) -> Vec<Arc<Piece>> {
    let mut spans: Vec<_> = glyphs.iter().map(|glyph| glyph.units.clone()).collect();
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    let mut pieces: Vec<Piece> = Vec::new();
    for span in spans {
        match pieces.last_mut() {
            Some(last) if last.start + last.length >= span.start => last.length = last.length.max(span.end - last.start),
            _ => pieces.push(Piece { start: span.start, string: String::new(), length: span.len(), glyphs: Vec::new() }),
        }
    }
    for glyph in glyphs {
        let at = pieces.partition_point(|piece| piece.start + piece.length <= glyph.units.start);
        pieces[at].glyphs.push(glyph);
    }
    for piece in &mut pieces {
        piece.string = String::from_utf16_lossy(&string[piece.start..piece.start + piece.length]);
    }
    pieces.into_iter().map(Arc::new).collect()
}

fn rects(piece: &Piece, units: &Range<usize>) -> Vec<Frame> {
    if units.is_empty() {
        return Vec::new();
    }
    let is_met = |glyph: &&Glyph| glyph.units.start < units.end && glyph.units.end > units.start && glyph.frame.width > 0.;
    let mut found: Vec<_> = piece.glyphs.iter().filter(is_met).collect();
    found.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.frame.x.total_cmp(&b.frame.x)));
    let mut joined: Vec<(i64, Frame)> = Vec::new();
    for glyph in found {
        if let Some((line, last)) = joined.last_mut()
            && *line == glyph.line
            && loom_runtime::controls::selection_geometry::join(last, glyph.frame)
        {
            continue;
        }
        joined.push((glyph.line, glyph.frame));
    }
    joined.into_iter().map(|(_, frame)| frame).collect()
}

#[derive(Clone)]
struct Reading {
    pieces: Vec<Arc<Piece>>,
    cost: usize,
    omitted: u8,
    is_open: bool,
}

fn reading(answer: Input<'_>, clip: Frame, room: usize) -> Option<Reading> {
    let mut reading = Reading { pieces: Vec::new(), cost: 0, omitted: 0, is_open: false };
    let (string, is_open, glyphs) = match answer {
        Input::Int(omitted) => {
            reading.omitted = u8::try_from(omitted).ok()?;
            return Some(reading);
        }
        answer => match list(answer)? {
            &[string, Input::Bool(is_open), Input::List(glyphs)] => (string, is_open, Letters::Placed(glyphs)),
            &[string, Input::Bool(is_open), Input::List(hidden), Input::List(runs)] => (string, is_open, Letters::Drawn(hidden, runs)),
            _ => return None,
        },
    };
    reading.is_open = is_open;
    let units: Vec<u16> = text(string)?.encode_utf16().collect();
    let (glyphs, cost) = match glyphs {
        Letters::Placed(glyphs) => (placed(glyphs, room)?, glyphs.len() / 7),
        Letters::Drawn(hidden, runs) => drawn(hidden, runs, room)?,
    };
    if cost > room {
        reading.omitted = LIMIT;
    }
    reading.cost = cost.min(room);
    let seen = glyphs.into_iter().filter(|glyph| is_drawn(glyph, &units));
    reading.pieces = pieces(&units, seen.filter_map(|glyph| cut(glyph, clip)).collect());
    Some(reading)
}

fn is_drawn(glyph: &Glyph, units: &[u16]) -> bool {
    let Frame { x, y, width, height } = glyph.frame;
    let is_drawn = [x, y, width, height].iter().all(|n| n.is_finite()) && height > 0.;
    is_drawn && !glyph.units.is_empty() && units.get(glyph.units.clone()).is_some_and(|units| !units.contains(&0xfffc))
}

enum Letters<'a> {
    Placed(&'a [Input<'a>]),
    Drawn(&'a [Input<'a>], &'a [Input<'a>]),
}

fn placed(glyphs: &[Input<'_>], room: usize) -> Option<Vec<Glyph>> {
    let read = |glyph: &[Input<'_>]| {
        let &[start, length, x, y, width, height, line] = glyph else { return None };
        let (start, length): (usize, usize) = (integer(start)?, integer(length)?);
        let frame = Frame { x: number(x)?, y: number(y)?, width: number(width)?, height: number(height)? };
        Some(Glyph { units: start..start.checked_add(length)?, frame, line: integer(line)? })
    };
    glyphs.chunks_exact(7).take(room).map(read).collect()
}

fn drawn(hidden: &[Input<'_>], runs: &[Input<'_>], room: usize) -> Option<(Vec<Glyph>, usize)> {
    let pair = |range: &[Input<'_>]| Some(integer::<usize>(range[0])?..integer::<usize>(range[1])?);
    let hidden = hidden.chunks_exact(2).map(pair).collect::<Option<Vec<_>>>()?;
    let mut original = std::collections::BTreeMap::new();
    let (mut glyphs, mut cost) = (Vec::new(), 0);
    for &run in runs {
        if let Input::Int(count) = run {
            cost += usize::try_from(count).ok()?;
            if cost > room {
                break;
            }
            continue;
        }
        let (&[upper, line, x, y, ascent, descent], letters) = list(run)?.split_first_chunk::<6>()?;
        cost += letters.len() / 4;
        if cost > room {
            break;
        }
        let (upper, line): (usize, i64) = (integer(upper)?, integer(line)?);
        let [x, y, ascent, descent] = [number(x)?, number(y)?, number(ascent)?, number(descent)?];
        let letters = letters.chunks_exact(4).map(|letter| Some((usize::try_from(integer::<i64>(letter[0])?).ok(), number(letter[1])?, number(letter[2])?, number(letter[3])?)));
        let letters = letters.collect::<Option<Vec<_>>>()?;
        let mut ends: Vec<_> = letters.iter().filter_map(|letter| letter.0).chain([upper]).collect();
        ends.sort_unstable();
        ends.dedup();
        if line < 0 {
            original.extend(ends.windows(2).map(|pair| (pair[0], pair[1])));
            continue;
        }
        for (start, left, rise, advance) in letters {
            let Some(start) = start else { continue };
            let Some(&end) = original.get(&start).or_else(|| ends.get(ends.partition_point(|&end| end <= start))) else { continue };
            if hidden.iter().any(|range| range.start < end && range.end > start) {
                continue;
            }
            let frame = Frame { x: x + left.min(left + advance), y: y - rise - ascent, width: advance.abs(), height: ascent + descent };
            glyphs.push(Glyph { units: start..end, frame, line });
        }
    }
    Some((glyphs, cost))
}

fn shown_pieces(text: &str, covered: &[Range<u32>]) -> Vec<Piece> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let piece = |range: Range<usize>| Piece { start: range.start, string: String::from_utf16_lossy(&units[range.clone()]), length: range.len(), glyphs: Vec::new() };
    let mut pieces = Vec::new();
    let mut from = 0;
    for hidden in covered {
        let start = (hidden.start as usize).min(units.len());
        if start > from {
            pieces.push(piece(from..start));
        }
        from = from.max((hidden.end as usize).min(units.len()));
    }
    if units.len() > from {
        pieces.push(piece(from..units.len()));
    }
    pieces
}

fn read_row(row: &Session<'_>, layout: &PageLayout, has_trees: bool, open: &[Vec<u32>]) -> Option<Row> {
    if has_trees && !is_readable(row) {
        return None;
    }
    let walk = leaves(row, layout, 1, has_trees, &[])?;
    let mut read = Row { key: key(row, 1)?, texts: Vec::new(), limited: Vec::new(), cost: 0, is_whole: false };
    let mut omitted = walk.omitted;
    for leaf in walk.leaves {
        let Some(text) = layout.searched_text(row, leaf.instance).ok()? else {
            omitted |= UNSUPPORTED;
            continue;
        };
        let length = text.text.encode_utf16().count();
        if read.cost + length > MOST_GLYPHS {
            omitted |= LIMIT;
            break;
        }
        read.cost += length;
        let path = steps(row, 1, leaf.instance)?;
        let mut hidden = text.replaced;
        if !open.contains(&path) {
            hidden.extend(text.covered);
            hidden.sort_by_key(|range| range.start);
        }
        let found = RowText { pieces: shown_pieces(&text.text, &hidden), path };
        if text.limited { read.limited.push(found) } else { read.texts.push(found) }
    }
    read.is_whole = omitted == 0;
    Some(read)
}

fn is_chosen(layout: &PageLayout, element: u32) -> bool {
    let tree = &layout.layout.tree;
    tree.n(element).kind.transparent()
        || tree.host(element).is_none_or(|parent| tree.n(parent).kind != Kind::Fits || tree.chosen(parent) == element)
}

fn property<'a>(session: &Session<'a>, instance: u32, key: u16) -> Option<loom_runtime::model::Value> {
    let item = session.instances().get(instance as usize)?;
    let found = item.properties.slice(session.properties())?.iter().rev().find(|p| p.key == key && p.action.is_none());
    found.map(|p| p.value).filter(|value| *value != loom_runtime::model::Value::Null)
}

const SECRET: u16 = 244;
const ID: u16 = 48;

pub(super) fn is_secret(session: &Session<'_>, instance: u32) -> bool {
    property(session, instance, SECRET).is_some()
}

struct Walk {
    leaves: Vec<Leaf>,
    omitted: u8,
}

fn leaves(session: &Session<'_>, layout: &PageLayout, first: u32, whole: bool, hidden: &[&str]) -> Option<Walk> {
    let tree = &layout.layout.tree;
    let mut walk = Walk { leaves: Vec::new(), omitted: 0 };
    let mut states: Vec<(bool, bool)> = Vec::new();
    for (at, item) in session.instances().iter().enumerate().skip(first as usize) {
        let parent = item.parent.and_then(|parent| parent.checked_sub(first));
        let (is_shown, is_covered) = match parent {
            Some(parent) => *states.get(parent as usize)?,
            None if states.is_empty() => (true, false),
            None => break,
        };
        let element = layout.element(at)?;
        let is_shown = is_shown
            && is_chosen(layout, element)
            && tree.is_live(element)
            && !tree.style(element).has(flag::HIDDEN)
            && layout.text_opacity(element) > 0.;
        let name = property(session, at as u32, ID).and_then(|id| session.values().text(id).ok());
        let is_covered = is_covered || !hidden.is_empty() && name.is_some_and(|name| hidden.contains(&name.as_ref()));
        states.push((is_shown, is_covered));
        if !is_shown {
            continue;
        }
        if tree.is_lazy(element) && tree.children(element).len() < tree.rows(element).count() {
            walk.omitted |= UNREALIZED;
        }
        if item.kind != Kind::Text as u8 || is_secret(session, at as u32) {
            continue;
        }
        if walk.leaves.len() == MOST_TEXTS {
            walk.omitted |= UNREALIZED;
            break;
        }
        match layout.text_document_clip(element, whole) {
            (0, ..) => continue,
            (2, _, clip) if !is_covered => {
                walk.leaves.push(Leaf { instance: at as u32, identity: item.identity, spot: None, is_whole: whole, clip });
            }
            _ => walk.omitted |= UNSUPPORTED,
        }
    }
    Some(walk)
}

fn steps(session: &Session<'_>, row: u32, mut at: u32) -> Option<Vec<u32>> {
    let items = session.instances();
    let mut path = Vec::new();
    while at != row {
        let item = items.get(at as usize)?;
        let parent = item.parent?;
        path.push(item.row_index.unwrap_or_else(|| {
            items[parent as usize + 1..at as usize].iter().filter(|other| other.parent == Some(parent)).count() as u32
        }));
        at = parent;
    }
    path.reverse();
    Some(path)
}

fn key(session: &Session<'_>, row: u32) -> Option<Vec<u8>> {
    let mut key = Writer(Vec::new());
    key.value(session.values(), session.instances().get(row as usize)?.row_key?, 0)?;
    Some(key.0)
}

fn mounted_row(session: &Session<'_>, list: u32, mut at: u32) -> Option<u32> {
    loop {
        let parent = session.instances().get(at as usize)?.parent?;
        if parent == list {
            return Some(at);
        }
        at = parent;
    }
}

fn name_rows(snapshot: &Snapshot<'_, '_>, searches: &[Search], leaves: &mut [Leaf]) -> Option<()> {
    let session = snapshot.session;
    for search in searches {
        let Some((list, identity, _)) = queries::search_list(snapshot, search.node) else { continue };
        for leaf in leaves.iter_mut().filter(|leaf| leaf.spot.is_none()) {
            if let Some(row) = mounted_row(session, list, leaf.instance) {
                leaf.spot = Some(Spot { list: identity, key: key(session, row)?, path: steps(session, row, leaf.instance)? });
            }
        }
    }
    Some(())
}

fn built_row(snapshot: &Snapshot<'_, '_>, node: u32, wanted: &[u8]) -> Option<u32> {
    let (list, ..) = queries::search_list(snapshot, node)?;
    let session = snapshot.session;
    let rows = session.instances().iter().enumerate().filter(|(_, item)| item.parent == Some(list));
    rows.filter(|&(at, _)| key(session, at as u32).is_some_and(|key| key == wanted)).find_map(|(_, item)| item.row_index)
}

fn values(session: &Session<'_>, scope: &Scope) -> Option<Vec<u8>> {
    let mut values = Writer(Vec::new());
    for (slot, _) in &scope.inputs {
        values.value(session.values(), *session.state().get(slot.0 as usize)?, 0)?;
    }
    Some(values.0)
}

fn scope(snapshot: &Snapshot<'_, '_>, node: u32) -> Option<(Scope, u64)> {
    let (at, list, width) = queries::search_list(snapshot, node)?;
    if !snapshot.layout.finds_rows(snapshot.layout.element(at as usize)?) {
        return None;
    }
    let session = snapshot.session;
    let (environment, _, slots) = session.search_inputs(list).ok()?;
    let inputs = slots.into_iter().map(|slot| Some((slot, session.slot_revision(slot)?))).collect::<Option<_>>()?;
    let order = session.display_order(list).map(<[u32]>::to_vec);
    Some((Scope { list, count: session.lazy_rows(list)?.0, width, order, inputs }, environment))
}

fn is_readable(session: &Session<'_>) -> bool {
    const PAGER: u16 = 192;
    const UNREAD: [u16; 6] = [72, 131, 173, 201, 237, SECRET];
    let items = session.instances();
    items.iter().enumerate().skip(1).all(|(at, item)| {
        let at = at as u32;
        let is_on = |key| property(session, at, key).is_some_and(|value| session.values().truth(value).unwrap_or(true));
        let has = |key| property(session, at, key).and_then(|side| session.values().double(side)).unwrap_or(f64::NAN);
        crate::find_text::supports(item.kind, is_on(PAGER), has(10), has(11))
            && !UNREAD.into_iter().any(is_on)
    })
}

fn sized(w: &mut Writer, write: impl FnOnce(&mut Writer) -> Option<()>) -> Option<()> {
    let start = w.0.len();
    w.u32(0)?;
    write(w)?;
    let length = u32::try_from(w.0.len() - start - 4).ok()?;
    w.0[start..start + 4].copy_from_slice(&length.to_le_bytes());
    Some(())
}

fn write_leaf(w: &mut Writer, layout: &PageLayout, element: u32, write: impl FnOnce(&mut Writer) -> Option<()>) -> Option<()> {
    let frame = layout.text_frame_in_page(element);
    w.floats(&[frame.width, frame.height])?;
    sized(w, write)
}

fn rectangles(w: &mut Writer, rects: &[Frame]) -> Option<()> {
    w.count(rects.len())?;
    rects.iter().try_for_each(|rect| w.floats(&[rect.x, rect.y, rect.width, rect.height]))
}

impl Find {
    fn begin(&mut self, walk: Walk, revisions: [u64; 2]) {
        self.generation = self.generation.wrapping_add(1);
        self.texts = Texts { leaves: walk.leaves, segments: Vec::new(), omitted: walk.omitted, revisions };
    }

    fn segment(&self, generation: Input<'_>, place: &[Input<'_>]) -> Option<(usize, Range<usize>)> {
        let &[index, start, length] = place else { return None };
        let (index, start, length): (usize, usize, usize) = (integer(index)?, integer(start)?, integer(length)?);
        let segment = self.texts.segments.get(index).filter(|_| integer(generation) == Some(self.generation))?;
        let end = start.checked_add(length).filter(|&end| length > 0 && end <= segment.piece.length)?;
        Some((index, start..end))
    }

    fn rects(&self, index: usize, units: &Range<usize>) -> Vec<Frame> {
        let piece = &self.texts.segments[index].piece;
        rects(piece, &(piece.start + units.start..piece.start + units.end))
    }

    fn marks(&self, generation: Input<'_>, matches: &[Input<'_>], chosen: Input<'_>) -> Option<Vec<u8>> {
        let chosen = match chosen {
            Input::Null => None,
            chosen => Some(self.segment(generation, list(chosen)?)?),
        };
        let mut marks: Vec<(usize, [Vec<Frame>; 2])> = Vec::new();
        let mut places = HashMap::new();
        let mut is_known = chosen.is_none();
        for place in matches.chunks(3) {
            let found = self.segment(generation, place)?;
            let is_chosen = Some(&found) == chosen.as_ref();
            is_known |= is_chosen;
            let rects = self.rects(found.0, &found.1);
            if rects.is_empty() {
                continue;
            }
            let text = self.texts.segments[found.0].text;
            let at = *places.entry(text).or_insert_with(|| {
                marks.push((text, Default::default()));
                marks.len() - 1
            });
            marks[at].1[usize::from(is_chosen)].extend(rects);
        }
        if !is_known {
            return None;
        }
        let mut w = Writer(Vec::new());
        w.count(marks.len())?;
        for (text, sides) in marks {
            w.count(text)?;
            sides.iter().try_for_each(|rects| rectangles(&mut w, rects))?;
        }
        Some(w.0)
    }

    fn read(&mut self, limit: usize, answers: &[Input<'_>]) -> Option<Vec<u8>> {
        if answers.len() != self.texts.leaves.len() {
            return None;
        }
        let mut left = limit.min(MOST_GLYPHS);
        let mut readings = Vec::with_capacity(answers.len());
        for (leaf, &answer) in self.texts.leaves.iter().zip(answers) {
            let found = reading(answer, leaf.clip, left)?;
            left -= found.cost;
            readings.push(found);
        }
        self.shown_segments(readings)
    }

    fn shown_segments(&mut self, readings: Vec<Reading>) -> Option<Vec<u8>> {
        self.keep(readings);
        let mut w = Writer(Vec::new());
        w.u32(self.generation)?;
        w.byte(self.texts.omitted)?;
        w.count(self.texts.segments.len())?;
        for segment in &self.texts.segments {
            w.count(segment.piece.start)?;
            w.string(&segment.piece.string)?;
        }
        Some(w.0)
    }

    fn keep(&mut self, readings: Vec<Reading>) {
        self.texts.segments.clear();
        for (text, found) in readings.into_iter().enumerate() {
            self.texts.omitted |= found.omitted;
            self.texts.segments.extend(found.pieces.into_iter().map(|piece| Segment { text, piece }));
        }
        for search in &mut self.searches {
            search.resolve(&self.texts);
        }
    }

    fn matches(&self, generation: Input<'_>, query: &str) -> Option<Vec<u8>> {
        integer(generation).filter(|&generation: &u32| generation == self.generation)?;
        let mut w = Writer(Vec::new());
        for (index, segment) in self.texts.segments.iter().enumerate() {
            shown_text::matches(&segment.piece.string, query, |found| {
                let _ = w.count(index).and_then(|()| w.count(found.start)).and_then(|()| w.count(found.len()));
            });
        }
        Some(w.0)
    }

    /// The names of the matches of a search, in the order of the list.
    fn order(&mut self, id: Input<'_>) -> Option<Vec<u8>> {
        let search = self.search(id)?;
        let mut w = Writer(Vec::new());
        w.count(search.found.len())?;
        search.found.iter().try_for_each(|found| w.u32(found.id))?;
        Some(w.0)
    }

    fn step(&mut self, id: Input<'_>, from: Input<'_>, to: Input<'_>, forward: bool) -> Option<Vec<u8>> {
        let search = self.search(id)?;
        let to = search.position(to)?;
        let from = match from { Input::Null => None, from => search.position(from) };
        let mut w = Writer(Vec::new());
        if let Some(row) = search.passed(from, to, forward) {
            w.u32(row)?;
        }
        Some(w.0)
    }

    fn search(&mut self, id: Input<'_>) -> Option<&mut Search> {
        let id = integer(id)?;
        self.searches.iter_mut().find(|search| search.id == id)
    }

    fn shown(&mut self, id: Input<'_>, index: Input<'_>, generation: Input<'_>) -> Option<Vec<u8>> {
        integer(generation).filter(|&generation: &u32| generation == self.generation)?;
        let search = self.searches.iter().find(|search| integer(id) == Some(search.id))?;
        let found = &search.found[search.position(index)?];
        let mut w = Writer(Vec::new());
        if let Some((index, units)) = self.drawn(found) {
            w.count(index)?;
            w.count(units.start)?;
            w.count(units.len())?;
        }
        Some(w.0)
    }

    fn drawn(&self, found: &Found) -> Option<(usize, Range<usize>)> {
        self.texts.segments.iter().enumerate().find_map(|(index, Segment { text, piece })| {
            let start = found.units.start.checked_sub(piece.start).filter(|at| at + found.units.len() <= piece.length)?;
            let is_same = self.texts.leaves[*text].spot.as_ref() == Some(&found.spot)
                && piece.string.encode_utf16().skip(start).take(found.units.len()).eq(found.string.encode_utf16());
            is_same.then(|| (index, start..start + found.units.len()))
        })
    }

    fn place(&mut self, id: Input<'_>, place: Input<'_>) -> Option<Vec<u8>> {
        let search = self.search(id)?;
        if let Input::Int(_) = place {
            return search.found[search.position(place)?].place();
        }
        let mut wanted = Writer(Vec::new());
        library::input(&mut wanted, place)?;
        let id = search.found.iter().find(|found| found.place().as_ref() == Some(&wanted.0))?.id;
        Some(id.to_le_bytes().to_vec())
    }
}

impl Found {
    fn place(&self) -> Option<Vec<u8>> {
        let mut w = Writer(Vec::new());
        w.byte(6)?;
        w.count(6)?;
        library::input(&mut w, Input::Int(self.spot.list.0 as i64))?;
        w.put(&self.spot.key)?;
        w.byte(6)?;
        w.count(self.spot.path.len())?;
        self.spot.path.iter().try_for_each(|&step| library::input(&mut w, Input::Int(step.into())))?;
        library::input(&mut w, Input::Int(self.units.start as i64))?;
        library::input(&mut w, Input::Int(self.units.end as i64))?;
        library::input(&mut w, Input::Text(&self.string))?;
        Some(w.0)
    }
}

impl Search {
    fn header(&self) -> Option<Writer> {
        let mut w = Writer(Vec::new());
        w.byte(self.status as u8)?;
        w.u32(self.processed)?;
        w.count(self.found.len())?;
        w.u32(self.read)?;
        Some(w)
    }

    /// Takes the next row of the list. False ends the search early.
    fn take(&mut self, row: Option<&Row>) -> bool {
        let index = self.processed;
        self.processed += 1;
        if self.glyphs == 0
            || self.found.len() >= MOST_MATCHES
            || row.is_some_and(|row| row.cost > self.glyphs)
        {
            (self.omitted, self.status) = (true, Status::Incomplete);
            return false;
        }
        match row {
            None => self.omitted = true,
            Some(row) => {
                self.omitted |= !row.is_whole;
                self.glyphs -= row.cost;
                self.look(index, row);
            }
        }
        self.settle();
        true
    }

    fn settle(&mut self) {
        if self.status == Status::Searching && self.processed == self.scope.count {
            self.status = if self.omitted { Status::Incomplete } else { Status::Complete };
        }
    }

    fn look(&mut self, row: u32, read: &Row) {
        for text in &read.texts {
            for piece in &text.pieces {
                self.matches_in(piece, |units, string| (units, string)).into_iter().for_each(|(units, string)| {
                    let at = self.found.len();
                    self.insert(at, row, &read.key, &text.path, units, string);
                });
            }
        }
        let holds = |text: &&RowText| text.pieces.iter().any(|piece| !self.matches_in(piece, |_, _| ()).is_empty());
        let paths: Vec<_> = read.limited.iter().filter(holds).map(|text| text.path.clone()).collect();
        if !paths.is_empty() {
            self.pending.push(Pending { row, key: read.key.clone(), paths });
        }
    }

    fn matches_in<T>(&self, piece: &Piece, each: impl Fn(Range<usize>, String) -> T) -> Vec<T> {
        let units: Vec<u16> = piece.string.encode_utf16().collect();
        let mut found = Vec::new();
        shown_text::matches(&piece.string, &self.query, |at| {
            found.push(each(piece.start + at.start..piece.start + at.end, String::from_utf16_lossy(&units[at])));
        });
        found
    }

    fn insert(&mut self, at: usize, row: u32, key: &[u8], path: &[u32], units: Range<usize>, string: String) {
        if self.found.len() >= MOST_MATCHES {
            self.omitted = true;
            return;
        }
        let spot = Spot { list: self.scope.list, key: key.to_vec(), path: path.to_vec() };
        self.found.insert(at, Found { id: self.next, row, spot, units, string });
        self.next += 1;
    }

    /// Counts the matches of the pending rows that are built now, by the letters that are shown.
    fn resolve(&mut self, texts: &Texts) {
        let pending = std::mem::take(&mut self.pending);
        let list = self.scope.list;
        for wanted in pending {
            let is_of_row = |spot: &Spot| spot.list == list && spot.key == wanted.key;
            if !texts.leaves.iter().any(|leaf| leaf.spot.as_ref().is_some_and(is_of_row)) {
                self.pending.push(wanted);
                continue;
            }
            for Segment { text, piece } in &texts.segments {
                let Some(spot) = texts.leaves[*text].spot.as_ref().filter(|spot| is_of_row(spot) && wanted.paths.contains(&spot.path)) else { continue };
                for (units, string) in self.matches_in(piece, |units, string| (units, string)) {
                    let place = (wanted.row, &spot.path, units.start);
                    let at = self.found.partition_point(|found| (found.row, &found.spot.path, found.units.start) < place);
                    self.insert(at, wanted.row, &wanted.key, &spot.path, units, string);
                }
            }
        }
    }

    fn position(&self, id: Input<'_>) -> Option<usize> {
        let id: u32 = integer(id)?;
        self.found.iter().position(|found| found.id == id)
    }

    /// The pending row that a step from one match to another would pass over.
    fn passed(&self, from: Option<usize>, to: usize, forward: bool) -> Option<u32> {
        let row = |at: usize| self.found[at].row;
        let (from, to) = (from.map(row), row(to));
        let rows = self.pending.iter().map(|pending| pending.row);
        let is_between = |at: u32| match (from, forward) {
            (None, true) => at < to,
            (None, false) => at > to,
            (Some(from), true) => if from < to { from < at && at < to } else { at > from || at < to },
            (Some(from), false) => if from > to { to < at && at < from } else { at < from || at > to },
        };
        if forward {
            rows.filter(|&at| is_between(at)).min_by_key(|&at| at.wrapping_sub(from.map_or(0, |from| from + 1)))
        } else {
            let before = from.map_or(u32::MAX, |from| from.wrapping_sub(1));
            rows.filter(|&at| is_between(at)).min_by_key(|&at| before.wrapping_sub(at))
        }
    }
}

impl LivePage {
    pub(super) fn find(&mut self, name: &str, args: &[Input<'_>]) -> Option<Option<Vec<u8>>> {
        Some(match (name, args) {
            ("findTexts", &[Input::List(hidden), Input::Bool(has_trees)]) => self.find_texts(hidden, has_trees),
            ("findGlyphs", &[Input::Null, limit, Input::List(answers)]) => self.find_glyphs(integer(limit).unwrap_or(0), answers),
            ("findOrder", &[id]) => self.find.order(id),
            ("findStep", &[id, from, to, Input::Bool(forward)]) => self.find.step(id, from, to, forward),
            ("findMatches", &[generation, Input::Text(query)]) => self.find.matches(generation, query),
            ("findMarks", &[generation, Input::List(matches), chosen]) => self.find.marks(generation, matches, chosen),
            ("findOpen", &[node, Input::Text(query), basis, Input::Bool(has_trees), ref rest @ ..]) => {
                let open = match rest.get(1) { Some(&Input::List(open)) => open, _ => &[] };
                self.find_open(node, query, basis, has_trees, rest.first().copied(), open)
            }
            ("findRows", &[id, most]) => self.find_rows(id, most),
            ("findShown", &[id, index, generation]) => self.find.shown(id, index, generation),
            ("findPlace", &[id, place]) => self.find.place(id, place),
            ("findTarget", &[id, index]) => self.find_target(id, index),
            ("findPendingTarget", &[id, row]) => self.find_row_of(id, row),
            ("findReveal", &[generation, Input::List(place), scale]) => self.find_reveal(generation, place, scale),
            ("findEnd", &[id]) => self.find_end(id),
            ("findText", &[wanted, basis, Input::Bool(keeps)]) => self.find_text(wanted, basis, keeps),
            ("findNext", &[most]) => self.find_next(most),
            ("findSelect", &[index]) => self.find_select(index),
            _ => return None,
        })
    }

    fn find_texts(&mut self, hidden: &[Input<'_>], has_trees: bool) -> Option<Vec<u8>> {
        let hidden = hidden.iter().map(|&name| text(name)).collect::<Option<Vec<_>>>()?;
        let snapshot = self.page.snapshot().ok()?;
        let session = snapshot.session;
        let mut walk = leaves(session, snapshot.layout, 0, has_trees, &hidden)?;
        let mut w = Writer(Vec::new());
        let asks = !has_trees || !self.metrics.holds_any_letters();
        for leaf in walk.leaves.iter().filter(|_| asks) {
            if has_trees {
                w.u64(leaf.identity.0)?;
                continue;
            }
            let element = snapshot.layout.element(leaf.instance as usize)?;
            w.u32(session.instances()[leaf.instance as usize].node.0)?;
            w.u32(crate::mac_display::name(session.instances(), leaf.instance as usize))?;
            w.byte(snapshot.layout.is_uncovered(element).into())?;
            write_leaf(&mut w, snapshot.layout, element, |w| {
                let mut look = Vec::new();
                super::host::element_into(&snapshot, leaf.instance, None, &mut look)?;
                w.put(&look)
            })?;
        }
        name_rows(&snapshot, &self.find.searches, &mut walk.leaves)?;
        self.find.begin(walk, [snapshot.revision, session.revision()]);
        Some(w.0)
    }

    fn find_glyphs(&mut self, limit: usize, answers: &[Input<'_>]) -> Option<Vec<u8>> {
        if !answers.is_empty() || !self.metrics.holds_any_letters() {
            return self.find.read(limit, answers);
        }
        let snapshot = self.page.snapshot().ok()?;
        let listed = self.find.texts.revisions;
        if [snapshot.revision, snapshot.session.revision()] != listed {
            self.find.begin(Walk { leaves: Vec::new(), omitted: 0 }, listed);
            return None;
        }
        let mut left = limit.min(MOST_GLYPHS);
        let mut readings = Vec::with_capacity(self.find.texts.leaves.len());
        for leaf in &self.find.texts.leaves {
            let is_open = snapshot.layout.is_uncovered(snapshot.layout.element(leaf.instance as usize)?);
            let found = self.metrics.holds_letters(leaf.instance, snapshot.session).then(|| finder::read_letters(&snapshot, &mut self.metrics, leaf, is_open, left));
            let found = found.flatten().unwrap_or(Reading { pieces: Vec::new(), cost: 0, omitted: UNSUPPORTED, is_open });
            left -= found.cost;
            readings.push(found);
        }
        self.find.shown_segments(readings)
    }

    fn find_open(&mut self, node: Input<'_>, query: &str, basis: Input<'_>, has_trees: bool, kept: Option<Input<'_>>, open: &[Input<'_>]) -> Option<Vec<u8>> {
        let node = integer(node)?;
        let snapshot = self.page.snapshot().ok()?;
        let kept = match kept {
            None | Some(Input::Null) => None,
            Some(wanted) => {
                let mut w = Writer(Vec::new());
                library::input(&mut w, wanted)?;
                built_row(&snapshot, node, &w.0)
            }
        };
        let basis = match basis {
            Input::Null => None,
            basis => {
                let mut w = Writer(Vec::new());
                library::input(&mut w, basis)?;
                Some(w.0)
            }
        };
        let open = open.iter().filter_map(|&name| {
            let session = snapshot.session;
            let name: u64 = integer(name)?;
            let at = session.instances().iter().position(|item| item.identity.0 == name)? as u32;
            let (list, identity, _) = queries::search_list(&snapshot, node)?;
            let row = mounted_row(session, list, at)?;
            Some(Spot { list: identity, key: key(session, row)?, path: steps(session, row, at)? })
        });
        let open = open.collect();
        let (id, count) = self.open_search(node, query, basis, has_trees, kept, open)?;
        let mut w = Writer(Vec::new());
        w.u32(id)?;
        w.u32(count)?;
        Some(w.0)
    }

    fn open_search(&mut self, node: u32, query: &str, basis: Option<Vec<u8>>, has_trees: bool, kept: Option<u32>, open: Vec<Spot>) -> Option<(u32, u32)> {
        let snapshot = self.page.snapshot().ok()?;
        let (scope, environment) = scope(&snapshot, node)?;
        let values = values(snapshot.session, &scope)?;
        let basis = match basis {
            None => None,
            Some(basis) => {
                let mut w = Writer(basis);
                w.u64(scope.list.0)?;
                w.u64(environment)?;
                w.u32(scope.count)?;
                w.floats(&[scope.width])?;
                for &row in scope.order.iter().flatten() {
                    w.u32(row)?;
                }
                for (_, revision) in &scope.inputs {
                    w.u64(*revision)?;
                }
                Some(w.0)
            }
        };
        let count = scope.count;
        let status = if query.is_empty() { Status::Complete } else { Status::Searching };
        self.find.last = self.find.last.wrapping_add(1);
        let id = self.find.last;
        self.find.searches.push(Search {
            id,
            node,
            query: query.to_owned(),
            scope,
            values,
            basis,
            has_trees,
            status,
            processed: 0,
            glyphs: MOST_GLYPHS,
            omitted: false,
            found: Vec::new(),
            pending: Vec::new(),
            next: 0,
            open,
            read: 0,
            kept,
        });
        self.keep_found_rows();
        Some((id, count))
    }

    fn find_holds(&mut self, id: Input<'_>) -> Option<usize> {
        self.holds_search(integer(id)?)
    }

    fn holds_search(&mut self, id: u32) -> Option<usize> {
        let at = self.find.searches.iter().position(|search| search.id == id)?;
        let search = &mut self.find.searches[at];
        let snapshot = self.page.snapshot().ok()?;
        let (now, _) = scope(&snapshot, search.node)?;
        if now != search.scope {
            let is_same = (now.list, now.count, now.width) == (search.scope.list, search.scope.count, search.scope.width) && now.order == search.scope.order;
            if !is_same || values(snapshot.session, &now)? != search.values {
                return None;
            }
            search.scope = now;
        }
        Some(at)
    }

    fn find_rows(&mut self, id: Input<'_>, most: Input<'_>) -> Option<Vec<u8>> {
        let at = self.find_holds(id)?;
        self.search_rows(at, integer(most)?)?;
        Some(self.find.searches[at].header()?.0)
    }

    fn search_rows(&mut self, at: usize, most: u32) -> Option<()> {
        let search = &self.find.searches[at];
        if most == 0 || search.status != Status::Searching {
            return Some(());
        }
        let (list, count, width, has_trees) = (search.scope.list, search.scope.count, search.scope.width, search.has_trees);
        let end = search.processed.saturating_add(most.min(MOST_ROWS)).min(count);
        let (range, basis) = (search.processed..end, search.basis.clone());
        if let Some(basis) = &basis {
            self.find.kept.begin(basis);
        }
        let asker = self.metrics.hosted.as_ref()?.asker;
        let library = library::Library::hosted(asker, true).with_sound_of(&self.library);
        let library = std::sync::Arc::new(library);
        let mut measures = super::Hosted { library: Some(self.library.clone()), ..super::Hosted::new(asker, true) };
        let started = Instant::now();
        for (done, index) in range.enumerate() {
            if done > 0 && started.elapsed() >= BATCH {
                break;
            }
            let Find { searches, kept, .. } = &mut self.find;
            if let Some(row) = basis.as_ref().and_then(|_| kept.row(index, searches[at].glyphs)) {
                if !searches[at].take(Some(row)) {
                    break;
                }
                continue;
            }
            library.begin_row();
            let open = &self.find.searches[at].open;
            let read = self.page.with_session(|session| {
                session.project_search_row(list, index, Some(library.environment()), MOST_NODES, |row| {
                    let mut layout = PageLayout::default();
                    let mut host = queries::RowMeasure(&mut measures);
                    let size = layout.measure_root(row, &mut host, Size { width, height: f64::INFINITY })?;
                    if !size.width.is_finite() || !(size.height > 0. && size.height <= 32768.) {
                        return Ok(None);
                    }
                    layout.layout(row, &mut host, Size { width, height: size.height })?;
                    let key = key(row, 1);
                    let open: Vec<_> = open.iter().filter(|spot| spot.list == list && Some(&spot.key) == key.as_ref()).map(|spot| spot.path.clone()).collect();
                    Ok(read_row(row, &layout, has_trees, &open))
                })
            });
            let (was_asked, was_refused) = library.row_asked();
            let row = read.ok().flatten().filter(|_| !was_refused);
            #[cfg(test)]
            if row.is_some() {
                self.find.read.push(index);
            }
            let Find { searches, kept, .. } = &mut self.find;
            searches[at].read += u32::from(row.is_some());
            let is_open = |row: &Row| searches[at].open.iter().any(|spot| spot.list == list && spot.key == row.key);
            if let Some(row) = row.as_ref().filter(|row| basis.is_some() && !was_asked && !is_open(row)) {
                kept.keep(index, row);
            }
            if !searches[at].take(row.as_ref()) {
                break;
            }
        }
        self.find.searches[at].settle();
        Some(())
    }

    fn find_row_of(&mut self, id: Input<'_>, row: Input<'_>) -> Option<Vec<u8>> {
        let at = self.find_holds(id)?;
        let row: u32 = integer(row)?;
        let mut w = Writer(Vec::new());
        queries::write_row_target(&self.page.snapshot().ok()?, self.find.searches[at].node, row, &mut w)?;
        Some(w.0)
    }

    fn find_target(&mut self, id: Input<'_>, index: Input<'_>) -> Option<Vec<u8>> {
        let at = self.find_holds(id)?;
        let search = &self.find.searches[at];
        let row = search.found.get(search.position(index)?)?.row;
        let mut w = Writer(Vec::new());
        queries::write_row_target(&self.page.snapshot().ok()?, search.node, row, &mut w)?;
        Some(w.0)
    }

    fn find_reveal(&mut self, generation: Input<'_>, place: &[Input<'_>], scale: Input<'_>) -> Option<Vec<u8>> {
        let (index, units) = self.find.segment(generation, place)?;
        let mut w = Writer(Vec::new());
        w.count(self.find.texts.segments[index].text)?;
        for (scroll, across, target) in self.reveal_targets(index, &units, number(scale)?)? {
            w.u32(scroll)?;
            w.byte(across.into())?;
            w.floats(&[target])?;
        }
        Some(w.0)
    }

    fn reveal_targets(&mut self, index: usize, units: &Range<usize>, scale: f64) -> Option<Vec<(u32, bool, f64)>> {
        let text = self.find.texts.segments[index].text;
        let leaf = &self.find.texts.leaves[text];
        let snapshot = self.page.snapshot().ok()?;
        let at = snapshot.layout.mounted_instance(leaf.identity)? as usize;
        let origin = snapshot.layout.found_origin(snapshot.layout.element(at)?, leaf.is_whole);
        let rects = self.find.rects(index, units);
        let first = *rects.first()?;
        let span = rects.iter().fold(first, |sum, rect| {
            let (x, y) = (sum.x.min(rect.x), sum.y.min(rect.y));
            let (right, bottom) = ((sum.x + sum.width).max(rect.x + rect.width), (sum.y + sum.height).max(rect.y + rect.height));
            Frame { x, y, width: right - x, height: bottom - y }
        });
        let placed = |rect: Frame| Frame { x: rect.x + origin[0], y: rect.y + origin[1], ..rect };
        snapshot.layout.reveal_text(at, placed(first), placed(span), scale)
    }

    fn keep_found_rows(&mut self) {
        let rows = self.find.searches.iter().filter_map(|search| Some((search.scope.list, search.kept?)));
        self.page.keep_for_search(rows.collect());
    }

    fn find_end(&mut self, id: Input<'_>) -> Option<Vec<u8>> {
        match id {
            Input::Null => self.find.kept = Kept::default(),
            id => {
                let id: u32 = integer(id)?;
                self.find.searches.retain(|search| search.id != id);
                self.keep_found_rows();
            }
        }
        Some(Vec::new())
    }
}

#[path = "finder.rs"]
mod finder;
pub(super) use finder::Finder;

#[cfg(test)]
#[path = "find_tests.rs"]
pub(super) mod tests;
