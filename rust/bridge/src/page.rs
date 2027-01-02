#![forbid(unsafe_code)]

pub(crate) mod audio;
mod code;
pub mod commands;
pub(crate) mod color;
pub(crate) mod merge;
pub(crate) mod document;
pub(crate) mod style;
pub(crate) mod expression;
pub(crate) mod spans;
mod carried;
mod effects;
mod facts;
mod flight_deck;
mod haptics;
mod formats;
pub use effects::{effect_seen, picture_shown};
mod frame;
mod host_rules;
mod picture;
pub(crate) mod fonts;
pub(crate) mod keyframes;
pub(crate) mod flights;
mod state;
mod text_hit;
pub(crate) mod spelling;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod token_field_tests;
#[cfg(test)]
mod code_tests;
#[cfg(test)]
mod disabled_tests;
#[cfg(test)]
mod swipe_rule_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod document_tests;
#[cfg(test)]
mod sticky_neighbour;
#[cfg(test)]
mod list_change_tests;
#[cfg(test)]
mod native_scroll_tests;
pub(crate) mod host;
mod input;
pub(crate) mod interaction;
pub use interaction::{TypingHost, set_dictionary, set_typing_host};
pub(crate) mod library;
pub use library::{
    PageFonts, PageStyle, PageText, PageTexts, letters_arrived, letters_measured, page_fonts,
    PageLetter, PageLetters, PageLine, PagePoint, PageSpots, PointedLink, set_page_spots, set_page_texts, set_text_queries,
};
mod list_moves;
mod measurements;
mod media_slots;
pub use media_slots::PlaybackPace;
pub(crate) use media_slots::lifted;
mod projection;
mod queries;
#[cfg(test)]
pub(crate) use queries::query;
mod raised;
mod find;
mod pins;
mod pointer;
pub(crate) mod holder;
pub(crate) mod pointer_lock;
pub(crate) mod press_pass;
mod popovers;
mod row_ways;
pub(crate) mod navigation;
mod modal;
mod screen_stack;
mod offscreen;
pub(crate) mod program;
mod scene_keys;
mod swipes;
pub(crate) mod selection;
mod text_menu;
use super::{LoomBridgeAnswer, LoomPageOpening, bytes, find, keep};
use flight_deck::FlightDeck;
use input::{integer, list, number, packet, text};
use loom_runtime::{
    access::{AccessHost, TextLink},
    controls::field_style::FieldHost,
    display::{Exits, Grid, SceneShader},
    hashing::Map,
    host::{Kind, NamedBinding},
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem, TextPrep, TextPress, TextSpot},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Scroll, Surface},
    session::{EvaluatedProperty, Event, HostRows, Input, ListOp},
    values::Values,
};
use loom_motion::{Curve, CurveKind};
use loom_runtime::session::Session;
use std::{collections::HashMap, sync::Mutex};

struct ScrollAnchor {
    origin: f64,
    shift: f64,
    row: Option<(u32, usize, f64)>,
    placed: Option<f64>,
}

#[derive(Default)]
struct ScrollPlaces {
    wheel_panels: Vec<(u64, [f64; 6])>,
    anchors: HashMap<InstanceId, ScrollAnchor>,
    rows: HashMap<InstanceId, (f64, Vec<f64>)>,
    row_generation: u64,
    revision: u64,
    range: std::ops::Range<u32>,
}

enum AwaitedScroll {
    Offset(f64),
    Jump(u64),
    Finished(bool),
}

struct LivePage {
    code: Option<Box<loom_code_editor::CodeEditor>>,
    code_told: (usize, Vec<u8>),
    calls: Option<Vec<program::PageCall>>,
    seat: Option<program::Seat>,
    stirs: u64,
    focus_call: u64,
    art: queries::Art,
    presented: Option<u64>,
    shown_rects: Vec<queries::ShownRect>,
    projection: Option<Box<projection::Projection>>,
    pending_row_ranges: Vec<u32>,
    supplied_slots: Vec<bool>,
    audio: audio::Audio,
    selection: Option<selection::Selection>,
    drag_revision: Option<u64>,
    outgoing_text: Option<interaction::OutgoingText>,
    editing: (Option<loom_runtime::identity::InstanceId>, u64),
    spelling: Vec<spelling::Field>,
    spelling_stamps: u64,
    pressed_search: Option<loom_runtime::identity::InstanceId>,
    pressed_entry: Option<loom_runtime::identity::InstanceId>,
    stays_within_ends: bool,
    hold_point: Option<loom_runtime::controls::Point>,
    reported_scroll: Option<loom_runtime::layout::tree::Point>,
    awaited_scroll: Option<AwaitedScroll>,
    display_landings: Vec<(u64, bool)>,
    find: find::Find,
    finder: Option<find::Finder>,
    raised: raised::State,
    scrolls: ScrollPlaces,
    pins: Option<Box<pins::Pins>>,
    moves: list_moves::Moves,
    told_swipes: swipes::Swipes,
    key_calls: Vec<swipes::KeyCall>,
    activation: Option<(u64, u32)>,
    played: Vec<(u32, InstanceId, loom_motion::MediaEvent)>,
    told: Option<(u64, u64, bool)>,
    recited: Vec<u32>,
    told_runs: Vec<(u32, loom_text_tools::FieldTextRuns)>,
    hosted_texts: ShownTexts,
    spoken_acts: Option<SpokenActs>,
    spoken_step: Option<interaction::SpokenStep>,
    media: media_slots::Changes,
    moving_media: media_slots::Changes,
    hosted_views: media_slots::HostedViews,
    media_in_slots: bool,
    element_scratch: Vec<u8>,
    display_link: bool,
    control_resources: Vec<Vec<u8>>,
    metrics: Measurements,
    library: std::sync::Arc<library::Library>,
    page: Page<'static>,
    split: u64,
    screen_stack: Option<Box<screen_stack::Navigation>>,
    modal_stack: Option<Box<loom_motion::modal::stack::Stack>>,
    surface: Surface,
    shown: (f64, f64),
    carried: Option<carried::Carried>,
}

impl Drop for LivePage {
    fn drop(&mut self) {
        effects::close(&mut self.page);
    }
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum Reason {
    Absent = 1,
    Busy = 2,
    Stale = 3,
    Ambiguous = 4,
    Invalid = 5,
    Unavailable = 6,
    Pending = 7,
    TimerLimit = 8,
    FrameLimit = 9,
    TimeLimit = 10,
    ElementLimit = 11,
    ActionLimit = 12,
    ExpressionLimit = 13,
    ArenaLimit = 14,
    StateLimit = 15,
    /// The answers to an opening that only checks a page against a rule set.
    RulesKept = 16,
    RuleBroken = 17,
    RuleBudget = 18,
}

impl Reason {
    fn refused(self) -> LoomBridgeAnswer {
        LoomBridgeAnswer { reason: self as u32, ..crate::REFUSED_ANSWER }
    }
}

fn reply(id: u64, work: impl FnOnce(&mut Option<Box<LivePage>>, &mut Reason) -> Option<Vec<u8>>) -> LoomBridgeAnswer {
    answer(id, |guard, reason| work(guard, reason).map(|data| bytes(|| Some(data))))
}

fn reply_handle(handle: &PageHandle, work: impl FnOnce(&mut Option<Box<LivePage>>, &mut Reason) -> Option<Vec<u8>>) -> LoomBridgeAnswer {
    answer_handle(handle, |guard, reason| work(guard, reason).map(|data| bytes(|| Some(data))))
}

fn answer(id: u64, work: impl FnOnce(&mut Option<Box<LivePage>>, &mut Reason) -> Option<LoomBridgeAnswer>) -> LoomBridgeAnswer {
    let Some(handle) = find::<PageHandle>(id) else { return Reason::Stale.refused() };
    answer_handle(&handle, work)
}

fn answer_handle(handle: &PageHandle, work: impl FnOnce(&mut Option<Box<LivePage>>, &mut Reason) -> Option<LoomBridgeAnswer>) -> LoomBridgeAnswer {
    let mut guard = match handle.try_lock() {
        Ok(guard) if guard.is_some() => guard,
        Err(std::sync::TryLockError::WouldBlock) => return Reason::Busy.refused(),
        _ => return Reason::Unavailable.refused(),
    };
    let mut reason = Reason::Invalid;
    let heard = std::panic::AssertUnwindSafe(|| {
        let answer = work(&mut guard, &mut reason);
        if let Some(live) = guard.as_mut() {
            interaction::follow_edit_menu(live);
            audio::sync(live);
        }
        answer
    });
    match std::panic::catch_unwind(heard) {
        Ok(Some(answer)) => answer,
        Ok(None) => if guard.is_none() { Reason::Unavailable } else { reason }.refused(),
        Err(_) => crate::FAILED_ANSWER,
    }
}

impl LivePage {
    fn collect_landings(&mut self) {
        let landed = self.page.take_landed_scrolls();
        if let Some(AwaitedScroll::Jump(ticket)) = self.awaited_scroll
            && let Some(&(_, result)) = landed.iter().find(|&&(number, _)| number == ticket)
        {
            self.awaited_scroll = Some(AwaitedScroll::Finished(result));
        }
        if self.display_landings.is_empty() {
            self.display_landings = landed;
        } else {
            self.display_landings.extend(landed);
        }
    }

    fn take_swiped_rows(&mut self, previous: &Self) {
        let rows = previous.page.swiped_rows().into_iter().filter(|row| !row.tracking && row.pressed.is_none());
        self.page.restore_swiped_rows(rows.collect());
    }

    fn register_host_texts(&mut self, names: &[&str]) {
        let affected = self.page.set_host_texts(names);
        if !affected.is_empty() {
            self.metrics.forget_hosted_texts(self.page.session(), &affected);
        }
    }

    fn with_pins(&self, (moving, due): (bool, f64)) -> (bool, f64) {
        let (animating, rest) = self.pins.as_deref().map_or((false, f64::INFINITY), pins::Pins::schedule);
        (moving || !self.display_landings.is_empty() || animating || self.media.playback.held(), due.min(rest))
    }

    fn with_pins_wait(&self, (moving, due): (bool, f64), turns: bool) -> (bool, f64) {
        let (animating, rest) = self.pins.as_deref().map_or((false, f64::INFINITY), pins::Pins::schedule);
        if turns {
            (moving || animating, due.min(rest).min(self.media.playback.release_at()))
        } else {
            (moving || animating || self.media.playback.held(), due.min(rest))
        }
    }

    #[inline(never)]
    fn boxed(mut page: Box<Page<'static>>, surface: Surface, metrics: Measurements, library: std::sync::Arc<library::Library>) -> Box<Self> {
        let code = code::editor(page.session());
        if code.is_some() {
            // The host asks the editor about shortcuts; other letters with Control belong to the text system.
            page.set_routes_shortcut_keys(false);
        }
        Box::new(Self {
            code,
            code_told: Default::default(),
            calls: None,
            seat: None,
            art: queries::Art::default(),
            presented: None,
            shown_rects: Vec::new(),
            projection: None,
            pending_row_ranges: Vec::new(),
            supplied_slots: Vec::new(),
            audio: audio::Audio::default(),
            selection: None,
            drag_revision: None,
            outgoing_text: None,
            editing: (None, 0),
            spelling: Vec::new(),
            spelling_stamps: 0,
            pressed_search: None,
            pressed_entry: None,
            stays_within_ends: false,
            hold_point: None,
            reported_scroll: None,
            awaited_scroll: None,
            display_landings: Vec::new(),
            find: Default::default(),
            finder: None,
            raised: Default::default(),
            scrolls: ScrollPlaces::default(),
            pins: None,
            moves: Default::default(),
            told_swipes: swipes::Swipes::default(),
            key_calls: Vec::new(),
            activation: None,
            played: Vec::new(),
            told: None,
            recited: Vec::new(),
            told_runs: Vec::new(),
            hosted_texts: ShownTexts::new(),
            spoken_acts: None,
            spoken_step: None,
            media: Default::default(),
            moving_media: Default::default(),
            hosted_views: Default::default(),
            media_in_slots: false,
            element_scratch: Vec::new(),
            display_link: false,
            control_resources: Vec::new(),
            metrics,
            library,
            page: *page,
            surface,
            split: 0,
            screen_stack: None,
            modal_stack: None,
            shown: (f64::NAN, 0.),
            carried: None,
            stirs: 0,
            focus_call: 0,
        })
    }

    fn stamp(&self, id: u64, revision: u64) -> frame::Writer {
        let mut out = Vec::with_capacity(36);
        for field in [id, revision, self.presented.unwrap_or_default()] { out.extend(field.to_le_bytes()); }
        frame::Writer(out)
    }

    fn present(&mut self, revision: u64, success: bool) -> Option<()> {
        if self.page.snapshot().ok()?.revision != revision { return None }
        if success {
            if self.presented == Some(revision) { self.page.repeat_rows(); }
            self.presented = Some(revision);
            let page = &mut self.page;
            self.shown_rects.retain_mut(|shown| shown.follow(page).is_some());
        }
        Some(())
    }
}

pub fn shows_edit_menu(id: u64) -> bool {
    find::<PageHandle>(id).is_some_and(|handle| match handle.try_lock() {
        Ok(guard) => guard.as_ref().is_some_and(|live| live.page.edit_menu_holds_input()),
        Err(error) => matches!(error, std::sync::TryLockError::WouldBlock),
    })
}

pub fn page_presented(id: u64, revision: u64) -> bool {
    find::<PageHandle>(id)
        .and_then(|handle| {
            let mut guard = handle.try_lock().ok()?;
            let live = guard.as_mut()?;
            live.present(revision, true)?;
            audio::sync(live);
            Some(())
        })
        .is_some()
}

pub fn media_played(id: u64, instance: u32, event: loom_motion::MediaEvent) {
    if let Some(handle) = find::<PageHandle>(id) && let Ok(mut guard) = handle.try_lock() && let Some(live) = guard.as_mut() {
        if let Some(item) = live.page.session().instances().get(instance as usize) {
            live.played.push((instance, item.identity, event));
        }
    }
}

pub use pointer::{window_finger, window_pointer, window_scroll};
pub use holder::{Ground, Held, Holder, Offer, Pointer, Roll, Slot, Stand, Step, ask_hits, declines_press, holds_slot, inner_slots, keeps_wheel, place_spoken, scroll_places};

type PageHandle = Mutex<Option<Box<LivePage>>>;

fn trust(code: u32) -> Option<Trust> {
    match code {
        0 => Some(Trust::Untrusted),
        1 => Some(Trust::User),
        2 => Some(Trust::App),
        _ => None,
    }
}

fn surface(value: Input<'_>) -> Option<Surface> {
    let &[
        width,
        height,
        now,
        factor,
        backing,
        flags,
        row_keep,
        resources,
        ..,
    ] = list(value)?
    else {
        return None;
    };
    let flags: u32 = integer(flags)?;
    Some(Surface {
        viewport: Size {
            width: number(width)?,
            height: number(height)?,
        },
        now: number(now)?,
        grid: Grid {
            factor: number(factor)?,
            backing: number(backing)?,
        },
        dark: flags & 1 != 0,
        right_to_left: flags & 2 != 0,
        reduces_motion: flags & 4 != 0,
        accessibility: flags & 8 != 0,
        reduces_transparency: flags & 32 != 0,
        flat_glass: flags & 65536 != 0,
        hosts_glass: flags & (1 << 31) != 0,
        raises_thumbs: flags & 1048576 != 0,
        overflows_viewport: flags & 524288 != 0,
        button_feedback: loom_runtime::page::ButtonFeedback { enabled: flags & 16384 != 0, hover: flags & 32768 != 0, keeps_size: flags & 2097152 != 0 },
        inactive: flags & 64 != 0,
        behind: flags & (1 << 26) != 0,
        app_active: flags & 512 != 0,
        app_pointer: flags & 8388608 != 0,
        never_key: flags & (1 << 27) != 0,
        gives_outlines: flags & (1 << 28) != 0,
        draws_below: match list(value)?.get(15) {
            None => 0.,
            Some(&height) => number(height)?,
        },
        renders_frames: flags & 4096 != 0,
        draws_named_effects: flags & 4096 != 0 && flags & 4194304 != 0,
        capturing: flags & 262144 != 0,
        layout_only: flags & 8192 != 0,
        collecting_pins: false,
        rests: flags & 256 != 0,
        host_window_input: flags & 16777216 != 0,
        host_row_tracks: flags & (1 << 25) != 0,
        forbids_selection: flags & (1 << 29) != 0,
        guards_private: flags & (1 << 30) != 0,
        fields: fields(value, flags & 128 != 0)?,
        indicator: indicator(value)?,
        row_keep: match row_keep {
            Input::Null => None,
            value => Some(number(value)?),
        },
        resources: integer(resources)?,
    })
}

fn looks_ahead(value: Input<'_>) -> bool {
    list(value).and_then(|all| integer::<u32>(*all.get(5)?)).is_some_and(|flags| flags & 16 != 0)
}

thread_local! {
    static BARE_FIELDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_bare_fields(are_bare: bool) {
    BARE_FIELDS.set(are_bare);
}

fn fields(value: Input<'_>, hosts_text_fields: bool) -> Option<FieldHost> {
    let host = FieldHost { hosts_text_fields, is_bare: BARE_FIELDS.get(), ..FieldHost::PLAIN };
    let Some(&own) = list(value)?.get(11).filter(|own| !matches!(own, Input::Null)) else {
        return Some(host);
    };
    let &[inset, Input::Bool(aligns_by_writing_direction), ref rest @ ..] = list(own)? else {
        return None;
    };
    let empty_secret_host = match rest {
        [] => false,
        [Input::Bool(empty)] => *empty,
        _ => return None,
    };
    Some(FieldHost { text_field_inset: number(inset)?, aligns_by_writing_direction, empty_secret_host, ..host })
}

fn indicator(value: Input<'_>) -> Option<Option<loom_runtime::controls::scroll::Indicator>> {
    let Some(&style) = list(value)?.get(14) else { return Some(None) };
    if matches!(style, Input::Null) && list(value)?.len() >= 16 { return Some(None); }
    let &[width, expanded, inset, radius, top, bottom, hold, fade, color] = list(style)? else { return None };
    let optional = |v| if matches!(v, Input::Null) { Some(None) } else { number(v).map(Some) };
    let color = match color {
        Input::Null => None,
        _ => {
            let &[r, g, b, a] = list(color)? else { return None };
            Some([number(r)?, number(g)?, number(b)?, number(a)?])
        }
    };
    let style = loom_runtime::controls::scroll::Indicator {
        width: number(width)?, expanded: optional(expanded)?.unwrap_or(loom_runtime::controls::scroll::Scroller::HOVER_WIDTH.max(number(width)?)), inset: number(inset)?, radius: number(radius)?,
        top: optional(top)?, bottom: optional(bottom)?, hold: number(hold)?, fade: number(fade)?, color,
    };
    Some(Some(style).filter(|style| style.valid()))
}

fn insets(value: Input<'_>) -> Option<Option<[f64; 2]>> {
    match list(value)?.get(8..)? {
        &[] => Some(None),
        &[Input::Null | Input::Bool(true), Input::Null, ref extra @ ..] if (1..=7).contains(&extra.len()) => Some(None),
        &[top, bottom, ref extra @ ..] if extra.len() <= 7 => Some(Some([number(top)?, number(bottom)?])),
        _ => None,
    }
}

fn scroller_insets(value: Input<'_>) -> Option<[f64; 2]> {
    let Some(&own) = list(value)?.get(16) else { return Some([0.; 2]) };
    let &[top, bottom] = list(own)? else { return None };
    Some([number(top)?, number(bottom)?])
}

fn loop_pause(value: Input<'_>) -> Option<loom_runtime::page::LoopPause> {
    use loom_runtime::page::LoopPause;
    match list(value)?.get(12) {
        None | Some(Input::Null) => Some(LoopPause::FollowWindow),
        Some(Input::Bool(false)) => Some(LoopPause::None),
        Some(Input::Bool(true)) => Some(LoopPause::All),
        Some(Input::Text(id)) => Some(LoopPause::Below((*id).to_owned())),
        _ => None,
    }
}

fn host_texts(value: Input<'_>) -> Option<Option<Vec<&str>>> {
    let Some(&names) = list(value)?.get(13) else { return Some(None) };
    if matches!(names, Input::Null) && list(value)?.len() >= 15 { return Some(None); }
    list(names)?.iter().copied().map(text).collect::<Option<_>>().map(Some)
}

fn host_rows(value: Input<'_>) -> Option<Vec<HostRows>> {
    let Some(&entry) = list(value)?.get(10) else {
        return Some(Vec::new());
    };
    projected_rows(entry)
}

fn projected_rows(entry: Input<'_>) -> Option<Vec<HostRows>> {
    list(entry)?.iter().map(|&entry| match list(entry)? {
        &[node, start, end] => {
            let range = integer(start)?..integer(end)?;
            (range.start <= range.end).then_some(HostRows { node: integer(node)?, range, retained: Vec::new() })
        }
        &[node, indices] => {
            let indices = list(indices)?.iter().copied().map(integer).collect::<Option<_>>()?;
            HostRows::sparse(integer(node)?, indices)
        }
        _ => None,
    }).collect()
}

#[derive(Default)]
struct Measurements {
    presses: Vec<Option<TextSpot>>,
    pointer_hit: Option<text_hit::TextHit>,
    texts: HashMap<String, HashMap<(u32, i64, u64), TextAnswer>>,
    images: HashMap<String, Size>,
    bytes: usize,
    missing: bool,
    requests: Option<measurements::Requests>,
    hosted: Option<Hosted>,
    /// The sizes of the theme's pictures, for a runner; a page asks its host itself.
    dimensions: Option<loom_runtime::layout::page::ImageDimensions>,
}

impl Measurements {
    fn proposal(&mut self, page: &mut Page<'_>, surface: &Surface, limit: Size, settled: Option<&mut Vec<(u32, loom_runtime::model::Frame)>>, reason: &mut Reason) -> Option<Size> {
        page.validate_render(*surface, &[], None).ok()?;
        if let Some(hosted) = &mut self.hosted { hosted.prepare(page, surface); }
        let prior = std::mem::take(&mut self.missing);
        let result = page.measure_proposal(self, limit, surface, settled);
        if std::mem::replace(&mut self.missing, prior) {
            *reason = Reason::Pending;
            page.invalidate_host_layout();
            return None;
        }
        result.ok().filter(|size| size.width.is_finite() && size.height.is_finite())
    }

    pub(super) fn forget_hosted_texts(&mut self, session: &Session<'_>, instances: &[u32]) {
        if instances.is_empty() {
            return;
        }
        let Some(hosted) = self.hosted.as_mut() else {
            return;
        };
        hosted.last_broke = None;
        if hosted.texts.is_empty() {
            return;
        }
        let mut removed = std::collections::HashSet::with_capacity(instances.len());
        for &instance in instances {
            hosted.reset_scratch();
            if host::append_text_measure(session, instance, &mut hosted.scratch).is_some() {
                removed.insert(hosted.scratch.clone());
            }
        }
        if removed.is_empty() {
            return;
        }
        hosted.texts.retain(|key, _| {
            let keep = key.len() < 8 || !removed.contains(&key[8..]);
            if !keep {
                hosted.bytes = hosted.bytes.saturating_sub(key.len() + 96);
            }
            keep
        });
    }

    #[cfg(test)]
    pub(super) fn hosted_text_count(&self) -> usize {
        self.hosted.as_ref().map_or(0, |hosted| hosted.texts.len())
    }
}

#[derive(Clone, Copy)]
struct TextSample {
    raw_width: f64,
    floored_width: f64,
    answer: TextAnswer,
    broke: Option<bool>,
}

impl TextSample {
    #[inline]
    fn matches(&self, width: f64, floored: f64) -> bool {
        if self.raw_width.to_bits() == width.to_bits() {
            return true;
        }
        if let Some(broke) = self.broke {
            if !floored.is_nan() && self.floored_width.to_bits() == floored.to_bits() {
                return true;
            }
            if !broke {
                let w = self.answer.size.width;
                if floored >= w && (floored <= self.floored_width || w < self.floored_width) {
                    return true;
                }
            }
        }
        false
    }

    #[inline]
    fn is_ideal(&self) -> bool {
        self.floored_width.is_infinite()
            || (self.broke == Some(false) && self.answer.size.width < self.floored_width)
    }
}

struct TextCache {
    first: TextSample,
    extra: Vec<TextSample>,
    ideal_baseline: Option<f64>,
    next_evict: u8,
}

impl TextCache {
    #[inline]
    fn new(sample: TextSample, baseline: Option<f64>) -> Self {
        Self {
            first: sample,
            extra: Vec::new(),
            ideal_baseline: baseline.filter(|_| sample.is_ideal()),
            next_evict: 0,
        }
    }

    #[inline]
    fn find(&self, width: f64, floored: f64) -> Option<(TextAnswer, Option<bool>)> {
        if self.first.matches(width, floored) {
            return Some((self.first.answer, self.first.broke));
        }
        for sample in &self.extra {
            if sample.matches(width, floored) {
                return Some((sample.answer, sample.broke));
            }
        }
        None
    }

    #[inline]
    fn find_ideal(&self) -> Option<(TextAnswer, Option<bool>)> {
        if self.first.is_ideal() {
            return Some((self.first.answer, self.first.broke));
        }
        for sample in &self.extra {
            if sample.is_ideal() {
                return Some((sample.answer, sample.broke));
            }
        }
        None
    }

    fn put(&mut self, sample: TextSample, baseline: Option<f64>) {
        if sample.raw_width == f64::INFINITY || self.ideal_baseline.is_none() && sample.is_ideal() {
            self.ideal_baseline = baseline;
        }
        if self.extra.len() < 4 {
            self.extra.push(sample);
        } else {
            let slot = (self.next_evict as usize) & 3;
            self.next_evict = self.next_evict.wrapping_add(1);
            self.extra[slot] = sample;
        }
    }
}

#[inline]
fn floored_text_width(width: f64) -> f64 {
    if width.is_finite() {
        (width + 1e-6).floor().max(0.0)
    } else if width.is_infinite() && width.is_sign_positive() {
        f64::INFINITY
    } else {
        f64::NAN
    }
}

#[inline]
fn bytes_hash(line_limit: i64, bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ (line_limit as u64);
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub struct Hosted {
    asker: host::Asker,
    library: Option<std::sync::Arc<library::Library>>,
    glass_waves: bool,
    raw_inputs: bool,
    context: Option<(u64, Grid, bool, bool, FieldHost)>,
    bytes: usize,
    texts: Map<Box<[u8]>, TextCache>,
    pictures: Map<Box<[u8]>, Size>,
    controls: Map<Box<[u8]>, Option<Size>>,
    scratch: Vec<u8>,
    last_broke: Option<(InstanceId, Option<bool>)>,
    learned_widths: Map<u32, f64>,
    batch_supported: bool,
    deferring: bool,
    deferred: Vec<(u32, i64, f64)>,
    prep_req: Vec<u8>,
    prep_elem: Vec<u8>,
    prep_entries: Vec<(u64, u32, i64, usize, usize, bool, Option<f64>)>,
}

fn measured(text: PageText) -> ([f64; 2], Option<bool>, Option<f64>) {
    ([text.size.width, text.size.height], text.broke, Some(text.baseline))
}

impl Hosted {
    fn new(asker: host::Asker, raw_inputs: bool) -> Self {
        Self {
            asker,
            library: None,
            glass_waves: false,
            raw_inputs,
            context: None,
            bytes: 0,
            texts: Map::default(),
            pictures: Map::default(),
            controls: Map::default(),
            scratch: Vec::with_capacity(512),
            last_broke: None,
            learned_widths: Map::default(),
            batch_supported: true,
            deferring: false,
            deferred: Vec::new(),
            prep_req: Vec::new(),
            prep_elem: Vec::new(),
            prep_entries: Vec::new(),
        }
    }

    fn prepare(&mut self, page: &mut Page<'_>, surface: &Surface) {
        let context = Some((surface.resources, surface.grid, surface.right_to_left, surface.dark, surface.fields));
        if self.context != context {
            self.context = context;
            page.invalidate_host_layout();
            self.bytes = 0;
            self.texts.clear();
            self.pictures.clear();
            self.controls.clear();
            self.last_broke = None;
            self.learned_widths.clear();
            self.deferred.clear();
        }
    }

    fn media_time(&self) -> Option<f64> {
        let mut request = host::named("time.media")?;
        request.extend(0u32.to_le_bytes());
        self.asker.ask_with(host::FUNCTION, &mut request, |reply| packet(reply, number))
    }

    fn sizes(&mut self, kind: u32) -> Option<[f64; 2]> {
        self.asker.ask_with(kind, &mut self.scratch, input::size)
    }

    fn text_sizes(&mut self) -> Option<([f64; 2], Option<bool>, Option<f64>)> {
        self.asker.ask_with(host::TEXT, &mut self.scratch, input::text_size)
    }

    fn measures_texts(&self) -> bool {
        self.library.as_ref().is_some_and(|library| library.draws_texts()) && library::page_texts().is_some()
    }

    fn measures(&self, instance: u32, session: &Session<'_>) -> bool {
        self.measures_texts() && session.instances().get(instance as usize)
            .and_then(|item| item.properties.slice(session.properties()))
            .is_some_and(|props| loom_runtime::layout::host_text::host_text_ref(props, session.values()).is_none())
    }

    fn own_text(&self, instance: u32, width: f64, session: &Session<'_>) -> Option<([f64; 2], Option<bool>, Option<f64>)> {
        if !self.measures(instance, session) { return None; }
        let _fonts = self.library.as_ref()?.lend_fonts();
        library::page_texts()?(self, instance, width, session).map(measured)
    }

    fn own_title(&self, title: &str, size: f32, weight: Option<&str>, design: Option<&str>) -> Option<([f64; 2], Option<bool>, Option<f64>)> {
        if !self.measures_texts() { return None; }
        let _fonts = self.library.as_ref()?.lend_fonts();
        library::page_titles()?(title, size, weight, design).map(measured)
    }

    fn charge(&mut self, size: usize) {
        self.bytes += size + 96;
        if self.bytes > 16 << 20 {
            self.texts.clear();
            self.pictures.clear();
            self.controls.clear();
            self.bytes = size + 96;
        }
    }

    fn reset_scratch(&mut self) {
        if self.scratch.capacity() > 4096 {
            self.scratch = Vec::with_capacity(512);
        } else {
            self.scratch.clear();
        }
    }

    fn note_wrapped_width(&mut self, node: u32, width: f64) {
        if !width.is_finite() {
            return;
        }
        match self.learned_widths.get(&node).copied() {
            None => {
                self.learned_widths.insert(node, width);
            }
            Some(known) if known == width || known.is_nan() => {}
            Some(_) => {
                self.learned_widths.insert(node, f64::NAN);
            }
        }
    }

    fn text(&mut self, item: &TextItem<'_>, width: f64, session: &Session<'_>, line_breaks: Option<bool>) -> Option<TextAnswer> {
        let floored = if line_breaks.is_some() { width } else { floored_text_width(width) };
        let key_width = if width.is_finite() { floored } else { f64::INFINITY };
        if find::is_secret(session, item.instance) && self.measures_texts() {
            let ([width, height], broke, _) = self.own_text(item.instance, key_width, session)?;
            self.last_broke = Some((session.instances().get(item.instance as usize)?.identity, broke));
            return Some(TextAnswer { size: Size { width, height }, reusable: false });
        }
        self.reset_scratch();
        self.scratch.extend_from_slice(&key_width.to_le_bytes());
        self.scratch.extend_from_slice(&item.line_limit.to_le_bytes());
        host::append_text_measure(session, item.instance, &mut self.scratch)?;
        let inst = session.instances().get(item.instance as usize);
        let id = inst.map(|i| i.identity);
        let body = &self.scratch[8..];
        if let Some(cache) = self.texts.get(body)
            && !inst.and_then(|i| i.properties.slice(session.properties()))
                .and_then(|props| loom_runtime::layout::host_text::host_text_ref(props, session.values()))
                .is_some_and(|(_, generation)| generation == 0)
        {
            if let Some((answer, broke)) = cache.find(width, floored) {
                self.last_broke = id.map(|id| (id, broke));
                return Some(answer);
            }
            if key_width.is_finite()
                && self.deferring
                && let Some((ideal, _)) = cache.find_ideal()
                && ideal.size.height > 0.0
            {
                self.deferred.push((item.instance, item.line_limit, key_width));
                let mut lines = (ideal.size.width / key_width.max(1.0)).ceil().max(1.0);
                if item.line_limit > 0 {
                    lines = lines.min(item.line_limit as f64);
                }
                self.last_broke = id.map(|id| (id, None));
                return Some(TextAnswer {
                    size: Size {
                        width: ideal.size.width.min(key_width),
                        height: ideal.size.height * lines,
                    },
                    reusable: false,
                });
            }
        }
        if self.deferring {
            self.deferred.push((item.instance, item.line_limit, key_width));
            self.last_broke = id.map(|id| (id, None));
            let est_w = if key_width.is_finite() { key_width.min(180.0) } else { 40.0 };
            return Some(TextAnswer {
                size: Size { width: est_w, height: 18.0 },
                reusable: false,
            });
        }
        let ([w, h], broke, baseline) = if let Some(known) = self.own_text(item.instance, key_width, session) {
            known
        } else if line_breaks != Some(false) {
            self.text_sizes()?
        } else {
            self.asker.ask_with(host::TEXT_SIZE, &mut self.scratch, input::text_size)?
        };
        let answer = TextAnswer {
            size: Size { width: w, height: h },
            reusable: true,
        };
        let sample = TextSample {
            raw_width: width,
            floored_width: floored,
            answer,
            broke,
        };
        if let Some(cache) = self.texts.get_mut(&self.scratch[8..]) {
            cache.put(sample, baseline);
        } else {
            let key: Box<[u8]> = self.scratch[8..].into();
            self.charge(key.len());
            self.texts.insert(key, TextCache::new(sample, baseline));
        }
        if key_width.is_finite()
            && broke == Some(true)
            && let Some(inst) = inst
        {
            self.note_wrapped_width(inst.node.0, key_width);
        }
        self.last_broke = id.map(|id| (id, broke));
        Some(answer)
    }

    fn prepare_texts(&mut self, items: &[TextPrep], session: &Session<'_>) {
        if !self.batch_supported || items.is_empty() {
            return;
        }
        let mut req = std::mem::take(&mut self.prep_req);
        let mut elem_buf = std::mem::take(&mut self.prep_elem);
        let mut entries = std::mem::take(&mut self.prep_entries);
        req.clear();
        elem_buf.clear();
        entries.clear();
        req.extend_from_slice(&0u32.to_le_bytes());
        let mut expected_results = 0usize;
        let instances = session.instances();
        for &item in items {
            let start = elem_buf.len();
            if host::append_text_measure(session, item.instance, &mut elem_buf).is_none() {
                elem_buf.truncate(start);
                continue;
            }
            let end = elem_buf.len();
            let node = instances.get(item.instance as usize).map_or(u32::MAX, |i| i.node.0);
            let mut finite_w = if item.width.is_finite() {
                Some(item.width.floor().max(0.0))
            } else if !item.exact {
                self.learned_widths.get(&node).copied().filter(|w| w.is_finite())
            } else {
                None
            };
            let mut needs_ideal = finite_w.is_none();
            self.reset_scratch();
            self.scratch.extend_from_slice(&item.line_limit.to_le_bytes());
            self.scratch.extend_from_slice(&elem_buf[start..end]);
            if let Some(cache) = self.texts.get(self.scratch.as_slice()) {
                if cache.find_ideal().is_some() {
                    needs_ideal = false;
                }
                if let Some(w) = finite_w
                    && cache.find(w, w).is_some()
                {
                    finite_w = None;
                }
            }
            if !needs_ideal && finite_w.is_none() {
                elem_buf.truncate(start);
                continue;
            }
            let elem_len = end - start;
            let hash = bytes_hash(item.line_limit, &elem_buf[start..end]);
            let mut dup = false;
            for &(ph, _, ll, s, e, pi, pw) in &entries {
                if ph == hash
                    && ll == item.line_limit
                    && e - s == elem_len
                    && elem_buf[s..e] == elem_buf[start..end]
                {
                    if pi {
                        needs_ideal = false;
                    }
                    if pw == finite_w {
                        finite_w = None;
                    }
                    if !needs_ideal && finite_w.is_none() {
                        dup = true;
                        break;
                    }
                }
            }
            if dup {
                elem_buf.truncate(start);
                continue;
            }
            let wc = u8::from(finite_w.is_some());
            req.push(wc);
            req.push(u8::from(needs_ideal));
            if let Some(w) = finite_w {
                req.extend_from_slice(&w.to_le_bytes());
            }
            let Ok(len_u32) = u32::try_from(elem_len) else {
                elem_buf.truncate(start);
                continue;
            };
            req.extend_from_slice(&len_u32.to_le_bytes());
            req.extend_from_slice(&elem_buf[start..end]);
            expected_results += usize::from(needs_ideal) + usize::from(wc);
            entries.push((hash, node, item.line_limit, start, end, needs_ideal, finite_w));
        }
        if !entries.is_empty()
            && let Ok(count_u32) = u32::try_from(entries.len())
        {
            req[0..4].copy_from_slice(&count_u32.to_le_bytes());
            let asker = self.asker;
            let replied = asker.ask_with(host::TEXT_BATCH, &mut req, |reply| {
                let stride = match reply.len() {
                    n if n == expected_results * 25 => 25,
                    n if n == expected_results * 17 => 17,
                    _ => return Some(()),
                };
                let mut at = 0usize;
                let mut take_one =
                    |hosted: &mut Self, node: u32, line_limit: i64, req_w: f64, elem: &[u8]| {
                        let w = f64::from_le_bytes(reply[at..at + 8].try_into().unwrap());
                        let h = f64::from_le_bytes(reply[at + 8..at + 16].try_into().unwrap());
                        let tag = reply[at + stride - 1];
                        let baseline = if stride == 25 {
                            let value = f64::from_le_bytes(reply[at + 16..at + 24].try_into().unwrap());
                            (0.0..=1e7).contains(&value).then_some(value)
                        } else {
                            None
                        };
                        at += stride;
                        if !(0.0..=1e7).contains(&w) || !(0.0..=1e7).contains(&h) || tag > 2 {
                            return;
                        }
                        let broke = match tag {
                            1 => Some(false),
                            2 => Some(true),
                            _ => None,
                        };
                        let answer = TextAnswer {
                            size: Size { width: w, height: h },
                            reusable: true,
                        };
                        let sample = TextSample {
                            raw_width: req_w,
                            floored_width: req_w,
                            answer,
                            broke,
                        };
                        hosted.reset_scratch();
                        hosted.scratch.extend_from_slice(&line_limit.to_le_bytes());
                        hosted.scratch.extend_from_slice(elem);
                        if let Some(cache) = hosted.texts.get_mut(hosted.scratch.as_slice()) {
                            cache.put(sample, baseline);
                        } else {
                            let key: Box<[u8]> = hosted.scratch.as_slice().into();
                            hosted.charge(key.len());
                            hosted.texts.insert(key, TextCache::new(sample, baseline));
                        }
                        if req_w.is_finite() && broke == Some(true) && node != u32::MAX {
                            hosted.note_wrapped_width(node, req_w);
                        }
                    };
                for &(_, node, line_limit, start, end, needs_ideal, finite_w) in &entries {
                    let elem = &elem_buf[start..end];
                    if needs_ideal {
                        take_one(self, node, line_limit, f64::INFINITY, elem);
                    }
                    if let Some(fw) = finite_w {
                        take_one(self, node, line_limit, fw, elem);
                    }
                }
                Some(())
            });
            if replied.is_none() {
                self.batch_supported = false;
            }
        }
        if req.capacity() <= 65_536 {
            self.prep_req = req;
        }
        if elem_buf.capacity() <= 65_536 {
            self.prep_elem = elem_buf;
        }
        if entries.capacity() <= 512 {
            self.prep_entries = entries;
        }
    }

    fn title(&mut self, title: &str, size: f32, weight: Option<&str>, design: Option<&str>) -> Option<Size> {
        self.reset_scratch();
        self.scratch.extend_from_slice(&f64::INFINITY.to_le_bytes());
        self.scratch.extend_from_slice(&1i64.to_le_bytes());
        host::append_title(title, size, weight, design, None, false, false, &mut self.scratch)?;
        let body = &self.scratch[8..];
        if let Some(cache) = self.texts.get(body)
            && let Some((known, _)) = cache.find(f64::INFINITY, f64::INFINITY)
        {
            return Some(known.size);
        }
        let ([width, height], broke, baseline) = match self.own_title(title, size, weight, design) {
            Some(known) => known,
            None => self.text_sizes()?,
        };
        let size = Size { width, height };
        let sample = TextSample {
            raw_width: f64::INFINITY,
            floored_width: f64::INFINITY,
            answer: TextAnswer {
                size,
                reusable: true,
            },
            broke,
        };
        if let Some(cache) = self.texts.get_mut(&self.scratch[8..]) {
            cache.put(sample, baseline);
        } else {
            let key: Box<[u8]> = self.scratch[8..].into();
            self.charge(key.len());
            self.texts.insert(key, TextCache::new(sample, baseline));
        }
        Some(size)
    }

    pub fn private_label(&self, name: &str, format: &str) -> Option<(u64, Option<String>)> {
        self.asker.private_label(name, format)
    }

    pub fn icon(&self, name: &str) -> Option<Size> {
        if self.has_own_pictures() {
            return program::icons()?(name);
        }
        let [width, height] = if self.raw_inputs {
            self.asker.image_dimensions(name)?
        } else {
            let mut request = frame::Writer(vec![host::IMAGE_SIZE]);
            request.count(1)?;
            request.byte(5)?;
            request.string(name)?;
            self.asker.ask_with(host::BUILTIN, &mut request.0, input::size)?
        };
        Some(Size { width, height }).filter(|s| s.width > 0. && s.height > 0.)
    }

    fn picture(&mut self, instance: u32, session: &Session<'_>) -> Option<Size> {
        self.reset_scratch();
        host::append_element(session, instance, &mut self.scratch)?;
        if let Some(&known) = self.pictures.get(self.scratch.as_slice()) {
            return Some(known);
        }
        let [width, height] = self.sizes(host::PICTURE)?;
        let size = Size { width, height };
        let key: Box<[u8]> = self.scratch.as_slice().into();
        self.charge(key.len());
        self.pictures.insert(key, size);
        Some(size)
    }

    fn control_metric(&mut self, kind: u32, instance: u32, extent: f64, session: &Session<'_>) -> Option<Size> {
        self.reset_scratch();
        self.scratch.extend_from_slice(&extent.to_le_bytes());
        host::append_element(session, instance, &mut self.scratch)?;
        self.scratch.push(kind as u8);
        if let Some(&known) = self.controls.get(self.scratch.as_slice()) {
            return known;
        }
        self.scratch.pop();
        let size = self.sizes(kind).map(|[width, height]| Size { width, height });
        self.scratch.push(kind as u8);
        let key: Box<[u8]> = self.scratch.as_slice().into();
        self.charge(key.len());
        self.controls.insert(key, size);
        size
    }

    fn media(&self, instance: u32, offered: Size, session: &Session<'_>) -> Option<Size> {
        let item = session.instances().get(instance as usize)?;
        let mut request = Vec::with_capacity(256);
        request.extend_from_slice(&offered.width.to_le_bytes());
        request.extend_from_slice(&offered.height.to_le_bytes());
        request.extend_from_slice(&item.identity.0.to_le_bytes());
        host::append_element(session, instance, &mut request)?;
        let [width, height] = self.asker.ask_with(host::MEDIA, &mut request, input::size)?;
        Some(Size { width, height })
    }
}

impl Measurements {
    fn new(value: Input<'_>) -> Option<Self> {
        let mut host = Self::default();
        for &entry in list(value)? {
            let size = |w, h| {
                let (width, height) = (number(w)?, number(h)?);
                ((0.0..=1e7).contains(&width) && (0.0..=1e7).contains(&height))
                    .then_some(Size { width, height })
            };
            match list(entry)? {
                &[
                    Input::Int(0),
                    instance,
                    Input::Text(s),
                    lines,
                    width,
                    w,
                    h,
                    Input::Bool(reusable),
                ] => {
                    let width = number(width)?;
                    if !(width >= 0.) {
                        return None;
                    }
                    let key = (integer(instance)?, integer(lines)?, width.to_bits());
                    host.bytes += 96 + s.len();
                    if host
                        .texts
                        .entry(s.to_owned())
                        .or_default()
                        .insert(
                            key,
                            TextAnswer {
                                size: size(w, h)?,
                                reusable,
                            },
                        )
                        .is_some()
                    {
                        return None;
                    }
                }
                &[Input::Int(1), Input::Text(name), w, h] => {
                    host.bytes += 64 + name.len();
                    if host.images.insert(name.to_owned(), size(w, h)?).is_some() {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        (host.bytes <= 16 << 20).then_some(host)
    }

    fn size_with(&self, updates: &Self, reset: bool) -> Option<usize> {
        if reset {
            return Some(updates.bytes);
        }
        if updates.bytes == 0 {
            return Some(self.bytes);
        }
        let mut added = 0;
        for (text, values) in &updates.texts {
            let prior = self.texts.get(text);
            for key in values.keys() {
                if prior.is_none_or(|p| !p.contains_key(key)) {
                    added += 96 + text.len();
                }
            }
        }
        for key in updates.images.keys() {
            if !self.images.contains_key(key) {
                added += 64 + key.len();
            }
        }
        let total = self.bytes.checked_add(added)?;
        if total > 16 << 20 {
            return None;
        }
        Some(total)
    }

    fn install(&mut self, updates: Self, reset: bool, total: usize) {
        if reset {
            *self = Self {
                hosted: self.hosted.take(),
                ..updates
            };
            return;
        }
        for (text, values) in updates.texts {
            self.texts.entry(text).or_default().extend(values);
        }
        self.images.extend(updates.images);
        self.bytes = total;
    }
}

impl AccessHost for Measurements {
    fn hosted_links(&self, session: &Session<'_>, instance: u32, inner: loom_runtime::model::Frame) -> Vec<(String, String, loom_runtime::model::Frame)> {
        let asker = self.hosted.as_ref().map(|host| &host.asker);
        let told = Spoken(false, asker, None, None, false).hosted_links(session, instance, inner);
        if !told.is_empty() { return told }
        let mut request = Vec::new();
        let shown = asker.filter(|_| host::append_text_measure(session, instance, &mut request).is_some())
            .and_then(|asker| asker.ask_with(host::SHOWN_TEXT, &mut request, |reply| packet(reply, |value| shown_text(list(value)?))));
        shown.map_or(Vec::new(), |shown| shown.links.into_iter().map(|(_, target)| (String::new(), target, Default::default())).collect())
    }
}

impl Measurements {
    fn measure(&mut self, item: TextItem<'_>, width: f64, style: Option<(Values<'_>, &[EvaluatedProperty])>) -> TextAnswer {
        self.texts
            .get(item.text)
            .and_then(|sizes| sizes.get(&(item.instance, item.line_limit, width.to_bits())))
            .copied()
            .unwrap_or_else(|| {
                self.missing = true;
                if let Some(requests) = &mut self.requests {
                    requests.text(item, width, style);
                }
                TextAnswer {
                    size: Size::default(),
                    reusable: false,
                }
            })
    }

}

impl Measurements {
    fn own_press(&self, spot: &TextSpot, session: &Session<'_>) -> Option<Option<TextPress>> {
        let host = self.hosted.as_ref()?;
        let (spots, _fonts) = host.own_spots(host.measures(spot.instance, session))?;
        Some((spots.press)(host, spot.clone(), session))
    }

    fn own_point(&self, spot: &TextSpot, session: &Session<'_>) -> Option<Option<PagePoint>> {
        let host = self.hosted.as_ref()?;
        let (spots, _fonts) = host.own_spots(host.measures(spot.instance, session))?;
        Some((spots.point)(host, spot.clone(), session))
    }

    fn own_link(&self, spot: &TextSpot, session: &Session<'_>) -> Option<Option<std::ops::Range<usize>>> {
        let found = self.own_point(spot, session)?;
        Some(found.and_then(|found| found.link).map(|link| link.bytes).filter(|bytes| !bytes.is_empty()))
    }

    fn holds_any_letters(&self) -> bool {
        self.hosted.as_ref().is_some_and(|host| host.has_own_spots(host.measures_texts()))
    }

    fn holds_letters(&self, instance: u32, session: &Session<'_>) -> bool {
        self.hosted.as_ref().is_some_and(|host| host.has_own_spots(host.measures(instance, session)))
    }

    fn covered(&mut self, spot: &TextSpot, session: &Session<'_>) -> bool {
        if spot.uncovered > 0. || spot.spans == Value::Null && !spot.text.contains("||") {
            return false;
        }
        let Some(host) = self.hosted.as_mut() else { return false };
        host.reset_scratch();
        let area = spot.inner;
        for v in [spot.point.x - area.x, spot.point.y - area.y, area.width, area.height] {
            host.scratch.extend_from_slice(&v.to_le_bytes());
        }
        host::append_text_hit(session, spot.instance, spot.indents_from_right, &mut host.scratch).is_some()
            && host.asker.ask_with(host::SPOILER_HIT, &mut host.scratch, |reply| Some(reply == [1])).unwrap_or(false)
    }
}

impl TextHost for Measurements {
    fn image_dimensions(&self) -> Option<loom_runtime::layout::page::ImageDimensions> {
        self.dimensions
    }

    /// The width and the line count of a text for a runner's checks, from the sizes its host answers.
    fn text_lines(&mut self, item: TextItem<'_>, width: f64, session: &Session<'_>) -> Option<(f64, usize)> {
        let host = self.hosted.as_mut()?;
        let one = host.text(&item, f64::INFINITY, session, None)?.size;
        let at = host.text(&item, width, session, None)?.size;
        let lines = if one.height > 0. { (at.height / one.height).round() as usize } else { 0 };
        Some((at.width.max(if width >= one.width { one.width } else { 0. }), lines))
    }

    fn opening_scene(&mut self, session: &Session<'_>, instance: usize, frame: loom_runtime::model::Frame) -> Option<std::sync::Arc<dyn loom_runtime::host::SceneHost>> {
        loom_render::scene_pictures::opening_scene(session, instance, frame)
    }

    fn pointer_action(&self) -> Option<&loom_runtime::controls::text_actions::TextActionHit> {
        self.pointer_hit.as_ref()?.action()
    }

    fn shown_text(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<loom_runtime::layout::page::ShownText> {
        use loom_runtime::layout::page::{ShownLetter, ShownText};
        let host = self.hosted.as_mut()?;
        if let Some((spots, _fonts)) = host.own_spots(host.measures_texts()) {
            return (spots.shown)(host, spot, session);
        }
        let area = spot.inner;
        host.reset_scratch();
        for side in [area.x, area.y, area.width, area.height] {
            host.scratch.extend_from_slice(&side.to_le_bytes());
        }
        let intervals = host::letter_intervals(&spot.text, &mut host.scratch)?;
        host::append_text_measure(session, spot.instance, &mut host.scratch)?;
        let letters = host.asker.ask_with(host::LETTER_FRAMES, &mut host.scratch, |reply| packet(reply, |value| {
            let frames = list(value)?;
            if frames.len() != intervals.len() { return None; }
            let mut letters = Vec::with_capacity(frames.len());
            for (&item, units) in frames.iter().zip(intervals) {
                if matches!(item, Input::Null) { continue; }
                let &[line, x, y, width, height] = list(item)? else { return None };
                let (x, y, width, height) = (number(x)?, number(y)?, number(width)?, number(height)?);
                if ![x, y, width, height].into_iter().all(|n| n.abs() <= 1e7) || width < 0. || height < 0. { return None; }
                let frame = loom_runtime::model::Frame { x, y, width, height };
                letters.push(ShownLetter { units, line: integer(line)?, frame });
            }
            Some(letters)
        }))?;
        Some(ShownText { text: spot.text, letters })
    }

    fn text_press(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<TextPress> {
        if let Some(hit) = &self.pointer_hit && hit.instance == spot.instance {
            return hit.press.clone();
        }
        if let Some(press) = self.own_press(&spot, session) {
            self.text_link(spot, session);
            return press;
        }
        if self.covered(&spot, session) {
            return Some(TextPress::Hidden);
        }
        self.text_link(spot, session).map(TextPress::Link)
    }

    fn text_link(&mut self, spot: TextSpot, _: &Session<'_>) -> Option<String> {
        if self.hosted.is_some() && let Some(index) = spot.press_index {
            self.presses.resize_with(index + 1, || None);
            self.presses[index] = Some(spot);
        }
        None
    }

    fn link_frames(&mut self, spot: TextSpot, links: &[TextLink], session: &Session<'_>) -> Vec<Option<loom_runtime::model::Frame>> {
        if let Some(host) = &self.hosted && let Some((spots, _fonts)) = host.own_spots(host.measures(spot.instance, session)) {
            return (spots.links)(host, spot, session, links).unwrap_or_else(|| vec![None; links.len()]);
        }
        let asker = self.hosted.as_ref().map(|host| &host.asker);
        let mut shown = Spoken(false, asker, None, None, false).hosted_links(session, spot.instance, spot.inner).into_iter().peekable();
        links.iter().map(|link| {
            shown.next_if(|(label, target, _)| *label == link.text && *target == link.target).map(|(_, _, frame)| frame)
        }).collect()
    }

    fn media_time(&mut self) -> Option<f64> {
        self.hosted.as_ref()?.media_time()
    }

    fn segment_width(&mut self, title: &str, size: f32) -> Option<f64> {
        self.hosted.as_mut()?.title(title, size, Some("medium"), None).map(|s| s.width)
    }

    fn weighted_width(&mut self, title: &str, size: f32, weight: &str) -> Option<f64> {
        self.hosted.as_mut()?.title(title, size, Some(weight), None).map(|s| s.width)
    }

    fn line_size(&mut self, text: &str, size: f32, weight: f32, room: Option<f64>) -> Option<Size> {
        let weight = match weight {
            400. => None,
            500. => Some("medium"),
            _ => return None,
        };
        let line = self.hosted.as_mut()?.title(text, size, weight, None)?;
        Some(Size { width: line.width.min(room.unwrap_or(f64::INFINITY)), ..line })
    }

    fn icon_size(&mut self, name: &str) -> Option<Size> {
        match &mut self.hosted {
            Some(hosted) => hosted.icon(name),
            None => Some(self.image(name)).filter(|s| s.width > 0. && s.height > 0.),
        }
    }

    fn marker_width(&mut self, size: f32) -> Option<f64> {
        self.hosted.as_mut()?.title("A", size, None, None).map(|s| s.width)
    }

    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        self.measure(item, width, None)
    }

    fn field_prompt(&mut self, item: TextItem<'_>, width: f64, session: &loom_runtime::session::Session<'_>, props: &[EvaluatedProperty]) -> Option<TextAnswer> {
        use loom_runtime::layout::tree::Kind;
        if let Some(host) = &self.hosted
            && Kind::from_code(session.instances().get(item.instance as usize)?.kind) == Some(Kind::TextField)
        {
            let (spots, _fonts) = host.own_spots(host.measures_texts())?;
            return (spots.field)(item, width, session, props);
        }
        Some(self.styled_text(item, width, session.values(), props))
    }

    fn styled_text(&mut self, item: TextItem<'_>, width: f64, values: Values<'_>, props: &[EvaluatedProperty]) -> TextAnswer {
        self.measure(item, width, Some((values, props)))
    }

    fn text_size_only(&self) -> bool {
        self.hosted.is_some()
    }

    fn page_text_uses_session(&self) -> bool {
        self.hosted.is_some()
    }

    fn page_image_uses_session(&self) -> bool {
        self.hosted.as_ref().is_some_and(|hosted| !hosted.has_own_pictures())
    }

    fn wants_prepare_texts(&self) -> bool {
        self.hosted.as_ref().is_some_and(|h| h.batch_supported && !h.measures_texts())
    }

    fn prepare_texts(&mut self, items: &[TextPrep], session: &Session<'_>) {
        if let Some(hosted) = self.hosted.as_mut() {
            hosted.prepare_texts(items, session);
        }
    }

    fn set_deferring_texts(&mut self, deferring: bool) {
        if let Some(hosted) = self.hosted.as_mut() {
            hosted.deferring = deferring;
            if deferring {
                hosted.deferred.clear();
            }
        }
    }

    fn take_deferred_texts(&mut self) -> Vec<(u32, i64, f64)> {
        self.hosted.as_mut().map_or_else(Vec::new, |h| std::mem::take(&mut h.deferred))
    }

    fn text_baseline(&mut self, session: &Session<'_>, instance: u32) -> Option<f64> {
        let host = self.hosted.as_mut()?;
        if find::is_secret(session, instance) && host.measures_texts() {
            return host.own_text(instance, f64::INFINITY, session)?.2;
        }
        let item = session.instances().get(instance as usize)?;
        let limit = item.properties.slice(session.properties())?.iter().rev()
            .find(|p| p.key == 27 && p.action.is_none())
            .and_then(|p| session.values().integer(p.value))
            .unwrap_or(0);
        host.reset_scratch();
        host.scratch.extend_from_slice(&limit.to_le_bytes());
        host::append_text_measure(session, instance, &mut host.scratch)?;
        if let Some(baseline) = host.texts.get(host.scratch.as_slice()).and_then(|cache| cache.ideal_baseline)
        {
            return Some(baseline);
        }
        if let Some((_, _, baseline)) = host.own_text(instance, f64::INFINITY, session) {
            return baseline;
        }
        Some(host.control_metric(host::BASELINE, instance, 0.0, session)?.height)
    }

    fn field_baseline(&mut self, session: &Session<'_>, instance: u32, height: f64) -> Option<f64> {
        let host = self.hosted.as_mut()?;
        if let Some((spots, _fonts)) = host.own_spots(host.measures_texts()) {
            return (spots.field_baseline)(session, instance, height);
        }
        Some(host.control_metric(host::BASELINE, instance, height, session)?.height)
    }

    fn text_broke(&mut self, id: InstanceId) -> Option<bool> {
        self.hosted
            .as_ref()?
            .last_broke
            .filter(|&(known, _)| known == id)
            .and_then(|(_, broke)| broke)
    }

    fn page_text(&mut self, item: TextItem<'_>, width: f64, session: &Session<'_>, props: &[EvaluatedProperty], _: loom_runtime::model::Value, line_breaks: Option<bool>) -> TextAnswer {
        if let Some(answer) = self.hosted.as_mut().and_then(|h| h.text(&item, width, session, line_breaks)) {
            return answer;
        }
        self.styled_text(item, width, session.values(), props)
    }

    fn page_media(&mut self, instance: u32, offered: Size, session: &Session<'_>) -> Option<Size> {
        self.hosted.as_ref()?.media(instance, offered, session)
    }

    fn page_control(&mut self, instance: u32, width: f64, session: &Session<'_>) -> Option<Size> {
        self.hosted.as_mut()?.control_metric(host::CONTROL, instance, width, session)
    }

    fn page_hosts_field(&mut self, instance: u32, width: f64, session: &Session<'_>) -> bool {
        self.hosted.as_mut().and_then(|host| host.control_metric(host::HOSTED_CONTROL, instance, width, session)).is_some()
    }

    fn page_image(&mut self, item: loom_runtime::layout::page::ImageItem<'_>, session: &Session<'_>) -> Size {
        if self.hosted.as_ref().is_some_and(Hosted::has_own_pictures) && let Some(measure) = program::pictures() {
            return measure(item, session);
        }
        if let Some(size) = self.hosted.as_mut().and_then(|h| h.picture(item.instance, session)) {
            return size;
        }
        self.image(item.name)
    }

    fn image(&mut self, name: &str) -> Size {
        self.images.get(name).copied().unwrap_or_else(|| {
            self.missing = true;
            if let Some(requests) = &mut self.requests {
                requests.image(name);
            }
            Size::default()
        })
    }
}

fn binding(value: Input<'_>) -> Option<NamedBinding<'_, 'static>> {
    let &[Input::Text(name), kind, access, min, max] = list(value)? else {
        return None;
    };
    Some(NamedBinding {
        name,
        kind: match integer::<u8>(kind)? {
            0 => Kind::Pure,
            1 => Kind::Action,
            2 => Kind::Source,
            3 => Kind::Async,
            _ => return None,
        },
        access: trust(integer(access)?)?,
        min_arguments: integer(min)?,
        max_arguments: integer(max)?,
        replies: &[],
    })
}

#[cfg(test)]
pub(crate) fn translations(data: Option<&[u8]>) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            packet(data?, |root| {
                let Input::Record(entries) = root else {
                    return None;
                };
                let pairs = entries
                    .iter()
                    .map(|&(key, value)| Some((key, text(value)?)))
                    .collect::<Option<Vec<_>>>()?;
                loom_runtime::environment::Translations::new(pairs).ok()
            })
        },
    )
}

fn environment(
    fields: &[Input<'_>],
    discover: bool,
) -> Option<(
    std::sync::Arc<library::Library>,
    loom_runtime::environment::Environment<'static>,
)> {
    let (fields, palette) = match fields.split_last() {
        Some((Input::Record(tokens), rest)) => (rest, Some(*tokens)),
        _ => (fields, None),
    };
    let (replies, translations) = match fields {
        [replies @ .., source] if replies.len() == 2 => (
            replies,
            Some(find::<loom_runtime::environment::Translations>(integer(
                *source,
            )?)?),
        ),
        _ => (fields, None),
    };
    let library = std::sync::Arc::new(library::Library::new(
        library::Replies::read(replies)?,
        discover,
    )?);
    let mut env = library.environment();
    if let Some(palette) = palette {
        env = input::appearance(env, palette)?;
    }
    if let Some(translations) = translations {
        env = env.with_translations(translations);
    }
    Some((library, env))
}

fn configured(
    document: Option<&[u8]>,
    access: u32,
    config: Option<&[u8]>,
    discover: bool,
) -> Option<(
    Result<(Box<LivePage>, bool, Option<measurements::Requests>), loom_runtime::session::OpenError>,
    std::sync::Arc<library::Library>,
)> {
    let document = document?;
    let access = trust(access)?;
    packet(config?, |root| {
        let [settings, metrics, bindings, slots, rest @ ..] = list(root)? else {
            return None;
        };
        let (library, mut env) = environment(rest, discover)?;
        let surface = surface(*settings)?;
        let pause = loop_pause(*settings)?;
        let mut host = Measurements::new(*metrics)?;
        host.requests = discover.then(Default::default);
        let bindings = list(*bindings)?
            .iter()
            .copied()
            .map(binding)
            .collect::<Option<Vec<_>>>()?;
        let mut initial = Vec::new();
        let mut source_answers = Vec::new();
        for &entry in list(*slots)? {
            match list(entry)? {
                &[id, value] => initial.push((SlotId(integer(id)?), value)),
                [Input::Text("source"), row @ ..] if row.len() == 3 => {
                    source_answers.push(Input::List(row))
                }
                _ => return None,
            }
        }
        if !source_answers.is_empty() {
            let sources = library::Library::new(
                library::Replies::read(&[Input::List(&source_answers)])?,
                false,
            )?;
            env = env.with_opening_sources(std::sync::Arc::new(sources));
        }
        let page = Page::open_owned_with_environment(
            document, access, &initial, &bindings, env, surface, &mut host,
        );
        Some((
            page.map(|mut page| {
                page.set_loop_pause(pause);
                let requests = host.requests.take();
                let missing = host.missing;
                (
                    LivePage::boxed(Box::new(page), surface, host, library.clone()),
                    missing,
                    requests,
                )
            }),
            library,
        ))
    })
}

fn wallpaper(value: Input<'_>) -> Option<(loom_runtime::display::HostWallpaper, i64)> {
    use loom_runtime::display::HostWallpaper::{Color, Gradient, Pattern, Plain};
    if matches!(value, Input::Null) {
        return Some((Plain, 0));
    }
    let &[kind, phase, rotation, intensity, width, height, colors] = list(value)? else {
        return None;
    };
    let unit = |n| number(n).filter(|n| (0.0..=1.0).contains(n));
    let colors = list(colors)?
        .iter()
        .map(|&color| {
            let &[r, g, b, a] = list(color)? else {
                return None;
            };
            Some([unit(r)?, unit(g)?, unit(b)?, unit(a)?])
        })
        .collect::<Option<Vec<[f64; 4]>>>()?;
    let finite = |n| number(n).filter(|n| n.is_finite());
    let rotation = finite(rotation)?;
    let look = match integer(kind)? {
        0 => Color(*colors.first()?),
        1 => Gradient { colors, rotation },
        2 => Pattern {
            size: [finite(width)?, finite(height)?],
            colors,
            intensity: finite(intensity)?,
            rotation,
        },
        _ => return None,
    };
    Some((look, integer(phase)?))
}

#[cfg(test)]
pub(crate) fn open_hosted(document: Option<&[u8]>, access: u32, config: Option<&[u8]>, asker: host::Asker) -> LoomBridgeAnswer {
    open_with_facts(document, access, config, asker).answer
}

const OVER_A_WINDOW: &[u16] = &{
    use loom_compiler::PropKey::*;
    [Background as u16, Gradient as u16, Backdrop as u16, Shadow as u16, BorderColor as u16, BorderWidth as u16]
};

pub(crate) fn open_with_facts(
    document: Option<&[u8]>,
    access: u32,
    config: Option<&[u8]>,
    asker: host::Asker,
) -> LoomPageOpening {
    let refuse = |reason: String| {
        asker.refuse(reason);
        None
    };
    let mut reason = None;
    let mut broken = None;
    let mut checked = None;
    let facts = std::cell::Cell::new(0);
    let mut lazy_margin = -1.0;
    let answer = keep(
        |_| 0,
        || {
            let (Some(document), Some(access), Some(config)) = (document, trust(access), config)
            else {
                reason = Some(Reason::Invalid);
                return refuse("the opening call is incomplete".into());
            };
            let opened = packet(config, |root| {
                let &[settings, bindings, slots, colors, backdrop, ref mode @ ..] = list(root)? else {
                    return None;
                };
                let (mode, replaced) = match mode {
                    [mode @ .., Input::Text("replaces"), page] => (mode, Some(find::<PageHandle>(integer::<u64>(*page)?)?)),
                    _ => (mode, None),
                };
                let (mode, swiped) = match mode {
                    [mode @ .., Input::Text("swipedRows"), page] => (mode, integer::<u64>(*page).and_then(find::<PageHandle>)),
                    _ => (mode, None),
                };
                let (mode, scope, previous) = match mode {
                    [mode @ .., Input::Text("documentScope"), Input::List([page])] => {
                        (mode, None, Some(find::<PageHandle>(integer::<u64>(*page)?)?))
                    }
                    [mode @ .., Input::Text("documentScope"), scope_id] => {
                        (mode, Some(find::<loom_runtime::DocumentScope>(integer::<u64>(*scope_id)?)?), None)
                    }
                    _ => (mode, None, None),
                };
                let (mode, eager) = match mode {
                    [mode @ .., Input::Text("eagerRows")] => (mode, true),
                    _ => (mode, false),
                };
                let (mode, limit) = match mode {
                    [mode @ .., Input::Text("elementLimit"), limit] => (mode, Some(integer::<usize>(*limit)?)),
                    _ => (mode, None),
                };
                let (mode, still) = match mode {
                    [mode @ .., Input::Text("still")] => (mode, true),
                    _ => (mode, false),
                };
                let (mode, fonts) = match mode {
                    [mode @ .., Input::Text("fonts"), fonts] => (mode, *fonts),
                    _ => (mode, Input::Null),
                };
                let (mode, only_rules) = match mode {
                    [mode @ .., Input::Text("rule")] => (mode, true),
                    _ => (mode, false),
                };
                let (mode, rules, only) = match mode {
                    [mode @ .., Input::Text(how @ ("rules" | "check")), Input::Text(set)] => (mode, Some(*set), *how == "check"),
                    _ => (mode, None, false),
                };
                let found = rules.and_then(|set| loom_page_rules::check(set, document));
                if only {
                    checked = Some(match &found {
                        None => Reason::RulesKept,
                        Some(found) if found.over_budget => Reason::RuleBudget,
                        Some(_) => Reason::RuleBroken,
                    });
                }
                broken = found.map(|found| found.reason);
                if only || broken.is_some() {
                    return None;
                }
                let (mode, draws_texts) = match mode {
                    [mode @ .., Input::Text("drawsTexts")] => (mode, true),
                    _ => (mode, false),
                };
                let projects = matches!(mode, [Input::Bool(true), Input::Text("hostInputs" | "hostPins")]);
                let (deferred, lookup, draws_pins, host_animates) = match mode {
                    [] => (false, false, false, false),
                    [Input::Bool(true)] => (true, false, false, false),
                    [Input::Bool(deferred), Input::Text("rawInputs" | "translations")] => (*deferred, true, false, false),
                    [Input::Bool(true), Input::Text("hostInputs")] => (true, true, false, false),
                    [Input::Bool(true), Input::Text("drawsPins" | "hostPins")] => (true, true, true, true),
                    [Input::Text("drawsPins")] => (false, true, true, false),
                    [Input::Text("drawsPins"), Input::Bool(animates)] => (false, true, true, *animates),
                    _ => return None,
                };
                let edges = insets(settings)?;
                let rows = host_rows(settings)?;
                let pause = loop_pause(settings)?;
                let surface = surface(settings)?;
                let bindings = list(bindings)?
                    .iter()
                    .copied()
                    .map(binding)
                    .collect::<Option<Vec<_>>>()?;
                let mut initial = Vec::new();
                let mut streamed = Vec::new();
                let mut snapshots = Vec::new();
                for &slot in list(slots)? {
                    match list(slot)? {
                        &[id, value] => initial.push((SlotId(integer(id)?), value)),
                        &[id, Input::Null, total, Input::Bool(true)] => {
                            let slot = SlotId(integer(id)?);
                            snapshots.push(slot);
                            streamed.push((slot, integer(total)?));
                        }
                        &[id, Input::Null, total] => {
                            streamed.push((SlotId(integer(id)?), integer(total)?))
                        }
                        _ => return None,
                    }
                }
                let Input::Record(colors) = colors else {
                    return None;
                };
                let (backdrop, phase) = wallpaper(backdrop)?;
                let library =
                    std::sync::Arc::new(library::Library::hosted(asker, lookup).with_sound(access).with_drawn_texts(draws_texts).with_only_rules(only_rules));
                library.set_fonts(fonts)?;
                let mut metrics = Measurements {
                    hosted: Some(Hosted { library: Some(library.clone()), ..Hosted::new(asker, lookup) }),
                    ..Default::default()
                };
                let request = move |kind, slot: SlotId, start, count, req: &mut Vec<u8>, buf: &mut Vec<u8>| {
                    let (Ok(start), Ok(count)) = (u32::try_from(start), u32::try_from(count)) else {
                        return false;
                    };
                    req.clear();
                    req.extend_from_slice(&u32::from(slot.0).to_le_bytes());
                    req.extend_from_slice(&start.to_le_bytes());
                    req.extend_from_slice(&count.to_le_bytes());
                    asker.ask_into(kind, req, buf)
                };
                let mut env = input::appearance(library.environment(), colors)?;
                (env.eager_rows, env.still) = (eager, still);
                if rules == Some("overlay") { env.root_without = OVER_A_WINDOW; }
                if let Some(limit) = limit { env = env.with_element_limit(limit)?; }
                if let Some(scope) = scope { env = env.with_document_scope((*scope).clone()); }
                if !snapshots.is_empty() {
                    env = env.with_snapshot(std::sync::Arc::new(move |slot, start, count| {
                        if !snapshots.contains(&slot) {
                            return None;
                        }
                        let mut req = Vec::with_capacity(12);
                        let mut buf = Vec::new();
                        request(host::SLOT_SNAPSHOT, slot, start, count, &mut req, &mut buf)
                            .then_some(buf)
                    }));
                }
                let mut req = Vec::with_capacity(12);
                let mut fetch = |slot, start, count, buf: &mut Vec<u8>| {
                    request(host::SLOT_CHUNK, slot, start, count, &mut req, buf)
                };
                let chunks = (!streamed.is_empty()).then_some(loom_runtime::session::StreamedSlots {
                    slots: &streamed,
                    fetch: &mut fetch,
                });
                let names = host_texts(settings)?;
                let mut page = if only_rules {
                    Page::prepare_rules(document, access, &initial, &bindings, env, surface, &mut metrics)
                } else {
                    Page::prepare_hosted(
                        document,
                        access,
                        &initial,
                        chunks,
                        &bindings,
                        env,
                        surface,
                        edges,
                        rows,
                        (backdrop, phase),
                        deferred,
                        draws_pins,
                        host_animates,
                        pause,
                        &mut metrics,
                    )
                };
                if let (Ok(page), Some(names)) = (&mut page, names) { page.set_host_texts(&names); }
                if let (Ok(page), true) = (&mut page, lookup) { page.set_hosts_text(); }
                Some(page.map(|page| {
                    if matches!(mode, [Input::Bool(true), Input::Text("drawsPins")]) {
                        let session = page.session();
                        lazy_margin = session.row_margin(session.meta("lazyMargin")).unwrap_or(-1.0);
                    }
                    let mut live = LivePage::boxed(page, surface, metrics, library);
                    if !initial.is_empty() || !streamed.is_empty() {
                        live.supplied_slots.resize(live.page.session().state().len(), false);
                        for slot in initial.iter().map(|s| s.0).chain(streamed.iter().map(|s| s.0)) {
                            if let Some(supplied) = live.supplied_slots.get_mut(slot.0 as usize) { *supplied = true; }
                        }
                    }
                    (live, previous, swiped, replaced, projects)
                }))
            });
            match opened {
                None if checked.is_some() || broken.is_some() => {
                    reason = Some(checked.unwrap_or(Reason::Invalid));
                    None
                }
                None => {
                    reason = Some(Reason::Invalid);
                    refuse("the opening packet is malformed".into())
                }
                Some(Err(loom_runtime::session::OpenError::Runtime(loom_runtime::values::Error::Limit(limit)))) => {
                    reason = Some(match limit {
                        "frame work" | "instruction limit" => Reason::FrameLimit,
                        "evaluation time" => Reason::TimeLimit,
                        "element count" => Reason::ElementLimit,
                        _ => Reason::Unavailable,
                    });
                    refuse(limit.into())
                }
                Some(Err(error)) => refuse(format!("{error:?}")),
                Some(Ok((live, ..))) if live.metrics.missing => {
                    refuse("a text or a picture was not measured".into())
                }
                Some(Ok((mut live, previous, swiped, replaced, projects))) => {
                    if let Some(replaced) = replaced {
                        let mut replaced = replaced.try_lock().ok()?;
                        let replaced = replaced.as_mut().filter(|page| page.page.session().trust() == access)?;
                        live.carried = carried::Carried::of(replaced);
                    }
                    if let Some(previous) = previous {
                        let mut previous = previous.try_lock().ok()?;
                        let previous = previous.as_mut()?;
                        if previous.metrics.hosted.as_ref()?.asker.host != asker.host { return None; }
                        live.take_swiped_rows(previous);
                        live.page.inherit_document_scope(&mut previous.page);
                    }
                    if let Some(previous) = swiped.as_ref().and_then(|page| page.try_lock().ok())
                        && let Some(previous) = previous.as_ref()
                        && previous.metrics.hosted.as_ref().is_some_and(|hosted| hosted.asker.host == asker.host)
                    {
                        live.take_swiped_rows(previous);
                    }
                    let flags = facts::of(live.page.session());
                    if projects && flags & facts::WATCHES_CHANGES != 0 {
                        live.page.project_changes(Vec::new(), None).ok()?;
                    }
                    facts.set(flags);
                    Some(Mutex::new(Some(live)))
                }
            }
        },
    );
    let refusal = match broken {
        Some(text) => bytes(|| Some(text.into_bytes())),
        None => LoomBridgeAnswer::empty(crate::DONE),
    };
    LoomPageOpening { answer: reason.map_or(answer, Reason::refused), facts: facts.get(), refusal, lazy_margin }
}

pub(crate) struct ControlResources<'a> {
    pub(crate) hosts_glass: bool,
    pub(crate) direct: bool,
    pub(crate) reduces_motion: bool,
    pub(crate) fonts: Option<&'a PageFonts>,
    pub(crate) next_frame: bool,
    hosted: Option<&'a mut Hosted>,
    hosted_views: &'a media_slots::HostedViews,
    entries: &'a mut Vec<Vec<u8>>,
    pub(crate) native_rolls: Option<Vec<u32>>,
    next: usize,
}

impl ControlResources<'_> {
    pub(crate) fn hands_exit(&self, view: u64) -> bool {
        self.hosted_views.exits(view)
    }

    pub(crate) fn clear(&mut self) {
        self.next = 0;
    }

    pub(crate) fn glass_waves(&mut self) -> bool {
        self.hosted.as_mut().is_some_and(|host| {
            if let Some(allowed) = host.asker.ask_with(host::GLASS_WAVES, &mut Vec::new(), |bytes| Some(bytes == [1])) { host.glass_waves = allowed; }
            host.glass_waves
        })
    }

    pub(crate) fn icon(&mut self, name: &str) -> Option<Size> {
        self.hosted.as_mut()?.icon(name)
    }

    pub(crate) fn measure(&mut self, text: &str, size: f32, weight: Option<&str>, design: Option<&str>) -> Option<Size> {
        self.hosted.as_mut()?.title(text, size, weight, design)
    }

    pub(crate) fn line_carets(&mut self, mut bytes: Vec<u8>) -> Option<Vec<f64>> {
        let host = self.hosted.as_mut()?;
        host.asker.ask_with(host::LINE_CARETS, &mut bytes, |reply| packet(reply, input::line_carets))
    }

    pub(crate) fn panel(&mut self, page: &loom_runtime::page::Snapshot<'_, '_>, instance: u32, style: &mut crate::mac_display::Style) -> Option<(u32, u64)> {
        self.keep_look(host::panel(page, instance, style, None)?)
    }

    pub(crate) fn shader(&mut self, session: &Session<'_>, spec: Value, shader: &SceneShader) -> Option<(u32, u64)> {
        self.keep_look(host::metal_shader(session, spec, shader)?)
    }

    fn keep_look(&mut self, bytes: Vec<u8>) -> Option<(u32, u64)> {
        use std::hash::{Hash, Hasher};
        let mut key = loom_runtime::hashing::WordHasher::default();
        bytes.hash(&mut key);
        Some((self.keep(bytes)?, key.finish()))
    }

    pub(crate) fn store(&mut self, text: &str, size: f32, weight: Option<&str>, design: Option<&str>, color: u32, smooth: bool, centers: bool) -> Option<u32> {
        let mut bytes = Vec::new();
        host::append_title(text, size, weight, design, Some(color), smooth, centers, &mut bytes)?;
        self.keep(bytes)
    }

    #[cfg(test)]
    pub(crate) fn label(&self, resource: u32) -> Option<&[u8]> {
        self.entries.get(resource.checked_sub(host::CONTROL_RESOURCE)? as usize).map(Vec::as_slice)
    }

    pub(crate) fn keep(&mut self, bytes: Vec<u8>) -> Option<u32> {
        self.write_entry(|entry| *entry = bytes)
    }

    pub(crate) fn keep_copy(&mut self, bytes: &[u8]) -> Option<u32> {
        self.write_entry(|entry| {
            entry.clear();
            entry.extend_from_slice(bytes);
        })
    }

    fn write_entry(&mut self, write: impl FnOnce(&mut Vec<u8>)) -> Option<u32> {
        let index = u32::try_from(self.next).ok().filter(|&i| i < host::CONTROL_RESOURCE)?;
        if self.next == self.entries.len() {
            self.entries.push(Vec::new());
        }
        write(&mut self.entries[self.next]);
        self.next += 1;
        Some(host::CONTROL_RESOURCE | index)
    }
}

pub(crate) fn with_display<T>(
    id: u64,
    work: impl FnOnce(loom_runtime::page::Snapshot<'_, 'static>, &mut ControlResources<'_>) -> T,
) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let live = guard.as_mut()?;
    let moved = live.display_link && live.media.playback.moved(live.page.snapshot().ok()?.layout);
    let next_frame = live.display_link && {
        let (moving, due) = live.with_pins(live.page.host_motion_schedule());
        moving || moved || due.is_finite() || crate::split::moves(live.split)
    };
    let entries = &mut live.control_resources;
    let fonts = if live.display_link { Some(live.library.fonts.read().ok()?) } else { None };
    let mut labels = ControlResources {
        hosts_glass: live.surface.hosts_glass,
        direct: live.display_link,
        reduces_motion: live.surface.reduces_motion,
        fonts: fonts.as_deref().map(AsRef::as_ref),
        next_frame,
        hosted: live.metrics.hosted.as_mut(),
        hosted_views: &live.hosted_views,
        next: entries.len(),
        entries,
        native_rolls: None,
    };
    let result = work(live.page.snapshot().ok()?, &mut labels);
    labels.entries.truncate(labels.next);
    if let Some(rolls) = labels.native_rolls {
        live.page.presented_rolls(&rolls);
    }
    Some(result)
}

#[cfg(test)]
pub(crate) fn element(id: u64, instance: u32) -> LoomBridgeAnswer {
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let guard = handle.try_lock().ok()?;
        let live = guard.as_ref()?;
        host::shown_element(&live.page.snapshot().ok()?, instance, &live.control_resources)
    })
}

pub(crate) fn element_into(id: u64, instance: u32, dst: &mut [u8]) -> LoomBridgeAnswer {
    let Some(handle) = find::<PageHandle>(id) else {
        return super::REFUSED_ANSWER;
    };
    let Ok(mut guard) = handle.try_lock() else {
        return super::REFUSED_ANSWER;
    };
    let Some(live) = guard.as_mut() else {
        return super::REFUSED_ANSWER;
    };
    let handed_motion = if live.media_in_slots { None } else {
        media_slots::shown(&mut live.page, &mut live.hosted_views, id, instance, live.surface.now)
    };
    let mut scratch = std::mem::take(&mut live.element_scratch);
    let ok = live
        .page
        .snapshot()
        .ok()
        .and_then(|snapshot| host::shown_element_into(&snapshot, instance, &live.control_resources, handed_motion, &mut scratch))
        .is_some();
    if !ok {
        live.element_scratch = scratch;
        return super::REFUSED_ANSWER;
    }
    if scratch.len() <= dst.len() {
        let length = scratch.len();
        dst[..length].copy_from_slice(&scratch);
        live.element_scratch = scratch;
        return LoomBridgeAnswer {
            id: 0,
            length,
            state: super::DONE,
            reason: 0,
        };
    }
    drop(guard);
    bytes(|| Some(scratch))
}

#[cfg(test)]
pub use loom_runtime::controls::segments_wheel::SegmentStep;

#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub struct Slide {
    distance: f64,
    instance: u32,
}

#[cfg(test)]
impl Slide {
    pub(crate) fn scroll(self) -> Option<loom_runtime::page::Scroll> {
        (self.distance != 0. && self.distance.is_finite())
            .then_some(loom_runtime::page::Scroll { instance: self.instance, distance: self.distance })
    }
}

#[cfg(test)]
pub(crate) fn turn_segments(
    id: u64,
    x: f64,
    y: f64,
    slide: Slide,
    phase: u64,
    momentum: u64,
    dx: f64,
    dy: f64,
    shift: bool,
    continuing: bool,
) -> Option<SegmentStep> {
    use loom_runtime::controls::{Point, segments_wheel::WheelEvent, swipe_wheel::EventPhase};
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let event = WheelEvent {
        token: 1,
        phase: EventPhase(phase),
        momentum: EventPhase(momentum),
        delta: Point { x: dx, y: dy },
        shift,
    };
    guard
        .as_mut()?
        .page
        .route_segment_wheel(Point { x, y }, slide.scroll(), event, continuing)
        .ok()
}

#[cfg(test)]
fn handler(id: u64, question: &str, x: f64, y: f64, slide: Slide) -> Option<u64> {
    let (scroll, distance) = slide.query_args();
    let bytes = queries::query(id, &[Input::Text(question), Input::Double(x), Input::Double(y), scroll, Input::Double(distance)])?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

#[cfg(test)]
fn swipe_target(id: u64, x: f64, y: f64, slide: Slide) -> Option<u64> {
    handler(id, "swipeHandler", x, y, slide)
}

#[cfg(test)]
fn wheel_target(id: u64, x: f64, y: f64, slide: Slide) -> Option<u64> {
    handler(id, "wheelHandler", x, y, slide)
}

#[cfg(test)]
fn strip_target(id: u64, x: f64, y: f64) -> Option<u32> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    guard.as_mut()?.page.swipe_target(loom_runtime::controls::Point { x, y }, true, None).ok()?
}

#[cfg(test)]
impl Slide {
    fn query_args(self) -> (Input<'static>, f64) {
        if self.distance != 0. && self.distance.is_finite() {
            (Input::Int(i64::from(self.instance)), self.distance)
        } else {
            (Input::Null, 0.)
        }
    }
}

#[cfg(test)]
fn pinch_handler(id: u64, x: f64, y: f64, rotate: bool, slide: Slide) -> Option<u64> {
    let (scroll, distance) = slide.query_args();
    let bytes = queries::query(id, &[Input::Text("pinchHandler"), Input::Double(x), Input::Double(y), Input::Bool(rotate), scroll, Input::Double(distance)])?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

pub(super) fn element_name(page: &loom_runtime::page::Page<'_>, index: u32) -> Option<u64> {
    let index = index as usize;
    let instances = page.snapshot().ok()?.session.instances();
    let node = instances.get(index)?.node.0;
    Some((u64::from(node) << 32) | u64::from(crate::mac_display::name(instances, index)))
}

#[test]
fn swipe_targets_separate_button_strips_from_view_gestures() {
    let id = motion_tests::test_page(r##"state n = 0
VStack(spacing: 0) {
    Rect().frame(width: 80, height: 40).reveal(leading: [["id": "read", "title": "Read", "color": "#8e8e93"]]) { n += 1 }
    Rect().frame(width: 80, height: 40).onSwipe { n += direction }
    Rect().frame(width: 80, height: 40).onSwipe { n += direction }.disabled(true)
}"##);
    assert!(strip_target(id, 210., 640.).is_some());
    assert!(swipe_target(id, 210., 640., Slide::default()).is_none());
    assert!(swipe_target(id, 210., 680., Slide::default()).is_some());
    assert!(strip_target(id, 210., 680.).is_none());
    assert!(swipe_target(id, 210., 720., Slide::default()).is_none());
    assert!(crate::free(id));
}

#[cfg(test)]
fn segment_hit(id: u64, x: f64, y: f64, slide: Slide) -> Option<(u64, f64)> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    guard
        .as_mut()?
        .page
        .segment_wheel_at(loom_runtime::controls::Point { x, y }, slide.scroll())
        .ok()?
}

#[test]
fn a_slid_page_finds_the_wheel_target_that_is_drawn_under_the_pointer() {
    let id = motion_tests::test_page(r##"state n = 0
ScrollView {
    VStack(spacing: 0) {
        Rect().frame(height: 190)
        ScrollView { Rect().frame(height: 600) }.frame(height: 120)
        Rect().frame(height: 40).fillWidth().onSwipe { n += direction }
        Segments(titles: ["One", "Two"], selected: 0).onChange { n += 1 }.fillWidth().frame(height: 40)
        Rect().frame(height: 40).fillWidth().onScroll { n += 1 }
        ZStack { Rect().fillWidth().fillHeight() }.fillWidth().frame(height: 40).swallowsScroll()
        Rect().frame(height: 3000)
    }.fillWidth()
}.fillWidth().fillHeight()"##);
    let hit = |y, slide| wheel_hit(id, 80., y, false, false, slide).unwrap();
    let still = Slide::default();
    let (outer, inner) = (hit(20., still), hit(250., still));
    assert!(outer >= 0 && inner > outer);
    let slide = Slide { distance: 90., instance: outer as u32 };
    let places = |slide| {
        let shown = |found: &dyn Fn(f64) -> bool| (0..12).map(|row| f64::from(row) * 40. + 10.).filter(|&y| found(y)).collect::<Vec<_>>();
        [
            shown(&|y| hit(y, slide) == inner),
            shown(&|y| swipe_target(id, 80., y, slide).is_some()),
            shown(&|y| segment_hit(id, 80., y, slide).is_some()),
            shown(&|y| wheel_target(id, 80., y, slide).is_some()),
            shown(&|y| wheel_blocked(id, 80., y, false, slide).unwrap()),
        ]
    };
    for _ in 0..2 {
        assert_eq!(places(slide), [vec![130., 170., 210.], vec![250.], vec![290.], vec![330.], vec![370.]]);
        assert_eq!(places(still), [vec![210., 250., 290.], vec![330.], vec![370.], vec![410.], vec![450.]]);
    }
    assert!(crate::free(id));
}

#[cfg(test)]
fn blocking_page(strip: &str, right_to_left: bool) -> u64 {
    let source = format!("state page = 0
ZStack(alignment: .topLeading) {{
    Pager(selection: $page) {{ Rect(); Rect() }}.frame(width: 200, height: 200)
    {strip}
}}.frame(width: 200, height: 200)");
    let mut config = motion_tests::packet(None, None);
    if right_to_left {
        config[60] = 2;
    }
    let answer = open(Some(&motion_tests::test_document(&source)), 2, Some(&config));
    assert_eq!(answer.state, crate::DONE);
    answer.id
}

#[cfg(test)]
fn pager_blocked_at(id: u64, x: f64, y: f64) -> bool {
    use loom_runtime::session::Input;
    queries::query(id, &[Input::Text("hitPager"), Input::Double(x), Input::Double(y)]).is_none()
}

#[cfg(test)]
const STRIP: &str = "HStack { Rect().frame(width: 40, height: 30) }.frame(width: 200, height: 40).background(.card)";

#[test]
fn a_swipe_over_a_strip_that_blocks_paging_does_not_page() {
    let id = blocking_page(&format!("{STRIP}.blocksPaging()"), false);
    assert!(pager_blocked_at(id, 100., 20.));
    assert!(!pager_blocked_at(id, 100., 100.));
    assert!(crate::free(id));
    let id = blocking_page(STRIP, false);
    assert!(!pager_blocked_at(id, 100., 20.));
    assert!(crate::free(id));
}

#[test]
fn a_swipe_beside_the_strip_that_blocks_paging_still_pages() {
    let id = blocking_page("HStack { Rect().frame(width: 40, height: 30) }.frame(width: 100, height: 40).background(.card).blocksPaging()", false);
    assert!(pager_blocked_at(id, 50., 20.));
    assert!(!pager_blocked_at(id, 150., 20.));
    assert!(!pager_blocked_at(id, 50., 100.));
    assert!(crate::free(id));
}

#[test]
fn a_decoration_drawn_above_the_strip_hides_blocks_paging() {
    let id = blocking_page(&format!("{STRIP}.blocksPaging()\n    Rect().frame(width: 100, height: 40)"), false);
    assert!(!pager_blocked_at(id, 50., 20.));
    assert!(pager_blocked_at(id, 150., 20.));
    assert!(crate::free(id));
    let id = blocking_page(&format!("{STRIP}.blocksPaging()\n    Rect().frame(width: 100, height: 40).hitThrough()"), false);
    assert!(!pager_blocked_at(id, 50., 20.));
    assert!(pager_blocked_at(id, 150., 20.));
    assert!(crate::free(id));
}

#[test]
fn blocks_paging_with_a_false_condition_does_not_block() {
    let id = blocking_page(&format!("{STRIP}.blocksPaging(false)"), false);
    assert!(!pager_blocked_at(id, 100., 20.));
    assert!(crate::free(id));
    let id = blocking_page(&format!("{STRIP}.blocksPaging(true)"), false);
    assert!(pager_blocked_at(id, 100., 20.));
    assert!(crate::free(id));
}

#[test]
fn a_strip_that_blocks_paging_is_found_where_a_right_to_left_page_draws_it() {
    let strip = "HStack { Rect().frame(width: 40, height: 30) }.frame(width: 100, height: 40).background(.card).blocksPaging()";
    let id = blocking_page(strip, true);
    // The 200 wide page sits at the right edge of the 420 wide viewport, so its leading strip is the right half of it.
    assert!(pager_blocked_at(id, 370., 20.));
    assert!(!pager_blocked_at(id, 270., 20.));
    assert!(!pager_blocked_at(id, 370., 100.));
    assert!(crate::free(id));
}

#[test]
fn a_scroll_view_is_where_a_slid_page_shows_it() {
    let id = motion_tests::test_page(r##"ScrollView {
    VStack(spacing: 0) {
        Rect().frame(height: 190)
        ScrollView { Rect().frame(height: 600) }.frame(height: 120).fillWidth()
        Rect().frame(height: 3000)
    }.fillWidth()
}.fillWidth().fillHeight()"##);
    let hit = |y| wheel_hit(id, 80., y, false, false, Slide::default()).unwrap() as u32;
    let (outer, inner) = (hit(20.), hit(250.));
    let top = |scroll, distance, instance| scroll_frame(id, scroll, Slide { distance, instance }).unwrap().y;
    let (page, list) = (top(outer, 0., 0), top(inner, 0., 0));
    assert_eq!(list - page, 190.);
    assert_eq!([top(inner, 90., outer), top(outer, 90., outer), top(inner, 90., inner)], [list - 90., page, list]);
    let child = |scroll: u32| with_page_snapshot(id, |s| {
        let e = s.layout.element(scroll as usize).unwrap();
        let first = s.layout.layout.tree.children(e)[0];
        (0..s.session.instances().len()).find(|&i| s.layout.element(i) == Some(first)).unwrap() as u32
    }).unwrap();
    let (column, row) = (child(outer), child(inner));
    assert_eq!([top(row, 0., 0), top(row, 90., outer), top(row, 90., inner)], [list, list - 90., list - 90.]);
    assert_eq!(top(column, 90., outer), page - 90.);
    assert!(scroll_frame(id, u32::MAX, Slide::default()).is_none());
    assert!(crate::free(id));
}

#[cfg(test)]
fn wheel_blocked(id: u64, x: f64, y: f64, paging: bool, slide: Slide) -> Option<bool> {
    let (scroll, distance) = slide.query_args();
    let bytes = queries::query(id, &[Input::Text("wheelBlocked"), Input::Double(x), Input::Double(y), Input::Bool(paging), scroll, Input::Double(distance)])?;
    Some(bytes.first() == Some(&1))
}

#[cfg(test)]
pub(crate) fn slide_due(id: u64, now: f64) -> Option<(bool, u64)> {
    let handle = find::<PageHandle>(id)?;
    let guard = handle.try_lock().ok()?;
    let live = guard.as_ref()?;
    let (moving, due) = live.with_pins(live.page.host_motion_schedule());
    Some((moving || crate::split::moves(live.split) || due.is_finite() && due <= now, live.page.revision().ok()?))
}

#[cfg(test)]
pub(super) fn wheel_hit(id: u64, x: f64, y: f64, horizontal: bool, bounce: bool, slide: Slide) -> Option<isize> {
    let (scroll, distance) = slide.query_args();
    let point = (x.is_finite() && y.is_finite()).then_some((x, y));
    let (px, py) = point.map_or((Input::Null, Input::Null), |(x, y)| (Input::Double(x), Input::Double(y)));
    match queries::query(id, &[Input::Text("wheelHit"), px, py, Input::Bool(horizontal), Input::Bool(bounce), scroll, Input::Double(distance)]) {
        Some(bytes) => Some(u32::from_le_bytes(bytes.try_into().ok()?) as isize),
        None => find::<PageHandle>(id).map(|_| -1),
    }
}

#[cfg(test)]
pub(crate) fn scroll_frame(id: u64, scroll: u32, slide: Slide) -> Option<crate::scroll::ControlRect> {
    let (slid, distance) = slide.query_args();
    let bytes = queries::query(id, &[Input::Text("scrollFrame"), Input::Int(i64::from(scroll)), slid, Input::Double(distance)])?;
    let f = |i: usize| Some(f64::from_le_bytes(bytes.get(i..i + 8)?.try_into().ok()?));
    Some(crate::scroll::ControlRect { x: f(0)?, y: f(8)?, width: f(16)?, height: f(24)? })
}

#[cfg(test)]
pub(super) fn scroll_instance(id: u64, name: Option<&str>) -> Option<isize> {
    let bytes = queries::query(id, &[Input::Text("scrollInstance"), name.map_or(Input::Null, Input::Text)])?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as isize)
}

pub(crate) fn menu_rows(id: u64, entries: &[loom_runtime::controls::submenu::Entry], point: loom_runtime::controls::Point, highlight: bool) -> Option<loom_runtime::controls::submenu::Rows> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    guard.as_mut()?.page.menu_rows(entries, point, highlight).ok()
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollJump {
    edge: f64,
    scroll: isize,
    identity: u64,
    offset: f64,
    sticks_to_bottom: bool,
    taken: bool,
}

#[cfg(test)]
impl Default for ScrollJump {
    fn default() -> Self {
        Self { edge: 0., scroll: -1, identity: u64::MAX, offset: 0., sticks_to_bottom: false, taken: false }
    }
}

#[cfg(test)]
pub(crate) fn request_scroll(id: u64, request: loom_runtime::layout::request::ScrollRequest, previous: Option<&str>, queues: bool) -> Option<ScrollJump> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let page = &mut guard.as_mut()?.page;
    if queues {
        page.request_scroll_after(request, previous);
        return Some(ScrollJump { taken: true, ..Default::default() });
    }
    let preview = page.scroll_moved_by(&request)?;
    let mut jump = ScrollJump { edge: preview.edge, scroll: preview.instance as isize, ..Default::default() };
    if let Some(to) = preview.destination {
        jump.identity = page.snapshot().ok()?.session.instances().get(preview.instance as usize)?.identity.0;
        jump.offset = to.offset;
        jump.sticks_to_bottom = to.sticks_to_bottom;
    }
    Some(jump)
}

pub(crate) fn motion(id: u64) -> LoomBridgeAnswer {
    use loom_runtime::layout::tree::{Kind as Element, bit};
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        let slides = live.page.slide_targets();
        let (moving, due) = live.with_pins(live.page.host_motion_schedule());
        let moving = moving || crate::split::moves(live.split);
        let is_busy = live.page.shows_busy().ok()?;
        live.page.play_row_icons();
        let has_swipe_news = swipes::swipes(&live.page) != live.told_swipes;
        let rows = u8::from(live.page.is_reordering()) << 5;
        let is_lifted = live.page.lifted_row_hole().is_some();
        let snapshot = live.page.snapshot().ok()?;
        let tab = u8::from(snapshot.layout.tab_pressed()) | u8::from(snapshot.layout.holds_tab()) << 1;
        let capacity = if live.scrolls.range.is_empty() { 17 } else { 128 };
        let mut w = frame::Writer(Vec::with_capacity(capacity + 5 * usize::from(tab != 0)));
        w.byte(rows | u8::from(moving))?;
        w.floats(&[due])?;
        w.u64(snapshot.revision)?;
        let instances = snapshot.session.instances();
        let revision = snapshot.session.revision();
        live.scrolls.anchors.clear();
        let scan = if live.scrolls.revision == revision {
            live.scrolls.range.clone()
        } else {
            0..u32::try_from(instances.len()).ok()?
        };
        let mut range = 0..0;
        for at in scan {
            let instance = &instances[at as usize];
            if !matches!(Element::from_code(instance.kind), Some(Element::Scroll | Element::HScroll | Element::TokenField)) {
                continue;
            }
            if range.is_empty() {
                range.start = at;
            }
            range.end = at + 1;
            let Some(e) = snapshot.layout.element(at as usize) else {
                continue;
            };
            let layout = &snapshot.layout.layout;
            if layout.holds_hidden_pages && !layout.tree.n(e).has(bit::MEASURED) {
                continue;
            }
            let offset = layout.tree.offset(e);
            let content = layout.tree.content(e);
            let frame = layout.tree.n(e).frame;
            if instance.kind == Element::TokenField as u8 && content.height <= frame.height {
                continue;
            }
            w.u32(at)?;
            w.u32(instance.node.0)?;
            w.u64(instance.identity.0)?;
            let x = slides.iter().find(|(strip, _)| *strip == e).map_or(offset.x, |slide| slide.1);
            w.floats(&[x, offset.y, content.width, content.height, frame.width, frame.height])?;
            if offset.y < 0. || offset.y > (content.height - frame.height).max(0.) {
                w.u32(u32::MAX - 8)?;
            } else if x < 0. || x > (content.width - frame.width).max(0.) {
                w.u32(u32::MAX - 7)?;
            }
            if live.page.holds_hosted_pager(instance.identity) && let Some(state) = layout.tree.scroll(e) {
                w.u32(u32::MAX - 6)?;
                w.count(layout.tree.n(e).laid.len())?;
                w.count((state.pager_shown + 1) as usize)?;
                w.count((state.pager_keep + 1) as usize)?;
            }
            let row = snapshot.layout.row_in_view(e);
            let (shift, lead) = layout.tree.scroll(e).map_or((0., 0.), |s| (s.anchor_shift, s.lead));
            if lead != 0. {
                w.u32(u32::MAX - 2)?;
                w.floats(&[lead])?;
            }
            if row.is_some() || shift != 0. {
                live.scrolls.anchors.insert(instance.identity, ScrollAnchor { origin: offset.y, shift, row, placed: None });
            }
            if let Some((node, row, place)) = row {
                w.u32(u32::MAX)?;
                w.u32(node)?;
                w.u32(u32::try_from(row).ok()?)?;
                w.floats(&[place])?;
            }
        }
        w.0[0] |= u8::from(!moving && snapshot.display.drawing().and_then(|s| s.cleanup) == Some(due)) << 7;
        w.0[0] |= u8::from(is_busy) << 1 | u8::from(snapshot.layout.is_moving()) << 2 | u8::from(has_swipe_news) << 3;
        w.0[0] |= u8::from(!snapshot.layout.cleared_tokens().is_empty()) << 6;
        w.0[0] |= u8::from(live.scrolls.row_generation != snapshot.layout.row_generation) << 4;
        if !snapshot.layout.needed_host_texts.is_empty() {
            w.u32(u32::MAX - 1)?;
        }
        if tab != 0 {
            w.u32(u32::MAX - 5)?;
            w.byte(tab)?;
        }
        if is_lifted {
            w.u32(u32::MAX - 4)?;
        }
        live.scrolls.row_generation = snapshot.layout.row_generation;
        live.scrolls.revision = revision;
        live.scrolls.range = range;
        if let Some(host) = live.metrics.hosted.as_ref().map(|h| h.asker.host) {
            let updates = live
                .page
                .panel_placements(&mut live.scrolls.wheel_panels)
                .ok()?;
            if !updates.is_empty() {
                w.u32(u32::MAX - 3)?;
                w.u64(host)?;
                w.placements(&updates)?;
            }
        }
        Some(w.0)
    })
}

pub(crate) fn open(
    document: Option<&[u8]>,
    access: u32,
    config: Option<&[u8]>,
) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let (live, missing, _) = configured(document, access, config, false)?.0.ok()?;
            (!missing).then(|| Mutex::new(Some(live)))
        },
    )
}

#[cfg(test)]
pub(crate) fn requirements(
    document: Option<&[u8]>,
    access: u32,
    config: Option<&[u8]>,
) -> LoomBridgeAnswer {
    bytes(|| {
        let (result, library) = configured(document, access, config, true)?;
        if let Some(requests) = library.requests()? {
            return Some(requests);
        }
        match result {
            Ok((live, _, requests)) => requests?.encode(live.page.snapshot().ok()?),
            Err(error) => {
                let mut message = b"LPE1".to_vec();
                message.extend_from_slice(format!("{error:?}").as_bytes());
                Some(message)
            }
        }
    })
}

fn optional_integer<T: TryFrom<i64>>(value: Input<'_>) -> Option<Option<T>> {
    match value {
        Input::Null => Some(None),
        value => Some(Some(integer(value)?)),
    }
}

fn list_operation(value: Input<'_>) -> Option<ListOp<'_>> {
    Some(match list(value)? {
        &[Input::Int(0), at, record] => ListOp::Insert {
            at: integer(at)?,
            record,
        },
        &[Input::Int(1), key, record, at] => ListOp::Update {
            key,
            record,
            at: optional_integer(at)?,
        },
        &[Input::Int(2), key, Input::Record(fields), at] => ListOp::Patch {
            key,
            fields,
            at: optional_integer(at)?,
        },
        &[Input::Int(3), key, at] => ListOp::Remove {
            key,
            at: optional_integer(at)?,
        },
        &[Input::Int(4), key, to, from] => ListOp::Move {
            key,
            to: integer(to)?,
            from: optional_integer(from)?,
        },
        &[Input::Int(5), at, count, Input::List(records)] => ListOp::Splice {
            at: integer(at)?,
            count: integer(count)?,
            records,
        },
        _ => return None,
    })
}

fn event<'a>(
    value: Input<'a>,
    batches: &mut impl Iterator<Item = &'a [ListOp<'a>]>,
) -> Option<Event<'a>> {
    Some(match list(value)? {
        &[Input::Int(commands::SET), id, v] => Event::Set(SlotId(integer(id)?), v),
        &[Input::Int(commands::HANDLE), name, args] => Event::Handler(text(name)?, list(args)?),
        &[Input::Int(commands::TICK), time] => Event::Clock(number(time)?),
        &[Input::Int(3), instance, property, args] => Event::ActivateWith {
            instance: integer(instance)?,
            property: integer(property)?,
            arguments: list(args)?,
        },
        &[Input::Int(commands::SOURCE), id, generation, value] => Event::Source {
            slot: SlotId(integer(id)?),
            generation: integer(generation)?,
            value,
        },
        &[Input::Int(commands::ANSWER), request, branch, Input::Bool(success), value] => Event::Reply {
            request: integer(request)?,
            branch: integer(branch)?,
            answer: if success { Ok(value) } else { Err(value) },
        },
        &[Input::Int(6), instance, from, to] => Event::Move {
            instance: integer(instance)?,
            from: integer(from)?,
            to: integer(to)?,
        },
        &[Input::Int(7), slot, field, generation, _] => Event::ListOps {
            slot: SlotId(integer(slot)?),
            field: match field {
                Input::Null => None,
                name => Some(text(name)?),
            },
            generation: optional_integer(generation)?,
            ops: batches.next()?,
        },
        &[Input::Int(8), slot, generation, name, args] => Event::SourceHandler {
            slot: SlotId(integer(slot)?),
            generation: integer(generation)?,
            name: text(name)?,
            arguments: list(args)?,
        },
        &[Input::Int(10)] => Event::Refresh,
        &[Input::Int(13)] => Event::WallChanged,
        &[Input::Int(11), duration, delay, name, shape] => Event::Animate(Curve::new(
            curve_kind(text(name)?, list(shape)?)?,
            number(duration).filter(|&duration| duration > 0.)?,
            number(delay)?,
        )),
        _ => return None,
    })
}

fn curve_kind(name: &str, shape: &[Input<'_>]) -> Option<CurveKind> {
    let &[a, b, c, d] = shape else {
        return shape.is_empty().then(|| Curve::named(name, 0., 0.).kind);
    };
    let (a, b, c, d) = (number(a)?, number(b)?, number(c)?, number(d)?);
    Some(match name {
        "spring" => CurveKind::Spring { mass: a, stiffness: b, damping: c, spring_duration: d },
        "bezier" => CurveKind::Bezier([a, b, c, d]),
        _ => return None,
    })
}

pub fn with_page_snapshot<T>(
    id: u64,
    work: impl FnOnce(loom_runtime::page::Snapshot<'_, 'static>) -> T,
) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let guard = handle.try_lock().ok()?;
    let live = guard.as_ref()?;
    let _fonts = live.library.lend_fonts();
    Some(work(live.page.snapshot().ok()?))
}

/// The text measurer of a page's host, for a runner of the same document.
#[cfg(feature = "page-tests")]
pub(crate) fn measurer(asker: host::Asker, dimensions: loom_runtime::layout::page::ImageDimensions) -> Box<dyn loom_tools::runner::LayoutHost> {
    Box::new(Measurements { hosted: Some(Hosted::new(asker, false)), dimensions: Some(dimensions), ..Measurements::default() })
}

/// The translations, formats and locale of a page's host, put over the runner's own environment.
#[cfg(feature = "page-tests")]
pub(crate) fn system(asker: host::Asker) -> loom_tools::check::System {
    let library = std::sync::Arc::new(library::Library::hosted(asker, true));
    std::sync::Arc::new(move |environment| library.onto(environment))
}

/// The host callback of an open page, to put the runner's questions to it.
#[cfg(feature = "page-tests")]
pub(crate) fn asker(id: u64) -> Option<host::Asker> {
    let handle = find::<PageHandle>(id)?;
    let guard = handle.try_lock().ok()?;
    Some(guard.as_ref()?.metrics.hosted.as_ref()?.asker)
}

pub fn with_detached_page<T>(
    id: u64,
    work: impl FnOnce(loom_runtime::page::Snapshot<'_, 'static>) -> T,
) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let guard = handle.try_lock().ok()?;
    let live = guard.as_ref()?;
    let snapshot = live.page.snapshot().ok()?;
    if !live.shown.0.is_nan() || live.presented.is_some_and(|revision| revision != snapshot.revision) { return None; }
    let display = loom_runtime::display::Display::picture(&snapshot)?;
    let _fonts = live.library.lend_fonts();
    Some(work(loom_runtime::page::Snapshot { display: &display, ..snapshot }))
}

pub fn with_presented_page<T>(
    id: u64,
    work: impl FnOnce(loom_runtime::page::Snapshot<'_, 'static>) -> T,
) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let live = guard.as_mut()?;
    if live.page.snapshot().ok()?.revision != live.presented? { return None; }
    live.page.ensure_display().ok()?;
    let _fonts = live.library.lend_fonts();
    Some(work(live.page.snapshot().ok()?))
}

pub fn with_painted_page<T>(
    id: u64,
    work: impl FnOnce(loom_runtime::page::Snapshot<'_, 'static>) -> T,
) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let live = guard.as_mut()?;
    live.page.ensure_drawn().ok()?;
    let _fonts = live.library.lend_fonts();
    Some(work(live.page.snapshot().ok()?))
}

fn write_physics_event(out: &mut frame::Writer, name: &str, label: &str, fields: [f64; 4]) -> Option<()> {
    out.string(name)?;
    let named = matches!(name, "drag" | "drop" | "tap3d" | "hover3d");
    let n = match name { "tap" | "drag" => 2, "tap3d" | "hover3d" => 3, "drop" => 4, _ => 0 };
    out.count(n + usize::from(named))?;
    if named {
        out.byte(5)?;
        out.string(label)?;
    }
    for &field in &fields[..n] {
        out.byte(4)?;
        out.floats(&[field])?;
    }
    Some(())
}

fn write_pointer(
    out: &mut frame::Writer,
    page: &mut loom_runtime::page::Page<'_>,
    phase: u32,
    x: f64,
    y: f64,
) -> Option<()> {
    if matches!(phase, 4..=7) {
        let (name, label, fields) = page.physics_pointer(phase, [x, y])?;
        return write_physics_event(out, name, &label, fields);
    }
    let events = page
        .scene_input(phase, loom_runtime::controls::Point { x, y })
        .ok()?;
    for (name, label, fields) in &events {
        write_physics_event(out, name, label, *fields)?;
    }
    (!events.is_empty()).then_some(())
}


pub(crate) fn follow_split(id: u64, split: u64) {
    if let Some(handle) = find::<PageHandle>(id)
        && let Ok(mut guard) = handle.try_lock()
        && let Some(live) = guard.as_mut()
    {
        live.split = split;
    }
}

fn host_clock(live: &mut LivePage, host_time: f64) -> f64 {
    let now = live.surface.now;
    if live.shown.0 != now {
        live.shown = (now, host_time);
    }
    live.shown.1 - now
}

pub fn with_page_surface<T>(id: u64, work: impl FnOnce(&mut Surface) -> T) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    Some(work(&mut guard.as_mut()?.surface))
}

pub fn page_shown(id: u64, host_time: f64) {
    if let Some(handle) = find::<PageHandle>(id)
        && let Ok(mut guard) = handle.try_lock()
        && let Some(live) = guard.as_mut()
    {
        let clock = host_clock(live, host_time);
        live.page.set_host_clock(clock);
        if live.surface.draws_named_effects && live.page.effect_needs_turn(crate::reels::effect_needs_turn) {
            effects::sync(&mut live.page);
        }
    }
}

pub fn wake_for_every_frame(id: u64) {
    if let Some(handle) = find::<PageHandle>(id) && let Ok(mut guard) = handle.try_lock() && let Some(live) = guard.as_mut() {
        live.page.wake_for_every_frame();
    }
}

pub fn page_wait(id: u64, host_time: f64, turns: bool) -> Option<f64> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let live = guard.as_mut()?;
    let clock = host_clock(live, host_time);
    if live.page.effect_needs_turn(crate::reels::effect_needs_turn) {
        return Some(0.);
    }
    let (moving, due) = live.with_pins_wait(live.page.schedule_without(turns), turns);
    let nav = live.screen_stack.as_ref().is_some_and(|nav| nav.turning());
    Some(if moving || nav || crate::split::moves(live.split) { 0. } else { (due + clock - host_time).max(0.) })
}

pub fn settling_edge(id: u64) -> Option<(f64, f64, loom_motion::GlidePlan, f64, bool)> {
    let handle = find::<PageHandle>(id)?;
    let guard = handle.try_lock().ok()?;
    let live = guard.as_ref()?;
    let (offset, limit, plan, now, sole) = live.page.settling_edge()?;
    let (_, due) = live.page.schedule_without(true);
    let (pins_moving, next) = live.with_pins_wait((false, due), true);
    let animating = pins_moving || next < plan.finish()
        || live.screen_stack.as_ref().is_some_and(|nav| nav.turning())
        || crate::split::moves(live.split)
        || live.page.effect_needs_turn(crate::reels::effect_needs_turn);
    Some((offset, limit, plan, now, sole && !animating))
}

#[cfg(test)]
pub(crate) fn vectors(id: u64) -> LoomBridgeAnswer {
    bytes(|| {
        with_page_snapshot(id, |snapshot| {
            let pictures = snapshot.session.document().vectors();
            let mut w = frame::Writer(b"LPV1".to_vec());
            w.count(pictures.len())?;
            for picture in pictures {
                let data = picture.encode();
                w.count(data.len())?;
                w.put(&data)?;
            }
            Some(w.0)
        })
        .flatten()
    })
}

pub(crate) fn observe(id: u64, request: Option<&[u8]>) -> LoomBridgeAnswer {
    if let Some(bytes) = request
        && bytes.len() <= 32
        && (bytes.get(14..23) == Some(b"pageAudio") || bytes.get(11..20) == Some(b"pageAudio"))
        && let Some(kept) = packet(bytes, |input| match *list(input)? {
            [Input::Text("pageAudio"), Input::Bool(changed), Input::Bool(allowed), Input::Bool(visible)] => {
                Some(crate::sounds::watch(id, changed, allowed, visible))
            }
            _ => None,
        })
    {
        return crate::bytes(|| Some(vec![u8::from(kept)]));
    }
    let Some(handle) = find::<PageHandle>(id) else {
        if let Some(scope) = find::<loom_runtime::DocumentScope>(id) {
            return state::scope_observe(&scope, request);
        }
        if let (Some(deck), Some(data)) = (find::<FlightDeck>(id), request) {
            return deck.ask(data, flight_deck::answer);
        }
        return Reason::Stale.refused();
    };
    reply_handle(&handle, |guard, reason| {
        let live = guard.as_mut()?;
        let bytes = request?;
        let (header, attachment) = if let Some(rest) = bytes.strip_prefix(b"LPB1") {
            let length = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
            let body = rest.get(4..)?;
            if length > body.len() { return None; }
            (&body[..length], Some(&body[length..]))
        } else {
            (bytes, None)
        };
        packet(header, |input| {
            let request = list(input)?;
            if let Some(payload) = attachment {
                return match *request {
                    [Input::Text("modelPixels"), w, h, width, height] => {
                        let _fonts = live.library.lend_fonts();
                        let snapshot = live.page.snapshot().ok()?;
                        loom_render::scene_pictures::model_pixels(
                            &snapshot,
                            [number(w)? as f32, number(h)? as f32],
                            [integer::<usize>(width)?, integer::<usize>(height)?],
                            payload,
                        )
                    }
                    _ => None,
                };
            }
            queries::answer(id, live, request, reason)
        })
    })
}

#[derive(Clone, Copy)]
pub(crate) struct SpokenSurface {
    pub(crate) bounds: crate::scroll::ControlRect,
    pub(crate) shown: f64,
    pub(crate) slide: u32,
}

const SPOKEN_ADJUSTS: u8 = 1;
const SPOKEN_HAS_MENU: u8 = 2;
const SPOKEN_FOCUSES: u8 = 4;
const SPOKEN_REVEALS: u8 = 8;
const SPOKEN_UNCLIPPED: u8 = 16;
const SPOKEN_STATES_SELECTION: u8 = 32;
const SPOKEN_SELECTED: u8 = 64;

fn spoken_rights(snapshot: &loom_runtime::page::Snapshot<'_, '_>, at: u32, focused: bool, linked: bool) -> Option<(u8, u8)> {
    use loom_runtime::{access::Allowed, layout::tree::Kind, model::{Trust, Value}};
    let session = snapshot.session;
    let instance = session.instances().get(at as usize)?;
    let allowed = Allowed::for_item(session, at, focused, linked).ok()?;
    let properties = instance.properties.slice(session.properties())?;
    let property = |key| properties.iter().rev().find(|p| p.key == key);
    let kind = Kind::from_code(instance.kind)?;
    let app = session.trust() == Trust::App;
    let focuses = allowed.has(Allowed::FOCUS);
    let press = if focuses { 5 } else if allowed.has(Allowed::PRESS) {
        crate::access::press(false, false, false, app && property(223).is_some_and(|p| p.action.is_some()), linked, false, kind == Kind::Toggle)
    } else { 0 };
    let selected = match property(218).map(|p| p.value) {
        None | Some(Value::Null) => 0,
        Some(value) if session.values().truth(value).ok()? => SPOKEN_STATES_SELECTION | SPOKEN_SELECTED,
        Some(_) => SPOKEN_STATES_SELECTION,
    };
    let unclipped = app && property(222).is_some_and(|p| session.values().truth(p.value).unwrap_or(false));
    let flags = [
        (allowed.has(Allowed::ADJUST), SPOKEN_ADJUSTS),
        (allowed.has(Allowed::MENU), SPOKEN_HAS_MENU),
        (focuses, SPOKEN_FOCUSES),
        (allowed.has(Allowed::REVEAL), SPOKEN_REVEALS),
        (unclipped, SPOKEN_UNCLIPPED),
    ];
    Some((press, flags.iter().filter(|(on, _)| *on).fold(selected, |all, (_, bit)| all | bit)))
}

type SpokenCommand = (u8, String, loom_runtime::page::AccessAction, Option<String>);

type SpokenActs = ((u64, u64, bool), HashMap<u32, (bool, bool, Vec<u8>)>);

fn spoken_acts(snapshot: &loom_runtime::page::Snapshot<'_, '_>, node: &loom_runtime::access::AccessNode) -> Option<Vec<u8>> {
    let mut out = frame::Writer(Vec::new());
    let (press, flags) = spoken_rights(snapshot, node.instance, node.focused, node.link.is_some()).unwrap_or((0, SPOKEN_STATES_SELECTION));
    out.byte(press)?;
    out.byte(flags)?;
    let commands = command_list(snapshot, node.instance, true).unwrap_or_default();
    out.count(commands.len())?;
    for (code, name, ..) in commands {
        out.byte(code)?;
        out.string(&name)?;
    }
    Some(out.0)
}

fn command_list(snapshot: &loom_runtime::page::Snapshot<'_, '_>, instance: u32, controls: bool) -> Option<Vec<SpokenCommand>> {
    use loom_runtime::{access::{self, ControlAction}, page::AccessAction};
    let mut commands = Vec::new();
    let mut controls = controls.then(|| access::control_actions(snapshot.session, snapshot.layout, instance)).transpose().ok()?;
    let mut insert_controls = |commands: &mut Vec<_>| {
        for control in controls.take().unwrap_or_default() {
            commands.push(match control {
                ControlAction::Slider(true) => (5, String::from("Up"), AccessAction::Increment, None),
                ControlAction::Slider(false) => (6, String::from("Down"), AccessAction::Decrement, None),
                ControlAction::Segment { index, title, .. } => (7, title, AccessAction::Segment(index), None),
            });
        }
    };
    for (offered, swipe) in access::identified_actions(snapshot.session, snapshot.layout, instance).ok()? {
        let code = match offered.action {
            AccessAction::MoveBack => 1,
            AccessAction::MoveForward => 2,
            AccessAction::Swipe(_) => 3,
            _ => { insert_controls(&mut commands); 4 }
        };
        commands.push((code, offered.name, offered.action, swipe));
    }
    insert_controls(&mut commands);
    Some(commands)
}

#[cfg(test)]
pub(crate) fn spoken_tree(id:u64,sensitive:bool,surface:SpokenSurface,x:f64,y:f64,focus:u64)->LoomBridgeAnswer {
    recited_tree(id, sensitive, surface, x, y, focus, &[], &[])
}

fn recital(listed: &[u32]) -> Option<Option<(u64, &[u32])>> {
    match listed {
        [] => Some(None),
        [high, low, listed @ ..] => Some(Some((u64::from(*high) << 32 | u64::from(*low), listed))),
        [_] => None,
    }
}

#[cfg(test)]
pub(crate) fn recited_tree(id:u64,sensitive:bool,surface:SpokenSurface,x:f64,y:f64,focus:u64,recited:&[u32],shown:&[u8])->LoomBridgeAnswer {
    bytes(||{
        let handle=find::<PageHandle>(id)?;
        let mut guard=handle.try_lock().ok()?;
        let live=guard.as_mut()?;
        let texts = if shown.is_empty() { ShownTexts::new() } else { packet(shown, shown_texts)? };
        recited_tree_live(live, sensitive, surface, x, y, focus, recited, texts, false)
    })
}

#[test]
fn repainting_unversioned_host_text_measures_the_current_registration() {
    use Input::{Int, Text};
    thread_local! { static HEIGHT: std::cell::Cell<i64> = const { std::cell::Cell::new(16) }; }
    extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::TEXT {
            let reply = stage::packet(b"LPI1", &[Int(70), Int(HEIGHT.get())]);
            assert!(host::answer(request, Some(&reply)));
        }
    }
    for root in ["", r#".background(.accent).cornerRadius(10, curve: "drawn").id("flat")"#] {
        let source = format!(r##"
            state paintColor = "#112233"
            ZStack {{
                Text(spans: [["text": "Span fallback", "host": "chat/paint"]]).frame(width: 300).color(paintColor).id("t")
            }}{root}
        "##);
        HEIGHT.set(16);
        let mut stage = stage::Stage::ready_measured_by(&source, measure);
        stage.on_mac = true;
        stage.size = [300., 300.];
        stage.draw(0., &[]);
        let element = stage.element("t");
        let height = |stage: &stage::Stage| stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.n(element).frame.height);
        assert_eq!(height(&stage), 16.);
        for (color, before, after) in [("#334455", 16, 64), ("#556677", 64, 17), ("#112233", 17, 32)] {
            HEIGHT.set(after);
            stage.set("paintColor", Text(color));
            assert_eq!(height(&stage), before as f64);
            stage.draw(1., &[]);
            assert_eq!(height(&stage), after as f64);
        }
    }
}

#[test]
fn voiceover_measures_the_hosted_service_link_with_its_drawn_lines() {
    use Input::{Bool, Double, Int, List, Null, Text};
    extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
        let reply = match kind {
            host::TEXT => stage::packet(b"LPI1", &[Int(250), Int(32)]),
            host::SHOWN_TEXT => stage::packet(b"LPI1", &[
                Bool(false), Text("Open details today\nThis notice has two lines."),
                List(&[List(&[Int(5), Int(7), Text("details")])]), List(&[]),
            ]),
            host::TEXT_ROWS => stage::packet(b"LPI1", &[
                List(&[Int(0), Int(0), Int(16), List(&stage::numbers((0..=19).map(|i| i * 8)))]),
                List(&[Int(19), Int(16), Int(16), List(&stage::numbers((0..=26).map(|i| i * 8)))]),
            ]),
            _ => return,
        };
        assert!(host::answer(request, Some(&reply)));
    }
    let source = r#"
        meta accessibilityLinkFrames = true
        meta hitTestDepthContainer = "stack"
        state covered = false
        ZStack(alignment: .topLeading) {
            Button { Text("Cover") }.frame(width: 250, height: 40).id("cover").zIndex(1).hidden(!covered)
            Text(spans: [["text": "Open details today", "host": "notice/details"]]).id("body")
        }.id("stack")
    "#;
    let mut stage = stage::Stage::ready_measured_by(source, measure);
    stage.size = [250., 80.];
    stage.on_mac = true;
    stage.draw(0., &[]);
    let body = stage.instance("body");
    let check = |stage: &stage::Stage, height: i64| {
        let hit = |x, y| {
            let tree = query(stage.id, &[
                Text("accessTree"), Bool(false), Int(0), Int(0), Int(250), Int(height), Int(0), Null,
                Double(x), Double(y), Null, List(&[]), List(&[]), Bool(true),
            ]).unwrap();
            u32::from_le_bytes(tree[tree.len() - 4..].try_into().unwrap())
        };
        let top = stage::Reply(&query(stage.id, &[Text("frame"), Text("body")]).unwrap()).numbers::<4>()[1];
        let y = top + 4.;
        assert_eq!(hit(68., y), 1);
        assert_eq!(hit(1., y), 0);
        let revision = stage.page(|live| live.page.snapshot().unwrap().revision);
        let frame = query(stage.id, &[Text("linkFrame"), Int(revision as i64), Int(body.into()), Int(5), Int(12),
            Bool(true), Int(0), Int(0), Int(250), Int(height)]).unwrap();
        let [x, y, w, h] = stage::Reply(&frame).numbers();
        assert_eq!([x, y, w], [40., top, 56.]);
        assert!(h > 0. && h <= height.min(16) as f64);
        if height == 8 { assert_eq!(hit(68., y + h + 1.), 0); }
    };
    check(&stage, 80);
    stage.draw(1., &[("covered", Bool(true))]);
    let tree = query(stage.id, &[Text("accessTree"), Bool(false), Int(0), Int(0), Int(250), Int(80), Int(0), Null,
        Int(68), Int(24), Null, List(&[]), List(&[]), Bool(true)]).unwrap();
    assert_eq!(u32::from_le_bytes(tree[tree.len() - 4..].try_into().unwrap()), 0);
    stage.size[1] = 8.;
    stage.draw(2., &[("covered", Bool(false))]);
    check(&stage, 8);
}

#[test]
fn voiceover_finds_both_lines_of_a_wrapped_link() {
    use Input::{Bool, Double, Int, List, Null, Text};
    extern "C" fn measure<const RTL: bool>(_: u64, kind: u32, request: u64, _: usize) {
        let reply = match kind {
            host::TEXT => stage::packet(b"LPI1", &[Int(50), Int(32)]),
            host::TEXT_ROWS => {
                let xs = stage::numbers(if RTL { [50, 40, 30, 20, 10, 0] } else { [0, 10, 20, 30, 40, 50] });
                stage::packet(b"LPI1", &[
                    List(&[Int(0), Int(0), Int(16), List(&xs)]),
                    List(&[Int(5), Int(16), Int(16), List(&xs)]),
                ])
            }
            _ => return,
        };
        assert!(host::answer(request, Some(&reply)));
    }
    for (text, rtl) in [("A [new car](terms)[!](next)", false), ("א [אבג דהו](terms)[ז](next)", true)] {
        let source = format!(r#"Text("{text}").markdown().id("terms")"#);
        let stage = stage::Stage::ready_measured_by(&source, if rtl { measure::<true> } else { measure::<false> });
        stage.page(|live| live.display_link = true);
        let frame = query(stage.id, &[Text("frame"), Text("terms")]).unwrap();
        let [left, top] = stage::Reply(&frame).numbers();
        let hit = |x: f64, y: f64| {
            let tree = query(stage.id, &[
                Text("accessTree"), Bool(false), Int(0), Int(0), Int(200), Int(200), Int(0), Null,
                Double(left + if rtl { 50. - x } else { x }), Double(top + y), Null, List(&[]), List(&[]), Bool(true),
            ]).unwrap();
            u32::from_le_bytes(tree[tree.len() - 4..].try_into().unwrap())
        };
        assert_eq!(hit(5., 8.), 0, "{text}");
        assert_eq!(hit(25., 8.), 1, "{text}");
        assert_eq!(hit(45., 24.), 2, "{text}");
        assert_eq!(hit(25., 24.), 1, "{text}");
    }
}

fn link_rows(snapshot: &loom_runtime::page::Snapshot<'_, '_>, metrics: &Measurements, shown: &ShownTexts, instance: u32) -> Option<loom_runtime::controls::typing::Rows> {
    let spot = snapshot.layout.text_spot(snapshot.session, instance, loom_runtime::controls::Point::default()).ok()??;
    let text = shown.get(&instance).map_or(spot.text.as_str(), |registered| registered.text.as_str());
    interaction::measured_rows(snapshot, metrics, instance, spot.inner, text, None)
}

fn recited_tree_live(live:&mut LivePage,sensitive:bool,surface:SpokenSurface,x:f64,y:f64,focus:u64,recited:&[u32],shown:ShownTexts,direct:bool)->Option<Vec<u8>> {
        let recited=recital(recited)?;
        live.page.follow_session(live.surface, &mut live.metrics).ok()?;
        live.page.snapshot().ok()?;
        live.page.follow_host_focus((focus != u64::MAX).then_some(loom_runtime::identity::InstanceId(focus)));
        live.hosted_texts = shown;
        let host = Spoken(sensitive, None, recited, Some(&live.hosted_texts), false);
        let mut nodes=live.page.spoken_nodes(&host).ok()?;
        if live.display_link && live.hosted_texts.is_empty() {
            live.hosted_texts = app_texts(live, &nodes)?;
            if !live.hosted_texts.is_empty() {
                nodes = live.page.spoken_nodes(&Spoken(sensitive, None, recited, Some(&live.hosted_texts), false)).ok()?;
            }
        }
        let snapshot=live.page.snapshot().ok()?;
        if !snapshot.layout.follows(snapshot.session) { nodes.clear(); }
        let identities = {
            let instances = live.page.snapshot().ok()?.session.instances();
            nodes.iter().map(|node| Some(instances.get(node.instance as usize)?.identity)).collect::<Option<Vec<_>>>()?
        };
        let viewport: loom_runtime::model::Frame = surface.bounds.into();
        let boxes = nodes.iter().zip(&identities).map(|(node, &identity)| {
            let placed = live.page.spoken_box(node.instance, identity, (surface.slide, surface.shown)).ok()?;
            let visible = placed.and_then(|(full, clip)| match clip {
                Some(clip) => loom_runtime::controls::popover::clipped_anchor(full, clip),
                None => Some(full),
            });
            let shown = visible.and_then(|frame| loom_runtime::controls::popover::clipped_anchor(frame, viewport));
            let placed = placed.map(|(full, clip)| (full, clip.map(|bounds| if direct { visible.unwrap_or_default() } else { bounds })));
            Some((placed, shown))
        }).collect::<Option<Vec<_>>>()?;
        let mut hit = u32::MAX;
        let mut hit_part = 0;
        let mut local = None;
        if x.is_finite() && y.is_finite() {
            let mut inside = Vec::with_capacity(nodes.len());
            let mut candidates = HashMap::new();
            for (i, node) in nodes.iter().enumerate() {
                let offered = node.parent.is_none_or(|parent| inside.get(parent as usize) == Some(&true));
                let found = offered && boxes[i].1.is_some_and(|r| x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height);
                inside.push(found);
                if found {
                    hit = i.try_into().ok()?;
                    candidates.insert(node.instance, hit);
                }
            }
            if candidates.len() > 1 {
                live.page.snapshot().ok()?.layout.visit_paint_order(|_, instance| {
                    if let Some(&row) = candidates.get(&instance) { hit = row; }
                });
            }
            if let Some((Some((frame, _)), _)) = boxes.get(hit as usize) {
                local = Some((x - frame.x, y - frame.y));
            }
        }
        let snapshot=live.page.snapshot().ok()?;
        let instances=snapshot.session.instances();
        let mut out=frame::Writer(Vec::new());
        out.count(nodes.len())?;
        out.u32(hit)?;
        out.u64(snapshot.revision)?;
        let reading=(snapshot.revision,snapshot.session.revision(),sensitive);
        if live.spoken_acts.as_ref().is_some_and(|kept|kept.0!=reading) { live.spoken_acts=None; }
        let acts=&mut live.spoken_acts.get_or_insert_with(||(reading,HashMap::new())).1;
        for (row, node) in nodes.iter().enumerate() {
            use loom_runtime::access::Role;
            let index=node.instance as usize;
            let instance=instances.get(index)?;
            out.u32(instance.node.0)?;
            out.put(&instance.identity.0.to_le_bytes())?;
            out.u32(node.instance)?;
            out.u32(node.parent.unwrap_or(u32::MAX))?;
            let is_code = live.code.is_some() && instance.kind == loom_runtime::layout::tree::Kind::KeyEntry as u8;
            let role=match node.role {
                Role::Toggle => Role::CheckBox,
                Role::TextField if is_code => Role::TextArea,
                role => role,
            };
            out.byte(role as u8)?;
            out.byte(u8::from(node.enabled))?;
            let digits = direct && node.role == Role::Group && instance.kind == loom_runtime::layout::tree::Kind::CodeField as u8;
            out.byte(u8::from(node.focused))?;
            let lists_tabs = instance.kind == loom_runtime::layout::tree::Kind::Segments as u8;
            let is_link = node.link.is_some() || match live.hosted_texts.get(&node.instance) {
                Some(ShownText { acts: true, text, links, .. }) => loom_runtime::access::is_shown_link(snapshot.session, node.instance, text, links).ok()?,
                _ => false,
            };
            let (placed, shown) = boxes[row];
            let clip = placed.and_then(|(_, clip)| clip);
            let is_secret = loom_runtime::access::is_secret(snapshot.session, node.instance).unwrap_or(true);
            let joins = direct && lists_tabs && node.parent.and_then(|p| nodes.get(p as usize)).is_some_and(|p| p.role == Role::TabGroup);
            out.byte(u8::from(is_link) | u8::from(lists_tabs || digits) << 1 | u8::from(shown.is_some()) << 2 | u8::from(placed.is_some()) << 3 | u8::from(clip.is_some()) << 4 | u8::from(is_secret) << 5 | u8::from(instance.kind == loom_runtime::layout::tree::Kind::SearchField as u8) << 6 | u8::from(joins) << 7)?;
            if let Some((frame, _)) = placed {
                out.floats(&[frame.x, frame.y, frame.width, frame.height])?;
                if let Some(clip) = clip {
                    out.floats(&[clip.x, clip.y, clip.width, clip.height])?;
                }
            }
            out.string(&node.help)?;
            if let Some(on)=node.on {
                out.string(&spoken_label(node))?;
                out.byte(if on {4}else{3})?;
            }else{
                out.string(&node.label)?;
                if let Some(value)=&node.value{
                    out.byte(1)?;
                    out.string(value)?;
                }else if let Some(number)=node.number{
                    out.byte(2)?;
                    out.floats(&[number])?;
                }else if role==Role::StaticText {
                    out.byte(1)?;
                    out.string(&node.label)?;
                }else{
                    out.byte(0)?;
                }
            }
            let linked=node.link.is_some();
            match acts.get(&node.instance) {
                Some((focused,link,kept)) if (*focused,*link)==(node.focused,linked) => out.put(kept)?,
                _ => {
                    let made=spoken_acts(&snapshot,node)?;
                    out.put(&made)?;
                    acts.insert(node.instance,(node.focused,linked,made));
                }
            }
            if digits {
                let cells = loom_runtime::access::code_cells(snapshot.session, snapshot.layout, node).ok()?;
                out.count(cells.items.len())?;
                for (i, cell) in cells.items.iter().enumerate() {
                    let mut f = cell.frame;
                    if hit as usize == row && local.is_some_and(|(x, y)| x >= f.x && y >= f.y && x < f.x + f.width && y < f.y + f.height) {
                        hit_part = u32::try_from(i + 1).ok()?;
                    }
                    if let Some((base, _)) = placed {
                        f.x += base.x;
                        f.y += base.y;
                    }
                    out.string(&cell.label)?;
                    out.byte(16 | u8::from(cell.is_focused) << 5 | u8::from(cells.allowed.has(loom_runtime::access::Allowed::FOCUS)) << 6)?;
                    out.floats(&[f.x, f.y, f.width, f.height])?;
                }
            } else if lists_tabs {
                let tabs = loom_runtime::access::segments(snapshot.session, snapshot.layout, snapshot.display.drawing(), node).ok()?;
                out.count(tabs.items.len())?;
                let picked = local.filter(|_| hit as usize == row).and_then(|(x, y)| tabs.items.iter().position(|tab| {
                    tab.frame.is_some_and(|r| x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height)
                }));
                use loom_runtime::access::Allowed;
                if let Some(index) = picked { hit_part = u32::try_from(index + 1).ok()?; }
                for (i, tab) in tabs.items.iter().enumerate() {
                    out.string(&tab.title)?;
                    out.byte(u8::from(picked == Some(i))
                        | u8::from(tab.is_selected) << 1
                        | u8::from(tabs.allowed.has(Allowed::PRESS)) << 2
                        | u8::from(tabs.allowed.has(Allowed::MENU) && (!direct || tabs.allowed.has(Allowed::PRESS))) << 3)?;
                    let mut f = tab.frame.unwrap_or_default();
                    if direct && let Some((base, _)) = placed {
                        if f.width > 0. && f.height > 0. {
                            f.x += base.x;
                            f.y += base.y;
                        } else {
                            f = base;
                        }
                    }
                    out.floats(&[f.x, f.y, f.width, f.height])?;
                }
            } else if instance.kind == loom_runtime::layout::tree::Kind::Text as u8 && node.link.is_none()
                && matches!(role, Role::Group | Role::StaticText | Role::Button)
            {
                let links = match live.hosted_texts.get(&node.instance) {
                    Some(ShownText { text, links, .. }) => loom_runtime::access::shown_rows(snapshot.session, node.instance, text, links).ok()?,
                    None => loom_runtime::access::text_links(snapshot.session, snapshot.layout, node).ok()?
                        .into_iter().map(|link| (link.text, link.target, link.range)).collect::<Vec<_>>(),
                };
                out.count(links.len())?;
                if direct && live.display_link && !links.is_empty() && hit as usize == row
                    && let Some((x, y)) = local
                    && let Some(rows) = link_rows(&snapshot, &live.metrics, &live.hosted_texts, node.instance)
                    && (rows.area.x..rows.area.x + rows.area.width).contains(&x)
                    && (rows.area.y..rows.area.y + rows.area.height).contains(&y)
                    && let Some(line) = rows.rows.iter().find(|line| (line.y..line.y + line.height).contains(&y))
                    && let Some(index) = links.iter().position(|(_, _, range)| {
                        let units = range.start.max(line.units.start)..range.end.min(line.units.end);
                        !units.is_empty() && line.places.span(units.clone()).is_some_and(|span| span.contains(&x))
                            && line.places.covers(units, x)
                    })
                {
                    hit_part = u32::try_from(index + 1).ok()?;
                }
                for (title, target, range) in links {
                    out.string(&title)?;
                    out.string(&target)?;
                    out.count(range.start)?;
                    out.count(range.len())?;
                }
            } else {
                out.count(0)?;
            }
        }
        if direct { out.u32(hit_part)?; }
        Some(out.0)
}

pub(crate) fn accessibility(id: u64) -> LoomBridgeAnswer {
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        live.page.ensure_display().ok()?;
        frame::accessibility(live.page.snapshot().ok()?)
    })
}

#[derive(Clone)]
struct ShownText {
    acts: bool,
    text: String,
    links: Vec<(std::ops::Range<usize>, String)>,
    covered: Vec<std::ops::Range<usize>>,
}

type ShownTexts = HashMap<u32, ShownText>;

struct Spoken<'a>(bool, Option<&'a host::Asker>, Option<(u64, &'a [u32])>, Option<&'a ShownTexts>, bool);

fn app_texts(live: &mut LivePage, nodes: &[loom_runtime::access::AccessNode]) -> Option<ShownTexts> {
    let mut texts = ShownTexts::new();
    for node in nodes {
        let session = live.page.snapshot().ok()?.session;
        let Some(item) = session.instances().get(node.instance as usize) else { continue };
        let Some(props) = item.properties.slice(session.properties()) else { continue };
        if item.kind != loom_runtime::layout::tree::Kind::Text as u8
            || loom_runtime::layout::host_text::host_text_ref(props, session.values()).is_none() { continue }
        let (identity, mut request) = (item.identity, Vec::new());
        if host::append_text_measure(session, node.instance, &mut request).is_none() { continue }
        let Some(host) = live.metrics.hosted.as_ref() else { break };
        let Some(mut shown) = host.asker.ask_with(host::SHOWN_TEXT, &mut request, |reply| packet(reply, |value| shown_text(list(value)?))) else { continue };
        shown.acts = shown.acts && live.page.text_action_handler(identity).ok()?.is_some();
        if !shown.acts && shown.links.is_empty() { continue }
        texts.insert(node.instance, shown);
    }
    Some(texts)
}

fn shown_texts(value: Input<'_>) -> Option<ShownTexts> {
    list(value)?.iter().map(|&item| {
        let [instance, shown @ ..] = list(item)? else { return None };
        Some((integer(*instance)?, shown_text(shown)?))
    }).collect()
}

fn shown_text(item: &[Input<'_>]) -> Option<ShownText> {
    let &[Input::Bool(acts), shown, links, ref covered @ ..] = item else { return None };
    let covered = covered.first().map_or(Some(Vec::new()), |&covered| {
        list(covered)?.iter().map(|&range| {
            let &[start, length] = list(range)? else { return None };
            let start: usize = integer(start)?;
            Some(start..start.checked_add(integer(length)?)?)
        }).collect()
    })?;
    let links = list(links)?.iter().map(|&link| {
        let &[start, length, target] = list(link)? else { return None };
        let start: usize = integer(start)?;
        Some((start..start.checked_add(integer(length)?)?, text(target)?.to_owned()))
    }).collect::<Option<_>>()?;
    Some(ShownText { acts, text: text(shown)?.to_owned(), links, covered })
}

fn spoken_label(node: &loom_runtime::access::AccessNode) -> String {
    let mut label = node.label.clone();
    if node.on.is_some() && let Some(value) = node.value.as_ref().filter(|v| !v.is_empty()) {
        if !label.is_empty() {
            label.push_str(", ");
        }
        label.push_str(value);
    }
    label
}

impl AccessHost for Spoken<'_> {
    fn inherited_label(&self, row: &loom_runtime::access::AccessNode) -> String {
        spoken_label(row)
    }

    fn hosted_actions(&self, session: &Session<'_>, instance: u32, inner: loom_runtime::model::Frame) -> Vec<(String, loom_runtime::controls::text_actions::TextActionHit)> {
        use loom_runtime::controls::text_actions::TextActionHit;
        let Some(asker) = self.1 else { return Vec::new() };
        let mut request = Vec::new();
        for number in [inner.x, inner.y, inner.width, inner.height] {
            request.extend_from_slice(&number.to_le_bytes());
        }
        if host::append_text_measure(session, instance, &mut request).is_none() { return Vec::new(); }
        asker.ask_with(host::HOSTED_ACTIONS, &mut request, |reply| packet(reply, |value| {
            let target = session.instances().get(instance as usize)?.identity;
            let mut actions = Vec::new();
            for (index, &item) in list(value)?.iter().enumerate() {
                if matches!(item, Input::Null) { continue }
                let &[Input::Text(label), Input::Text(id), data, x, y, width, height] = list(item)? else { return None };
                if label.is_empty() { continue }
                let frame = loom_runtime::model::Frame { x: number(x)?, y: number(y)?, width: number(width)?, height: number(height)? };
                if ![frame.x,frame.y,frame.width,frame.height].iter().all(|n| n.is_finite()) || frame.width < 0. || frame.height < 0. { return None }
                actions.push((label.to_owned(), TextActionHit::new(target, index, id).with_payload(text_hit::payload(data)?).with_frame(frame)));
            }
            Some(actions)
        })).unwrap_or_default()
    }

    fn hosted_links(&self, session: &Session<'_>, instance: u32, inner: loom_runtime::model::Frame) -> Vec<(String, String, loom_runtime::model::Frame)> {
        let Some(asker) = self.1 else { return Vec::new() };
        let mut request = Vec::new();
        for number in [inner.x, inner.y, inner.width, inner.height] {
            request.extend_from_slice(&number.to_le_bytes());
        }
        if host::append_text_measure(session, instance, &mut request).is_none() {
            return Vec::new();
        }
        asker.ask_with(host::HOSTED_LINKS, &mut request, |reply| packet(reply, |value| {
            list(value)?.iter().map(|&item| {
                let &[label, target, x, y, width, height] = list(item)? else { return None };
                let (x, y, width, height) = (number(x)?, number(y)?, number(width)?, number(height)?);
                if ![x, y, width, height].into_iter().all(f64::is_finite) || width < 0. || height < 0. { return None; }
                Some((text(label)?.to_owned(), text(target)?.to_owned(), loom_runtime::model::Frame { x, y, width, height }))
            }).collect()
        })).unwrap_or_default()
    }

    fn marks_media(&self) -> bool {
        true
    }

    fn offers_text_actions(&self, instance: u32) -> bool {
        self.3.and_then(|shown| shown.get(&instance)).is_some_and(|text| text.acts)
    }

    fn shown_text(&self, instance: u32) -> Option<(&str, &[(std::ops::Range<usize>, String)])> {
        self.3.and_then(|shown| shown.get(&instance)).map(|shown| (shown.text.as_str(), shown.links.as_slice()))
    }

    fn reads_sensitive(&self) -> bool {
        self.0
    }

    fn secret_text(&self, instance: u32, name: &str, format: &str) -> Option<String> {
        let Some((nonce, listed)) = self.2 else {
            return self.1.filter(|_| self.4)?.private_label(name, format)?.1;
        };
        listed.contains(&instance).then(|| format!("\u{e000}{nonce}.{instance}\u{e001}"))
    }

    fn defers_headings(&self) -> bool {
        self.2.is_some()
    }
}

#[cfg(test)]
pub(crate) fn told(id: u64, reads_sensitive: bool, area: loom_runtime::model::Frame) -> LoomBridgeAnswer {
    read_access(id, reads_sensitive, area, false, &[])
}

#[cfg(test)]
pub(crate) fn accessibility_in(id: u64, reads_sensitive: bool, area: loom_runtime::model::Frame, recited: &[u32]) -> LoomBridgeAnswer {
    read_access(id, reads_sensitive, area, true, recited)
}

fn accessibility_in_live(live: &mut LivePage, reads_sensitive: bool, area: loom_runtime::model::Frame, recited: &[u32]) -> Option<Vec<u8>> {
    read_nodes(live, reads_sensitive, area, Some(recited), |rows, nodes, snapshot, runs| frame::told(rows, nodes, snapshot, true, runs))
}

#[cfg(test)]
fn read_access(id: u64, reads_sensitive: bool, area: loom_runtime::model::Frame, scoped: bool, recited: &[u32]) -> LoomBridgeAnswer {
    reply(id, |guard, _| {
        let live = guard.as_mut()?;
        read_nodes(live, reads_sensitive, area, Some(recited), |rows, nodes, snapshot, runs| frame::told(rows, nodes, snapshot, scoped, runs))
    })
}

fn read_nodes<T>(
    live: &mut LivePage,
    reads_sensitive: bool,
    area: loom_runtime::model::Frame,
    recited: Option<&[u32]>,
    write: impl FnOnce(&[loom_runtime::access::Told], &[loom_runtime::access::AccessNode], loom_runtime::page::Snapshot<'_, '_>, &mut Vec<(u32, loom_text_tools::FieldTextRuns)>) -> Option<T>,
) -> Option<T> {
    let page = &mut live.page;
    page.ensure_display().ok()?;
    let asker = live.metrics.hosted.as_ref().map(|host| host.asker);
    let asks_host = recited.is_none();
    let recited = recital(recited.unwrap_or_default())?;
    live.recited = recited.map_or_else(Vec::new, |(_, listed)| listed.to_vec());
    let (nodes, rows) = page.told_nodes(&Spoken(reads_sensitive, asker.as_ref(), recited, None, asks_host), area, &mut live.metrics, None).ok()??;
    let snapshot = page.snapshot().ok()?;
    let reading = (snapshot.revision, snapshot.session.revision(), reads_sensitive);
    live.told_runs.clear();
    let written = write(&rows, &nodes, snapshot, &mut live.told_runs)?;
    live.told = Some(reading);
    Some(written)
}

#[cfg(test)]
pub(crate) fn follow_told(id: u64, identity: u64, part: Option<u32>, name: Option<u32>) -> Option<bool> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    let live = guard.as_mut()?;
    live.page.follow_told(identity, part, name, &mut live.metrics).ok()
}

#[cfg(test)]
pub(crate) fn speech(id: u64, frame: u32, time: f64, is_covered: bool) -> LoomBridgeAnswer {
    bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        frame::speech(&guard.as_mut()?.page.speech(frame, time, is_covered).ok()?)
    })
}

#[cfg(test)]
pub(crate) fn announce(id: u64, text: &str) -> Option<()> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    guard.as_mut()?.page.announce(text);
    Some(())
}

#[cfg(test)]
pub(crate) fn frame(id: u64) -> LoomBridgeAnswer {
    reply(id, |guard, reason| {
        *reason = Reason::Unavailable;
        let live = guard.as_mut()?;
        live.page.ensure_display().ok()?;
        frame::encode(live.page.snapshot().ok()?)
    })
}

#[cfg(test)]
pub(crate) fn refresh_environment(id: u64, config: Option<&[u8]>) -> LoomBridgeAnswer {
    reply(id, |guard, reason| {
        let (surface, pause, mut metrics, library, env) = packet(config?, |root| {
            let [settings, metrics, replies @ ..] = list(root)? else {
                return None;
            };
            let (library, env) = environment(replies, false)?;
            Some((
                surface(*settings)?,
                loop_pause(*settings)?,
                Measurements::new(*metrics)?,
                library,
                env,
            ))
        })?;
        let live = guard.as_mut()?;
        *reason = Reason::Unavailable;
        live.page.set_loop_pause(pause);
        let result = live.page.refresh_environment(env, surface, &mut metrics);
        if result.is_err() || metrics.missing {
            *guard = None;
            return None;
        }
        live.surface = surface;
        live.metrics = metrics;
        live.library = library;
        live.page.ensure_display().ok()?;
        let snap = live.page.snapshot().ok()?;
        selection::check(&mut live.selection, &snap, &live.metrics);
        frame::encode(snap)
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Output {
    #[cfg_attr(not(test), allow(dead_code))]
    Display,
    #[cfg_attr(not(test), allow(dead_code))]
    Host,
    Advance,
}

pub(crate) fn advance_display(id: u64, now: f64) -> Option<bool> {
    let page = find::<PageHandle>(id)?;
    let mut guard = page.try_lock().ok()?;
    let live = guard.as_mut()?;
    live.page.frame_tick();
    let snap = live.page.snapshot().ok()?;
    if !live.display_link || !snap.layout.follows(snap.session) { return None }
    if live.media.playback.held() || crate::split::moves(live.split) || live.page.holds_effects() || snap.layout.asks_for_more() || live.page.owes_document_events(now) { return Some(false) }
    tick(live, now, Output::Advance)?;
    if matches!(live.awaited_scroll, Some(AwaitedScroll::Jump(_))) { live.collect_landings(); }
    audio::follow(live);
    let owes = !live.page.session().effects().is_empty();
    live.page.hold_effects(owes);
    Some(!owes)
}

fn tick(live: &mut LivePage, now: f64, output: Output) -> Option<Option<Vec<u8>>> {
    let surface = Surface { now, ..live.surface };
    live.page.keep_measured_changes(true);
    let result = perform(live, surface, &[], &[], output);
    live.page.keep_measured_changes(false);
    result
}

pub(crate) fn step(id: u64, commands: Option<&[u8]>, output: Output) -> LoomBridgeAnswer {
    if let Some(data) = commands.and_then(|v| v.strip_prefix(b"LPS1"))
        && matches!(output, Output::Advance)
    {
        return state::request(id, data);
    }
    answer(id, |guard, _| {
        let data = commands?;
        let live = guard.as_mut()?;
        let result = if data.is_empty() && matches!(output, Output::Host) {
            frame::host(live.page.snapshot().ok()?).map(Some)
        } else if let Some(time) = data.strip_prefix(b"LPI0") {
            let now = f64::from_le_bytes(time.try_into().ok()?);
            if !now.is_finite() { return None }
            tick(live, now, output)
        } else {
            let result = packet(data, |root| {
                let fields = list(root)?;
                if let &[time, Input::List(signs)] = fields {
                    let now = number(time)?;
                    if !matches!(output, Output::Advance) || !now.is_finite() { return None; }
                    interaction::point_out(live, signs)?;
                    return Some(tick(live, now, output));
                }
                let [settings, metrics, events, scrolls, extra @ ..] = fields else {
                    return None;
                };
                let replies = library::Replies::read(extra)?;
                let edges = insets(*settings)?;
                let rows = host_rows(*settings)?;
                let pause = loop_pause(*settings)?;
                let names = host_texts(*settings)?;
                let surface = surface(*settings)?;
                let metrics = Measurements::new(*metrics)?;
                let inputs = list(*events)?;
                let mut batches = Vec::new();
                for &value in inputs {
                    if let &[Input::Int(7), _, _, _, ops] = list(value)? {
                        batches.push(
                            list(ops)?
                                .iter()
                                .copied()
                                .map(list_operation)
                                .collect::<Option<Vec<_>>>()?,
                        );
                    }
                }
                let mut batches = batches.iter().map(Vec::as_slice);
                let mut events = inputs
                    .iter()
                    .copied()
                    .filter(|&value| !effects::hears(&live.page, value))
                    .map(|value| event(value, &mut batches))
                    .collect::<Option<Vec<_>>>()?;
                let scrolls = list(*scrolls)?
                    .iter()
                    .map(|&entry| {
                        let &[instance, distance] = list(entry)? else {
                            return None;
                        };
                        Some(Scroll {
                            instance: integer(instance)?,
                            distance: number(distance)?,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                let reset = surface.resources != live.surface.resources;
                let total = live.metrics.size_with(&metrics, reset)?;
                if live.library.replace(replies)? {
                    events.push(Event::Refresh);
                }
                live.page.set_host_insets(edges).ok()?;
                live.page.set_host_rows(rows);
                if let Some(names) = names {
                    live.register_host_texts(&names);
                }
                live.page.set_looks_ahead(looks_ahead(*settings));
                live.page.set_loop_pause(pause);
                live.metrics.install(metrics, reset, total);
                Some(perform(live, surface, &events, &scrolls, output))
            })?;
            result
        };
        match result {
            Some(None) => Some(LoomBridgeAnswer::empty(super::DONE)),
            Some(Some(data)) => Some(bytes(|| Some(data))),
            None => {
                *guard = None;
                None
            }
        }
    })
}

fn perform(
    live: &mut LivePage,
    surface: Surface,
    events: &[Event<'_>],
    scrolls: &[Scroll],
    output: Output,
) -> Option<Option<Vec<u8>>> {
    let Some(mut nav) = live.screen_stack.take() else {
        return perform_frame(live, surface, events, scrolls, output);
    };
    let result = screen_stack::render(&mut nav, live, surface, events, scrolls, output);
    live.screen_stack = Some(nav);
    result
}

fn perform_frame(
    live: &mut LivePage,
    surface: Surface,
    events: &[Event<'_>],
    scrolls: &[Scroll],
    output: Output,
) -> Option<Option<Vec<u8>>> {
    let before = live.page.snapshot().ok()?.revision;
    let asker = live.metrics.hosted.as_mut().map(|hosted| {
        hosted.prepare(&mut live.page, &surface);
        hosted.asker
    });
    live.page.set_scene_only(!matches!(output, Output::Display));
    live.page.set_exits(match output {
        Output::Display => Exits::Drawn,
        Output::Advance if surface.renders_frames => Exits::Drawn,
        Output::Advance => Exits::Hosted,
        Output::Host => Exits::Skipped,
    });
    if let Some(point) = live.page.typing().and_then(|typing| typing.drag.take_scroll(surface.now)) {
        interaction::select_to(live, point, surface);
    }
    live.page
        .step(events, scrolls, surface, &mut live.metrics)
        .map_err(|error| {
            if let Some(asker) = asker {
                asker.refuse(format!("{error:?}"));
            }
        })
        .ok()?;
    effects::sync(&mut live.page);
    let snap = live.page.snapshot().ok()?;
    if live.metrics.missing {
        if let Some(asker) = asker {
            asker.refuse("a text or a picture was not measured".into());
        }
        return None;
    }
    live.surface = surface;
    if before == snap.revision && snap.session.effects().is_empty() {
        return Some(None);
    }
    selection::check(&mut live.selection, &snap, &live.metrics);
    match output {
        Output::Advance => Some(None),
        Output::Host => frame::host(snap).map(Some),
        Output::Display => {
            live.page.ensure_display().ok()?;
            frame::encode(live.page.snapshot().ok()?).map(Some)
        }
    }
}

pub(crate) fn fill(arguments: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let count = usize::try_from(arguments).ok()?;
        if count > loom_runtime::values::COLLECTION_LIMIT || input.len() > loom_runtime::values::STATE_BYTES { return None; }
        let mut strings = input.split(|byte| *byte == u8::MAX);
        let format = str::from_utf8(strings.next()?).ok()?;
        let values = strings.take(count + 1)
            .map(|value| str::from_utf8(value).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>().ok()?;
        if values.len() != count { return None; }
        loom_runtime::format::fill(format, &values).map(String::into_bytes)
    })
}

#[test]
fn page_fill_keeps_empty_fields_and_embedded_nuls() {
    let answer = fill(2, b"%2$@/{0}\xff\xffa\0b");
    assert_eq!(find::<Vec<u8>>(answer.id).unwrap().as_slice(), b"a\0b/");
    assert!(crate::free(answer.id));
    assert_eq!(fill(1, b"%d"), crate::REFUSED_ANSWER);
    assert_eq!(fill(1, b"%d\xff\x80"), crate::REFUSED_ANSWER);
    assert_eq!(fill(0, &vec![b'x'; loom_runtime::values::STRING_BYTES + 1]), crate::REFUSED_ANSWER);
}

const LAYOUT_PLANS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/layout_plans.rs"));

pub(crate) fn compile_plan(name_length: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        if name_length != input.len() as u64 {
            return None;
        }
        let (_, document) = LAYOUT_PLANS
            .iter()
            .find(|(name, _)| name.as_bytes() == input)?;
        Some(document.to_vec())
    })
}

#[test]
fn compile_plan_returns_a_page_document() {
    let id = motion_tests::test_page("state plan = nil\non change() { plan = true }\nSpacer()");
    assert!(crate::free(id));
    assert_eq!(compile_plan(5, b"test"), crate::REFUSED_ANSWER);
    assert_eq!(compile_plan(4, b"teststate ="), crate::REFUSED_ANSWER);
    assert_eq!(compile_plan(4, b"test"), crate::REFUSED_ANSWER);
    assert_eq!(compile_plan(6, b"notice"), crate::REFUSED_ANSWER);
}

#[test]
fn bundled_layout_plans_open_as_pages() {
    assert_eq!(LAYOUT_PLANS.len(), 13);
    for &(name, expected) in LAYOUT_PLANS {
        let length = name.len() as u64;
        let refused = compile_plan(length - 1, name.as_bytes());
        assert_eq!(refused, crate::REFUSED_ANSWER);
        let answer = compile_plan(length, name.as_bytes());
        let bytes = find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        assert_eq!(bytes.as_slice(), expected, "{name}");
        let config = motion_tests::packet(None, None);
        if name.ends_with("Layout") {
            let opened = open(Some(&bytes), 2, Some(&config));
            assert_eq!(opened.state, crate::DONE, "{name}");
            assert!(crate::free(opened.id));
        } else {
            let asked = requirements(Some(&bytes), 2, Some(&config));
            assert!(find::<Vec<u8>>(asked.id).unwrap().starts_with(b"LPM1"), "{name}");
            assert!(crate::free(asked.id));
        }
    }
}

#[cfg(test)]
pub(crate) mod motion_tests {
    use super::*;

    pub(crate) fn use_app_fields(id: u64, wanted: bool, right_to_left: bool) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let mut surface = live.surface;
        (surface.fields.text_field_inset, surface.fields.aligns_by_writing_direction, surface.right_to_left) = (-2., wanted, right_to_left);
        perform(live, surface, &[], &[], Output::Advance).unwrap();
    }

    pub(crate) fn test_document(source: &str) -> Vec<u8> {
        compiled(source).encoded().unwrap()
    }

    pub(crate) fn compiled(source: &str) -> loom_compiler::Document {
        use loom_compiler::{Options, libraries::Libraries};
        loom_compiler::compile(
            source,
            &Options {
                trust: loom_compiler::Trust::App,
                prelude: None,
                libraries: &Libraries::standard(),
                resolver: None,
                source_id: None,
                lints: false,
                pixels: false,
            },
        ).unwrap().document
    }

    pub(crate) use super::media_slots::exit_of;

    pub(crate) fn test_page(source: &str) -> u64 {
        let bytes = test_document(source);
        let answer = super::open(Some(&bytes), 2, Some(&packet(None, None)));
        assert_eq!(answer.state, crate::DONE);
        answer.id
    }

    pub(crate) fn turn(page: u64, first: bool) {
        let pages = find::<PageHandle>(page).unwrap();
        let mut guard = pages.lock().unwrap();
        let live = guard.as_mut().unwrap();
        perform(live, live.surface, &[Event::Set(SlotId(0), Input::Bool(first))], &[], Output::Advance).unwrap();
    }

    #[test]
    fn only_a_current_host_placement_can_be_pictured_after_protected_content_leaves() {
        let id = test_page(r##"state locked = true
            ZStack {
                Rect().fill("#00ff00").frame(width: 20, height: 20)
                if locked { Rect().fill("#ff0000").frame(width: 20, height: 20).preventsCapture().transition("|fade") }
            }"##);
        let place = || {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            let revision = live.page.revision().unwrap();
            live.present(revision, true).unwrap();
        };
        let picture = || with_detached_page(id, |s| {
            let drawing = s.display.drawing().unwrap();
            (drawing.guarded, drawing.exits.is_leaving())
        });
        place();
        assert_eq!(picture(), Some((true, false)));
        change(id, 1., false);
        assert!(picture().is_none());
        place();
        assert_eq!(picture(), Some((false, false)));
        page_shown(id, 1.);
        assert!(picture().is_none());
        assert!(crate::free(id));
    }

    pub(crate) fn touch(id: u64, time: f64, down: bool) {
        use loom_runtime::controls::{Point, actions::Tap, batch::{Input, TimedInput}};
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.surface.now = time;
        let point = Point { x: 210., y: 680. };
        let event = if down { Input::Press { point } } else { Input::Release { point, window_local: None, cancelled: false } };
        live.page.step_inputs(&[], &[TimedInput { time, event }], live.surface, &mut live.metrics, |_, _, _| Tap::default()).unwrap();
        perform(live, live.surface, &[], &[], Output::Advance).unwrap();
    }

    #[test]
    fn lifted_tabs_close_their_scale_before_the_next_tabs_opacity() {
        use loom_runtime::controls::{Point, actions::Tap, batch::{Input, TimedInput}};
        use loom_runtime::display::{Effect, Scene, Step};
        let bytes = test_document(r##"meta tabGroup = "tabs"
            meta tabGroupState = "group"
            state group = ["selected": 0, "reorder": false, "hidden": false]
            ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(4) key i {
                        ZStack { Rect().fill("#ff0000").frame(width: 20, height: 20) }.background("#00c000").frame(width: 74, height: 40).margin(leading: 4 + 74 * i, top: 4)
                            .id("tabs.item." + str(i)).opacity(i == 1 ? 0.5 : 1)
                    }
                }.id("tabs.items").frame(width: 304, height: 48)
            }.id("tabs").frame(width: 304, height: 48) }.fillWidth().fillHeight()"##);
        let id = hosted(host::tests::hosted_document(&bytes, 1));
        {
            let handle = find::<PageHandle>(id).unwrap();
            let mut guard = handle.lock().unwrap();
            let live = guard.as_mut().unwrap();
            live.surface.now = 0.1;
            let event = Input::Press { point: Point { x: 115., y: 24. } };
            let input = TimedInput { time: live.surface.now, event };
            live.page.step_inputs(&[], &[input], live.surface, &mut live.metrics, |_, _, _| Tap::default()).unwrap();
            perform(live, live.surface, &[], &[], Output::Advance).unwrap();
        }
        let time = [b"LPI0".as_slice(), &1.5f64.to_le_bytes()].concat();
        assert_eq!(step(id, Some(&time), Output::Advance).state, crate::DONE);
        with_display(id, |s, _| {
            let mut own = Scene::default();
            let scene = s.layout.native_display_scene(s.display, &mut own).unwrap();
            let mut scales = 0;
            let mut ends = Vec::new();
            for (at, command) in scene.commands.iter().enumerate() {
                while ends.last().is_some_and(|&end| end <= at) {
                    ends.pop();
                }
                if let Step::Group { effect, end } = command.step {
                    assert!(ends.last().is_none_or(|&parent| end as usize <= parent), "crossing group at {at}");
                    ends.push(end as usize);
                    if matches!(effect, Effect::Transform(t) if t.a > 1.) {
                        scales += 1;
                    }
                }
            }
            assert_eq!(scales, 4);
        }).unwrap();
        crate::free(id);
    }

    pub(crate) fn hover(id: u64, x: f64, y: f64) {
        use loom_runtime::controls::{Point, actions::Tap, batch::{Input, TimedInput}};
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let event = Input::Hover { point: Point { x, y }, leave_local: None, content_changed: false };
        let input = TimedInput { time: live.surface.now, event };
        live.page.step_inputs(&[], &[input], live.surface, &mut live.metrics, |_, _, _| Tap::default()).unwrap();
    }

    pub(crate) fn render(page: u64, width: i64, height: i64) {
        let mut w = b"LPS1LPI1".to_vec();
        w.extend([6, 3, 0, 0, 0, 5, 6, 0, 0, 0]);
        w.extend_from_slice(b"render");
        w.extend([6, 8, 0, 0, 0]);
        for n in [width, height, 0, 1, 2, 16 | 16777216 | (1 << 25), 0, 1] {
            w.push(3);
            w.extend_from_slice(&n.to_le_bytes());
        }
        w.extend([6, 0, 0, 0, 0]);
        let reply = step(page, Some(&w), Output::Advance);
        assert_eq!(reply.state, crate::DONE);
        if reply.id != 0 { assert!(crate::free(reply.id)); }
    }

    pub(crate) fn schedule(id: u64) -> (bool, f64) {
        find::<PageHandle>(id).unwrap().lock().unwrap().as_ref().unwrap().page.motion_schedule()
    }

    pub(crate) fn change(id: u64, time: f64, value: bool) {
        change_slot(id, time, Input::Bool(value));
    }

    pub(crate) fn resources_changed(id: u64) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let mut surface = live.surface;
        surface.resources += 1;
        perform(live, surface, &[], &[], Output::Advance).unwrap();
    }

    pub(crate) fn change_slot(id: u64, time: f64, value: Input<'_>) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.surface.now = time;
        perform(live, live.surface, &[Event::Set(SlotId(0), value)], &[], Output::Advance).unwrap();
    }

    pub(crate) fn slide(id: u64, time: f64, by: f64) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let index = live.page.named_instance("row").unwrap();
        let layout = live.page.snapshot().unwrap().layout;
        let element = layout.identity(layout.element(index as usize).unwrap());
        let slide = loom_runtime::display::RowSlide {
            offset: Some([0., by]), fades: true, height: None, start: time, curve: loom_motion::Curve::named("linear", 1., 0.),
        };
        live.page.slide_rows([(element, slide)]);
        live.surface.now = time;
        perform(live, live.surface, &[], &[], Output::Advance).unwrap();
    }

    pub(crate) fn rect(id: u64, name: &str) -> loom_runtime::model::Frame {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let page = &mut guard.as_mut().unwrap().page;
        let index = page.named_instance(name).unwrap();
        page.inspected_frame(index).unwrap()
    }

    pub(crate) fn show_with_image(id: u64, name: &str, size: Size) {
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.metrics.images.insert(name.to_owned(), size);
        perform(live, live.surface, &[Event::Set(SlotId(0), Input::Bool(true))], &[], Output::Advance).unwrap();
    }

    pub(crate) fn packet(shown: Option<bool>, scroll: Option<u32>) -> Vec<u8> {
        viewport_packet(420, 1360, shown, scroll)
    }

    fn viewport_packet(width: i64, height: i64, shown: Option<bool>, scroll: Option<u32>) -> Vec<u8> {
        let mut bytes = b"LPI1".to_vec();
        let list = |out: &mut Vec<u8>, count: u32| {
            out.push(6);
            out.extend(count.to_le_bytes());
        };
        let int = |out: &mut Vec<u8>, value: i64| {
            out.push(3);
            out.extend(value.to_le_bytes());
        };
        list(&mut bytes, 4);
        list(&mut bytes, 8);
        for n in [width, height, 0, 1, 2, 0, 1, 1] {
            int(&mut bytes, n);
        }
        list(&mut bytes, 0);
        list(&mut bytes, u32::from(shown.is_some()));
        if let Some(value) = shown {
            list(&mut bytes, 3);
            int(&mut bytes, 0);
            int(&mut bytes, 0);
            bytes.push(if value { 2 } else { 1 });
        }
        list(&mut bytes, u32::from(scroll.is_some()));
        if let Some(instance) = scroll {
            list(&mut bytes, 2);
            int(&mut bytes, i64::from(instance));
            int(&mut bytes, 23);
        }
        bytes
    }

    fn check(id: u64, count: usize) -> Vec<u8> {
        use loom_runtime::layout::tree::Kind;
        let expected = with_page_snapshot(id, |s| {
            let wake = s.display.drawing().and_then(|scene| scene.next_wake());
            let due = wake.map_or(f64::INFINITY, |wake| s.seconds + wake);
            let mut bytes = vec![u8::from(s.moves_on && wake.is_none())];
            bytes.extend(s.session.next_deadline().unwrap_or(f64::INFINITY).min(due).to_le_bytes());
            bytes.extend(s.revision.to_le_bytes());
            for (at, instance) in s.session.instances().iter().enumerate() {
                if instance.kind == Kind::Scroll as u8 || instance.kind == Kind::HScroll as u8 {
                    let e = s.layout.element(at).unwrap();
                    let offset = s.layout.layout.offset(e);
                    let content = s.layout.layout.tree.content(e);
                    let frame = s.layout.layout.tree.n(e).frame;
                    bytes.extend((at as u32).to_le_bytes());
                    bytes.extend(instance.node.0.to_le_bytes());
                    bytes.extend(instance.identity.0.to_le_bytes());
                    bytes.extend(offset.x.to_le_bytes());
                    bytes.extend(offset.y.to_le_bytes());
                    bytes.extend(content.width.to_le_bytes());
                    bytes.extend(content.height.to_le_bytes());
                    bytes.extend(frame.width.to_le_bytes());
                    bytes.extend(frame.height.to_le_bytes());
                }
            }
            bytes
        }).unwrap();
        assert_eq!(expected.len(), 17 + 64 * count);
        for _ in 0..2 {
            let answer = motion(id);
            let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(*bytes, expected);
            assert!(crate::free(answer.id));
        }
        expected
    }

    pub(crate) fn page(hex: &str) -> u64 {
        let doc: Vec<_> = (0..hex.len()).step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let answer = open(Some(&doc), 2, Some(&packet(None, None)));
        assert_eq!(answer.state, crate::DONE);
        answer.id
    }

    pub(crate) fn touch_direct(id: u64, time: f64, event: loom_runtime::controls::batch::Input<'_>) {
        use loom_runtime::controls::{actions::Tap, batch::TimedInput};
        let handle = crate::find::<super::PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.page.set_native_loops();
        (live.surface.now, live.surface.host_row_tracks, live.surface.renders_frames) = (time, true, false);
        live.page.step_inputs(&[], &[TimedInput { time, event }], live.surface, &mut live.metrics, |_, _, _| Tap::default()).unwrap();
        live.surface.now += 1. / 60.;
        live.page.step(&[], &[], live.surface, &mut live.metrics).unwrap();
    }

    pub(crate) fn hosted(id: u64) -> u64 {
        let handle = find::<PageHandle>(id).unwrap();
        handle.lock().unwrap().as_mut().unwrap().page.set_native_loops();
        id
    }

    #[test]
    fn a_hosted_field_can_take_focus_before_the_panel_gets_its_size() {
        use loom_runtime::display::Step;
        let id = hosted(test_page(r#"state name = ""
            VStack {
                TextField("First", text: $name).id("first").frame(height: 30)
                VStack { TextField("Hidden", text: $name) }.hidden(true)
            }"#));
        let fields = |width, height| {
            let packet = viewport_packet(width, height, None, None);
            assert_eq!(step(id, Some(&packet), Output::Host).state, crate::DONE);
            crate::with_page_snapshot(id, |s| {
                s.display.drawing().unwrap().commands.iter().filter_map(|cmd| {
                    matches!(cmd.step, Step::Control { kind: loom_runtime::layout::tree::Kind::TextField, .. }).then_some(cmd.instance)
                }).collect::<Vec<_>>()
            }).unwrap()
        };
        let first = fields(0, 0);
        assert_eq!(first.len(), 1);
        assert_eq!(fields(300, 200), first);
        assert!(crate::free(id));
    }

    #[test]
    fn motion_reports_busy_content_except_below_hidden_ancestors() {
        let id = test_page("state hide = false\nVStack { Rect().busy(true) }.hidden(hide)");
        for hide in [false, true, false] {
            assert_eq!(step(id, Some(&packet(Some(hide), None)), Output::Advance).state, crate::DONE);
            let answer = motion(id);
            let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(bytes[0] & 2 != 0, !hide);
            assert!(crate::free(answer.id));
        }
        assert!(crate::free(id));
    }

    fn frames(source: &str, changes: &[(usize, &[Input<'_>])]) -> Vec<String> {
        let id = test_page(source);
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let frames = (0..16)
            .map(|frame| {
                let given = changes.iter().filter(|change| change.0 == frame).flat_map(|change| change.1);
                let events: Vec<_> = given.map(|&value| event(value, &mut std::iter::empty()).unwrap()).collect();
                let surface = Surface { now: frame as f64 * 0.05, ..live.surface };
                perform(live, surface, &events, &[], Output::Advance).unwrap();
                let scene = live.page.snapshot().unwrap().display.drawing().unwrap();
                format!("{:?} {:?}", scene.commands, scene.exits.samples.len())
            })
            .collect();
        drop(guard);
        assert!(crate::free(id));
        frames
    }

    #[test]
    fn a_change_from_the_host_takes_the_time_and_the_curve_sent_with_it() {
        let source = "state on = false
            on turn() { withAnimation(0.4) { on = !on } }
            ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 40).offset(x: on ? 90 : 0).opacity(on ? 1 : 0.2)
            if on { Rect().fill(\"#ff0000\").frame(width: 20, height: 20).transition(\"|fade\") } }";
        let change = |on| Input::List(if on { &[Input::Int(0), Input::Int(0), Input::Bool(true)] } else { &[Input::Int(0), Input::Int(0), Input::Bool(false)] });
        let turn = [Input::Int(1), Input::Text("turn"), Input::List(&[])];
        let turn = [Input::List(&turn)];
        let timed = [Input::Int(11), Input::Double(0.4), Input::Double(0.), Input::Text("easeOut"), Input::List(&[])];
        let (shown, hidden) = ([Input::List(&timed), change(true)], [Input::List(&timed), change(false)]);
        let moved = frames(source, &[(1, &shown), (4, &hidden)]);
        assert!(moved == frames(source, &[(1, &turn), (4, &turn)]));
        let plain = frames(source, &[(1, &[change(true)])]);
        let shape = [Input::Double(1.), Input::Double(150.), Input::Double(12.), Input::Double(0.6)];
        let sprung = [Input::Int(11), Input::Double(0.6), Input::Double(0.), Input::Text("spring"), Input::List(&shape)];
        let sprung = frames(source, &[(1, &[Input::List(&sprung), change(true)])]);
        assert!(plain[10] == plain[15] && sprung[15] == plain[15] && moved[3] != moved[2]);
        assert!(sprung[3] != plain[3] && sprung[3] != moved[3] && moved[3] != plain[3]);
        let unknown = [Input::Int(11), Input::Double(0.4), Input::Double(0.), Input::Text("wave"), Input::List(&shape)];
        assert!(event(Input::List(&unknown), &mut std::iter::empty()).is_none());
    }

    #[test]
    fn spoken_hit_respects_layer_depth_without_reordering_reading() {
        for (depth, expected) in [(1, 0u32), (0, 1)] {
            let id = test_page(&format!(r#"meta hitTestDepthContainer = "stack"
ZStack {{
    Rect().accessibilityLabel("Cover").accessibilityRole(.button).fillWidth().fillHeight().zIndex({depth})
    Rect().accessibilityLabel("Body").accessibilityRole(.button).fillWidth().fillHeight()
}}.fillWidth().fillHeight().id("stack")"#));
            let surface = SpokenSurface {
                bounds: crate::scroll::ControlRect { width: 420., height: 1360., ..Default::default() },
                slide: u32::MAX, shown: 0.,
            };
            let answer = spoken_tree(id, false, surface, 20., 30., u64::MAX);
            let data = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(data[..4], 2u32.to_le_bytes());
            assert_eq!(data[4..8], expected.to_le_bytes());
            let position = |s: &[u8]| data.windows(s.len()).position(|w| w == s).unwrap();
            assert!(position(b"Cover") < position(b"Body"));
            assert!(crate::free(answer.id) && crate::free(id));
        }
    }

    #[test]
    fn a_scroll_that_moves_is_spoken_as_an_area_around_its_own_parts() {
        use loom_runtime::access::Role;
        let source = |width: u32, role: &str| format!(r#"ScrollView {{
    VStack(spacing: 0) {{
        ScrollView(.horizontal) {{
            Rect().frame(width: {width}, height: 50).accessibilityLabel("Browse").onTap {{ }}
        }}.frame(width: 200, height: 50).accessibility("Reactions", role: "{role}")
        Rect().frame(width: 200, height: 2000)
        Rect().frame(width: 200, height: 50).accessibilityLabel("Last").onTap {{ }}
    }}
}}"#);
        let surface = SpokenSurface {
            bounds: crate::scroll::ControlRect { width: 420., height: 1360., ..Default::default() },
            slide: u32::MAX, shown: 0.,
        };
        let read = |width, role: &str| {
            let id = test_page(&source(width, role));
            let rows = {
                let handle = find::<PageHandle>(id).unwrap();
                let mut guard = handle.try_lock().unwrap();
                guard.as_mut().unwrap().page.spoken_nodes(&Spoken(false, None, None, None, false)).unwrap()
            };
            let hits = [(20., 30.), (20., 600.)].map(|(x, y)| {
                let answer = spoken_tree(id, false, surface, x, y, u64::MAX);
                let data = crate::find::<Vec<u8>>(answer.id).unwrap();
                assert!(crate::free(answer.id));
                u32::from_le_bytes(data[4..8].try_into().unwrap())
            });
            assert!(crate::free(id));
            (rows.into_iter().map(|n| (n.role, n.label, n.parent)).collect::<Vec<_>>(), hits)
        };
        let row = |role, label: &str, parent| (role, label.to_owned(), parent);
        assert_eq!(read(400, ""), (vec![
            row(Role::ScrollArea, "", None),
            row(Role::ScrollArea, "Reactions", Some(0)),
            row(Role::Button, "Browse", Some(1)),
            row(Role::Button, "Last", Some(0)),
        ], [2, 0]));
        let still = vec![row(Role::ScrollArea, "", None), row(Role::Button, "Browse", Some(0)), row(Role::Button, "Last", Some(0))];
        assert_eq!(read(100, ""), (still, [1, 0]));
        assert_eq!(read(400, "groupWithChildren").0[1..3], [row(Role::Group, "Reactions", Some(0)), row(Role::Button, "Browse", Some(1))]);
    }

    #[test]
    fn only_an_unnamed_toggle_inherits_the_full_row_label() {
        for (label, expected) in [("", "Anna, Accept"), (r#".accessibilityLabel("Anna")"#, "Anna")] {
            let id = test_page(&format!(r#"state on = true
HStack {{
    Rect().frame(width: 40, height: 40).accessibilityLabel("Anna")
    Rect().frame(width: 40, height: 40).accessibilityLabel("Accept")
    Toggle(isOn: $on).frame(width: 50, height: 30){label}
}}.onTap {{ }}"#));
            let focus = crate::with_page_snapshot(id, |s| {
                s.session.instances().iter()
                    .find(|item| item.kind == loom_runtime::layout::tree::Kind::Toggle as u8)
                    .unwrap().identity.0
            }).unwrap();
            let surface = SpokenSurface {
                bounds: crate::scroll::ControlRect { width: 420., height: 1360., ..Default::default() },
                slide: u32::MAX, shown: 0.,
            };
            let answer = spoken_tree(id, false, surface, f64::NAN, f64::NAN, focus);
            let data = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(data[..4], 2u32.to_le_bytes());
            let mut toggle = frame::Writer(Vec::new());
            toggle.string(expected).unwrap();
            toggle.byte(4).unwrap();
            toggle.byte(6).unwrap();
            toggle.byte(SPOKEN_REVEALS).unwrap();
            toggle.count(0).unwrap();
            toggle.count(0).unwrap();
            assert!(data.ends_with(&toggle.0), "{label} should read as {expected}");
            assert!(crate::free(answer.id) && crate::free(id));
        }
    }

    #[test]
    fn code_fields_and_time_pickers_are_spoken_with_and_without_a_label() {
        use loom_runtime::access::Role;
        let id = test_page(r#"VStack {
    CodeField(count: 4)
    TimePicker(time: 600)
    TimePicker(time: 600).accessibilityLabel("Opening Time")
    TimePicker(time: 600).hidden(true)
}"#);
        let handle = find::<PageHandle>(id).unwrap();
        let rows = handle.try_lock().unwrap().as_mut().unwrap().page.spoken_nodes(&Spoken(false, None, None, None, false)).unwrap();
        let rows: Vec<_> = rows.iter().map(|n| (n.role, n.label.as_str())).collect();
        assert_eq!(rows, [(Role::Group, ""), (Role::Group, ""), (Role::Group, "Opening Time")]);
        assert!(crate::free(id));
    }

    #[test]
    fn a_control_inside_a_row_is_spoken_while_the_host_has_its_focus_there() {
        let id = test_page(r#"VStack {
    HStack {
        Rect().frame(width: 40, height: 40).accessibilityLabel("Anna")
        Rect().frame(width: 40, height: 40).accessibilityLabel("Accept").onTap { }
    }.onTap { }
    Rect().frame(width: 40, height: 40).accessibilityLabel("Last").onTap { }
}"#);
        let handle = find::<PageHandle>(id).unwrap();
        let surface = SpokenSurface {
            bounds: crate::scroll::ControlRect { width: 420., height: 1360., ..Default::default() },
            slide: u32::MAX, shown: 0.,
        };
        let told = |focus: u64| {
            assert!(crate::free(spoken_tree(id, false, surface, f64::NAN, f64::NAN, focus).id));
            let mut guard = handle.try_lock().unwrap();
            let page = &mut guard.as_mut().unwrap().page;
            let rows = page.spoken_nodes(&Spoken(false, None, None, None, false)).unwrap();
            let view = page.snapshot().unwrap();
            rows.into_iter().map(|n| (n.label, n.parent, n.focused, view.session.instances()[n.instance as usize].identity.0)).collect::<Vec<_>>()
        };
        let row = |text: &str, parent, focused| (text.to_owned(), parent, focused);
        let spoken = |rows: Vec<(String, Option<u32>, bool, u64)>| rows.into_iter().map(|(text, parent, focused, _)| (text, parent, focused)).collect::<Vec<_>>();
        let still = told(u64::MAX);
        let (anna, last) = (still[0].3, still[1].3);
        assert_eq!(spoken(still), [row("Anna", None, false), row("Last", None, false)]);
        assert_eq!(spoken(told(anna)), [row("Anna", None, true), row("Last", None, false)]);
        let accept = {
            let guard = handle.try_lock().unwrap();
            let view = guard.as_ref().unwrap().page.snapshot().unwrap();
            let all = view.session.instances();
            let row = all.iter().position(|i| i.identity.0 == anna).unwrap();
            all[row + 2].identity.0
        };
        assert_eq!(spoken(told(accept)), [row("Anna", None, false), row("Accept", Some(0), true), row("Last", None, false)]);
        assert_eq!(spoken(told(last)), [row("Anna", None, false), row("Last", None, true)]);
        assert_eq!(spoken(told(u64::MAX)), [row("Anna", None, false), row("Last", None, false)]);
        assert!(crate::free(id));
    }

    #[test]
    fn spoken_bounds_clip_to_the_view_and_reject_discarded_rows() {
        use loom_runtime::identity::InstanceId;
        use loom_runtime::model::Frame;
        let id = test_page("Rect().frame(width: 80, height: 80)");
        let handle = find::<PageHandle>(id).unwrap();
        let identity = handle.try_lock().unwrap().as_ref().unwrap().page
            .snapshot().unwrap().session.instances()[0].identity;
        let (press, flags) = crate::with_page_snapshot(id, |s| spoken_rights(&s, 0, false, false)).unwrap().unwrap();
        assert_eq!((press, flags & (SPOKEN_ADJUSTS | SPOKEN_HAS_MENU | SPOKEN_STATES_SELECTION)), (0, 0));
        let bounds = |identity, viewport, clipped, part| {
            handle.try_lock().unwrap().as_mut().unwrap().page
                .spoken_frame(0, identity, (u32::MAX, 0.), viewport, clipped, part).unwrap()
        };
        let mut viewport = Frame { x: 0., y: 0., width: 400., height: 400. };
        let full = bounds(identity, viewport, false, None).unwrap();
        assert!(full.width > 0. && full.height > 0.);
        viewport = Frame { width: full.width / 2., ..full };
        assert_eq!(bounds(identity, viewport, true, None).unwrap().width, full.width / 2.);
        viewport.x = full.x + full.width * 2.;
        assert!(bounds(identity, viewport, true, None).is_none());
        assert_eq!(bounds(identity, viewport, false, None).unwrap().width, full.width);
        assert!(bounds(InstanceId(u64::MAX), viewport, true, None).is_none());
        let part = Some(Frame { x: 20., y: 20., width: 40., height: 40. });
        let shown = |viewport, clipped| bounds(identity, viewport, clipped, part).map(|shown| (shown.x, shown.y, shown.width, shown.height));
        let whole = Some((full.x + 20., full.y + 20., 40., 40.));
        viewport = Frame { width: 40., ..full };
        assert_eq!(shown(viewport, true), Some((full.x + 20., full.y + 20., 20., 40.)));
        assert_eq!(shown(viewport, false), whole);
        viewport.x = full.x + full.width * 2.;
        assert_eq!(shown(viewport, true), None);
        assert_eq!(shown(viewport, false), None);
        let box_pair = handle.try_lock().unwrap().as_mut().unwrap().page
            .spoken_box(0, identity, (u32::MAX, 0.)).unwrap().unwrap();
        assert_eq!(box_pair, (full, None));
        assert_eq!(crate::with_page_snapshot(id, |s| command_list(&s, 0, true).map(|commands| commands.len())).unwrap(), Some(0));
        assert!(crate::free(id));
    }

    #[test]
    fn a_scroll_preview_identifies_the_list_and_its_destination_without_moving_it() {
        let bytes = test_document(r#"
ScrollView {
    VStack(spacing: 0) {
        Rect().frame(width: 100, height: 200)
        Rect().frame(width: 100, height: 300).id("row")
    }
}.frame(width: 100, height: 150).id("list")"#);
        let opened = super::open(Some(&bytes), 2, Some(&viewport_packet(100, 150, None, None)));
        assert_eq!(opened.state, crate::DONE);
        let id = opened.id;
        let preview = |name, kind, anchor, value| request_scroll(id, crate::scroll::request(name, kind, anchor, value, false, f64::NAN).unwrap(), None, false).unwrap();
        let end = preview("list", 0, "bottom", 0.);
        assert_eq!(Some(end.scroll), scroll_instance(id, Some("list")));
        assert_eq!((end.offset, end.edge, end.sticks_to_bottom, end.taken), (350., 1., true, false));
        let row = preview("row", 0, "top", 5.);
        assert_eq!(row.identity, end.identity);
        assert_ne!(row.identity, u64::MAX);
        assert_eq!((row.offset, row.edge, row.sticks_to_bottom), (205., 0., false));
        assert_eq!(preview("list", 2, "", 42.).offset, 42.);
        assert_eq!(preview("list", 3, "", 15.).offset, 15.);
        assert!(crate::free(id));
    }

    #[test]
    fn the_host_sees_queued_scrolls_until_the_page_consumes_them() {
        let id = page("4c4f4f4d040002000573686f776e00010101000101010000051100020a0003500b0003904e000c00010b0003e802010013000001010f0001260100010200000001030400000700");
        let request = crate::scroll::request("missing", 2, "", 20., false, f64::NAN).unwrap();
        assert_eq!(request_scroll(id, request.clone(), None, false), None);
        assert!(request_scroll(id, request.clone(), None, true).unwrap().taken);
        let queued = motion(id);
        assert_eq!(crate::find::<Vec<u8>>(queued.id).unwrap()[0] & 4, 4);
        assert!(crate::free(queued.id));
        assert_eq!(step(id, Some(&packet(Some(true), None)), Output::Advance).state, crate::DONE);
        check(id, 1);
        assert!(crate::free(id));
        assert_eq!(request_scroll(id, request, None, true), None);
    }

    #[test]
    fn bottom_spacer_motion_preserves_the_row_origin_across_the_viewport_edge() {
        let page = test_page(r#"
state gap = 40
ZStack(alignment: .topLeading) {
    ScrollView(anchor: .bottom) {
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 176).fill(.accent).id("rows")
            Spacer().frame(height: gap)
        }
    }.frame(width: 100, height: 240).id("view")
}"#);
        for (i, gap) in [40, 56, 72, 88, 72, 56, 40].into_iter().enumerate() {
            change_slot(page, 1. + i as f64 * 0.06, Input::Int(gap));
            let answer = motion(page);
            let bytes = crate::find::<Vec<u8>>(answer.id).unwrap();
            let (scroll, rest) = bytes[17..].split_at(64);
            let y = f64::from_le_bytes(scroll[24..32].try_into().unwrap());
            let lead = if rest.is_empty() {
                0.
            } else {
                assert_eq!(rest[..4], (u32::MAX - 2).to_le_bytes());
                f64::from_le_bytes(rest[4..].try_into().unwrap())
            };
            assert_eq!(lead - y, 64. - gap as f64);
            assert_eq!(rect(page, "rows").y - rect(page, "view").y, lead - y);
            assert!(crate::free(answer.id));
        }
        assert!(crate::free(page));
    }

    #[test]
    fn motion_keeps_the_stationary_parent_revision_across_clock_ticks() {
        let id = test_page("state height = 40\nRect().frame(height: height)");
        let before = check(id, 0);
        for tick in 1..=24 {
            let now = tick as f64 / 120.;
            let packet = [&b"LPI0"[..], &now.to_le_bytes()].concat();
            assert_eq!(step(id, Some(&packet), Output::Advance).state, crate::DONE);
            assert_eq!(check(id, 0), before);
        }
        change_slot(id, 0.3, Input::Int(60));
        assert_ne!(check(id, 0)[9..], before[9..]);
        assert!(crate::free(id));
    }

    #[test]
    fn motion_finds_the_first_scroll_after_an_empty_frame() {
        let id = page("4c4f4f4d040002000573686f776e00010101000101010000051100020a0003500b0003904e000c00010b0003e802010013000001010f0001260100010200000001030400000700");
        let empty = check(id, 0);
        assert_eq!(wheel_hit(id, 1., 1., false, false, Slide::default()), Some(-1));
        for shown in [true, false, true] {
            let result = step(id, Some(&packet(Some(shown), None)), Output::Advance);
            assert_eq!(result.state, crate::DONE);
            let bytes = check(id, usize::from(shown));
            assert_eq!(scroll_instance(id, None).is_some(), shown);
            assert_eq!(scroll_instance(id, Some("missing")), None);
            assert_eq!(wheel_hit(id, 210., 680., false, true, Slide::default()).unwrap() >= 0, shown);
            assert_eq!(wheel_hit(id, 210., 680., true, false, Slide::default()), Some(-1));
            assert_eq!(wheel_blocked(id, 210., 680., false, Slide::default()), Some(false));
            assert_eq!(wheel_hit(id, 1., 1., false, true, Slide::default()), Some(-1));
            assert_eq!(wheel_hit(id, f64::NAN, f64::NAN, false, false, Slide::default()).unwrap() >= 0, shown);
            if !shown {
                assert_eq!(bytes[..9], empty[..9]);
                assert_ne!(bytes[9..], empty[9..]);
            }
        }
        assert!(crate::free(id));
    }

    #[test]
    fn motion_tracks_duplicate_scroll_nodes_across_offsets_and_branch_changes() {
        let id = page("4c4f4f4d040002000573686f776e000101010002010100010201000a1100020a0003a01f0b000328001e00010b000350010013000001010f000126010001021100020a0003500b0003904e000c00010b0003e80201041000022700060303000302030428010101051100020a0003a01f0b000328001e00010b0003500107000000030306080900000700");
        let before = check(id, 4);
        let first = u32::from_le_bytes(before[17..21].try_into().unwrap());
        let advance = |shown, at| {
            assert_eq!(step(id, Some(&packet(shown, at)), Output::Advance).state, crate::DONE);
        };
        advance(None, Some(first));
        assert_ne!(check(id, 4)[17..], before[17..]);
        advance(Some(true), None);
        let inserted = check(id, 5);
        let horizontal = u32::from_le_bytes(inserted[17..21].try_into().unwrap());
        advance(None, Some(horizontal));
        assert_ne!(check(id, 5)[17..], inserted[17..]);
        advance(Some(false), None);
        check(id, 4);
        with_page_snapshot(id, |_| assert_eq!(motion(id).state, crate::REFUSED)).unwrap();
        assert!(crate::free(id));
        assert_eq!(motion(id).state, crate::REFUSED);
    }
}

#[cfg(test)]
mod measurement_tests {
    use super::*;

    #[test]
    fn a_surface_reads_each_setting_of_the_system_from_its_own_flag() {
        let read = |flags| {
            let [one, zero] = [Input::Double(1.), Input::Double(0.)];
            let fields = [one, one, zero, one, one, Input::Int(flags), Input::Null, Input::Int(0)];
            surface(Input::List(&fields))
                .map(|s| [s.dark, s.right_to_left, s.reduces_motion, s.accessibility, s.reduces_transparency, s.inactive, s.fields.hosts_text_fields, s.rests, s.app_active, s.renders_frames, s.layout_only, s.flat_glass, s.button_feedback.keeps_size])
        };
        for (at, flag) in [1, 2, 4, 8, 32, 64, 128, 256, 512, 4096, 8192, 65536, 2097152].into_iter().enumerate() {
            assert_eq!(read(flag), Some(std::array::from_fn(|i| i == at)));
        }
        assert_eq!((read(0), read(16)), (Some([false; 13]), Some([false; 13])));
        assert_eq!(read(16383 | 65536 | 2097152), Some([true; 13]));
    }

    fn ask(metrics: &mut Measurements) -> TextAnswer {
        metrics.text(
            TextItem {
                instance: 0,
                text: "abc",
                line_limit: 1,
            },
            120.,
        )
    }

    #[test]
    fn text_request_keeps_its_font_after_the_instance_is_replaced() {
        let hex = include_str!("../../runtime/tests/fixtures/looks.txt").lines().next().unwrap();
        let bytes: Vec<_> = (0..hex.len()).step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap()).collect();
        let surface = surface(Input::List(&[64,32,0,1,1,0,0,0].map(Input::Int))).unwrap();
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Measurements::default()).unwrap();
        let snapshot = page.snapshot().unwrap();
        let props = [EvaluatedProperty { key: 24, value: loom_runtime::model::Value::Int(14), action: None, binding: None }];
        let mut metrics = Measurements { requests: Some(measurements::Requests::default()), ..Default::default() };
        metrics.styled_text(TextItem { text: "row title", line_limit: 1, instance: u32::MAX },
            120., snapshot.session.values(), &props);
        let bytes = metrics.requests.unwrap().encode(snapshot).unwrap();
        let mut expected = 1u32.to_le_bytes().to_vec();
        expected.extend(24u16.to_le_bytes());
        expected.push(3);
        expected.extend(14i64.to_le_bytes());
        assert!(bytes.ends_with(&expected));
    }

    #[test]
    fn retained_measurements_survive_empty_batches_until_resources_change() {
        let entry = [
            Input::Int(0),
            Input::Int(0),
            Input::Text("abc"),
            Input::Int(1),
            Input::Int(120),
            Input::Int(7),
            Input::Int(12),
            Input::Bool(true),
        ];
        let values = [Input::List(&entry)];
        let mut metrics = Measurements::new(Input::List(&values)).unwrap();
        let empty = Measurements::default();
        let size = metrics.size_with(&empty, false).unwrap();
        metrics.install(empty, false, size);
        assert_eq!(ask(&mut metrics).size.width, 7.);
        let refreshed = Measurements::new(Input::List(&values)).unwrap();
        let duplicate = metrics.size_with(&refreshed, false).unwrap();
        assert_eq!(size, duplicate);
        metrics.install(refreshed, false, duplicate);
        metrics.install(Measurements::default(), true, 0);
        assert!(!ask(&mut metrics).reusable);
        assert!(metrics.missing);
    }

    #[test]
    fn registered_text_changes_the_page_resources_once() {
        use Input::{Bool, Int, List, Null, Text};
        let id = motion_tests::test_page("Spacer()");
        let update = |names: Option<&[Input<'_>]>| {
            let fields = [Int(0), Bool(false)];
            let mut settings = vec![Int(420), Int(1360), Int(0), Int(1), Int(2), Int(0), Null, Int(1),
                Null, Null, List(&[]), List(&fields), Null];
            settings.extend(names.map(List));
            let mut w = frame::Writer(b"LPI1".to_vec());
            library::input(&mut w, List(&[List(&settings), List(&[]), List(&[]), List(&[])])).unwrap();
            assert_eq!(step(id, Some(&w.0), Output::Advance).state, crate::DONE);
            with_page_snapshot(id, |s| s.resources).unwrap()
        };
        let before = update(Some(&[]));
        let registered = update(Some(&[Text("hint")]));
        assert_ne!(before, registered);
        assert_eq!(registered, update(None));
        assert_eq!(registered, update(Some(&[Text("hint")])));
        assert_ne!(registered, update(Some(&[])));
        assert!(crate::free(id));
    }

    #[test]
    fn host_rows_and_insets_decode_together_from_settings() {
        use Input::{Int, List, Null};
        let indices = [Int(1980), Int(1940), Int(1981)];
        let bound = [Int(1), List(&indices)];
        let full = [Int(2), Int(100), Int(110)];
        let all = [List(&bound), List(&full)];
        let mut settings = [Null; 11];
        settings[10] = List(&all);
        for edges in [None, Some([40., 20.])] {
            if let Some([top, bottom]) = edges {
                settings[8] = Input::Double(top);
                settings[9] = Input::Double(bottom);
            }
            assert_eq!(insets(List(&settings)), Some(edges));
            assert_eq!(host_rows(List(&settings)), Some(vec![
                HostRows { node: 1, range: 1980..1982, retained: vec![1940] },
                HostRows { node: 2, range: 100..110, retained: vec![] },
            ]));
        }
        assert_eq!(host_rows(List(&settings[..10])), Some(vec![]));
        let own = [Input::Double(3.), Input::Bool(true)];
        let mut settings = [&settings[..], &[List(&own)]].concat();
        assert_eq!(insets(List(&settings)), Some(Some([40., 20.])));
        assert_eq!(host_rows(List(&settings)).unwrap().len(), 2);
        let host = FieldHost { text_field_inset: 3., aligns_by_writing_direction: true, ..FieldHost::PLAIN };
        assert_eq!(fields(List(&settings), false), Some(host));
        assert_eq!(fields(List(&settings[..11]), true), Some(FieldHost { hosts_text_fields: true, ..FieldHost::PLAIN }));
        let empty = [own[0], own[1], Input::Bool(true)];
        settings[11] = List(&empty);
        assert_eq!(fields(List(&settings), false), Some(FieldHost { empty_secret_host: true, ..host }));
        let invalid = [own[0], own[1], Int(1)];
        settings[11] = List(&invalid);
        assert_eq!(fields(List(&settings), false), None);
        settings[11] = List(&own[..1]);
        assert_eq!(fields(List(&settings), false), None);
        let invalid = [Int(1), Int(20), Int(10)];
        let bad = [List(&invalid)];
        settings[10] = List(&bad);
        assert_eq!(host_rows(List(&settings)), None);
        let pause_cases = [
            (Null, Some(loom_runtime::page::LoopPause::FollowWindow)),
            (Input::Bool(false), Some(loom_runtime::page::LoopPause::None)),
            (Input::Bool(true), Some(loom_runtime::page::LoopPause::All)),
            (Input::Text("inside"), Some(loom_runtime::page::LoopPause::Below("inside".into()))),
            (Int(1), None),
        ];
        for (entry, expected) in pause_cases {
            let mut row = [Null; 13];
            row[8] = Input::Double(40.);
            row[9] = Input::Double(20.);
            row[10] = List(&all);
            row[11] = List(&own);
            row[12] = entry;
            assert_eq!(insets(List(&row)), Some(Some([40., 20.])));
            assert_eq!(loop_pause(List(&row)), expected);
        }
    }

    #[test]
    fn inactive_window_pauses_endless_marks_and_asks_for_no_frames() {
        let bytes = motion_tests::test_document(r#"
VStack {
    InfiniteProgress(nil, lineWidth: 4).frame(width: 40, height: 40).id("inside")
}
"#);
        let step_packet = |now: f64, flags: i64, pause: Option<Input<'_>>| {
            let mut out = b"LPI1".to_vec();
            let list = |out: &mut Vec<u8>, count: u32| {
                out.push(6);
                out.extend(count.to_le_bytes());
            };
            let int = |out: &mut Vec<u8>, value: i64| {
                out.push(3);
                out.extend(value.to_le_bytes());
            };
            let dbl = |out: &mut Vec<u8>, value: f64| {
                out.push(4);
                out.extend(value.to_le_bytes());
            };
            list(&mut out, 4);
            list(&mut out, if pause.is_some() { 13 } else { 8 });
            int(&mut out, 120);
            int(&mut out, 80);
            dbl(&mut out, now);
            int(&mut out, 1);
            int(&mut out, 1);
            int(&mut out, flags);
            out.push(0);
            int(&mut out, 1);
            if let Some(pause) = pause {
                out.push(0);
                out.push(0);
                list(&mut out, 0);
                list(&mut out, 2);
                dbl(&mut out, 0.);
                out.push(1);
                match pause {
                    Input::Null => out.push(0),
                    Input::Bool(false) => out.push(1),
                    Input::Bool(true) => out.push(2),
                    Input::Text(text) => {
                        out.push(5);
                        out.extend((text.len() as u32).to_le_bytes());
                        out.extend_from_slice(text.as_bytes());
                    }
                    _ => unreachable!(),
                }
            }
            list(&mut out, 0);
            list(&mut out, 0);
            list(&mut out, 0);
            out
        };
        let opened = open(Some(&bytes), 2, Some(&motion_tests::packet(None, None)));
        assert_eq!(opened.state, crate::DONE);
        let id = opened.id;
        assert!(page_wait(id, 0., false).unwrap().is_finite());
        let a = step(id, Some(&step_packet(0.4, 64, Some(Input::Bool(true)))), Output::Advance);
        assert_eq!(a.state, crate::DONE);
        assert_eq!(page_wait(id, 0.4, false), Some(f64::INFINITY));
        let b = step(id, Some(&step_packet(5.0, 64, Some(Input::Bool(true)))), Output::Advance);
        assert_eq!(b.state, crate::DONE);
        assert_eq!(page_wait(id, 5.0, false), Some(f64::INFINITY));
        let c = step(id, Some(&step_packet(5.0, 64, Some(Input::Text("missing")))), Output::Advance);
        assert_eq!(c.state, crate::DONE);
        assert!(page_wait(id, 5.0, false).unwrap().is_finite());
        let d = step(id, Some(&step_packet(5.0, 64, Some(Input::Text("inside")))), Output::Advance);
        assert_eq!(d.state, crate::DONE);
        assert_eq!(page_wait(id, 5.0, false), Some(f64::INFINITY));
        let e = step(id, Some(&step_packet(5.0, 0, Some(Input::Bool(false)))), Output::Advance);
        assert_eq!(e.state, crate::DONE);
        assert!(page_wait(id, 5.0, false).unwrap().is_finite());
        assert!(crate::free(id));

        let shown = open(Some(&bytes), 2, Some(&step_packet(0., 4096, None)));
        assert_eq!(shown.state, crate::DONE);
        let id = shown.id;
        assert_eq!(page_wait(id, 0., true), Some(0.));
        assert_eq!(step(id, Some(&step_packet(0.1, 4096, None)), Output::Advance).state, crate::DONE);
        let (moves, due) = motion_tests::schedule(id);
        assert!(due.is_finite() && due > 0.1);
        assert_eq!(page_wait(id, 0.1, true), Some(f64::INFINITY));
        assert_eq!(page_wait(id, 0.1, false), Some(0.));
        assert!(moves, "the page still needs a turn when the presenter refuses it");
        let packet = motion(id);
        let bytes = crate::find::<Vec<u8>>(packet.id).unwrap();
        assert_eq!(bytes[0] & 1, 0);
        assert!(crate::free(packet.id));
        let wake = |key| queries::query(id, &[Input::Text(key), Input::Double(0.1)]).unwrap();
        assert_eq!(wake("nextWake").len(), 8);
        assert!(wake("frameWake").is_empty(), "the desktop already schedules the turn");
        assert_eq!(f64::from_le_bytes(bytes[1..9].try_into().unwrap()), 0.1);
        assert!(crate::free(id));
    }

    #[test]
    fn a_text_keeps_its_line_when_a_margin_costs_its_width_a_rounding_error() {
        let margin = 24.0 * 352.0 / 370.0;
        for width in [42.0, 49.0] {
            let answer = TextAnswer { size: Size { width, height: 17.0 }, reusable: true };
            let cache = TextCache::new(TextSample { raw_width: f64::INFINITY, floored_width: f64::INFINITY, answer, broke: Some(false) }, None);
            let offered = (width + margin) - margin;
            assert!(offered < width);
            assert_eq!(floored_text_width(offered), width);
            assert!(cache.find(offered, floored_text_width(offered)).is_some());
        }
        assert_eq!([41.0, 41.5, 41.999].map(floored_text_width), [41.0; 3]);
    }

    #[test]
    fn text_baselines_reuse_only_the_ideal_measurement_of_the_same_text() {
        extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
            let mut bytes = b"LPI1\x06\x04\0\0\0".to_vec();
            for number in [60.0f64, 18.0] {
                bytes.push(4);
                bytes.extend(number.to_le_bytes());
            }
            bytes.extend([1, 4]);
            bytes.extend(13.5f64.to_le_bytes());
            match kind {
                host::TEXT => { host::answer(request, Some(&bytes)); }
                host::TEXT_BATCH => {
                    let mut batch = Vec::new();
                    for value in [60.0f64, 18.0, 13.5] {
                        batch.extend(value.to_le_bytes());
                    }
                    batch.push(1);
                    host::answer(request, Some(&batch));
                }
                _ => {}
            }
        }
        let bytes = motion_tests::test_document(r#"VStack { Text("first") Text("second") Text("third") }"#);
        let surface = surface(Input::List(&[64,32,0,1,1,0,0,0].map(Input::Int))).unwrap();
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Measurements::default()).unwrap();
        let snapshot = page.snapshot().unwrap();
        let session = snapshot.session;
        let mut texts = session.instances().iter().enumerate()
            .filter(|(_, item)| item.kind == loom_runtime::layout::tree::Kind::Text as u8)
            .map(|(i, _)| i as u32);
        let first = texts.next().unwrap();
        let second = texts.next().unwrap();
        let third = texts.next().unwrap();
        let mut metrics = Measurements { hosted: Some(Hosted::new(host::Asker::new(0, measure), false)), ..Default::default() };
        let narrow = TextItem { instance: first, line_limit: 0, text: "first" };
        metrics.hosted.as_mut().unwrap().text(&narrow, 20., session, None).unwrap();
        assert_eq!(metrics.text_baseline(session, first), None);
        let wide = TextItem { instance: third, line_limit: 0, text: "third" };
        metrics.hosted.as_mut().unwrap().text(&wide, 80., session, None).unwrap();
        assert_eq!(metrics.text_baseline(session, third), Some(13.5));
        metrics.hosted.as_mut().unwrap().text(&narrow, f64::INFINITY, session, None).unwrap();
        assert_eq!(metrics.text_baseline(session, first), Some(13.5));
        for width in [15., 12., 9., 7., 4.] {
            metrics.hosted.as_mut().unwrap().text(&narrow, width, session, None).unwrap();
        }
        assert_eq!(metrics.text_baseline(session, first), Some(13.5));
        assert_eq!(metrics.text_baseline(session, second), None);
        metrics.prepare_texts(&[TextPrep { instance: second, line_limit: 0, width: f64::INFINITY, exact: true }], session);
        assert_eq!(metrics.text_baseline(session, second), Some(13.5));
    }

    #[test]
    fn text_cache_reuses_monotonic_width_ranges_and_ideal_samples() {
        let single = TextAnswer {
            size: Size { width: 45.0, height: 17.0 },
            reusable: true,
        };
        let mut cache = TextCache::new(TextSample {
            raw_width: 120.4,
            floored_width: floored_text_width(120.4),
            answer: single,
            broke: Some(false),
        }, None);
        let hit = |got: Option<(TextAnswer, Option<bool>)>| {
            got.map(|(a, b)| (a.size.width, a.size.height, a.reusable, b))
        };
        let want = Some((45.0, 17.0, true, Some(false)));
        assert_eq!(hit(cache.find(120.9, floored_text_width(120.9))), want);
        assert_eq!(hit(cache.find(45.0, floored_text_width(45.0))), want);
        assert_eq!(hit(cache.find(240.0, floored_text_width(240.0))), want);
        assert_eq!(hit(cache.find(f64::INFINITY, f64::INFINITY)), want);
        assert_eq!(hit(cache.find_ideal()), want);
        assert!(cache.find(44.9, floored_text_width(44.9)).is_none());

        for w in [30.0, 25.0, 20.0, 15.0, 10.0] {
            cache.put(TextSample {
                raw_width: w,
                floored_width: w,
                answer: TextAnswer {
                    size: Size { width: w, height: 34.0 },
                    reusable: true,
                },
                broke: Some(true),
            }, None);
            assert_eq!(cache.find(30.0, 30.0).is_some(), w > 10.0);
        }
        assert_eq!(cache.extra.len(), 4);
        for w in [25.0, 20.0, 15.0, 10.0] {
            assert_eq!(hit(cache.find(w, w)), Some((w, 34.0, true, Some(true))));
        }
        assert_eq!(hit(cache.find_ideal()), want);
    }
}

#[cfg(test)]
mod feed_place_tests;
#[cfg(test)]
mod history_tests;

#[test]
fn a_pinch_and_a_turn_find_the_row_of_a_long_list() {
    let id = motion_tests::test_page(r##"state n = 0
ScrollView { List(spacing: 0) {
    for i in range(400) key i { HStack(spacing: 0) {
        Rect().frame(width: 60, height: 40).onMagnify { n += 1 }
        Rect().frame(width: 60, height: 40).onRotate { n += 1 }
        Rect().frame(width: 60, height: 40).onMagnify { n += 1 }.disabled(true)
        ZStack {
            Rect().frame(width: 60, height: 40).onMagnify { n += 1 }.yieldsToControls(true)
            Rect().frame(width: 20, height: 20).onTap { n += 1 }
        }
    } }.rowHeight(40)
} }.fillWidth().fillHeight()"##);
    let found = |x, y, rotate| pinch_handler(id, 90. + x, y, rotate, Slide::default());
    let first = found(30., 20., false).unwrap();
    assert_eq!(found(30., 20., true), None);
    assert_ne!(found(90., 20., true), Some(first));
    assert!(found(90., 20., true).is_some());
    assert_eq!(found(90., 20., false), None);
    assert_eq!(found(150., 20., false), None);
    assert!(found(185., 5., false).is_some());
    assert_eq!(found(210., 20., false), None);
    let next = found(30., 60., false).unwrap();
    assert_eq!(next >> 32, first >> 32);
    assert_ne!(next, first);
    assert_eq!(swipe_target(id, 120., 20., Slide::default()), None);
    assert!(crate::free(id));
    let plain = motion_tests::test_page("Rect().frame(width: 60, height: 40)");
    assert_eq!(pinch_handler(plain, 30., 20., false, Slide::default()), None);
    assert!(crate::free(plain));
}

#[test]
fn disabled_scroll_handlers_do_not_claim_the_gesture() {
    let id = motion_tests::test_page(r#"state n = 0
VStack(spacing: 0) {
    Rect().frame(width: 80, height: 40).onScroll { n += 1 }
    Rect().frame(width: 80, height: 40).onScroll { n += 1 }.disabled(true)
}"#);
    assert!(wheel_target(id, 210., 660., Slide::default()).is_some());
    assert!(wheel_target(id, 210., 700., Slide::default()).is_none());
    assert!(swipe_target(id, 210., 660., Slide::default()).is_none());
    assert!(crate::free(id));
}

#[cfg(test)]
mod hint_tests;
#[cfg(test)]
mod hit_tests;

#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod stage;
#[cfg(test)]
mod look;
#[cfg(test)]
mod animated_updates;
#[cfg(test)]
mod structural_updates;
#[cfg(test)]
mod sliding_rows;
#[cfg(test)]
mod list_window_tests;
#[cfg(test)]
mod split_frames;
#[cfg(test)]
mod confetti_and_letters;
#[cfg(test)]
mod row_transitions;
#[cfg(test)]
mod side_transitions;
#[cfg(test)]
mod chart_tests;
#[cfg(test)]
mod pager_tests;
#[cfg(test)]
mod gesture_tests;
#[cfg(test)]
mod field_window_tests;
#[cfg(test)]
mod slanted_views;
#[cfg(test)]
mod drawn_press_tests;
#[cfg(test)]
mod text_drag_tests;
#[cfg(test)]
mod waves_and_shakes;

#[cfg(test)]
mod scene_keys_tests;

#[cfg(test)]
mod first_list_change;
#[cfg(test)]
mod appearance_tests;
#[cfg(test)]
mod child_swap_tests;
#[cfg(test)]
mod layer_content_tests;
#[cfg(test)]
mod overlay_effect_tests;
#[cfg(test)]
mod code_cells_tests;
#[cfg(test)]
mod bound_code_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod census_tests;
#[cfg(test)]
mod press_tests;
#[cfg(test)]
mod spoken_tests;
#[cfg(test)]
mod reading_tests;
#[cfg(test)]
mod rich_span_tests;
#[cfg(test)]
mod access_tests;
#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod scroll_tests;

#[cfg(test)]
mod desktop_animation;

#[cfg(test)]
mod desktop_letters;

#[cfg(test)]
mod desktop_limits;
