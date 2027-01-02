use super::{Error, TableRange, desktop_field, resources};
use loom_render::{runtime::Size, text::TextPress};
use loom_render::text::line_fit::{self, Cluster as MeasuredCluster, advance, held, next};
use resources::{Face, Paragraphs, Row, Span};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    mem::size_of_val,
    rc::Rc,
    sync::Arc,
};

const HARD: u8 = 1;
const WHITESPACE: u8 = 2;
const BLANK: u8 = 4;
const TAB: u8 = 8;
const ALLOWED: u8 = 16;
const ONE_UNIT: u8 = 32;

const MAX_CLUSTER_ENTRIES: usize = 512;
const MAX_CLUSTER_KEY_BYTES: usize = 16_384;
const MAX_CLUSTER_STORAGE: usize = 1 << 20;

#[derive(Default)]
struct IdentityHash(u64);

impl Hasher for IdentityHash {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0 = hash_bytes(bytes);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        state = (state ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut word = 0u64;
        for (i, &b) in rem.iter().enumerate() {
            word |= u64::from(b) << (i * 8);
        }
        state = (state ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    state ^= state >> 33;
    state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
    state ^ (state >> 33)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Cut {
    End,
    Middle,
    Start,
    Clip,
    Balance,
}

impl Cut {
    pub(super) fn named(name: &str) -> Self {
        match name {
            "middle" => Self::Middle,
            "head" | "start" => Self::Start,
            "clip" => Self::Clip,
            "balance" => Self::Balance,
            _ => Self::End,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Flow<'a> {
    Page(Option<&'a loom_bridge::Hosted>),
    Private,
    ProtectedPage,
    ProtectedDrawn,
    Drawn,
    Contained,
    Shaped,
    Measured,
}

#[derive(Clone, Copy)]
struct Cluster {
    advance: f64,
    end: u32,
    flags: u8,
}

impl Cluster {
    fn one_unit(self) -> bool {
        self.flags & ONE_UNIT != 0
    }
}

impl MeasuredCluster for Cluster {
    fn position(self, index: usize) -> isize { index as isize }
    fn width(self) -> f64 { self.advance }

    #[inline(always)]
    fn hard(self) -> bool {
        self.flags & HARD != 0
    }

    #[inline(always)]
    fn whitespace(self) -> bool {
        self.flags & WHITESPACE != 0
    }

    #[inline(always)]
    fn blank(self) -> bool {
        self.flags & BLANK != 0
    }

    #[inline(always)]
    fn tab(self) -> bool {
        self.flags & TAB != 0
    }

    #[inline(always)]
    fn allowed(self) -> bool {
        self.flags & ALLOWED != 0
    }
}

struct CachedClusters {
    key_start: u32,
    key_len: u32,
    next: u32,
    clusters: Arc<[Cluster]>,
}

#[derive(Default)]
struct ClusterCache {
    storage: usize,
    generation: u64,
    heads: HashMap<u64, u32, BuildHasherDefault<IdentityHash>>,
    items: Vec<CachedClusters>,
    key_bytes: Vec<u8>,
    scratch: Vec<u8>,
}

impl ClusterCache {
    fn sync(&mut self, generation: u64) {
        if self.generation != generation {
            self.clear();
            self.generation = generation;
        }
    }

    fn clear(&mut self) {
        self.storage = 0;
        self.heads.clear();
        self.items.clear();
        self.key_bytes.clear();
    }

    fn encode(&mut self, text: &str, spans: &[Span<'_>]) -> Option<u64> {
        let est = 8 + text.len() + spans.len() * 32;
        if est > MAX_CLUSTER_KEY_BYTES {
            return None;
        }
        self.scratch.clear();
        self.scratch.extend_from_slice(&(text.len() as u32).to_le_bytes());
        self.scratch.extend_from_slice(text.as_bytes());
        self.scratch.extend_from_slice(&(spans.len() as u32).to_le_bytes());
        for span in spans {
            let family = span.face.family.as_bytes();
            if self.scratch.len() + 36 + family.len() > MAX_CLUSTER_KEY_BYTES {
                return None;
            }
            self.scratch.extend_from_slice(&span.bytes.start.to_le_bytes());
            self.scratch.extend_from_slice(&span.bytes.count.to_le_bytes());
            self.scratch.extend_from_slice(&(family.len() as u32).to_le_bytes());
            self.scratch.extend_from_slice(family);
            self.scratch.extend_from_slice(&span.face.size.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&span.face.weight.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&(span.face.flags & !6).to_le_bytes());
            self.scratch.extend_from_slice(&span.gap.to_bits().to_le_bytes());
            self.scratch.extend_from_slice(&span.kern.to_bits().to_le_bytes());
            let (has_att, att) = match span.attachment {
                Some(w) => (1u8, w.to_bits()),
                None => (0u8, 0u32),
            };
            self.scratch.push(has_att);
            self.scratch.extend_from_slice(&att.to_le_bytes());
        }
        Some(hash_bytes(&self.scratch))
    }

    fn lookup(&self, hash: u64) -> Option<Arc<[Cluster]>> {
        let mut index = *self.heads.get(&hash)?;
        let needle = self.scratch.as_slice();
        while index != u32::MAX {
            let item = &self.items[index as usize];
            let start = item.key_start as usize;
            let end = start + item.key_len as usize;
            if &self.key_bytes[start..end] == needle {
                return Some(item.clusters.clone());
            }
            index = item.next;
        }
        None
    }

    fn insert(&mut self, hash: u64, clusters: Arc<[Cluster]>) {
        let bytes = self.scratch.len() + size_of_val(clusters.as_ref());
        if bytes > MAX_CLUSTER_STORAGE {
            return;
        }
        if self.items.len() >= MAX_CLUSTER_ENTRIES || self.storage + bytes > MAX_CLUSTER_STORAGE {
            self.clear();
        }
        self.storage += bytes;
        let key_start = self.key_bytes.len() as u32;
        let key_len = self.scratch.len() as u32;
        self.key_bytes.extend_from_slice(&self.scratch);
        let index = self.items.len() as u32;
        let next = self.heads.insert(hash, index).unwrap_or(u32::MAX);
        self.items.push(CachedClusters {
            key_start,
            key_len,
            next,
            clusters,
        });
    }
}

thread_local! {
    static CLUSTERS: RefCell<ClusterCache> = RefCell::new(ClusterCache::default());
}

#[cfg(all(test, feature = "capture"))]
fn cluster_keys_hold(part: &str) -> bool {
    CLUSTERS.with_borrow(|table| [&table.key_bytes, &table.scratch].into_iter().any(|bytes| bytes.windows(part.len()).any(|found| found == part.as_bytes())))
}

fn range(start: u32, end: u32) -> TableRange {
    TableRange {
        start,
        count: end - start,
    }
}

fn clusters(cache: &mut Paragraphs, text: &str, spans: &[Span<'_>], private: bool) -> Result<Arc<[Cluster]>, Error> {
    let generation = crate::desktop::text::generation();
    let cached = if private { None } else { CLUSTERS.with_borrow_mut(|table| {
        table.sync(generation);
        let hash = table.encode(text, spans)?;
        Some((hash, table.lookup(hash)))
    }) };
    if let Some((_, Some(hit))) = cached {
        return Ok(hit);
    }
    let breaks = if private {
        let mut breaks = Vec::new();
        crate::desktop::text::line_breaks(text, 0, |_, units| breaks.push(units));
        Rc::from(breaks)
    } else {
        resources::line_breaks_rc(text)?
    };
    let mut result = Vec::new();
    let mut end_idx = 0usize;
    let mut utf16 = 0;
    let mut left = spans;
    let has_tabs = text.contains('\t');
    while let Some(first) = left.first() {
        let alike = |span: &&Span<'_>| {
            !has_tabs && span.attachment.is_none() && span.face.size == first.face.size && span.kern == first.kern
        };
        let count = left.iter().take_while(alike).count().max(1);
        let (group, rest) = left.split_at(count);
        left = rest;
        let bytes = range(first.bytes.start, group[count - 1].bytes.start + group[count - 1].bytes.count);
        let part = bytes.slice(text.as_bytes()).ok_or(Error::Index)?;
        let part = std::str::from_utf8(part).map_err(|_| Error::Index)?;
        if let Some(advance) = first.attachment {
            utf16 += part.encode_utf16().count() as u32;
            while breaks.get(end_idx).is_some_and(|&n| n < utf16) {
                end_idx += 1;
            }
            if !part.is_empty() {
                result.push(Cluster {
                    end: bytes.start + bytes.count,
                    advance: f64::from(advance) + f64::from(first.gap),
                    flags: if breaks.get(end_idx) == Some(&utf16) { ALLOWED } else { 0 },
                });
            }
            continue;
        }
        let shaped = if count == 1 {
            cache.clusters(part, first.face, first.kern, !private)?
        } else if private {
            if part.len() > 1 << 20 {
                return Err(Error::Limit);
            }
            crate::desktop::text::batch::joined(part, group, true)
        } else {
            cache.joined(part, group)?
        };
        result.reserve(shaped.len());
        let part_bytes = part.as_bytes();
        let mut offset = 0usize;
        let mut gap_idx = 0usize;
        for c in shaped.iter() {
            let start = offset;
            let mut flags = if c.length == 1
                && let Some(&b) = part_bytes.get(offset)
                && b < 0x80
            {
                offset += 1;
                match b {
                    b' ' => WHITESPACE | BLANK,
                    b'\t' => WHITESPACE | BLANK | TAB,
                    b'\n' | b'\r' | 0x0b | 0x0c => HARD | WHITESPACE | BLANK,
                    _ => 0,
                }
            } else {
                let mut units = 0;
                while units < c.length {
                    let ch = part[offset..].chars().next().ok_or(Error::Index)?;
                    units += ch.len_utf16() as u32;
                    offset += ch.len_utf8();
                }
                if units != c.length || start == offset {
                    return Err(Error::Index);
                }
                let piece = &part[start..offset];
                let whitespace = piece.chars().all(char::is_whitespace);
                let mut f = 0u8;
                if piece.chars().any(|ch| line_fit::hard_break(ch.into())) {
                    f |= HARD;
                }
                if whitespace {
                    f |= WHITESPACE;
                    if !piece.chars().any(|ch| line_fit::kept_space(ch.into())) {
                        f |= BLANK;
                    }
                }
                if piece == "\t" {
                    f |= TAB;
                }
                f
            };
            if c.length == 1 {
                flags |= ONE_UNIT;
            }
            let end = bytes.start + offset as u32;
            utf16 += c.length;
            while breaks.get(end_idx).is_some_and(|&n| n < utf16) {
                end_idx += 1;
            }
            let mut advance = if flags & TAB != 0 { 0. } else { f64::from(c.advance) };
            while let Some(span) = group.get(gap_idx) {
                if span.bytes.start + span.bytes.count <= end {
                    advance += f64::from(span.gap);
                    gap_idx += 1;
                } else {
                    break;
                }
            }
            if breaks.get(end_idx) == Some(&utf16) {
                flags |= ALLOWED;
            }
            result.push(Cluster {
                end,
                advance,
                flags,
            });
        }
        if offset != part.len() {
            return Err(Error::Resource);
        }
    }
    let out: Arc<[Cluster]> = Arc::from(result);
    if let Some((hash, None)) = cached {
        let now = crate::desktop::text::generation();
        if now == generation {
            CLUSTERS.with_borrow_mut(|table| {
                table.sync(now);
                table.insert(hash, out.clone());
            });
        }
    }
    Ok(out)
}

fn resolved(cs: &[Cluster], start: usize) -> Cow<'_, [Cluster]> {
    if !cs[start..].iter().any(|c| c.tab()) {
        return Cow::Borrowed(cs);
    }
    let mut line = cs.to_vec();
    let mut x = 0.;
    for cluster in &mut line[start..] {
        let end = advance(x, cluster);
        *cluster = Cluster { advance: end - x, flags: cluster.flags & !TAB, ..*cluster };
        x = end;
    }
    Cow::Owned(line)
}

fn wrapped(cs: &[Cluster], start: usize, width: f64, flow: Flow<'_>, rtl: bool) -> usize {
    let end = next(cs, start, width, rtl);
    let wide = cs.get(start).filter(|c| !c.hard() && !c.blank() && advance(0., *c) > width);
    let spaces = |kept: fn(&Cluster) -> bool| cs[start + 1..].iter().take_while(|c| kept(c)).count();
    match (wide, flow) {
        (Some(_), Flow::Contained) => {
            let end = end + spaces(|c| c.whitespace() && !c.tab() && !c.hard());
            end + usize::from(cs.get(end).is_some_and(|c| c.hard()))
        }
        (Some(c), Flow::Shaped | Flow::Measured) if c.one_unit() => end + spaces(|c| c.whitespace()),
        _ => end,
    }
}

fn fit_joined(
    cache: &mut Paragraphs,
    text: &str,
    spans: &[Span<'_>],
    face: Face<'_>,
    cs: &[Cluster],
    start: usize,
    mut end: usize,
    width: f64,
    flow: Flow<'_>,
    rtl: bool,
) -> Result<(usize, Option<f64>), Error> {
    let byte = |index: usize| if index == 0 { 0 } else { cs[index - 1].end };
    let turns_at_tab = || rtl && spans.len() > 1 && matches!(flow, Flow::Page(None)) && cs[start..end].iter().any(|c| c.tab());
    if end <= start || !width.is_finite() || !(splits_run(cs, start, spans) || splits_run(cs, end, spans) || turns_at_tab()) {
        return Ok((end, None));
    }
    while end > start {
        let bytes = range(byte(start), byte(end));
        let ink = if matches!(flow, Flow::Page(_) | Flow::ProtectedPage | Flow::Private)
            && let [span] = spans
            && span.gap == 0.
            && let Some(row) = text.get(byte(start) as usize..byte(end) as usize)
        {
            if row.contains('\t') {
                let run = Span { bytes: range(0, row.len() as u32), ..*span };
                held(&clusters(cache, row, &[run], matches!(flow, Flow::Private | Flow::ProtectedPage))?, rtl)
            } else {
                cache.clusters(row.trim_end(), span.face, span.kern, !matches!(flow, Flow::Private | Flow::ProtectedPage))?
                    .iter().map(|c| f64::from(c.advance)).sum()
            }
        } else if matches!(flow, Flow::Private) {
            return Err(Error::Index);
        } else {
            resources::ShapedText::shape(text, face, spans, &[Row { bytes, cut: None }], matches!(flow, Flow::ProtectedPage | Flow::ProtectedDrawn))?
                .measured_line(0, false)?.width
        };
        if ink <= width || end == start + 1
            || !matches!(flow, Flow::Drawn | Flow::ProtectedDrawn | Flow::Page(_) | Flow::ProtectedPage | Flow::Private) && cs[start + 1..end].iter().all(|c| c.whitespace())
        {
            return Ok((end, Some(ink)));
        }
        end = line_fit::retreat(cs, start, end);
    }
    Ok((end, None))
}

// Match Swift's ink correction only when a candidate boundary splits one shaped run.
fn splits_run(cs: &[Cluster], index: usize, spans: &[Span<'_>]) -> bool {
    if index == 0 || index >= cs.len() {
        return false;
    }
    let before = &cs[index - 1];
    let after = &cs[index];
    if before.allowed() || before.whitespace() || after.whitespace() {
        return false;
    }
    let boundary = before.end;
    let Some(previous) = boundary.checked_sub(1) else {
        return false;
    };
    let Some(left) = spans.iter().find(|span| {
        span.bytes.start <= previous && previous < span.bytes.start.saturating_add(span.bytes.count)
    }) else {
        return false;
    };
    let Some(right) = spans.iter().find(|span| {
        span.bytes.start <= boundary && boundary < span.bytes.start.saturating_add(span.bytes.count)
    }) else {
        return false;
    };
    left.attachment.is_none()
        && right.attachment.is_none()
        && left.kern == right.kern
        && left.face.family == right.face.family
        && left.face.size == right.face.size
        && left.face.weight == right.face.weight
        && (left.face.flags & !6) == (right.face.flags & !6)
}

fn settled(frame: loom_render::Frame, base: [f64; 2], scale: Option<f64>) -> loom_render::Frame {
    let on_pixel = |at: f64| scale.map_or(at, |scale| (at * scale).floor() / scale);
    loom_render::Frame { x: on_pixel(frame.x) + base[0], y: on_pixel(frame.y) + base[1], ..frame }
}

pub(super) enum Inset<'q, 'a> {
    First(f64),
    Quotes(super::desktop_quotes::Quotes<'q, 'a>),
}

impl Inset<'_, '_> {
    fn at(&self, line: usize, byte: u32) -> f64 {
        match self {
            Self::First(indent) if line == 0 => *indent,
            Self::First(_) => 0.,
            Self::Quotes(quotes) => quotes.inset(byte),
        }
    }
}

fn balanced(cache: &mut Paragraphs, text: &str, spans: &[Span<'_>], face: Face<'_>, cs: &[Cluster], width: f64, flow: Flow<'_>, rtl: bool) -> Result<f64, Error> {
    let mut lines = |w, limit| {
        let (mut start, mut count) = (0, 0usize);
        while start < cs.len() && count <= limit {
            let end = next(cs, start, w, rtl);
            start = if matches!(flow, Flow::Page(_) | Flow::ProtectedPage | Flow::Private) {
                fit_joined(cache, text, spans, face, cs, start, end, w, flow, rtl)?.0
            } else { end };
            count += 1;
        }
        Ok::<_, Error>(count)
    };
    let target = lines(width, usize::MAX)?;
    if target <= 1 || !width.is_finite() {
        return Ok(width);
    }
    let (mut low, mut high) = (1., width);
    while high - low > 1. {
        let mid = ((low + high) / 2.).floor();
        if mid <= low || mid >= high {
            break;
        }
        if lines(mid, target)? > target {
            low = mid;
        } else {
            high = mid;
        }
    }
    Ok(high)
}

pub(super) fn rows(
    cache: &mut Paragraphs,
    text: &str,
    spans: &[Span<'_>],
    face: Face<'_>,
    width: f64,
    inset: Inset<'_, '_>,
    limit: usize,
    cut: Cut,
    flow: Flow<'_>,
) -> Result<(Vec<Row>, u32, Option<f64>, f64, u32), Error> {
    let private = matches!(
        flow,
        Flow::Private | Flow::ProtectedPage | Flow::ProtectedDrawn
    );
    let mut cs = clusters(cache, text, spans, private)?;
    if matches!(flow, Flow::Measured) && text.contains(['\n', '\r']) {
        let mut start = 0;
        cs = cs.iter().map(|c| {
            let part = &text[start as usize..c.end as usize];
            start = c.end;
            if !part.ends_with(['\n', '\r']) {
                return *c;
            }
            let span = spans.iter().find(|span| c.end <= span.bytes.start + span.bytes.count);
            let kern = span.map_or(0., |span| f64::from(span.kern));
            Cluster { advance: part.len() as f64 * kern.max(0.), ..*c }
        }).collect();
    }
    let page = matches!(flow, Flow::Page(_) | Flow::ProtectedPage | Flow::Private);
    let drawn = page || matches!(flow, Flow::Drawn | Flow::ProtectedDrawn);
    let cut = match cut {
        Cut::Clip | Cut::Balance if !drawn => Cut::End,
        cut => cut,
    };
    let byte = |i: usize| if i == 0 { 0 } else { cs[i - 1].end };
    let offered = width;
    let tabs = page && text.contains('\t');
    let rtl = tabs && loom_render::tooltip::starts_right_to_left(text);
    let width = if cut == Cut::Balance && limit == usize::MAX && matches!(inset, Inset::First(_)) {
        balanced(cache, text, spans, face, &cs, width, flow, rtl)?
    } else {
        width
    };
    let mut rows = Vec::new();
    let mut cut_width = None;
    let mut narrowest = 0_f64;
    let mut lines = Vec::new();
    let mut token_color = spans.first().map_or(face.color, |span| span.face.color);
    let mut start = 0;
    while start < cs.len() {
        let quoted = matches!(inset, Inset::Quotes(_));
        let inset = match inset.at(rows.len(), byte(start)) {
            inset if quoted && !(inset < width) => break,
            inset => inset,
        };
        let width = width - inset;
        let (mut end, mut ink) = fit_joined(cache, text, spans, face, &cs, start, wrapped(&cs, start, width, flow, rtl), width, flow, rtl)?;
        let is_last = rows.len() + 1 == limit && cut != Cut::Clip;
        let mut visible = cs.len();
        if drawn && is_last {
            let shorter = cs.iter().rposition(|c| !c.whitespace()).map_or(0, |i| i + 1);
            let trailing = &cs[shorter..];
            if start < shorter && trailing.iter().any(|c| !c.blank()) && !trailing.iter().any(|c| c.hard()) {
                visible = shorter;
            }
        }
        if visible < cs.len() && end < cs.len() && !cs[start..visible].iter().any(|c| c.hard()) {
            let fitted = wrapped(&cs[..visible], start, width, flow, rtl);
            let (fitted, measured) = fit_joined(cache, text, spans, face, &cs[..visible], start, fitted, width, flow, rtl)?;
            if fitted == visible {
                (end, ink) = (cs.len(), measured);
            }
        }
        let keeps_tail = matches!(cut, Cut::Middle | Cut::Start);
        let rest = if is_last && (!drawn || quoted || keeps_tail) {
            held(&cs[start..visible], rtl)
        } else {
            0.
        };
        let is_wide = if drawn { quoted && matches!(flow, Flow::Page(None)) && ink.unwrap_or(rest) > width } else { rest > width };
        let is_cut = is_last && (end < cs.len() || is_wide);
        let shows_rest = is_cut
            && match flow {
                Flow::Measured => rest <= width,
                _ => keeps_tail && rest < width,
            };
        let shown = if shows_rest { cs.len() } else { end };
        let last = loom_render::text::line_end(text, byte(start) as usize, byte(shown) as usize);
        let mut row = Row {
            bytes: range(byte(start), last as u32),
            cut: None,
        };
        if shows_rest && matches!(flow, Flow::Measured) {
            cut_width = Some(rest);
        }
        if is_cut && !shows_rest {
            let kern = spans.first().map_or(0., |span| if drawn { 0. } else { span.kern });
            let token: f64 = cache
                .clusters("…", face, kern, true)?
                .iter()
                .map(|c| f64::from(c.advance))
                .sum();
            let paragraph = if !matches!(flow, Flow::Measured) && matches!(cut, Cut::End | Cut::Balance) {
                cs[start..]
                    .iter()
                    .position(|c| c.hard())
                    .map(|i| start + i)
                    .filter(|&i| i + 1 < cs.len())
            } else {
                None
            };
            if token <= width || paragraph.is_some() || !drawn {
                let cs = resolved(&cs, start);
                let fitted = cs[line_fit::fitting(&cs, start, width) - 1].end;
                if let Some(span) = spans.iter().find(|span| {
                    span.bytes.start < fitted && fitted <= span.bytes.start + span.bytes.count
                }) {
                    token_color = span.face.color;
                }
                let stop = paragraph.unwrap_or(cs.len());
                use loom_render::text::stack;
                let side = match cut {
                    Cut::Start => stack::Cut::Start,
                    Cut::Middle => stack::Cut::Middle,
                    _ => stack::Cut::End,
                };
                let bytes = range(byte(start), byte(stop));
                let shaped;
                let (line, offset) = if page && let [span] = spans && splits_run(&cs, start, spans) {
                    let piece = text.get(byte(start) as usize..byte(stop) as usize).ok_or(Error::Index)?;
                    shaped = clusters(cache, piece, &[Span { bytes: range(0, bytes.count), ..*span }], private)?;
                    (&*shaped, bytes.start)
                } else {
                    (&cs[start..stop], 0)
                };
                let (head, tail) = stack::edges(line, width - token, side);
                let at = |i: usize| if i == 0 { bytes.start } else { offset + line[i - 1].end };
                row = Row { bytes, cut: Some(range(at(head), at(tail))) };
                cut_width = Some(inset + if !page && line[tail..].iter().any(|c| !c.blank()) {
                    resources::ShapedText::shape(text, face, spans, &[row], private)?.measured_line(0, false)?.width
                } else {
                    line[..head].iter().fold(0., advance) + token + held(&line[tail..], rtl)
                });
            }
        }
        if row.cut.is_none() {
            let line = &cs[start..shown.min(visible)];
            let kept = if page && line.iter().all(|c| c.whitespace() || c.advance == 0.) { 0. } else { held(line, rtl) };
            let actual = if page && !shows_rest { ink.unwrap_or(kept) } else { kept };
            if page && !shows_rest && (actual < kept || end < cs.len()) {
                lines.push((start, end, inset));
            }
            narrowest = narrowest.max((inset + if page { actual } else { kept.max(actual) }).min(offered));
        }
        rows.push(row);
        start = end;
        if rows.len() == limit {
            break;
        }
    }
    if rows.is_empty() {
        if page && let Inset::First(indent) = inset { narrowest = indent; }
        rows.push(Row { bytes: range(0, 0), cut: None });
    }
    let size = narrowest.max(cut_width.unwrap_or(0.)).ceil().min(offered);
    let own = own_width(cache, text, spans, face, &cs, &lines, size, [offered, width], flow, rtl)?;
    if own > size {
        narrowest = own;
    }
    Ok((rows, token_color, cut_width, narrowest, byte(start)))
}

pub(super) struct Plan {
    placed: Option<resources::Placement>,
    pub rows: Vec<Row>,
    pub(super) indent: loom_render::text::FirstLineIndent,
    end: u32,
    fixed: Option<f64>,
    pub quotes: Option<super::desktop_quotes::Layout>,
    pub(super) counts: bool,
    pub cut_width: Option<f64>,
    pub(super) narrowest: f64,
    height: f64,
    descent: f64,
}

#[derive(Clone)]
pub(super) struct Prepared {
    grid: loom_render::text::LineGrid,
    plan: Arc<Plan>,
    block: resources::SharedText,
}

impl Prepared {
    pub(super) fn is_held(&self) -> bool {
        Arc::strong_count(&self.plan) > 1
    }
}

pub(super) struct Laid<'a> {
    pub grid: loom_render::text::LineGrid,
    plan: Arc<Plan>,
    pub block: resources::ShapedText,
    pub font: Face<'a>,
    pub spans: Vec<Span<'a>>,
    marks: Vec<loom_render::inline::Mark>,
    emoji: Vec<(loom_render::inline::Mark, loom_render::page_paint::ImageRequest<'static>)>,
    highlights: Vec<super::desktop_highlights::Highlight>,
    spoilers: Vec<TableRange>,
    pictured: Vec<TableRange>,
    links: Vec<super::desktop_highlights::Link<'a>>,
}

impl std::ops::Deref for Laid<'_> {
    type Target = Plan;

    fn deref(&self) -> &Plan {
        &self.plan
    }
}

#[cfg(test)]
impl std::ops::DerefMut for Laid<'_> {
    fn deref_mut(&mut self) -> &mut Plan {
        Arc::get_mut(&mut self.plan).expect("only unshared rows can be edited")
    }
}

enum Pressed<'a> {
    Header(&'a str, &'a str, loom_render::Frame),
    Hidden,
    Link(usize, &'a str),
}

impl Pressed<'_> {
    fn told(&self) -> TextPress {
        match *self {
            Self::Hidden => TextPress::Hidden,
            Self::Header(_, target, _) | Self::Link(_, target) => TextPress::Link(target.to_owned()),
        }
    }
}

impl<'t> Laid<'t> {
    pub fn press_at(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        at: [f64; 2],
    ) -> Result<Option<TextPress>, Error> {
        let covers = request.uncovered == 0. && !self.spoilers.is_empty();
        if self.links.is_empty() && self.quotes.is_none() && !covers {
            return Ok(None);
        }
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let origin = measured.origin(request);
        let bands = self.query_bands(origin, request, &measured)?;
        let metrics = self.line_metrics()?;
        let pressed = self.pressed(request, &self.query_lines(&metrics, &bands, origin), at)?;
        Ok(pressed.map(|pressed| pressed.told()))
    }

    fn pressed(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        lines: &super::desktop_highlights::Lines<'_>,
        [x, y]: [f64; 2],
    ) -> Result<Option<Pressed<'_>>, Error> {
        let holds = |frame: loom_render::Frame| {
            (frame.x..frame.x + frame.width).contains(&x) && (frame.y..frame.y + frame.height).contains(&y)
        };
        let mut headers = self.quotes.iter().flat_map(|quotes| quotes.headers(request));
        if let Some((title, target, frame)) = headers.find_map(|(title, target, frame)| Some((title, target.filter(|_| holds(frame))?, frame))) {
            return Ok(Some(Pressed::Header(title, target, frame)));
        }
        if self.is_hidden(request, lines, holds)? {
            return Ok(Some(Pressed::Hidden));
        }
        for (index, shown) in self.links.iter().enumerate() {
            let mut is_here = false;
            lines.link(shown.bytes, |frame| is_here |= holds(frame))?;
            if is_here {
                return Ok(Some(Pressed::Link(index, shown.target)));
            }
        }
        Ok(None)
    }

    pub fn point_at(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        [x, y]: [f64; 2],
    ) -> Result<loom_bridge::PagePoint, Error> {
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let origin = measured.origin(request);
        let bands = self.query_bands(origin, request, &measured)?;
        let metrics = self.line_metrics()?;
        let lines = self.query_lines(&metrics, &bands, origin);
        let holds = |left: f64, top: f64, width: f64, height: f64| {
            (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
        };
        let (top, height) = (origin[1], measured.size.height);
        let mut headers = self.quotes.iter().flat_map(|quotes| quotes.headers(request));
        let is_on_letters = match lines.nearest(y + self.middle()?)? {
            Some([left, width]) => holds(left, top, width, height)
                && !headers.any(|(_, _, frame)| holds(frame.x, frame.y, frame.width, frame.height)),
            None => false,
        };
        let pressed = self.pressed(request, &lines, [x, y])?;
        let link = match pressed {
            Some(Pressed::Header(title, _, frame)) => Some(loom_bridge::PointedLink { title: title.to_owned(), bytes: 0..0, frame }),
            Some(Pressed::Link(index, _)) => {
                let bytes = self.whole_link(index);
                let frame = self.link_frame(&bands, origin, TableRange { start: bytes.start, count: bytes.end - bytes.start })?;
                frame.map(|frame| loom_bridge::PointedLink { title: String::new(), bytes: bytes.start as usize..bytes.end as usize, frame })
            }
            _ => None,
        };
        Ok(loom_bridge::PagePoint {
            text: request.text.clone(),
            is_on_letters,
            is_inside: holds(request.inner.x, top, request.inner.width, height),
            touches_spoiler: self.is_hidden(request, &lines, |frame| holds(frame.x, frame.y - 1., frame.width, frame.height + 2.))?,
            press: pressed.map(|pressed| pressed.told()),
            link,
        })
    }

    fn is_hidden(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        lines: &super::desktop_highlights::Lines<'_>,
        holds: impl Fn(loom_render::Frame) -> bool,
    ) -> Result<bool, Error> {
        let mut is_hidden = false;
        if request.uncovered == 0. {
            lines.spoilers(&self.spoilers, self.fixed.unwrap_or(self.height), |frame| {
                is_hidden |= holds(frame);
                Ok(())
            })?;
        }
        Ok(is_hidden)
    }

    fn whole_link(&self, index: usize) -> std::ops::Range<u32> {
        use super::desktop_highlights::Link;
        let end = |link: &Link<'_>| link.bytes.start + link.bytes.count;
        let joins = |pair: &[Link<'_>]| end(&pair[0]) == pair[1].bytes.start && pair[0].target == pair[1].target;
        let before = self.links[..=index].windows(2).rev().take_while(|pair| joins(pair)).count();
        let after = self.links[index..].windows(2).take_while(|pair| joins(pair)).count();
        self.links[index - before].bytes.start..end(&self.links[index + after])
    }

    fn link_frame(
        &self,
        bands: &[loom_render::inline::Band],
        origin: [f64; 2],
        bytes: TableRange,
    ) -> Result<Option<loom_render::Frame>, Error> {
        let face = self.font.metrics()?;
        let metrics = vec![(f64::from(face.ascent), f64::from(face.descent)); self.rows.len()];
        let mut frame = None;
        self.query_lines(&metrics, bands, origin).text(bytes, |part| {
            if part.width > 0. {
                frame = Some(joined(frame, part));
            }
        })?;
        Ok(frame)
    }

    fn middle(&self) -> Result<f64, Error> {
        if self.quotes.is_some() {
            let font = self.font.metrics()?;
            return Ok(f64::from(font.ascent - font.descent) / 2.);
        }
        Ok(self.grid.baseline(0) - self.grid.advance() / 2.)
    }

    pub fn link_frames(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
        links: &[loom_render::text::TextLink],
    ) -> Result<Vec<Option<loom_render::Frame>>, Error> {
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let origin = measured.origin(request);
        let bands = self.query_bands(origin, request, &measured)?;
        let face = self.font.metrics()?;
        let metrics = vec![(f64::from(face.ascent), f64::from(face.descent)); self.rows.len()];
        let lines = self.query_lines(&metrics, &bands, origin);
        let mut offsets = Vec::new();
        if links.iter().any(|link| !link.range.is_empty()) && !request.text.is_ascii() {
            for (at, c) in request.text.char_indices() {
                offsets.extend(std::iter::repeat_n(at as u32, c.len_utf16()));
            }
            offsets.push(request.text.len() as u32);
        }
        let byte = |unit: usize| {
            if offsets.is_empty() {
                (unit <= request.text.len()).then_some(unit as u32)
            } else {
                offsets.get(unit).copied()
            }
        };
        let mut frames = Vec::with_capacity(links.len());
        let mut headers = self.quotes.iter().flat_map(|quotes| quotes.link_headers(request));
        for link in links {
            if link.range.is_empty() {
                let mut ahead = headers.clone();
                let header = ahead.find(|(target, _)| *target == link.target);
                if header.is_some() {
                    headers = ahead;
                }
                frames.push(header.map(|(_, frame)| frame));
                continue;
            }
            let ends = (byte(link.range.start), byte(link.range.end));
            let (Some(start), Some(end)) = ends else {
                frames.push(None);
                continue;
            };
            let mut frame = None;
            lines.text(TableRange { start, count: end - start }, |part| {
                if part.width > 0. {
                    frame = Some(joined(frame, part));
                }
            })?;
            frames.push(frame);
        }
        Ok(frames)
    }

    pub fn shown_letters(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
    ) -> Result<Vec<loom_render::text::ShownLetter>, Error> {
        let is_hidden = |span: &&Span<'_>| {
            let is_picture = || self.pictured.binary_search_by_key(&span.bytes.start, |range| range.start).is_ok();
            span.bytes.count > 0 && (span.face.color & 255 == 0 || is_picture())
        };
        let hidden: Vec<_> = self.spans.iter().filter(is_hidden).map(|span| span.bytes).collect();
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let origin = measured.origin(request);
        let bands = self.query_bands(origin, request, &measured)?;
        let metrics = self.line_metrics()?;
        self.query_lines(&metrics, &bands, origin)
            .letters(&request.text, &hidden)
    }

    pub fn page_letters(
        &self,
        request: &loom_render::page_text::TextRequest<'_>,
    ) -> Result<loom_bridge::PageLetters, Error> {
        let mut widths = Vec::new();
        let measured = self.measured(&mut widths, request.inner.width)?;
        let origin = measured.origin(request);
        let bands = self.query_bands(origin, request, &measured)?;
        let metrics = self.line_metrics()?;
        let middle = self.middle()?;
        let height = self.fixed.unwrap_or(self.height);
        let lines = self.query_lines(&metrics, &bands, origin).page_lines(&request.text, height, middle)?;
        let headers = self.quotes.iter().flat_map(|quotes| quotes.headers(request)).map(|(.., frame)| frame).collect();
        Ok(loom_bridge::PageLetters { text: request.text.clone(), headers, top: origin[1], height: measured.size.height, lines })
    }

    pub(super) fn line_metrics(&self) -> Result<Vec<(f64, f64)>, Error> {
        (0..self.rows.len()).map(|line| self.metrics_of(line)).collect()
    }

    fn metrics_of(&self, line: usize) -> Result<(f64, f64), Error> {
        let row = self.rows.get(line).ok_or(Error::Index)?;
        let end = self.rows.get(line + 1).map_or(self.end.max(row.bytes.start + row.bytes.count), |next| next.bytes.start);
        super::desktop_highlights::line_metrics(&self.spans, row, end, self.font)
    }

    fn lines<'a>(
        &'a self,
        metrics: &'a [(f64, f64)],
        bands: &'a [loom_render::inline::Band],
    ) -> super::desktop_highlights::Lines<'a> {
        super::desktop_highlights::Lines {
            block: self.block.handle(),
            rows: &self.rows,
            metrics,
            bands,
            offset: [0.; 2],
        }
    }

    fn query_bands(
        &self,
        origin: [f64; 2],
        request: &loom_render::page_text::TextRequest<'_>,
        measured: &resources::Measured<'_>,
    ) -> Result<Cow<'_, [loom_render::inline::Band]>, Error> {
        if let Some(placed) = &self.placed {
            return Ok(Cow::Borrowed(&placed.bands));
        }
        Ok(Cow::Owned(self.bands(origin, request, measured)?))
    }

    fn query_lines<'a>(
        &'a self,
        metrics: &'a [(f64, f64)],
        bands: &'a [loom_render::inline::Band],
        origin: [f64; 2],
    ) -> super::desktop_highlights::Lines<'a> {
        let mut lines = self.lines(metrics, bands);
        if self.placed.is_some() {
            lines.offset = origin;
        }
        lines
    }

    fn bands(
        &self,
        origin: [f64; 2],
        request: &loom_render::page_text::TextRequest<'_>,
        measured: &resources::Measured<'_>,
    ) -> Result<Vec<loom_render::inline::Band>, Error> {
        if let Some(quotes) = &self.quotes {
            return Ok(quotes.bands(origin, request));
        }
        let mut bands = Vec::new();
        measured.bands(origin, request.alignment, request.natural, &mut bands)?;
        Ok(bands)
    }

    pub fn truncated(&self, text: &str) -> bool {
        (self.end as usize) < text.len()
    }

    pub(super) fn quote(
        &mut self,
        quotes: super::desktop_quotes::Quotes<'_, 't>,
        widths: impl Iterator<Item = f64>,
        width: f64,
        line_height: f64,
        limit: usize,
        cut: Cut,
        advances: &[[f64; 2]],
    ) -> Result<(), Error> {
        let steps = [line_height, self.grid.advance() - line_height];
        let titles = quotes.widths(widths);
        let narrowest = self.narrowest.ceil().min(width);
        let plan = Arc::get_mut(&mut self.plan).ok_or(Error::Resource)?;
        plan.quotes = Some(quoted(
            quotes,
            &self.block,
            titles,
            &mut plan.rows,
            &mut plan.end,
            steps,
            (width, advances),
            limit,
            cut,
            narrowest,
        )?);
        Ok(())
    }

    pub(super) fn stops_short(&self, text: &str, limit: usize) -> bool {
        self.rows.last().is_some_and(|row| {
            let reached = loom_render::text::line_end(text, row.bytes.start as usize, text.len()) as u32;
            row.cut.is_some() || self.rows.len() == limit && self.truncated(text) && reached > row.bytes.start + row.bytes.count
        })
    }

    pub fn measured<'a>(
        &'a self,
        widths: &'a mut Vec<loom_render::text::MeasuredLine>,
        width: f64,
    ) -> Result<resources::Measured<'a>, Error> {
        if let Some(placed) = &self.placed {
            return Ok(resources::Measured::ready(&self.block, placed));
        }
        let width = if self.counts { f64::INFINITY } else { width };
        let mut room = width;
        if self.quotes.is_none() && let Some(mut ink) = self.cut_width {
            for index in 0..self.rows.len().saturating_sub(1) {
                let indent = if index == 0 { self.indent.width() } else { 0. };
                ink = ink.max(indent + self.block.measured_line(index as u32, false)?.width);
            }
            room = ink.min(width).ceil();
        }
        let mut measured = self.block.layout(
            widths,
            room,
            self.grid,
            self.indent,
            true,
        )?;
        if let Some(quotes) = &self.quotes {
            measured.size = quotes.size;
        } else if self.cut_width.is_some() {
            measured.size.width = room;
        }
        if self.quotes.is_none() {
            measured.size.width = measured.size.width.max(self.narrowest.ceil().min(width));
        }
        Ok(measured)
    }
}

fn joined(frame: Option<loom_render::Frame>, part: loom_render::Frame) -> loom_render::Frame {
    let Some(frame) = frame else { return part };
    let (x, y) = (frame.x.min(part.x), frame.y.min(part.y));
    loom_render::Frame {
        x,
        y,
        width: (frame.x + frame.width).max(part.x + part.width) - x,
        height: (frame.y + frame.height).max(part.y + part.height) - y,
    }
}

pub(super) fn lay<'a>(
    cache: &mut Paragraphs,
    flow: Flow<'_>,
    request: &loom_render::page_text::TextRequest<'a>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<Laid<'a>, Error> {
    resolve_layout_inner(
        cache,
        flow,
        request,
        theme,
        field_lines,
        resolve,
        missing,
        None,
        true,
    )
}

pub(super) fn measure<'a>(
    cache: &mut Paragraphs,
    flow: Flow<'_>,
    request: &loom_render::page_text::TextRequest<'a>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
    shape_block: bool,
) -> Result<Laid<'a>, Error> {
    resolve_layout_inner(
        cache,
        flow,
        request,
        theme,
        field_lines,
        resolve,
        missing,
        None,
        shape_block,
    )
}

pub(super) fn resolve_layout<'a>(
    cache: &mut Paragraphs,
    flow: Flow<'_>,
    request: &loom_render::page_text::TextRequest<'a>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
    lookup: Option<&mut super::desktop_text_cache::Lookup<'_>>,
) -> Result<Laid<'a>, Error> {
    resolve_layout_inner(
        cache,
        flow,
        request,
        theme,
        field_lines,
        resolve,
        missing,
        lookup,
        true,
    )
}

fn resolve_layout_inner<'a>(
    cache: &mut Paragraphs,
    flow: Flow<'_>,
    request: &loom_render::page_text::TextRequest<'a>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
    mut lookup: Option<&mut super::desktop_text_cache::Lookup<'_>>,
    shape_block: bool,
) -> Result<Laid<'a>, Error> {
    use super::{desktop_text, face};
    use loom_render::page_font::PageFont;
    use loom_render::text::{FirstLineIndent, LineGrid, Value};
    let mut font = face(request)?;
    let protected = lookup.as_ref().map_or_else(
        || super::desktop_text_cache::protected(request.properties, request.values),
        |lookup| lookup.protected(),
    );
    let bytes = TableRange {
        start: 0,
        count: request.text.len().try_into().map_err(|_| Error::Limit)?,
    };
    let mut inline = Vec::new();
    let mut highlights = Vec::new();
    let mut spoilers = Vec::new();
    let mut links = Vec::new();
    let mut quotes = Vec::new();
    let mut spans = desktop_text::spans(
        request,
        font,
        bytes,
        theme,
        &mut inline,
        &mut highlights,
        &mut spoilers,
        &mut links,
        &mut quotes,
        missing,
    )?;
    if highlights.iter().any(|mark| mark.shape == super::desktop_highlights::Shape::Strike) {
        font.flags &= !4;
    }
    if let Some(dots) = field_lines.and_then(|field| field.dots(font.size.into(), font.weight.into())) {
        for span in &mut spans {
            span.kern = dots.kern as f32;
        }
    }
    let pictured = inline.iter().map(|picture| spans[picture.span].bytes).collect();
    let mut marks = Vec::new();
    let mut emoji = Vec::new();
    if !inline.is_empty() {
        let mut widths = vec![[0u8; 4]; if lookup.is_some() { inline.len() } else { 0 }];
        let mut place = |at: usize, index: usize, width: Option<f64>| {
            let span = &mut spans[index];
            let advance = match width {
                Some(width) => width as f32,
                None => {
                    let piece = std::str::from_utf8(
                        span.bytes
                            .slice(request.text.as_bytes())
                            .ok_or(Error::Index)?,
                    )
                    .map_err(|_| Error::Index)?;
                    cache
                        .clusters(piece, span.face, span.kern, !protected)?
                        .iter()
                        .map(|c| c.advance)
                        .sum()
                }
            };
            span.attachment = Some(advance);
            if let Some(width) = widths.get_mut(at) {
                *width = advance.to_bits().to_le_bytes();
            }
            Ok::<_, Error>(loom_render::inline::Mark {
                bytes: span.bytes,
                image: None,
                height: None,
                tint: None,
                emoji: false,
                shown: if spoilers.contains(&span.bytes) {
                    request.uncovered
                } else {
                    1.
                },
            })
        };
        let mut indices = Vec::new();
        let mut requests = Vec::new();
        for (at, item) in inline.into_iter().enumerate() {
            if let Flow::Page(Some(host)) = flow {
                let width = if item.emoji { None } else { host.icon(&item.request.name).map(|size| size.width) };
                place(at, item.span, width)?;
            } else if item.emoji {
                let mark = loom_render::inline::Mark {
                    image: Some(emoji.len() as u32),
                    emoji: true,
                    ..place(at, item.span, None)?
                };
                emoji.push((mark, item.request));
            } else {
                indices.push((at, item.span));
                requests.push(item.request);
            }
        }
        if !requests.is_empty() {
            let assets = loom_render::page_images::PageImages::resolve_inline(requests, resolve)?;
            if assets.len() != indices.len() {
                return Err(Error::Index);
            }
            for ((at, index), asset) in indices.into_iter().zip(assets) {
                let mark = place(at, index, asset.as_ref().map(|asset| asset.size.width))?;
                if let Some(asset) = asset {
                    marks.push(loom_render::inline::Mark {
                        image: Some(asset.handle), height: Some(asset.size.height), tint: asset.tint, ..mark
                    });
                }
            }
        }
        if let Some(lookup) = &mut lookup {
            lookup.inline(widths.as_flattened());
        }
    }
    if let Some(Prepared { block, plan, grid }) = lookup.as_mut().and_then(|lookup| lookup.find()) {
        return Ok(Laid {
            block: block.attach(),
            plan,
            grid,
            font,
            spans,
            marks,
            emoji,
            highlights,
            spoilers,
            pictured,
            links,
        });
    }
    #[cfg(test)]
    super::page_lines_tests::LAYOUTS.update(|count| count + 1);
    let flow = match (lookup.is_some(), flow, protected) {
        (true, _, true) | (_, Flow::Drawn, true) => Flow::ProtectedDrawn,
        (true, _, false) => Flow::Drawn,
        (_, Flow::Page(_), true) => Flow::ProtectedPage,
        _ => flow,
    };
    let mut limit = 0;
    let mut indent = 0.;
    let mut cut = Cut::End;
    let fixed = request
        .font
        .line_height
        .map(|height| height.points(f64::from(font.size)));
    for p in request.properties.iter().filter(|p| p.action.is_none()) {
        let n = request
            .values
            .double(p.value)
            .filter(|x| x.is_finite() && *x > 0.);
        match p.key {
            27 => limit = n.unwrap_or(0.) as usize,
            216 => indent = n.unwrap_or(0.),
            139 => {
                if let Value::String(id) = p.value {
                    cut = Cut::named(request.values.string(id).map_err(|_| Error::Index)?);
                }
            }
            _ => {}
        }
    }
    if limit == 0 {
        limit = if matches!(
            flow,
            Flow::Drawn
                | Flow::ProtectedDrawn
                | Flow::Page(_)
                | Flow::ProtectedPage
                | Flow::Private
        ) && matches!(cut, Cut::Middle | Cut::Start)
        {
            1
        } else {
            usize::MAX
        };
    }
    if let Some(field) = field_lines {
        limit = field.limit();
        cut = if field.wraps() { Cut::End } else { Cut::Clip };
    }
    let counts = field_lines.is_none() && super::desktop_counter::is_on(request)?;
    if counts {
        limit = 1;
    }
    let width = match field_lines {
        Some(lines) => lines.width(request.inner.width),
        None if counts => f64::INFINITY,
        None => request.inner.width.max(0.),
    };
    if field_lines.is_some() || !quotes.is_empty() {
        indent = 0.;
    }
    let indent = FirstLineIndent::new(indent, width, request.indents_from_right);
    let quotes = super::desktop_quotes::Quotes { ranges: &quotes, length: bytes.count };
    #[cfg(test)]
    if let Some(lookup) = &lookup {
        lookup.check_available();
    }
    let (mut rows, token_color, cut_width, narrowest, mut end) = rows(
        cache,
        &request.text,
        &spans,
        font,
        width,
        if quotes.ranges.is_empty() { Inset::First(indent.width()) } else { Inset::Quotes(quotes) },
        limit,
        cut,
        flow,
    )?;
    if field_lines.is_some_and(|field| field.opens_line(&request.text)) {
        rows.push(Row { bytes: range(bytes.count, bytes.count), cut: None });
    }
    let metrics = font.metrics()?;
    let ascent = f64::from(metrics.ascent);
    let descent = f64::from(metrics.descent);
    let height = (ascent + descent).floor();
    let grid = if field_lines.is_some_and(|lines| lines.text_field()) {
        loom_render::page_text::FieldLines::grid(ascent, descent)
    } else {
        fixed.map_or_else(
            || LineGrid::new(height, (height * 0.12).floor(), 0.),
            |h| LineGrid::fixed_height(ascent, descent, h),
        )
    };
    let needs_block = shape_block || !quotes.ranges.is_empty();
    let block = if !needs_block {
        resources::ShapedText::unshaped(&rows)?
    } else if request.text.is_empty() && field_lines.is_none() {
        super::desktop_counter::single("\u{200b}", font, desktop_text::kerning(request))?
    } else {
        resources::ShapedText::shape(
            &request.text,
            Face {
                color: token_color,
                ..font
            },
            &spans,
            &rows,
            protected || matches!(flow, Flow::Private),
        )?
    };
    let line_height = fixed.unwrap_or(height);
    let quotes = (!quotes.ranges.is_empty())
        .then(|| {
            let title = PageFont {
                weight: Some("medium"),
                ..super::effective_font(request)?
            };
            let titles = quotes.titles(desktop_text::face(&title, request.values)?, protected)?;
            let steps = [line_height, grid.advance() - line_height];
            quoted(quotes, &block, titles, &mut rows, &mut end, steps, (0., &[]), limit, cut, narrowest.ceil().min(width))
        })
        .transpose()?;
    let plan = Arc::new(Plan {
        placed: None,
        counts,
        cut_width,
        narrowest,
        rows,
        indent,
        end,
        fixed,
        quotes,
        height,
        descent,
    });
    let mut laid = Laid {
        block,
        plan,
        grid,
        font,
        spans,
        marks,
        emoji,
        highlights,
        spoilers,
        pictured,
        links,
    };
    if let Some(lookup) = lookup {
        if laid.quotes.is_none() && !counts && !super::desktop_range::is_on(request) {
            let mut widths = Vec::new();
            let placed = laid
                .measured(&mut widths, request.inner.width)?
                .prepare(request)?;
            Arc::get_mut(&mut laid.plan).ok_or(Error::Resource)?.placed = Some(placed);
        }
        lookup.insert(Prepared {
            block: laid.block.share()?,
            plan: laid.plan.clone(),
            grid,
        });
    }
    Ok(laid)
}

fn quoted<'a>(
    quotes: super::desktop_quotes::Quotes<'_, 'a>,
    block: &resources::ShapedText,
    titles: Vec<(Option<super::desktop_quotes::Title>, f64)>,
    rows: &mut Vec<Row>,
    end: &mut u32,
    steps: [f64; 2],
    room: (f64, &[[f64; 2]]),
    limit: usize,
    cut: Cut,
    narrowest: f64,
) -> Result<super::desktop_quotes::Layout, Error> {
    let ends = rows[1..].iter().map(|row| row.bytes.start).chain([*end]);
    let mut layout = quotes.layout(block, titles, ends, steps, room, limit, cut == Cut::Clip)?;
    layout.size.width = layout.size.width.max(narrowest);
    if layout.lines() < rows.len() {
        *end = rows[layout.lines()].bytes.start;
        rows.truncate(layout.lines());
    }
    Ok(layout)
}

pub(super) fn plain<'a>(
    cache: &mut Paragraphs,
    text: &str,
    face: Face<'a>,
    width: f64,
    limit: usize,
) -> Result<Laid<'a>, Error> {
    let bytes = TableRange { start: 0, count: text.len().try_into().map_err(|_| Error::Limit)? };
    let spans = vec![Span { bytes, face, gap: 0., kern: 0., attachment: None }];
    let indent = loom_render::text::FirstLineIndent::new(0., width, false);
    faces(cache, text, spans, face, width, indent, Default::default(), limit, Cut::End, Flow::Drawn)
}

pub(super) fn faces<'a>(
    cache: &mut Paragraphs,
    text: &str,
    spans: Vec<Span<'a>>,
    face: Face<'a>,
    width: f64,
    indent: loom_render::text::FirstLineIndent,
    quotes: super::desktop_quotes::Quotes<'_, '_>,
    limit: usize,
    cut: Cut,
    flow: Flow<'_>,
) -> Result<Laid<'a>, Error> {
    let inset = if quotes.ranges.is_empty() { Inset::First(indent.width()) } else { Inset::Quotes(quotes) };
    let (rows, token_color, cut_width, narrowest, end) = rows(cache, text, &spans, face, width, inset, limit, cut, flow)?;
    let metrics = face.metrics()?;
    let height = (f64::from(metrics.ascent) + f64::from(metrics.descent)).floor();
    Ok(Laid {
        block: resources::ShapedText::prepare(text, Face { color: token_color, ..face }, &spans, &rows)?,
        grid: loom_render::text::LineGrid::new(height, (height * 0.12).floor(), 0.),
        plan: Arc::new(Plan {
            placed: None,
            counts: false,
            cut_width,
            narrowest,
            rows,
            indent,
            end,
            fixed: None,
            quotes: None,
            height,
            descent: f64::from(metrics.descent),
        }),
        font: face,
        spans,
        marks: Vec::new(),
        emoji: Vec::new(),
        pictured: Vec::new(),
        highlights: Vec::new(),
        spoilers: Vec::new(),
        links: Vec::new(),
    })
}

pub(super) struct Reach {
    pub width: f64,
    pub served: Option<[f64; 2]>,
    pub ellipsis: Option<u32>,
}

pub(super) struct Room<'q, 'a> {
    pub width: f64,
    pub inset: Inset<'q, 'a>,
    pub limit: usize,
    pub cut: Cut,
}

pub(super) fn advances(cache: &mut Paragraphs, text: &str, laid: &Laid<'_>) -> Result<Vec<[f64; 2]>, Error> {
    let cs = clusters(cache, text, &laid.spans, false)?;
    let index = |byte: u32| cs.partition_point(|c| c.end <= byte);
    let mut token = None;
    let mut advances = Vec::with_capacity(laid.rows.len());
    for (number, row) in laid.rows.iter().enumerate() {
        let (start, end) = (index(row.bytes.start), index(row.bytes.start + row.bytes.count));
        let line = resolved(&cs[..end], start);
        let is_split = splits_run(&cs, start, &laid.spans) || splits_run(&cs, end, &laid.spans);
        let sum = |part: &[Cluster]| part.iter().fold(0., advance);
        let spaces =
            |part: &[Cluster]| part.iter().rev().take_while(|c| c.whitespace() || c.advance == 0.).filter(|c| c.whitespace()).map(|c| c.advance).sum::<f64>();
        advances.push(match row.cut {
            None if is_split => {
                let trailing = spaces(&line[start..]);
                let bytes = row.bytes.start as usize..(row.bytes.start + row.bytes.count) as usize;
                let shown = match laid.spans.as_slice() {
                    [span] if span.gap == 0. && text.get(bytes.clone()).is_some_and(|part| !part.contains('\t')) => {
                        let part = text.get(bytes).ok_or(Error::Index)?.trim_end();
                        cache.clusters(part, span.face, span.kern, true)?.iter().map(|c| f64::from(c.advance)).sum()
                    }
                    _ => laid.block.measured_line(number as u32, false)?.width,
                };
                [shown + trailing, trailing]
            }
            None if text.get(row.bytes.start as usize..(row.bytes.start + row.bytes.count) as usize).is_some_and(|part| part.contains('\t')) => {
                let trailing = spaces(&line[start..]);
                [laid.block.measured_line(number as u32, false)?.width + trailing, trailing]
            }
            None => [sum(&line[start..]), spaces(&line[start..])],
            Some(cut) => {
                let (head, tail) = (index(cut.start).max(start), index(cut.start + cut.count).min(end));
                let mark = match token {
                    Some(mark) => mark,
                    None => {
                        let shaped = cache.clusters("…", laid.font, 0., true)?;
                        *token.insert(shaped.iter().map(|c| f64::from(c.advance)).sum::<f64>())
                    }
                };
                [sum(&line[start..head]) + mark + sum(&line[tail..]), spaces(&line[tail..])]
            }
        });
    }
    Ok(advances)
}

fn own_width(
    cache: &mut Paragraphs,
    text: &str,
    spans: &[Span<'_>],
    face: Face<'_>,
    cs: &[Cluster],
    lines: &[(usize, usize, f64)],
    mut size: f64,
    [offered, broken]: [f64; 2],
    flow: Flow<'_>,
    rtl: bool,
) -> Result<f64, Error> {
    if size <= 0. || lines.is_empty() {
        return Ok(size);
    }
    let widest = if text.contains('\t') || offered >= f64::MAX { size } else { offered };
    let mut wider = Vec::new();
    for &(start, end, inset) in lines {
        let kept = line_fit::widths(cs, start, &[end as isize], (broken.min(f64::MAX) - inset).max(f64::from_bits(1)));
        let needed = kept.map(|kept| offered.min((kept.lower + inset).ceil()));
        if needed.unwrap_or(f64::INFINITY) > size {
            wider.push((start, end, inset, needed.unwrap_or(widest)));
        }
    }
    let mut grew = true;
    while grew {
        grew = false;
        for &(start, end, inset, needed) in &wider {
            if needed > size {
                let room = size - inset;
                let fitted = wrapped(cs, start, room, flow, rtl);
                if fit_joined(cache, text, spans, face, cs, start, fitted, room, flow, rtl)?.0 != end {
                    (size, grew) = (needed, true);
                }
            }
        }
    }
    Ok(size)
}

pub(super) fn reach(cache: &mut Paragraphs, text: &str, laid: &Laid<'_>, room: Room<'_, '_>, advances: &[[f64; 2]]) -> Result<Reach, Error> {
    let cs = clusters(cache, text, &laid.spans, false)?;
    let index = |byte: u32| cs.partition_point(|c| c.end <= byte);
    let rtl = text.contains('\t') && loom_render::tooltip::starts_right_to_left(text);
    let mut lines = Vec::new();
    let (mut ink, mut size) = (0_f64, 0_f64);
    let mut splits = false;
    let break_width = if laid.quotes.is_none() && room.cut == Cut::Balance && room.limit == usize::MAX {
        balanced(cache, text, &laid.spans, laid.font, &cs, room.width, Flow::Page(None), rtl)?
    } else {
        room.width
    };
    let ends = laid.rows.iter().skip(1).map(|row| row.bytes.start).chain([laid.end]);
    for (((number, row), next_start), [full, trailing]) in laid.rows.iter().enumerate().zip(ends).zip(advances) {
        let shown = full - trailing;
        let (start, end) = (index(row.bytes.start), index(row.bytes.start + row.bytes.count));
        splits |= splits_run(&cs, start, &laid.spans) || splits_run(&cs, end, &laid.spans);
        let inset = room.inset.at(number, row.bytes.start);
        ink = ink.max(shown);
        size = size.max(room.width.min(room.width.min(shown) + inset));
        if row.cut.is_none() {
            let shows_rest = number + 1 == laid.rows.len() && row.bytes.start + row.bytes.count > next_start;
            let next_start = if shows_rest { text.len() as u32 } else { next_start };
            lines.push((start, index(next_start), inset));
        }
    }
    let mut size = laid.quotes.as_ref().map_or(size.ceil(), |quotes| quotes.size.width);
    size = own_width(cache, text, &laid.spans, laid.font, &cs, &lines, size, [room.width, break_width], Flow::Page(None), rtl)?;
    let keeps = laid.quotes.is_none() && room.cut != Cut::Balance && !laid.truncated(text) && !splits;
    let served = (keeps && ink <= room.width)
        .then(|| {
            let ends: Vec<_> = laid.rows.iter().skip(1).map(|row| row.bytes.start).chain([laid.end]).map(|byte| index(byte) as isize).collect();
            line_fit::widths(&cs, 0, &ends, room.width.clamp(f64::from_bits(1), f64::MAX))
        })
        .flatten()
        .map(|kept| [ink.max(kept.lower), kept.upper])
        .filter(|[lower, upper]| lower < upper);
    let ellipsis = laid.rows.last().filter(|row| row.cut.is_some()).and_then(|row| {
        let start = index(row.bytes.start);
        let inset = room.inset.at(laid.rows.len() - 1, row.bytes.start);
        let line = resolved(&cs, start);
        let fitted = line[line_fit::fitting(&line, start, break_width - inset) - 1].end;
        text.get(..fitted as usize)?.encode_utf16().count().checked_sub(1).map(|units| units as u32)
    });
    Ok(Reach { width: size, served, ellipsis })
}

pub(super) fn shape<'a>(
    cache: &mut Paragraphs,
    headers: &mut Vec<resources::ShapedText>,
    request: &loom_render::page_text::TextRequest<'a>,
    output: &mut loom_render::page_text::TextOutput<'_>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    search: Option<&loom_render::search_field::SearchField>,
    scale: f64,
    mounted: &mut Vec<super::desktop_text::InlineMedia>,
    resolve: impl FnMut(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<(resources::ShapedText, Vec<Span<'a>>), Error> {
    shape_page(
        cache,
        headers,
        request,
        output,
        theme,
        field_lines,
        search,
        scale,
        mounted,
        resolve,
        missing,
        None,
    )
}

pub(super) fn shape_page<'a>(
    cache: &mut Paragraphs,
    headers: &mut Vec<resources::ShapedText>,
    request: &loom_render::page_text::TextRequest<'a>,
    output: &mut loom_render::page_text::TextOutput<'_>,
    theme: &mut loom_render::runtime::Theme,
    field_lines: Option<loom_render::page_text::FieldLines>,
    search: Option<&loom_render::search_field::SearchField>,
    scale: f64,
    mounted: &mut Vec<super::desktop_text::InlineMedia>,
    mut resolve: impl FnMut(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
    missing: impl FnMut(&str, &str) -> Result<(), Error>,
    lookup: Option<&mut super::desktop_text_cache::Lookup<'_>>,
) -> Result<(resources::ShapedText, Vec<Span<'a>>), Error> {
    let mut laid = resolve_layout(
        cache,
        Flow::Drawn,
        request,
        theme,
        field_lines,
        &mut resolve,
        missing,
        lookup,
    )?;
    let emoji = std::mem::take(&mut laid.emoji);
    let mut widths = Vec::new();
    let room = if search.is_some() { f64::INFINITY } else { request.inner.width };
    let measured = laid.measured(&mut widths, room)?;
    if request.properties.iter().any(|p| p.key == 265 && p.action.is_none()) {
        let (origin, mut bands) = (measured.origin(request), Vec::new());
        measured.bands(origin, request.alignment, request.natural, &mut bands)?;
        output.place_body(loom_render::page_text::TextBody {
            top: origin[1],
            height: measured.answer(true).size.height,
            rows: bands.iter().map(|band| band.origin).collect(),
        });
    }
    let Plan {
        rows,
        fixed,
        quotes,
        height,
        descent,
        ..
    } = &*laid.plan;
    let Laid {
        block,
        font,
        spans,
        marks,
        highlights,
        spoilers,
        ..
    } = &laid;
    let mut bands = if let Some(quotes) = quotes {
        quotes.icons(request, &mut resolve, output)?;
        quotes.place(request, block, headers, output)?
    } else {
        Vec::new()
    };
    if !marks.is_empty() || !emoji.is_empty() || !highlights.is_empty() || !spoilers.is_empty() || request.marked.is_some() {
        if quotes.is_none() {
            bands = laid.bands(measured.origin(request), request, &measured)?;
        }
        let metrics = laid.line_metrics()?;
        if let Some(marked) = request.marked
            && marked.from < marked.to
            && marked.to as usize <= request.text.len()
        {
            let bytes = TableRange { start: marked.from, count: marked.to - marked.from };
            let mut frames = Vec::new();
            laid.lines(&metrics, &bands).marked(bytes, fixed.unwrap_or(*height), |frame| frames.push(frame))?;
            loom_render::selection_shape::corners(&frames, marked.color, |corner| output.background(corner))?;
        }
        super::desktop_highlights::paint(
            highlights,
            block.handle(),
            rows,
            &metrics,
            &bands,
            fixed.unwrap_or(*height),
            request.inner.x,
            output,
        )?;
        laid.lines(&metrics, &bands)
            .spoilers(spoilers, fixed.unwrap_or(*height), |frame| output.spoiler(frame))?;
        let mut pictures = Vec::new();
        let base = request.origin(measured.size.height);
        bands = laid.bands([request.block_shift(measured.size.width), 0.], request, &measured)?;
        for (band, (ascent, descent)) in bands.iter_mut().zip(metrics) {
            (band.ascent, band.descent) = (ascent, descent);
        }
        block.inline_pictures(marks, &bands, &mut pictures, |_, frame| {
            settled(frame, base, Some(scale.max(1.)))
        })?;
        for picture in pictures.drain(..) {
            output.attachment(picture)?;
        }
        if !emoji.is_empty() {
            let (marks, requests): (Vec<_>, Vec<_>) = emoji.into_iter().unzip();
            block.inline_frames(&marks, &bands, &mut pictures, true, |_, frame| {
                settled(frame, base, None)
            })?;
            let mut shown = pictures.iter().peekable();
            let requests = requests
                .into_iter()
                .zip(0..)
                .filter_map(|(request, index)| {
                    let shape = shown.next_if(|picture| picture.handle == index)?.shape;
                    Some(loom_render::page_paint::ImageRequest { shape, ..request })
                })
                .collect();
            let ink = loom_render::runtime::packed(request.color, 1.);
            super::desktop_text::InlineMedia::resolve(mounted, request, ink, &mut pictures, requests, &mut resolve, output)?;
        }
    }
    if let Some(reveal) = request.reveal {
        let origin = if quotes.is_some() { request.block_origin(measured.size) } else { measured.origin(request) };
        let reveal_rows = if quotes.is_some() {
            bands.clone()
        } else {
            laid.bands(origin, request, &measured)?
        };
        let metrics = laid.line_metrics()?;
        let leading = (laid.grid.advance() - *height).max(0.);
        let reveal_bands = laid
            .lines(&metrics, &reveal_rows)
            .reveal_bands(&request.text, reveal, output.view(), leading)?;
        output.place_reveal_bands(reveal_bands);
    }
    if super::desktop_morph::Labels::tracked(request) {
        let origin = if quotes.is_some() { request.block_origin(measured.size) } else { measured.origin(request) };
        let mut rows = laid.bands(origin, request, &measured)?;
        for (row, (ascent, descent)) in rows.iter_mut().zip(laid.line_metrics()?) {
            (row.ascent, row.descent) = (ascent, descent);
        }
        let area = loom_render::Frame {
            x: request.inner.x,
            y: origin[1],
            width: request.inner.width.max(measured.size.width),
            height: measured.answer(true).size.height,
        };
        output.place_bands(loom_render::page_text::TextBands::new(area, &rows));
    }
    if let Some(search) = search {
        let assets = loom_render::page_images::PageImages::resolve_inline(
            search.requests(request),
            resolve,
        )?;
        let size = measured.answer(true).size;
        let mut origin = search.paint([size.width, size.height], scale, &assets, output)?;
        let area = search.query_area(output);
        let size = Size { width: measured.reach.ceil(), ..size };
        if request.alignment == loom_render::runtime::Align::End {
            let end = crate::desktop::text::loom_text_x(block.handle(), 0, rows[0].bytes.count);
            let width = measured.size.width.max(f64::from(end)) + f64::from(-end).max(0.);
            origin[0] += (request.inner.width - width - 1.).max(0.);
        }
        let shift = desktop_field::shift(output, area, size, block.handle(), rows, &laid.grid, false)[0];
        let caret = f64::from(crate::desktop::text::loom_text_x(block.handle(), 0, 0));
        origin[0] = search.text_x(origin[0], shift, caret, area);
        measured.paint_at(origin, loom_render::runtime::Align::Start, false, output)?;
    } else if let Some(field) = field_lines {
        let mut origin = measured.origin(request);
        let alignment = if field.single_line() {
            if request.alignment == loom_render::runtime::Align::End {
                let end = crate::desktop::text::loom_text_x(block.handle(), 0, rows[0].bytes.count);
                let width = measured.size.width.max(f64::from(end)) + f64::from(-end).max(0.);
                origin[0] = request.inner.x + (request.inner.width - width - 1.).max(0.);
            }
            loom_render::runtime::Align::Start
        } else {
            request.alignment
        };
        if field.text_field() {
            origin[1] = field.top(request.inner, measured.answer(true).size.height, *descent);
        }
        if field.editing() || !field.wraps() {
            let size = Size { width: measured.reach.ceil(), height: measured.size.height };
            let shift = desktop_field::shift(output, request.inner, size, block.handle(), rows, &laid.grid, request.suffix.is_some());
            origin = [origin[0] - shift[0], origin[1] - shift[1]];
        }
        if let Some(font) = spans.first().map(|span| span.face)
            && let Some(dots) = field.dots(font.size.into(), font.weight.into())
        {
            let radius = dots.diameter / 2.;
            let id = block.handle();
            for (line, row) in rows.iter().enumerate() {
                let baseline = laid.grid.baseline(line);
                output.line(loom_render::list::TextLine {
                    opacity: 0.,
                    ..loom_render::list::TextLine::placed(id, loom_render::text::PlacedLine { line, x: 0., baseline }, origin)?
                })?;
                let y = origin[1] + baseline - dots.rise - radius;
                let x = |byte| {
                    f64::from(crate::desktop::text::loom_text_x(
                        id,
                        line as u32,
                        secure_dot_byte(row.bytes.start, byte),
                    ))
                };
                for byte in (0..row.bytes.count).step_by("•".len()) {
                    let left = origin[0] + (x(byte) + x(byte + "•".len() as u32)) / 2. - radius;
                    if left >= request.inner.x + request.inner.width {
                        break;
                    }
                    output.background(loom_render::page_text::TextBackground {
                        frame: loom_render::Frame {
                            x: left, y, width: dots.diameter, height: dots.diameter,
                        },
                        radius: radius as f32,
                        color: font.color,
                        covers_text: false,
                        block: None,
                    })?;
                }
            }
        } else if field.editing() {
            let directions = loom_render::page_text::FieldLines::paragraph_directions(
                &request.text, rows.iter().map(|row| row.bytes.start),
            );
            let size = measured.answer(true).size;
            for (line, rtl) in directions.enumerate() {
                let width = block.measured_line(line as u32, rtl)?.width;
                let left = if rtl || request.alignment == loom_render::runtime::Align::End {
                    request.inner.x + (request.inner.width - width).max(0.)
                } else if request.alignment == loom_render::runtime::Align::Center {
                    origin[0] + (size.width - width).max(0.) / 2.
                } else {
                    request.inner.x
                };
                output.line(loom_render::list::TextLine::placed(
                    block.handle(),
                    loom_render::text::PlacedLine { line, x: 0., baseline: laid.grid.baseline(line) },
                    [left, origin[1]],
                )?)?;
            }
        } else {
            measured.paint_at(origin, alignment, false, output)?;
        }
    } else if laid.counts {
        measured.paint_at(measured.origin(request), request.alignment, request.natural, output)?;
    } else if quotes.is_none() {
        measured.paint(request, |line| laid.metrics_of(line).ok(), output)?;
    }
    if let Some(quotes) = quotes {
        quotes.fit(request, |line| laid.metrics_of(line).ok(), output);
    }
    Ok((laid.block, laid.spans))
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;

    #[test]
    fn a_private_text_is_laid_out_and_kept_in_no_cache() {
        use crate::desktop::text::tests::{assert_private, install_bundled};
        install_bundled();
        let mut cache = Paragraphs::default();
        let text = "zebra quartz 7319 vault\tseal";
        let parts = ["zebra", "quartz", "7319", "vault", "seal"];
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
        for (index, cut) in [Cut::Clip, Cut::Start, Cut::Middle, Cut::End, Cut::Balance].into_iter().enumerate() {
            let (laid, ..) = rows(&mut cache, text, &spans, face, 22., Inset::First(0.), 3, cut, Flow::Private).unwrap();
            let block = resources::ShapedText::shape(text, face, &spans, &laid, true).unwrap();
            assert!(block.measured_line(0, false).unwrap().width > 0.);
            for part in parts {
                assert!(!cluster_keys_hold(part) && !cache.holds(part), "{index}: {part}");
                assert_private(part);
            }
        }
        rows(&mut cache, text, &spans, face, 200., Inset::First(0.), 3, Cut::End, Flow::Page(None)).unwrap();
        assert!(cluster_keys_hold("zebra") && cache.holds("zebra"));
    }

    #[test]
    fn inline_link_frames_keep_utf16_boundaries_and_request_order() {
        for text in ["abcdef", "abc😀x", "ébc😀x"] {
            super::super::content_tests::run(&format!("Text(\"{text}\")"), false, |stage| {
                let snapshot = stage.page.snapshot().unwrap();
                let spot = snapshot
                    .layout
                    .text_spot(snapshot.session, 0, Default::default())
                    .unwrap()
                    .unwrap();
                let ranges = [
                    0..2,
                    5..6,
                    3..4,
                    4..5,
                    3..5,
                    0..2,
                    5..7,
                    0..usize::MAX,
                    0..0,
                ];
                let links = ranges.map(|range| loom_render::text::TextLink {
                    range,
                    text: String::new(),
                    target: "link".into(),
                    is_answered: true,
                });
                let mut host = super::super::DesktopMeasurer::new(1.);
                let frames = host
                    .at_spot(spot, snapshot.session, |laid, request| {
                        laid.link_frames(request, &links)
                    })
                    .unwrap();
                assert_eq!(frames.len(), links.len());
                assert_eq!(frames[0], frames[5]);
                let first = frames[0].unwrap();
                assert!(first.x + first.width < frames[4].unwrap().x);
                assert!(frames[4].unwrap().x < frames[1].unwrap().x);
                assert!(frames[3].unwrap().width > 0.);
                assert_eq!(frames[2].is_some(), text.is_ascii());
                assert_eq!(frames[3] == frames[4], !text.is_ascii());
                assert_eq!(frames[6..], [None, None, None]);
            });
        }
    }

    #[test]
    fn only_the_last_quote_on_a_line_has_a_header_link_frame() {
        let source = r#"Text(spans: [
            ["text": "one ", "quote": ["id": "a", "header": "First", "link": "first"]],
            ["text": "two", "quote": ["id": "b", "header": "Second", "link": "second"]]
        ])"#;
        super::super::content_tests::run(source, false, |stage| {
            stage.surface.accessibility = true;
            stage.paint(1., &[]);
            let mut host = super::super::DesktopMeasurer::new(1.);
            let frames = stage.page.link_frames(0, &mut host).unwrap();
            assert!(matches!(frames.as_slice(), [None, Some(_)]), "{frames:?}");
        });
    }

    fn letters_of_page_text(source: &str, right_to_left: bool) -> (loom_bridge::PageLetters, String) {
        let mut found = None;
        super::super::content_tests::run(source, false, |stage| {
            stage.surface.right_to_left = right_to_left;
            stage.paint(1., &[]);
            let mut host = super::super::DesktopMeasurer::new(1.);
            let snapshot = stage.page.snapshot().unwrap();
            let at = snapshot.session.instances().iter()
                .position(|item| item.kind == loom_render::Kind::Text as u8).unwrap() as u32;
            let spot = snapshot.layout.text_spot(snapshot.session, at, Default::default()).unwrap().unwrap();
            let letters = host.at_spot(spot.clone(), snapshot.session, |laid, request| laid.page_letters(request)).unwrap();
            let text = spot.text.clone();
            let shown = stage.page.shown_text(at, &mut host).unwrap().unwrap();
            let ours: Vec<_> = letters.lines.iter().enumerate().flat_map(|(line, row)| {
                row.letters.iter().map(move |letter| (line, row.left + letter.left, letter.right - letter.left))
            }).collect();
            assert_eq!(ours.len(), shown.letters.len(), "{source}");
            for ((line, x, width), letter) in ours.into_iter().zip(&shown.letters) {
                assert_eq!(line, letter.line, "{source}");
                assert!((x - letter.frame.x).abs() < 0.01 && (width - letter.frame.width).abs() < 0.01, "{source} {x} {:?}", letter.frame);
            }
            found = Some((letters, text));
        });
        let (letters, text) = found.unwrap();
        for line in &letters.lines {
            let mut next = line.bytes.start;
            for letter in &line.letters {
                assert_eq!(letter.bytes.start, next, "{source}");
                assert!(text.get(letter.bytes.clone()).is_some() && letter.left <= letter.right, "{source}");
                next = letter.bytes.end;
            }
            assert_eq!(next, line.bytes.end, "{source}");
            assert!(line.y < line.middle && line.middle < line.y + line.height, "{source} {} {} {}", line.y, line.middle, line.height);
        }
        assert!(letters.lines.windows(2).all(|pair| pair[0].middle < pair[1].middle), "{source}");
        (letters, text)
    }

    #[test]
    fn page_letters_cover_every_line_of_a_plain_and_a_wrapped_text() {
        let (plain, _) = letters_of_page_text(r#"Text("one two")"#, false);
        assert_eq!((plain.lines.len(), plain.lines[0].letters.len()), (1, 7));
        assert!(plain.lines[0].letters.iter().all(|letter| !letter.backwards));
        assert_eq!(plain.lines[0].end_x, plain.lines[0].width);
        let (wrapped, text) = letters_of_page_text(r#"VStack { Text("alpha bravo gamma delta").lineLimit(5).frame(width: 70) }"#, false);
        assert!(wrapped.lines.len() > 1, "{}", wrapped.lines.len());
        assert_eq!(wrapped.lines.last().unwrap().bytes.end, text.len());
    }

    #[test]
    fn page_letters_keep_blank_lines_and_whole_emoji() {
        let (blank, _) = letters_of_page_text(r#"Text("one\n\nthree")"#, false);
        let bytes: Vec<_> = blank.lines.iter().map(|line| (line.bytes.start, line.bytes.end, line.letters.len())).collect();
        assert_eq!(bytes, [(0, 4, 4), (4, 5, 1), (5, 10, 5)]);
        let (emoji, text) = letters_of_page_text(r#"Text("a🇺🇸👨‍👩‍👧b")"#, false);
        let parts: Vec<_> = emoji.lines[0].letters.iter().map(|letter| &text[letter.bytes.clone()]).collect();
        assert_eq!(parts, ["a", "🇺🇸", "👨‍👩‍👧", "b"]);
    }

    #[test]
    fn page_letters_run_backwards_in_right_to_left_text() {
        let (hebrew, _) = letters_of_page_text(r#"Text("שלום עולם")"#, true);
        let letters = &hebrew.lines[0].letters;
        assert!(letters.iter().all(|letter| letter.backwards));
        assert!(letters.first().unwrap().left > letters.last().unwrap().left);
    }

    #[test]
    fn page_letters_start_after_a_first_line_indent() {
        let (indented, _) = letters_of_page_text(r#"VStack { Text("alpha bravo gamma delta").firstLineIndent(12).lineLimit(5).frame(width: 90) }"#, false);
        assert!(indented.lines.len() > 1);
        assert!((indented.lines[0].left - indented.lines[1].left - 12.).abs() < 0.01);
    }

    #[test]
    fn page_letters_leave_a_quote_header_out() {
        let (quoted, text) = letters_of_page_text(r#"Text(spans: [["text": "one", "quote": ["id": "a", "header": "First"]]])"#, false);
        assert_eq!(text, "one");
        assert_eq!(quoted.lines.len(), 1);
        assert!(quoted.lines[0].y > quoted.top + 10., "{} {}", quoted.lines[0].y, quoted.top);
    }

    #[test]
    fn a_repeated_quote_keeps_the_header_link_frames_after_it() {
        let source = r#"Text(spans: [
            ["text": "one", "quote": ["id": "a", "header": "First", "link": "first"]],
            ["text": "\nplain\n"],
            ["text": "two", "quote": ["id": "a", "header": "First", "link": "first"]],
            ["text": "\nplain\n"],
            ["text": "three", "quote": ["id": "b", "header": "Second", "link": "second"]]
        ])"#;
        super::super::content_tests::run(source, false, |stage| {
            stage.surface.accessibility = true;
            stage.paint(1., &[]);
            let mut host = super::super::DesktopMeasurer::new(1.);
            let frames = stage.page.link_frames(0, &mut host).unwrap();
            assert!(matches!(frames.as_slice(), [Some(a), Some(b)] if a.y < b.y), "{frames:?}");
        });
    }

    #[test]
    fn a_text_is_shaped_once_for_all_its_widths() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let text = "Plain text at 12:45 that wraps onto a few lines";
        let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
        let mut cache = Paragraphs::default();
        let first = clusters(&mut cache, text, &spans, false).unwrap();
        for width in [20., 90., 160., 300.] {
            rows(&mut cache, text, &spans, face, width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap();
        }
        assert!(Arc::ptr_eq(&first, &clusters(&mut cache, text, &spans, false).unwrap()));
    }

    #[test]
    fn a_last_line_whose_letters_fit_is_not_cut_for_the_held_spaces_after_them() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        for (visible, held) in
            [("one two", "   \u{a0} "), ("first\r\n \t\u{2116}5", " \u{a0}  \u{3000}  \u{a0}   "), ("ab\r\n \t\u{2116}5", " \u{a0}  \u{3000}  \u{a0}   ")]
        {
            let text = format!("{visible}{held}");
            let mut cache = Paragraphs::default();
            let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
            let last = visible.rsplit('\n').next().unwrap();
            let fits = cache.clusters(last, face, 0., true).unwrap().iter().map(|c| f64::from(c.advance)).sum::<f64>().max(28.) + 14.;
            let limit = visible.split('\n').count();
            for cut in [Cut::End, Cut::Middle, Cut::Start] {
                for flow in [Flow::Page(None), Flow::Drawn] {
                    let (lines, _, cut_width, narrowest, end) = rows(&mut cache, &text, &spans, face, fits, Inset::First(0.), limit, cut, flow).unwrap();
                    assert_eq!(
                        (lines.len(), lines.last().unwrap().cut.map(|c| c.start), cut_width, end as usize),
                        (limit, None, None, text.len()),
                        "{visible:?}"
                    );
                    assert!(narrowest <= fits);
                }
            }
        }
        let text = "ab\r\ncd \u{a0}  \u{3000}  \u{a0}   ";
        let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
        for cut in [Cut::Middle, Cut::Start] {
            for flow in [Flow::Page(None), Flow::Drawn] {
                let (lines, ..) = rows(&mut Paragraphs::default(), text, &spans, face, 60., Inset::First(0.), 1, cut, flow).unwrap();
                assert_eq!((lines.len(), lines[0].cut.map(|c| c.start), lines[0].bytes.count as usize), (1, None, text.len()));
            }
        }
    }

    #[test]
    fn blank_lines_after_the_last_line_still_cut_it() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let text = "one\r\n \u{a0} ";
        let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
        for flow in [Flow::Page(None), Flow::Drawn] {
            let (lines, _, _, _, end) = rows(&mut Paragraphs::default(), text, &spans, face, 200., Inset::First(0.), 1, Cut::End, flow).unwrap();
            assert!(lines[0].cut.is_some() && (end as usize) < text.len(), "{end}");
        }
    }

    #[test]
    fn a_line_as_wide_as_its_measured_width_does_not_break() {
        crate::desktop::text::tests::install_bundled();
        let mut cache = Paragraphs::default();
        for size in 9..=24 {
            for percent in 1..=100 {
                let source = format!("You will receive {percent}%.");
                let bold = 17..source.len() as u32 - 1;
                let parts = [(0..bold.start, 400.), (bold.clone(), 600.), (bold.end..bold.end + 1, 400.)];
                let face = |weight| Face { family: ".SystemUIFont", size: size as f32, weight, flags: 0, color: 255 };
                let spans = parts.map(|(bytes, weight)| Span {
                    bytes: range(bytes.start, bytes.end),
                    face: face(weight),
                    gap: 0.,
                    kern: 0.,
                    attachment: None,
                });
                let mut lines = |width| rows(&mut cache, &source, &spans, face(400.), width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap().0;
                let whole = lines(f64::INFINITY);
                let block = resources::ShapedText::prepare(&source, face(400.), &spans, &whole).unwrap();
                let width = block.measured_line(0, false).unwrap().width;
                assert_eq!(lines(width.ceil()).len(), 1, "{source} {size} {width:.9}");
            }
        }
    }

    #[test]
    fn joined_non_latin_text_backtracks_to_fit_ink() {
        joined_ink("شستصظطضر", 16., 6);
    }

    #[test]
    fn cyrillic_joined_text_backtracks_to_fit_ink() {
        joined_ink("ивет", 22., 3);
    }

    fn joined_ink(text: &str, size: f32, end: usize) {
        crate::desktop::text::tests::install_bundled();
        crate::desktop::text::system().unwrap().add_fonts(vec![
            include_bytes!("../../Devkit/gpui/fonts/IBMPlexSans-Regular.ttf").as_slice().into(),
        ]).unwrap();
        let mut cache = Paragraphs::default();
        for family in [".SystemUIFont", "IBM Plex Sans"] {
            for scale in 10..=20 {
                let face = Face { family, size: size * scale as f32 / 10., weight: 400., flags: 0, color: 255 };
                let spans = [Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None }];
                let cs = clusters(&mut cache, text, &spans, false).unwrap();
                let row = Row { bytes: range(0, cs[end - 1].end), cut: None };
                let block = resources::ShapedText::prepare(text, face, &spans, &[row]).unwrap();
                let ink = block.measured_line(0, false).unwrap().width;
                let advance = cs[..end].iter().map(|cluster| cluster.advance).sum::<f64>();
                let width = (ink.max(advance) + advance) / 2.;
                let expected = if ink > advance { end - 1 } else { end };
                assert_eq!(next(&cs, 0, width, false), end);
                assert_eq!(fit_joined(&mut cache, text, &spans, face, &cs, 0, end, width, Flow::Drawn, false).unwrap().0, expected);
                let (lines, ..) = rows(&mut cache, text, &spans, face, width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap();
                assert_eq!(lines[0].bytes.count, cs[expected - 1].end);
                if ink > advance {
                    return;
                }
            }
        }
        panic!("the fixture must expose ink beyond cluster advances");
    }

    #[test]
    fn a_text_without_letters_draws_one_empty_line() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let (plan, ..) = rows(&mut Paragraphs::default(), "", &[], face, 100., Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap();
        let block = resources::ShapedText::prepare("", face, &[], &plan).unwrap();
        let grid = loom_render::text::LineGrid::new(17., 2., 0.);
        let indent = loom_render::text::FirstLineIndent::new(0., 100., false);
        let mut widths = Vec::new();
        let measured = block.layout(&mut widths, 100., grid, indent, false).unwrap();
        let mut lines = Vec::new();
        measured.place([0.; 2], loom_render::runtime::Align::Start, false, &mut lines).unwrap();
        assert_eq!((plan.len(), lines.len()), (1, 1));
        assert_eq!((measured.size.width, measured.size.height), (0., grid.advance()));
    }

    #[test]
    fn text_reveal_bands_clip_multiline_text() {
        crate::desktop::text::tests::install_bundled();
        let source = "Hello world\nSecond line";
        let face = Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        let laid = plain(&mut Paragraphs::default(), source, face, 200., usize::MAX).unwrap();
        assert_eq!(laid.rows.len(), 2);
        let mut widths = Vec::new();
        let measured = laid.measured(&mut widths, 200.).unwrap();
        let frame = loom_render::Frame { x: 10., y: 20., width: 200., height: 48. };
        let mut bands = Vec::new();
        measured
            .bands([frame.x, frame.y], loom_render::runtime::Align::Start, false, &mut bands)
            .unwrap();
        let metrics = laid.line_metrics().unwrap();
        let leading = (laid.grid.advance() - laid.height).max(0.);
        let lines = laid.lines(&metrics, &bands);

        let none = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 0., to: 23., progress: 0.0 }, frame, leading)
            .unwrap();
        assert_eq!(none, Some(Vec::new()));

        let line1 = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 5., to: 5., progress: 1.0 }, frame, leading)
            .unwrap()
            .unwrap();
        assert_eq!(line1.len(), 1);
        assert_eq!(line1[0].x, 0.);
        assert_eq!(line1[0].y, 0.);
        assert!(line1[0].width > 0. && line1[0].width < frame.width);
        assert!(line1[0].height > 0. && line1[0].height < frame.height);

        let line2 = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 18., to: 18., progress: 1.0 }, frame, leading)
            .unwrap()
            .unwrap();
        assert_eq!(line2.len(), 2);
        assert_eq!(line2[0].x, 0.);
        assert_eq!(line2[0].y, 0.);
        assert_eq!(line2[0].width, frame.width);
        assert_eq!(line2[1].x, 0.);
        assert!((line2[1].y - line2[0].height).abs() < 1e-6);
        assert!(line2[1].width > 0. && line2[1].width < frame.width);
        assert!((line2[1].y + line2[1].height - frame.height).abs() < 1e-6);

        let full = lines
            .reveal_bands(source, loom_render::runtime::TextReveal { from: 0., to: 23., progress: 1.0 }, frame, leading)
            .unwrap();
        assert_eq!(full, None);
    }

    #[test]
    fn the_cluster_budget_includes_the_runs_and_resets_with_the_fonts() {
        let mut cache = ClusterCache::default();
        for letter in ["a", "b", "c", "d", "e"] {
            let text = letter.repeat(16_000);
            let key = cache.encode(&text, &[]).unwrap();
            let clusters: Arc<[Cluster]> = (1..=16_000).map(|end| Cluster { end, advance: 1., flags: ONE_UNIT }).collect();
            cache.insert(key, clusters.clone());
            assert!(Arc::ptr_eq(&cache.lookup(key).unwrap(), &clusters));
            let runs: usize = cache.items.iter().map(|item| size_of_val(item.clusters.as_ref())).sum();
            assert!(cache.key_bytes.len() + runs <= MAX_CLUSTER_STORAGE);
            assert_eq!(cache.storage, cache.key_bytes.len() + runs);
        }
        cache.sync(1);
        assert_eq!(cache.storage, 0);
        assert!(cache.items.is_empty());
    }

    #[test]
    fn truncated_line_uses_the_ink_at_the_last_fitting_cluster() {
        crate::desktop::text::tests::install_bundled();
        let font = Face {
            family: ".SystemUIFont",
            size: 14.,
            weight: 400.,
            flags: 0,
            color: 0x000000ff,
        };
        let source = "A longer green label across the page";
        let span = Span {
            bytes: range(0, 2),
            face: font,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let colored = Span {
            bytes: range(2, source.len() as u32),
            face: Face {
                color: 0x11aa00ff,
                ..font
            },
            ..span
        };
        let mut cache = Paragraphs::default();
        for cut in [Cut::End, Cut::Middle, Cut::Start] {
            let (plan, ink, width) =
                rows(&mut cache, source, &[span, colored], font, 90., Inset::First(0.), 1, cut, Flow::Drawn).map(|r| (r.0, r.1, r.2)).unwrap();
            assert!(plan[0].cut.is_some());
            assert_eq!(ink, colored.face.color);
            let hidden = plan[0].cut.unwrap();
            let mark = cache
                .clusters("…", font, 0., true)
                .unwrap()
                .iter()
                .map(|cluster| f64::from(cluster.advance))
                .sum::<f64>();
            let mut from = 0;
            let mut visible = mark;
            for cluster in clusters(&mut cache, source, &[span, colored], false).unwrap().iter() {
                if cluster.end <= hidden.start || from >= hidden.start + hidden.count {
                    visible += cluster.advance;
                }
                from = cluster.end;
            }
            if hidden.start + hidden.count < source.len() as u32 {
                let drawn = resources::ShapedText::prepare(source, font, &[span, colored], &plan[..1]).unwrap();
                visible = drawn.measured_line(0, false).unwrap().width;
            }
            assert_eq!(width, Some(visible));
        }
    }

    #[test]
    fn a_counter_wider_than_its_frame_keeps_its_letters_and_other_texts_are_cut() {
        use loom_render::{
            list::Trust,
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d040008001c436f756e746572207769646572207468616e20697473206672616d652bd7a2d791d7a8d799d7aa20d790d7a8d795d79bd79420d79ed794d79ed7a1d792d7a8d7aa20d7a9d79cd794024162076c656164696e670663656e74657208747261696c696e670a746f704c656164696e670000000401020101020301020201020000050300050001021b0003028300021c01030a000378000300040001021b0003021c01030a00037800100202270006030501050205032801010200011000022700060305040505050628010001020200010200050701030400000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut cache = Paragraphs::default();
        let mut lines = Vec::new();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let laid = lay(&mut cache, Flow::Drawn, &request, &mut theme, field, |_| Ok(()), |_, _| Ok(()))?;
                let mut widths = Vec::new();
                let width = laid.measured(&mut widths, request.inner.width)?.answer(true).size.width;
                let cut = laid.rows.iter().any(|row| row.cut.is_some());
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                let [line] = output.written_lines() else { panic!("{} lines", output.written_lines().len()) };
                let clip = output.current_clip().map(|clip| clip.width);
                lines.push((request.text.clone(), cut, width, f64::from(line.x) - request.inner.x, clip));
                Ok(())
            })
            .unwrap();
        assert_eq!(lines.len(), 18);
        for pair in lines.chunks(2) {
            let [(text, false, wide, left, None), (_, cut, narrow, x, _)] = pair else { panic!("{pair:?}") };
            assert!(*narrow <= 60., "{pair:?}");
            if text == "Ab" {
                assert_eq!((*cut, narrow, x), (false, wide, left));
            } else {
                assert!(*cut && *wide > 60. && (0. ..1.).contains(left), "{pair:?}");
            }
        }
    }

    #[test]
    fn a_text_with_several_faces_breaks_the_same_at_its_own_width() {
        crate::desktop::text::tests::install_bundled();
        let face = |weight, size| Face { family: ".SystemUIFont", size, weight, flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        for size in [11., 12., 13., 14.5] {
            for (text, bold) in [
                ("You will receive 90%.", 17..20),
                ("Bob can see this link and use it to invite new members to Design Chat.", 58..69),
            ] {
                let span = |bytes: std::ops::Range<usize>, weight| Span {
                    bytes: range(bytes.start as u32, bytes.end as u32),
                    face: face(weight, size),
                    gap: 0.,
                    kern: 0.,
                    attachment: None,
                };
                let spans = [span(0..bold.start, 400.), span(bold.clone(), 600.), span(bold.end..text.len(), 400.)];
                for width in [f64::INFINITY, 286., 346.] {
                    let mut plan = |width| {
                        rows(&mut cache, text, &spans, face(400., size), width, Inset::First(0.), usize::MAX, Cut::End, Flow::Drawn).unwrap()
                    };
                    let (lines, _, _, narrowest, _) = plan(width);
                    assert!(narrowest <= width);
                    let (again, _, _, same, _) = plan(narrowest.ceil());
                    assert_eq!(again.iter().map(|r| r.bytes).collect::<Vec<_>>(), lines.iter().map(|r| r.bytes).collect::<Vec<_>>());
                    assert_eq!(same, narrowest);
                    let (closer, ..) = plan(narrowest - 0.001);
                    assert!(closer.len() > lines.len() || closer[0].bytes != lines[0].bytes || closer[1].bytes != lines[1].bytes);
                }
            }
        }
    }

    #[test]
    fn an_indent_moves_only_the_first_line_from_the_side_where_the_text_starts() {
        use loom_render::{
            list::Trust,
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d040007002c6f6e652074776f20746872656520666f757220666976652073697820736576656e206569676874206e696e65076c656164696e670663656e74657208747261696c696e67076e61747572616c036f6e65000000020102000102020005030006000005011900031a1c01001b0101d800034e0a0003b80300100202270006020300030228010101001000022700060405020503050405052801000101030004000005061900031ad80003d8040a0003780000000202000502010003000202030400000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let edges = |right_to_left| {
            let surface = PageSurface { viewport: Size { width: 220., height: 400. }, right_to_left, ..PageSurface::default() };
            let mut measure = super::super::DesktopMeasurer::new(1.);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut cache = Paragraphs::default();
            let mut texts = Vec::new();
            PageText::default()
                .prepare_layers(&snapshot, |_, field, request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    let (block, _) = shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                    let place = |line: &loom_render::list::TextLine| {
                        let left = f64::from(line.x) - request.inner.x;
                        Ok([left, left + block.measured_line(line.line, false)?.width])
                    };
                    let lines = output.written_lines().iter().map(place).collect::<Result<Vec<_>, Error>>()?;
                    texts.push((lines, output.current_clip().map(|clip| [clip.x - request.inner.x, clip.width])));
                    Ok(())
                })
                .unwrap();
            texts
        };
        let [left, right] = [edges(false), edges(true)];
        assert_eq!((left.len(), right.len()), (9, 9));
        let starts = |text: &(Vec<[f64; 2]>, _)| text.0.iter().map(|line| line[0]).collect::<Vec<_>>();
        for texts in [&left[..2], &left[6..8], &right[6..8]] {
            assert_eq!([starts(&texts[0]), starts(&texts[1])], [vec![39., 0.], vec![39.]]);
        }
        for (_, end) in left[4..6].iter().flat_map(|text| &text.0).map(|line| (line[0], line[1])) {
            assert!((219. ..=220.).contains(&end), "{end}");
        }
        for (a, b) in left[..6].iter().zip(&right) {
            assert_eq!(a.0.len(), b.0.len());
            for (a, b) in a.0.iter().zip(&b.0) {
                assert!((a[0] + b[1] - 220.).abs() <= 1. && (a[1] + b[0] - 220.).abs() <= 1., "{a:?} {b:?}");
            }
        }
        assert_eq!(starts(&left[8])[0], 59.);
        assert_eq!(left[8].1, Some([-2., 64.]));
    }

    #[test]
    fn a_page_text_breaks_the_same_at_its_own_width() {
        crate::desktop::text::tests::install_bundled();
        let words = ["office", "Привет", "мир", "שלום", "עולם", "محمد", "عبد", "漢字", "日本語", "测试", "👨\u{200d}👩\u{200d}👧", "😀", "ete", "cafe\u{301}", "12:45", "...", "supercalifragilistic", "\n"];
        let mut cache = Paragraphs::default();
        let mut dice = 7_u64;
        let mut roll = |most: usize| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) as usize % most
        };
        let mut wrong = Vec::new();
        for _ in 0..6000 {
            let text = (0..=roll(8)).map(|_| words[roll(words.len())]).collect::<Vec<_>>().join([" ", " ", ""][roll(3)]);
            let face = |weight| Face { family: ".SystemUIFont", size: 14., weight, flags: 0, color: 255 };
            let middle = text.char_indices().nth(roll(text.chars().count())).unwrap().0;
            let span = |start: usize, end: usize, weight| Span { bytes: range(start as u32, end as u32), face: face(weight), gap: 0., kern: 0., attachment: None };
            let mut spans = vec![span(0, middle, 700.), span(middle, text.len(), 400.)];
            if roll(2) == 0 { spans = vec![span(0, text.len(), 700.)]; }
            spans.retain(|span| span.bytes.count > 0);
            let width = 30. + roll(200) as f64;
            let limit = [usize::MAX, 2][roll(2)];
            let mut plan = |width| {
                let (lines, _, cut, narrowest, _) = rows(&mut cache, &text, &spans, spans[0].face, width, Inset::First(0.), limit, Cut::End, Flow::Page(None)).unwrap();
                (lines.iter().map(|row| row.bytes).collect::<Vec<_>>(), narrowest.max(cut.unwrap_or(0.)).ceil())
            };
            let (lines, own) = plan(width);
            assert!(own <= width);
            if own > 0. && plan(own).0 != lines { wrong.push((text.clone(), width, own, spans.len(), limit)); }
        }
        assert!(wrong.is_empty(), "{} {:?}", wrong.len(), &wrong[..wrong.len().min(8)]);
    }

    #[test]
    fn an_indented_text_breaks_the_same_at_its_own_width() {
        crate::desktop::text::tests::install_bundled();
        let text = "one two three four, https://example.com/a-long-link five six seven";
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
        let mut cache = Paragraphs::default();
        let mut plan = |width, indent| {
            let (lines, _, _, narrowest, _) = rows(&mut cache, text, &[span], face, width, Inset::First(indent), usize::MAX, Cut::End, Flow::Drawn).unwrap();
            (lines.iter().map(|row| row.bytes).collect::<Vec<_>>(), narrowest)
        };
        let mut moved = 0;
        for width in (60..=420).step_by(3).map(f64::from) {
            let (lines, narrowest) = plan(width, 39.);
            assert!(narrowest <= width);
            assert_eq!(plan(narrowest.ceil(), 39.).0, lines, "{width}");
            assert_eq!(plan(width - 39., 0.).0[0], lines[0], "{width}");
            moved += usize::from(plan(width, 0.).0 != lines);
        }
        assert!(moved > 60, "{moved}");
    }

    #[test]
    fn a_text_whose_rest_fits_its_last_line_is_not_cut() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        let text = "one two\nthree\nfour  \n";
        let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
        let plan = |cache: &mut Paragraphs, width, limit, cut| {
            let (rows, _, ink, narrowest, end) = rows(cache, text, &[span], face, width, Inset::First(0.), limit, cut, Flow::Drawn).unwrap();
            (rows, ink, narrowest, end)
        };
        for cut in [Cut::Middle, Cut::Start] {
            let (lines, ink, narrowest, end) = plan(&mut cache, 200., 2, cut);
            assert_eq!((lines[1].bytes, lines[1].cut, ink, end), (range(8, text.len() as u32 - 1), None, None, 14));
            let (lines, ink, ..) = plan(&mut cache, narrowest, 2, cut);
            let hidden = lines[1].cut.unwrap();
            assert!(hidden.start + hidden.count < text.len() as u32 - 3 && ink.unwrap() <= narrowest);
            assert!(plan(&mut cache, narrowest + 0.01, 2, cut).0[1].cut.is_none());
        }
        let (lines, ..) = plan(&mut cache, 200., 2, Cut::End);
        assert_eq!(lines[1].cut, Some(range(13, 13)));
        for cut in [Cut::Middle, Cut::Start] {
            let (lines, ink, ..) = plan(&mut cache, 50., 1, cut);
            let hidden = lines[0].cut.unwrap();
            let kept = [&text[..hidden.start as usize], &text[(hidden.start + hidden.count) as usize..]];
            assert!(kept[1].ends_with(" \n"));
            let shown = format!("{}…{}", kept[0], kept[1].trim_end());
            let drawn: f64 = cache.clusters(&shown, face, 0., false).unwrap().iter().map(|c| f64::from(c.advance)).sum();
            assert!((ink.unwrap() - drawn).abs() < 0.01, "{shown}");
        }
    }

    #[test]
    fn a_tab_takes_only_the_room_up_to_its_stop() {
        crate::desktop::text::tests::install_bundled();
        let face = Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let mut cache = Paragraphs::default();
        for text in ["a\tb", "\tif a {", "func\tmain\t\tend", "one two\tthree   four\tfive"] {
            let span = Span { bytes: range(0, text.len() as u32), face, gap: 0., kern: 0., attachment: None };
            let mut plan = |width, limit, cut| rows(&mut cache, text, &[span], face, width, Inset::First(0.), limit, cut, Flow::Drawn).unwrap();
            let (whole, _, _, narrowest, _) = plan(f64::INFINITY, usize::MAX, Cut::End);
            let drawn = |lines: &[Row]| {
                let block = resources::ShapedText::prepare(text, face, &[span], lines).unwrap();
                block.measured_line(0, false).unwrap().width
            };
            assert!((drawn(&whole) - narrowest).abs() < 0.01, "{text:?}");
            assert_eq!(plan(narrowest.ceil(), usize::MAX, Cut::End).0.len(), 1, "{text:?}");
            let (cut, _, width, ..) = plan(narrowest - 8., 1, Cut::End);
            assert!(cut[0].cut.is_some() && width.is_some_and(|width| width <= narrowest - 8.), "{text:?}");
            assert!((drawn(&cut) - width.unwrap()).abs() < 0.01, "{text:?}");
        }
    }

    #[test]
    fn a_picture_in_a_text_keeps_the_fraction_of_the_text() {
        let frame = loom_render::Frame { x: 3.7, y: -8.2, width: 13., height: 13. };
        let base = [10.5, 20.25];
        let place = |scale| {
            let frame = settled(frame, base, scale);
            [frame.x, frame.y]
        };
        assert_eq!(place(Some(1.)), [13.5, 11.25]);
        assert_eq!(place(Some(2.)), [14., 11.75]);
        assert_eq!(place(None), [3.7 + 10.5, -8.2 + 20.25]);
    }

    #[test]
    fn a_picture_in_a_text_stands_by_the_height_of_its_line() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600130004746578740341622005696d6167650473746172012a032063640473697a65010a0263640a6261636b67726f756e6405626164676506616363656e74023132132061206c696e652074686174206973206375740e20686572650a616e642068657265016104636c6970076c656164696e67050101020301020701040a0b0701030307010000000000080300037d00060308000502080105040505080005061900031a0a00039003000300037d000603080005020801050405050802032c05061900031a0a00039003000300037d000604080005020801050405050802032c0508080005091900031a0a00039003000300047d0006040803050c02031a050d08040504031a05050802031a050e0802033c050f1900032c1b0003020a0003b401000300037d0006030801050405050802032c0508080005101900031a0a000328000300037d0006030801050405050802032c0508080005101900031a0a000318000300057d0006030801050405050802032c0508080005101900031a8b0005111b0003020a0003180000000201000300020005120700010203040506070000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let star = ImageAsset { handle: 1, size: Size { width: 16., height: 16. }, tint: None, time: 0., grows: 1., viewport: None };
        let mut cache = Paragraphs::default();
        let (mut tops, mut badges) = (Vec::new(), Vec::new());
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let resolve = |batch: &mut PageImages| batch.answer_inline(|_| Ok(Some(ImageAsset { ..star }))).map(|_| ());
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                let [picture] = output.written_pictures() else { panic!("{}", request.text) };
                tops.push(picture.image.y - f64::from(output.written_lines()[0].baseline));
                badges.extend(output.written_backgrounds().iter().map(|badge| badge.frame.height));
                Ok(())
            })
            .unwrap();
        let line = |size| {
            let metrics = Face { family: ".SystemUIFont", size, weight: 400., flags: 0, color: 255 }.metrics().unwrap();
            (f64::from(metrics.ascent), f64::from(metrics.descent))
        };
        let top = |size| {
            let (ascent, descent) = line(size);
            ((-ascent).floor() + (ascent + descent).ceil() / 2. + 1. - star.size.height / 2.).floor()
        };
        assert_eq!(tops, [top(13.), top(22.), top(22.), top(22.), top(22.), top(13.), top(13.)]);
        assert_eq!(badges, [line(22.).0 + line(22.).1 + 2.]);
    }

    extern "C" fn two_emoji(_: safer_ffi::prelude::char_p::Raw, generation: u64, _: super::super::desktop_text::PageTextImageRequest) {
        use super::super::desktop_text::PageTextImage;
        if generation == 3 {
            super::super::desktop_text::loom_host_page_text_images(
                60.,
                20.,
                0,
                safer_ffi::c!("emoji:one\nemoji:two").into(),
                [
                    PageTextImage { x: 30., width: 20., height: 20., in_line: true, ..Default::default() },
                    PageTextImage { x: 5., y: 2., width: 10., height: 10., in_line: true, covered: true, ..Default::default() },
                ][..].into(),
            );
        }
    }

    #[test]
    fn an_emoji_of_a_registered_text_of_the_host_is_drawn_where_the_host_laid_it() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let draw = |hex: &str, known: bool, uncovered: f64| {
            let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let surface = PageSurface { viewport: Size { width: 200., height: 100. }, ..PageSurface::default() };
            let mut measure = super::super::DesktopMeasurer::new(1.);
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            super::super::desktop_text::loom_host_page_text_images_source(known.then_some(two_emoji));
            let (mut asked, mut drawn, mut cache) = (Vec::new(), Vec::new(), Paragraphs::default());
            PageText::default()
                .prepare_layers(&snapshot, |_, field, mut request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    request.uncovered = uncovered;
                    let mut resolve = |batch: &mut PageImages| {
                        batch
                            .answer_inline(|request| {
                                let handle = if request.name == "emoji:one" { 1 } else { 2 };
                                asked.push((request.name.to_string(), request.inline_emoji));
                                let size = Size { width: 16., height: 16. };
                                Ok(Some(ImageAsset { handle, size, tint: None, time: 0., grows: 1., viewport: None }))
                            })
                            .map(|_| ())
                    };
                    shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), &mut resolve, |_, _| Ok(()))?;
                    let mut cache = super::super::desktop_text::HostImageCache::default();
                    let images = cache.inline(&request, 1.);
                    super::host_media(images, &request, output, &mut Vec::new(), resolve)?;
                    drawn.extend(output.written_pictures().iter().map(|picture| (picture.handle, picture.image, picture.opacity)));
                    Ok(())
                })
                .unwrap();
            super::super::desktop_text::loom_host_page_text_images_source(None);
            (asked, drawn)
        };
        // VStack(alignment: "leading") { Text(spans: [["text": "*", "host": "label", "gen": 3]]).frame(width: 60, height: 20) }.fillWidth().fillHeight()
        let host = "4c4f4f4d060008000367656e04686f73740474657874056c6162656c012a076c656164696e6708696e66696e69747901030102030000000000020300037d00060108000306050405050a0003780b00032800000003020005060d0005070f0005070100010000070000";
        // the same text with "gen": 4
        let old = "4c4f4f4d060008000367656e04686f73740474657874056c6162656c012a076c656164696e6708696e66696e69747901030102030000000000020300037d00060108000308050405050a0003780b00032800000003020005060d0005070f0005070100010000070000";
        // the same text without "host" and "gen"
        let plain = "4c4f4f4d060005000474657874012a076c656164696e6708696e66696e6974790101010000000000020300037d000601080005020a0003780b00032800000003020005030d0005040f0005040100010000070000";
        for uncovered in [1., 0.5, 0.] {
            let (asked, drawn) = draw(host, true, uncovered);
            assert_eq!(asked, [("emoji:one".to_owned(), true), ("emoji:two".to_owned(), true)]);
            let shown = drawn.iter().map(|&(handle, frame, opacity)| (handle, [frame.x, frame.y, frame.width, frame.height], opacity)).collect::<Vec<_>>();
            let both = [(1, [30., 40., 20., 20.], 1.), (2, [5., 42., 10., 10.], uncovered as f32)];
            assert_eq!(shown, both[..1 + usize::from(uncovered > 0.)], "a spoiler over the emoji decides how much of it shows");
        }
        let (asked, drawn) = draw(old, true, 1.);
        assert!(asked.is_empty() && drawn.is_empty(), "an old generation of the text shows no emoji");
        let (asked, drawn) = draw(host, false, 1.);
        assert!(asked.is_empty() && drawn.is_empty(), "a host that is not asked shows none");
        let (asked, drawn) = draw(plain, true, 1.);
        assert!(asked.is_empty() && drawn.is_empty(), "a text of the page asks nobody");
    }

    #[test]
    fn an_emoji_in_a_text_is_asked_with_the_frame_it_is_drawn_in() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600120004746578740341622005656d6f6a6909656d6f6a693a6f6e65012a042063642005696d616765047374617204206566200473697a6509656d6f6a693a74776f022a2a142061206c696e65207468617420697320637574200a656d6f6a693a676f6e651520696e20746865206d6964646c65206f6620697420066d6964646c65076c656164696e6704010102030102070103030a010000000000030300037d0006060800050208010504050508000506080205080505080005090803050b032c050c1900031a0a00039003000300057d0006050801050405050800050d0801050e05050800050f0801050b05051900031a8b0005101b0003020a0003b401000000020100030002000511020001020000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let names = ["star", "emoji:one", "emoji:two", "emoji:gone"];
        let (mut asked, mut drawn) = (Vec::new(), Vec::new());
        let mut cache = Paragraphs::default();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let resolve = |batch: &mut PageImages| {
                    batch
                        .answer_inline(|request| {
                            let handle = names.iter().position(|name| *name == request.name).unwrap() as u32;
                            asked.push((handle, request.mode.to_string(), request.shape.frame));
                            let size = Size { width: 16., height: 16. };
                            Ok(Some(ImageAsset { handle, size, tint: Some(handle), time: 0., grows: 1., viewport: None }))
                        })
                        .map(|_| ())
                };
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                drawn.extend(output.written_pictures().iter().map(|picture| (picture.handle, picture.tint, picture.image)));
                Ok(())
            })
            .unwrap();
        let emoji: Vec<_> = asked.into_iter().filter(|request| request.0 != 0).collect();
        let shown: Vec<_> = drawn
            .iter()
            .filter(|picture| picture.0 != 0)
            .map(|(handle, _, frame)| (*handle, "stretch".to_owned(), *frame))
            .collect();
        assert_eq!(emoji, shown);
        assert!(emoji[1].2.width > emoji[0].2.width);
        assert_eq!(drawn.iter().map(|picture| picture.0).collect::<Vec<_>>(), [0, 1, 2, 1, 2]);
        assert!(drawn.iter().all(|picture| picture.1 == Some(picture.0)));
    }

    #[test]
    fn a_picture_in_a_text_stands_at_whole_points_wherever_its_line_starts() {
        use loom_render::{
            list::Trust,
            page_images::{ImageAsset, PageImages},
            page_text::PageText,
            runtime::{Align, Page, PageSurface, Size},
        };
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d0600090004746578740341622005696d6167650473746172012a042063642005656d6f6a6909656d6f6a693a6f6e650301010203010207010000000000010300037d00060408000502080105040505080005060802050805051900031a0a0003900300000000070000";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = PageSurface { viewport: Size { width: 300., height: 400. }, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let star = ImageAsset { handle: 1, size: Size { width: 16., height: 16. }, tint: None, time: 0., grows: 1., viewport: None };
        let mut cache = Paragraphs::default();
        let mut plain = None;
        PageText::default()
            .prepare_layers(&snapshot, |_, _, mut request, output| {
                let mut theme = snapshot.layout.theme.clone();
                request.inner.width = 201.5;
                for (alignment, smooth) in [(Align::Start, false), (Align::Center, false), (Align::Center, true), (Align::End, false)] {
                    (request.alignment, request.smooth_fonts) = (alignment, smooth);
                    for step in 0..60 {
                        [request.inner.x, request.inner.y] = [f64::from(step) / 4., f64::from(step) * 0.7];
                        let known = output.written_pictures().len();
                        let resolve = |batch: &mut PageImages| batch.answer_inline(|_| Ok(Some(ImageAsset { ..star }))).map(|_| ());
                        shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, None, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
                        let lead = (f64::from(output.written_lines().last().unwrap().x) - request.inner.x).floor();
                        let places: Vec<_> = output.written_pictures()[known..]
                            .iter()
                            .map(|picture| [picture.image.x - request.inner.x - lead, picture.image.y - request.inner.y])
                            .map(|place| place.map(|at| (at * 1000.).round()))
                            .collect();
                        assert_eq!(places.len(), 2);
                        assert_eq!(&places, plain.get_or_insert_with(|| places.clone()), "{alignment:?} {smooth} {step}");
                    }
                }
                Ok(())
            })
            .unwrap();
        assert!(plain.is_some());
    }

    #[test]
    fn rtl_newlines_and_cut_positions_use_utf8_boundaries() {
        crate::desktop::text::tests::install_bundled();
        let face = Face {
            family: ".SystemUIFont",
            size: 14.,
            weight: 400.,
            flags: 0,
            color: 0xffffffff,
        };
        let text = "אב\n\nabcdef xyz";
        let spans = [Span {
            bytes: range(0, text.len() as u32),
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        }];
        let mut cache = Paragraphs::default();
        let (plan, ..) = rows(&mut cache, text, &spans, face, 500., Inset::First(0.), 10, Cut::End, Flow::Drawn).unwrap();
        let pieces: Vec<_> = plan
            .iter()
            .map(|r| std::str::from_utf8(r.bytes.slice(text.as_bytes()).unwrap()).unwrap())
            .collect();
        assert_eq!(pieces, ["אב", "", "abcdef xyz"]);
        for cut in [Cut::End, Cut::Start, Cut::Middle, Cut::Clip] {
            let (plan, ..) = rows(&mut cache, text, &spans, face, 36., Inset::First(0.), 1, cut, Flow::Drawn).unwrap();
            assert_eq!(plan.len(), 1);
            assert_eq!(plan[0].cut.is_some(), cut != Cut::Clip);
            if let Some(hidden) = plan[0].cut {
                assert!(std::str::from_utf8(hidden.slice(text.as_bytes()).unwrap()).is_ok());
            }
        }
    }
}

fn secure_dot_byte(row_start: u32, byte: u32) -> u32 {
    row_start + byte
}

#[cfg(test)]
mod secure_dot_tests {
    use super::secure_dot_byte;

    #[test]
    fn wrapped_rows_use_absolute_text_offsets() {
        assert_eq!(secure_dot_byte(0, 0), 0);
        assert_eq!(secure_dot_byte(12, 0), 12);
        assert_eq!(secure_dot_byte(12, 3), 15);
    }
}

pub(super) fn host_media(
    images: Option<&super::desktop_text::HostImages>,
    request: &loom_render::page_text::TextRequest<'_>,
    output: &mut loom_render::page_text::TextOutput<'_>,
    mounted: &mut Vec<super::desktop_text::InlineMedia>,
    mut resolve: impl FnMut(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
) -> Result<bool, Error> {
    if let Some(held) = images.filter(|held| !held.items.is_empty()) {
        let room = (request.inner.width - held.size[0]).max(0.);
        let lead = match request.alignment {
            loom_render::runtime::Align::Center => room / 2.,
            loom_render::runtime::Align::End => room,
            _ => 0.,
        };
        let origin = [
            request.inner.x + lead.round(),
            request.inner.y + ((request.inner.height - held.size[1]) / 2.).max(0.).round(),
        ];
        let ink = held.tint.unwrap_or_else(|| loom_render::runtime::packed(request.color, 1.));
        let (mut pictures, requests): (Vec<_>, Vec<_>) = held.items.iter().map(|(name, frame, covered)| {
            let frame = loom_render::Frame { x: origin[0] + frame.x, y: origin[1] + frame.y, ..*frame };
            let picture = loom_render::list::Picture {
                handle: 0, time: 0., shape: loom_render::list::BoxShape { frame, ..Default::default() },
                image: frame, tint: None, opacity: if *covered { request.uncovered as f32 } else { 1. }, grows: 1.,
            };
            (picture, super::desktop_text::host_emoji_request(request, name, frame, ink))
        }).unzip();
        super::desktop_text::InlineMedia::resolve(mounted, request, ink, &mut pictures, requests, &mut resolve, output)?;
        return Ok(true);
    }
    Ok(false)
}
