use super::{Error, desktop_rows::Prepared, desktop_text::{InlineMedia, Reel}, resources::ShapedText};
use loom_render::{
    Frame,
    list::{Picture, TextLine},
    page_font::{LineHeight, PageFont},
    page_text::{
        KeptText, MarkedText, QuoteBox, TextBackground, TextFastKey, TextLayerKey, TextOutput,
        TextRequest,
    },
    text::{EvaluatedProperty, Session, Value, Values},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct IdHash(u64);

impl Hasher for IdHash {
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

const MAX_KEY_BYTES: usize = 65_536;
const MAX_VALUE_DEPTH: usize = 16;
const MAX_CACHED_ENTRIES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Environment {
    pub session: u64,
    pub resources: u64,
    pub scale: u64,
    pub theme: u64,
    pub dark: bool,
}

enum CachedLines {
    Empty,
    One(TextLine),
    Many(Box<[TextLine]>),
}

impl CachedLines {
    fn from_slice(lines: &[TextLine]) -> Self {
        match lines {
            [] => Self::Empty,
            [one] => Self::One(*one),
            many => Self::Many(many.into()),
        }
    }

    fn as_slice(&self) -> &[TextLine] {
        match self {
            Self::Empty => &[],
            Self::One(one) => std::slice::from_ref(one),
            Self::Many(many) => many,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FastSignature {
    session_revision: u64,
    instance: u32,
    kind: u8,
    alignment: u8,
    natural: bool,
    indents_from_right: bool,
    dims: [u64; 11],
    marked: Option<MarkedText>,
    reveal: Option<[u64; 3]>,
}

impl FastSignature {
    pub(super) fn of(key: &TextFastKey) -> Self {
        Self {
            session_revision: key.session_revision,
            instance: key.instance,
            kind: key.kind,
            alignment: key.alignment as u8,
            natural: key.natural,
            indents_from_right: key.indents_from_right,
            dims: [
                key.frame.width.to_bits(),
                key.frame.height.to_bits(),
                (key.inner.x - key.frame.x).to_bits(),
                (key.inner.y - key.frame.y).to_bits(),
                key.inner.width.to_bits(),
                key.inner.height.to_bits(),
                key.color[0].to_bits(),
                key.color[1].to_bits(),
                key.color[2].to_bits(),
                key.color[3].to_bits(),
                key.uncovered.to_bits(),
            ],
            marked: key.marked,
            reveal: key.reveal.map(|r| [r.from.to_bits(), r.to.to_bits(), r.progress.to_bits()]),
        }
    }

    fn same_paint(&self, next: &Self) -> bool {
        Self {
            session_revision: next.session_revision,
            instance: next.instance,
            ..*self
        } == *next
    }

    pub(super) fn matches(&self, next: &Self, reused_row: bool) -> bool {
        if *self == *next {
            return true;
        }
        reused_row
            && self.session_revision.wrapping_add(1) == next.session_revision
            && self.kind == next.kind
            && self.alignment == next.alignment
            && self.natural == next.natural
            && self.indents_from_right == next.indents_from_right
            && self.dims == next.dims
            && self.marked == next.marked
            && self.reveal == next.reveal
    }
}

struct CachedEntry {
    stamp: u64,
    command: u32,
    fast: FastSignature,
    key: Arc<[u8]>,
    origin: [f64; 2],
    _block: ShapedText,
    _layout: Option<Prepared>,
    lines: CachedLines,
    extras: Option<Box<Extras>>,
}

struct Extras {
    _headers: Vec<ShapedText>,
    backgrounds: Box<[TextBackground]>,
    spoilers: Box<[Frame]>,
    quotes: Box<[QuoteBox]>,
    reels: Box<[(Picture, Reel)]>,
    clip: Option<Frame>,
    reveal_bands: Option<Box<[Frame]>>,
}

impl Extras {
    fn collect(output: &TextOutput<'_>, headers: Vec<ShapedText>, reels: &[Reel]) -> Option<Box<Self>> {
        let backgrounds = output.written_backgrounds();
        let spoilers = output.written_spoilers();
        let quotes = output.written_quotes();
        let clip = output.current_clip();
        let bands = output.current_reveal_bands();
        if headers.is_empty() && backgrounds.is_empty() && spoilers.is_empty() && quotes.is_empty()
            && reels.is_empty() && clip.is_none() && bands.is_none()
        {
            return None;
        }
        let reels: Box<[(Picture, Reel)]> = output
            .written_pictures()
            .iter()
            .copied()
            .zip(reels.iter().cloned())
            .collect();
        Some(Box::new(Self {
            _headers: headers,
            backgrounds: backgrounds.into(),
            spoilers: spoilers.into(),
            quotes: quotes.into(),
            reels,
            clip,
            reveal_bands: bands.map(Into::into),
        }))
    }
}

impl CachedEntry {
    fn emit(&self, id: u64, frame: Frame, output: &mut TextOutput<'_>, media: &mut Vec<InlineMedia>) -> Result<(), Error> {
        if let Some(bands) = self.extras.as_ref().and_then(|e| e.reveal_bands.as_ref()) {
            output.place_reveal_bands(Some(bands.to_vec()));
        }
        let dx = frame.x - self.origin[0];
        let dy = frame.y - self.origin[1];
        let moved = dx != 0. || dy != 0.;
        for mut line in self.lines.as_slice().iter().copied() {
            if moved {
                line.x = (f64::from(line.x) + dx) as f32;
                line.baseline = (f64::from(line.baseline) + dy) as f32;
            }
            output.line(line)?;
        }
        let Some(extras) = &self.extras else { return Ok(()) };
        let shifted = |mut rect: Frame| {
            if moved {
                rect.x += dx;
                rect.y += dy;
            }
            rect
        };
        for &background in &extras.backgrounds {
            output.background(TextBackground { frame: shifted(background.frame), ..background })?;
        }
        for &spoiler in &extras.spoilers {
            output.spoiler(shifted(spoiler))?;
        }
        for &quote in &extras.quotes {
            output.quote(QuoteBox { frame: shifted(quote.frame), ..quote })?;
        }
        if !extras.reels.is_empty() {
            let mut mounted = Vec::with_capacity(extras.reels.len());
            for (picture, reel) in &extras.reels {
                let mut picture = *picture;
                picture.handle = 0;
                picture.tint = None;
                picture.shape.frame = shifted(picture.shape.frame);
                picture.image = shifted(picture.image);
                let at = output.next_attachment();
                output.emoji(picture)?;
                mounted.push(Reel { at, name: reel.name.clone(), frame: shifted(reel.frame), ink: reel.ink });
            }
            media.push(InlineMedia::from_reels(id, mounted));
        }
        if let Some(clip) = extras.clip {
            output.set_clip(Some(shifted(clip)));
        }
        Ok(())
    }
}

struct Layout {
    stamp: u64,
    key: Arc<[u8]>,
    prepared: Prepared,
}

#[derive(Default)]
struct Layouts {
    frame: u64,
    entries: HashMap<u64, Layout, BuildHasherDefault<IdHash>>,
    protected: bool,
    loose: bool,
}

#[derive(Default)]
pub(super) struct PageText(RefCell<Layouts>);

impl PageText {
    pub(super) fn of<'a>(session: &'a Session<'_>) -> &'a Self {
        session
            .prepared_text(Self::replaced)
            .expect("desktop page text owner")
    }

    fn replaced(&mut self, all: bool) {
        let layouts = self.0.get_mut();
        let protected = std::mem::take(&mut layouts.protected);
        if all {
            layouts.entries.clear();
        } else if protected {
            layouts.entries.retain(|_, layout| layout.key[0] == 0);
        }
    }

    pub(super) fn begin(&self) {
        let mut layouts = self.0.borrow_mut();
        layouts.frame = layouts.frame.wrapping_add(1);
    }

    pub(super) fn finish(&self, released: bool) {
        let layouts = &mut *self.0.borrow_mut();
        if !std::mem::take(&mut layouts.loose) && !released {
            return;
        }
        let (frame, loose) = (layouts.frame, &mut layouts.loose);
        layouts.entries.retain(|_, layout| {
            let held = layout.prepared.is_held();
            let used = layout.stamp == frame;
            *loose |= used && !held;
            held || used
        });
    }

    pub(super) fn query(&self, request: &TextRequest<'_>, theme: u64) -> Option<Lookup<'_>> {
        let mut key = Vec::with_capacity(128 + request.text.len());
        encode(
            &mut key,
            theme,
            loom_render::Kind::Text as u8,
            request.inner.width,
            request.alignment as u8,
            request.natural,
            request.color,
            request.uncovered,
            request.indents_from_right,
            request.font,
            request.properties,
            request.values,
        )?;
        Some(Lookup::new(self, key.into()))
    }

    #[cfg(test)]
    pub(super) fn check_available(&self) {
        assert!(self.0.try_borrow_mut().is_ok());
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.borrow().entries.is_empty()
    }

    #[cfg(test)]
    pub(super) fn content(&self) -> std::sync::Weak<[u8]> {
        let layouts = self.0.borrow();
        assert_eq!(layouts.entries.len(), 1);
        Arc::downgrade(&layouts.entries.values().next().unwrap().key)
    }
}

pub(super) struct Lookup<'a> {
    page: &'a PageText,
    key: Arc<[u8]>,
    hash: u64,
    held: Option<Prepared>,
}

impl<'a> Lookup<'a> {
    fn new(page: &'a PageText, key: Arc<[u8]>) -> Self {
        let mut hasher = crate::desktop::text::FastHash::default();
        hasher.write(&key);
        Self { page, key, hash: hasher.finish(), held: None }
    }

    pub(super) fn find(&mut self) -> Option<Prepared> {
        let layouts = &mut *self.page.0.borrow_mut();
        let layout = layouts.entries.get_mut(&self.hash).filter(|layout| layout.key == self.key)?;
        layout.stamp = layouts.frame;
        layouts.loose = true;
        self.held = Some(layout.prepared.clone());
        self.held.clone()
    }

    pub(super) fn insert(&mut self, prepared: Prepared) {
        let layouts = &mut *self.page.0.borrow_mut();
        if layouts.entries.len() >= MAX_CACHED_ENTRIES && !layouts.entries.contains_key(&self.hash) {
            return;
        }
        layouts.protected |= self.key[0] != 0;
        layouts.loose = true;
        self.held = Some(prepared.clone());
        let layout = Layout { stamp: layouts.frame, key: self.key.clone(), prepared };
        layouts.entries.insert(self.hash, layout);
    }

    pub(super) fn inline(&mut self, widths: &[u8]) {
        *self = Self::new(self.page, [&self.key, &u16::MAX.to_le_bytes()[..], widths].concat().into());
    }

    pub(super) fn protected(&self) -> bool {
        self.key[0] != 0
    }

    #[cfg(test)]
    pub(super) fn check_available(&self) {
        self.page.check_available();
    }
}

#[derive(Default)]
pub(super) struct PreparedTextCache {
    environment: Option<Environment>,
    entries: HashMap<u64, CachedEntry, BuildHasherDefault<IdHash>>,
    frame: u64,
    written: usize,
    released: bool,
    guarded: bool,
    scratch: Vec<u8>,
    content: Option<(u64, usize)>,
}

impl PreparedTextCache {
    pub(super) fn begin(&mut self, env: Environment, guarded: bool) {
        if self.environment != Some(env) {
            self.entries.clear();
            self.environment = Some(env);
            self.released = true;
        }
        self.guarded = guarded;
        self.written = 0;
        self.frame = self.frame.wrapping_add(1);
        if self.frame == 0 {
            self.entries.clear();
            self.frame = 1;
        }
        self.content = None;
    }

    pub(super) fn finish(&mut self) -> bool {
        let mut released = std::mem::take(&mut self.released);
        if self.written != self.entries.len() {
            self.entries.retain(|_, entry| entry.stamp == self.frame);
            released = true;
        }
        self.content = None;
        released
    }

    #[cfg(test)]
    pub(super) fn reused_before(&self, revision: u64) -> usize {
        self.entries.values().filter(|entry| entry.fast.session_revision < revision).count()
    }

    pub(super) fn reuse_kept(
        &mut self,
        text: KeptText,
        frame: Frame,
        output: &mut TextOutput<'_>,
        media: &mut Vec<InlineMedia>,
    ) -> Result<bool, Error> {
        let Some(entry) = self.entries.get_mut(&text.identity.0) else {
            return Ok(false);
        };
        if entry.stamp == self.frame || entry.command != text.before {
            return Ok(false);
        }
        self.written += 1;
        entry.stamp = self.frame;
        entry.command = text.command;
        entry.emit(text.identity.0, frame, output, media)?;
        Ok(true)
    }

    pub(super) fn reuse_fast(
        &mut self,
        key: &TextFastKey,
        output: &mut TextOutput<'_>,
        media: &mut Vec<InlineMedia>,
    ) -> Result<bool, Error> {
        let Some(entry) = self.entries.get_mut(&key.identity.0) else {
            return Ok(false);
        };
        let next = FastSignature::of(key);
        if entry.stamp == self.frame || !entry.fast.matches(&next, key.reused_row) {
            return Ok(false);
        }
        self.written += 1;
        entry.stamp = self.frame;
        entry.fast = next;
        entry.command = key.command;
        entry.emit(key.identity.0, key.frame, output, media)?;
        Ok(true)
    }

    pub(super) fn reuse(
        &mut self,
        key: &TextLayerKey<'_>,
        session: &Session<'_>,
        output: &mut TextOutput<'_>,
        media: &mut Vec<InlineMedia>,
    ) -> Result<bool, Error> {
        let fast = &key.fast;
        let id = fast.identity.0;
        let properties = if self.guarded {
            shaping_properties(session, fast.instance, key.properties)
        } else {
            key.properties.into()
        };
        self.content = encode(
            &mut self.scratch,
            self.environment.map_or(0, |env| env.theme),
            fast.kind,
            fast.inner.width,
            fast.alignment as u8,
            fast.natural,
            fast.color,
            fast.uncovered,
            fast.indents_from_right,
            key.font,
            &properties,
            key.values,
        )
        .map(|()| (id, self.scratch.len()));
        if self.content.is_none() {
            return Ok(false);
        }
        let Some(entry) = self.entries.get_mut(&id) else {
            return Ok(false);
        };
        let next = FastSignature::of(fast);
        if entry.stamp == self.frame
            || !entry.fast.same_paint(&next)
            || entry.key.as_ref() != self.scratch.as_slice()
        {
            return Ok(false);
        }
        self.written += 1;
        entry.stamp = self.frame;
        entry.fast = next;
        entry.command = fast.command;
        entry.emit(id, fast.frame, output, media)?;
        Ok(true)
    }

    fn content(&self, id: u64) -> Option<&[u8]> {
        let (_, length) = self.content.filter(|(at, _)| *at == id)?;
        Some(&self.scratch[..length])
    }

    pub(super) fn laid(&mut self, fast: &TextFastKey) -> Option<&[u8]> {
        let length = self
            .content(fast.identity.0)
            .filter(|content| content[0] == 0)?
            .len();
        let buf = &mut self.scratch;
        buf.truncate(length);
        for value in [
            fast.frame.width,
            fast.frame.height,
            fast.inner.x - fast.frame.x,
            fast.inner.y - fast.frame.y,
            fast.inner.height,
        ] {
            push(buf, &value.to_bits().to_le_bytes())?;
        }
        push(
            buf,
            &[
                u8::from(fast.marked.is_some()),
                u8::from(fast.reveal.is_some()),
            ],
        )?;
        if let Some(marked) = fast.marked {
            for value in [marked.from, marked.to, marked.color, marked.stamp] {
                push(buf, &value.to_le_bytes())?;
            }
        }
        if let Some(reveal) = fast.reveal {
            for value in [reveal.from, reveal.to, reveal.progress] {
                push(buf, &value.to_bits().to_le_bytes())?;
            }
        }
        Some(buf)
    }

    pub(super) fn lookup<'a>(&self, id: u64, page: &'a PageText) -> Option<Lookup<'a>> {
        Some(Lookup::new(page, self.content(id)?.into()))
    }

    pub(super) fn store(
        &mut self,
        key: &TextLayerKey<'_>,
        output: &TextOutput<'_>,
        block: ShapedText,
        headers: Vec<ShapedText>,
        lookup: Option<Lookup<'_>>,
        reels: &[Reel],
    ) -> Option<(ShapedText, Vec<ShapedText>)> {
        let id = key.fast.identity.0;
        let Some(content) = self.content(id).filter(|content| content[0] == 0) else {
            return Some((block, headers));
        };
        if let Some(existing) = self.entries.get(&id)
            && existing.stamp == self.frame
        {
            return Some((block, headers));
        }
        if self.entries.len() >= MAX_CACHED_ENTRIES && !self.entries.contains_key(&id) {
            return Some((block, headers));
        }
        let (content, layout) = match lookup {
            Some(lookup) if *lookup.key == *content => (lookup.key, lookup.held),
            lookup => (content.into(), lookup.and_then(|lookup| lookup.held)),
        };
        self.written += 1;
        let replaced = self.entries.insert(
            id,
            CachedEntry {
                stamp: self.frame,
                command: key.fast.command,
                fast: FastSignature::of(&key.fast),
                key: content,
                origin: [key.fast.frame.x, key.fast.frame.y],
                _block: block,
                _layout: layout,
                lines: CachedLines::from_slice(output.written_lines()),
                extras: Extras::collect(output, headers, reels),
            },
        );
        self.released |= replaced.is_some();
        None
    }
}

fn push(buf: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    if bytes.len() > MAX_KEY_BYTES.saturating_sub(buf.len()) {
        return None;
    }
    buf.extend_from_slice(bytes);
    Some(())
}

fn push_str(buf: &mut Vec<u8>, text: &str) -> Option<()> {
    push(buf, &(text.len() as u32).to_le_bytes())?;
    push(buf, text.as_bytes())
}

fn push_opt_str(buf: &mut Vec<u8>, text: Option<&str>) -> Option<()> {
    match text {
        None => push(buf, &[0]),
        Some(text) => {
            push(buf, &[1])?;
            push_str(buf, text)
        }
    }
}

fn push_value(buf: &mut Vec<u8>, values: Values<'_>, value: Value, depth: usize) -> Option<()> {
    if depth == 0 {
        return None;
    }
    match value {
        Value::Null => push(buf, &[0]),
        Value::Bool(b) => push(buf, &[1, u8::from(b)]),
        Value::Int(n) => {
            push(buf, &[2])?;
            push(buf, &n.to_le_bytes())
        }
        Value::Double(n) => {
            push(buf, &[3])?;
            push(buf, &n.to_bits().to_le_bytes())
        }
        Value::String(id) => {
            push(buf, &[4])?;
            push_str(buf, values.string(id).ok()?)
        }
        Value::List(range) => {
            let items = values.list(range).ok()?;
            push(buf, &[5])?;
            push(buf, &(items.len() as u32).to_le_bytes())?;
            for &item in items {
                push_value(buf, values, item, depth - 1)?;
            }
            Some(())
        }
        Value::Record(id) => {
            let (keys, fields) = values.record(id).ok()?;
            push(buf, &[6])?;
            push(buf, &(keys.len() as u32).to_le_bytes())?;
            for (&k, &v) in keys.iter().zip(fields) {
                push_str(buf, values.string(k).ok()?)?;
                push_value(buf, values, v, depth - 1)?;
            }
            Some(())
        }
        Value::Spans(id) => {
            let spans = values.spans(id).ok()?;
            push(buf, &[7, u8::from(spans.plain)])?;
            push_str(buf, values.string(spans.text).ok()?)?;
            push(buf, &(spans.runs.len() as u32).to_le_bytes())?;
            for run in spans.runs {
                push(buf, &run.location.to_le_bytes())?;
                push(buf, &run.length.to_le_bytes())?;
                push_value(buf, values, run.attributes, depth - 1)?;
            }
            Some(())
        }
    }
}

fn affects_text(key: u16) -> bool {
    matches!(key, 0 | 27 | 37 | 54 | 55 | 67 | 125 | 131 | 132 | 134 | 139 | 145 | 149 | 215 | 216 | 271 | 272)
}

pub(super) fn shaping_properties<'a>(
    session: &Session<'_>,
    instance: u32,
    properties: &'a [EvaluatedProperty],
) -> std::borrow::Cow<'a, [EvaluatedProperty]> {
    let mut result = std::borrow::Cow::Borrowed(properties);
    if session.protected_ancestor(instance) && !protected(properties, session.values()) {
        result.to_mut().push(EvaluatedProperty {
            key: 164,
            value: Value::Bool(true),
            action: None,
            binding: None,
        });
    }
    result
}

pub(super) fn protected(properties: &[EvaluatedProperty], values: Values<'_>) -> bool {
    properties.iter().any(|prop| {
        prop.action.is_none()
            && match (prop.key, prop.value) {
                (56, Value::String(id)) => values.string(id).is_ok_and(|value| value == "never"),
                (164, value) => values.truth(value).unwrap_or(true),
                _ => false,
            }
    })
}

fn encode(
    buf: &mut Vec<u8>,
    theme: u64,
    kind: u8,
    width: f64,
    alignment: u8,
    natural: bool,
    color: [f64; 4],
    uncovered: f64,
    indents_from_right: bool,
    font: PageFont<'_>,
    properties: &[EvaluatedProperty],
    values: Values<'_>,
) -> Option<()> {
    buf.clear();
    let protected = protected(properties, values);
    for prop in properties.iter().filter(|p| p.action.is_none()) {
        match (prop.key, prop.value) {
            (244, Value::String(id)) if !values.string(id).ok()?.is_empty() => return None,
            (131, Value::String(id)) if !values.string(id).ok()?.is_empty() => return None,
            (131, value) if values.truth(value).ok()? => return None,
            _ => {}
        }
    }
    push(
        buf,
        &[
            u8::from(protected),
            kind,
            alignment,
            u8::from(natural),
            u8::from(indents_from_right),
        ],
    )?;
    for generation in [crate::desktop::text::generation(), theme] {
        push(buf, &generation.to_le_bytes())?;
    }
    for value in [width, color[0], color[1], color[2], color[3], uncovered] {
        push(buf, &value.to_bits().to_le_bytes())?;
    }
    push_opt_str(buf, font.style)?;
    match font.size {
        None => push(buf, &[0])?,
        Some(size) => {
            push(buf, &[1])?;
            push(buf, &size.to_bits().to_le_bytes())?;
        }
    }
    push_opt_str(buf, font.weight)?;
    push(
        buf,
        &[
            match font.monospaced {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            },
            u8::from(font.digits),
        ],
    )?;
    push_opt_str(buf, font.design)?;
    match font.line_height {
        None => push(buf, &[0])?,
        Some(LineHeight::Multiple(v)) => {
            push(buf, &[1])?;
            push(buf, &v.to_bits().to_le_bytes())?;
        }
        Some(LineHeight::Points(v)) => {
            push(buf, &[2])?;
            push(buf, &v.to_bits().to_le_bytes())?;
        }
    }
    match font.features {
        None => push(buf, &[0])?,
        Some(features) => {
            push(buf, &[1])?;
            push_value(buf, values, features, MAX_VALUE_DEPTH)?;
        }
    }
    for prop in properties
        .iter()
        .filter(|p| p.action.is_none() && affects_text(p.key))
    {
        push(buf, &prop.key.to_le_bytes())?;
        push_value(buf, values, prop.value, MAX_VALUE_DEPTH)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_render::{Kind, runtime::{Align, TextReveal}};

    fn key(session_revision: u64, instance: u32) -> TextFastKey {
        let frame = Frame { x: 0., y: 0., width: 100., height: 20. };
        TextFastKey {
            command: 0,
            identity: Default::default(),
            element: 0,
            instance,
            kind: Kind::Text as u8,
            session_revision,
            reused_row: false,
            frame,
            local: frame,
            inner: frame,
            color: [0., 0., 0., 1.],
            alignment: Align::Start,
            natural: false,
            indents_from_right: false,
            uncovered: 0.,
            marked: None,
            reveal: None,
        }
    }

    #[test]
    fn fast_signature_matches_reused_row_only_on_single_step_rearrangement() {
        let original = key(10, 42);
        let shifted = key(11, 35);
        let skipped = key(12, 35);
        let mut resized = shifted;
        resized.frame.width = 120.;
        let mut revealed = shifted;
        revealed.reveal = Some(TextReveal { from: 0., to: 10., progress: 0.5 });

        let prev = FastSignature::of(&original);
        assert!(prev.matches(&FastSignature::of(&original), false));
        assert!(prev.matches(&FastSignature::of(&shifted), true));
        assert!(!prev.matches(&FastSignature::of(&shifted), false));
        assert!(!prev.matches(&FastSignature::of(&skipped), true));
        assert!(!prev.matches(&FastSignature::of(&resized), true));
        assert!(!prev.matches(&FastSignature::of(&revealed), true));
    }

    #[test]
    fn fast_signature_reuses_only_equal_marked_text() {
        let current = key(10, 42);
        let reused = TextFastKey { reused_row: true, ..key(11, 35) };
        let mark = MarkedText { from: 2, to: 5, color: 0x2848_68ff, stamp: 0 };
        let cases = [
            (None, None),
            (None, Some(mark)),
            (Some(mark), Some(mark)),
            (Some(mark), None),
            (Some(mark), Some(MarkedText { from: 3, ..mark })),
            (Some(mark), Some(MarkedText { to: 6, ..mark })),
            (Some(mark), Some(MarkedText { color: 0x4868_88ff, ..mark })),
            (Some(mark), Some(MarkedText { stamp: 1, ..mark })),
        ];
        for (before, marked) in cases {
            let previous = FastSignature::of(&TextFastKey { marked: before, ..current });
            for base in [current, reused] {
                let next = FastSignature::of(&TextFastKey { marked, ..base });
                assert_eq!(
                    previous.matches(&next, base.reused_row),
                    before == marked,
                    "marked text {before:?} -> {marked:?}, reused row: {}",
                    base.reused_row,
                );
            }
        }
    }

    #[test]
    fn a_frame_that_reuses_plain_labels_retires_only_the_missing_rows() {
        use super::super::{DesktopMeasurer, NativePage};
        use loom_render::{list::Trust, runtime::{Page, PageEvent, PageSurface, Size, SlotId, StateInput}};
        let _guard = crate::desktop::media::tests::exclusive();
        crate::desktop::text::tests::install_bundled();
        let source = r#"
            state rows = []
            ScrollView {
                List {
                    for row in rows key row.id {
                        Text(row.text).font(size: 14).frame(height: 40).fillWidth()
                    }
                }
            }
        "#;
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None,
            libraries: &loom_compiler::libraries::Libraries::standard(), resolver: None,
            source_id: None, lints: false, pixels: false,
        };
        let data = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let mut host = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width: 200., height: 240. }, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let mut native = NativePage::default();
        let rows = [1, 2, 3].map(|i| [("id", StateInput::Int(i)), ("text", StateInput::Text("Message"))]);
        let items = rows.each_ref().map(|r| StateInput::Record(r));
        for count in [3, 3, 1, 0, 2] {
            surface.now += 1.;
            let change = PageEvent::Set(SlotId(0), StateInput::List(&items[..count]));
            let snapshot = page.step(&[change], &[], surface, &mut host).unwrap();
            native.prepare(&snapshot, |_| false).unwrap();
            let cache = &native.text_cache;
            assert_eq!(cache.entries.len(), count);
            assert!(cache.entries.values().all(|e| e.stamp == cache.frame && e.extras.is_none()));
            let layouts = PageText::of(snapshot.session).0.borrow();
            assert_eq!(layouts.entries.len(), usize::from(count > 0));
        }
    }

    #[test]
    fn text_with_inline_frame_reel_reuses_cache_across_scroll_shift() {
        use super::super::{DesktopMeasurer, NativePage};
        use loom_render::{list::Trust, runtime::{Page, PageEvent, PageSurface, Size, SlotId, StateInput}};
        let _guard = crate::desktop::media::tests::exclusive();
        crate::desktop::text::tests::install_bundled();
        let source = r#"
            state offset = 0
            VStack(spacing: 0) {
                Rect().frame(width: 10, height: offset)
                Text(spans: [["emoji": "frames:emoji.1:loop", "text": "x"]]).font(size: 14).frame(height: 24).fillWidth()
                Spacer()
            }
        "#;
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None,
            libraries: &loom_compiler::libraries::Libraries::standard(), resolver: None,
            source_id: None, lints: false, pixels: false,
        };
        let data = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let mut host = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width: 200., height: 240. }, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let mut native = NativePage::default();
        let snap1 = page.step(&[], &[], surface, &mut host).unwrap();
        native.prepare(&snap1, |_| false).unwrap();
        assert_eq!(native.text_cache.entries.len(), 1);
        assert_eq!(native.media.len(), 1);
        assert_eq!(native.media[0].reels().1.len(), 1);
        let y1 = native.media[0].reels().1[0].frame.y;
        let origin1 = native.text_cache.entries.values().next().unwrap().origin;
        surface.now += 0.1;
        let snap2 = page.step(&[PageEvent::Set(SlotId(0), StateInput::Int(24))], &[], surface, &mut host).unwrap();
        native.prepare(&snap2, |_| false).unwrap();
        assert_eq!(native.text_cache.entries.len(), 1);
        assert_eq!(native.text_cache.entries.values().next().unwrap().origin, origin1);
        assert_eq!(native.media.len(), 1);
        assert_eq!(native.media[0].reels().1.len(), 1);
        assert!((native.media[0].reels().1[0].frame.y - (y1 + 24.)).abs() < 0.01);
    }

    #[test]
    fn kept_flipped_pictures_skip_re_resolve_across_scroll_and_same_turn_forget() {
        use super::super::{DesktopMeasurer, NativePage};
        use crate::desktop::media::{
            self,
            named_pictures::{HostPicture, RegisteredAsset, loom_host_page_image_source, loom_host_page_image_versions},
        };
        use loom_render::{list::Trust, runtime::{Page, PageSurface, Scroll, Size}};
        use safer_ffi::prelude::char_p;
        use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        static TEX: AtomicU32 = AtomicU32::new(0);
        extern "C" fn resolve(_: char_p::Raw, _: char_p::Raw, w: f64, h: f64, _: f64, _: u32, source: u64) -> HostPicture {
            CALLS.fetch_add(1, Ordering::Relaxed);
            HostPicture {
                id: TEX.load(Ordering::Relaxed),
                width: w.max(16.),
                height: h.max(16.),
                template: true,
                registered: true,
                source,
                ..Default::default()
            }
        }
        extern "C" fn version(_: char_p::Raw) -> RegisteredAsset {
            RegisteredAsset { version: 1, handle: TEX.load(Ordering::Relaxed) }
        }
        let _guard = crate::desktop::media::tests::exclusive();
        crate::desktop::text::tests::install_bundled();
        let tex = media::loom_image_create();
        assert!(media::show_snapshot(tex, 16, 16, [255u8; 16 * 16 * 4].to_vec()));
        TEX.store(tex, Ordering::Relaxed);
        CALLS.store(0, Ordering::Relaxed);
        loom_host_page_image_source(Some(resolve));
        loom_host_page_image_versions(Some(version));
        let source = r#"
            state rows = [1, 2, 3, 4, 5, 6, 7, 8]
            ScrollView {
                List {
                    for row in rows key row {
                        HStack {
                            Image("icon.chatListRead").frame(width: 16, height: 16).scale(x: 1, y: -1)
                        }.frame(height: 60).fillWidth()
                    }
                }
            }
        "#;
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None,
            libraries: &loom_compiler::libraries::Libraries::standard(), resolver: None,
            source_id: None, lints: false, pixels: false,
        };
        let data = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let mut host = DesktopMeasurer::new(2.);
        let mut surface = PageSurface { viewport: Size { width: 200., height: 240. }, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let mut native = NativePage::default();
        let snap1 = page.step(&[], &[], surface, &mut host).unwrap();
        let scroll_instance = (0..snap1.session.instances().len())
            .find(|&i| snap1.layout.element(i).is_some_and(|e| snap1.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
            .unwrap() as u32;
        native.prepare(&snap1, |_| false).unwrap();
        let first_calls = CALLS.load(Ordering::Relaxed);
        assert!(first_calls > 0);
        native.resources.text.forget();
        native.resources.images.forget();
        native.prepare(&snap1, |_| false).unwrap();
        assert_eq!(CALLS.load(Ordering::Relaxed), first_calls);
        surface.now += 0.1;
        let snap2 = page.step(&[], &[Scroll { instance: scroll_instance, distance: 13.3 }], surface, &mut host).unwrap();
        assert!(snap2.display.drawing().is_some_and(|s| s.kept_commands() > 0));
        native.prepare(&snap2, |_| false).unwrap();
        let after_scroll = CALLS.load(Ordering::Relaxed);
        assert!(after_scroll <= first_calls + 2, "first_calls={first_calls} after_scroll={after_scroll} kept={:?}", snap2.display.drawing().map(|s| s.kept_commands()));
        loom_host_page_image_versions(None);
        loom_host_page_image_source(None);
        media::loom_image_close(tex);
    }
}
