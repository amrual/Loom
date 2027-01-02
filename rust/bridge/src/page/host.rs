use crate::mac_display::{Style, DISPLACEMENT};
use super::{frame::Writer, media_slots::Handed};
use loom_motion::{Curve, MediaSource, element_transition::{HostedSide, Side, hosted, sides}};
use loom_runtime::{
    controls::step_slider::StepSlider,
    display::{SceneShader, curve},
    number::parse_double,
    hashing::WordHasher,
    layout::{style::Align, tree::Kind},
    model::Value,
    page::Snapshot,
    session::{EvaluatedProperty, Session},
    values::Values,
};
use std::{
    any::Any,
    cell::RefCell,
    collections::BTreeMap,
    hash::Hasher,
    sync::{Arc, Mutex, PoisonError},
};

pub(crate) type Call = extern "C" fn(u64, u32, u64, usize);

pub(crate) const TEXT: u32 = 0;
pub(super) const TEXT_SIZE: u32 = 22;
pub(super) const LETTER_FRAMES: u32 = 25;
pub(crate) const PICTURE: u32 = 1;
pub(crate) const FUNCTION: u32 = 2;
pub(crate) const BUILTIN: u32 = 3;
pub(crate) const SYMBOL_AVAILABLE: u8 = 106;
pub(crate) const IMAGE_SIZE: u8 = 107;
pub(crate) const REFUSAL: u32 = 4;
pub(crate) const MEDIA: u32 = 5;
pub(crate) const CONTROL: u32 = 6;
pub(crate) const HOSTED_CONTROL: u32 = 27;
pub(crate) const SLOT_CHUNK: u32 = 7;
pub(crate) const TEXT_BATCH: u32 = 8;
pub(crate) const SLOT_SNAPSHOT: u32 = 9;
pub(crate) const BASELINE: u32 = 10;
pub(crate) const ROW_PREPARE: u32 = 11;
pub(crate) const TRANSLATION: u32 = 12;
const IMAGE_DIMENSIONS: u32 = 13;
const SYMBOL_LOOKUP: u32 = 15;
pub(crate) const LOCALE_FIELDS: u32 = 16;
pub(super) const SPOILER_HIT: u32 = 17;
pub(super) const GLASS_WAVES: u32 = 18;
pub(super) const TEXT_HIT: u32 = 19;
pub(super) const HOSTED_LINKS: u32 = 20;
pub(super) const HOSTED_ACTIONS: u32 = 26;
pub(super) const FORMATTED: u32 = 21;
const GRADIENT_COLORS: u32 = 24;
pub(super) const LINE_CARETS: u32 = 14;
pub(super) const TEXT_ROWS: u32 = 28;
pub(super) const PRIVATE_LABEL: u32 = 29;
pub(super) const SHOWN_TEXT: u32 = 30;
pub(super) const FOUND_TEXT: u32 = 31;
pub(super) const OUTCOME: u32 = 32;
pub(super) const CHILDREN: u32 = 33;

const SHOWN_LETTERS: u32 = 1 << 31;
pub(super) const CONTROL_RESOURCE: u32 = 1 << 30;
const SCROLL_STYLE: u32 = 1 << 29;
const COPY_SHIFT: u32 = 24;
const EFFECT: u32 = SHOWN_LETTERS | CONTROL_RESOURCE;
const TEXT_KEY: u16 = 0;
const INK_KEY: u16 = 18;
const SPANS_KEY: u16 = 125;
const ALIGN_KEY: u16 = 28;
const LINE_LIMIT_KEY: u16 = 27;
const DIRECTION_KEY: u16 = 257;
const VALUE_KEY: u16 = 30;
pub(super) const KEYFRAMES_KEY: u16 = 72;
const POSITION_KEY: u16 = 193;
const ANIMATION_KEY: u16 = 43;
const TRANSITION_KEY: u16 = 51;
const HOST_EFFECTS_KEY: u16 = 0x3ffe;
const HOSTED_MOTION_KEY: u16 = 0x3fff;
const OWN_TEXT: [u16; 6] = [TEXT_KEY, 37, 67, 125, 244, 272];

pub(super) fn is_inherited(key: u16) -> bool {
    matches!(key, 18 | 24 | 25 | 26 | 53 | 107 | 108 | 172 | 256)
}

fn is_text_inherited(key: u16, keep_ink: bool) -> bool {
    matches!(key, 24 | 25 | 26 | 53 | 107 | 108 | 172 | 256) || (keep_ink && key == INK_KEY)
}

fn is_text_measure_key(key: u16, keep_ink: bool) -> bool {
    matches!(
        key,
        0 | 24..=28
            | 30
            | 33
            | 37
            | 53..=55
            | 63
            | 64
            | 67
            | 107
            | 108
            | 125
            | 131
            | 139
            | 145
            | 151
            | 156
            | 166
            | 172
            | 173
            | 175
            | 215
            | 216
            | 241
            | 244
            | 256
            | 257
            | 265
            | 271
            | 272
            | 286
    ) || (keep_ink && key == INK_KEY)
}

fn hash_value(values: Values<'_>, value: Value, depth: usize, h: &mut WordHasher) -> Option<()> {
    if depth > 64 {
        return None;
    }
    match value {
        Value::Null => h.write_u8(0),
        Value::Bool(b) => h.write_u8(if b { 2 } else { 1 }),
        Value::Int(n) => {
            h.write_u8(3);
            h.write_u64(n as u64);
        }
        Value::Double(n) => {
            h.write_u8(4);
            h.write_u64(n.to_bits());
        }
        Value::String(id) => {
            h.write_u8(5);
            h.write(values.string(id).ok()?.as_bytes());
        }
        Value::List(range) => {
            let items = values.list(range).ok()?;
            h.write_u8(6);
            h.write_usize(items.len());
            for &item in items {
                hash_value(values, item, depth + 1, h)?;
            }
        }
        Value::Record(id) => {
            let (keys, items) = values.record(id).ok()?;
            h.write_u8(7);
            h.write_usize(keys.len());
            for (&key, &item) in keys.iter().zip(items) {
                h.write(values.string(key).ok()?.as_bytes());
                hash_value(values, item, depth + 1, h)?;
            }
        }
        Value::Spans(id) => {
            let spans = values.spans(id).ok()?;
            h.write_u8(8);
            h.write(values.string(spans.text).ok()?.as_bytes());
            h.write_u8(spans.plain as u8);
            h.write_usize(spans.runs.len());
            for run in spans.runs {
                h.write_u32(run.location);
                h.write_u32(run.length);
                hash_value(values, run.attributes, depth + 1, h)?;
            }
        }
    }
    Some(())
}

fn inherited_hash(
    page: &Session<'_>,
    start: Option<u32>,
    cache: &mut Inherited,
    trail: &mut Vec<u32>,
) -> Option<u64> {
    trail.clear();
    let mut next = start;
    let (mut base, mut depth) = (0u64, 0u16);
    while let Some(at) = next {
        if let Some(known) = cache.get(at) {
            let (hash, known_depth) = known?;
            if usize::from(known_depth) + trail.len() > 511 {
                return None;
            }
            (base, depth) = (hash, known_depth);
            break;
        }
        if trail.len() >= 511 {
            return None;
        }
        trail.push(at);
        next = page.instances().get(at as usize)?.parent;
    }
    for &at in trail.iter().rev() {
        let item = page.instances().get(at as usize)?;
        let props = item.properties.slice(page.properties())?;
        depth += 1;
        let mut h = WordHasher::default();
        let mut count = 0u32;
        for p in props {
            if p.action.is_none() && is_inherited(p.key) {
                if count == 0 {
                    h.write_u8(item.kind);
                }
                count += 1;
                h.write_u16(p.key);
                if hash_value(page.values(), p.value, 0, &mut h).is_none() {
                    cache.set(at, None);
                    return None;
                }
            }
        }
        if count > 0 {
            h.write_u32(count);
            h.write_u64(base);
            base = h.finish().max(1);
        }
        cache.set(at, Some((base, depth)));
    }
    Some(base)
}

#[derive(Default)]
struct Inherited {
    round: u32,
    known: Vec<(u32, Option<(u64, u16)>)>,
}

impl Inherited {
    fn begin(&mut self, count: usize) {
        self.round = self.round.wrapping_add(1);
        if self.round == 0 {
            (self.known, self.round) = (Vec::new(), 1);
        }
        self.known.resize(count, (0, None));
    }

    fn get(&self, at: u32) -> Option<Option<(u64, u16)>> {
        self.known.get(at as usize).filter(|known| known.0 == self.round).map(|known| known.1)
    }

    fn set(&mut self, at: u32, look: Option<(u64, u16)>) {
        if let Some(known) = self.known.get_mut(at as usize) {
            *known = (self.round, look);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Known {
    described: (u64, u32),
    own: Option<u64>,
    whole: Option<(u64, u64)>,
}

#[derive(Default)]
pub(crate) struct Looks {
    session: u64,
    known: Vec<Known>,
    inherited: Inherited,
    trail: Vec<u32>,
}

impl Looks {
    pub(crate) fn begin(&mut self, page: &Snapshot<'_, '_>) {
        if std::mem::replace(&mut self.session, page.session_id) != page.session_id {
            self.known.clear();
        }
        self.inherited.begin(page.session.instances().len());
    }

    pub(crate) fn of(&mut self, page: &Snapshot<'_, '_>, element: u32, instance: u32) -> u64 {
        let Some(item) = page.session.instances().get(instance as usize) else { return 1 };
        let moved = content_override(page, instance);
        let described = page.layout.described(element).filter(|by| moved.is_none() && by.0 == item.identity.0);
        let Some(described) = described else {
            let own = own_look(page, item, moved);
            return self.whole(page, item, own);
        };
        let (at, revision) = (element as usize, page.session.revision());
        if self.known.len() <= at {
            self.known.resize(at + 1, Known::default());
        }
        let mut known = self.known[at];
        if known.described != described || known.own.is_none() {
            known = Known { described, own: own_look(page, item, None), whole: None };
        }
        if let Some((_, look)) = known.whole.filter(|whole| whole.0 == revision) {
            return look;
        }
        let look = self.whole(page, item, known.own);
        self.known[at] = Known { whole: Some((revision, look)), ..known };
        look
    }

    fn whole(&mut self, page: &Snapshot<'_, '_>, item: &loom_runtime::session::Instance, own: Option<u64>) -> u64 {
        let mut h = WordHasher::default();
        let ok = (|| -> Option<()> {
            h.write_u64(own?);
            h.write_u64(inherited_hash(page.session, item.parent, &mut self.inherited, &mut self.trail)?);
            Some(())
        })();
        h.write_u8(u8::from(ok.is_some()));
        h.finish().max(1)
    }
}

fn own_look(page: &Snapshot<'_, '_>, item: &loom_runtime::session::Instance, moved: Option<(u16, Value)>) -> Option<u64> {
    let mut h = WordHasher::default();
    let is_drawn_still = matches!(Kind::from_code(item.kind), Some(Kind::Text | Kind::Image));
    h.write_u8(item.kind);
    let own = item.properties.slice(page.session.properties())?.iter();
    let own = own.filter(|p| p.action.is_none() && !(is_drawn_still && drawn_on_parent(p.key))).map(|p| (p.key, p.value));
    let mut count = 0u32;
    for (key, value) in own.chain(moved) {
        count += 1;
        h.write_u16(key);
        hash_value(page.session.values(), value, 0, &mut h)?;
    }
    h.write_u32(count);
    Some(h.finish())
}

static ANSWERS: Mutex<BTreeMap<u64, (bool, Vec<u8>)>> = Mutex::new(BTreeMap::new());

const FAST_ASK_BIT: u64 = 1u64 << 63;
const FAST_INLINE_CAP: usize = 64;
const FAST_MAX_RETAIN: usize = 65_536;

struct FastSlot {
    id: u64,
    request: Vec<u8>,
    reply_inline: [u8; FAST_INLINE_CAP],
    reply_inline_len: u8,
    reply_heap: Vec<u8>,
    replied: u8,
    force_heap: bool,
}

impl FastSlot {
    fn new() -> Self {
        Self {
            id: 0,
            request: Vec::new(),
            reply_inline: [0; FAST_INLINE_CAP],
            reply_inline_len: 0,
            reply_heap: Vec::new(),
            replied: 0,
            force_heap: false,
        }
    }

    fn reply(&self) -> Option<&[u8]> {
        match self.replied {
            1 => Some(&self.reply_inline[..usize::from(self.reply_inline_len)]),
            2 => Some(&self.reply_heap),
            _ => None,
        }
    }
}

#[derive(Default)]
struct FastAsks {
    seq: u64,
    active: Vec<FastSlot>,
    pool: Vec<FastSlot>,
}

thread_local! {
    static FAST_ASKS: RefCell<FastAsks> = RefCell::new(FastAsks::default());
    pub(crate) static DISPLAY_TICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct FastGuard<'a> {
    request: &'a mut Vec<u8>,
    into: Option<&'a mut Vec<u8>>,
    active: bool,
}

impl Drop for FastGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            if let Some(mut slot) = state.active.pop() {
                std::mem::swap(&mut slot.request, self.request);
                slot.request.clear();
                if let Some(buf) = self.into.as_deref_mut() {
                    std::mem::swap(&mut slot.reply_heap, buf);
                }
                if slot.reply_heap.capacity() > FAST_MAX_RETAIN {
                    slot.reply_heap = Vec::new();
                } else {
                    slot.reply_heap.clear();
                }
                slot.replied = 0;
                slot.force_heap = false;
                if state.pool.len() < 4 {
                    state.pool.push(slot);
                }
            }
        });
    }
}

pub(crate) const fn is_fast_id(id: u64) -> bool {
    id & FAST_ASK_BIT != 0
}

pub(crate) fn with_fast_request<R>(id: u64, work: impl FnOnce(&[u8]) -> R) -> Option<R> {
    FAST_ASKS.with(|cell| {
        let state = cell.borrow();
        let slot = state.active.iter().rev().find(|s| s.id == id)?;
        Some(work(&slot.request))
    })
}

pub(crate) fn find_fast_request(id: u64) -> Option<Arc<dyn Any + Send + Sync>> {
    with_fast_request(id, |bytes| Arc::new(bytes.to_vec()) as Arc<dyn Any + Send + Sync>)
}

#[derive(Clone, Copy)]
pub(crate) struct Asker {
    pub(super) host: u64,
    call: Call,
}

impl Asker {
    pub(crate) fn new(host: u64, call: Call) -> Self {
        Self { host, call }
    }

    pub(super) fn draws_symbol(&self, name: &str) -> bool {
        if name.is_empty() || name.len() > 128 {
            return false;
        }
        let mut request = Writer(Vec::new());
        request.string(name).is_some()
            && self.ask_with(SYMBOL_LOOKUP, &mut request.0, |reply| Some(reply == [1])) == Some(true)
    }

    pub(crate) fn image_dimensions(&self, name: &str) -> Option<[f64; 2]> {
        if name.is_empty() {
            return None;
        }
        let mut request = Writer(Vec::new());
        request.string(name)?;
        self.ask_with(IMAGE_DIMENSIONS, &mut request.0, super::input::size)
    }

    pub(super) fn gradient_colors(&self, name: &str, points: &[f64]) -> Option<Vec<[f64; 4]>> {
        use super::input::{list, number, packet};
        let mut request = Writer(Vec::new());
        request.string(name)?;
        request.floats(points)?;
        self.ask_with(GRADIENT_COLORS, &mut request.0, |reply| packet(reply, |values| {
            let colors = list(values)?;
            if colors.len() != points.len() { return None }
            colors.iter().map(|&color| {
                let &[r, g, b, a] = list(color)? else { return None };
                let rgba = [number(r)?, number(g)?, number(b)?, number(a)?];
                rgba.iter().all(|n| n.is_finite()).then_some(rgba)
            }).collect()
        }))
    }

    pub(crate) fn ask_with<R>(
        &self,
        kind: u32,
        request: &mut Vec<u8>,
        parse: impl FnOnce(&[u8]) -> Option<R>,
    ) -> Option<R> {
        if DISPLAY_TICK.get() && kind == MEDIA { return None; }
        let (id, len) = FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            state.seq = state.seq.wrapping_add(1) & !FAST_ASK_BIT;
            if state.seq == 0 {
                state.seq = 1;
            }
            let id = FAST_ASK_BIT | state.seq;
            let mut slot = state.pool.pop().unwrap_or_else(FastSlot::new);
            slot.id = id;
            slot.replied = 0;
            slot.force_heap = false;
            std::mem::swap(&mut slot.request, request);
            let len = slot.request.len();
            state.active.push(slot);
            (id, len)
        });
        let mut guard = FastGuard { request, into: None, active: true };
        (self.call)(self.host, kind, id, len);
        guard.active = false;
        let mut slot = FAST_ASKS.with(|cell| cell.borrow_mut().active.pop())?;
        std::mem::swap(&mut slot.request, guard.request);
        let out = slot.reply().and_then(parse);
        slot.request.clear();
        if slot.reply_heap.capacity() > FAST_MAX_RETAIN {
            slot.reply_heap = Vec::new();
        } else {
            slot.reply_heap.clear();
        }
        slot.replied = 0;
        slot.force_heap = false;
        FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            if state.pool.len() < 4 {
                state.pool.push(slot);
            }
        });
        out
    }

    pub(crate) fn private_label(&self, name: &str, format: &str) -> Option<(u64, Option<String>)> {
        let mut request = named(name)?;
        let mut reply = Vec::new();
        if !self.ask_into(PRIVATE_LABEL, &mut request, &mut reply) {
            return None;
        }
        let end = reply.len().checked_sub(8)?;
        let page = u64::from_le_bytes(reply[end..].try_into().ok()?);
        reply.truncate(end);
        if reply.pop()? == 0 {
            return Some((page, None));
        }
        let mut text = String::from_utf8(reply).ok()?;
        if let Some((before, after)) = format.split_once("%@") {
            text.insert_str(0, before);
            text.push_str(after);
        }
        Some((page, Some(text)))
    }

    pub(crate) fn ask_into(&self, kind: u32, request: &mut Vec<u8>, buf: &mut Vec<u8>) -> bool {
        buf.clear();
        let (id, len) = FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            state.seq = state.seq.wrapping_add(1) & !FAST_ASK_BIT;
            if state.seq == 0 {
                state.seq = 1;
            }
            let id = FAST_ASK_BIT | state.seq;
            let mut slot = state.pool.pop().unwrap_or_else(FastSlot::new);
            slot.id = id;
            slot.replied = 0;
            slot.force_heap = true;
            std::mem::swap(&mut slot.request, request);
            std::mem::swap(&mut slot.reply_heap, buf);
            let len = slot.request.len();
            state.active.push(slot);
            (id, len)
        });
        let mut guard = FastGuard { request, into: Some(buf), active: true };
        (self.call)(self.host, kind, id, len);
        guard.active = false;
        let Some(mut slot) = FAST_ASKS.with(|cell| cell.borrow_mut().active.pop()) else {
            return false;
        };
        std::mem::swap(&mut slot.request, guard.request);
        if let Some(out) = guard.into.as_deref_mut() {
            std::mem::swap(&mut slot.reply_heap, out);
        }
        let replied = slot.replied == 2;
        slot.request.clear();
        if slot.reply_heap.capacity() > FAST_MAX_RETAIN {
            slot.reply_heap = Vec::new();
        } else {
            slot.reply_heap.clear();
        }
        slot.replied = 0;
        slot.force_heap = false;
        FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            if state.pool.len() < 4 {
                state.pool.push(slot);
            }
        });
        replied
    }

    pub(crate) fn refuse(&self, reason: String) {
        let mut bytes = reason.into_bytes();
        self.ask_with(REFUSAL, &mut bytes, |_| Some(()));
    }
}

pub(crate) fn answer(request: u64, bytes: Option<&[u8]>) -> bool {
    let Some(bytes) = bytes.filter(|bytes| bytes.len() <= 16 << 20) else {
        return false;
    };
    if is_fast_id(request) {
        return FAST_ASKS.with(|cell| {
            let mut state = cell.borrow_mut();
            let Some(slot) = state.active.iter_mut().rev().find(|s| s.id == request) else {
                return false;
            };
            if !slot.force_heap && bytes.len() <= FAST_INLINE_CAP {
                slot.reply_inline[..bytes.len()].copy_from_slice(bytes);
                slot.reply_inline_len = bytes.len() as u8;
                slot.replied = 1;
            } else {
                slot.reply_heap.clear();
                slot.reply_heap.extend_from_slice(bytes);
                slot.replied = 2;
            }
            true
        });
    }
    if crate::find::<Vec<u8>>(request).is_none() {
        return false;
    }
    let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((replied, buf)) = answers.get_mut(&request) {
        buf.clear();
        buf.extend_from_slice(bytes);
        *replied = true;
    } else {
        answers.insert(request, (true, bytes.to_vec()));
    }
    true
}

pub(crate) fn append_element(page: &Session<'_>, instance: u32, bytes: &mut Vec<u8>) -> Option<()> {
    append_rows(page, instance, None, None, false, Rows::Element, bytes)
}

/// The record from which a host builds the element itself.
pub(super) fn append_target(page: &Session<'_>, instance: u32, bytes: &mut Vec<u8>) -> Option<()> {
    append_rows(page, instance, None, None, false, Rows::Target(None), bytes)
}

pub(super) fn append_slot(page: &Session<'_>, instance: u32, restriction: Option<Value>, motion: Option<(f64, HandedMotion)>, bytes: &mut Vec<u8>) -> Option<()> {
    append_rows(page, instance, None, restriction.map(|role| (69, role)), false, Rows::Target(motion), bytes)
}

pub(super) fn append_press(page: &Session<'_>, instance: u32, bytes: &mut Vec<u8>) -> Option<()> {
    append_rows(page, instance, None, None, false, Rows::Press, bytes)
}

pub(super) fn append_text_hit(page: &Session<'_>, instance: u32, right_to_left: bool, bytes: &mut Vec<u8>) -> Option<()> {
    if right_to_left {
        append_rows(page, instance, None, None, true, Rows::Element, bytes)
    } else {
        append_text_measure(page, instance, bytes)
    }
}

pub(crate) fn append_text_measure(
    page: &Session<'_>,
    instance: u32,
    bytes: &mut Vec<u8>,
) -> Option<()> {
    let mut w = Writer(std::mem::take(bytes));
    let result = (|| -> Option<()> {
        let own_item = page.instances().get(instance as usize)?;
        let own_slice = own_item.properties.slice(page.properties())?;
        let keep_ink = own_slice.iter().any(|p| {
            p.action.is_none()
                && matches!(p.key, 67 | 125)
                && !matches!(p.value, Value::Null)
        });
        w.byte(own_item.kind)?;
        let count_pos = w.0.len();
        w.u32(0)?;
        let mut count = 0u32;
        for p in own_slice {
            if p.action.is_none() && is_text_measure_key(p.key, keep_ink) {
                count = count.checked_add(1)?;
                w.put(&p.key.to_le_bytes())?;
                w.value(page.values(), p.value, 0)?;
            }
        }
        w.0[count_pos..count_pos + 4].copy_from_slice(&count.to_le_bytes());

        let mut next = own_item.parent;
        let mut depth = 1usize;
        while let Some(at) = next {
            depth += 1;
            if depth > 512 {
                return None;
            }
            let item = page.instances().get(at as usize)?;
            let slice = item.properties.slice(page.properties())?;
            next = item.parent;
            let mut anc_count = 0u32;
            let mut anc_pos = 0usize;
            for p in slice {
                if p.action.is_none() && is_text_inherited(p.key, keep_ink) {
                    if anc_count == 0 {
                        w.byte(item.kind)?;
                        anc_pos = w.0.len();
                        w.u32(0)?;
                    }
                    anc_count = anc_count.checked_add(1)?;
                    w.put(&p.key.to_le_bytes())?;
                    w.value(page.values(), p.value, 0)?;
                }
            }
            if anc_count > 0 {
                w.0[anc_pos..anc_pos + 4].copy_from_slice(&anc_count.to_le_bytes());
            }
        }
        Some(())
    })();
    *bytes = w.0;
    result
}

pub(crate) fn lettered(instance: u32, copy: u8) -> Option<u32> {
    (instance < 1 << COPY_SHIFT && copy < 64).then_some(SHOWN_LETTERS | u32::from(copy) << COPY_SHIFT | instance)
}

pub(crate) fn effect_instance(number: u64) -> u32 {
    EFFECT | number as u32
}

pub(super) fn effect_number(page: &Snapshot<'_, '_>, instance: u32) -> Option<u64> {
    let effect = page.effects.iter().find(|effect| effect_instance(effect.number) == instance)?;
    Some(effect.number)
}

fn effect_into(page: &Snapshot<'_, '_>, instance: u32, bytes: &mut Vec<u8>) -> Option<()> {
    let effect = page.effects.iter().find(|effect| effect_instance(effect.number) == instance)?;
    bytes.clear();
    let mut w = Writer(std::mem::take(bytes));
    let written = (|| {
        w.byte(Kind::Media as u8)?;
        let Some((ink, _)) = effect.tint(&page.layout.theme) else {
            w.count(1)?;
            w.put(&29u16.to_le_bytes())?;
            w.byte(5)?;
            return w.string(&effect.name);
        };
        w.count(2)?;
        w.put(&INK_KEY.to_le_bytes())?;
        w.byte(5)?;
        w.string(ink)?;
        w.put(&29u16.to_le_bytes())?;
        w.byte(5)?;
        let is_marked = MediaSource::read(&effect.name).is_some_and(|source| source.has("tint"));
        w.string(&if is_marked { effect.name.clone() } else { format!("{}:tint", effect.name) })
    })();
    *bytes = w.0;
    written
}

#[cfg(test)]
pub(crate) fn shown_element(page: &Snapshot<'_, '_>, instance: u32, labels: &[Vec<u8>]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(512);
    shown_element_into(page, instance, labels, None, &mut bytes)?;
    Some(bytes)
}

pub(crate) fn shown_element_into(
    page: &Snapshot<'_, '_>,
    instance: u32,
    labels: &[Vec<u8>],
    handed_motion: Option<HandedMotion>,
    bytes: &mut Vec<u8>,
) -> Option<()> {
    if instance & EFFECT == EFFECT {
        return effect_into(page, instance, bytes);
    }
    if instance & (SHOWN_LETTERS | CONTROL_RESOURCE) == CONTROL_RESOURCE {
        bytes.clone_from(labels.get((instance ^ CONTROL_RESOURCE) as usize)?);
        return Some(());
    }
    if instance & (SHOWN_LETTERS | SCROLL_STYLE) == 0 {
        return element_into(page, instance, handed_motion, bytes);
    }
    if instance & SHOWN_LETTERS == 0 {
        let item = page.session.instances().get((instance ^ SCROLL_STYLE) as usize)?;
        if item.kind != Kind::Scroll as u8 { return None; }
        let mut props = item.properties.slice(page.session.properties())?.iter().filter(|p| {
            p.action.is_none() && super::document::node_facts::SCROLL_STYLE.iter().any(|&key| key as u16 == p.key)
        });
        bytes.clear();
        let mut w = Writer(std::mem::take(bytes));
        w.count(props.clone().count())?;
        for p in &mut props {
            w.put(&p.key.to_le_bytes())?;
            w.value(page.session.values(), p.value, 0)?;
        }
        *bytes = w.0;
        return Some(());
    }
    let copy = (instance & !SHOWN_LETTERS) >> COPY_SHIFT;
    let instance = instance & ((1 << COPY_SHIFT) - 1);
    let letters = page.layout.letters(page.layout.element(instance as usize)?)?;
    let color = if copy == 0 { None } else { Some(&*letters.color.as_ref()?.0) };
    bytes.clear();
    append_rows(page.session, instance, Some((&letters.text, color)), None, turned(page, instance), Rows::Element, bytes)
}

fn turned(page: &Snapshot<'_, '_>, instance: u32) -> bool {
    let says = page.session.instances().get(instance as usize).is_some_and(|i| [Kind::Text as u8, Kind::StepSlider as u8, Kind::Segments as u8].contains(&i.kind));
    says && page.layout.element(instance as usize).is_some_and(|e| page.layout.indents_from_right(e))
}

fn content_override(page: &Snapshot<'_, '_>, instance: u32) -> Option<(u16, Value)> {
    let item = page.session.instances().get(instance as usize)?;
    match Kind::from_code(item.kind) {
        Some(Kind::Segments) => {
            let element = page.layout.element(instance as usize)?;
            let position = page.display.drawing().and_then(|s| s.moved_selection(page.layout, element));
            position.map(|p| (POSITION_KEY, Value::Double(p)))
        }
        Some(Kind::StepSlider) => {
            let place = page.display.thumb(item.identity);
            place.map(|p| (VALUE_KEY, Value::Int(StepSlider::index(p.position, usize::MAX) as i64)))
        }
        Some(Kind::Text | Kind::Image) => page.layout.content_override(page.session, item),
        _ => None,
    }
}

fn drawn_on_parent(key: u16) -> bool {
    matches!(key, KEYFRAMES_KEY | 59 | 75 | 85..=87 | 115 | 135 | 173 | 177..=180 | 288)
}

pub(crate) fn element_into(page: &Snapshot<'_, '_>, instance: u32, handed_motion: Option<HandedMotion>, bytes: &mut Vec<u8>) -> Option<()> {
    let moved = content_override(page, instance);
    bytes.clear();
    let is_media = page.session.instances().get(instance as usize)?.kind == Kind::Media as u8;
    let motion = is_media.then(|| (f64::INFINITY, handed_motion.unwrap_or_default()));
    append_rows(page.session, instance, None, moved, turned(page, instance), Rows::Target(motion), bytes)
}

pub(crate) fn emitter(
    page: &Snapshot<'_, '_>,
    element: u32,
    settings: Value,
    size: [f64; 2],
    previous: Option<(u64, bool)>,
) -> Option<(Vec<u8>, u64, bool)> {
    let mut w = Writer(Vec::with_capacity(320));
    w.byte(Kind::Particles as u8)?;
    let Some(emitter) = page.layout.hosted_emitter(element) else {
        w.byte(0)?;
        return Some((w.0, 0, false));
    };
    let values = page.session.values();
    let mut modes = ["point", "volume", "unordered"];
    if let Value::Record(id) = settings {
        let (keys, fields) = values.record(id).ok()?;
        for (&key, &field) in keys.iter().zip(fields) {
            let Value::String(id) = field else { continue };
            match values.string(key).ok()? {
                "shape" => modes[0] = values.string(id).ok()?,
                "mode" => modes[1] = values.string(id).ok()?,
                "renderMode" => modes[2] = values.string(id).ok()?,
                _ => {}
            }
        }
    }
    let action = w.0.len();
    w.byte(0)?;
    let [x, y] = emitter.area.center;
    let [width, height] = emitter.area.size;
    w.floats(&[x * size[0], y * size[1], width * size[0], height * size[1]])?;
    for mode in modes { w.string(mode)?; }
    let start = w.0.len();
    let burst = emitter.burst.unwrap_or(0.);
    w.floats(&[burst])?;
    w.byte(emitter.hidden.into())?;
    let spill = emitter.cells.iter().map(|cell| {
        let [velocity, range, _, _, _, _, scale, spread, growth, ax, ay] = cell.motion;
        let life = cell.rates.lifetime + cell.rates.lifetime_range;
        let travel = life * (velocity.abs() + range.abs() + life * ax.hypot(ay) / 2.);
        travel + cell.size * std::f64::consts::FRAC_1_SQRT_2 * (scale.abs() + spread.abs() + growth.max(0.) * life)
    }).fold(0., f64::max);
    w.floats(&[spill])?;
    w.cells(&emitter)?;
    let mut hash = WordHasher::default();
    hash.write_u64(page.resources);
    hash.write(&w.0[start..]);
    let key = hash.finish().max(1);
    let replace = previous.is_none_or(|old| old.0 != key);
    let playback = replace || previous.is_none_or(|old| old.1 != emitter.playing);
    w.0[action] = 1 | (u8::from(replace) << 1) | (u8::from(playback) << 2) | (u8::from(emitter.playing && burst <= 0.) << 3);
    if !replace { w.0.truncate(start + 8); }
    if !emitter.playing { w.0[start..start + 8].fill(0); }
    Some((w.0, key, emitter.playing))
}

impl Writer {
    fn cells(&mut self, emitter: &loom_runtime::display::HostedEmitter<'_>) -> Option<()> {
        self.count(emitter.keys.len())?;
        for key in emitter.keys {
            self.floats(&[key.time])?;
            self.floats(&key.rgba)?;
        }
        self.count(emitter.cells.len())?;
        for cell in &emitter.cells {
            self.string(cell.image)?;
            self.count(25)?;
            self.floats(&[cell.rates.birth_rate, cell.rates.lifetime, cell.rates.lifetime_range])?;
            self.floats(&cell.motion)?;
            self.floats(&[cell.size])?;
            self.floats(&cell.color)?;
            self.floats(&cell.ranges)?;
            self.floats(&cell.speeds)?;
        }
        Some(())
    }
}

pub(crate) fn metal_shader(page: &Session<'_>, spec: Value, shader: &SceneShader) -> Option<Vec<u8>> {
    let mut w = Writer(vec![255]);
    w.shader(page.values(), spec, shader)?;
    Some(w.0)
}

pub(crate) fn counter_text(page: &Snapshot<'_, '_>, instance: u32, text: &str, phase: Option<f64>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let indent = phase.map(|x| (216, Value::Double(x)));
    append_rows(page.session, instance, Some((text, None)), indent, false, Rows::Counter, &mut bytes)?;
    Some(bytes)
}

pub(super) fn text_rows(page: &Snapshot<'_, '_>, instance: u32, text: &str, area: loom_runtime::model::Frame, label: Option<(Align, bool)>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for value in [area.x, area.y, area.width, area.height] { bytes.extend_from_slice(&value.to_le_bytes()); }
    if page.session.instances().get(instance as usize)?.kind == Kind::Text as u8 {
        append_text_measure(page.session, instance, &mut bytes)?;
    } else {
        append_rows(page.session, instance, Some((text, None)), None, false, label.map_or(Rows::Element, |(align, wraps)| Rows::Label { align, wraps, every_line: wraps, suffix: None }), &mut bytes)?;
    }
    Some(bytes)
}

pub(crate) fn field_text(page: &Snapshot<'_, '_>, instance: u32, text: &str, (align, wraps): (Align, bool), suffix: Option<(usize, [f64; 4])>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    append_rows(page.session, instance, Some((text, None)), None, false, Rows::Label { align, wraps, every_line: false, suffix }, &mut bytes)?;
    Some(bytes)
}

pub(super) struct HostedMotion {
    pub enter: Option<HostedSide>,
    pub exit: Option<HostedSide>,
    moves: Option<Curve>,
    glides: Option<Curve>,
}

#[derive(Default)]
pub(crate) struct HandedMotion {
    pub scrolled: bool,
    pub held: Option<bool>,
    pub enter: Vec<Handed>,
    pub level: Option<f64>,
    pub exit: Option<[u64; 2]>,
    pub grows_from_pivot: bool,
}

impl HostedMotion {
    pub(super) fn of(page: &Session<'_>, instance: u32, longest: f64) -> Option<Self> {
        let values = page.values();
        let props = page.instances().get(instance as usize)?.properties.slice(page.properties())?;
        let last = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map(|p| p.value);
        let Value::String(text) = last(TRANSITION_KEY)? else { return None };
        let text = values.string(text).ok().filter(|text| text.contains('|'))?;
        let (animation, own) = last(ANIMATION_KEY).map_or((0., None), |value| curve(values, value));
        let side = |text, enters| hosted(Side::read(text, parse_double), own, animation, enters, longest);
        let bounded = |c: Curve| Curve::new(c.kind, c.duration.min(longest), c.delay.min(longest));
        let (enter, exit) = sides(text);
        let moves = (animation > 0.).then(|| bounded(own.unwrap_or(Curve::named("easeInOut", animation, 0.))));
        let glides = bounded(Side::read("", parse_double).timing(own, animation).1);
        Some(Self {
            enter: side(enter, true),
            exit: exit.and_then(|exit| side(exit, false)),
            moves,
            glides: Some(glides).filter(|_| moves != Some(glides)),
        })
    }
}

impl HandedMotion {
    fn write(&self, own: Option<&HostedMotion>, w: &mut Writer) -> Option<()> {
        let moves = own.and_then(|own| own.moves);
        let glides = own.and_then(|own| own.glides);
        let enters = !self.enter.is_empty();
        let level = self.level.filter(|_| enters);
        let flags = 0x80 | u8::from(enters)
            | u8::from(level.is_some()) << 1
            | u8::from(self.exit.is_some()) << 2
            | u8::from(self.grows_from_pivot) << 3
            | u8::from(moves.is_some()) << 4
            | u8::from(glides.is_some()) << 5;
        w.byte(flags)?;
        if enters { Handed::hosted(&self.enter, false, w)?; }
        if let Some(level) = level { w.floats(&[level])?; }
        if let Some(exit) = self.exit { for number in exit { w.u64(number)?; } }
        if let Some(curve) = moves { w.curve(curve)?; }
        if let Some(curve) = glides { w.curve(curve)?; }
        Some(())
    }
}

/// `Target` is an element with the actions and slots that a host connects to it.
enum Rows { Element, Label { align: Align, wraps: bool, every_line: bool, suffix: Option<(usize, [f64; 4])> }, Target(Option<(f64, HandedMotion)>), Press, Counter, Inspection { alone: bool } }

const LEVELS: u32 = 512;

pub(super) fn append_inspected(page: &Session<'_>, instance: u32, bytes: &mut Vec<u8>) -> Option<()> {
    append_rows(page, instance, None, None, false, Rows::Inspection { alone: false }, bytes)
}

#[derive(Clone, Copy)]
pub(super) struct Above {
    start: u32,
    end: u32,
    levels: u32,
}

pub(super) fn append_inspected_below(
    page: &Session<'_>,
    instance: u32,
    parent: Option<Above>,
    w: &mut Writer,
) -> Option<Above> {
    append_rows(page, instance, None, None, false, Rows::Inspection { alone: true }, &mut w.0)?;
    let start = w.0.len() as u32;
    let mut levels = 0;
    let mut next = page.instances().get(instance as usize)?.parent;
    while let Some(at) = next {
        levels += 1;
        if levels >= LEVELS {
            return None;
        }
        let item = page.instances().get(at as usize)?;
        append_passed_down(page, item, false, w)?;
        next = item.parent;
        if let Some(above) = parent {
            w.0.extend_from_within(above.start as usize..above.end as usize);
            levels += above.levels;
            next = None;
        }
    }
    (levels < LEVELS).then_some(Above { start, end: w.0.len() as u32, levels })
}

#[cfg(test)]
thread_local! { pub(super) static LEVELS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[inline]
fn append_passed_down(page: &Session<'_>, item: &loom_runtime::session::Instance, presses: bool, w: &mut Writer) -> Option<()> {
    #[cfg(test)]
    LEVELS_READ.set(LEVELS_READ.get() + 1);
    let mut count = 0u32;
    let mut count_pos = 0usize;
    for p in item.properties.slice(page.properties())? {
        if p.action.is_none() && (is_inherited(p.key) || presses && p.key == 48) {
            if count == 0 {
                w.byte(item.kind)?;
                count_pos = w.0.len();
                w.u32(0)?;
            }
            count = count.checked_add(1)?;
            w.put(&p.key.to_le_bytes())?;
            w.value(page.values(), p.value, 0)?;
        }
    }
    if count > 0 {
        w.0[count_pos..count_pos + 4].copy_from_slice(&count.to_le_bytes());
    }
    Some(())
}

fn append_rows(
    page: &Session<'_>,
    instance: u32,
    letters: Option<(&str, Option<&str>)>,
    moved: Option<(u16, Value)>,
    turned: bool,
    rows: Rows,
    bytes: &mut Vec<u8>,
) -> Option<()> {
    let counter = matches!(rows, Rows::Counter);
    let replaced = |key: u16| {
        letters.is_some_and(|(_, color)| OWN_TEXT.contains(&key) || key == INK_KEY && color.is_some())
    };
    let shown = letters.map_or([None, None], |(text, color)| [Some((TEXT_KEY, text)), color.map(|color| (INK_KEY, color))]);
    let mut w = Writer(std::mem::take(bytes));
    let result = (|| -> Option<()> {
        let mut next = Some(instance);
        let mut depth = 0;
        while let Some(at) = next {
            depth += 1;
            if depth > LEVELS {
                return None;
            }
            let item = page.instances().get(at as usize)?;
            let own = at == instance;
            let is_drawn_still = matches!(Kind::from_code(item.kind), Some(Kind::Text | Kind::Image));
            let slice = item.properties.slice(page.properties())?;
            next = item.parent;
            if own {
                let mut count = 0u32;
                let is_text = item.kind == Kind::Text as u8;
                w.byte(item.kind)?;
                let count_pos = w.0.len();
                w.u32(0)?;
                if counter {
                    let monospaced = slice.iter().rev().find(|p| p.key == 53 && p.action.is_none()).is_some_and(|p| p.value == Value::Bool(true));
                    if !monospaced {
                        w.put(&53u16.to_le_bytes())?;
                        w.byte(5)?;
                        w.string("digits")?;
                        count += 1;
                    }
                    w.put(&27u16.to_le_bytes())?;
                    w.byte(3)?;
                    w.u64(1)?;
                    count += 1;
                }
                let held = if let Rows::Target(Some((_, motion))) = &rows { motion.held } else { None };
                if let Some(held) = held {
                    count = 1;
                    w.put(&41u16.to_le_bytes())?;
                    w.value(page.values(), Value::Bool(held), 0)?;
                }
                let mut effects = [0; 6];
                for p in slice {
                    if held.is_some() && p.key == 41 && p.value != Value::Bool(true) { continue; }
                    if counter && (matches!(p.key, 27 | 131..=134 | 145 | 216 | 271) || p.key == 28 && moved.is_some() || p.key == 53 && p.value != Value::Bool(true)) { continue; }
                    if let Rows::Label { wraps, every_line, .. } = rows && (matches!(p.key, ALIGN_KEY | DIRECTION_KEY) || wraps && p.key == LINE_LIMIT_KEY && (every_line || p.value == Value::Int(1))) { continue; }
                    if !super::style::native_property(p.key) {
                        continue;
                    }
                    if p.action.is_none() && !replaced(p.key) && (matches!(rows, Rows::Inspection { .. })
                        || !(is_text && p.key == DIRECTION_KEY || is_drawn_still && drawn_on_parent(p.key)))
                    {
                        if p.key >= 73 && super::style::host_effect(page.values(), p.key, p.value, &mut effects)? {
                            continue;
                        }
                        count = count.checked_add(1)?;
                        w.put(&p.key.to_le_bytes())?;
                        let value = match (p.key, p.value) {
                            (65, Value::List(range)) => Value::Int(range.count.into()),
                            (65, _) => Value::Int(0),
                            (_, value) => value,
                        };
                        w.value(page.values(), value, 0)?;
                    }
                }
                if effects != [0; 6] {
                    count = count.checked_add(1)?;
                    w.put(&HOST_EFFECTS_KEY.to_le_bytes())?;
                    let [surface, paint, layer, physics, body, state] = effects;
                    let flags = u8::from(surface != 0)
                        | u8::from(surface | paint | state != 0) << 1
                        | u8::from(surface | paint | layer | physics | body != 0) << 2
                        | u8::from(physics != 0) << 3
                        | u8::from(body != 0) << 4
                        | u8::from(state != 0) << 5;
                    w.byte(flags)?;
                }
                if matches!(rows, Rows::Target(_) | Rows::Inspection { .. }) {
                    for p in slice {
                        // Keys of properties end far below these two bits.
                        let (bit, wire) = match (p.action, p.binding) {
                            (Some(_), _) if matches!(p.key, 130 | 171 | 185 | 212 | 213 | 255 | 267 | 268 | 275 | 277) => continue,
                            (Some(action), _) => (0x8000, action.0),
                            (None, Some(slot)) if p.key == 37 => (0x4000, slot.0),
                            _ => continue,
                        };
                        count = count.checked_add(1)?;
                        w.put(&(p.key | bit).to_le_bytes())?;
                        w.value(page.values(), Value::Int(wire.into()), 0)?;
                    }
                }
                if let Rows::Target(Some((longest, handed_motion))) = &rows
                    && !handed_motion.scrolled
                    && let own = HostedMotion::of(page, instance, *longest)
                    && (own.is_some() || handed_motion.exit.is_some() || !handed_motion.enter.is_empty())
                {
                    count = count.checked_add(1)?;
                    w.put(&HOSTED_MOTION_KEY.to_le_bytes())?;
                    handed_motion.write(own.as_ref(), &mut w)?;
                }
                if page.is_protected(item.identity)
                    || matches!(rows, Rows::Target(Some(_))) && loom_runtime::controls::field_capture::protected_ancestor(page, instance as usize)
                {
                    count = count.checked_add(1)?;
                    w.put(&164u16.to_le_bytes())?;
                    w.value(page.values(), Value::Bool(true), 0)?;
                }
                for (key, text) in shown.into_iter().flatten() {
                    count = count.checked_add(1)?;
                    w.put(&key.to_le_bytes())?;
                    w.byte(5)?;
                    w.string(text)?;
                }
                if let (Rows::Label { suffix: Some((at, ink)), .. }, Some((text, _))) = (&rows, letters) {
                    count = count.checked_add(1)?;
                    w.put(&SPANS_KEY.to_le_bytes())?;
                    w.byte(6)?;
                    w.count(2)?;
                    for (part, ink) in [(text.get(..*at)?, None), (text.get(*at..)?, Some(ink))] {
                        w.fields(1 + usize::from(ink.is_some()))?;
                        w.string("text")?;
                        w.byte(5)?;
                        w.string(part)?;
                        if let Some([r, g, b, a]) = ink.map(|ink| ink.map(|c| (c * 255.).round() as u8)) {
                            w.string("color")?;
                            w.byte(5)?;
                            w.string(&format!("#{r:02x}{g:02x}{b:02x}{a:02x}"))?;
                        }
                    }
                }
                if let Rows::Label { align, .. } = rows {
                    count = count.checked_add(1)?;
                    w.put(&ALIGN_KEY.to_le_bytes())?;
                    w.byte(5)?;
                    w.string(match align {
                        Align::Center => "center",
                        Align::End => "end",
                        _ => "start",
                    })?;
                }
                if turned {
                    count = count.checked_add(1)?;
                    w.put(&DIRECTION_KEY.to_le_bytes())?;
                    w.byte(5)?;
                    w.string("rightToLeft")?;
                }
                if let Some((key, value)) = moved {
                    count = count.checked_add(1)?;
                    w.put(&key.to_le_bytes())?;
                    w.value(page.values(), value, 0)?;
                }
                w.0[count_pos..count_pos + 4].copy_from_slice(&count.to_le_bytes());
                if matches!(rows, Rows::Inspection { alone: true }) {
                    break;
                }
            } else {
                append_passed_down(page, item, matches!(rows, Rows::Press), &mut w)?;
            }
        }
        Some(())
    })();
    *bytes = w.0;
    result
}

pub(crate) fn named(name: &str) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::with_capacity(name.len() + 4));
    w.string(name)?;
    Some(w.0)
}

pub(crate) fn segment_picture(name: &str) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    w.byte(Kind::Image as u8)?;
    w.count(1)?;
    w.put(&29u16.to_le_bytes())?;
    w.byte(5)?;
    w.string(name)?;
    Some(w.0)
}

fn mask_pixels(height: f64, scale: f64) -> [usize; 2] {
    let pixels = |n: f64| n.ceil().clamp(1., 16384.) as usize;
    if !scale.is_finite() { return [1, 1]; }
    [pixels(scale), if height.is_finite() { pixels(height * scale) } else { 1 }]
}

fn backdrop_scale(density: f64, scale: f64) -> f64 {
    (density / scale.max(1.)).min(1.)
}

#[test]
fn panel_packets_bound_blur_pixels_and_capture_density() {
    assert_eq!(mask_pixels(10.2, 2.), [2, 21]);
    assert_eq!(mask_pixels(1e20, 2.), [2, 16384]);
    assert_eq!(mask_pixels(f64::INFINITY, f64::NAN), [1, 1]);
    assert_eq!(mask_pixels(20., 1e20), [16384, 16384]);
    assert_eq!(backdrop_scale(1., 2.), 0.5);
    assert_eq!(backdrop_scale(2., 1.), 1.);
}

pub(crate) fn panel(page: &Snapshot<'_, '_>, instance: u32, style: &mut Style, before: Option<&Style>) -> Option<Vec<u8>> {
    let item = page.session.instances().get(instance as usize)?;
    let element = page.layout.element(instance as usize)?;
    let props = item.properties.slice(page.session.properties())?;
    let prop = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map_or(Value::Null, |p| p.value);
    let values = page.session.values();
    let field = |record, name| {
        let Value::Record(id) = record else { return None };
        let (keys, fields) = values.record(id).ok()?;
        keys.iter().zip(fields).find_map(|(&key, &value)| (values.string(key) == Ok(name)).then_some(value))
    };
    let text = |value| match value {
        Value::String(id) => values.string(id).ok(),
        _ => None,
    };
    let number = |value| values.double(value).filter(|n| n.is_finite()).unwrap_or_default();
    let backdrop = prop(87);
    let segments = item.kind == Kind::Segments as u8;
    let [_, _, width, height] = style.frame;
    let flags = style.flags;
    let limit = (width.min(height) * 0.5).max(0.);
    let base = if segments { 0. } else { number(prop(19)) };
    let (radius, corners, smooth) = match page.layout.backdrop_corners(element).filter(|_| !segments) {
        Some((radii, smooth)) => {
            let mask = radii.into_iter().zip([1, 2, 8, 4]).fold(0, |mask, (r, bit)| if r > 0. { mask | bit } else { mask });
            (crate::mac_display::uniform_radius(radii).unwrap_or(base), mask, smooth)
        }
        None => (base, 15, false),
    };
    let mut w = Writer(Vec::with_capacity(96));
    w.floats(&[radius.min(limit)])?;
    w.byte(corners)?;
    w.byte(smooth.into())?;
    w.byte((!segments && values.truth(prop(42)).unwrap_or(false)).into())?;
    if style.kind != DISPLACEMENT && flags & (1 << 14) == 0 {
        w.byte(0)?;
        let interactive = field(backdrop, "interactive").is_some_and(|v| values.truth(v).unwrap_or(false));
        let hosted = flags & (1 << 15) != 0;
        let mask = if hosted && !segments { field(prop(79), "image") } else { None };
        w.byte(u8::from(interactive) | u8::from(mask.is_some()) << 1)?;
        w.string(if segments { "" } else { text(prop(80)).unwrap_or_default() })?;
        if let Some(image) = mask {
            match text(image) {
                Some(name) => w.string(name)?,
                None => w.string(&values.text(image).ok()?)?,
            }
        }
        if hosted {
            w.floats(&[crate::mac_display::glass::clip_radius(style)])?;
        } else if flags & 256 == 0 {
            let (changed, layout) = crate::mac_display::glass::template_layout(style, before);
            w.byte(changed.into())?;
            w.floats(&layout)?;
        }
    } else if style.kind == DISPLACEMENT {
        let value = |key| field(backdrop, key).map_or(0., number);
        let limit = loom_runtime::display::MotionLimits::of(page.session.trust()).blur;
        style.radii[0] = value("displacement").clamp(0., 256.);
        style.radii[1] = value("blur").clamp(0., limit);
        let changed = |i: usize| before.is_none_or(|old| old.radii[i] != style.radii[i]);
        w.byte(3)?;
        w.floats(&style.radii[..2])?;
        w.byte(u8::from(changed(0)) | u8::from(changed(1)) << 1)?;
    } else if style.args[3] > 0. {
        let replace = before.is_none_or(|old| old.args[3] == 0. || old.args[0] != style.args[0]);
        let mask = replace || before.is_none_or(|old| old.frame[3] != height || old.args[1..4] != style.args[1..4]);
        w.byte(2)?;
        w.floats(&style.args[..2])?;
        w.byte(u8::from(style.args[2] != 0.) | u8::from(replace) << 1 | u8::from(mask) << 2)?;
        let scale = style.args[3];
        let mask_height = height.clamp(1., 2048.);
        let [width, rows] = mask_pixels(mask_height, scale);
        w.floats(&[backdrop_scale(1.5, scale), mask_height])?;
        w.count(width)?;
        w.count(rows)?;
    } else {
        let name = field(backdrop, "material").and_then(text);
        let layer = flags & 8 != 0;
        let mask = field(prop(79), "image").and_then(text).filter(|_| flags & 16 == 0);
        w.byte(1)?;
        for variants in crate::mac_display::glass::material_variants(flags) {
            w.byte(variants)?;
        }
        w.string(name.unwrap_or_default())?;
        w.floats(&[(if layer { radius } else { base }).clamp(0., limit)])?;
        w.byte(if layer { corners } else { 15 })?;
        w.string(mask.unwrap_or_default())?;
    }
    Some(w.0)
}

pub(crate) fn append_title(title: &str, size: f32, weight: Option<&str>, design: Option<&str>, color: Option<u32>, smooth: bool, centers: bool, bytes: &mut Vec<u8>) -> Option<()> {
    let mut w = Writer(std::mem::take(bytes));
    let result = (|| -> Option<()> {
        w.byte(3)?;
        let centered = centers || design == Some("rounded") && title.chars().nth(1).is_none();
        let fields = [
            Some((0u16, title)), weight.map(|name| (26, name)), design.map(|name| (172, name)),
            centered.then_some((28, "center")),
        ];
        w.count(1 + fields.iter().flatten().count() + 2 * usize::from(color.is_some()) + usize::from(smooth))?;
        if let Some(tint) = color {
            w.put(&27u16.to_le_bytes())?;
            w.byte(3)?;
            w.u64(1)?;
            w.put(&INK_KEY.to_le_bytes())?;
            w.byte(5)?;
            w.string(&format!("#{tint:08x}"))?;
        }
        for (key, text) in fields.into_iter().flatten() {
            w.put(&key.to_le_bytes())?;
            w.byte(5)?;
            w.string(text)?;
        }
        if smooth {
            w.put(&145u16.to_le_bytes())?;
            w.byte(2)?;
        }
        w.put(&25u16.to_le_bytes())?;
        w.byte(4)?;
        w.floats(&[size.into()])?;
        Some(())
    })();
    *bytes = w.0;
    result
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn an_element_has_at_most_511_elements_above_it() {
        let page = crate::page::motion_tests::test_page("VStack { Rect() }.font(size: 13)");
        crate::page::with_page_snapshot(page, |s| {
            for (levels, fits) in [(0, true), (510, true), (511, false)] {
                let mut w = Writer(vec![7, 8, 9]);
                let found = append_inspected_below(s.session, 1, Some(Above { start: 1, end: 3, levels }), &mut w);
                assert_eq!(found.map(|above| above.levels), fits.then_some(levels + 1));
                assert!(w.0.ends_with(&[8, 9]));
            }
        }).unwrap();
        assert!(crate::free(page));
    }

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static REFUSED: AtomicUsize = AtomicUsize::new(0);
    /// What host 21 was asked to run besides `shop.price`.
    pub(crate) static OTHER_ASKS: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());
    /// The threads that host 21 was asked on for `shop.price`, a function it wrote itself.
    pub(crate) static PRICED_ON: std::sync::Mutex<Vec<std::thread::ThreadId>> = std::sync::Mutex::new(Vec::new());

    thread_local! {
        pub(crate) static SECRETS: std::cell::RefCell<Vec<(&'static str, &'static str)>> = std::cell::RefCell::default();
    }

    pub(crate) extern "C" fn native(host: u64, kind: u32, request: u64, length: usize) {
        let question = crate::find::<Vec<u8>>(request).unwrap();
        assert_eq!(question.len(), length);
        if kind == REFUSAL {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        ASKED.fetch_add(1, Ordering::Relaxed);
        if kind == PRIVATE_LABEL {
            let text = SECRETS.with_borrow(|secrets| secrets.iter().find(|(name, _)| name.as_bytes() == &question[4..]).map(|&(_, text)| text));
            assert!(answer(request, Some(&[text.unwrap_or_default().as_bytes(), &[text.is_some().into()], &[0; 8]].concat())));
            return;
        }
        if kind == GLASS_WAVES && host == 17 {
            assert!(answer(request, Some(&[1])));
            return;
        }
        let mut w = Writer(b"LPI1".to_vec());
        if kind == LINE_CARETS && host == 14 {
            w.byte(6).unwrap();
            w.count(6).unwrap();
            for value in [40., 16., 0., 8.25, 16.5, 24.75] {
                w.byte(4).unwrap();
                w.floats(&[value]).unwrap();
            }
            assert!(answer(request, Some(&w.0)));
            return;
        }
        // Hosts from 1000 on place as many carets as their number says, those from 2000 on with a step back.
        if kind == LINE_CARETS && host >= 1000 {
            let mut places: Vec<_> = (0..host % 1000).map(|at| at as f64 * 8.).collect();
            if host >= 2000 {
                places.swap(3, 4);
            }
            let width = places.len() as f64 * 8.;
            w.byte(6).unwrap();
            w.count(places.len() + 2).unwrap();
            for value in [width, 16.].into_iter().chain(places) {
                w.byte(4).unwrap();
                w.floats(&[value]).unwrap();
            }
            assert!(answer(request, Some(&w.0)));
            return;
        }
        if kind == TRANSLATION && host == 17 {
            assert!(answer(request, Some(b"word")));
            return;
        }
        // Host 21 also speaks its own language and writes its numbers with a comma.
        if kind == TRANSLATION && host == 21 {
            if question.as_slice() == b"greeting" {
                assert!(answer(request, Some(b"Saved")));
            }
            return;
        }
        if kind == LOCALE_FIELDS && host == 21 {
            let text = |text: &str| {
                let mut value = vec![5];
                value.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
                value.extend(text.as_bytes());
                value
            };
            let number = [&[3u8][..], &1i64.to_le_bytes()].concat();
            let fields = match question.first() {
                Some(7) => vec![text("."), text(","), text(" ")],
                Some(16) => vec![number; 6],
                _ => return,
            };
            w.byte(6).unwrap();
            w.count(fields.len()).unwrap();
            for field in fields {
                w.put(&field).unwrap();
            }
            assert!(answer(request, Some(&w.0)));
            return;
        }
        if kind == FUNCTION && host == 21 {
            if !question.windows(10).any(|at| at == b"shop.price") {
                OTHER_ASKS.lock().unwrap().push(question.to_vec());
            }
            if question.windows(10).any(|at| at == b"shop.price") {
                PRICED_ON.lock().unwrap().push(std::thread::current().id());
                w.byte(5).unwrap();
                w.string("$7").unwrap();
                assert!(answer(request, Some(&w.0)));
            }
            return;
        }
        if kind == FUNCTION && host == 3 {
            assert_eq!(**question, [&10u32.to_le_bytes(), b"time.media".as_slice(), &[0; 4]].concat());
            w.byte(4).unwrap();
            w.floats(&[1.75]).unwrap();
            assert!(answer(request, Some(&w.0)));
            return;
        }
        if kind == HOSTED_LINKS && host == 16 {
            let is_closed = question.windows(6).any(|at| at == b"closed");
            let links = if is_closed { [("One", "closed"), ("two", "locked")] } else { [("One", "first"), ("two", "second")] };
            w.byte(6).unwrap();
            w.count(2).unwrap();
            for (x, (label, target)) in [0., 24.].into_iter().zip(links) {
                w.byte(6).unwrap();
                w.count(6).unwrap();
                for text in [label, target] {
                    w.byte(5).unwrap();
                    w.string(text).unwrap();
                }
                for side in [x, 0., 16., 16.] {
                    w.byte(4).unwrap();
                    w.floats(&[side]).unwrap();
                }
            }
            assert!(answer(request, Some(&w.0)));
            return;
        }
        let image_size = host == 15 && kind == BUILTIN && question.first() == Some(&IMAGE_SIZE);
        if !image_size && (!matches!(kind, TEXT | PICTURE | CONTROL | HOSTED_CONTROL) || host == 2) {
            return;
        }
        w.byte(6).unwrap();
        w.count(2).unwrap();
        for side in [if host == 4 { 8. } else { 40. }, 16.] {
            w.byte(4).unwrap();
            w.floats(&[side]).unwrap();
        }
        assert!(answer(request, Some(&w.0)));
    }

    pub(crate) fn opening() -> Vec<u8> { opening_flags(0) }

    fn opening_flags(flags: i64) -> Vec<u8> { opening_mode(flags, false) }

    fn opening_mode(flags: i64, deferred: bool) -> Vec<u8> {
        let mut w = Writer(b"LPI1".to_vec());
        w.byte(6).unwrap();
        w.count(if deferred { 6 } else { 5 }).unwrap();
        w.byte(6).unwrap();
        w.count(8).unwrap();
        for side in [320., 480., 0., 1., 2.] {
            w.byte(4).unwrap();
            w.floats(&[side]).unwrap();
        }
        w.byte(3).unwrap();
        w.put(&flags.to_le_bytes()).unwrap();
        w.byte(0).unwrap();
        w.byte(3).unwrap();
        w.put(&1i64.to_le_bytes()).unwrap();
        for tag in [6, 6, 7] {
            w.byte(tag).unwrap();
            w.count(0).unwrap();
        }
        w.byte(6).unwrap();
        w.count(7).unwrap();
        for whole in [0i64, 3] {
            w.byte(3).unwrap();
            w.put(&whole.to_le_bytes()).unwrap();
        }
        for part in [0., 50., 0., 0.] {
            w.byte(4).unwrap();
            w.floats(&[part]).unwrap();
        }
        for count in [1, 4] {
            w.byte(6).unwrap();
            w.count(count).unwrap();
        }
        for part in [0.1, 0.2, 0.3, 1.] {
            w.byte(4).unwrap();
            w.floats(&[part]).unwrap();
        }
        if deferred {
            w.byte(2).unwrap();
        }
        w.0
    }

    pub(crate) fn hosted(hex: &str, host: u64) -> u64 {
        let document: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        hosted_document(&document, host)
    }

    pub(crate) fn hosted_document(document: &[u8], host: u64) -> u64 {
        hosted_surface(document, host, 0)
    }

    pub(crate) fn hosted_untrusted_document(document: &[u8], host: u64) -> u64 {
        let page = super::super::open_hosted(Some(document), 0, Some(&opening_flags(0)), Asker::new(host, native));
        assert_eq!(page.state, crate::DONE);
        page.id
    }

    pub(crate) fn hosted_surface(document: &[u8], host: u64, flags: i64) -> u64 {
        open_document(document, host, &opening_flags(flags))
    }

    pub(crate) fn deferred_document(document: &[u8], host: u64) -> u64 {
        deferred_document_with(document, host, 0)
    }

    pub(crate) fn deferred_document_with(document: &[u8], host: u64, flags: i64) -> u64 {
        open_document(document, host, &opening_mode(flags, true))
    }

    fn open_document(document: &[u8], host: u64, config: &[u8]) -> u64 {
        let page = super::super::open_hosted(Some(document), 2, Some(config), Asker::new(host, native));
        assert_eq!(page.state, crate::DONE);
        page.id
    }

    #[test]
    fn only_trusted_registered_text_asks_for_accessible_link_frames() {
        use loom_runtime::{access::{AccessHost, ToldRole}, model::Frame};
        struct Links;
        impl AccessHost for Links {
            fn hosted_links(&self, _: &loom_runtime::session::Session<'_>, _: u32, inner: Frame) -> Vec<(String, String, Frame)> {
                let rect = Frame { x: inner.x + 2., y: inner.y, width: 8., height: 8. };
                vec![("one".into(), "first".into(), rect), ("two".into(), "second".into(), Frame { x: inner.x + 18., ..rect })]
            }
        }
        let document = crate::page::motion_tests::test_document(r#"VStack {
            Text(spans: [["text": "one and two", "host": "label", "gen": 1]]).frame(width: 24, height: 20)
            Text("plain")
        }"#);
        for trust in [0, 2] {
            let id = crate::page::open_hosted(Some(&document), trust, Some(&opening()), Asker::new(1, native)).id;
            let handle = crate::find::<crate::page::PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            page.ensure_display().unwrap();
            let area = Frame { x: 0., y: 0., width: 320., height: 480. };
            let rows = page.told(&Links, area, &mut crate::page::Measurements::default()).unwrap().unwrap();
            assert_eq!(rows.len(), if trust == 2 { 4 } else { 2 });
            if trust == 2 {
                let clip = Frame { x: rows[1].frame.x, width: 20., ..area };
                let clipped = page.told(&Links, clip, &mut crate::page::Measurements::default()).unwrap().unwrap();
                assert_eq!((clipped[1].role, clipped[1].part, clipped[1].link.as_deref()), (ToldRole::Link, 1, Some("first")));
                assert_eq!((clipped[2].part, clipped[2].link.as_deref()), (2, Some("second")));
                assert_eq!((clipped[1].frame.width, clipped[2].frame.width), (8., 4.));
            }
            drop(guard);
            assert!(crate::free(id));
        }
    }

    #[test]
    fn a_scroll_style_request_returns_only_the_live_host_properties() {
        let page = super::super::motion_tests::test_page(r#"
            state shown = false
            ScrollView { Rect().frame(height: 300) }.id("list").scrollIndicators(shown).contentInsets(top: 5, bottom: 10)
        "#);
        let mut bytes = [0; 128];
        let answer = super::super::element_into(page, SCROLL_STYLE, &mut bytes);
        assert_eq!(answer.state, crate::DONE);
        assert_eq!(answer.id, 0);
        assert_eq!(&bytes[..4], &2u32.to_le_bytes());
        assert_eq!(&bytes[4..7], &[236, 0, 1]);
        assert_eq!(&bytes[7..9], &245u16.to_le_bytes());
        assert_eq!(super::super::element_into(page, SCROLL_STYLE | 1, &mut bytes).state, crate::REFUSED);
        assert!(crate::free(page));
    }

    #[test]
    fn a_page_asks_its_host_for_sizes_and_reports_why_it_refused() {
        let document = include_bytes!("../../../../Tests/Fixtures/format/format.v6.loomb");
        let open = |host| {
            super::super::open_hosted(
                Some(document),
                2,
                Some(&opening()),
                Asker::new(host, native),
            )
        };
        let page = open(1);
        assert_eq!(page.state, crate::DONE);
        assert!(ASKED.load(Ordering::Relaxed) > 0);
        assert_eq!(REFUSED.load(Ordering::Relaxed), 0);
        assert!(super::super::motion(page.id).length >= 9);
        let expected = super::super::element(page.id, 0);
        assert!(expected.length > 0);
        let expected_bytes = (*crate::find::<Vec<u8>>(expected.id).unwrap()).clone();
        assert!(crate::free(expected.id));
        let mut inline = vec![0u8; expected_bytes.len() + 16];
        let fast = super::super::element_into(page.id, 0, &mut inline);
        assert_eq!(fast.state, crate::DONE);
        assert_eq!(fast.id, 0);
        assert_eq!(fast.length, expected_bytes.len());
        assert_eq!(&inline[..fast.length], expected_bytes.as_slice());
        let mut tiny = [0u8; 2];
        let spilled = super::super::element_into(page.id, 0, &mut tiny);
        assert_eq!(spilled.state, crate::DONE);
        assert_ne!(spilled.id, 0);
        assert_eq!(spilled.length, expected_bytes.len());
        assert_eq!(*crate::find::<Vec<u8>>(spilled.id).unwrap(), expected_bytes);
        assert!(crate::free(spilled.id));
        assert_eq!(super::super::element_into(page.id, u32::MAX, &mut inline).state, crate::REFUSED);
        assert_eq!(super::super::element(page.id, u32::MAX).state, crate::REFUSED);
        assert!(crate::free(page.id));
        assert_eq!(open(2).state, crate::REFUSED);
        assert_eq!(REFUSED.load(Ordering::Relaxed), 1);
        assert!(!answer(u64::MAX, Some(b"")));
        assert!(ANSWERS.lock().unwrap().is_empty());
    }

    #[test]
    fn scrolling_a_hosted_page_and_checking_its_pointer_makes_no_host_calls() {
        use crate::page::{PageHandle, motion_tests, open_hosted, pointer::takes_pointer, with_painted_page};
        use loom_runtime::controls::{Point, actions::Tap, batch::{Input, TimedInput}, wheel::Phase};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn count(host: u64, kind: u32, request: u64, length: usize) {
            CALLS.fetch_add(1, Ordering::Relaxed);
            native(host, kind, request, length);
        }
        let source = r#"ScrollView {
            List(spacing: 0) { for i in range(10000) key i {
                Rect().fillWidth().frame(height: 50).fill(.blue).cursor("pointer").tooltip(str(i)).onTap { emit("row", i) }
            } }
        }.fillWidth().fillHeight().id("feed")"#;
        let doc = motion_tests::test_document(source);
        let opened = open_hosted(Some(&doc), 2, Some(&opening()), Asker::new(1, count));
        assert_eq!(opened.state, crate::DONE);
        let id = opened.id;
        let handle = crate::find::<PageHandle>(id).unwrap();
        let stage = motion_tests::test_document(r#"
            ZStack(alignment: .topLeading) {
                Media("chat").frame(width: 320, height: 480).id("slot")
                Rect().frame(width: 320, height: 20).onTap { emit("header") }
            }.fillWidth().fillHeight()
        "#);
        let parent = open_hosted(Some(&stage), 2, Some(&opening()), Asker::new(1, count));
        assert_eq!(parent.state, crate::DONE);
        let root = crate::find::<PageHandle>(parent.id).unwrap();
        let point = Point { x: 40., y: 25. };
        let slot = {
            let mut guard = root.lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let index = page.named_instance("slot").unwrap();
            page.session().instances()[index as usize].identity
        };
        assert!(with_painted_page(parent.id, |s| s.display.drawing().is_some()).unwrap());
        for i in 1..=24 {
            CALLS.store(0, Ordering::Relaxed);
            {
                let mut guard = root.lock().unwrap();
                let page = &mut guard.as_mut().unwrap().page;
                let hover = crate::page::pointer::targets(page, point, None, &[]).unwrap();
                let [child] = hover.children.as_slice() else { panic!() };
                assert_eq!(child.id, slot);
                assert!(child.wheel && !child.busy);
                let header = crate::page::pointer::targets(page, Point { y: 10., ..point }, None, &[]).unwrap();
                assert!(header.children.is_empty());
            }
            {
                let mut guard = handle.lock().unwrap();
                let live = guard.as_mut().unwrap();
                let time = f64::from(i) / 60.;
                live.surface.now = time;
                let event = Input::Wheel {
                    point, dx: 0., dy: -50., phase: Phase::None, momentum: Phase::None, precise: true, modifiers: 0, inverted: false,
                };
                live.page.step_inputs(&[], &[TimedInput { time, event }], live.surface, &mut live.metrics, |_, _, _| Tap::default()).unwrap();
                assert_eq!(live.page.pointer_look(point).unwrap().1, i.to_string());
                assert!(live.page.cursor_kind_at(point, true).unwrap().is_some());
            }
            assert_eq!(takes_pointer(id, point.x, point.y, 0), Some(true));
            assert_eq!(takes_pointer(id, point.x, point.y, 2), Some(false));
            assert!(with_painted_page(id, |s| s.display.drawing().is_some()).unwrap());
            assert!(with_painted_page(parent.id, |s| s.display.drawing().is_some()).unwrap());
            assert_eq!(CALLS.load(Ordering::Relaxed), 0, "frame {i}");
        }
        assert!(crate::free(parent.id));
        assert!(crate::free(id));
    }

    pub(crate) fn wheel_page() -> (u64, (f64, f64)) {
        let doc = super::super::motion_tests::test_document(
            r#"Segments(titles: ["A", "B", "C", "D", "E", "F", "G"], selected: 0, fit: true).frame(width: 112, height: 40)"#,
        );
        let page =
            super::super::open_hosted(Some(&doc), 2, Some(&opening()), Asker::new(1, native));
        assert_eq!(page.state, crate::DONE);
        let center = crate::with_page_snapshot(page.id, |s| {
            let index = s
                .session
                .instances()
                .iter()
                .position(|n| n.kind == 0x1a)
                .unwrap();
            let r = s
                .layout
                .layout
                .tree
                .n(s.layout.element(index).unwrap())
                .frame;
            (r.x + r.width / 2., r.y + r.height / 2.)
        })
        .unwrap();
        (page.id, center)
    }

    fn segment_offset(id: u64) -> f64 {
        crate::with_page_snapshot(id, |s| {
            let index = s
                .session
                .instances()
                .iter()
                .position(|n| n.kind == 0x1a)
                .unwrap();
            s.display
                .drawing()
                .unwrap()
                .segment_offset(s.layout, s.layout.element(index).unwrap())
        })
        .unwrap()
    }

    #[test]
    fn segment_wheel_keeps_the_hit_identity_and_moves_accessibility_slots() {
        use super::super::{segment_hit, turn_segments};
        let (id, (x, y)) = wheel_page();
        let mouse =
            |dx, dy, shift| turn_segments(id, x, y, Default::default(), 0, 0, dx, dy, shift, true);
        assert!(segment_hit(id, x, y, Default::default()).unwrap().1 > 0.);
        assert!(segment_hit(id, -100., -100., Default::default()).is_none());
        assert_eq!(mouse(0., -15., false), Some(Default::default()));
        let left = mouse(-15., 0., false).unwrap();
        assert!(left.consumed && left.changed && !left.hold && !left.release);
        assert_eq!(segment_offset(id), 15.);
        let back = mouse(0., 20., true).unwrap();
        assert!(back.consumed && back.changed);
        assert_eq!(segment_offset(id), 0.);
        assert!(crate::free(id));
        assert_eq!(mouse(-15., 0., false), None);
    }

    #[test]
    fn segment_wheel_turns_only_at_the_drawn_position_during_a_slide() {
        use super::super::{Slide, turn_segments, wheel_hit};
        let doc = super::super::motion_tests::test_document(
            r#"ScrollView {
    VStack(spacing: 0) {
        Rect().frame(height: 350)
        Segments(titles: ["A", "B", "C", "D", "E", "F", "G"], selected: 0, fit: true).frame(width: 112, height: 40)
        Rect().frame(height: 1200)
    }.fillWidth()
}.fillWidth().fillHeight()"#,
        );
        for (distance, y, hit) in [
            (90., 290., true),
            (90., 370., false),
            (0., 370., true),
            (0., 290., false),
        ] {
            let page =
                super::super::open_hosted(Some(&doc), 2, Some(&opening()), Asker::new(1, native));
            assert_eq!(page.state, crate::DONE);
            let id = page.id;
            let outer = wheel_hit(id, 160., 20., false, false, Slide::default()).unwrap();
            let slide = Slide {
                distance,
                instance: outer.try_into().unwrap(),
            };
            let step = turn_segments(id, 160., y, slide, 1, 0, -10., 0., false, false).unwrap();
            assert_eq!(step.consumed, hit, "slide {distance}, y {y}");
            assert_eq!(step.changed, hit);
            assert_eq!(segment_offset(id), if hit { 10. } else { 0. });
            assert!(crate::free(id));
        }
    }

    #[test]
    fn segment_wheel_trackpad_replays_original_events_once_in_order() {
        use super::super::turn_segments;
        let (id, (x, y)) = wheel_page();
        let mut held = Vec::new();
        let mut passed = Vec::new();
        for (token, phase, dy) in [(17, 1, -1.), (31, 4, -2.), (47, 4, -3.), (61, 4, -8.)] {
            let step =
                turn_segments(id, x, y, Default::default(), phase, 0, 0., dy, false, true).unwrap();
            assert_eq!(step.first, token == 17);
            assert_eq!(step.hold, token <= 31);
            assert_eq!(step.consumed, step.hold);
            assert_eq!(step.release, token == 47);
            assert!(!step.changed);
            if step.release {
                passed.append(&mut held);
            }
            if step.hold {
                held.push(token);
            } else if !step.consumed {
                passed.push(token);
            }
        }
        assert!(held.is_empty());
        assert_eq!(passed, [17, 31, 47, 61]);
        assert_eq!(segment_offset(id), 0.);
        assert!(crate::free(id));
    }

    #[test]
    fn segment_wheel_drops_pending_motion_on_window_close_and_page_replacement() {
        use super::super::turn_segments;
        let (id, (x, y)) = wheel_page();
        let send = |id, phase, dx, dy, continuing| {
            turn_segments(
                id,
                x,
                y,
                Default::default(),
                phase,
                0,
                dx,
                dy,
                false,
                continuing,
            )
            .unwrap()
        };
        assert!(send(id, 1, -2., 0., true).first);
        assert_eq!(send(id, 4, -3., 0., false), Default::default());
        assert_eq!(segment_offset(id), 0.);
        assert!(send(id, 1, 0., -2., true).hold);
        let (other, _) = wheel_page();
        assert_eq!(send(other, 4, 0., -3., true), Default::default());
        assert!(send(other, 1, -2., 0., true).first);
        let moved = turn_segments(
            other,
            -100.,
            -100.,
            Default::default(),
            4,
            0,
            -3.,
            -1.,
            false,
            true,
        )
        .unwrap();
        assert!(moved.consumed && moved.changed && !moved.hold && !moved.release);
        assert_eq!(segment_offset(other), 5.);
        assert_eq!(segment_offset(id), 0.);
        assert!(crate::free(id));
        assert!(crate::free(other));
    }

    #[test]
    fn segment_children_recheck_the_label_slot_and_live_identity() {
        use super::super::{SpokenSurface, motion_tests, spoken_tree};
        use crate::with_page_snapshot;
        let document = motion_tests::test_document(r#"Segments(titles: ["Chats", "Files"], selected: 1, fit: true).frame(width: 180, height: 32)"#);
        let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), Asker::new(1, native));
        assert_eq!(page.state, crate::DONE);
        let id = page.id;
        let identity = with_page_snapshot(id, |s| {
            s.session.instances().iter().find(|n| n.kind == loom_runtime::layout::tree::Kind::Segments as u8).unwrap().identity.0
        }).unwrap();
        let surface = SpokenSurface {
            bounds: crate::scroll::ControlRect { width: 420., height: 1360., ..Default::default() },
            slide: u32::MAX, shown: 0.,
        };
        let read = || spoken_tree(id, false, surface, f64::NAN, f64::NAN, u64::MAX);
        let answer = read();
        let data = crate::find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        assert_eq!(data[..4], 1u32.to_le_bytes());
        assert_eq!(data[20..28], identity.to_le_bytes());
        let tab = |title: &str| {
            let mut name = Writer(Vec::new());
            name.string(title).unwrap();
            let at = data.windows(name.0.len()).rposition(|bytes| bytes == name.0).unwrap() + name.0.len();
            let number = |index: usize| f64::from_le_bytes(data[at + 1 + index * 8..at + 9 + index * 8].try_into().unwrap());
            (at - name.0.len(), data[at], [number(0), number(1), number(2), number(3)], at + 33)
        };
        let (a, b) = (tab("Chats"), tab("Files"));
        assert_eq!((data[a.0 - 4..a.0].to_vec(), a.3, b.3), (2u32.to_le_bytes().to_vec(), b.0, data.len()));
        assert_eq!((a.1, b.1), (4, 6));
        assert!(a.2[2] > 0. && b.2[0] > a.2[0]);
        assert!(crate::free(id));
        assert_ne!(read().state, crate::DONE);
    }

    #[test]
    fn the_width_of_segments_comes_from_the_width_of_their_titles() {
        let hex = "4c4f4f4d040004000141014201430000000000021a0003410006030501050205031e000300e000020000000001000100000700";
        let document: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), Asker::new(1, native));
        assert_eq!(page.state, crate::DONE);
        let width = crate::with_page_snapshot(page.id, |s| {
            let at = s.session.instances().iter().position(|i| i.kind == 0x1a).unwrap();
            s.layout.layout.tree.n(s.layout.element(at).unwrap()).frame.width
        });
        assert_eq!(width, Some(3. * (40. + 16.) + 8.));
        assert!(crate::free(page.id));
    }

    #[test]
    fn a_field_of_the_app_is_as_tall_as_the_app_says() {
        let hex = "4c4f4f4d04000500046e616d6501610448696e7405776869746500010105020000000209000321000503250200110005040000000001000100000700";
        let document: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let prompt = crate::page::motion_tests::test_document(r#"
            state name = ""
            VStack { TextField("A placeholder that wraps", text: $name).placeholderLines(2) }
        "#);
        for document in [document, prompt] {
            for (host, height) in [(1, 16.), (2, 28.)] {
                let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), Asker::new(host, native));
                let shown = crate::with_page_snapshot(page.id, |s| {
                    let at = s.session.instances().iter().position(|i| i.kind == loom_runtime::layout::tree::Kind::TextField as u8).unwrap();
                    s.layout.layout.tree.n(s.layout.element(at).unwrap()).frame.height
                });
                assert_eq!(shown, Some(height));
                assert!(crate::free(page.id));
            }
        }
    }

    #[test]
    fn a_painted_page_has_the_texts_of_its_fields_before_a_click_and_after_a_change() {
        use crate::page::{motion_tests::{packet, test_document}, Output, step};
        use loom_runtime::controls::field_label::FieldLabel;
        let shown = |id| {
            crate::with_painted_page(id, |s| {
                let texts = |layer| FieldLabel::read(s.layout, s.session, layer).unwrap().map(|label| label.text);
                (s.display.layers.len(), s.display.layers.iter().filter_map(texts).collect::<Vec<_>>())
            })
            .unwrap()
        };
        for (source, before, after) in [
            (r#"VStack { TextField("Name", text: $name); Toggle("On", isOn: $on) }"#, vec!["Ada"], vec!["Ada"]),
            (r#"VStack { if on { TextField("Name", text: $name) }; Text(name) }"#, vec![], vec!["Ada"]),
            (r#"VStack { Text(name); if on { Text("On") } }"#, vec![], vec![]),
        ] {
            let has_field = source.contains("TextField");
            let document = test_document(&format!("state on = false\nstate name = \"Ada\"\n{source}"));
            let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), Asker::new(1, native));
            let (layers, texts) = shown(page.id);
            assert_eq!((layers > 0, texts), (has_field, before.iter().map(|text| text.to_string()).collect()), "{source}");
            assert_eq!(step(page.id, Some(&packet(Some(true), None)), Output::Advance).state, crate::DONE);
            let (layers, texts) = shown(page.id);
            assert_eq!((layers > 0, texts), (has_field, after.iter().map(|text| text.to_string()).collect()), "{source}");
            assert!(crate::free(page.id));
        }
    }

    #[test]
    fn keyframes_with_a_start_follow_the_media_clock_of_the_app() {
        let reads_clock = "4c4f4f4d060009000573696e63650a74696d652e6d65646961086475726174696f6e047465787401410142056c6174657206617070656172010303010400010103000102020301000003000609010d0000010100000105030004000005000a0003500b000328480008000302030206020505050600030001000005070013000001010f00012601000102000000020003040108000000070000";
        let has_start = "4c4f4f4d060007000141086475726174696f6e0573696e636504746578740574696d65730142010402030405000000000002030003000005011900032848000800030204000000000000f43f0602050105060602030004000000000000e03f000200000100010000070000";
        for (hex, host, shown) in [(reads_clock, 3, "B"), (reads_clock, 1, "A"), (has_start, 3, "B"), (has_start, 1, "A")] {
            let page = hosted(hex, host);
            let text = crate::with_page_snapshot(page, |s| {
                let at = s.session.instances().iter().position(|i| i.kind == Kind::Text as u8).unwrap();
                s.layout.letters(s.layout.element(at).unwrap()).unwrap().text.to_string()
            });
            assert_eq!(text.as_deref(), Some(shown));
            assert!(crate::free(page));
        }
    }

    static REQUESTS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

    extern "C" fn titles(host: u64, kind: u32, request: u64, length: usize) {
        if kind == TEXT {
            let question = crate::find::<Vec<u8>>(request).unwrap();
            REQUESTS.lock().unwrap().push(question.to_vec());
        }
        native(host, kind, request, length);
    }

    fn touch(kind: i64, x: f64, y: f64, end: &[Option<bool>]) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        w.byte(6).unwrap();
        w.count(3 + end.len()).unwrap();
        w.byte(3).unwrap();
        w.put(&kind.to_le_bytes()).unwrap();
        for side in [x, y] {
            w.byte(4).unwrap();
            w.floats(&[side]).unwrap();
        }
        for part in end {
            w.byte(part.map_or(0, |on| 1 + u8::from(on))).unwrap();
        }
        w.0
    }

    fn send(page: u64, input: &[u8]) {
        let mut w = Writer(b"LPI1".to_vec());
        w.byte(6).unwrap();
        w.count(4).unwrap();
        w.put(&opening()[9..78]).unwrap();
        w.byte(6).unwrap();
        w.count(0).unwrap();
        w.byte(6).unwrap();
        w.count(3).unwrap();
        for whole in [0i64; 3] {
            w.byte(3).unwrap();
            w.put(&whole.to_le_bytes()).unwrap();
        }
        w.byte(6).unwrap();
        w.count(1).unwrap();
        w.put(input).unwrap();
        let answer = super::super::interaction::dispatch(page, Some(&w.0));
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
    }

    #[test]
    fn choices_answer_when_the_host_measures_and_the_host_sees_where_they_are() {
        let text = include_str!("../../../runtime/tests/fixtures/choices.txt").trim();
        let document: Vec<_> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        let asker = Asker::new(4, titles);
        let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), asker);
        assert_eq!(page.state, crate::DONE);
        let asked = |text: &[u8]| {
            let requests = REQUESTS.lock().unwrap();
            requests.iter().filter(|r| r.windows(text.len()).any(|w| w == text)).count()
        };
        assert_eq!(asked(b"Archived messages"), 1);
        assert!(asked(b"medium") > 1);
        let state = |slot: usize| {
            crate::with_page_snapshot(page.id, |s| s.session.state()[slot]).unwrap()
        };
        let rows = |kind: Kind| {
            crate::with_page_snapshot(page.id, |s| {
                let items = s.session.instances();
                let at = items.iter().position(|i| i.kind == kind as u8).unwrap();
                let mut bytes = Vec::new();
                element_into(&s, at as u32, None, &mut bytes).unwrap();
                bytes
            })
            .unwrap()
        };
        let whole = |key: u16, n: i64| [&key.to_le_bytes()[..], &[3], &n.to_le_bytes()].concat();
        let has = |rows: &[u8], part: &[u8]| rows.windows(part.len()).any(|w| w == part);
        let place = [&POSITION_KEY.to_le_bytes()[..], &[4]].concat();
        let (at, end) = (70. + 150., [None, Some(false)]);
        let resting = rows(Kind::Segments);
        assert!(!has(&resting, &place));
        let press = |x, y| [touch(0, x, y, &[]), vec![3, 1, 0, 0, 0, 0, 0, 0, 0]].concat();
        let drag = |x, y| [touch(6, x, y, &[]), vec![3, 3, 0, 0, 0, 0, 0, 0, 0]].concat();
        let counted = |mut packet: Vec<u8>| {
            packet[1] += 1;
            packet
        };
        send(page.id, &counted(press(at, 105.)));
        send(page.id, &counted(drag(at - 40., 105.)));
        assert!(has(&rows(Kind::Segments), &place));
        send(page.id, &touch(1, at - 40., 105., &end));
        assert_eq!(state(2), Value::Int(1));
        let before = rows(Kind::StepSlider);
        assert!(!has(&before, &whole(VALUE_KEY, 3)));
        send(page.id, &counted(press(70. + 20., 214.)));
        send(page.id, &counted(drag(70. + 160., 214.)));
        send(page.id, &touch(1, 70. + 160., 214., &end));
        assert!(has(&rows(Kind::StepSlider), &whole(VALUE_KEY, 3)));
        assert_eq!(state(5), Value::Int(0));
        assert!(crate::free(page.id));
    }

    #[test]
    fn native_rows_keep_the_label_but_leave_tooltips_and_gesture_limits_on_the_page() {
        let bytes = crate::page::motion_tests::test_document(r#"
            Text("open").tooltip("explanation").longPressDelay(20).dragThreshold(3)
        "#);
        use loom_runtime::{binary::DecodeProfile, document::decode, model::Trust};
        let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        assert!(session.properties().iter().any(|p| p.key == 189));
        for append in [append_element, append_target, append_inspected, append_text_measure] {
            let mut row = Vec::new();
            append(&session, 0, &mut row).unwrap();
            assert_eq!(&row[..5], &[Kind::Text as u8, 1, 0, 0, 0]);
            assert!(row.ends_with(b"open"));
        }
    }

    #[test]
    fn shader_modifiers_keep_their_arguments_and_send_only_the_layer_decision() {
        let bytes = crate::page::motion_tests::test_document(r#"
            state amp = 4
            VStack {
                Text("a").shader("wave", amp, 40, [1, 2], .accent, animated: true)
                Text("b").colorEffect("grayscale", 1)
                MetalView("aurora", animated: true).frame(width: 40, height: 40)
            }
        "#);
        use loom_runtime::{binary::DecodeProfile, document::decode, model::Trust};
        let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let values = session.values();
        let shaders = session.properties().iter()
            .filter(|p| p.key == loom_compiler::PropKey::Shader as u16)
            .map(|p| p.value).collect::<Vec<_>>();
        assert_eq!(shaders.len(), 3);
        let field = |shader: Value, name: &str| {
            let Value::Record(id) = shader else { panic!() };
            let (keys, fields) = values.record(id).unwrap();
            fields[keys.iter().position(|k| values.string(*k).unwrap() == name).unwrap()]
        };
        let Value::String(name) = field(shaders[0], "value") else { panic!() };
        assert_eq!(values.string(name).unwrap(), "wave");
        assert_eq!(field(shaders[0], "animated"), Value::Bool(true));
        let Value::List(args) = field(shaders[0], "args") else { panic!() };
        assert_eq!(args.count, 4);
        assert_eq!(field(shaders[2], "fill"), Value::Bool(true));
        let mut row = Vec::new();
        append_inspected(&session, 1, &mut row).unwrap();
        assert!(row.ends_with(&[0xfe, 0x3f, 6]));
        assert!(!row.windows(4).any(|w| w == b"wave"));
    }

    #[test]
    fn scene_and_physics_properties_keep_their_values_and_only_send_layer_requirements() {
        use loom_compiler::PropKey::{Body, Joint, Node3d, Panel3d, Physics, Scene3d};
        use loom_runtime::{binary::DecodeProfile, document::decode, model::Trust};

        for sample in ["nil", "3", r#""x""#, "[1]", r#"["kind": 4]"#, r#"["type": 4, "shape": []]"#] {
            let mut doc = crate::page::motion_tests::compiled(&format!("state sample = {sample}\nRect().opacity(sample)"));
            for (key, bit) in [(Scene3d, 0), (Node3d, 0), (Panel3d, 4), (Body, 20), (Physics, 12), (Joint, 4)] {
                doc.nodes[0].props[0].key = key;
                let bytes = doc.encoded().unwrap();
                let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
                let property = &session.properties()[0];
                assert_eq!(property.key, key as u16);
                assert_eq!(property.value, session.state()[0], "{key:?} {sample}");
                let mut row = Vec::new();
                append_inspected(&session, 0, &mut row).unwrap();
                if bit == 0 || sample == "nil" {
                    assert_eq!(row, [Kind::Rect as u8, 0, 0, 0, 0]);
                } else {
                    assert_eq!(row, [Kind::Rect as u8, 1, 0, 0, 0, 0xfe, 0x3f, bit]);
                }
            }
        }
    }

    #[test]
    fn effect_flags_respect_overrides_and_parent_paint() {
        let page = crate::page::motion_tests::test_page(r#"
            VStack {
                Rect().speed(2).speed(1)
                Rect().speed(2).timeOffset(1).speed(1)
                Rect().backface(false).matchedGeometry("m").pressImage("other")
            }
        "#);
        crate::page::with_page_snapshot(page, |s| {
            let mut row = Vec::new();
            append_inspected(s.session, 1, &mut row).unwrap();
            assert_eq!(row, [Kind::Rect as u8, 0, 0, 0, 0]);
            for (at, flag) in [(2, 7), (3, 2 | 4 | 32)] {
                row.clear();
                append_inspected(s.session, at, &mut row).unwrap();
                assert_eq!(row, [Kind::Rect as u8, 1, 0, 0, 0, 0xfe, 0x3f, flag]);
            }
        }).unwrap();
        assert!(crate::free(page));
    }

    #[test]
    fn host_rows_leave_chart_data_and_step_labels_on_the_page() {
        let page = crate::page::motion_tests::test_page(r#"
            VStack {
                Chart(type: .bars, series: [["id": "a", "name": "Joined", "values": [1, 2]]], title: "Members")
                StepSlider(value: 0, steps: ["Short", "Long"], markers: []).id("duration")
            }
        "#);
        crate::page::with_page_snapshot(page, |s| {
            for append in [append_element, append_target, append_inspected] {
                let mut chart = Vec::new();
                append(s.session, 1, &mut chart).unwrap();
                assert_eq!(chart, [Kind::Chart as u8, 0, 0, 0, 0]);
                let mut steps = Vec::new();
                append(s.session, 2, &mut steps).unwrap();
                assert!(steps.windows(11).any(|w| w == [65, 0, 3, 2, 0, 0, 0, 0, 0, 0, 0]));
                assert!(!steps.windows(5).any(|w| w == b"Short"));
                assert!(steps.windows(8).any(|w| w == b"duration"));
            }
        }).unwrap();
        assert!(crate::free(page));
    }

    #[test]
    fn the_host_receives_only_the_visible_image_and_no_parent_hover_paint() {
        let doc = crate::page::motion_tests::test_document(
            r#"Image("rest").hoverImage("over").pressImage("down").hoverColor(.accent).frame(width: 24, height: 24)"#,
        );
        let hex = doc.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let page = hosted(&hex, 1);
        crate::with_page_snapshot(page, |s| {
            let mut bytes = Vec::new();
            element_into(&s, 0, None, &mut bytes).unwrap();
            assert!(bytes.windows(4).any(|w| w == b"rest"));
            assert!(!bytes.windows(4).any(|w| w == b"over" || w == b"down"));
            assert!(!bytes.windows(6).any(|w| w == b"accent"));
        }).unwrap();
        assert!(crate::free(page));
    }

    #[test]
    fn a_layer_anchor_neither_changes_the_text_resource_nor_invalidates_its_look() {
        let page = hosted_document(&crate::page::motion_tests::test_document(r#"
            VStack {
                Text("Title").scale(0.8).anchor(.center)
                Text("Title").scale(0.8).anchor(.leading)
                Text("Other").scale(0.8).anchor(.leading)
            }
        "#), 1);
        crate::with_page_snapshot(page, |s| {
            let mut looks = Looks::default();
            looks.begin(&s);
            let [first, moved, different] = [1, 2, 3].map(|at| {
                let mut bytes = Vec::new();
                element_into(&s, at, None, &mut bytes).unwrap();
                (looks.of(&s, s.layout.element(at as usize).unwrap(), at), bytes)
            });
            assert_ne!(first.0, 0);
            assert_eq!(first, moved);
            assert_ne!(first.0, different.0);
            assert_ne!(first.1, different.1);
        }).unwrap();
        assert!(crate::free(page));
    }

    #[test]
    fn element_look_tracks_controls_and_cached_ancestors() {
        let text = include_str!("../../../runtime/tests/fixtures/choices.txt").trim();
        let document: Vec<_> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        let page = super::super::open_hosted(Some(&document), 2, Some(&opening()), Asker::new(4, native));
        assert_eq!(page.state, crate::DONE);
        let looks = std::cell::RefCell::new(Looks::default());
        let look = |kind: Kind| {
            crate::with_page_snapshot(page.id, |s| {
                let items = s.session.instances();
                let mut looks = looks.borrow_mut();
                looks.begin(&s);
                for at in (0..items.len() as u32).chain(0..items.len() as u32) {
                    let cached = looks.of(&s, s.layout.element(at as usize).unwrap(), at);
                    let mut fresh = Looks::default();
                    assert_ne!(cached, 0);
                    assert_eq!(cached, fresh.of(&s, s.layout.element(at as usize).unwrap(), at));
                }
                let at = items.iter().position(|i| i.kind == kind as u8).unwrap() as u32;
                looks.of(&s, s.layout.element(at as usize).unwrap(), at)
            })
            .unwrap()
        };
        let resting_segments = look(Kind::Segments);
        let resting_slider = look(Kind::StepSlider);
        let (at, end) = (70. + 150., [None, Some(false)]);
        let press = |x, y| [touch(0, x, y, &[]), vec![3, 1, 0, 0, 0, 0, 0, 0, 0]].concat();
        let drag = |x, y| [touch(6, x, y, &[]), vec![3, 3, 0, 0, 0, 0, 0, 0, 0]].concat();
        let counted = |mut packet: Vec<u8>| {
            packet[1] += 1;
            packet
        };
        send(page.id, &counted(press(at, 105.)));
        send(page.id, &counted(drag(at - 40., 105.)));
        assert_ne!(look(Kind::Segments), resting_segments);
        send(page.id, &touch(1, at - 40., 105., &end));
        send(page.id, &counted(press(70. + 20., 214.)));
        send(page.id, &counted(drag(70. + 160., 214.)));
        send(page.id, &touch(1, 70. + 160., 214., &end));
        assert_ne!(look(Kind::StepSlider), resting_slider);
        assert!(crate::free(page.id));
    }

    fn opening_with(insets: Option<[f64; 2]>, palette: &[(&str, &[f64])]) -> Vec<u8> {
        let mut w = Writer(b"LPI1".to_vec());
        w.byte(6).unwrap();
        w.count(5).unwrap();
        w.byte(6).unwrap();
        w.count(8 + if insets.is_some() { 2 } else { 0 }).unwrap();
        for side in [320., 480., 0., 1., 2.] {
            w.byte(4).unwrap();
            w.floats(&[side]).unwrap();
        }
        w.byte(3).unwrap();
        w.put(&0i64.to_le_bytes()).unwrap();
        w.byte(0).unwrap();
        w.byte(3).unwrap();
        w.put(&1i64.to_le_bytes()).unwrap();
        if let Some(edges) = insets {
            for side in edges {
                w.byte(4).unwrap();
                w.floats(&[side]).unwrap();
            }
        }
        for _ in 0..2 {
            w.byte(6).unwrap();
            w.count(0).unwrap();
        }
        w.byte(7).unwrap();
        w.count(palette.len()).unwrap();
        for &(name, rgba) in palette {
            w.string(name).unwrap();
            w.byte(6).unwrap();
            w.count(rgba.len()).unwrap();
            for &part in rgba {
                w.byte(4).unwrap();
                w.floats(&[part]).unwrap();
            }
        }
        w.byte(6).unwrap();
        w.count(7).unwrap();
        for whole in [0i64, 3] {
            w.byte(3).unwrap();
            w.put(&whole.to_le_bytes()).unwrap();
        }
        for part in [0., 50., 0., 0.] {
            w.byte(4).unwrap();
            w.floats(&[part]).unwrap();
        }
        for count in [1, 4] {
            w.byte(6).unwrap();
            w.count(count).unwrap();
        }
        for part in [0.1, 0.2, 0.3, 1.] {
            w.byte(4).unwrap();
            w.floats(&[part]).unwrap();
        }
        w.0
    }

    extern "C" fn hosted_check(host: u64, kind: u32, request: u64, length: usize) {
        if kind == REFUSAL {
            return;
        }
        native(host, kind, request, length);
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn hosted_open_fits_a_tenth_of_a_worker_stack() {
        let document = include_bytes!("../../../../Tests/Fixtures/format/format.v6.loomb");
        let config = opening_with(None, &[]);
        std::thread::Builder::new()
            .stack_size(48 * 1024)
            .spawn(move || {
                let page = super::super::open_hosted(Some(document), 2, Some(&config), Asker::new(1, hosted_check));
                assert_eq!(page.state, crate::DONE);
                assert!(crate::free(page.id));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn hosted_open_applies_insets_and_wallpaper_in_one_pass_and_rejects_bad_inputs() {
        let document = include_bytes!("../../../../Tests/Fixtures/format/format.v6.loomb");
        let config = opening_with(Some([48., 32.]), &[("accent", &[0.2, 0.4, 0.6, 1.0])]);
        let page = super::super::open_hosted(Some(document), 2, Some(&config), Asker::new(1, hosted_check));
        assert_eq!(page.state, crate::DONE);
        let revision = crate::with_page_snapshot(page.id, |s| s.revision);
        assert_eq!(revision, Some(1));
        assert!(crate::free(page.id));
        for bad in [[-1., 0.], [f64::NAN, 0.], [1e8, 0.]] {
            let bad_config = opening_with(Some(bad), &[]);
            let refused = super::super::open_hosted(Some(document), 2, Some(&bad_config), Asker::new(1, hosted_check));
            assert_eq!(refused.state, crate::REFUSED);
        }
        let short_color = opening_with(None, &[("accent", &[0.2, 0.4, 0.6])]);
        assert_eq!(
            super::super::open_hosted(Some(document), 2, Some(&short_color), Asker::new(1, hosted_check)).state,
            crate::REFUSED
        );
    }

    extern "C" fn streamed_host(host: u64, kind: u32, request: u64, length: usize) {
        if kind == SLOT_CHUNK {
            if host == 99 {
                return;
            }
            let question = crate::find::<Vec<u8>>(request).unwrap();
            assert_eq!(question.len(), 12);
            let slot = u32::from_le_bytes(question[0..4].try_into().unwrap());
            let start = u32::from_le_bytes(question[4..8].try_into().unwrap()) as usize;
            let count = u32::from_le_bytes(question[8..12].try_into().unwrap()) as usize;
            assert_eq!(slot, 0);
            let mut w = Writer(b"LPI1".to_vec());
            w.byte(6).unwrap();
            w.count(count).unwrap();
            for i in start..start + count {
                w.byte(7).unwrap();
                w.count(2).unwrap();
                w.string("id").unwrap();
                w.byte(3).unwrap();
                w.put(&(i as i64).to_le_bytes()).unwrap();
                w.string("label").unwrap();
                w.byte(5).unwrap();
                w.string("row").unwrap();
            }
            assert!(answer(request, Some(&w.0)));
            return;
        }
        hosted_check(host, kind, request, length);
    }

    #[test]
    fn hosted_open_streams_slot_chunks_and_rejects_missing_chunks() {
        let text = include_str!("../../../runtime/tests/fixtures/choices.txt").trim();
        let document: Vec<_> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        let mut w = Writer(b"LPI1".to_vec());
        w.byte(6).unwrap();
        w.count(5).unwrap();
        w.byte(6).unwrap();
        w.count(8).unwrap();
        for side in [320., 480., 0., 1., 2.] {
            w.byte(4).unwrap();
            w.floats(&[side]).unwrap();
        }
        w.byte(3).unwrap();
        w.put(&0i64.to_le_bytes()).unwrap();
        w.byte(0).unwrap();
        w.byte(3).unwrap();
        w.put(&1i64.to_le_bytes()).unwrap();
        w.byte(6).unwrap();
        w.count(0).unwrap();
        w.byte(6).unwrap();
        w.count(1).unwrap();
        w.byte(6).unwrap();
        w.count(3).unwrap();
        w.byte(3).unwrap();
        w.put(&0i64.to_le_bytes()).unwrap();
        w.byte(0).unwrap();
        w.byte(3).unwrap();
        w.put(&300i64.to_le_bytes()).unwrap();
        w.byte(7).unwrap();
        w.count(0).unwrap();
        w.byte(0).unwrap();

        let page = super::super::open_hosted(Some(&document), 2, Some(&w.0), Asker::new(1, streamed_host));
        assert_eq!(page.state, crate::DONE);
        let len_and_last = crate::with_page_snapshot(page.id, |s| {
            let Value::List(range) = s.session.state()[0] else {
                panic!()
            };
            let values = s.session.values();
            let items = values.list(range).unwrap();
            let Value::Record(rec) = items[299] else {
                panic!()
            };
            let (keys, vals) = values.record(rec).unwrap();
            let id_pos = keys.iter().position(|&k| values.string(k).ok() == Some("id")).unwrap();
            (items.len(), vals[id_pos])
        });
        assert_eq!(len_and_last, Some((300, Value::Int(299))));
        assert!(crate::free(page.id));

        let refused = super::super::open_hosted(Some(&document), 2, Some(&w.0), Asker::new(99, streamed_host));
        assert_eq!(refused.state, crate::REFUSED);
        assert!(ANSWERS.lock().unwrap().is_empty());
    }

    #[test]
    fn symbol_lookup_sends_only_a_bounded_name_and_accepts_one_byte() {
        extern "C" fn symbols(host: u64, kind: u32, request: u64, _: usize) {
            if kind != SYMBOL_LOOKUP || with_fast_request(request, |bytes| bytes == b"\x04\0\0\0star") != Some(true) {
                return;
            }
            answer(request, Some(match host { 1 => &[1], 2 => &[1, 0], _ => &[0] }));
        }
        let host = Asker::new(1, symbols);
        assert!(host.draws_symbol("star"));
        assert!(!host.draws_symbol(""));
        assert!(!host.draws_symbol(&"x".repeat(129)));
        assert!(!Asker::new(2, symbols).draws_symbol("star"));
        assert!(!Asker::new(3, symbols).draws_symbol("star"));
    }

    #[test]
    fn raw_icon_metrics_take_a_name_and_validate_both_dimensions() {
        extern "C" fn metrics(host: u64, kind: u32, request: u64, _: usize) {
            if kind != IMAGE_DIMENSIONS
                || with_fast_request(request, |bytes| bytes == b"\x04\0\0\0star") != Some(true)
            {
                return;
            }
            let mut w = Writer(b"LPI1\x06\x02\0\0\0".to_vec());
            for side in [18.5, if host == 1 { 24.0 } else { -1.0 }] {
                w.byte(4).unwrap();
                w.floats(&[side]).unwrap();
            }
            answer(request, Some(&w.0));
        }
        let host = Asker::new(1, metrics);
        assert_eq!(host.image_dimensions("star"), Some([18.5, 24.0]));
        assert_eq!(host.image_dimensions(""), None);
        assert_eq!(host.image_dimensions("unknown"), None);
        assert_eq!(Asker::new(2, metrics).image_dimensions("star"), None);
    }

    #[test]
    fn fast_asks_handle_inline_heap_reentrant_and_refused_replies() {
        extern "C" fn reentrant(host: u64, kind: u32, request: u64, length: usize) {
            assert!(is_fast_id(request));
            let mut copy = vec![0u8; length];
            let read_ok = with_fast_request(request, |bytes| {
                copy.copy_from_slice(bytes);
                bytes.len() == length
            })
            .unwrap_or(false);
            assert!(read_ok);
            match host {
                1 => {
                    assert!(answer(request, Some(b"ok")));
                }
                2 => {
                    let big = vec![0x5au8; 200];
                    assert!(answer(request, Some(&big)));
                }
                3 => {
                    let inner = Asker::new(1, reentrant);
                    let mut nested = b"inner".to_vec();
                    let got = inner.ask_with(kind, &mut nested, |reply| Some(reply.to_vec()));
                    assert_eq!(got.as_deref(), Some(b"ok".as_slice()));
                    assert_eq!(nested, b"inner");
                    assert!(answer(request, Some(&copy)));
                }
                _ => {}
            }
        }

        let mut buf = b"hello".to_vec();
        let out = Asker::new(1, reentrant).ask_with(TEXT, &mut buf, |reply| Some(reply.to_vec()));
        assert_eq!(out.as_deref(), Some(b"ok".as_slice()));
        assert_eq!(buf, b"hello");

        let out = Asker::new(2, reentrant).ask_with(TEXT_BATCH, &mut buf, |reply| Some(reply.len()));
        assert_eq!(out, Some(200));
        assert_eq!(buf, b"hello");

        let out = Asker::new(3, reentrant).ask_with(FUNCTION, &mut buf, |reply| Some(reply.to_vec()));
        assert_eq!(out.as_deref(), Some(b"hello".as_slice()));
        assert_eq!(buf, b"hello");

        let out = Asker::new(4, reentrant).ask_with(TEXT, &mut buf, |reply| Some(reply.to_vec()));
        assert_eq!(out, None);
        assert_eq!(buf, b"hello");
        assert!(ANSWERS.lock().unwrap().is_empty());
    }

    #[test]
    fn a_text_of_a_right_to_left_page_says_its_direction_to_the_host() {
        use loom_compiler::{Options, Trust, libraries::Libraries};
        let source = "state i = 0\nVStack { Text(\"Hi\") Text(\"Hi\").layoutDirection(.leftToRight) StepSlider(value: $i, steps: [\"a\", \"b\"]) }";
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let says = |flags: u8| {
            let surface = opening_flags(i64::from(flags));
            let page = super::super::open_hosted(Some(&document), 2, Some(&surface), Asker::new(1, native));
            assert_eq!(page.state, crate::DONE);
            let said = [1, 2, 3].map(|instance| {
                let row = super::super::element(page.id, instance);
                let bytes = crate::find::<Vec<u8>>(row.id).unwrap();
                assert!(crate::free(row.id));
                bytes.windows(11).any(|word| word == b"rightToLeft")
            });
            assert!(crate::free(page.id));
            said
        };
        assert_eq!(says(0), [false, false, false]);
        assert_eq!(says(2), [true, false, true]);
    }
}

pub(super) fn letter_intervals(text: &str, out: &mut Vec<u8>) -> Option<Vec<std::ops::Range<usize>>> {
    let count = out.len();
    out.extend_from_slice(&0u32.to_le_bytes());
    let mut unit = 0usize;
    let mut intervals = Vec::new();
    for ch in loom_runtime::letters::characters(text) {
        let from = unit;
        unit = unit.checked_add(ch.encode_utf16().count())?;
        if ch.trim().is_empty() { continue; }
        if intervals.len() == 4000 { return None; }
        intervals.push(from..unit);
        out.extend_from_slice(&u32::try_from(from).ok()?.to_le_bytes());
        out.extend_from_slice(&u32::try_from(unit - from).ok()?.to_le_bytes());
    }
    out[count..count + 4].copy_from_slice(&(intervals.len() as u32).to_le_bytes());
    Some(intervals)
}

#[test]
fn letter_intervals_keep_utf16_offsets_across_spaces_accents_and_emoji() {
    let mut packet = vec![0; 32];
    let ranges = letter_intervals("é 😀 e\u{301}", &mut packet).unwrap();
    assert_eq!(ranges, [0..1, 2..4, 5..7]);
    let fields: Vec<_> = packet[32..].chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(fields, [3, 0, 1, 2, 2, 5, 2]);
    assert_eq!(letter_intervals(&"a".repeat(4000), &mut Vec::new()).unwrap().len(), 4000);
    assert!(letter_intervals(&"a".repeat(4001), &mut Vec::new()).is_none());
}
