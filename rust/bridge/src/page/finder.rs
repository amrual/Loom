use super::*;
use crate::page::{Output, Scroll, host, input::packet, perform};
use loom_runtime::display::{FoundMark, Rgba};
use std::borrow::Cow;

pub(in crate::page) struct Finder {
    query: String,
    basis: Vec<u8>,
    search: Option<u32>,
    place: Option<Vec<u8>>,
    chosen: Option<u32>,
    reveals: bool,
    failed: bool,
    marks: Vec<FoundMark>,
    answers: HashMap<InstanceId, Seen>,
}

pub(super) struct Seen {
    pub(super) request: Vec<u8>,
    pub(super) answer: Option<Vec<u8>>,
    pub(super) clip: Frame,
    pub(super) room: usize,
    pub(super) reading: Option<Reading>,
    pub(super) found: Vec<Vec<Hit>>,
}

pub(super) type Hit = (Range<usize>, Vec<Frame>);

impl Seen {
    pub(super) fn read(&mut self, clip: Frame, room: usize, query: &str, letters: impl FnOnce() -> Option<Reading>) -> Option<Reading> {
        let is_kept = self.clip == clip && self.reading.as_ref().is_some_and(|reading| self.room == room || reading.omitted & LIMIT == 0 && reading.cost <= room);
        if !is_kept {
            (self.clip, self.room) = (clip, room);
            self.reading = match &self.answer {
                Some(answer) => packet(answer, |answer| reading(answer, clip, room)),
                None => letters(),
            };
            let pieces = self.reading.iter().flat_map(|reading| &reading.pieces);
            self.found = pieces.map(|piece| hits(piece, query)).collect();
        }
        self.reading.clone()
    }
}

fn hits(piece: &Piece, query: &str) -> Vec<Hit> {
    let mut found = Vec::new();
    shown_text::matches(&piece.string, query, |units| {
        let frames = rects(piece, &(piece.start + units.start..piece.start + units.end));
        if !frames.is_empty() {
            found.push((units, frames));
        }
    });
    found
}

impl LivePage {
    pub(super) fn find_text(&mut self, query: Input<'_>, basis: Input<'_>, keeps: bool) -> Option<Vec<u8>> {
        let old = self.finder.take();
        if let Some(id) = old.as_ref().and_then(|old| old.search) {
            self.find.searches.retain(|search| search.id != id);
            self.keep_found_rows();
        }
        self.page.mark_found(&[]);
        let Input::Text(query) = query else {
            self.find.kept = Kept::default();
            return Some(Vec::new());
        };
        let mut w = Writer(Vec::new());
        library::input(&mut w, basis)?;
        self.finder = (!query.is_empty()).then(|| Finder {
            query: query.to_owned(),
            basis: w.0,
            search: None,
            place: old.filter(|_| keeps).and_then(|old| old.place),
            chosen: None,
            reveals: false,
            failed: false,
            marks: Vec::new(),
            answers: HashMap::new(),
        });
        Some(Vec::new())
    }

    pub(super) fn find_next(&mut self, most: Input<'_>) -> Option<Vec<u8>> {
        let most = integer(most)?;
        let previous = self.finder.as_ref()?.search;
        let held = self.held_search();
        let restarting = previous.is_some() && held.is_none();
        let most = if restarting { 0 } else { most };
        let at = held.or_else(|| self.begin_search());
        if let Some(at) = at {
            let searching = self.find.searches[at].status == Status::Searching;
            self.search_rows(at, most)?;
            let search = &self.find.searches[at];
            if searching && search.status == Status::Complete && !search.pending.is_empty() {
                self.read_shown()?;
            }
        }
        let finder = self.finder.as_ref()?;
        let mut w = Writer(Vec::new());
        let Some(search) = at.map(|at| &self.find.searches[at]).filter(|_| !finder.failed) else {
            w.byte(Status::Incomplete as u8)?;
            w.count(0)?;
            w.u32(u32::MAX)?;
            return Some(w.0);
        };
        w.byte(search.status as u8)?;
        w.count(search.found.len())?;
        let kept = finder.place.as_ref().and_then(|place| search.found.iter().position(|found| found.place().as_ref() == Some(place)));
        w.u32(kept.map_or(u32::MAX, |kept| kept as u32))?;
        Some(w.0)
    }

    pub(super) fn find_select(&mut self, index: Input<'_>) -> Option<Vec<u8>> {
        let index: usize = integer(index)?;
        let at = self.held_search()?;
        let search = &self.find.searches[at];
        let found = search.found.get(index).filter(|_| search.status == Status::Complete)?;
        let finder = self.finder.as_mut()?;
        (finder.place, finder.chosen, finder.reveals) = (found.place(), Some(found.id), true);
        Some(vec![1])
    }

    fn held_search(&mut self) -> Option<usize> {
        let id = self.finder.as_ref()?.search?;
        let at = self.holds_search(id)?;
        (self.open_spots(self.find.searches[at].node)? == self.find.searches[at].open).then_some(at)
    }

    fn open_spots(&self, node: u32) -> Option<Vec<Spot>> {
        let snapshot = self.page.snapshot().ok()?;
        let session = snapshot.session;
        let (list, identity, _) = queries::search_list(&snapshot, node)?;
        let mut open = Vec::new();
        for (at, item) in session.instances().iter().enumerate() {
            if item.kind == Kind::Text as u8
                && snapshot.layout.element(at).is_some_and(|element| snapshot.layout.is_uncovered(element))
                && let Some(row) = mounted_row(session, list, at as u32)
            {
                open.push(Spot { list: identity, key: key(session, row)?, path: steps(session, row, at as u32)? });
            }
        }
        Some(open)
    }

    fn begin_search(&mut self) -> Option<usize> {
        let finder = self.finder.as_mut()?;
        let (query, basis, old) = (finder.query.clone(), finder.basis.clone(), finder.search.take());
        (finder.chosen, finder.reveals, finder.failed) = (None, false, false);
        self.find.searches.retain(|search| Some(search.id) != old);
        let snapshot = self.page.snapshot().ok()?;
        let session = snapshot.session;
        let (node, list) = session.instances().iter().find_map(|item| {
            session.lazy_rows(item.identity)?;
            Some((item.node.0, queries::search_list(&snapshot, item.node.0)?.0))
        })?;
        let kept = self.selection.as_ref().and_then(|selection| {
            let row = mounted_row(session, list, snapshot.layout.mounted_instance(selection.identity)?)?;
            session.instances().get(row as usize)?.row_index
        });
        let open = self.open_spots(node)?;
        let (id, _) = self.open_search(node, &query, Some(basis), false, kept, open)?;
        self.finder.as_mut()?.search = Some(id);
        self.find.searches.iter().position(|search| search.id == id)
    }

    pub(in crate::page) fn show_found(&mut self) {
        if self.finder.is_none() {
            return;
        }
        let marks = self.found_marks().unwrap_or_default();
        let Some(finder) = &mut self.finder else { return };
        let Ok(snapshot) = self.page.snapshot() else { return };
        let is_shown = marks.len() == finder.marks.len() && marks.iter().all(|mark| {
            let color = |frame: &Frame| (*frame, mark.color);
            snapshot.layout.element(mark.instance as usize).is_some_and(|element| {
                let shown = snapshot.layout.found_marks(element);
                mark.frames.iter().map(color).all(|mark| shown.contains(&mark))
            })
        });
        if !is_shown {
            self.page.mark_found(&marks);
        }
        finder.marks = marks;
    }

    fn found_marks(&mut self) -> Option<Vec<FoundMark>> {
        let at = self.held_search()?;
        if self.find.searches[at].status != Status::Complete {
            return None;
        }
        if std::mem::take(&mut self.finder.as_mut()?.reveals) {
            let is_revealed = self.reveal_chosen(at).is_some();
            self.finder.as_mut()?.failed = !is_revealed;
            if !is_revealed {
                return None;
            }
        }
        self.read_shown()?;
        let finder = self.finder.as_ref()?;
        let search = &self.find.searches[at];
        let chosen = finder.chosen.and_then(|id| self.find.drawn(search.found.iter().find(|found| found.id == id)?));
        let [r, g, b, _] = self.page.snapshot().ok()?.layout.theme.token("accent");
        let (plain, strong): (Rgba, Rgba) = ([r, g, b, 0.18], [r, g, b, 0.4]);
        let mut marks: Vec<FoundMark> = Vec::new();
        let (mut first, mut text) = (0, None);
        for (index, segment) in self.find.texts.segments.iter().enumerate() {
            if text.replace(segment.text) != Some(segment.text) {
                first = index;
            }
            let leaf = &self.find.texts.leaves[segment.text];
            let kept = finder.answers.get(&leaf.identity).and_then(|seen| seen.found.get(index - first));
            let found = kept.map_or_else(|| Cow::Owned(hits(&segment.piece, &finder.query)), |found| Cow::Borrowed(&found[..]));
            for (units, frames) in found.iter() {
                let color = if chosen.as_ref().is_some_and(|chosen| (chosen.0, &chosen.1) == (index, units)) { strong } else { plain };
                match marks.iter_mut().rev().take(2).find(|mark| mark.instance == leaf.instance && mark.color == color) {
                    Some(mark) => mark.frames.extend_from_slice(frames),
                    None => marks.push(FoundMark { instance: leaf.instance, frames: frames.clone(), color }),
                }
            }
        }
        Some(marks)
    }

    fn reveal_chosen(&mut self, at: usize) -> Option<()> {
        let id = self.finder.as_ref()?.chosen?;
        let find = |live: &Self| live.find.searches[at].found.iter().position(|found| found.id == id);
        let row = self.find.searches[at].found[find(self)?].row;
        let (scroll, target) = queries::row_target(&self.page.snapshot().ok()?, self.find.searches[at].node, row)?;
        self.scroll_found(vec![(scroll, false, target)])?;
        self.read_shown()?;
        let (index, units) = self.find.drawn(&self.find.searches[at].found[find(self)?])?;
        let targets = self.reveal_targets(index, &units, self.surface.grid.density())?;
        self.scroll_found(targets)
    }

    fn scroll_found(&mut self, targets: Vec<(u32, bool, f64)>) -> Option<()> {
        let snapshot = self.page.snapshot().ok()?;
        let named = targets.into_iter().map(|(scroll, across, target)| {
            Some((snapshot.session.instances().get(scroll as usize)?.identity, across, target))
        }).collect::<Option<Vec<_>>>()?;
        for (scroll, across, target) in named {
            let snapshot = self.page.snapshot().ok()?;
            let instance = snapshot.layout.mounted_instance(scroll)?;
            let element = snapshot.layout.element(instance as usize)?;
            let distance = if across { target } else { target - snapshot.layout.layout.tree.offset(element).y };
            if distance != 0. {
                perform(self, self.surface, &[], &[Scroll { instance, distance }], Output::Advance)?;
            }
        }
        Some(())
    }

    fn read_shown(&mut self) -> Option<()> {
        let snapshot = self.page.snapshot().ok()?;
        let (session, layout) = (snapshot.session, snapshot.layout);
        let mut walk = leaves(session, layout, 0, false, &[])?;
        name_rows(&snapshot, &self.find.searches, &mut walk.leaves)?;
        let draws_itself = self.metrics.hosted.as_ref()?.has_own_spots(false);
        let mut readings = Vec::with_capacity(walk.leaves.len());
        let finder = self.finder.as_mut()?;
        let (query, mut old) = (&finder.query, std::mem::take(&mut finder.answers));
        let mut answers = HashMap::new();
        let mut left = MOST_GLYPHS;
        for leaf in &walk.leaves {
            let element = layout.element(leaf.instance as usize)?;
            let is_open = layout.is_uncovered(element);
            let reading = if draws_itself {
                read_letters(&snapshot, &mut self.metrics, leaf, is_open, left)
            } else {
                let frame = layout.text_frame_in_page(element);
                let mut w = Writer(Vec::new());
                w.floats(&[frame.width, frame.height])?;
                w.byte(is_open.into())?;
                let mut look = Vec::new();
                host::element_into(&snapshot, leaf.instance, None, &mut look)?;
                w.put(&look)?;
                let mut request = w.0;
                let kept = old.remove(&leaf.identity).filter(|kept| kept.request == request);
                let kept = kept.or_else(|| {
                    let question = request.clone();
                    let answer = if self.metrics.holds_letters(leaf.instance, session) {
                        None
                    } else {
                        Some(self.metrics.hosted.as_ref()?.asker.ask_with(host::FOUND_TEXT, &mut request, |answer| Some(answer.to_vec()))?)
                    };
                    Some(Seen { request: question, answer, clip: leaf.clip, room: left, reading: None, found: Vec::new() })
                });
                kept.and_then(|mut kept| {
                    let reading = kept.read(leaf.clip, left, query, || read_letters(&snapshot, &mut self.metrics, leaf, is_open, left));
                    answers.insert(leaf.identity, kept);
                    reading
                })
            };
            let reading = reading.or_else(|| read_whole(&snapshot, leaf, is_open)).unwrap_or(Reading { pieces: Vec::new(), cost: 0, omitted: UNREALIZED, is_open });
            left -= reading.cost;
            readings.push(reading);
        }
        self.finder.as_mut()?.answers = answers;
        self.find.begin(walk, [snapshot.revision, session.revision()]);
        self.find.keep(readings);
        Some(())
    }
}

pub(super) fn read_letters(snapshot: &Snapshot<'_, '_>, metrics: &mut crate::page::Measurements, leaf: &Leaf, is_open: bool, room: usize) -> Option<Reading> {
    use loom_runtime::{controls::Point, layout::page::TextHost};
    let text = snapshot.layout.searched_text(snapshot.session, leaf.instance).ok()??;
    let spot = snapshot.layout.text_spot(snapshot.session, leaf.instance, Point::default()).ok()??;
    let [x, y] = if leaf.is_whole { [0.; 2] } else { [spot.inner.x, spot.inner.y] };
    let shown = metrics.shown_text(spot, snapshot.session)?;
    if shown.text != text.text {
        let omitted = if text.text.is_empty() { 0 } else { UNSUPPORTED };
        return Some(Reading { pieces: Vec::new(), cost: 0, omitted, is_open });
    }
    let mut hidden = text.replaced;
    if !is_open {
        hidden.extend(text.covered);
    }
    hidden.sort_unstable_by_key(|range| range.start);
    let (mut cost, mut omitted, mut hidden) = (0, 0, hidden.into_iter().peekable());
    let units: Vec<u16> = shown.text.encode_utf16().collect();
    let glyphs = shown.letters.into_iter().filter_map(|letter| {
        while hidden.next_if(|range| range.end as usize <= letter.units.start).is_some() {}
        let is_hidden = hidden.peek().is_some_and(|range| (range.start as usize) < letter.units.end);
        let frame = Frame { x: letter.frame.x - x, y: letter.frame.y - y, ..letter.frame };
        let glyph = Glyph { units: letter.units, frame, line: letter.line as i64 };
        (!is_hidden && is_drawn(&glyph, &units)).then_some(glyph)
    });
    let glyphs = glyphs.take_while(|_| {
        if cost == room { omitted = LIMIT } else { cost += 1 }
        omitted == 0
    });
    let glyphs = glyphs.filter_map(|glyph| cut(glyph, leaf.clip)).collect();
    Some(Reading { pieces: pieces(&units, glyphs), cost, omitted, is_open })
}

fn read_whole(snapshot: &Snapshot<'_, '_>, leaf: &Leaf, is_open: bool) -> Option<Reading> {
    let text = snapshot.layout.searched_text(snapshot.session, leaf.instance).ok()??;
    if !text.replaced.is_empty() || !is_open && !text.covered.is_empty() {
        return None;
    }
    let units: Vec<u16> = text.text.encode_utf16().collect();
    let frame = snapshot.layout.text_frame_in_page(snapshot.layout.element(leaf.instance as usize)?);
    let whole = cut(Glyph { units: 0..units.len(), frame: Frame { x: 0., y: 0., ..frame }, line: 0 }, leaf.clip)?;
    Some(Reading { pieces: pieces(&units, vec![whole]), cost: 0, omitted: 0, is_open })
}
