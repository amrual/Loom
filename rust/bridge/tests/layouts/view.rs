use crate::language::{compile, input, read};
use loom_compiler::{Document, PropKey, Value};
use loom_runtime::{
    access::AccessHost,
    display::{Grid, HostWallpaper},
    environment::Environment,
    host::Binding,
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        rows::Rows,
        tree::{Kind, NIL, Tree},
    },
    model::{self, SlotId, Trust},
    page::{HostPlacement, LoopPause, Page, Surface},
    session::{EvaluatedProperty, Event, HostRows, ListOp, RowFacts, Session},
};
use std::collections::{BTreeMap, HashMap};

pub struct Letters {
    pub asked: Vec<String>,
    pub breaks_asked: usize,
    kind: LetterKind,
    shown: HashMap<InstanceId, String>,
    broken: HashMap<InstanceId, bool>,
}

fn words(text: &str, font: f64, line_limit: i64, limit: f64) -> Size {
    let advance = (font / 2.).ceil();
    let (mut lines, mut line, mut widest) = (1, 0., 0_f64);
    for word in text.split_whitespace() {
        let width = word.chars().count() as f64 * advance;
        if line == 0. {
            line = width;
        } else if line + advance + width <= limit {
            line += advance + width;
        } else {
            widest = widest.max(line);
            if line_limit > 0 && lines >= line_limit {
                line = 0.;
                break;
            }
            lines += 1;
            line = width;
        }
    }
    Size { width: widest.max(line).min(limit).ceil(), height: lines as f64 * (font + 4.) }
}

fn font(session: &Session<'_>, instance: u32) -> f64 {
    let chain = std::iter::successors(Some(instance), |&at| session.instances()[at as usize].parent);
    let sizes = chain.filter_map(|at| {
        let properties = session.instances()[at as usize].properties.slice(session.properties()).unwrap();
        session.values().double(properties.iter().rev().find(|property| property.key == PropKey::FontSize as u16)?.value)
    });
    sizes.into_iter().next().unwrap_or(13.)
}

#[derive(Clone, Copy)]
pub struct LetterKind {
    pub advance: f64,
    pub line: f64,
    pub image: fn(&str) -> [f64; 2],
    pub baseline: Option<fn(&str) -> Option<f64>>,
    pub breaks_words: bool,
}

pub const PLAIN: LetterKind = LetterKind { advance: 7., line: 16., image: |_| [20., 20.], baseline: None, breaks_words: false };

impl AccessHost for Letters {}

impl TextHost for Letters {
    fn text(&mut self, item: TextItem<'_>, limit: f64) -> TextAnswer {
        self.asked.push(item.text.into());
        let LetterKind { advance, line, baseline, .. } = self.kind;
        let count = if baseline.is_some() { item.text.len() } else { item.text.chars().count() };
        let width = count as f64 * advance;
        let wraps = limit.is_finite() && width > limit && (limit > 0. || baseline.is_some());
        let size = if wraps { Size { width: limit, height: line * (width / limit.max(1.)).ceil() } } else { Size { width, height: line } };
        TextAnswer { size, reusable: true }
    }

    fn page_text(&mut self, item: TextItem<'_>, width: f64, session: &Session<'_>, _: &[EvaluatedProperty], _: model::Value, _: Option<bool>) -> TextAnswer {
        let id = session.instances()[item.instance as usize].identity;
        self.shown.insert(id, item.text.into());
        if !self.kind.breaks_words {
            return self.text(item, width);
        }
        self.asked.push(item.text.into());
        let font = font(session, item.instance);
        self.broken.insert(id, words(item.text, font, item.line_limit, f64::INFINITY).width > width);
        TextAnswer { size: words(item.text, font, item.line_limit, width), reusable: self.kind.baseline.is_some() }
    }

    fn text_broke(&mut self, id: InstanceId) -> Option<bool> {
        self.breaks_asked += 1;
        self.kind.baseline.and(self.broken.get(&id).copied())
    }

    fn first_baseline(&mut self, id: InstanceId) -> Option<f64> {
        self.kind.baseline.and_then(|baseline| baseline(self.shown.get(&id)?))
    }

    fn image(&mut self, name: &str) -> Size {
        let [width, height] = (self.kind.image)(name);
        Size { width, height }
    }
}

#[derive(Clone, Copy)]
pub struct Opening {
    pub trust: Trust,
    pub size: [f64; 2],
    pub every_row: bool,
    pub right_to_left: bool,
    pub letters: LetterKind,
    pub insets: Option<[f64; 2]>,
    pub pass_limit: Option<[usize; 2]>,
    pub holds_hidden_pages: bool,
}

pub const CHAT: Opening = Opening { trust: Trust::App, size: [200., 400.], every_row: false, right_to_left: false, letters: PLAIN, insets: None, pass_limit: None, holds_hidden_pages: false };

pub struct View {
    pub page: Box<Page<'static>>,
    pub size: [f64; 2],
    pub letters: Letters,
    pub surface: Surface,
    pub pass_limit: Option<[usize; 2]>,
    pub holds_hidden_pages: bool,
    pub heights: Vec<(u32, Vec<f64>)>,
    told: Vec<(u32, Option<u64>, [f64; 6], bool, bool)>,
}

pub type Places = BTreeMap<String, [f64; 4]>;

impl View {
    pub fn new(source: &str, state: &[(&str, Value)], opening: Opening) -> Self {
        Self::open(&compile(source), state, opening, &[], Environment::default())
    }

    pub fn open(document: &Document, state: &[(&str, Value)], opening: Opening, bindings: &[Binding<'static>], mut environment: Environment<'static>) -> Self {
        let slot = |name: &str| SlotId(document.state.iter().position(|slot| &*slot.name == name).unwrap() as u32);
        let state: Vec<_> = state.iter().map(|(name, value)| (slot(name), input(value))).collect();
        let surface = Surface { grid: Grid { factor: 1., backing: 2. }, right_to_left: opening.right_to_left, ..Surface::default() };
        environment.eager_rows = opening.every_row;
        let bytes = document.encoded().unwrap();
        let wallpaper = (HostWallpaper::Plain, 0);
        let mut letters = Letters { asked: vec![], breaks_asked: 0, kind: opening.letters, shown: HashMap::new(), broken: HashMap::new() };
        let page = Page::prepare_hosted(
            &bytes, opening.trust, &state, None, bindings, environment, surface, opening.insets, vec![], wallpaper, true, true, false, LoopPause::FollowWindow, &mut letters,
        );
        let mut view = Self { page: page.unwrap(), size: opening.size, letters, surface, pass_limit: opening.pass_limit, holds_hidden_pages: opening.holds_hidden_pages, heights: vec![], told: vec![] };
        view.layout();
        view
    }

    pub fn session(&self) -> &Session<'static> {
        self.page.session()
    }

    pub fn layout(&mut self) {
        self.surface.viewport = Size { width: self.size[0], height: self.size[1] };
        let [least_pass_limit, measures_per_view] = self.pass_limit.unwrap_or([16_384, 64]);
        let options = HostPlacement {
            curve: None,
            heights: self.heights.clone(),
            holds_hidden_pages: self.holds_hidden_pages,
            resize: false,
            reflow: false,
            margin: 250.,
            least_pass_limit,
            measures_per_view,
            fractional: false,
        };
        let told = std::mem::take(&mut self.told);
        self.page.place_host_frames(&mut self.letters, self.surface, options, &told, vec![], (false, 0, None)).unwrap();
    }

    pub fn set(&mut self, name: &str, value: impl Into<Value>) {
        let (slot, value) = (self.slot(name), input(&value.into()));
        self.page.with_session(|session| session.step(&[Event::Set(slot, value)])).unwrap();
        self.hold_grids();
    }

    fn slot(&self, name: &str) -> SlotId {
        let document = self.session().document();
        SlotId(document.slots.iter().position(|slot| document.constants.string(slot.name) == Some(name)).unwrap() as u32)
    }

    pub fn edit(&mut self, name: &str, ops: &[ListOp<'_>]) {
        self.edit_field(name, None, ops);
    }

    pub fn edit_field(&mut self, name: &str, field: Option<&str>, ops: &[ListOp<'_>]) {
        self.edit_paint(name, field, ops);
        self.hold_grids();
    }

    pub fn edit_paint(&mut self, name: &str, field: Option<&str>, ops: &[ListOp<'_>]) {
        let slot = self.slot(name);
        self.page.with_session(|session| session.step(&[Event::ListOps { slot, field, generation: None, ops }])).unwrap();
    }

    pub fn tap(&mut self, id: &str) {
        let instance = self.at(id) as u32;
        self.page.with_session(|session| session.step(&[Event::Activate { instance, property: PropKey::OnTap as u16 }])).unwrap();
    }

    pub fn value_of(&self, id: &str, key: PropKey) -> Option<Value> {
        self.property(self.at(id), key)
    }

    fn hold_grids(&mut self) {
        let lists: Vec<_> = self.lists().into_iter().map(|at| (self.session().instances()[at].identity, self.element(at))).collect();
        for (list, element) in lists {
            let tree = self.tree();
            let scroll = std::iter::successors(Some(element), |&at| Some(tree.n(at).parent).filter(|&parent| parent != NIL));
            let Some(scroll) = scroll.into_iter().find(|&at| tree.n(at).kind == Kind::Scroll) else { continue };
            let offset = tree.offset(scroll).y;
            self.page.capture_host_grid(list, offset);
        }
    }

    pub fn build(&mut self, rows: impl IntoIterator<Item = u32>) {
        let node = self.session().instances()[self.lists()[0]].node.0;
        self.page.set_host_rows(vec![HostRows::sparse(node, rows.into_iter().collect()).unwrap()]);
        self.layout();
    }

    pub fn lists(&self) -> Vec<usize> {
        let session = self.session();
        (0..session.instances().len()).filter(|&at| session.lazy_rows(session.instances()[at].identity).is_some()).collect()
    }

    pub fn geometry(&self) -> &Rows {
        self.tree().rows(self.element(self.lists()[0]))
    }

    pub fn measures(&self) -> usize {
        self.page.snapshot().unwrap().layout.layout.measure_count
    }

    pub fn children(&self, element: u32) -> Vec<u32> {
        let tree = self.tree();
        tree.children(element).iter().flat_map(|&child| if tree.n(child).kind.transparent() { self.children(child) } else { vec![child] }).collect()
    }

    pub fn facts(&mut self) -> &RowFacts {
        let list = self.session().instances()[self.lists()[0]].identity;
        self.page.host_row_facts(list).unwrap()
    }

    pub fn change(&mut self, name: &str, value: impl Into<Value>) {
        self.set(name, value);
        self.layout();
    }

    pub fn value(&self, name: &str) -> Value {
        read(self.session().values(), self.session().state()[self.slot(name).0 as usize])
    }

    pub fn tree(&self) -> &Tree {
        &self.page.snapshot().unwrap().layout.layout.tree
    }

    pub fn element(&self, instance: usize) -> u32 {
        self.page.snapshot().unwrap().layout.element(instance).unwrap()
    }

    pub fn all(&self, kind: Kind) -> Vec<u32> {
        let instances = self.session().instances().iter().enumerate();
        instances.filter(|(_, instance)| instance.kind == kind as u8).map(|(at, _)| self.element(at)).collect()
    }

    pub fn first(&self, kind: Kind) -> u32 {
        self.all(kind)[0]
    }

    pub fn identity(&self, element: u32) -> InstanceId {
        self.session().instances()[self.page.snapshot().unwrap().layout.instance(element).unwrap() as usize].identity
    }

    pub fn property(&self, instance: usize, key: PropKey) -> Option<Value> {
        let session = self.session();
        let properties = session.instances()[instance].properties.slice(session.properties()).unwrap();
        let found = properties.iter().rev().find(|property| property.key == key as u16)?;
        Some(read(session.values(), found.value))
    }

    fn at(&self, id: &str) -> usize {
        let found = (0..self.session().instances().len()).find(|&at| self.property(at, PropKey::Id).is_some_and(|value| value.text() == id));
        found.unwrap_or_else(|| panic!("no {id}"))
    }

    pub fn named(&self, id: &str) -> u32 {
        self.element(self.at(id))
    }

    pub fn property_of(&self, id: &str) -> String {
        self.property(self.at(id), PropKey::Text).unwrap().text()
    }

    pub fn frame(&self, element: u32) -> [f64; 4] {
        let frame = self.tree().n(element).frame;
        [frame.x, frame.y, frame.width, frame.height]
    }

    pub fn offset(&self, scroll: u32) -> [f64; 2] {
        let offset = self.tree().offset(scroll);
        [offset.x, offset.y]
    }

    pub fn furthest(&self, scroll: u32) -> f64 {
        self.tree().max_offset(scroll)
    }

    pub fn scroll(&mut self, scroll: u32, offset: [f64; 2], elastic: bool) {
        let identity = self.identity(scroll);
        let node = self.session().instances().iter().find(|instance| instance.identity == identity).unwrap().node.0;
        let revealed = self.tree().scroll(scroll).map_or(f64::NAN, |state| state.reveal_from);
        self.told.push((node, Some(identity.0), [offset[0], offset[1], 0., 0., 0., revealed], elastic, false));
        self.layout();
    }

    pub fn scroll_to(&mut self, y: f64) {
        self.scroll(self.first(Kind::Scroll), [0., y], false);
        self.layout();
    }

    pub fn visible(&self, scroll: u32) -> Places {
        let tree = self.tree();
        let (offset, bounds) = (tree.offset(scroll), tree.n(scroll).frame);
        let mut places = Places::new();
        for at in 0..self.session().instances().len() {
            let Some(id) = self.property(at, PropKey::Id) else { continue };
            let mut element = self.element(at);
            let mut frame = tree.n(element).frame;
            (frame.x, frame.y) = (frame.x - offset.x, frame.y - offset.y);
            loop {
                element = tree.n(element).parent;
                if element == NIL || element == scroll {
                    break;
                }
                if !tree.n(element).kind.transparent() {
                    let around = tree.n(element).frame;
                    (frame.x, frame.y) = (frame.x + around.x, frame.y + around.y);
                }
            }
            let is_seen = frame.x + frame.width > 0. && frame.y + frame.height > 0. && frame.x < bounds.width && frame.y < bounds.height;
            if element == scroll && is_seen {
                places.insert(id.text(), [frame.x, frame.y, frame.width, frame.height]);
            }
        }
        places
    }

    pub fn tops(&self) -> BTreeMap<String, f64> {
        self.visible(self.first(Kind::Scroll)).into_iter().map(|(id, frame)| (id, frame[1])).collect()
    }

    pub fn rows(&self, list: usize) -> Vec<u32> {
        let parent = self.lists()[list] as u32;
        let rows = self.session().instances().iter().filter(|instance| instance.parent == Some(parent));
        rows.map(|row| row.row_index.unwrap()).collect()
    }
}
