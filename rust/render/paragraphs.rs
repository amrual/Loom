use super::{Error, Face, Span, TableRange, text, valid_face};
use loom_render::text::{editor, line_fit::Reading};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicUsize, Ordering},
};
pub use text::LoomTextCluster as Cluster;

const CAPACITY: usize = 1024;
const BYTE_LIMIT: usize = 4 << 20;
const SWIFT_CLUSTER_STRIDE: usize = 32;
const MAX_FAMILY_KEY: usize = 8192;

#[derive(Default)]
struct FastHash(u64);

impl FastHash {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let (head, tail) = bytes.split_at(8);
            self.mix(u64::from_le_bytes(head.try_into().unwrap()));
            bytes = tail;
        }
        if bytes.len() >= 4 {
            let (head, tail) = bytes.split_at(4);
            self.mix(u64::from(u32::from_le_bytes(head.try_into().unwrap())));
            bytes = tail;
        }
        for &b in bytes {
            self.mix(u64::from(b));
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Style {
    size: u32,
    weight: u32,
    flags: u32,
    kern: u32,
}

impl Style {
    fn new(face: Face<'_>, kern: f32) -> Self {
        Self {
            size: face.size.to_bits(),
            weight: face.weight.to_bits(),
            flags: face.flags,
            kern: kern.to_bits(),
        }
    }
}

struct Entry {
    family: Rc<[u8]>,
    style: Style,
    source: Rc<str>,
    clusters: Rc<[Cluster]>,
}

impl Entry {
    #[inline]
    fn matches(&self, family: &[u8], style: Style, source: &str) -> bool {
        self.style == style && self.source.as_ref() == source && self.family.as_ref() == family
    }
}

enum Bucket {
    One(Entry),
    Many(Vec<Entry>),
}

fn entry_hash(family: &[u8], style: Style, source: &str) -> u64 {
    let mut hasher = FastHash::default();
    style.hash(&mut hasher);
    family.len().hash(&mut hasher);
    hasher.write(family);
    source.len().hash(&mut hasher);
    hasher.write(source.as_bytes());
    hasher.finish()
}

#[derive(Default)]
struct Generation {
    entries: HashMap<u64, Bucket, BuildHasherDefault<FastHash>>,
    bytes: usize,
    count: usize,
    latest: HashMap<u64, u64, BuildHasherDefault<FastHash>>,
}

impl Generation {
    fn get_bytes(
        &self,
        hash: u64,
        family: &[u8],
        style: Style,
        source: &str,
    ) -> Option<(&Rc<[u8]>, &Rc<str>, &Rc<[Cluster]>)> {
        match self.entries.get(&hash)? {
            Bucket::One(entry) => entry
                .matches(family, style, source)
                .then_some((&entry.family, &entry.source, &entry.clusters)),
            Bucket::Many(list) => list
                .iter()
                .find(|entry| entry.matches(family, style, source))
                .map(|entry| (&entry.family, &entry.source, &entry.clusters)),
        }
    }

    #[cfg(test)]
    fn get(&self, family: &str, style: Style, source: &str) -> Option<(&Rc<str>, &Rc<[Cluster]>)> {
        let family = family.as_bytes();
        let hash = entry_hash(family, style, source);
        let (_, source, clusters) = self.get_bytes(hash, family, style, source)?;
        Some((source, clusters))
    }

    fn insert(
        &mut self,
        hash: u64,
        family: Rc<[u8]>,
        style: Style,
        source: Rc<str>,
        clusters: Rc<[Cluster]>,
        cost: usize,
    ) {
        if source.len() >= GROWABLE {
            self.latest.insert(head_hash(&family, style, &source), hash);
        }
        let next = Entry {
            family,
            style,
            source,
            clusters,
        };
        match self.entries.entry(hash) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Bucket::One(next));
                self.count += 1;
                self.bytes += cost;
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => match slot.get_mut() {
                Bucket::One(existing) => {
                    if existing.matches(&next.family, next.style, &next.source) {
                        *existing = next;
                    } else {
                        let prev = std::mem::replace(existing, next);
                        let cur = std::mem::replace(slot.get_mut(), Bucket::Many(Vec::new()));
                        if let (Bucket::One(cur), Bucket::Many(list)) = (cur, slot.get_mut()) {
                            list.push(prev);
                            list.push(cur);
                        }
                        self.count += 1;
                        self.bytes += cost;
                    }
                }
                Bucket::Many(list) => {
                    if let Some(existing) = list
                        .iter_mut()
                        .find(|entry| entry.matches(&next.family, next.style, &next.source))
                    {
                        *existing = next;
                    } else {
                        list.push(next);
                        self.count += 1;
                        self.bytes += cost;
                    }
                }
            },
        }
    }
}

const GROWABLE: usize = 96;
const SEAM_REACH: usize = 512;

fn head_hash(family: &[u8], style: Style, source: &str) -> u64 {
    let face = family.split(|&byte| byte == 0).next().unwrap_or_default();
    let mut hasher = FastHash::default();
    style.hash(&mut hasher);
    hasher.write(face);
    hasher.write(&source.as_bytes()[..GROWABLE.min(source.len())]);
    hasher.finish()
}

fn shared_prefix(old: &str, new: &str) -> usize {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let same = |(a, b): &(&[u8], &[u8])| a == b;
    let whole = a.chunks_exact(64).zip(b.chunks_exact(64)).take_while(|(a, b)| same(&(a, b))).count() * 64;
    let mut shared = whole + a[whole..].iter().zip(&b[whole..]).take_while(|(a, b)| a == b).count();
    while !new.is_char_boundary(shared) {
        shared -= 1;
    }
    shared
}

fn seams(source: &str, shared: usize) -> Option<(usize, usize)> {
    let mut from = shared.saturating_sub(SEAM_REACH);
    while !source.is_char_boundary(from) {
        from += 1;
    }
    let units: Vec<u16> = source[from..shared].encode_utf16().collect();
    let last = loom_render::text::word_seam(&units, units.len())?;
    let kept = loom_render::text::word_seam(&units, last)?;
    let context = loom_render::text::word_seam(&units, kept)?;
    let mut at = 0;
    let mut bytes = [None; 2];
    for (byte, letter) in source[from..shared].char_indices() {
        if at == context {
            bytes[0] = Some(from + byte);
        }
        if at == kept {
            bytes[1] = Some(from + byte);
        }
        at += letter.len_utf16();
    }
    bytes[0].zip(bytes[1])
}

fn reads_alike(source: &str, from: usize) -> bool {
    use unicode_bidi::BidiClass::{AL, FSI, L, LRE, LRI, LRO, PDF, PDI, R, RLE, RLI, RLO};
    let classes = || source.chars().map(unicode_bidi::bidi_class);
    if classes().any(|class| matches!(class, LRE | RLE | LRO | RLO | PDF | LRI | RLI | FSI | PDI)) {
        return false;
    }
    if !classes().any(|class| matches!(class, R | AL)) {
        return true;
    }
    let strong = |letter| match unicode_bidi::bidi_class(letter) {
        L => Some(false),
        R | AL => Some(true),
        _ => None,
    };
    let paragraph = source[..from].rfind('\n').map_or(0, |at| at + 1);
    let base = source[paragraph..].chars().find_map(strong);
    source[from..].chars().next().and_then(strong).is_some_and(|first| Some(first) == base)
}

fn grown(old: Option<&Entry>, source: &str, alike: impl Fn(&[u8], usize) -> bool, tail: impl FnOnce(usize) -> Rc<[Cluster]>) -> Option<Rc<[Cluster]>> {
    let old = old.filter(|_| !source.contains('\t'))?;
    let (from, seam) = seams(source, shared_prefix(&old.source, source))?;
    if from < GROWABLE / 2 || !alike(&old.family, seam) || !reads_alike(source, from) {
        return None;
    }
    let start = source[..from].encode_utf16().count() as u32;
    let kept = start + source[from..seam].encode_utf16().count() as u32;
    let made = tail(from);
    let head = old.clusters.partition_point(|cluster| cluster.start < kept);
    let next = made.partition_point(|cluster| cluster.start < kept - start);
    if old.clusters.get(head)?.start != kept || made.get(next)?.start != kept - start {
        return None;
    }
    let mut clusters = Vec::with_capacity(head + made.len() - next);
    clusters.extend_from_slice(&old.clusters[..head]);
    append(&mut clusters, &made[next..], start);
    Some(clusters.into())
}

fn faces(blob: &[u8]) -> impl Iterator<Item = (&[u8], usize, &[u8])> {
    let mut rest = blob;
    std::iter::from_fn(move || {
        let name = rest.iter().position(|&byte| byte == 0)?;
        let record = rest.get(name + 1..name + 13)?;
        let found = (&rest[..name], u32::from_le_bytes(record[..4].try_into().ok()?) as usize, &record[4..]);
        rest = &rest[name + 13..];
        Some(found)
    })
}

fn alike_before(old: &[u8], new: &[u8], seam: usize) -> bool {
    let mut old = faces(old);
    for (name, end, look) in faces(new) {
        let Some((known, known_end, known_look)) = old.next() else { return false };
        if name != known || look != known_look || end.min(seam) != known_end.min(seam) {
            return false;
        }
        if end >= seam {
            return true;
        }
    }
    false
}

pub struct Paragraphs {
    known: Generation,
    kept: Generation,
    limit: usize,
    scratch: Vec<u8>,
}

impl Default for Paragraphs {
    fn default() -> Self {
        Self {
            known: Generation::default(),
            kept: Generation::default(),
            limit: BYTE_LIMIT,
            scratch: Vec::new(),
        }
    }
}

impl Paragraphs {
    #[cfg(test)]
    pub fn holds(&self, part: &str) -> bool {
        [&self.known, &self.kept]
            .into_iter()
            .flat_map(|generation| generation.entries.values())
            .flat_map(|bucket| match bucket {
                Bucket::One(entry) => std::slice::from_ref(entry),
                Bucket::Many(entries) => entries,
            })
            .any(|entry| entry.source.contains(part))
    }

    fn lookup_bytes(&mut self, source: &str, family: &[u8], style: Style, remember: bool, make: impl FnOnce(Option<&Entry>) -> Rc<[Cluster]>) -> Rc<[Cluster]> {
        let hash = entry_hash(family, style, source);
        if let Some((_, _, hit)) = self.known.get_bytes(hash, family, style, source) {
            return hit.clone();
        }
        let kept = self.kept.get_bytes(hash, family, style, source);
        let made = match kept {
            Some((_, _, hit)) => hit.clone(),
            None => make(self.shorter(source, family, style)),
        };
        let cost = source.len() + made.len() * SWIFT_CLUSTER_STRIDE;
        if !remember || cost > self.limit || family.len() > MAX_FAMILY_KEY {
            return made;
        }
        let (fam_key, src_key) = kept.map_or_else(
            || (Rc::from(family), Rc::from(source)),
            |(f, s, _)| (f.clone(), s.clone()),
        );
        if self.known.count >= CAPACITY || self.known.bytes > self.limit - cost {
            self.kept = std::mem::take(&mut self.known);
        }
        self.known
            .insert(hash, fam_key, style, src_key, made.clone(), cost);
        made
    }

    fn shorter(&self, source: &str, family: &[u8], style: Style) -> Option<&Entry> {
        if source.len() < GROWABLE {
            return None;
        }
        let head = head_hash(family, style, source);
        [&self.known, &self.kept].into_iter().find_map(|generation| {
            let entries = match generation.entries.get(generation.latest.get(&head)?)? {
                Bucket::One(entry) => std::slice::from_ref(entry),
                Bucket::Many(entries) => entries,
            };
            entries.iter().find(|entry| entry.style == style)
        })
    }

    fn lookup(&mut self, source: &str, face: Face<'_>, kern: f32, remember: bool, mut make: impl FnMut(&str) -> Rc<[Cluster]>) -> Rc<[Cluster]> {
        let style = Style::new(face, kern);
        let family = face.family.as_bytes();
        self.lookup_bytes(source, family, style, remember, |held| {
            grown(held, source, |old, _| old == family, |from| make(&source[from..])).unwrap_or_else(|| make(source))
        })
    }

    pub fn joined(&mut self, source: &str, spans: &[Span<'_>]) -> Result<Rc<[Cluster]>, Error> {
        let first = spans.first().ok_or(Error::Index)?;
        if spans.iter().any(|s| !valid_face(s.face) || !s.kern.is_finite()) {
            return Err(Error::Geometry);
        }
        if source.len() > 1 << 20 {
            return Err(Error::Limit);
        }
        let mut family = std::mem::take(&mut self.scratch);
        family.clear();
        for span in spans {
            let (face, end) = (span.face, span.bytes.start + span.bytes.count - first.bytes.start);
            family.extend_from_slice(face.family.as_bytes());
            family.push(0);
            family.extend_from_slice(&end.to_le_bytes());
            family.extend_from_slice(&face.weight.to_bits().to_le_bytes());
            family.extend_from_slice(&face.flags.to_le_bytes());
        }
        let style = Style::new(first.face, first.kern);
        let result = self.lookup_bytes(source, &family, style, true, |held| {
            let tail = |from: usize| {
                let mut start = 0;
                let rest: Vec<_> = spans
                    .iter()
                    .filter_map(|span| {
                        let (begin, end) = (start, start + span.bytes.count as usize);
                        start = end;
                        (end > from).then(|| Span { bytes: TableRange { start: 0, count: (end - begin.max(from)) as u32 }, ..*span })
                    })
                    .collect();
                text::batch::shape_joined(&source[from..], &rest)
            };
            grown(held, source, |old, seam| alike_before(old, &family, seam), tail).unwrap_or_else(|| text::batch::shape_joined(source, spans))
        });
        self.scratch = family;
        Ok(result)
    }

    pub fn clusters(
        &mut self,
        source: &str,
        face: Face<'_>,
        kern: f32,
        remember: bool,
    ) -> Result<Rc<[Cluster]>, Error> {
        if !valid_face(face) || !kern.is_finite() {
            return Err(Error::Geometry);
        }
        if source.len() > 1 << 20 {
            return Err(Error::Limit);
        }
        if !remember {
            let borrowed = text::loom_ink_begin();
            let clusters = Self::split(source, |line| text::batch::owned_clusters(line, face, kern, true));
            if borrowed { text::loom_ink_end(); }
            return Ok(clusters);
        }
        Ok(Self::split(source, |line| self.lookup(line, face, kern, true, |part| text::batch::shape(part, face, kern))))
    }

    fn split(source: &str, mut paragraph: impl FnMut(&str) -> Rc<[Cluster]>) -> Rc<[Cluster]> {
        if source.is_empty() {
            return Rc::default();
        }
        let mut start = 0;
        let mut location = 0;
        let mut result = Vec::new();
        for (newline, _) in source.match_indices('\n') {
            if newline > start && source.as_bytes()[newline - 1] == b'\r' {
                continue;
            }
            let line = &source[start..newline];
            if !line.is_empty() {
                let clusters = paragraph(line);
                append(&mut result, &clusters, location);
                location += line.encode_utf16().count() as u32;
            }
            let space = paragraph(" ");
            result.push(Cluster {
                start: location,
                length: 1,
                advance: space.first().map_or(0., |c| c.advance),
                color: false,
            });
            location += 1;
            start = newline + 1;
        }
        if start == 0 {
            return paragraph(source);
        }
        if start < source.len() {
            let last = paragraph(&source[start..]);
            append(&mut result, &last, location);
        }
        result.into()
    }
}

fn append(result: &mut Vec<Cluster>, line: &[Cluster], offset: u32) {
    result.extend(line.iter().map(|c| Cluster {
        start: c.start + offset,
        ..*c
    }));
}

use safer_ffi::prelude::*;

#[derive_ReprC]
#[repr(C)]
#[derive(Default)]
pub struct LoomParagraphResult {
    pub width: f64,
    pub retained: bool,
}

fn plain(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\0') { text.replace('\0', " ").into() } else { text.into() }
}

static OPENED: AtomicUsize = AtomicUsize::new(0);

pub(in crate::desktop) fn forget_letters() {
    OPENED.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    static SHAPED: RefCell<(usize, Paragraphs)> = RefCell::default();
}

fn shaped(text: &str, face: Face<'_>, kern: f32, tags: &str) -> Rc<[Cluster]> {
    let mut borrowed = None;
    let clusters = SHAPED.with_borrow_mut(|(opened, known)| {
        let current = OPENED.load(Ordering::Relaxed);
        if *opened != current {
            (*opened, *known) = (current, Paragraphs::default());
        }
        let clusters = Paragraphs::split(&plain(text), |line| {
            known.lookup(line, face, kern, true, |part| {
                borrowed.get_or_insert_with(|| {
                    let started = text::loom_ink_begin();
                    if !tags.is_empty() {
                        text::loom_text_features(face.flags >> 16, char_p::new(tags).as_ref());
                    }
                    started
                });
                text::batch::owned_clusters(part, face, kern, false)
            })
        });
        if borrowed == Some(true) {
            known.limit = BYTE_LIMIT / 16;
        }
        clusters
    });
    if borrowed == Some(true) {
        text::loom_ink_end();
    }
    clusters
}

fn editor_letters(text: &str, font: &editor::Font, kern: f64) -> Vec<editor::Letter> {
    let (size, weight) = (font.size as f32, font.weight as f32);
    let face = Face {
        family: &font.face,
        size,
        weight,
        flags: font.flags,
        color: 0,
    };
    let letter = |cluster: &Cluster| editor::Letter {
        start: cluster.start as usize,
        length: cluster.length as usize,
        advance: cluster.advance.into(),
        color: cluster.color,
    };
    shaped(text, face, kern as f32, &font.features)
        .iter()
        .map(letter)
        .collect()
}

fn editor_breaks(text: &str) -> Vec<isize> {
    let mut breaks = Vec::new();
    text::batch::breaks(&plain(text), &mut breaks);
    breaks.into_iter().map(|end| end as isize).collect()
}

fn editor_readings(text: &str) -> Vec<Reading> {
    let mut levels = Vec::new();
    text::batch::levels(&plain(text), &mut levels);
    let reading = |part: &text::LoomTextLevel| Reading {
        end: part.end as isize,
        level: part.level.into(),
        paragraph: part.paragraph.into(),
    };
    levels.iter().map(reading).collect()
}

#[ffi_export]
pub fn loom_paragraphs_open() {
    forget_letters();
    editor::HOST.get_or_init(|| editor::Host {
        letters: editor_letters,
        breaks: editor_breaks,
        readings: editor_readings,
    });
}

#[ffi_export]
pub fn loom_paragraphs_shape(
    source: char_p::Ref<'_>,
    family: char_p::Ref<'_>,
    size: f32,
    weight: f32,
    flags: u32,
    kern: f32,
    tags: char_p::Ref<'_>,
) -> LoomParagraphResult {
    let clusters = shaped(
        source.to_str(),
        Face {
            family: family.to_str(),
            size,
            weight,
            flags,
            color: 0,
        },
        kern,
        tags.to_str(),
    );
    LoomParagraphResult {
        width: clusters
            .iter()
            .map(|cluster| f64::from(cluster.advance))
            .sum(),
        retained: Rc::strong_count(&clusters) > 1,
    }
}

#[cfg(all(test, feature = "capture"))]
#[path = "paragraph_tests.rs"]
mod tests;
