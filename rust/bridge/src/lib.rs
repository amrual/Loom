#![deny(unsafe_code)]

mod asset_values;
mod audio;
mod border;
mod code_editor;
mod compiler;
mod context;
#[cfg(target_os = "macos")]
mod core_text;
mod labels;
mod language_server;
mod mac_display;
pub mod scene_files;
mod markdown;
mod sounds;
pub use loom_audio_mixer::{Card, Renderer};
pub use sounds::{set_sound_card, sound_card_lost};
mod page;
pub use loom_runtime::{
    controls::{
        Point,
        caret_places::{CaretPlaces, GlyphEdges, Letter},
        paging::Fling,
        pointer::PressTravel,
        typing::{Row, Rows},
    },
    identity::InstanceId,
};
pub use page::{
    Hosted, PageFonts, PageStyle, PageText, PageTexts, PlaybackPace, TypingHost, effect_seen, letters_arrived,
    letters_measured, media_played, page_fonts, page_presented, page_shown, page_wait, picture_shown, settling_edge, with_page_surface, shows_edit_menu,
    PageLetter, PageLetters, PageLine, PagePoint, PageSpots, PointedLink, set_dictionary, set_page_spots, set_page_texts, set_text_queries, set_typing_host, wake_for_every_frame, window_finger, window_pointer, window_scroll,
    Ground, Held, Holder, Offer, Pointer, Roll, Slot, Stand, Step, ask_hits, declines_press, holds_slot, inner_slots, keeps_wheel, place_spoken, scroll_places,
    with_detached_page, with_page_snapshot, with_painted_page, with_presented_page,
};
pub use page::commands;
pub use page::set_bare_fields;
pub use page::spelling::{Spelled, spell_page};
pub use page::program::{
    CallKind, Opening, PageCall, SpokenItem, View, act_on_spoken, ask_children, ask_page, command_page, focus_call, forget_focus_call, input_page, menu_rows, open_page, page_calls, seat_page, selected_identities, selected_text, set_page_pictures, spoken_items, stirs, take_packet, tell_page_host, unseat_page, with_page,
};
pub use loom_motion::{Point as MenuPoint, Rect as MenuRect, Size as MenuSize, menu as menu_places};
pub use loom_runtime::controls::{capture_hint, edit_menu, field_speech, keyboard::{self, KeyChord}, menu::{MenuKey, UnicodeMenuText}, menu_stack as menu_levels, submenu};
pub use loom_runtime::{
    access::{Allowed, spoken_word}, display::{Sign, Theme}, environment::Environment, host::{Kind as FunctionKind, NamedBinding, TextStyles}, layout::{box_model::Size, tree::Kind as ElementKind}, model::{Frame, Trust},
    page::{Page, Snapshot}, session::Input,
};
mod pixels;
mod reels;
mod signatures;
mod split;
mod shader;
mod spelling;
pub use audio::open_sounds;
pub use loom_spelling::{Surroundings, SystemChecker, report as spelling_report};
pub use spelling::open_speller;
mod text_editor;
mod text_morph;
mod text_tools;
mod wire_bytes;
mod svg;
mod vectors;

#[doc(hidden)]
pub use border::{answer, answer_into, loom_bridge_free, loom_page_advance, loom_page_open, physics_2d_kernels, physics_kernels};
#[doc(hidden)]
pub use border::{loom_page_accessibility_action, loom_bridge_read, loom_page_answer, loom_page_input, loom_page_motion, loom_page_observe, loom_page_open_hosted};
pub use page::pointer_lock::{PointerCaptureHost, pointer_lock, set_pointer_capture};
pub use page::press_pass::{passed_press, set_press_wake, take_passed_press};

use std::{
    any::Any,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::{
        Arc, LazyLock, PoisonError, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

type Kept = HashMap<u64, Arc<dyn Any + Send + Sync>, BuildHasherDefault<NumberHasher>>;

#[derive(Default)]
struct NumberHasher(u64);

impl Hasher for NumberHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_u64(byte.into()));
    }

    fn write_u64(&mut self, number: u64) {
        self.0 = (self.0.rotate_left(8) ^ number).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

static KEPT: LazyLock<RwLock<Kept>> = LazyLock::new(RwLock::default);
static LAST: AtomicU64 = AtomicU64::new(0);

const DONE: u32 = 0;
const REFUSED: u32 = 1;
const FAILED: u32 = 2;

const REFUSED_ANSWER: LoomBridgeAnswer = LoomBridgeAnswer::empty(REFUSED);
const FAILED_ANSWER: LoomBridgeAnswer = LoomBridgeAnswer::empty(FAILED);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoomBridgeAnswer {
    pub id: u64,
    length: usize,
    pub state: u32,
    pub reason: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomPageOpening {
    pub answer: LoomBridgeAnswer,
    pub facts: u32,
    pub refusal: LoomBridgeAnswer,
    pub lazy_margin: f64,
}

impl LoomPageOpening {
    const fn without_page(answer: LoomBridgeAnswer) -> Self {
        Self { answer, facts: 0, refusal: LoomBridgeAnswer::empty(DONE), lazy_margin: -1.0 }
    }
}

impl LoomBridgeAnswer {
    pub(crate) const fn empty(state: u32) -> Self {
        Self {
            id: 0,
            length: 0,
            state,
            reason: 0,
        }
    }
}

pub fn keep<T: Any + Send + Sync>(
    length: impl FnOnce(&T) -> usize,
    work: impl FnOnce() -> Option<T>,
) -> LoomBridgeAnswer {
    let Some(value) = work() else {
        return REFUSED_ANSWER;
    };
    let length = length(&value);
    keep_shared(Arc::new(value), length)
}

fn keep_shared(value: Arc<dyn Any + Send + Sync>, length: usize) -> LoomBridgeAnswer {
    let id = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let mut kept = KEPT.write().unwrap_or_else(PoisonError::into_inner);
    kept.insert(id, value);
    LoomBridgeAnswer {
        id,
        length,
        state: DONE,
        reason: 0,
    }
}

pub fn bytes(work: impl FnOnce() -> Option<Vec<u8>>) -> LoomBridgeAnswer {
    keep(Vec::len, work)
}

pub fn is_kept(id: u64) -> bool {
    KEPT.read().unwrap_or_else(PoisonError::into_inner).contains_key(&id)
}

fn held(id: u64) -> Option<Arc<dyn Any + Send + Sync>> {
    KEPT.read().unwrap_or_else(PoisonError::into_inner).get(&id).cloned()
}

pub fn find<T: Any + Send + Sync>(id: u64) -> Option<Arc<T>> {
    if page::host::is_fast_id(id) {
        return page::host::find_fast_request(id)?.downcast().ok();
    }
    held(id)?.downcast().ok()
}

/// The registry is open again before `work` runs: `work` may find, keep and free other objects.
pub(crate) fn with<T: Any, R>(id: u64, work: impl FnOnce(&T) -> R) -> Option<R> {
    held(id)?.downcast_ref().map(work)
}

fn read(bytes: &[u8], buffer: &mut [u8]) -> bool {
    let is_whole = buffer.len() == bytes.len();
    if is_whole {
        buffer.copy_from_slice(bytes);
    }
    is_whole
}

#[cfg(test)]
fn read_numbers(bytes: &[u8], buffer: &mut [u32]) -> bool {
    let (words, _) = bytes.as_chunks::<4>();
    let is_whole = buffer.len() == words.len();
    if is_whole {
        for (number, word) in buffer.iter_mut().zip(words) {
            *number = u32::from_le_bytes(*word);
        }
    }
    is_whole
}

fn free(id: u64) -> bool {
    let freed = KEPT
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
    if freed.is_some() {
        page::pointer_lock::release_page(id);
    }
    freed.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_never_given_twice() {
        let made = bytes(|| Some(vec![1, 2, 3]));
        assert_eq!((made.length, made.state), (3, DONE));
        assert!(free(made.id));
        assert!(!free(made.id));
        assert_ne!(bytes(|| Some(vec![])).id, made.id);
    }

    #[test]
    fn a_refusal_keeps_nothing() {
        let refused = bytes(|| None);
        assert_eq!((refused.id, refused.length, refused.state), (0, 0, REFUSED));
        assert!(!free(0));
    }

    #[test]
    fn an_object_is_found_by_its_own_type_until_it_is_freed() {
        let made = keep(|_| 0, || Some(String::from("kept")));
        let held = find::<String>(made.id).unwrap();
        assert!(find::<Vec<u8>>(made.id).is_none());
        assert!(free(made.id));
        assert!(find::<String>(made.id).is_none());
        assert_eq!(*held, "kept");
    }

    #[test]
    fn work_on_an_object_leaves_the_registry_open_for_other_threads() {
        let made = keep(|_| 0, || Some(String::from("kept")));
        let (done, waited) = std::sync::mpsc::channel();
        let (seen, thread) = with(made.id, |held: &String| {
            let id = made.id;
            let thread = std::thread::spawn(move || {
                let other = bytes(|| Some(vec![1]));
                let _ = done.send((free(other.id), free(id)));
            });
            let answer = waited.recv_timeout(std::time::Duration::from_secs(20));
            ((answer, held.clone()), thread)
        })
        .unwrap();
        thread.join().unwrap();
        assert_eq!(seen, (Ok((true, true)), "kept".into()));
        assert!(!is_kept(made.id));
    }
}

mod prelude_cache;
mod picture;
pub use picture::{VectorPlacement, with_decoded_picture};

mod picture_layer;
pub use picture_layer::Rect as PictureRect;
mod clock;
pub use clock::{FiniteTrack, continue_window_track, window_track};
mod scroll;
mod menu;
mod menu_stack;
mod find_text;
mod flight;
pub use flight::drop_look;
mod access;
mod navigation;
mod gltf;
