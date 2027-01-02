#![forbid(unsafe_code)]

use super::{
    Affine, Batch, DisplayList, Kind,
    host, page,
};
use crate::desktop::{glass, media::tests::exclusive};
use loom_compiler::{Options, Trust as CompileTrust, libraries::Libraries};
use loom_render::{
    list::Trust,
    motion::Curve,
    runtime::{
        Grid, Page, PageEvent, PageInput as Touch, PageSurface, Point, Size, SlotId, StateInput,
        Tap, TimedInput, WheelPhase as Phase,
    },
};
use std::rc::Rc;

fn measurer() -> super::super::DesktopMeasurer {
    super::super::DesktopMeasurer::new(1.)
}

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: CompileTrust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

struct GlassStage {
    page: Page<'static>,
    native: super::super::NativePage,
    exits: super::super::exit_groups::Groups,
    groups: super::super::swap_groups::Groups,
    surface: PageSurface,
    width: f32,
    height: f32,
    effects: bool,
    hosted_depth: usize,
    borrowed_ink: bool,
}

impl Drop for GlassStage {
    fn drop(&mut self) {
        if self.borrowed_ink {
            crate::desktop::text::loom_ink_end();
        }
    }
}

impl GlassStage {
    fn open(source: &str, width: f64, height: f64) -> Self {
        Self::open_with(source, width, height, false)
    }

    fn open_with(source: &str, width: f64, height: f64, right_to_left: bool) -> Self {
        let borrowed_ink = crate::desktop::text::loom_ink_begin();
        let bytes = compiled(source);
        let surface = PageSurface {
            viewport: Size { width, height },
            now: 0.,
            grid: Grid::default(),
            right_to_left,
            accessibility: true,
            renders_frames: true,
            raises_thumbs: true,
            ..PageSurface::default()
        };
        let mut host = measurer();
        let mut page = Page::open_owned(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        Self {
            page,
            native: super::super::NativePage::default(),
            exits: super::super::exit_groups::Groups::default(),
            groups: super::super::swap_groups::Groups::default(),
            surface,
            width: width as f32,
            height: height as f32,
            effects: true,
            hosted_depth: 0,
            borrowed_ink,
        }
    }

    fn slot(&self, name: &str) -> SlotId {
        let session = self.page.session();
        let idx = session
            .document()
            .slots
            .iter()
            .position(|slot| session.values().string(slot.name).unwrap() == name)
            .unwrap();
        SlotId(idx as u32)
    }

    fn set(&mut self, name: &str, value: StateInput<'_>) {
        let slot = self.slot(name);
        let mut host = measurer();
        self.page
            .step(&[PageEvent::Set(slot, value)], &[], self.surface, &mut host)
            .unwrap();
    }

    fn set_at(&mut self, now: f64, name: &str, value: StateInput<'_>) {
        self.surface.now = now;
        self.set(name, value);
    }

    fn state_text(&self, name: &str) -> String {
        let slot = self.slot(name);
        let session = self.page.session();
        session.values().text(session.state()[slot.0 as usize]).unwrap().to_string()
    }

    fn input(&mut self, events: &[Touch<'_>]) {
        let timed: Vec<_> = events
            .iter()
            .map(|&event| TimedInput { time: self.surface.now, event })
            .collect();
        let tap = |_, local: Option<Point>, _| Tap {
            local: local.unwrap_or_default(),
            ..Tap::default()
        };
        let mut host = measurer();
        let _ = self
            .page
            .step_inputs(&[], &timed, self.surface, &mut host, tap)
            .unwrap();
    }

    fn down(&mut self, x: f64, y: f64) {
        let point = Point { x, y };
        self.input(&[Touch::Hover { point, leave_local: None, content_changed: false }]);
        self.input(&[
            Touch::DragBegin { point },
            Touch::PressHandlerBegin { point, replacing: true },
            Touch::ClickPress { point, clicks: 1 },
        ]);
    }

    fn move_to(&mut self, x: f64, y: f64, held: bool) {
        let point = Point { x, y };
        if held {
            self.input(&[
                Touch::DragMove { point, threshold: 3., modifiers: 0 },
                Touch::MovePress { point, threshold: 3. },
                Touch::Hover { point, leave_local: None, content_changed: false },
            ]);
        } else {
            self.input(&[Touch::Hover { point, leave_local: None, content_changed: false }]);
        }
    }

    fn drag_to(&mut self, x: f64, y: f64) {
        let point = Point { x, y };
        self.input(&[
            Touch::DragMove { point, threshold: 3., modifiers: 0 },
            Touch::MovePress { point, threshold: 3. },
        ]);
    }

    fn up(&mut self, x: f64, y: f64) {
        let point = Point { x, y };
        self.input(&[
            Touch::DragEnd { point, threshold: 3., modifiers: 0 },
            Touch::PressHandlerEnd { point: Some(point) },
            Touch::Release { point, window_local: None, cancelled: false },
        ]);
    }

    fn scroll(&mut self, x: f64, y: f64, dx: f64, dy: f64) {
        self.scroll_with(x, y, dx, dy, false);
    }

    fn scroll_with(&mut self, x: f64, y: f64, dx: f64, dy: f64, inverted: bool) {
        self.input(&[
            Touch::WheelRules { rolls: false, embedded: false },
            Touch::HostRests(true),
            Touch::HostBounces(true),
            Touch::Wheel {
                point: Point { x, y },
                dx,
                dy,
                phase: Phase::None,
                momentum: Phase::None,
                precise: true,
                modifiers: 0,
                inverted,
            },
        ]);
    }

    fn draw_at(&mut self, now: f64) -> (host::Scene, bool) {
        self.surface.now = now;
        let mut measure = measurer();
        let _ = self.page.step(&[], &[], self.surface, &mut measure).unwrap();
        let snap = self.page.snapshot().unwrap();
        let wakes = snap.moves_on;
        let prepared = self.native.shot_scene(&snap).unwrap();
        let frame = prepared.frame();
        let mut local = host::Stage::default();
        host::swap(&mut local);
        host::begin(host::rect(0., 0., self.width, self.height), 1.);
        let mut batch = Batch::new(DisplayList::default(), self.effects);
        batch.hosted_depth = self.hosted_depth;
        batch.runtime = Some(frame);
        batch.previous = Some(&self.exits);
        batch.former = Some(&self.groups);
        self.exits.submit(frame, &mut batch, None).unwrap();
        super::airborne(&mut batch, frame, Affine::IDENTITY).unwrap();
        let (sources, swapped) = (batch.sources, batch.swapped);
        let built = host::end();
        host::swap(&mut local);
        self.exits.commit(super::super::Input::Runtime(frame), &built, sources);
        self.groups.commit(built.frame.clone(), swapped);
        (built, wakes)
    }

    fn glass_bounds(&mut self, now: f64) -> Vec<[f32; 4]> {
        let (built, _) = self.draw_at(now);
        glass_rects(&built)
    }

    fn effects_at(&mut self, now: f64) -> Vec<Rc<gpui::BackdropEffect>> {
        let (built, _) = self.draw_at(now);
        built
            .items()
            .iter()
            .filter_map(|item| match &item.shape {
                host::Shape::Glass(g) => Some(Rc::clone(&g.effect)),
                _ => None,
            })
            .collect()
    }
}

fn glass_rects(built: &host::Scene) -> Vec<[f32; 4]> {
    built
        .items()
        .iter()
        .filter_map(|item| match &item.shape {
            host::Shape::Glass(g) => Some([
                g.effect.bounds.origin.x.as_f32(),
                g.effect.bounds.origin.y.as_f32(),
                g.effect.bounds.size.width.as_f32(),
                g.effect.bounds.size.height.as_f32(),
            ]),
            _ => None,
        })
        .collect()
}

fn quad_count(built: &host::Scene) -> usize {
    built
        .items()
        .iter()
        .filter(|item| matches!(item.shape, host::Shape::Quad(..)))
        .count()
}

fn path_count(built: &host::Scene) -> usize {
    built
        .items()
        .iter()
        .filter(|item| matches!(item.shape, host::Shape::Path(..)))
        .count()
}

fn contains(r: [f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

fn mid_x(r: [f32; 4]) -> f32 {
    r[0] + r[2] / 2.
}

fn mid_y(r: [f32; 4]) -> f32 {
    r[1] + r[3] / 2.
}

fn glass_box(x: i32, y: i32, w: i32, h: i32, modifier: &str) -> String {
    format!("ZStack {{}}.frame(width: {w}, height: {h}){modifier}.offset(x: {x}, y: {y})")
}

fn page_src(body: &str) -> String {
    format!("ZStack(alignment: .topLeading) {{\n{body}\n}}.frame(width: 400, height: 300)")
}

fn centered(inner: &str, modifiers: &str) -> String {
    format!("ZStack {{ ZStack {{ {inner} }}.frame(width: 200, height: 160){modifiers} }}.frame(width: 400, height: 300)")
}

fn assert_grown(area: [f32; 4], rest: [f32; 4], zoom: f32, label: &str) {
    assert!((area[2] - rest[2] * zoom).abs() <= 6., "{label}: {area:?} vs {rest:?} * {zoom}");
    assert!((area[3] - rest[3] * zoom).abs() <= 6., "{label}: {area:?} vs {rest:?} * {zoom}");
    assert!((mid_x(area) - 200.).abs() <= 3., "{label}: {area:?}");
    assert!((mid_y(area) - 150.).abs() <= 3., "{label}: {area:?}");
}

#[test]
fn segments_are_glass_without_a_modifier() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let drawn = |modifier: &str, x: i32, y: i32, flat: bool| {
        glass::reset();
        let src = page_src(&format!(
            r#"Segments(titles: ["One", "Two"], selected: 0){modifier}.offset(x: {x}, y: {y})"#
        ));
        let mut stage = GlassStage::open(&src, 400., 300.);
        stage.effects = !flat;
        stage.surface.reduces_transparency = flat;
        stage.glass_bounds(0.)
    };
    let plain = drawn("", 20, 30, false);
    assert_eq!(plain.len(), 1);
    assert_eq!(plain, drawn(".glass()", 20, 30, false));
    assert_eq!(drawn(".width(200).padding(h: 20, v: 8)", 0, 22, false), drawn(".width(160)", 20, 30, false));
    assert!(drawn(".rotation(10)", 20, 30, false).is_empty());
    assert!(drawn("", 20, 30, true).is_empty());

    glass::reset();
    let light_fx = GlassStage::open(&page_src(r#"Segments(titles: ["One", "Two"], selected: 0).offset(x: 20, y: 30)"#), 400., 300.)
        .effects_at(0.);
    let dark_fx = GlassStage::open(&page_src(r#"Segments(titles: ["One", "Two"], selected: 0).glass(appearance: "dark").offset(x: 20, y: 30)"#), 400., 300.)
        .effects_at(0.);
    assert_eq!((light_fx.len(), dark_fx.len()), (1, 1));
    assert_ne!(light_fx[0].steps.len(), 0);
    assert!(!Rc::ptr_eq(&light_fx[0], &dark_fx[0]));
    glass::reset();
}

#[test]
fn glass_paints_in_document_order_and_group_is_one_program() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = page_src(&format!(
        "{}\nZStack(alignment: .topLeading) {{\n{}\n{}\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)\n{}",
        glass_box(10, 10, 60, 40, ".glass(radius: 10)"),
        glass_box(150, 100, 60, 40, ".glass(radius: 10)"),
        glass_box(215, 100, 60, 40, ".glass(radius: 10)"),
        glass_box(20, 240, 60, 40, ".glass(radius: 10)"),
    ));
    let mut stage = GlassStage::open(&src, 400., 300.);
    let areas = stage.glass_bounds(0.);
    assert_eq!(areas.len(), 3);
    assert!(mid_y(areas[0]) < 100.);
    assert!(contains(areas[1], 180., 120.) && contains(areas[1], 245., 120.));
    assert!(mid_y(areas[2]) > 200.);
    glass::reset();
}

#[test]
fn glass_group_spacing_merges_with_spacing_and_splits_without_spacing() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let passes = |spacing: i32, body: &str| {
        glass::reset();
        let src = format!(
            "ZStack(alignment: .topLeading) {{\n{body}\n}}.frame(width: 400, height: 300).glassGroup(spacing: {spacing})"
        );
        let mut stage = GlassStage::open(&src, 400., 300.);
        stage.glass_bounds(0.)
    };
    let pile = format!(
        "{}\n{}\n{}",
        glass_box(10, 10, 150, 100, ".glass(radius: 10)"),
        glass_box(130, 90, 60, 40, ".glass(radius: 10)"),
        glass_box(240, 190, 150, 100, ".glass(radius: 10)"),
    );
    assert_eq!(passes(4, &pile).len(), 1);
    let split = passes(0, &pile);
    assert_eq!(split.len(), 3);
    assert!(contains(split[0], 30., 30.));
    assert!(contains(split[1], 160., 110.) && !contains(split[1], 30., 30.));
    assert!(contains(split[2], 370., 270.));

    let rect = r##"Rect().fill("#FF0000").frame(width: 100, height: 60).offset(x: 180, y: 10)"##;
    let a = glass_box(20, 20, 60, 40, ".glass(radius: 10)");
    let b = glass_box(200, 20, 60, 40, ".glass(radius: 10)");
    let tinted = glass_box(200, 20, 60, 40, ".glass(radius: 10, tint: [1, 0, 0, 1])");
    let big = glass_box(200, 20, 120, 90, ".glass(radius: 10)");
    assert_eq!(passes(0, &format!("{a}\n{tinted}")).len(), 2);
    assert_eq!(passes(0, &format!("{a}\n{big}")).len(), 2);
    assert_eq!(passes(0, &format!("{a}\n{rect}\n{b}")).len(), 2);
    assert_eq!(passes(4, &format!("{a}\n{b}\n{rect}")).len(), 1);
    glass::reset();
}

#[test]
fn glass_and_intervening_views_follow_scroll_paths() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let rect = r##"Rect().fill("#FF0000").frame(width: 100, height: 60).offset(x: 180, y: 500).scrollPath(offset: 0, at: [0, 100], x: [180, 180], y: [500, 10])"##;
    let src = page_src(&format!(
        "ScrollView {{ Rect().frame(width: 10, height: 900) }}.frame(width: 400, height: 300).id(\"scroll\")\n\
         ZStack(alignment: .topLeading) {{ {}\n{rect}\n{} }}.frame(width: 400, height: 300).glassGroup(spacing: 0)\n\
         {}.scrollPath(offset: 0, at: [0, 100], x: [20, 300], y: [240, 150], scale: [1, 0.5])",
        glass_box(20, 20, 60, 40, ".glass(radius: 10)"),
        glass_box(200, 20, 60, 40, ".glass(radius: 10)"),
        glass_box(20, 240, 60, 40, ".glass(radius: 10)"),
    ));
    let mut stage = GlassStage::open(&src, 400., 300.);
    let rest_all = stage.glass_bounds(0.);
    assert_eq!(rest_all.len(), 3);
    let rest = *rest_all.last().unwrap();

    stage.scroll(200., 150., 0., -100.);
    let moved_all = stage.glass_bounds(0.1);
    assert_eq!(moved_all.len(), 3);
    let moved = *moved_all.last().unwrap();
    assert!((mid_x(moved) - 315.).abs() <= 3., "{moved:?}");
    assert!((mid_y(moved) - 160.).abs() <= 3., "{moved:?}");
    assert!((moved[2] - rest[2] / 2.).abs() <= 6., "{moved:?} vs {rest:?}");
    glass::reset();
}

#[test]
fn turned_glass_and_blur_read_the_window_inside_a_projected_mask() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let draw = |modifier: &str| {
        let child = format!("Rect().frame(width: 80, height: 60){modifier}");
        let source = centered(&child, r#".rotation3D(30, axis: "y", perspective: 180)"#);
        GlassStage::open(&source, 400., 300.).draw_at(0.).0
    };
    for modifier in [".glass(radius: 14)", ".backdrop(blur: 12)", r#".backdrop(material: "variableBlur", blur: 6, fade: "top", edgeSize: 40)"#] {
        let scene = draw(modifier);
        let items = scene.items();
        let effect = items.iter().position(|item| matches!(item.shape, host::Shape::Backdrop(_))).unwrap();
        assert!(items[effect + 1..].iter().any(|item| matches!(item.shape, host::Shape::Turned(_))));
    }
    let nested = draw(".fill(.accent).backdrop(blur: 12).rotation(30)");
    assert!(nested.items().iter().any(|item| matches!(item.shape, host::Shape::Turned(_))));
    assert!(!nested.items().iter().any(|item| matches!(item.shape, host::Shape::Backdrop(_))));
}

#[test]
fn one_request_refracts_all_the_children_in_a_glass_group() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for second in ["", r#"ZStack { Rect().fill(.accent) }.frame(width: 80, height: 40).glass(radius: 12)"#] {
        let source = format!(r#"
HStack(spacing: 4) {{
    ZStack {{ Rect().fill(.accent) }}.frame(width: 80, height: 40).glass(radius: 12, contentLensing: true)
    {second}
}}.glassGroup(spacing: 4)"#);
        let (scene, _) = GlassStage::open(&source, 240., 80.).draw_at(0.);
        let [item] = scene.items() else { panic!("expected one lens and no loose children") };
        let host::Shape::Glass(glass) = &item.shape else { panic!("expected glass") };
        let image = glass.foreground().unwrap();
        let gpui::EffectContents::Pixels(bytes) = &image.contents else { panic!("expected the captured children") };
        let painted = bytes.chunks_exact(4).filter(|rgba| rgba[3] != 0).count();
        assert_eq!(painted, if second.is_empty() { 3200 } else { 6400 });
    }
}

#[test]
fn a_group_keeps_clipped_glass_separate_and_refracts_inner_clips_together() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for clip in [false, true] {
        let source = format!(r#"
HStack(spacing: 4) {{
    ZStack {{ ZStack {{ Rect().fill(.accent) }}.frame(width: 80, height: 40).clip() }}
        .frame(width: 80, height: 40).glass(radius: 12, clip: {clip})
    ZStack {{ ZStack {{ Rect().fill(.accent) }}.frame(width: 80, height: 40).clip() }}
        .frame(width: 80, height: 40).glass(radius: 12, contentLensing: true)
}}.glassGroup(spacing: 4)"#);
        let (scene, _) = GlassStage::open(&source, 240., 80.).draw_at(0.);
        let mut lenses = scene.items().iter().filter_map(|item| match &item.shape {
            host::Shape::Glass(glass) => Some(glass),
            _ => None,
        });
        if clip { assert!(lenses.next().unwrap().foreground().is_none()); }
        let image = lenses.next().unwrap().foreground().unwrap();
        assert!(lenses.next().is_none());
        let gpui::EffectContents::Pixels(bytes) = &image.contents else { panic!("expected captured children") };
        assert_eq!(bytes.chunks_exact(4).filter(|rgba| rgba[3] != 0).count(), if clip { 3200 } else { 6400 });
    }
}

#[test]
fn an_empty_group_can_leave_without_an_image() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for child in ["", "Rect().fill(.accent).frame(width: 20, height: 8).offset(x: 250)"] {
        let source = format!(r#"
state shown = true
ZStack {{
    if shown {{
        HStack {{ ZStack {{ {child} }}.frame(width: 100, height: 50).glass(radius: 12, contentLensing: true) }}
            .glassGroup(spacing: 4).transition("|slideBottom/1/linear")
    }}
}}.frame(width: 200, height: 120)"#);
        let mut stage = GlassStage::open(&source, 200., 120.);
        stage.hosted_depth = 1;
        let initial = stage.glass_bounds(1.);
        stage.set_at(2., "shown", StateInput::Bool(false));
        let moved = stage.glass_bounds(2.5);
        assert_eq!(moved.len(), 1);
        assert!(moved[0][1] > initial[0][1]);
    }
}

#[test]
fn a_released_glass_keeps_its_captured_children_on_the_retained_page() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for group in ["", ".glassGroup(spacing: 5)"] {
        let source = format!(r#"
HStack(spacing: 4) {{
    ZStack {{ Rect().fill(.accent).frame(width: 32, height: 8) }}
        .frame(width: 80, height: 40).glass(radius: 12, interactive: true, contentLensing: true).id("pane")
    ZStack {{ Spacer() }}.frame(width: 80, height: 40).glass(radius: 12)
}}{group}"#);
        let mut stage = GlassStage::open(&source, 240., 80.);
        stage.draw_at(0.);
        let instance = stage.page.named_instance("pane").unwrap();
        let layout = stage.page.snapshot().unwrap().layout;
        let pane = layout.identity(layout.element(instance as usize).unwrap());
        stage.page.forward_glass_presses([(pane, [1.08, 1.08, 0., 0.], None)]);
        stage.draw_at(0.);
        stage.page.forward_glass_presses([(pane, [1., 1., 0., 0.], Some((0., false)))]);
        let scene = stage.draw_at(0.).0;
        let image = |scene: &host::Scene| scene.items().iter().find_map(|item| match &item.shape {
            host::Shape::Glass(glass) => glass.foreground(),
            _ => None,
        }).unwrap();
        let still = image(&scene);
        let stepped = scene.step(0.08).unwrap();
        let shown = stepped.parts[0].shown.as_ref().unwrap();
        assert!(Rc::ptr_eq(&still, &image(shown)));
    }
}

#[test]
fn changing_only_lens_depth_invalidates_the_presenters_content_program() {
    use super::super::{Presenter, Surface};
    use loom_render::bindings::{PageResources, Prepared};
    let _guard = exclusive();
    glass::set_window_effects(true);
    let source = r#"
state deep = false
ZStack { Rect().fill(.accent).frame(width: 100, height: 8) }
    .frame(width: 100, height: 50).glass(radius: 12, contentLensing: true, lensDepth: deep ? 16 : 0)
"#;
    let mut stage = GlassStage::open(source, 200., 100.);
    let mut presenter = Presenter::default();
    let resources = PageResources::default();
    let screen = Surface { width: 200., height: 100., scale: 1., effects: true };
    for (second, depth) in [(0., 0.), (1., 16.), (2., 0.)] {
        stage.set_at(second, "deep", StateInput::Bool(depth > 0.));
        let snapshot = stage.page.snapshot().unwrap();
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let host::Shape::Glass(glass) = &presenter.scene.as_ref().unwrap().items()[0].shape else { panic!("expected glass") };
        let found = glass.effect.steps.iter().find_map(|step| match step {
            gpui::EffectStep::Draw { fragment: "foreground_frag", bindings, .. } => match &bindings[3] {
                gpui::EffectBinding::Uniform(values) => Some(-values[4]),
                _ => None,
            },
            _ => None,
        });
        assert_eq!(found, Some(depth));
    }
}

#[test]
fn the_captured_children_leave_with_their_glass() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for (motion, depth) in [("slideBottom", 0), ("slideBottom", 1), ("fade", 1)] {
        let source = format!(r#"
state shown = true
ZStack {{
    if shown {{
        ZStack {{ Rect().fill(.accent).frame(width: 100, height: 10) }}
            .frame(width: 100, height: 50).glass(radius: 12, contentLensing: true).transition("|{motion}/1/linear")
    }}
}}.frame(width: 200, height: 120)"#);
        let mut stage = GlassStage::open(&source, 200., 120.);
        stage.hosted_depth = depth;
        let image = |scene: &host::Scene| scene.items().iter().find_map(|item| match &item.shape {
            host::Shape::Glass(glass) => glass.foreground(),
            _ => None,
        });
        let initial = image(&stage.draw_at(1.).0).unwrap();
        stage.set_at(2., "shown", StateInput::Bool(false));
        let scene = stage.draw_at(2.5).0;
        let leaving = image(&scene).unwrap_or_else(|| panic!("{motion} dropped the foreground"));
        assert!(Rc::ptr_eq(&initial, &leaving));
        if motion == "fade" {
            let host::Shape::Glass(glass) = &scene.items()[0].shape else { panic!("expected glass") };
            let Some(gpui::EffectStep::Draw { fragment: "mix_frag", bindings, .. }) = glass.effect.steps.last() else { panic!("expected a fade over the whole lens") };
            assert!(matches!(&bindings[2], gpui::EffectBinding::Uniform(values) if (values[2] - 0.5).abs() < 0.001));
        }
        assert!(image(&stage.draw_at(4.).0).is_none());
    }
}

#[test]
fn a_lens_clips_its_only_child_even_when_it_misses_the_capture() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for sibling in ["", "Rect().fill(.accent).frame(width: 8, height: 8)"] {
        let source = format!(r##"
ZStack {{
    ZStack {{
        Rect().fill("#ff0000").frame(width: 20, height: 8).offset(x: -100)
        {sibling}
    }}.frame(width: 100, height: 50).glass(radius: 12, contentLensing: true)
}}.frame(width: 400, height: 300)"##);
        let (scene, _) = GlassStage::open(&source, 400., 300.).draw_at(0.);
        assert_eq!(quad_count(&scene), 0);
        let host::Shape::Glass(glass) = &scene.items()[0].shape else { panic!("expected glass") };
        assert_eq!(glass.foreground().is_some(), !sibling.is_empty());
    }
}

#[test]
fn identical_glass_children_do_not_damage_a_recompiled_scene() {
    use super::super::{Damage, Presenter, Surface};
    use loom_render::bindings::{PageResources, Prepared};
    let _guard = exclusive();
    glass::set_window_effects(true);
    for sibling in ["", r#"ZStack { Rect().fill("blue").frame(width: 8, height: 8) }
        .frame(width: 100, height: 50).glass(radius: 12, contentLensing: true)"#] {
        let source = format!(r#"
ZStack {{
    ZStack {{ Rect().fill(.accent).frame(width: 80, height: 8) }}
        .frame(width: 100, height: 50).glass(radius: 12, contentLensing: true)
    {sibling}
}}"#);
        let stage = GlassStage::open(&source, 200., 100.);
        let mut presenter = Presenter::default();
        let resources = PageResources::default();
        let screen = Surface { width: 200., height: 100., scale: 1., effects: true };
        let snapshot = stage.page.snapshot().unwrap();
        let scene = resources.scene(&snapshot, Prepared::default());
        let mut revision = scene.revision();
        let effects = |p: &Presenter| p.scene.as_ref().unwrap().items().iter().map(|item| match &item.shape {
            host::Shape::Glass(glass) => glass.effect.clone(),
            _ => panic!("expected glass"),
        }).collect::<Vec<_>>();
        presenter.update(screen, revision, scene.frame()).unwrap();
        let first = effects(&presenter);
        assert_eq!(first.len(), if sibling.is_empty() { 1 } else { 2 });
        revision.display = revision.display.wrapping_add(1);
        let changed = presenter.update(screen, revision, scene.frame()).unwrap();
        assert_eq!(changed, Damage::None);
        let next = effects(&presenter);
        assert_eq!(first.len(), next.len());
        assert!(first.iter().zip(&next).all(|(a, b)| Rc::ptr_eq(a, b)));
    }
}

#[test]
fn a_recompiled_scene_keeps_the_same_glass_children_within_budget() {
    use super::super::{Damage, Presenter, Surface};
    use loom_render::bindings::{PageResources, Prepared};
    let _guard = exclusive();
    glass::set_window_effects(true);
    let source = r#"
ZStack {
    ZStack { Rect().fill("red").frame(width: 80, height: 8) }
        .frame(width: 2000, height: 975).glass(radius: 12, contentLensing: true)
    ZStack { Rect().fill("blue").frame(width: 80, height: 8) }
        .frame(width: 2000, height: 975).glass(radius: 12, contentLensing: true)
    ZStack { Rect().fill("green").frame(width: 80, height: 8) }
        .frame(width: 2000, height: 975).glass(radius: 12, contentLensing: true)
}"#;
    let stage = GlassStage::open(source, 2100., 1100.);
    let mut presenter = Presenter::default();
    let resources = PageResources::default();
    let screen = Surface { width: 2100., height: 1100., scale: 1., effects: true };
    let snapshot = stage.page.snapshot().unwrap();
    let scene = resources.scene(&snapshot, Prepared::default());
    let mut revision = scene.revision();
    for expected in [Damage::Full, Damage::None, Damage::None] {
        revision.display = revision.display.wrapping_add(1);
        let changed = presenter.update(screen, revision, scene.frame()).unwrap();
        let panes: Vec<_> = presenter.scene.as_ref().unwrap().items().iter().filter_map(|item| match &item.shape {
            host::Shape::Glass(glass) => Some(glass.foreground().is_some()),
            _ => None,
        }).collect();
        assert_eq!(panes, [true, true, false]);
        assert_eq!(changed, expected);
    }
}

#[test]
fn an_oversized_lens_keeps_its_children_and_the_following_sibling() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let source = r#"
ZStack {
    ZStack { Rect().fill(.accent).frame(width: 70, height: 10) }
        .frame(width: 2048, height: 1024).glass(radius: 12, contentLensing: true)
    Rect().fill("blue").frame(width: 16, height: 16)
}.frame(width: 2200, height: 1100)
"#;
    let (scene, _) = GlassStage::open(source, 2200., 1100.).draw_at(0.);
    let host::Shape::Glass(glass) = &scene.items()[0].shape else { panic!("expected glass") };
    assert!(glass.foreground().is_none());
    assert_eq!(quad_count(&scene), 2);
    assert!(matches!(scene.items().last().unwrap().shape, host::Shape::Quad(..)));
}

#[test]
fn switching_content_lensing_takes_only_the_children_and_leaves_the_next_sibling_on_top() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let source = r#"
state lens = false
ZStack {
    ZStack { Rect().fill(.accent).frame(width: 70, height: 10).offset(y: -15) }
        .frame(width: 100, height: 50).glass(radius: 12, contentLensing: lens)
    Rect().fill("blue").frame(width: 16, height: 16)
}.frame(width: 200, height: 100)
"#;
    let mut stage = GlassStage::open(source, 200., 100.);
    for (second, enabled) in [(0., false), (1., true), (2., false)] {
        stage.set_at(second, "lens", StateInput::Bool(enabled));
        let (scene, _) = stage.draw_at(second);
        let host::Shape::Glass(g) = &scene.items()[0].shape else { panic!("expected glass") };
        assert_eq!(g.effect.steps.iter().any(|step| matches!(step, gpui::EffectStep::Draw { fragment: "foreground_frag", .. })), enabled);
        assert_eq!(quad_count(&scene), if enabled { 1 } else { 2 });
        assert!(matches!(scene.items().last().unwrap().shape, host::Shape::Quad(..)));
    }
    stage.set_at(3., "lens", StateInput::Bool(true));
    for (second, flat, reduced) in [(3., true, false), (4., false, true)] {
        stage.surface.flat_glass = flat;
        stage.surface.reduces_transparency = reduced;
        let (scene, _) = stage.draw_at(second);
        assert!(!scene.items().iter().any(|item| matches!(item.shape, host::Shape::Glass(_))));
        assert!(quad_count(&scene) >= 2);
    }
}

#[test]
fn still_glass_is_built_once_and_asks_for_no_frame() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let mut stage = GlassStage::open(&page_src(&glass_box(100, 80, 200, 120, ".glass(radius: 10)")), 400., 300.);
    let (first, wake0) = stage.draw_at(0.);
    assert!(!wake0);
    assert_eq!(glass::cached_lens_totals(), (1, 1));
    let (second, wake1) = stage.draw_at(1.);
    let (third, wake2) = stage.draw_at(2.);
    assert!(!wake1 && !wake2);
    assert_eq!(glass::cached_lens_totals(), (1, 1));
    let fx = |s: &host::Scene| match &s.items()[0].shape {
        host::Shape::Glass(g) => Rc::clone(&g.effect),
        _ => panic!("expected glass"),
    };
    assert!(Rc::ptr_eq(&fx(&first), &fx(&second)));
    assert!(Rc::ptr_eq(&fx(&first), &fx(&third)));
    glass::reset();
}

#[test]
fn scrolling_moves_glass_and_rebuilds_it() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = r#"
ScrollView {
    VStack(spacing: 0) {
        ZStack {}.frame(width: 100, height: 60).glass().margin(top: 100)
        Rect().frame(width: 10, height: 900)
    }
}.frame(width: 400, height: 300)
"#;
    let mut stage = GlassStage::open(src, 400., 300.);
    let before = stage.glass_bounds(0.)[0];
    assert_eq!(glass::cached_lens_totals().1, 1);
    stage.scroll(200., 150., 0., -40.);
    let after = stage.glass_bounds(0.1)[0];
    assert!(glass::cached_lens_totals().1 >= 2);
    assert!((after[1] - (before[1] - 40.)).abs() <= 2., "{before:?} -> {after:?}");
    glass::reset();
}

#[test]
fn flat_setting_other_transforms_and_offscreen_draw_no_effect() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let mut flat = GlassStage::open(&page_src(&glass_box(100, 80, 60, 40, ".glass(radius: 10)")), 400., 300.);
    flat.effects = false;
    assert!(flat.glass_bounds(0.).is_empty());

    let mut reduced = GlassStage::open(&page_src(&glass_box(100, 80, 60, 40, ".glass(radius: 10)")), 400., 300.);
    reduced.surface.reduces_transparency = true;
    assert!(reduced.glass_bounds(0.).is_empty());

    for turned in ["rotation(20)", "scale(x: -1, y: 1)"] {
        let mut s = GlassStage::open(&page_src(&glass_box(100, 80, 60, 40, &format!(".glass().{turned}"))), 400., 300.);
        let (built, _) = s.draw_at(0.);
        assert!(glass_rects(&built).is_empty(), "{turned}");
        assert!(!built.items().is_empty(), "{turned}");
    }

    let rest = GlassStage::open(&page_src(&glass_box(100, 80, 60, 40, ".glass()")), 400., 300.).glass_bounds(0.)[0];
    let stretched = GlassStage::open(&page_src(&glass_box(100, 80, 60, 40, ".glass().scale(x: 1.5, y: 1)")), 400., 300.).glass_bounds(0.);
    assert_eq!(stretched.len(), 1);
    assert!(stretched[0][2] > rest[2], "{stretched:?} vs {rest:?}");

    let mut offscreen = GlassStage::open(&page_src(&glass_box(900, 900, 60, 40, ".glass(radius: 10)")), 400., 300.);
    assert!(offscreen.glass_bounds(0.).is_empty());
    glass::reset();
}

#[test]
fn glass_grows_with_every_scale_above_it() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let glass = "ZStack {}.frame(width: 80, height: 40).glass(radius: 10)";
    let star = r#"Rect("M30 0 L60 60 L0 60 Z").frame(width: 60, height: 60).glass()"#;
    let grouped = format!("ZStack {{ {glass} }}.frame(width: 100, height: 60).glassGroup(spacing: 4)");
    let unspaced = format!("ZStack {{ {glass} }}.frame(width: 100, height: 60).glassGroup()");
    for content in [glass, star, grouped.as_str(), unspaced.as_str()] {
        glass::reset();
        let mut base = GlassStage::open(&centered(content, ""), 400., 300.);
        let rest = *base.glass_bounds(0.).last().unwrap();
        for (inner, outer) in [(1.0_f32, 0.5_f32), (1.0, 1.4), (1.5, 0.8)] {
            let src = centered(
                &format!("ZStack {{ {content} }}.frame(width: 120, height: 80).scale({inner})"),
                &format!(".scale({outer})"),
            );
            let mut s = GlassStage::open(&src, 400., 300.);
            let (built, _) = s.draw_at(0.);
            let areas = glass_rects(&built);
            assert_eq!((areas.len(), quad_count(&built)), (1, 0), "{content} {inner} {outer}");
            assert_grown(areas[0], rest, inner * outer, &format!("{content} {inner} {outer}"));
        }
    }
    glass::reset();
}

#[test]
fn glass_is_drawn_from_first_to_last_frame_of_a_scale() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let glass = "ZStack {}.frame(width: 80, height: 40).glass(radius: 10)";
    let rest = GlassStage::open(&centered(glass, ""), 400., 300.).glass_bounds(0.)[0];
    let src = format!(
        "state run = 0\n{}",
        centered(glass, r#".keyframes(scale: [0.5, 1.4, 1], times: [0, 0.5, 1], duration: 1, curve: "linear", restart: run)"#)
    );
    let mut stage = GlassStage::open(&src, 400., 300.);
    let _ = stage.draw_at(1.);
    stage.set_at(2., "run", StateInput::Int(1));
    for (moment, zoom) in [(2.0, 0.5_f32), (2.25, 0.95), (2.5, 1.4), (2.75, 1.2)] {
        let (built, _) = stage.draw_at(moment);
        let areas = glass_rects(&built);
        assert_eq!((areas.len(), quad_count(&built)), (1, 0), "{moment}");
        assert_grown(areas[0], rest, zoom, &format!("{moment}"));
    }
    let (final_scene, wakes) = stage.draw_at(4.);
    assert_eq!(glass_rects(&final_scene), [rest]);
    assert!(!wakes);
    glass::reset();
}

#[test]
fn glass_controls_keep_their_look_in_a_scaled_view() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let segments = r#"Segments(titles: ["One", "Two"], selected: 0, glassSize: "xl").frame(width: 160, height: 40)"#;
    let rest = GlassStage::open(&centered(segments, ""), 400., 300.).glass_bounds(0.)[0];
    let scaled = GlassStage::open(&centered(segments, ".scale(1.5)"), 400., 300.).glass_bounds(0.);
    assert_eq!(scaled.len(), 1);
    assert_grown(scaled[0], rest, 1.5, segments);

    let toggle = format!("state on = false\n{}", centered("Toggle(isOn: $on).frame(width: 44, height: 24)", ".scale(1.5)"));
    let mut held = GlassStage::open(&toggle, 400., 300.);
    assert!(held.glass_bounds(0.).is_empty());
    held.down(185., 150.);
    let _ = held.draw_at(0.);
    let lifted = held.glass_bounds(0.5);
    assert_eq!(lifted.len(), 1);
    assert!(lifted[0][3] > 24. * 1.5, "{lifted:?}");
    glass::reset();
}

#[test]
fn renderer_without_effects_draws_flat_panels() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = page_src(&format!(
        "{}\nZStack(alignment: .topLeading) {{\n{}\n{}\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)",
        glass_box(10, 10, 60, 40, ".glass(radius: 10)"),
        glass_box(150, 100, 60, 40, ".glass(radius: 10)"),
        glass_box(215, 100, 60, 40, ".glass(radius: 10)"),
    ));
    let mut stage = GlassStage::open(&src, 400., 300.);
    stage.effects = false;
    let (off, _) = stage.draw_at(0.);
    assert!(glass_rects(&off).is_empty());
    assert!(quad_count(&off) >= 3);

    stage.effects = true;
    let (on, _) = stage.draw_at(0.);
    assert_eq!(glass_rects(&on).len(), 2);
    assert_eq!(quad_count(&on), 0);
    glass::reset();
}

#[test]
fn interactive_glass_with_press_scale_only_swells() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let plain_src = page_src(&glass_box(100, 80, 100, 50, r#".glass(interactive: true).onTap { emit("tap") }"#));
    let scaled_src = page_src(&glass_box(100, 80, 100, 50, r#".glass(interactive: true).pressScale(0.5).onTap { emit("tap") }"#));
    let mut widths = Vec::new();
    for src in [plain_src, scaled_src] {
        let mut stage = GlassStage::open(&src, 400., 300.);
        let _ = stage.draw_at(0.);
        stage.down(150., 105.);
        let series: Vec<f32> = [0.05, 0.15, 0.4, 2.]
            .into_iter()
            .map(|t| stage.glass_bounds(t)[0][2])
            .collect();
        widths.push(series);
    }
    assert_eq!(widths[0], widths[1]);
    glass::reset();
}

#[test]
fn press_scaled_view_scales_its_glass_and_keeps_it() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = page_src(&glass_box(100, 80, 100, 50, r#".glass().pressScale(0.5).onTap { emit("tap") }"#));
    let mut stage = GlassStage::open(&src, 400., 300.);
    let rest = stage.glass_bounds(0.)[0];
    stage.down(150., 105.);
    let (built, _) = stage.draw_at(1.);
    assert_eq!(quad_count(&built), 0);
    let pressed = glass_rects(&built)[0];
    assert!(pressed[2] < rest[2], "{pressed:?} vs {rest:?}");
    assert!((mid_x(pressed) - mid_x(rest)).abs() <= 2.);
    glass::reset();
}

#[test]
fn path_glass_keeps_flat_panel_alone_and_in_a_group() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let path = "M30 0 L60 60 L0 60 Z";
    let src = page_src(&format!(
        r#"Rect("{path}").frame(width: 60, height: 60).glass().offset(x: 20, y: 20)
ZStack(alignment: .topLeading) {{
    Rect("{path}").frame(width: 60, height: 60).glass().offset(x: 150, y: 100)
    {}
}}.frame(width: 400, height: 300).glassGroup(spacing: 10)"#,
        glass_box(208, 120, 60, 40, ".glass(radius: 10)")
    ));
    let mut stage = GlassStage::open(&src, 400., 300.);
    stage.effects = false;
    let (off, _) = stage.draw_at(0.);
    assert!(glass_rects(&off).is_empty());
    assert!(path_count(&off) >= 2 && quad_count(&off) >= 1);

    stage.effects = true;
    let (on, _) = stage.draw_at(0.);
    assert_eq!(glass_rects(&on).len(), 2);
    assert_eq!((path_count(&on), quad_count(&on)), (0, 0));
    glass::reset();
}

#[test]
fn path_and_path_groups_become_programs() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let path = "M30 0 L60 60 L0 60 Z";
    let single = GlassStage::open(
        &page_src(&format!(r#"Rect("{path}").frame(width: 60, height: 60).glass().offset(x: 50, y: 50)"#)),
        400.,
        300.,
    )
    .effects_at(0.);
    let grouped = GlassStage::open(
        &page_src(&format!(
            r#"ZStack(alignment: .topLeading) {{
    Rect("{path}").frame(width: 60, height: 60).glass().offset(x: 50, y: 50)
    {}
}}.frame(width: 400, height: 300).glassGroup(spacing: 10)"#,
            glass_box(108, 70, 60, 40, ".glass(radius: 10)")
        )),
        400.,
        300.,
    )
    .effects_at(0.);
    assert_eq!((single.len(), grouped.len()), (1, 1));
    assert!(grouped[0].bounds.size.width > single[0].bounds.size.width);
    glass::reset();
}

fn grouped_count(content: &str) -> usize {
    glass::reset();
    let src = page_src(&format!(
        "ZStack(alignment: .topLeading) {{\n{}\n{content}\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)",
        glass_box(150, 100, 60, 40, ".glass(radius: 10)")
    ));
    let mut stage = GlassStage::open(&src, 400., 300.);
    stage.glass_bounds(0.).len()
}

#[test]
fn glass_inside_changed_view_stays_out_of_group() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let holder = format!(
        "ZStack(alignment: .topLeading) {{ {} }}.frame(width: 400, height: 300)",
        glass_box(215, 100, 60, 40, ".glass(radius: 10)")
    );
    assert_eq!(grouped_count(&holder), 1);
    assert_eq!(grouped_count(&format!("{holder}.offset(x: 2)")), 1);
    for change in [
        "clip()",
        "opacity(0.5)",
        r##"background("#FF0000")"##,
        "shadow(4)",
    ] {
        assert_eq!(grouped_count(&format!("{holder}.{change}")), 2, "{change}");
    }
    glass::reset();
    let hovered_src = page_src(&format!(
        "ZStack(alignment: .topLeading) {{\n{}\n{holder}.hoverColor(\"#FF0000\")\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)",
        glass_box(150, 100, 60, 40, ".glass(radius: 10)")
    ));
    let mut hovered = GlassStage::open(&hovered_src, 400., 300.);
    let _ = hovered.draw_at(0.);
    hovered.move_to(245., 120., false);
    assert_eq!(hovered.glass_bounds(0.1).len(), 2);
    assert_eq!(
        grouped_count(&format!(
            "ScrollView {{ {} }}.frame(width: 400, height: 300)",
            glass_box(215, 100, 60, 40, ".glass(radius: 10)")
        )),
        2
    );
    glass::reset();
}

#[test]
fn changed_glass_stays_out_of_group() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    assert_eq!(grouped_count(&glass_box(215, 100, 60, 40, ".glass(radius: 10)")), 1);
    for modifier in [
        ".glass(radius: 10, clip: true)",
        ".glass(radius: 10).shadow(4)",
    ] {
        assert_eq!(grouped_count(&glass_box(215, 100, 60, 40, modifier)), 2, "{modifier}");
    }
    glass::reset();
    let pressed_src = page_src(&format!(
        "ZStack(alignment: .topLeading) {{\n{}\n{}\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)",
        glass_box(150, 100, 60, 40, ".glass(radius: 10)"),
        glass_box(215, 100, 60, 40, r##".glass(radius: 10).pressColor("#FF0000").onTap { emit("tap") }"##)
    ));
    let mut pressed = GlassStage::open(&pressed_src, 400., 300.);
    let _ = pressed.draw_at(0.);
    pressed.down(245., 120.);
    assert_eq!(pressed.glass_bounds(0.1).len(), 2);
    glass::reset();
}

#[test]
fn glass_on_interactive_glass_is_drawn_above_it() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let card = |modifier: &str| {
        format!(
            "ZStack(alignment: .topLeading) {{ {} }}.frame(width: 100, height: 80){modifier}.offset(x: 215, y: 100)",
            glass_box(10, 10, 30, 20, ".glass(radius: 10)")
        )
    };
    assert_eq!(grouped_count(&card(".glass(radius: 10)")), 1);
    glass::reset();
    let src = page_src(&format!(
        "ZStack(alignment: .topLeading) {{\n{}\n{}\n}}.frame(width: 400, height: 300).glassGroup(spacing: 12)",
        glass_box(150, 100, 60, 40, ".glass(radius: 10)"),
        card(".glass(radius: 10, clip: true)")
    ));
    let areas = GlassStage::open(&src, 400., 300.).glass_bounds(0.);
    assert!(areas.len() >= 2, "{areas:?}");
    assert!(contains(areas[0], 180., 120.));
    assert!(areas.last().unwrap()[2] < areas[0][2], "{areas:?}");
    glass::reset();
}

#[test]
fn interactive_press_swells_then_settles() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = page_src(&glass_box(100, 80, 100, 50, r#".glass(interactive: true).onTap { emit("tap") }"#));
    let mut stage = GlassStage::open(&src, 400., 300.);
    let rest = stage.glass_bounds(0.)[0];
    stage.down(150., 105.);
    let (pressed_scene, wake_down) = stage.draw_at(0.1);
    assert!(wake_down);
    let pressed = glass_rects(&pressed_scene)[0];
    assert!(pressed[2] >= rest[2], "{pressed:?} vs {rest:?}");
    let (_, wake_held) = stage.draw_at(3.);
    assert!(!wake_held);
    stage.up(150., 105.);
    let (_, wake_up) = stage.draw_at(3.05);
    assert!(wake_up);
    let _ = stage.draw_at(8.);
    let (settled_scene, wake_end) = stage.draw_at(8.1);
    assert!(!wake_end);
    let settled = glass_rects(&settled_scene)[0];
    for i in 0..4 {
        assert!((settled[i] - rest[i]).abs() <= 0.5, "{settled:?} vs {rest:?}");
    }
    glass::reset();
}

#[test]
fn animated_frame_moves_glass_and_group_member_matches() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let animating = |grouped: bool| -> [[f32; 4]; 3] {
        glass::reset();
        let group = if grouped { ".glassGroup(spacing: 4)" } else { "" };
        let src = format!(
            r#"state on = false
ZStack(alignment: .topLeading) {{
    ZStack {{}}.frame(width: on ? 160 : 60, height: 40).glass(radius: 10).offset(x: on ? 100 : 20, y: 40).animation(duration: 1, curve: "linear")
}}.frame(width: 400, height: 300){group}"#
        );
        let mut stage = GlassStage::open(&src, 400., 300.);
        let start = stage.glass_bounds(1.);
        stage.set_at(2., "on", StateInput::Bool(true));
        let middle = stage.glass_bounds(2.5);
        let end = stage.glass_bounds(4.);
        assert_eq!((start.len(), middle.len(), end.len()), (1, 1, 1));
        [start[0], middle[0], end[0]]
    };
    let still = |width: i32, x: i32| -> [f32; 4] {
        glass::reset();
        let src = page_src(&format!("ZStack {{}}.frame(width: {width}, height: 40).glass(radius: 10).offset(x: {x}, y: 40)"));
        GlassStage::open(&src, 400., 300.).glass_bounds(1.)[0]
    };
    let solo = animating(false);
    assert_eq!(solo, [still(60, 20), still(110, 60), still(160, 100)]);
    assert_eq!(animating(true), solo);
    glass::reset();
}

#[test]
fn fading_group_member_leaves_group_until_opaque() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = format!(
        r#"state on = false
ZStack(alignment: .topLeading) {{
    {}
    ZStack {{}}.frame(width: 60, height: 40).glass(radius: 10).opacity(on ? 0.2 : 1).offset(x: 90, y: 20).animation(duration: 1, curve: "linear")
}}.frame(width: 400, height: 300).glassGroup(spacing: 4)"#,
        glass_box(20, 20, 60, 40, ".glass(radius: 10)")
    );
    let mut stage = GlassStage::open(&src, 400., 300.);
    assert_eq!(stage.glass_bounds(1.).len(), 1);
    stage.set_at(2., "on", StateInput::Bool(true));
    assert_eq!(stage.glass_bounds(2.5).len(), 2);
    glass::reset();
}

#[test]
fn entering_and_leaving_group_member_has_own_glass_until_rest() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = format!(
        r#"state on = false
ZStack(alignment: .topLeading) {{
    {}
    if on {{ {}.transition("fade/1/linear|fade/1/linear") }}
}}.frame(width: 400, height: 300).glassGroup(spacing: 4)"#,
        glass_box(20, 20, 60, 40, ".glass(radius: 10)"),
        glass_box(90, 20, 60, 40, ".glass(radius: 10)")
    );
    let mut stage = GlassStage::open(&src, 400., 300.);
    assert_eq!(stage.glass_bounds(1.).len(), 1);
    stage.set_at(2., "on", StateInput::Bool(true));
    assert_eq!(stage.glass_bounds(2.5).len(), 2);
    assert_eq!(stage.glass_bounds(4.).len(), 1);
    stage.set_at(5., "on", StateInput::Bool(false));
    assert_eq!(stage.glass_bounds(5.5).len(), 2);
    assert_eq!(stage.glass_bounds(7.).len(), 1);
    glass::reset();
}

#[test]
fn glass_in_swiped_row_follows_swipe() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let run = |grouped: bool| -> ([f32; 4], [f32; 4]) {
        glass::reset();
        let group = if grouped { ".glassGroup(spacing: 4)" } else { "" };
        let src = format!(
            r#"VStack(spacing: 0) {{
    ZStack {{
        ZStack {{}}.frame(width: 80, height: 30).glass(radius: 8)
    }}.frame(width: 400, height: 50){group}.id("row").reveal(trailing: [["id": "pin", "title": "Pin"]]) {{ emit("swipe", action) }}
    Spacer()
}}"#
        );
        let mut stage = GlassStage::open(&src, 400., 300.);
        let rest = stage.glass_bounds(1.);
        assert_eq!(rest.len(), 1);
        for step in 1..=10 {
            stage.surface.now = 1. + f64::from(step) * 0.05;
            stage.scroll_with(200., 25., -6., 0., true);
        }
        let swiped = stage.glass_bounds(1.6);
        assert_eq!(swiped.len(), 1);
        (rest[0], swiped[0])
    };
    let (rest, swiped) = run(false);
    assert!(swiped[0] < rest[0] - 20., "{swiped:?} vs {rest:?}");
    assert_eq!(swiped[1], rest[1]);
    assert_eq!(run(true), (rest, swiped));
    glass::reset();
}

#[test]
fn glass_in_lifted_row_is_drawn_last_where_row_is() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    for grouped in [false, true] {
        glass::reset();
        let group = if grouped { ".glassGroup(spacing: 4)" } else { "" };
        let src = format!(
            r#"state rows = ["a", "b", "c"]
VStack(spacing: 0) {{
    VStack(spacing: 0) {{
        for row in rows key row {{
            ZStack {{ ZStack {{}}.frame(width: 80, height: 30).glass(radius: 8) }}.frame(width: 400, height: 50).id(row)
        }}.onMove {{ emit("move", from, to) }}
    }}.frame(width: 400, height: 150).clip(){group}
    Spacer()
}}.frame(width: 400, height: 300)"#
        );
        let mut stage = GlassStage::open(&src, 400., 300.);
        let rest = stage.glass_bounds(1.);
        stage.surface.now = 1.;
        stage.down(30., 75.);
        stage.drag_to(30., 180.);
        let lifted = stage.glass_bounds(2.);
        let last = *lifted.last().unwrap();
        if !grouped {
            assert!((last[1] - (rest[1][1] + 105.)).abs() <= 1., "{last:?} vs {:?}", rest[1]);
        }
        assert!((mid_y(last) - 180.).abs() <= 3., "grouped {grouped}: {last:?}");
        assert_eq!(lifted.len(), if grouped { 2 } else { 3 });
    }
    glass::reset();
}

#[test]
fn row_that_lifts_or_swipes_takes_over_glass_press() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = r#"
state rows = ["a", "b", "c"]
VStack(spacing: 0) {
    VStack(spacing: 0) {
        for row in rows key row {
            ZStack { ZStack {}.frame(width: 80, height: 30).glass(radius: 8, interactive: true).onTap { emit("tap") } }.frame(width: 400, height: 50).id(row)
        }.onMove { emit("move", from, to) }
    }.frame(width: 400, height: 150).clip()
    Spacer()
}.frame(width: 400, height: 300)
"#;
    let mut stage = GlassStage::open(src, 400., 300.);
    let _ = stage.draw_at(0.);
    stage.down(200., 25.);
    assert!(stage.draw_at(0.1).1);
    stage.input(&[Touch::CancelPress]);
    let _ = stage.draw_at(3.);
    assert!(!stage.draw_at(3.1).1);

    let seg_row = r#"
state pick = 0
VStack(spacing: 0) {
    ZStack {
        Segments(titles: ["One", "Two"], binding: $pick, glassSize: "xl").onTap { emit("pick", pick) }
    }.frame(width: 400, height: 50).id("row").reveal(trailing: [["id": "pin", "title": "Pin"]]) { emit("swipe", action) }
    Spacer()
}
"#;
    let mut swiping = GlassStage::open(seg_row, 400., 300.);
    let _ = swiping.draw_at(0.);
    swiping.down(180., 25.);
    swiping.move_to(220., 25., true);
    for step in 1..=10 {
        swiping.surface.now = 1. + f64::from(step) * 0.05;
        swiping.scroll_with(200., 45., -6., 0., true);
    }
    swiping.input(&[Touch::CancelPress]);
    swiping.up(220., 25.);
    assert_eq!(swiping.state_text("pick"), "0");
    glass::reset();
}

#[test]
fn glass_behind_changing_text_is_not_rebuilt() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = r#"
state n = 128
ZStack { Text("\(n)").counter().frame(width: 100, height: 40).glass(radius: 10) }
"#;
    let mut stage = GlassStage::open(src, 400., 300.);
    let _ = stage.draw_at(1.);
    let builds = glass::cached_lens_totals().1;
    stage.set("n", StateInput::Int(129));
    assert_eq!(stage.glass_bounds(2.).len(), 1);
    assert_eq!(stage.glass_bounds(2.2).len(), 1);
    assert_eq!(glass::cached_lens_totals().1, builds);
    glass::reset();
}

#[test]
fn glass_segments_in_child_screen_that_went_away_pick_nothing() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let child_src = r#"
state tab = 0
VStack {
    Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").onTap { emit("tap", tab) }
}.frame(width: 400, height: 50)
"#;
    let host_src = r#"
state gone = ""
VStack { if gone != "removed" { Media("screen:child").frame(width: 400, height: 50).hidden(gone == "hidden") } }.frame(width: 400, height: 50)
"#;
    for gone in ["", "removed", "hidden"] {
        glass::reset();
        let mut child = GlassStage::open(child_src, 400., 50.);
        let mut host = GlassStage::open(host_src, 400., 50.);
        let _ = child.draw_at(0.);
        let _ = host.draw_at(0.);
        let centers = {
            let mut m = measurer();
            let area = loom_render::Frame { width: 400., height: 50., ..Default::default() };
            let told = child.page.told(&measurer(), area, &mut m).unwrap().unwrap();
            let slots: Vec<f64> = told
                .into_iter()
                .filter(|node| matches!(node.label.as_str(), "One" | "Two" | "Three"))
                .map(|node| node.frame.x + node.frame.width / 2.)
                .collect();
            assert_eq!(slots.len(), 3);
            slots
        };
        child.down(centers[0], 18.);
        host.set("gone", StateInput::Text(gone));
        let _ = host.draw_at(0.1);
        let child_visible = {
            let snap = host.page.snapshot().unwrap();
            let tree = &snap.layout.layout.tree;
            (0..tree.nodes.len() as u32).any(|i| tree.is_live(i) && tree.n(i).kind == Kind::Media && !tree.style(i).has(1))
        };
        assert_eq!(child_visible, gone.is_empty(), "{gone}");
        if !child_visible {
            child.input(&[Touch::CancelPress]);
        }
        child.move_to(centers[1], 18., true);
        child.up(centers[1], 18.);
        assert_eq!(child.state_text("tab"), if gone.is_empty() { "1" } else { "0" }, "{gone}");
    }
    glass::reset();
}

#[test]
fn toggle_lifts_lens_while_held_and_drag_switches_it() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = r#"
state on = false
Toggle(isOn: $on).frame(width: 44, height: 24).onTap { emit("tap", on) }
"#;
    let mut stage = GlassStage::open(src, 44., 24.);
    assert!(stage.glass_bounds(0.).is_empty());
    stage.down(10., 12.);
    assert_eq!(stage.glass_bounds(0.3).len(), 1);
    stage.move_to(30., 12., true);
    stage.up(30., 12.);
    let _ = stage.draw_at(0.3);
    let _ = stage.draw_at(5.);
    let (settled, wakes) = stage.draw_at(5.1);
    assert!(!wakes);
    assert!(glass_rects(&settled).is_empty());
    assert_eq!(stage.state_text("on"), "true");

    stage.down(30., 12.);
    stage.up(30., 12.);
    assert_eq!(stage.state_text("on"), "false");
    glass::reset();
}

#[test]
fn switch_lens_slides_and_escape_puts_it_back_at_once() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    glass::reset();
    let src = "state on = false\nHStack { Toggle(isOn: $on).frame(width: 44, height: 24) }.padding(h: 50, v: 30)";
    let mut stage = GlassStage::open(src, 144., 84.);
    let _ = stage.draw_at(0.);
    stage.down(60., 42.);
    let at_hold = mid_x(stage.glass_bounds(0.5)[0]);
    assert!((at_hold - 65.).abs() <= 1.5, "{at_hold}");
    stage.move_to(80., 42., true);
    let at_drag_start = mid_x(stage.glass_bounds(0.5)[0]);
    assert!((at_drag_start - 67.).abs() <= 1.5, "{at_drag_start}");
    let at_drag_end = mid_x(stage.glass_bounds(2.)[0]);
    assert!((at_drag_end - 81.).abs() <= 1.5, "{at_drag_end}");

    stage.input(&[Touch::CancelPress]);
    let (after_esc, wakes) = stage.draw_at(2.);
    assert!(glass_rects(&after_esc).is_empty());
    assert!(!wakes);
    stage.up(80., 42.);

    stage.input(&[Touch::Traverse { forward: true }]);
    stage.input(&[Touch::Key("space")]);
    let (mid_key, _) = stage.draw_at(2.1);
    assert!(glass_rects(&mid_key).is_empty());
    glass::reset();
}

#[test]
fn switch_lens_is_mirrored_right_to_left() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let src = "state on = false\nHStack { Toggle(isOn: $on).frame(width: 44, height: 24); Spacer() }.padding(h: 50, v: 30)";
    let lenses = |rtl: bool| -> [[f32; 4]; 3] {
        glass::reset();
        let mut stage = GlassStage::open_with(src, 200., 84., rtl);
        let x = |left: f64| if rtl { 200. - left } else { left };
        let _ = stage.draw_at(0.);
        stage.down(x(60.), 42.);
        let held = stage.glass_bounds(0.5)[0];
        stage.move_to(x(80.), 42., true);
        let start = stage.glass_bounds(0.5)[0];
        let end = stage.glass_bounds(2.)[0];
        [held, start, end]
    };
    let left = lenses(false);
    let right = lenses(true);
    assert!((mid_x(left[0]) - 65.).abs() <= 1.5, "{left:?}");
    for (a, b) in left.into_iter().zip(right) {
        assert!((mid_x(b) - (200. - mid_x(a))).abs() <= 1.5, "{a:?} vs {b:?}");
        assert!((mid_y(b) - mid_y(a)).abs() <= 0.05, "{a:?} vs {b:?}");
        assert!((b[2] - a[2]).abs() <= 1., "{a:?} vs {b:?}");
    }
    glass::reset();
}

#[test]
fn held_step_slider_moves_lens_with_pointer() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let src = r#"
state step = 0
StepSlider(value: step, steps: ["1h", "1d", "1w", "Never"]).padding(h: 14, v: 12).fillWidth().onChange { step = newValue }
"#;
    for rtl in [false, true] {
        glass::reset();
        let mut stage = GlassStage::open_with(src, 400., 70., rtl);
        assert!(stage.glass_bounds(0.).is_empty());
        stage.down(220., 47.);
        let held = stage.glass_bounds(0.5)[0];
        assert!((mid_x(held) - 220.).abs() <= 2.5, "rtl {rtl}: {held:?}");
        assert!(held[2] >= 34., "rtl {rtl}: {held:?}");
        stage.move_to(300., 47., true);
        let moved = stage.glass_bounds(0.5)[0];
        assert!((mid_x(moved) - 300.).abs() <= 2.5, "rtl {rtl}: {moved:?}");
        stage.up(300., 47.);
        assert!(stage.glass_bounds(5.).is_empty(), "rtl {rtl}");
    }
    glass::reset();
}

#[test]
fn glass_in_scrolled_row_slides_with_it_and_stays_under_anchor() {
    let _guard = exclusive();
    glass::set_window_effects(true);
    let ease_out = Curve::named("easeOut", 1., 0.).progress(0.5) as f32;
    for (container, group) in [
        ("List", ""),
        ("List", ".glassGroup()"),
        ("VStack", ".glassGroup(spacing: 4)"),
        ("VStack", ".glassGroup()"),
    ] {
        let cases: [(&str, i32, Option<f64>, Vec<i64>, bool); 3] = [
            ("(anchor: .bottom)", 28, None, (1..=31).collect(), true),
            ("(anchor: .bottom)", 28, None, (-200..=30).collect(), false),
            ("", 8, Some(100.), [91, 92].into_iter().chain(1..=30).collect(), false),
        ];
        for (anchor, row, offset, items, slides) in cases {
            if container != "List" && offset.is_some() {
                continue;
            }
            glass::reset();
            let initial: Vec<String> = (1..=30).map(|n| n.to_string()).collect();
            let src = format!(
                "meta structuralAnimation = 1\nstate items = [{}]\n\
                 ZStack(alignment: .topLeading) {{ ScrollView{anchor} {{ {container}(spacing: 0) {{ for item in items key item {{ ZStack(alignment: .topLeading) {{ if item == {row} {{ ZStack {{}}.frame(width: 40, height: 16).glass(radius: 4) }} }}.frame(height: 20).fillWidth() }} }} }}.fillWidth().frame(height: 100).margin(top: 100){group} }}.frame(width: 400, height: 300)",
                initial.join(", ")
            );
            let mut stage = GlassStage::open(&src, 400., 300.);
            if let Some(scroll_y) = offset {
                let _ = stage.draw_at(0.);
                stage.scroll(200., 150., 0., -scroll_y);
            }
            let y = stage.glass_bounds(0.5)[0][1];
            let inputs: Vec<_> = items.iter().copied().map(StateInput::Int).collect();
            stage.set_at(1., "items", StateInput::List(&inputs));
            let y1 = stage.glass_bounds(1.)[0][1];
            let y_mid = stage.glass_bounds(1.5)[0][1];
            let y2 = stage.glass_bounds(2.)[0][1];
            let msg = format!("{container}{anchor}{group} {}", items.len());
            assert!((y1 - y).abs() <= 0.1, "{msg}: {y1} vs {y}");
            let expected_mid = if slides { y - 20. * ease_out } else { y };
            assert!((y_mid - expected_mid).abs() <= 1., "{msg}: {y_mid} vs {expected_mid}");
            let expected_end = if slides { y - 20. } else { y };
            assert!((y2 - expected_end).abs() <= 0.1, "{msg}: {y2} vs {expected_end}");
        }
    }
    glass::reset();
}

#[cfg(feature = "capture")]
mod capture_tests {
    use super::*;
    use crate::desktop::window;
    use std::{
        cell::RefCell,
        collections::HashSet,
        ffi::CString,
        sync::atomic::{AtomicU32, Ordering},
    };

    const APP: u32 = 2;
    const DAY_BG: u32 = 0xffff_ffff;
    const HELD: i64 = 4096 | 16 | 262144 | 1048576;
    const FLAT_GLASS: i64 = 65536;

    static CAPTURE_SEQ: AtomicU32 = AtomicU32::new(1);

    fn int(n: i64) -> Vec<u8> {
        [&[3][..], &n.to_le_bytes()].concat()
    }

    fn num(n: f64) -> Vec<u8> {
        [&[4][..], &n.to_le_bytes()].concat()
    }

    fn flag(on: bool) -> Vec<u8> {
        vec![1 + u8::from(on)]
    }

    fn text(s: &str) -> Vec<u8> {
        [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
    }

    fn list(items: &[Vec<u8>]) -> Vec<u8> {
        [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
    }

    fn read_answer(answer: loom_bridge::LoomBridgeAnswer) -> Vec<u8> {
        assert_eq!((answer.state, answer.reason), (0, 0));
        let bytes = loom_bridge::find::<Vec<u8>>(answer.id).unwrap().to_vec();
        loom_bridge::loom_bridge_free(answer.id);
        bytes
    }

    extern "C" fn measure_callback(_: u64, kind: u32, request: u64, length: usize) {
        if kind == 0 || kind == 22 {
            let mut question = vec![0; length];
            if length > 0 {
                assert!(loom_bridge::loom_bridge_read(request, question.as_mut_ptr(), length));
            }
            let width = if question.len() > 28 && question[23] == 5 {
                let len = u32::from_le_bytes(question[24..28].try_into().unwrap()) as usize;
                (len.max(1) as f64) * 10.
            } else {
                48.
            };
            let size = [b"LPI1".to_vec(), list(&[num(width), num(24.)])].concat();
            assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
        } else if kind == 1 || kind == 13 {
            let size = [b"LPI1".to_vec(), list(&[num(64.), num(48.)])].concat();
            assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
        }
    }

    struct HostedPage {
        id: u64,
        size: [f64; 2],
        flat: bool,
        now: f64,
    }

    impl HostedPage {
        fn open(source: &str, size: [f64; 2], flat: bool) -> Self {
            let options = Options {
                trust: CompileTrust::App,
                prelude: None,
                libraries: &Libraries::standard(),
                resolver: None,
                source_id: None,
                lints: false,
                pixels: false,
            };
            let document = loom_compiler::compile(source, &options).unwrap().document;
            let bytes = document.encoded().unwrap();
            let flags = HELD | if flat { FLAT_GLASS } else { 0 };
            let surface = list(&[
                num(size[0]),
                num(size[1]),
                num(0.),
                num(1.),
                num(1.),
                int(flags),
                vec![0],
                int(1),
            ]);
            let sources = document
                .functions
                .iter()
                .map(|name| list(&[text(name), int(2), int(0), int(0), int(4)]));
            let bindings = list(&sources.collect::<Vec<_>>());
            let state = list(
                &document
                    .sources
                    .iter()
                    .map(|source| list(&[int(source.slot.into()), int(0)]))
                    .collect::<Vec<_>>(),
            );
            let record = vec![7, 0, 0, 0, 0];
            let config = [
                b"LPI1".to_vec(),
                list(&[surface, bindings, state, record, vec![0], flag(true), text("drawsPins")]),
            ]
            .concat();
            let opened = loom_bridge::loom_page_open_hosted(
                bytes.as_ptr(),
                bytes.len(),
                APP,
                config.as_ptr(),
                config.len(),
                1,
                Some(measure_callback),
            ).answer;
            assert_eq!((opened.state, opened.reason), (0, 0));
            let mut page = Self { id: opened.id, size, flat, now: 0. };
            page.request(&[text("send"), num(0.), list(&[int(2), int(0)]), flag(false)]);
            page.request(&[text("projectChanges"), list(&[])]);
            page.request(&[text("resume")]);
            page
        }

        fn surface(&self) -> Vec<u8> {
            let flags = HELD | if self.flat { FLAT_GLASS } else { 0 };
            let field = list(&[num(8.), flag(false), flag(true)]);
            list(&[
                num(self.size[0]),
                num(self.size[1]),
                num(self.now),
                num(1.),
                num(1.),
                int(flags),
                vec![0],
                int(1),
                vec![0],
                vec![0],
                list(&[]),
                field,
                vec![0],
            ])
        }

        fn request(&mut self, command: &[Vec<u8>]) {
            let packet = [b"LPS1LPI1".to_vec(), list(command)].concat();
            let _ = read_answer(loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()));
        }

        fn input_event(&mut self, event: Vec<u8>, [x, y]: [f64; 2]) {
            let place = list(&[num(x), num(y), int(0), flag(true)]);
            let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), place, list(&[event])])].concat();
            let reply = read_answer(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
            assert!(reply.starts_with(b"LPU1"));
        }

        fn show(&mut self, now: f64) {
            self.now = now;
            self.request(&[text("render"), self.surface(), list(&[])]);
            window::loom_host_page_begin_at(now, false, false, 0, true, false);
            let [w, h] = self.size.map(|v| v as f32);
            assert!(window::loom_host_page_place(self.id, w, h, 1., 0., 0., 1., 1., self.flat, DAY_BG, c"".into(), 0., 0., 0, 0, 0).success);
        }
    }

    impl Drop for HostedPage {
        fn drop(&mut self) {
            loom_bridge::loom_bridge_free(self.id);
        }
    }

    struct CaptureRun {
        page: HostedPage,
        times: Vec<f64>,
        on_step: Box<dyn FnMut(&mut HostedPage, usize)>,
        time: f64,
    }

    thread_local! {
        static ACTIVE: RefCell<Option<CaptureRun>> = const { RefCell::new(None) };
    }

    fn capture_hosted(
        page: HostedPage,
        times: Vec<f64>,
        on_step: impl FnMut(&mut HostedPage, usize) + 'static,
    ) -> image::RgbaImage {
        extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {
            ACTIVE.with_borrow_mut(|run| {
                let run = run.as_mut().unwrap();
                run.page.show(run.time);
            });
        }
        extern "C" fn step(index: u32) -> f64 {
            ACTIVE.with_borrow_mut(|run| {
                let run = run.as_mut().unwrap();
                let idx = index as usize;
                let Some(&next) = run.times.get(idx) else { return -1. };
                run.time = next;
                run.page.now = next;
                (run.on_step)(&mut run.page, idx);
                0.
            })
        }
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}

        let [w, h] = page.size.map(|v| v as f32);
        ACTIVE.set(Some(CaptureRun { page, times, on_step: Box::new(on_step), time: 0. }));
        let seq = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
        let file = std::env::temp_dir().join(format!("loom-glass-{}-{seq}.png", std::process::id()));
        let path = CString::new(file.to_str().unwrap()).unwrap();
        window::install_hooks(frame, mouse, scroll, key);
        assert!(window::loom_host_capture(path.as_c_str().into(), w, h, 1., frame, step));
        let bytes = std::fs::read(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        ACTIVE.set(None);
        image::load_from_memory(&bytes).unwrap().to_rgba8()
    }

    fn baked_shot(view: &str) -> image::RgbaImage {
        let source = format!(r##"ZStack {{ {view} }}.fillWidth().fillHeight().background("#3388ff")"##);
        capture_hosted(HostedPage::open(&source, [100., 80.], false), Vec::new(), |_, _| {})
    }

    fn panel_shot(modifiers: &str, flat: bool) -> image::RgbaImage {
        let source = format!(
            r##"ZStack {{ ZStack {{}}.frame(width: 80, height: 50){modifiers} }}.fillWidth().fillHeight().background("#3388ff")"##
        );
        capture_hosted(HostedPage::open(&source, [120., 90.], flat), Vec::new(), |_, _| {})
    }

    #[test]
    fn the_turned_clip_keeps_blur_out_of_the_corners() {
        let _guard = exclusive();
        let source = r##"
ZStack {
    HStack(spacing: 0) {
        for i in [1, 2, 3, 4, 5, 6, 7, 8] key i {
            Rect().fill("#000000").frame(width: 20, height: 180)
            Rect().fill("#ffffff").frame(width: 20, height: 180)
        }
    }
    ZStack { Rect().frame(width: 160, height: 90).backdrop(blur: 20) }
        .frame(width: 160, height: 90).cornerRadius(24).clip().rotation3D(30, axis: "y", perspective: 280)
}.frame(width: 320, height: 180)
"##;
        let filled = source.replace(".cornerRadius(24)", r##".background("#FFFFFF@0.05").cornerRadius(24)"##);
        let nested = filled.replace(".clip()", ".clip().frame(width: 156, height: 86).cornerRadius(28).clip()");
        for view in [source, &filled, &nested] {
            let page = HostedPage::open(view, [320., 180.], false);
            let shot = capture_hosted(page, Vec::new(), |_, _| {});
            let red = |x, y| shot.get_pixel(x, y).0[0];
            assert!(red(150, 90).abs_diff(red(170, 90)) < 40);
            assert!(red(150, 90) < 200 && red(170, 90) > 60);
            assert!(red(82, 40) < 5 && red(82, 140) < 5);
        }
    }

    #[test]
    fn widening_the_glass_keeps_the_same_refraction_at_its_top_edge() {
        let _guard = exclusive();
        let edge = |width: u32| {
            let source = format!(r##"
ZStack {{
    Rect().fill("#808080").frame(width: 320, height: 180)
    ZStack(alignment: .topLeading) {{
        Rect().fill("#ff0000").frame(width: {width}, height: 2).offset(y: 6)
    }}.frame(width: {width}, height: 80).glass(radius: 12, contentLensing: true)
}}.frame(width: 320, height: 180)
"##);
            let page = HostedPage::open(&source, [320., 180.], false);
            let shot = capture_hosted(page, Vec::new(), |_, _| {});
            (52..=55).map(|y| shot.get_pixel(160, y).0).collect::<Vec<_>>()
        };
        let square = edge(80);
        assert!(square.iter().any(|[r, g, ..]| *r > 200 && *g < 60));
        for (a, b) in square.into_iter().zip(edge(240)) {
            assert!(a.into_iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3), "{a:?} and {b:?}");
        }
    }

    #[test]
    fn baked_dark_glass_shows_what_is_behind_it() {
        let _guard = exclusive();
        let frame = ".frame(width: 60, height: 40)";
        let bare = "shadow: false, border: false";
        assert_eq!(
            baked_shot(&format!(r#"Spacer(){frame}.glass(radius: 12, appearance: "dark", look: "baked", {bare})"#)),
            baked_shot(&format!(r##"Spacer(){frame}.background("#0000004d").cornerRadius(12)"##)),
        );
    }

    #[test]
    fn baked_shadow_and_border_can_be_left_out() {
        let _guard = exclusive();
        let baked = |options: &str| {
            baked_shot(&format!(
                r#"Spacer().frame(width: 60, height: 40).glass(radius: 12, look: "baked"{options})"#
            ))
        };
        let pictures = ["", ", shadow: false", ", border: false", ", shadow: false, border: false"].map(baked);
        let unique: HashSet<Vec<u8>> = pictures.iter().map(|p| p.as_raw().clone()).collect();
        assert_eq!(unique.len(), 4);
        assert_eq!(baked(", shadow: true, border: true"), pictures[0]);
        assert_eq!(
            pictures[3],
            baked_shot(r##"Spacer().frame(width: 60, height: 40).background("#fffffff7").cornerRadius(12)"##)
        );
    }

    #[test]
    fn baked_glass_lies_on_the_fill_of_the_view() {
        let _guard = exclusive();
        let frame = ".frame(width: 60, height: 40)";
        let glass = r#".glass(radius: 12, appearance: "dark", look: "baked", shadow: false, border: false)"#;
        let below = baked_shot(&format!(r##"ZStack {{ Rect(){frame}.fill("#00aa00"); Spacer(){frame}{glass} }}"##));
        assert_eq!(baked_shot(&format!(r##"Rect(){frame}.fill("#00aa00"){glass}"##)), below);
        assert_eq!(baked_shot(&format!(r##"Spacer(){frame}.background("#00aa00"){glass}"##)), below);
    }

    #[test]
    fn baked_glass_receives_only_view_corner_radius() {
        let _guard = exclusive();
        let glass = r#"appearance: "dark", look: "baked", shadow: false"#;
        let circle = |options: &str| baked_shot(&format!("Circle().frame(width: 60, height: 60).glass({options}{glass})"));
        assert_eq!(circle(""), circle("radius: 30, "));
        assert_ne!(circle(""), circle("radius: 16, "));
        let rounded = |options: &str| {
            baked_shot(&format!("Spacer().frame(width: 60, height: 60).cornerRadius(9).glass({options}{glass})"))
        };
        assert_eq!(rounded(""), rounded("radius: 9, "));
        assert_ne!(rounded(""), rounded("radius: 16, "));
    }

    #[test]
    fn baked_path_takes_the_same_fill() {
        let _guard = exclusive();
        let path = |look: &str, fill: &str| {
            baked_shot(&format!(r#"Path("M0 0L60 0L30 40Z").fill("{fill}").frame(width: 60, height: 40){look}"#))
        };
        let baked = path(r#".glass(appearance: "dark", look: "baked", shadow: false)"#, "clear");
        assert_ne!(baked, path(r#".glass(appearance: "dark", shadow: false)"#, "clear"));
        assert_ne!(baked, path("", "clear"));
        assert_eq!(baked, path("", "#0000004d"));
    }

    #[test]
    fn panel_corners_come_from_glass_then_view_then_default() {
        let _guard = exclusive();
        assert_eq!(panel_shot(".glass()", true), panel_shot(".glass(radius: 16)", true));
        assert_ne!(panel_shot(".glass()", true), panel_shot(".glass(radius: 0)", true));
        assert_eq!(panel_shot(".cornerRadius(8).glass()", true), panel_shot(".glass(radius: 8)", true));
        assert_eq!(panel_shot(".cornerRadius(8).glass(radius: 20)", true), panel_shot(".glass(radius: 20)", true));
    }

    #[test]
    fn panel_forced_blur_is_no_lens_and_opaque_tint_covers_it() {
        let _guard = exclusive();
        let red = r##".glass(radius: 0, tint: "#ff0000", customTint: true, forceBlur: true, shadow: false, border: false)"##;
        assert_eq!(panel_shot(red, true), panel_shot(r##".background("#ff0000")"##, true));
        assert_eq!(panel_shot(red, false), panel_shot(r##".background("#ff0000")"##, false));
        assert_ne!(panel_shot(".glass(radius: 0, forceBlur: true)", false), panel_shot(".glass(radius: 0)", false));
    }

    #[test]
    fn panel_null_keeps_shadow_and_border_visible() {
        let _guard = exclusive();
        assert_ne!(panel_shot(".glass(shadow: false)", true), panel_shot(".glass()", true));
    }

    #[test]
    fn switch_thumb_fades_in_under_its_lens() {
        let _guard = exclusive();
        let src = r#"Toggle(value: false).onChange { emit("on", newValue) }"#;
        let run = |times: Vec<f64>, release_at: Option<usize>| {
            let page = HostedPage::open(src, [44., 24.], false);
            capture_hosted(page, times, move |p, idx| {
                if idx == 0 {
                    p.input_event(list(&[int(0), num(10.), num(12.), int(1)]), [10., 12.]);
                    p.input_event(list(&[int(6), num(15.), num(12.), num(3.)]), [15., 12.]);
                } else if release_at == Some(idx) {
                    p.input_event(list(&[int(1), num(15.), num(12.), vec![0], flag(false)]), [15., 12.]);
                }
            })
        };
        let rest = capture_hosted(HostedPage::open(src, [44., 24.], false), Vec::new(), |_, _| {});
        let held = run(vec![1., 2.], None);
        assert_ne!(held, rest);
        let at_release = run(vec![1., 2., 2.], Some(2));
        assert_eq!(at_release, held);
        let middle = run(vec![1., 2., 2., 2.1], Some(2));
        assert_ne!(middle, held);
        assert_ne!(middle, rest);
        let end = run(vec![1., 2., 2., 5.], Some(2));
        assert_eq!(end, rest);
    }
}

#[cfg(feature = "capture")]
#[test]
fn a_group_moves_only_the_pressed_panes_children_when_released() {
    use crate::desktop::blend::capture::shot_at;
    fn draw(release: bool) {
        let source = r##"
HStack(spacing: 4) {
    ZStack { Rect().fill("#ff0000").frame(width: 32, height: 8) }
        .frame(width: 80, height: 40).glass(radius: 12, interactive: true, contentLensing: true, lensDepth: 0).id("pane")
    ZStack { Rect().fill("#00ff00").frame(width: 32, height: 8) }
        .frame(width: 80, height: 40).glass(radius: 12)
}.glassGroup(spacing: 5)"##;
        let mut stage = GlassStage::open(source, 240., 240.);
        stage.draw_at(0.);
        let instance = stage.page.named_instance("pane").unwrap();
        let layout = stage.page.snapshot().unwrap().layout;
        let pane = layout.identity(layout.element(instance as usize).unwrap());
        stage.page.forward_glass_presses([(pane, [1., 1., 10., 0.], None)]);
        let mut scene = stage.draw_at(0.).0;
        if release {
            stage.page.forward_glass_presses([(pane, [1., 1., 0., 0.], Some((0., false)))]);
            scene = stage.draw_at(0.).0;
        }
        for item in scene.items() {
            if let host::Shape::Glass(glass) = &item.shape { host::glass(glass.clone()); }
        }
    }
    let centers = |shot: image::RgbaImage| [0, 1].map(|channel| {
        let stripe = (0..240).filter(|&x| {
            let color = shot.get_pixel(x, 120).0;
            color[channel] > 220 && color[1 - channel] < 30
        });
        let xs: Vec<_> = stripe.collect();
        assert_eq!(xs.len(), 32);
        (xs[0] + xs[31] + 1) / 2
    });
    let held = centers(shot_at("held-group", 240., 1., || draw(false)));
    let released = centers(shot_at("released-group", 240., 1., || draw(true)));
    assert_eq!(released, held);
    assert_eq!(held, [88, 162]);
}
