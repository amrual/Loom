use super::{
    host::Asker,
    input::packet,
    library::{self, Library},
    *,
};
use loom_runtime::{
    access::{Role, Told},
    binary::{DecodeProfile, StateSlot, read_state_table},
    controls::field_speech::FieldSpeech,
    environment::Environment,
    layout::page::ImageItem,
    host::{Effect, LibraryCall, LibraryHost},
    session::OpenError,
};
use std::sync::{Arc, OnceLock};

type PagePictures = fn(ImageItem<'_>, &Session<'_>) -> Size;
type PageIcons = fn(&str) -> Option<Size>;

static PICTURES: OnceLock<(PagePictures, PageIcons)> = OnceLock::new();

pub fn set_page_pictures(pictures: PagePictures, icons: PageIcons) {
    let _ = PICTURES.set((pictures, icons));
}

pub(super) fn pictures() -> Option<PagePictures> {
    PICTURES.get().map(|hooks| hooks.0)
}

pub(super) fn icons() -> Option<PageIcons> {
    PICTURES.get().map(|hooks| hooks.1)
}

pub(super) enum Asked<'a> {
    Packet(&'a [u8]),
    Tree(Input<'a>),
}

impl Asked<'_> {
    pub(super) fn read<T>(self, work: impl FnOnce(Input<'_>) -> Option<T>) -> Option<T> {
        match self {
            Self::Packet(bytes) => packet(bytes, work),
            Self::Tree(root) => work(root),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub size: [f64; 2],
    pub scale: f64,
    pub now: f64,
    pub is_dark: bool,
    pub is_right_to_left: bool,
    pub is_fixture: bool,
    pub is_capturing: bool,
    pub is_active: bool,
    pub is_key: bool,
    pub reduces_transparency: bool,
    pub blurs: bool,
    pub is_spoken: bool,
    pub reduces_motion: bool,
    pub forbids_selection: bool,
}

impl View {
    pub fn with<T>(&self, work: impl FnOnce(Input<'_>) -> T) -> T {
        const RIGHT_TO_LEFT: i64 = 2;
        const REDUCES_MOTION: i64 = 4;
        const SPOKEN: i64 = 8;
        const LOOKS_AHEAD: i64 = 16;
        const REDUCES_TRANSPARENCY: i64 = 32;
        const NOT_KEY: i64 = 64;
        const RESTS: i64 = 256;
        const APP_ACTIVE: i64 = 512;
        const RENDERS_FRAMES: i64 = 4096;
        const NO_BLUR: i64 = 1 << 16;
        const CAPTURES: i64 = 1 << 18;
        const DRAWS_EFFECTS: i64 = 1 << 22;
        const BEHIND: i64 = 1 << 26;
        const FORBIDS_SELECTION: i64 = 1 << 29;
        const GUARDS_PRIVATE: i64 = 1 << 30;
        const SHOWN: i64 = LOOKS_AHEAD | RENDERS_FRAMES | DRAWS_EFFECTS | GUARDS_PRIVATE;
        let told = [
            (self.is_dark, 1),
            (self.is_right_to_left, RIGHT_TO_LEFT),
            (self.reduces_motion, REDUCES_MOTION),
            (self.is_spoken, SPOKEN),
            (self.is_fixture, RESTS),
            (self.is_capturing, CAPTURES),
            (self.is_active, APP_ACTIVE),
            (!self.is_key, NOT_KEY),
            (!self.is_key, BEHIND),
            (self.reduces_transparency, REDUCES_TRANSPARENCY),
            (!self.blurs, NO_BLUR),
            (self.forbids_selection, FORBIDS_SELECTION),
        ];
        let flags = told.iter().filter(|(is_on, _)| *is_on).fold(SHOWN, |flags, (_, flag)| flags | flag);
        let [width, height] = self.size.map(Input::Double);
        work(Input::List(&[
            width,
            height,
            Input::Double(self.now),
            Input::Double(1.),
            Input::Double(self.scale),
            Input::Int(flags),
            Input::Null,
            Input::Int(1),
            Input::Bool(true),
            Input::Null,
            Input::List(&[]),
            Input::List(&[Input::Double(8.), Input::Bool(false), Input::Bool(true)]),
            Input::Null,
        ]))
    }
}

pub struct Opening<'a> {
    pub bytes: &'a [u8],
    pub trust: Trust,
    pub state: &'a [(&'a str, Input<'a>)],
    pub functions: &'a [NamedBinding<'a, 'static>],
    pub environment: Environment<'static>,
    pub view: View,
    pub sounds: Option<Option<u64>>,
    pub fonts: &'a [(String, f64, f64)],
}

struct Sounding {
    host: Arc<dyn LibraryHost>,
    library: Arc<Library>,
}

impl LibraryHost for Sounding {
    fn allows_missing_actions(&self) -> bool {
        self.host.allows_missing_actions()
    }

    fn prepare_row(&self, node: u32, row: u64, key: Value, item: Value, values: Values<'_>) -> Result<(), loom_runtime::values::Error> {
        self.host.prepare_row(node, row, key, item, values)
    }

    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<(), loom_runtime::values::Error> {
        match self.library.sound().filter(|_| name.starts_with("audio.")) {
            Some(seat) => seat.answer(name, args, call),
            None => self.host.resolve(name, args, call),
        }
    }

    fn standard(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<(), loom_runtime::values::Error> {
        self.host.standard(name, args, call)
    }

    fn perform(&self, name: &str, args: &[Value], values: Values<'_>) -> bool {
        self.library.sound().is_some_and(|seat| seat.perform(name, args, values)) || self.host.perform(name, args, values)
    }

    fn builtin(&self, opcode: u8, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<(), loom_runtime::values::Error> {
        self.host.builtin(opcode, args, call)
    }
}

extern "C" fn unanswered(_: u64, _: u32, _: u64, _: usize) {}

fn slots(bytes: &[u8], trust: Trust) -> Result<Vec<String>, String> {
    let profile = if trust == Trust::App { DecodeProfile::Bundled } else { DecodeProfile::Standard };
    let table = read_state_table(bytes, profile).map_err(|error| format!("{error:?}"))?;
    let name = |slot: &StateSlot| table.constants.string(slot.name).unwrap_or_default().to_owned();
    Ok(table.slots.iter().map(name).collect())
}

fn place(slots: &[String], name: &str) -> Result<SlotId, String> {
    let at = slots.iter().position(|slot| slot == name).ok_or_else(|| format!("unknown state {name}"))?;
    Ok(SlotId(at.try_into().map_err(|_| "too many states")?))
}

pub fn open_page(opening: Opening<'_>) -> Result<(u64, Vec<String>), String> {
    let Opening { bytes, trust, state, functions, environment, view, sounds, fonts } = opening;
    let slots = slots(bytes, trust)?;
    let initial = state.iter().map(|&(name, value)| Ok((place(&slots, name)?, value))).collect::<Result<Vec<_>, String>>()?;
    let surface = view.with(surface).ok_or("the size of the page is wrong")?;
    let asker = Asker::new(0, unanswered);
    let library = Library::hosted(asker, true).with_drawn_texts(true).with_own_pictures();
    let library = Arc::new(match sounds {
        Some(files) => library.with_sound_files(trust, files),
        None => library.with_sound(trust),
    });
    let rows = fonts.iter().map(|(name, size, weight)| {
        [Input::Text(name), Input::Double(*size), Input::Double(*weight), Input::Text(""), Input::Bool(false), Input::Text("")]
    });
    let fonts = rows.flatten().collect::<Vec<_>>();
    let none = Input::List(&[]);
    library.set_fonts(Input::List(&[Input::List(&fonts), none, none, none])).ok_or("the fonts of the theme are wrong")?;
    let environment = environment.over_library_host(|host| Arc::new(Sounding { host, library: library.clone() }));
    let mut metrics = Measurements {
        hosted: Some(Hosted { library: Some(library.clone()), ..Hosted::new(asker, true) }),
        ..Default::default()
    };
    let page = Page::prepare_program(bytes, trust, &initial, functions, environment, surface, &mut metrics);
    let mut page = page.map_err(|error| match error {
        OpenError::Runtime(loom_runtime::values::Error::Limit(limit)) => limit.to_owned(),
        error => format!("{error:?}"),
    })?;
    if metrics.missing {
        return Err("a text or a picture was not measured".into());
    }
    page.set_hosts_text();
    let mut live = LivePage::boxed(page, surface, metrics, library);
    live.calls = Some(Vec::new());
    hear(&mut live);
    Ok((keep(|_: &PageHandle| 0, || Some(Mutex::new(Some(live)))).id, slots))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CallKind {
    Event,
    Action,
    Source { slot: u32, generation: u64 },
    Async { request: u64, branch: u8 },
}

pub struct PageCall {
    pub kind: CallKind,
    pub name: String,
    arguments: Vec<u8>,
}

impl PageCall {
    pub fn with<T>(&self, work: impl FnOnce(&[Input<'_>]) -> T) -> Option<T> {
        packet(&self.arguments, |arguments| Some(work(list(arguments)?)))
    }
}

pub(super) fn hear(live: &mut LivePage) {
    let Some(calls) = &mut live.calls else { return };
    let session = live.page.session();
    let (values, document) = (session.values(), session.document());
    let function = |id: u32| document.constants.string(*document.functions.get(id as usize)?);
    calls.extend(session.effects().iter().filter_map(|effect| {
        let (kind, name, args) = match effect {
            Effect::Emit { name, args, .. } => (CallKind::Event, values.string(*name).ok()?, args),
            Effect::Action { function: id, args, .. } => {
                let name = function(*id)?;
                if name.starts_with("scroll.") {
                    return None;
                }
                (CallKind::Action, name, args)
            }
            Effect::Subscribe { slot, function: id, args, generation, .. } => {
                (CallKind::Source { slot: slot.0.into(), generation: *generation }, function(*id)?, args)
            }
            Effect::Await { request, branch, function: id, args, .. } => {
                (CallKind::Async { request: *request, branch: *branch }, function(*id)?, args)
            }
            _ => return None,
        };
        let mut arguments = frame::Writer(b"LPI1\x06".to_vec());
        arguments.args(values, args)?;
        Some(PageCall { kind, name: name.to_owned(), arguments: arguments.0 })
    }));
    let _ = live.page.take_scroll_effects();
}

pub fn page_calls(id: u64) -> Vec<PageCall> {
    let taken = || find::<PageHandle>(id)?.try_lock().ok()?.as_mut()?.calls.as_mut().map(std::mem::take);
    taken().unwrap_or_default()
}

fn told(answer: LoomBridgeAnswer) -> Option<Vec<u8>> {
    if answer.state != crate::DONE || answer.id == 0 {
        return None;
    }
    let bytes = find::<Vec<u8>>(answer.id).map(|bytes| bytes.to_vec());
    crate::loom_bridge_free(answer.id);
    bytes
}

#[derive(Default)]
pub(super) struct Seat {
    is_led: bool,
    outcomes: Vec<Vec<u8>>,
}

impl LivePage {
    pub(super) fn is_led_by_host(&self) -> bool {
        self.calls.is_none() && self.seat.as_ref().is_none_or(|seat| !seat.is_led)
    }

    pub(super) fn is_led_in_window(&self) -> bool {
        self.seat.as_ref().is_some_and(|seat| seat.is_led)
    }

    pub(super) fn keep_secret(&mut self, name: &str, text: &str) -> Option<()> {
        let outcome = self.tail(&["", name, text])?;
        self.seat.as_mut()?.outcomes.push(outcome);
        Some(())
    }

    fn tail(&self, texts: &[&str]) -> Option<Vec<u8>> {
        let session = self.page.session();
        let mut out = frame::Writer(Vec::new());
        out.u32(session.animation_ms())?;
        out.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
        out.u32(0)?;
        out.u32(0)?;
        texts.iter().try_for_each(|text| out.string(text))?;
        Some(out.0)
    }

    pub(super) fn keep_outcome(&mut self, outcome: &[u8]) {
        if let Some(seat) = self.seat.as_mut().filter(|seat| seat.is_led) {
            seat.outcomes.push([outcome, &[0; 4]].concat());
        }
    }

    fn outcomes(&mut self) -> Option<Vec<Vec<u8>>> {
        let mut outcomes = std::mem::take(&mut self.seat.as_mut()?.outcomes);
        if let Some(link) = self.page.take_unhandled_link() {
            outcomes.push(self.tail(&[&link])?);
        }
        Some(outcomes)
    }
}

pub fn seat_page(id: u64) -> Option<Vec<String>> {
    with_live(id, |live| {
        if live.calls.is_some() || live.seat.is_some() {
            return None;
        }
        live.seat = Some(Seat::default());
        let document = live.page.session().document();
        let name = |slot: &StateSlot| document.constants.string(slot.name).unwrap_or_default().to_owned();
        Some(document.slots.iter().map(name).collect())
    })
}

pub fn unseat_page(id: u64) {
    with_live(id, |live| live.seat.take());
}

pub fn tell_page_host(id: u64) {
    let taken = with_live(id, |live| {
        let asker = live.metrics.hosted.as_ref()?.asker;
        Some((asker, live.outcomes()?))
    });
    let Some((asker, outcomes)) = taken else { return };
    for mut outcome in outcomes {
        asker.ask_with(host::OUTCOME, &mut outcome, |_| Some(()));
        outcome.fill(0);
    }
}

pub fn stirs(id: u64) -> u64 {
    with_live(id, |live| Some(live.stirs)).unwrap_or_default()
}

pub fn focus_call(id: u64) -> u64 {
    with_live(id, |live| Some(live.focus_call)).unwrap_or_default()
}

pub fn forget_focus_call(id: u64) {
    with_live(id, |live| {
        live.focus_call = 0;
        Some(())
    });
}

pub fn ask_children(id: u64, mut about: Vec<u8>) -> Option<Vec<u8>> {
    let asker = with_live(id, |live| live.seat.as_ref().and(live.metrics.hosted.as_ref()).map(|hosted| hosted.asker))?;
    asker.ask_with(host::CHILDREN, &mut about, |answer| Some(answer.to_vec()))
}

fn lead<T>(id: u64, work: impl FnOnce() -> T) -> T {
    let turn = |is_led| with_live(id, |live| Some(live.seat.as_mut()?.is_led = is_led));
    let is_seated = turn(true).is_some();
    let done = work();
    if is_seated {
        turn(false);
    }
    done
}

fn command(id: u64, asked: Asked<'_>) -> Option<Vec<u8>> {
    let handle = find::<PageHandle>(id)?;
    lead(id, || told(state::command(id, &handle, asked)))
}

pub fn command_page(id: u64, request: &[Input<'_>]) -> Option<Vec<u8>> {
    command(id, Asked::Tree(Input::List(request)))
}

pub fn take_packet(id: u64, packet: &[u8]) -> bool {
    command(id, Asked::Packet(packet)).is_some()
}

pub fn input_page(id: u64, input: &[Input<'_>]) -> Option<Vec<u8>> {
    lead(id, || told(interaction::receive(id, Asked::Tree(Input::List(input)))))
}

pub fn ask_page(id: u64, question: &[Input<'_>]) -> Option<Vec<u8>> {
    told(reply(id, |guard, reason| queries::answer(id, guard.as_mut()?, question, reason)))
}

fn with_live<T>(id: u64, work: impl FnOnce(&mut LivePage) -> Option<T>) -> Option<T> {
    let handle = find::<PageHandle>(id)?;
    let mut guard = handle.try_lock().ok()?;
    work(guard.as_mut()?)
}

pub fn with_page<T>(id: u64, work: impl FnOnce(&mut Page<'static>) -> T) -> Option<T> {
    with_live(id, |live| Some(work(&mut live.page)))
}

pub fn menu_rows(id: u64, flags: &[u8], at: loom_runtime::controls::Point, highlights: bool) -> loom_runtime::controls::submenu::Rows {
    let entries = flags.iter().copied().map(crate::menu::entry).collect::<Vec<_>>();
    with_page(id, |page| page.menu_rows(&entries, at, highlights).ok()).flatten().unwrap_or_default()
}

pub struct SpokenItem {
    pub identity: u64,
    pub told: Told,
    pub text: Option<FieldSpeech>,
}

pub fn spoken_items(id: u64, reads_sensitive: bool, area: loom_runtime::model::Frame) -> Option<(u64, Vec<SpokenItem>)> {
    with_live(id, |live| {
        read_nodes(live, reads_sensitive, area, None, |rows, nodes, snapshot, runs| {
            let mut fields = nodes.iter().filter(|node| node.role == Role::TextField);
            let items = rows.iter().map(|told| {
                let text = if frame::offers_text(told, snapshot.session) {
                    let speech = interaction::field_speech(&snapshot, fields.find(|node| node.instance == told.instance)?)?;
                    runs.push((told.instance, speech.runs.clone()));
                    Some(speech)
                } else {
                    None
                };
                let identity = snapshot.session.instances().get(told.instance as usize)?.identity.0;
                Some(SpokenItem { identity, told: told.clone(), text })
            });
            Some((snapshot.revision, items.collect::<Option<_>>()?))
        })
    })
}

pub fn act_on_spoken(id: u64, revision: u64, part: u32, request: &[Input<'_>]) -> bool {
    const TOLD: u32 = 14;
    lead(id, || told(interaction::act_on_page(id, revision, part, TOLD, Some(Asked::Tree(Input::List(request)))))).is_some()
}

pub fn selected_identities(id: u64) -> Vec<u64> {
    with_live(id, |live| Some(live.selected_identities())).unwrap_or_default()
}

pub fn selected_text(id: u64) -> Option<String> {
    with_live(id, |live| live.selected_string())
}

impl Hosted {
    pub(super) fn has_own_pictures(&self) -> bool {
        self.library.as_ref().is_some_and(|library: &std::sync::Arc<library::Library>| library.has_own_pictures())
    }

    pub(super) fn has_own_spots(&self, draws: bool) -> bool {
        self.library.is_some() && library::page_spots().is_some() && (draws || self.has_own_pictures())
    }

    pub(super) fn own_spots(&self, draws: bool) -> Option<(&'static PageSpots, library::Question)> {
        let spots = library::page_spots().filter(|_| draws || self.has_own_pictures())?;
        Some((spots, self.library.as_ref()?.lend_fonts()))
    }
}
