use super::*;
use loom_runtime::controls::{Point, actions::Tap, batch::{Input as Touch, TimedInput}, wheel::Phase};
use loom_render::text::{NamedPicture, PictureLook};
use loom_render::runtime::{Grid, Page, PageEvent, PageSurface, Size, StateInput};

#[path = "window_shots/bands.rs"]
mod bands;
#[path = "window_shots/bend.rs"]
mod bend;
#[path = "window_shots/charts.rs"]
mod charts;
#[path = "window_shots/effects.rs"]
mod effects;
#[path = "window_shots/exits.rs"]
mod exits;
#[path = "window_shots/fills.rs"]
mod fills;
#[path = "window_shots/fractional.rs"]
mod fractional;
#[path = "window_shots/game.rs"]
mod game;
#[path = "window_shots/glass_content.rs"]
mod glass_content;
#[path = "window_shots/glyphs.rs"]
mod glyphs;
#[path = "window_shots/images.rs"]
mod images;
#[path = "window_shots/light.rs"]
mod light;
#[path = "window_shots/looks.rs"]
mod looks;
#[path = "window_shots/masks.rs"]
mod masks;
#[path = "window_shots/matched.rs"]
mod matched;
#[path = "window_shots/padded.rs"]
mod padded;
#[path = "window_shots/photos.rs"]
mod photos;
#[path = "window_shots/programs.rs"]
mod programs;
#[path = "window_shots/records.rs"]
mod records;
#[path = "window_shots/replicate.rs"]
mod replicate;
#[path = "window_shots/roll.rs"]
mod roll;
#[path = "window_shots/scenes.rs"]
mod scenes;
#[path = "window_shots/scroll_paths.rs"]
mod scroll_paths;
#[path = "window_shots/shapes.rs"]
mod shapes;
#[path = "window_shots/spaces.rs"]
mod spaces;
#[path = "window_shots/spans.rs"]
mod spans;
#[path = "window_shots/strokes.rs"]
mod strokes;
#[path = "window_shots/swaps.rs"]
mod swaps;
#[path = "window_shots/symbols.rs"]
mod symbols;
#[path = "window_shots/tab_lens.rs"]
mod tab_lens;
#[path = "window_shots/textures.rs"]
mod textures;
#[path = "window_shots/transition_sides.rs"]
mod transition_sides;
#[path = "window_shots/turned.rs"]
mod turned;
#[path = "window_shots/vector.rs"]
mod vector;
#[path = "window_shots/waves.rs"]
mod waves;
#[path = "window_shots/words.rs"]
mod words;
#[path = "window_shots/worlds.rs"]
mod worlds;

#[derive(PartialEq)]
pub(super) struct Shot {
    pub(super) picture: image::RgbaImage,
    pub(super) scale: f64,
}

impl std::fmt::Debug for Shot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a picture of {:?}", self.picture.dimensions())
    }
}

impl Shot {
    pub(super) fn rgb(&self, x: f64, y: f64) -> [u8; 3] {
        let [r, g, b, _] = self.picture.get_pixel((x * self.scale) as u32, (y * self.scale) as u32).0;
        [r, g, b]
    }

    pub(super) fn differs(&self, other: &Self) -> u8 {
        self.picture.iter().zip(other.picture.iter()).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }
}

pub(super) struct Pictures {
    folder: std::path::PathBuf,
    named: std::collections::HashMap<String, NamedPicture>,
}

impl Pictures {
    pub(super) fn new() -> Self {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("loom-window-shots-{}-{made}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self { folder, named: std::collections::HashMap::new() }
    }

    pub(super) fn bitmap(mut self, name: &str, [width, height]: [u32; 2], scale: f64, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Self {
        let path = self.folder.join(format!("{name}.png"));
        image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixel(x, y))).save(&path).unwrap();
        self.named.insert(name.to_owned(), NamedPicture::File { path, scale });
        self
    }

    pub(super) fn icon(mut self, name: &str, svg: &str, look: PictureLook) -> Self {
        let vector = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        self.named.insert(name.to_owned(), NamedPicture::Vector(vector.into(), look));
        self
    }

    pub(super) fn show(&self) {
        let named = self.named.clone();
        crate::desktop::media::named_pictures::set_own(Some(std::rc::Rc::new(move |name| named.get(name).cloned())));
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        crate::desktop::media::named_pictures::set_own(None);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub(super) struct Shown {
    page: Page<'static>,
    measure: DesktopMeasurer,
    native: NativePage,
    surface: PageSurface,
    window: Capture,
}

pub(super) fn compiled(source: &str, trust: Trust) -> Vec<u8> {
    let options = loom_compiler::Options {
        trust: if matches!(trust, Trust::App) { loom_compiler::Trust::App } else { loom_compiler::Trust::Untrusted }, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap_or_else(|error| panic!("{source}: {error:?}")).document.encoded().unwrap()
}

impl Shown {
    pub(super) fn open(source: &str, width: f64, height: f64, scale: f32) -> Self {
        Self::open_at(source, [width, height], scale, 0.)
    }

    pub(super) fn open_at(source: &str, size: [f64; 2], scale: f32, now: f64) -> Self {
        Self::trusted(source, size, scale, now, Trust::App)
    }

    pub(super) fn trusted(source: &str, size: [f64; 2], scale: f32, now: f64, trust: Trust) -> Self {
        Self::compiled(&compiled(source, trust), size, scale, now, trust)
    }

    pub(super) fn compiled(document: &[u8], size: [f64; 2], scale: f32, now: f64, trust: Trust) -> Self {
        Self::directed(document, size, scale, now, trust, false)
    }

    pub(super) fn directed(document: &[u8], [width, height]: [f64; 2], scale: f32, now: f64, trust: Trust, right_to_left: bool) -> Self {
        if crate::desktop::text::platform().is_none() {
            crate::desktop::text::tests::install_bundled();
        }
        let grid = Grid { backing: scale.into(), ..Grid::default() };
        let surface = PageSurface { viewport: Size { width, height }, now, grid, flat_glass: true, renders_frames: true, right_to_left, ..PageSurface::default() };
        let mut measure = DesktopMeasurer::new(scale.into());
        let mut page = Page::open_owned(document, trust, &[], &[], surface, &mut measure).unwrap();
        page.set_scene_only(true);
        let window = Capture::open(width as f32, height as f32, scale).unwrap();
        let mut shown = Self { page, measure, native: NativePage::default(), surface, window };
        shown.surface.resources += 1;
        shown.at(now);
        shown
    }

    pub(super) fn at(&mut self, now: f64) -> &mut Self {
        self.surface.now = now;
        self.page.step(&[], &[], self.surface, &mut self.measure).unwrap();
        self
    }

    pub(super) fn input(&mut self, events: &[Touch<'_>]) -> &mut Self {
        let inputs: Vec<_> = events.iter().map(|&event| TimedInput { time: self.surface.now, event }).collect();
        self.page.step_inputs(&[], &inputs, self.surface, &mut self.measure, |_, _, _| Tap::default()).unwrap();
        self
    }

    pub(super) fn press(&mut self, x: f64, y: f64) -> &mut Self {
        let point = Point { x, y };
        self.hover(x, y);
        self.input(&[Touch::DragBegin { point }, Touch::PressHandlerBegin { point, replacing: true }, Touch::ClickPress { point, clicks: 1 }])
    }

    pub(super) fn drag(&mut self, x: f64, y: f64) -> &mut Self {
        let point = Point { x, y };
        self.input(&[Touch::DragMove { point, threshold: 3., modifiers: 0 }, Touch::MovePress { point, threshold: 3. }]);
        self.hover(x, y)
    }

    pub(super) fn play(&mut self, frames: usize) -> &mut Self {
        for _ in 0..frames {
            self.at(self.surface.now + 1. / 60.);
        }
        self
    }

    pub(super) fn lenses(&mut self, shown: bool) -> &mut Self {
        glass::set_window_effects(true);
        self.page.set_flat_tabs(!shown);
        self.lit()
    }

    pub(super) fn hover(&mut self, x: f64, y: f64) -> &mut Self {
        self.input(&[Touch::Hover { point: Point { x, y }, leave_local: None, content_changed: false }])
    }

    pub(super) fn dark(&mut self, on: bool) -> &mut Self {
        self.surface.dark = on;
        self.surface.resources += 1;
        self.at(self.surface.now)
    }

    pub(super) fn lit(&mut self) -> &mut Self {
        self.surface.flat_glass = false;
        self.surface.resources += 1;
        self.at(self.surface.now)
    }

    pub(super) fn size_of(&mut self, id: &str) -> [f64; 2] {
        let instance = self.page.named_instance(id).unwrap();
        let frame = self.page.inspected_frame(instance).unwrap();
        [frame.width, frame.height]
    }

    pub(super) fn moves(&mut self, now: f64) -> bool {
        self.at(now);
        self.shot();
        self.page.snapshot().unwrap().moves_on
    }

    pub(super) fn wake(&self) -> Option<f64> {
        self.page.snapshot().unwrap().display.drawing().and_then(|scene| scene.next_wake())
    }

    pub(super) fn shots(&mut self, times: &[f64]) -> Shot {
        for &now in &times[..times.len() - 1] {
            self.at(now).shot();
        }
        self.at(times[times.len() - 1]).shot()
    }

    pub(super) fn scroll(&mut self, x: f64, y: f64, dy: f64) -> &mut Self {
        let still = Phase::None;
        self.input(&[Touch::Wheel { point: Point { x, y }, dx: 0., dy, phase: still, momentum: still, precise: true, modifiers: 0, inverted: false }])
    }

    pub(super) fn send_at(&mut self, now: f64, name: &str, values: &[StateInput<'_>]) -> &mut Self {
        self.surface.now = now;
        self.send(name, values)
    }

    pub(super) fn send(&mut self, name: &str, values: &[StateInput<'_>]) -> &mut Self {
        self.page.step(&[PageEvent::Handler(name, values)], &[], self.surface, &mut self.measure).unwrap();
        self
    }

    pub(super) fn shot(&mut self) -> Shot {
        let Self { page, native, surface, window, .. } = self;
        let snapshot = page.snapshot().unwrap();
        let scene = native.shot_scene(&snapshot).unwrap();
        window.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        Shot { picture: window.expose().unwrap(), scale: surface.grid.backing }
    }
}

pub(super) fn distinct(shots: &[Shot]) -> usize {
    shots.iter().map(|shot| shot.picture.as_raw()).collect::<std::collections::HashSet<_>>().len()
}
