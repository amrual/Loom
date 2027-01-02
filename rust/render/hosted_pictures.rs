use super::{HostPicture, PictureState, Resolve, same_content};
use safer_ffi::prelude::*;
use std::{cell::Cell, cmp::Reverse, collections::{HashMap, HashSet}, rc::Rc};

const KEPT_TURNS: u64 = 120;
const FADE_SECONDS: f64 = 0.2;

thread_local! { static NUMBERS: Cell<u64> = const { Cell::new(0) }; }

#[derive(Clone, Eq, Hash, PartialEq)]
struct Key {
    name: String,
    mode: String,
    size: [i64; 2],
    scale: i64,
}

struct Kept {
    session: u64,
    id: u32,
}

impl Kept {
    fn of(id: u32, stamp: u32) -> Option<Rc<Self>> {
        if super::super::loom_image_stamp(id) != stamp {
            return None;
        }
        let copy = crate::desktop::media::preserve(id);
        (copy != 0).then(|| Rc::new(Self { session: super::loom_image_session(), id: copy }))
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        crate::desktop::media::release_hosted(self.session, self.id);
    }
}

#[derive(Clone)]
struct Fade {
    old: Rc<Kept>,
    size: [f64; 2],
    start: f64,
}

struct Entry {
    number: u64,
    resolve: Resolve,
    source: u64,
    turn: u64,
    drawn: u32,
    answered: u32,
    shown: Option<(HostPicture, u32)>,
    lent: Option<(HostPicture, Rc<Kept>)>,
    fade: Option<Fade>,
    resamples: bool,
}

fn call(resolve: Resolve, key: &Key, size: [f64; 2], scale: f64, current: u32, number: u64) -> Option<HostPicture> {
    let name = char_p::Box::try_from(key.name.clone()).ok()?;
    let mode = char_p::Box::try_from(key.mode.clone()).ok()?;
    Some(resolve(name.as_ref().into(), mode.as_ref().into(), size[0], size[1], scale, current, number))
}

impl Entry {
    fn take(&mut self, answer: HostPicture, time: f64) -> HostPicture {
        match answer.state() {
            PictureState::Ready => {
                let stamp = super::super::loom_image_stamp(answer.id);
                if self.shown.is_none_or(|(shown, known)| (shown.id, known) != (answer.id, stamp)) {
                    if answer.animated && !self.resamples {
                        let old = match self.shown {
                            Some((shown, known)) if shown.id != answer.id => Kept::of(shown.id, known).map(|old| (old, shown)),
                            Some(_) => None,
                            None => self.lent.as_ref().map(|(lent, kept)| (kept.clone(), *lent)),
                        };
                        if let Some((old, picture)) = old {
                            self.fade = Some(Fade { old, size: [picture.width, picture.height], start: time });
                        }
                    }
                    self.resamples = false;
                    self.lent = None;
                    self.shown = Some((answer, stamp));
                }
            }
            PictureState::Pending | PictureState::Absent => {}
            PictureState::Failed => {
                if !self.resamples || self.lent.is_none() {
                    (self.shown, self.lent, self.fade) = (None, None, None);
                }
            }
        }
        let shown = self.shown.map(|(picture, _)| picture)
            .or_else(|| self.lent.as_ref().map(|(lent, kept)| HostPicture { id: kept.id, is_lent: true, registered: answer.registered, ..*lent }));
        let Some(mut picture) = shown else { return answer };
        if let Some(fade) = &self.fade {
            let progress = (time - fade.start) / FADE_SECONDS;
            if (0. ..1.).contains(&progress) {
                (picture.leaving, picture.leaving_width, picture.leaving_height) = (fade.old.id, fade.size[0], fade.size[1]);
                (picture.arrival, picture.arrival_rate) = (progress, 1. / FADE_SECONDS);
                picture.registered = false;
            } else {
                self.fade = None;
            }
        }
        picture
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if super::super::STORE.try_with(|_| ()).is_ok() {
            let key = Key { name: String::new(), mode: String::new(), size: [0; 2], scale: 0 };
            call(self.resolve, &key, [0.; 2], 0., 0, self.number);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Pixels(u32, u32);

impl Pixels {
    pub(super) fn of(id: u32) -> Self {
        Self(id, super::super::loom_image_stamp(id))
    }

    pub(super) fn are_shown(self) -> bool {
        self.0 == 0 || self == Self::of(self.0)
    }
}

#[derive(Default)]
pub(super) struct HostedPictures {
    entries: HashMap<Key, Entry>,
    pub(super) last: u64,
    pub(super) answered: Pixels,
}

impl HostedPictures {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask(&mut self, resolve: Resolve, name: &str, mode: &str, size: [f64; 2], scale: f64, current: u32,
                      (turn, time): (u64, f64)) -> HostPicture {
        (self.last, self.answered) = (0, Pixels::default());
        if name.is_empty() {
            return HostPicture::default();
        }
        let key = Key { name: name.to_owned(), mode: mode.to_owned(), size: size.map(|side| side.round() as i64), scale: (scale * 100.).round() as i64 };
        let number = match self.entries.get(&key) {
            Some(known) => known.number,
            None => NUMBERS.replace(NUMBERS.get() + 1) + 1,
        };
        let Some(mut answer) = call(resolve, &key, size, scale, current, number) else { return HostPicture::default() };
        answer.resolve_borrowed(size);
        (self.last, self.answered) = (number, Pixels::of(if answer.id == 0 { answer.waiting } else { answer.id }));
        let known = self.entries.get(&key).map(|known| known.source);
        if known.is_none() {
            self.entries.insert(key.clone(), Entry { number, resolve, source: 0, turn, drawn: 0, answered: 0, shown: None, lent: None, fade: None, resamples: false });
        }
        if answer.source != 0 && known != Some(answer.source) {
            let lent = if answer.state() == PictureState::Ready { None } else { self.lend(&key, answer.source) };
            if let Some(entry) = self.entries.get_mut(&key) {
                (entry.source, entry.shown, entry.lent, entry.fade, entry.resamples) = (answer.source, None, None, None, false);
                if let Some((picture, fade, resamples)) = lent {
                    (entry.lent, entry.fade, entry.resamples) = (Some(picture), fade, resamples);
                }
            }
        }
        let Some(entry) = self.entries.get_mut(&key) else { return answer };
        entry.turn = turn;
        let picture = if answer.source == 0 { answer } else { entry.take(answer, time) };
        (entry.answered, entry.drawn) = (answer.id, picture.id);
        picture
    }

    #[allow(clippy::type_complexity)]
    fn lend(&self, key: &Key, source: u64) -> Option<((HostPicture, Rc<Kept>), Option<Fade>, bool)> {
        let (donor_key, donor) = self.entries.iter()
            .filter(|(other, entry)| *other != key && entry.source == source && (entry.shown.is_some() || entry.lent.is_some())
                && same_content(&other.name, &key.name) == Some(true))
            .max_by_key(|(other, entry)| {
                let apart = other.size[0].abs_diff(key.size[0]).saturating_add(other.size[1].abs_diff(key.size[1]));
                (other.name == key.name, Reverse(apart), other.mode == key.mode, entry.number)
            })?;
        let lent = match donor.shown {
            Some((picture, stamp)) => (picture, Kept::of(picture.id, stamp)?),
            None => donor.lent.clone()?,
        };
        Some((lent, donor.fade.clone(), donor_key.scale != key.scale))
    }

    pub(super) fn stands_for(&self, id: u32, shows: impl Fn(u32) -> bool) -> bool {
        self.entries.values().any(|entry| entry.answered == id && shows(entry.drawn))
    }

    pub(super) fn keep(&mut self, turn: u64, used: &HashSet<u64>, shows: impl Fn(u32) -> bool) {
        self.entries.retain(|_, entry| {
            if used.contains(&entry.number) || entry.drawn != 0 && shows(entry.drawn) {
                entry.turn = turn;
            }
            turn.saturating_sub(entry.turn) < KEPT_TURNS
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{NamedPictures, RELATION, RESOLVE, RegisteredAsset, loom_host_page_image_versions};
    use crate::desktop::media::hosted::{loom_image_close, loom_image_create, loom_image_push};
    use crate::desktop::media::loom_image_width;
    use std::{cell::RefCell, sync::atomic::{AtomicU32, Ordering}};

    #[derive(Default)]
    struct App {
        name: String,
        answers: HashMap<String, HostPicture>,
        asked: Vec<(String, u64)>,
        released: Vec<u64>,
        closes: u32,
    }

    thread_local! { static APP: RefCell<App> = RefCell::default(); }

    extern "C" fn app(_: char_p::Raw, _: char_p::Raw, width: f64, _: f64, scale: f64, _: u32, request: u64) -> HostPicture {
        APP.with_borrow_mut(|app| {
            if scale == 0. {
                app.released.push(request);
                if app.closes != 0 {
                    loom_image_close(std::mem::take(&mut app.closes));
                }
                return HostPicture::default();
            }
            let asked = format!("{} {width}@{scale}", app.name);
            app.asked.push((asked.clone(), request));
            app.answers.get(&asked).copied().unwrap_or(HostPicture { miss: 3, source: 1, is_hosted: true, ..Default::default() })
        })
    }

    fn picture(shade: u8) -> HostPicture {
        let id = loom_image_create();
        assert!(loom_image_push(id, 2, 2, Some([shade; 16].as_slice().into())));
        HostPicture { id, width: 2., height: 2., source: 1, is_hosted: true, ..Default::default() }
    }

    fn animated(shade: u8) -> HostPicture {
        HostPicture { animated: true, ..picture(shade) }
    }

    fn empty() -> HostPicture {
        HostPicture { miss: 2, source: 1, is_hosted: true, ..Default::default() }
    }

    fn absent(source: u64) -> HostPicture {
        HostPicture { miss: 1, source, ..Default::default() }
    }

    fn answers(asked: &str, picture: HostPicture) {
        APP.with_borrow_mut(|app| app.answers.insert(asked.into(), picture));
    }

    fn named(name: &str) {
        APP.with_borrow_mut(|app| app.name = name.into());
    }

    fn released() -> Vec<u64> {
        let mut released = APP.with_borrow(|app| app.released.clone());
        released.sort_unstable();
        released
    }

    fn number(asked: &str) -> u64 {
        APP.with_borrow(|app| app.asked.iter().rfind(|(known, _)| known == asked).unwrap().1)
    }

    fn with_app(test: impl FnOnce()) {
        let _guard = super::super::super::tests::exclusive();
        APP.take();
        let relation = RELATION.replace(Some(Rc::new(|old: &str, new: &str| {
            let identity = |name: &str| name.split('@').next().unwrap_or_default().to_owned();
            Some(identity(old) == identity(new))
        })));
        test();
        RELATION.set(relation);
    }

    fn ask_as(pictures: &mut HostedPictures, name: &str, mode: &str, width: f64, scale: f64, turn: u64, time: f64) -> HostPicture {
        named(name);
        pictures.ask(app, name, mode, [width, width], scale, 0, (turn, time))
    }

    fn ask(pictures: &mut HostedPictures, name: &str, width: f64, time: f64) -> HostPicture {
        ask_as(pictures, name, "fill", width, 1., 1, time)
    }

    fn pixels(id: u32) -> Vec<u8> {
        crate::desktop::media::still::image_rgba(id).unwrap().2
    }

    #[test]
    fn a_reserved_picture_keeps_the_requested_size_until_the_pixels_arrive() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            let id = loom_image_create();
            let slot = HostPicture { id, scale: 2., borrowed: true, is_hosted: true, source: 1, miss: 3, ..Default::default() };
            answers("peer 40@1", slot);
            let waiting = ask(&mut pictures, "peer", 40., 0.);
            assert_eq!((waiting.id, waiting.state()), (id, PictureState::Pending));
            assert_eq!([waiting.width, waiting.height], [40., 40.]);
            assert_eq!(pixels(id), [0; 4]);
            assert!(loom_image_push(id, 4, 2, Some([255; 32].as_slice().into())));
            answers("peer 40@1", HostPicture { miss: 0, ..slot });
            let shown = ask(&mut pictures, "peer", 40., 1.);
            assert_eq!((shown.id, shown.state()), (id, PictureState::Ready));
            assert_eq!([shown.width, shown.height], [2., 1.]);
        });
    }

    #[test]
    fn numbers_are_unique_across_the_pictures_of_a_thread() {
        with_app(|| {
            let (mut one, mut other) = (HostedPictures::default(), HostedPictures::default());
            ask(&mut one, "peer:1", 40., 0.);
            let first = number("peer:1 40@1");
            ask(&mut one, "peer:1", 40., 0.);
            assert_eq!(number("peer:1 40@1"), first);
            ask(&mut other, "peer:1", 40., 0.);
            assert_ne!(number("peer:1 40@1"), first);
        });
    }

    #[test]
    fn only_a_picture_of_the_same_source_and_content_is_lent() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(10));
            answers("peer:2 48@1", HostPicture { miss: 3, source: 2, is_hosted: true, ..Default::default() });
            ask(&mut pictures, "peer:1", 40., 0.);
            assert_eq!(ask(&mut pictures, "peer:2", 40., 0.).id, 0);
            assert_eq!(ask(&mut pictures, "peer:1@large", 40., 0.).state(), PictureState::Ready);
            answers("peer:1 48@1", HostPicture { miss: 3, source: 2, is_hosted: true, ..Default::default() });
            assert_eq!(ask(&mut pictures, "peer:1", 48., 0.).id, 0);
        });
    }

    #[test]
    fn the_lent_picture_is_of_the_same_name_else_the_nearest_size_else_the_same_mode_else_the_newest() {
        with_app(|| {
            let lent = |donors: &[(&str, f64, &str, u8)], name: &str, width: f64| {
                let mut pictures = HostedPictures::default();
                for &(name, width, mode, shade) in donors {
                    answers(&format!("{name} {width}@1"), picture(shade));
                    ask_as(&mut pictures, name, mode, width, 1., 1, 0.);
                }
                APP.with_borrow_mut(|app| app.answers.clear());
                let shown = ask(&mut pictures, name, width, 0.);
                assert!(shown.is_lent);
                pixels(shown.id)[0]
            };
            assert_eq!(lent(&[("peer:1", 40., "fill", 1), ("peer:1@large", 48., "fill", 2)], "peer:1", 48.), 1);
            assert_eq!(lent(&[("peer:1@a", 40., "fill", 1), ("peer:1@b", 48., "fit", 2)], "peer:1@c", 50.), 2);
            assert_eq!(lent(&[("peer:1@a", 40., "fill", 1), ("peer:1@b", 40., "fit", 2)], "peer:1@c", 40.), 1);
            assert_eq!(lent(&[("peer:1@a", 40., "fill", 1), ("peer:1@b", 40., "fill", 2)], "peer:1@c", 40.), 2);
        });
    }

    #[test]
    fn a_late_answer_takes_the_place_of_the_slot_and_of_the_lent_picture() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            let slot = HostPicture { miss: 3, ..picture(0) };
            answers("peer:1 40@1", slot);
            assert!(ask(&mut pictures, "peer:1", 40., 0.) == slot);
            answers("peer:1 40@1", picture(1));
            assert_eq!(pixels(ask(&mut pictures, "peer:1", 40., 0.).id)[0], 1);
            let waiting = ask(&mut pictures, "peer:1", 48., 0.);
            assert!(waiting.is_lent);
            assert!(pictures.stands_for(0, |id| id == waiting.id));
            assert!(!pictures.stands_for(0, |_| false));
            answers("peer:1 48@1", picture(2));
            let shown = ask(&mut pictures, "peer:1", 48., 0.);
            assert_eq!((shown.is_lent, pixels(shown.id)[0]), (false, 2));
            assert_eq!(loom_image_width(waiting.id), 0);
        });
    }

    #[test]
    fn the_same_picture_twice_starts_no_fade() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            let shown = animated(1);
            answers("peer:1 40@1", shown);
            for time in [0., 0.1] {
                assert_eq!(ask(&mut pictures, "peer:1", 40., time).leaving, 0);
            }
        });
    }

    #[test]
    fn an_empty_answer_takes_the_picture_away() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(1));
            ask(&mut pictures, "peer:1", 40., 0.);
            assert!(ask(&mut pictures, "peer:1@large", 40., 0.).is_lent);
            for name in ["peer:1", "peer:1@large"] {
                answers(&format!("{name} 40@1"), empty());
                assert!(ask(&mut pictures, name, 40., 0.) == empty(), "{name}");
            }
        });
    }

    #[test]
    fn an_empty_or_animated_answer_for_another_scale_keeps_or_replaces_the_lent_picture_at_once() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(1));
            ask(&mut pictures, "peer:1", 40., 0.);
            answers("peer:1 40@2", empty());
            for _ in 0..2 {
                assert!(ask_as(&mut pictures, "peer:1", "fill", 40., 2., 1, 0.).is_lent);
            }
            answers("peer:1 40@2", animated(2));
            let shown = ask_as(&mut pictures, "peer:1", "fill", 40., 2., 1, 0.);
            assert_eq!((shown.is_lent, shown.leaving), (false, 0));
            answers("peer:1 40@2", empty());
            assert!(ask_as(&mut pictures, "peer:1", "fill", 40., 2., 1, 0.) == empty());
        });
    }

    #[test]
    fn only_an_animated_picture_over_a_shown_one_fades_evenly_for_a_fifth_of_a_second() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", animated(1));
            assert_eq!(ask(&mut pictures, "peer:1", 40., 0.).leaving, 0);
            answers("peer:1 40@1", picture(2));
            assert_eq!(ask(&mut pictures, "peer:1", 40., 0.).leaving, 0);
            let old = APP.with_borrow(|app| app.answers["peer:1 40@1"]);
            answers("peer:1 40@1", animated(3));
            let started = ask(&mut pictures, "peer:1", 40., 1.);
            assert_eq!((started.arrival, started.arrival_rate, started.leaving_width), (0., 5., 2.));
            assert_eq!(pixels(started.leaving), pixels(old.id));
            assert!((ask(&mut pictures, "peer:1", 40., 1.1).arrival - 0.5).abs() < 1e-9);
            let ended = ask(&mut pictures, "peer:1", 40., 1.3);
            assert_eq!(ended.leaving, 0);
            assert_eq!(loom_image_width(started.leaving), 0);
            let lent = ask(&mut pictures, "peer:1@large", 40., 2.);
            answers("peer:1@large 40@1", animated(4));
            let next = ask(&mut pictures, "peer:1@large", 40., 2.);
            assert_eq!((pixels(next.leaving), next.arrival), (pixels(lent.id), 0.));
        });
    }

    #[test]
    fn a_running_fade_outlives_a_plain_picture_and_a_new_scale_or_size_but_not_another_animated_one() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(1));
            ask(&mut pictures, "peer:1", 40., 0.);
            answers("peer:1 40@1", animated(2));
            let fading = ask(&mut pictures, "peer:1", 40., 0.);
            for (width, scale, next) in [(48., 1., picture(3)), (40., 2., animated(3))] {
                let waiting = ask_as(&mut pictures, "peer:1", "fill", width, scale, 1, 0.1);
                assert_eq!((waiting.is_lent, pixels(waiting.leaving)), (true, pixels(fading.leaving)));
                answers(&format!("peer:1 {width}@{scale}"), next);
                let shown = ask_as(&mut pictures, "peer:1", "fill", width, scale, 1, 0.1);
                assert_eq!((shown.is_lent, pixels(shown.leaving)), (false, pixels(fading.leaving)));
            }
            answers("peer:1 40@1", picture(4));
            assert_eq!(pixels(ask(&mut pictures, "peer:1", 40., 0.1).leaving), pixels(fading.leaving));
            let next = animated(5);
            let before = APP.with_borrow(|app| app.answers["peer:1 40@1"]);
            answers("peer:1 40@1", next);
            let again = ask(&mut pictures, "peer:1", 40., 0.1);
            assert_eq!((pixels(again.leaving), again.arrival), (pixels(before.id), 0.));
        });
    }

    #[test]
    fn a_request_is_let_go_once_after_120_turns_without_use_and_not_while_it_is_shown() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            let shown = picture(1);
            answers("peer:1 40@1", shown);
            ask(&mut pictures, "peer:1", 40., 0.);
            ask(&mut pictures, "peer:2", 40., 0.);
            let numbers = [number("peer:1 40@1"), number("peer:2 40@1")];
            for turn in 1..=120 {
                pictures.keep(turn, &HashSet::new(), |id| id == shown.id);
            }
            assert_eq!(released(), Vec::<u64>::new());
            pictures.keep(121, &HashSet::new(), |id| id == shown.id);
            assert_eq!(released(), [numbers[1]]);
            pictures.keep(239, &HashSet::new(), |_| false);
            assert_eq!(released(), [numbers[1]]);
            pictures.keep(241, &HashSet::new(), |_| false);
            pictures.keep(500, &HashSet::new(), |_| false);
            drop(pictures);
            assert_eq!(released(), numbers);
        });
    }

    #[test]
    fn every_request_is_let_go_once_when_the_pictures_go_away() {
        with_app(|| {
            let mut pictures = NamedPictures::default();
            let previous = RESOLVE.replace(Some(app));
            answers("peer:1 40@1", picture(1));
            answers("peer:2 40@1", empty());
            for name in ["peer:1", "peer:2", "peer:3", "plain"] {
                if name == "plain" {
                    answers("plain 40@1", HostPicture { miss: 1, ..Default::default() });
                }
                named(name);
                pictures.slot(name, "fill", 40., 40., 1., 0., 0);
            }
            answers("peer:1 40@1", HostPicture { source: 2, ..picture(2) });
            named("peer:1");
            pictures.hosted.borrow_mut().ask(app, "peer:1", "fill", [40.; 2], 1., 0, (1, 0.));
            assert_eq!(released(), Vec::<u64>::new());
            let mut numbers = ["peer:1 40@1", "peer:2 40@1", "peer:3 40@1", "plain 40@1"].map(number);
            numbers.sort_unstable();
            drop(pictures);
            RESOLVE.set(previous);
            assert_eq!(released(), numbers);
        });
    }

    #[test]
    fn a_picture_of_a_page_asks_under_the_numbers_of_the_page_and_lets_none_go() {
        with_app(|| {
            let mut page = NamedPictures::default();
            let previous = RESOLVE.replace(Some(app));
            named("peer:1");
            page.slot("peer:1", "fill", 40., 40., 1., 0., 0);
            let mut copy = NamedPictures::default();
            copy.borrow_hosted(&page);
            copy.slot("peer:1", "fill", 40., 40., 1., 0., 0);
            drop(copy);
            assert_eq!(released(), Vec::<u64>::new());
            let asked: Vec<u64> = APP.with_borrow(|app| app.asked.iter().map(|(_, number)| *number).collect());
            assert_eq!(asked, [asked[0]; 2]);
            drop(page);
            RESOLVE.set(previous);
            assert_eq!(released(), [asked[0]]);
        });
    }

    #[test]
    fn a_lent_picture_stays_after_the_request_it_came_from_is_let_go() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            let donor = picture(7);
            answers("peer:1 40@1", donor);
            ask(&mut pictures, "peer:1", 40., 0.);
            let number = number("peer:1 40@1");
            let lent = ask(&mut pictures, "peer:1", 48., 0.);
            ask_as(&mut pictures, "peer:1", "fill", 48., 1., 200, 0.);
            pictures.keep(200, &HashSet::new(), |_| false);
            assert_eq!(released(), [number]);
            loom_image_close(donor.id);
            assert_eq!(pixels(lent.id)[0], 7);
            drop(pictures);
            assert_eq!(loom_image_width(lent.id), 0);
        });
    }

    #[test]
    fn a_pending_picture_without_an_image_keeps_one_number_and_is_let_go_once() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            for (turn, source) in (0..200).zip([0, 1].iter().cycle()) {
                answers("peer:1 40@1", absent(*source));
                ask_as(&mut pictures, "peer:1", "fill", 40., 1., turn, 0.);
                pictures.keep(turn, &HashSet::new(), |_| false);
            }
            let number = number("peer:1 40@1");
            assert!(APP.with_borrow(|app| app.asked.iter().all(|(_, known)| *known == number)));
            pictures.keep(318, &HashSet::new(), |_| true);
            assert_eq!(released(), Vec::<u64>::new());
            pictures.keep(437, &HashSet::from([number]), |_| false);
            assert_eq!(released(), Vec::<u64>::new());
            pictures.keep(557, &HashSet::new(), |_| false);
            drop(pictures);
            assert_eq!(released(), [number]);
        });
    }

    #[test]
    fn a_waiting_answer_without_an_image_shows_the_lent_picture_and_an_answer_without_a_source_is_left_alone() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(1));
            ask(&mut pictures, "peer:1", 40., 0.);
            answers("peer:1 48@1", absent(1));
            for _ in 0..2 {
                assert!(ask(&mut pictures, "peer:1", 48., 0.).is_lent);
            }
            answers("peer:1 48@1", absent(0));
            assert!(ask(&mut pictures, "peer:1", 48., 0.) == absent(0));
            answers("peer:1 56@1", absent(0));
            assert!(ask(&mut pictures, "peer:1", 56., 0.) == absent(0));
        });
    }

    #[test]
    fn a_new_source_shows_and_borrows_nothing_of_the_old_one() {
        with_app(|| {
            let mut pictures = HostedPictures::default();
            answers("peer:1 40@1", picture(1));
            ask(&mut pictures, "peer:1", 40., 0.);
            let waiting = HostPicture { miss: 3, source: 2, is_hosted: true, ..Default::default() };
            for width in [40, 48] {
                answers(&format!("peer:1 {width}@1"), waiting);
                assert!(ask(&mut pictures, "peer:1", f64::from(width), 0.) == waiting, "{width}");
            }
        });
    }

    #[test]
    fn the_app_may_close_an_image_while_a_request_is_let_go() {
        with_app(|| {
            let owed = || {
                let id = picture(1).id;
                APP.with_borrow_mut(|app| app.closes = id);
                id
            };
            let previous = RESOLVE.replace(Some(app));
            let pictures = RefCell::new(NamedPictures::default());
            for turn in [200, 0] {
                named("peer:1");
                pictures.borrow_mut().slot("peer:1", "fill", 40., 40., 1., 0., 0);
                let id = owed();
                if turn != 0 {
                    let mut pictures = pictures.borrow_mut();
                    pictures.begin_slots();
                    pictures.asked.clear();
                    pictures.hosted.borrow_mut().keep(turn, &HashSet::new(), |_| false);
                    assert_eq!(loom_image_width(id), 0);
                } else {
                    drop(pictures.take());
                    assert_eq!(loom_image_width(id), 0);
                }
            }
            RESOLVE.set(previous);
            assert_eq!(released().len(), 2);
        });
    }

    #[test]
    fn a_thread_that_ends_with_requests_lets_them_go_while_its_images_are_there() {
        static LET_GO: AtomicU32 = AtomicU32::new(0);
        extern "C" fn closing(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, scale: f64, _: u32, _: u64) -> HostPicture {
            if scale == 0. {
                let id = loom_image_create();
                loom_image_close(id);
                LET_GO.fetch_add(1, Ordering::Relaxed);
            }
            HostPicture::default()
        }
        thread_local! { static PAGE: RefCell<NamedPictures> = RefCell::default(); }
        let _guard = super::super::super::tests::exclusive();
        std::thread::spawn(|| PAGE.with_borrow_mut(|page| {
            loom_image_close(loom_image_create());
            page.hosted.borrow_mut().ask(closing, "peer:1", "fill", [40.; 2], 1., 0, (0, 0.));
        })).join().unwrap();
        assert!(LET_GO.load(Ordering::Relaxed) <= 1);
    }

    #[test]
    fn an_arrival_asks_only_for_the_picture_whose_pixels_came() {
        with_app(|| {
            extern "C" fn version(_: char_p::Raw) -> RegisteredAsset { RegisteredAsset { version: u64::MAX, handle: 0 } }
            let previous = RESOLVE.replace(Some(app));
            loom_host_page_image_versions(Some(version));
            for (slot, lends) in [(false, false), (false, true), (true, false)] {
                APP.take();
                let mut pictures = NamedPictures::default();
                pictures.session = super::super::loom_image_session();
                named("peer");
                if lends {
                    answers("peer 9@1", HostPicture { registered: true, ..picture(9) });
                    pictures.request("peer", "fill", [9.; 2], 1., 0, slot).unwrap();
                }
                let sides = [40., 41., 42.];
                let waiting = sides.map(|side| {
                    let answer = HostPicture { miss: 3, registered: true, ..picture(0) };
                    answers(&format!("peer {side}@1"), answer);
                    answer
                });
                let all = |pictures: &mut NamedPictures| sides.map(|side| pictures.request("peer", "fill", [side; 2], 1., 0, slot).unwrap().answer);
                assert!(all(&mut pictures).iter().all(|answer| answer.is_lent == lends));
                let asked = || APP.with_borrow_mut(|app| std::mem::take(&mut app.asked)).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
                pictures.has_arrived();
                asked();
                assert!(!pictures.has_arrived());
                assert!(loom_image_push(waiting[1].id, 2, 2, Some([7; 16].as_slice().into())));
                answers("peer 41@1", HostPicture { miss: 0, ..waiting[1] });
                assert!(pictures.has_arrived());
                let shown = all(&mut pictures);
                assert_eq!(asked(), ["peer 41@1"], "slot {slot} lends {lends}");
                assert_eq!(shown.map(|answer| answer.id == waiting[1].id), [false, true, false]);
                assert!(!pictures.has_arrived());
                assert_eq!(asked(), [""; 0]);
            }
            loom_host_page_image_versions(None);
            RESOLVE.set(previous);
        });
    }

    #[test]
    fn an_empty_slot_asks_again_when_the_picture_it_waits_for_comes() {
        with_app(|| {
            let previous = RESOLVE.replace(Some(app));
            let mut pictures = NamedPictures::default();
            pictures.session = super::super::loom_image_session();
            named("peer");
            let waiting = loom_image_create();
            answers("peer 40@1", HostPicture { waiting, ..absent(1) });
            let ask = |pictures: &mut NamedPictures| pictures.request("peer", "fill", [40.; 2], 1., 0, true).unwrap().answer;
            let calls = || APP.with_borrow(|app| app.asked.len());
            assert_eq!(ask(&mut pictures).state(), PictureState::Absent);
            assert!(!pictures.has_arrived());
            pictures.begin_slots();
            let before = calls();
            assert_eq!(ask(&mut pictures).state(), PictureState::Absent);
            assert_eq!(calls(), before);
            assert!(!pictures.has_arrived());
            pictures.begin_slots();
            assert!(loom_image_push(waiting, 2, 2, Some([7; 16].as_slice().into())));
            answers("peer 40@1", HostPicture { id: waiting, width: 2., height: 2., source: 1, is_hosted: true, ..Default::default() });
            assert_eq!(ask(&mut pictures).id, waiting);
            RESOLVE.set(previous);
        });
    }

    #[test]
    fn an_unchanged_page_asks_for_a_hosted_picture_no_more_often_than_before() {
        with_app(|| {
            extern "C" fn version(_: char_p::Raw) -> RegisteredAsset { RegisteredAsset { version: u64::MAX, handle: 0 } }
            let previous = RESOLVE.replace(Some(app));
            loom_host_page_image_versions(Some(version));
            let calls = || APP.with_borrow(|app| app.asked.len());
            let slot = HostPicture { miss: 3, registered: true, ..picture(0) };
            for (first, answer, per_check) in [(None, HostPicture { registered: true, ..picture(1) }, 0), (Some(picture(2)), slot, 0), (None, picture(3), 1)] {
                APP.take();
                let mut pictures = NamedPictures::default();
                pictures.session = super::super::loom_image_session();
                named("peer:1");
                let width = if let Some(first) = first {
                    answers("peer:1 40@1", first);
                    pictures.request("peer:1", "fill", [40.; 2], 1., 0, false).unwrap();
                    48.
                } else {
                    40.
                };
                answers(&format!("peer:1 {width}@1"), answer);
                let request = pictures.request("peer:1", "fill", [width; 2], 1., 0, false).unwrap();
                assert_eq!(request.answer.is_lent, first.is_some());
                pictures.asked.retain(|_, known| Rc::ptr_eq(known, &request));
                pictures.has_arrived();
                let before = calls();
                for _ in 0..50 {
                    assert!(!pictures.has_arrived());
                }
                assert_eq!(calls() - before, 50 * per_check, "{width} {per_check}");
            }
            loom_host_page_image_versions(None);
            RESOLVE.set(previous);
        });
    }
}
