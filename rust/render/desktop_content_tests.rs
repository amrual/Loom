use super::{DesktopMeasurer, NativePage};
use loom_render::{
    drawing::{Edge, Swap, SwapMove},
    list::Trust,
    runtime::{InstanceId, Op, Page, PageEvent, PageSurface, Scroll, Size, SlotId, StateInput::{self, Bool, Double, Int, Text}},
};
use std::collections::{HashMap, HashSet};

pub(super) struct Stage<'a> {
    pub(super) page: Page<'a>,
    pub(super) host: DesktopMeasurer,
    pub(super) native: NativePage,
    pub(super) surface: PageSurface,
}

pub(super) fn run(source: &str, reduces_motion: bool, test: impl FnOnce(&mut Stage<'_>)) {
    run_sized(source, reduces_motion, Size { width: 200., height: 100. }, test);
}

pub(super) fn run_sized(source: &str, reduces_motion: bool, viewport: Size, test: impl FnOnce(&mut Stage<'_>)) {
    crate::desktop::text::tests::install_bundled();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let mut host = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport, reduces_motion, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let mut stage = Stage { page, host, surface, native: NativePage::default() };
    assert!(!stage.paint(0., &[]));
    test(&mut stage);
}

impl Stage<'_> {
    pub(super) fn paint(&mut self, now: f64, changes: &[(u32, StateInput<'_>)]) -> bool {
        let events: Vec<_> = changes.iter().map(|&(slot, value)| PageEvent::Set(SlotId(slot), value)).collect();
        self.frame(now, &events, &[])
    }

    fn frame(&mut self, now: f64, events: &[PageEvent<'_>], scrolls: &[Scroll]) -> bool {
        self.surface.now = now;
        let snapshot = self.page.step(events, scrolls, self.surface, &mut self.host).unwrap();
        self.native.shot_scene(&snapshot).unwrap();
        snapshot.moves_on
    }

    pub(super) fn swaps(&self) -> &[Swap] {
        self.page.snapshot().unwrap().display.drawing().map_or(&[], |scene| scene.swaps())
    }

    fn shown(&self) -> String {
        let snapshot = self.page.snapshot().unwrap();
        let layer = snapshot.display.layers.iter().find(|layer| snapshot.layout.identity(layer.element).0 == self.swaps()[0].id).unwrap();
        snapshot.layout.content(snapshot.session, layer.instance).unwrap().0
    }
}

#[test]
fn a_change_during_a_swap_starts_again_from_the_last_text() {
    run("state text = \"one\"\nVStack { Text(text).contentTransition(\"fade\") }", false, |stage| {
        assert_eq!(stage.shown(), "one");
        assert!(stage.paint(1., &[(0, Text("two"))]));
        assert!(stage.paint(1.1, &[]));
        let first = stage.swaps()[0];
        assert_eq!(first.turn, 1);
        assert!(first.motion.unwrap().progress > 0.);
        assert_eq!(stage.shown(), "two");
        assert!(stage.paint(1.1, &[(0, Text("three"))]));
        let next = stage.swaps()[0];
        assert_eq!((next.id, next.turn), (first.id, 2));
        assert_eq!(next.motion.unwrap().progress, 0.);
        assert!(stage.paint(1.3, &[]));
        assert!(!stage.paint(1.4, &[]));
        assert!(stage.swaps()[0].motion.is_none());
    });
}

#[test]
fn a_conditional_transition_knows_the_text_shown_before_it() {
    let source = "state text = \"one\"\nstate moves = false\nVStack { Text(text).contentTransition(moves ? \"push\" : \"\") }";
    run(source, false, |stage| {
        assert!(!stage.paint(1., &[(0, Text("two"))]));
        assert_eq!(stage.shown(), "two");
        let before = stage.swaps()[0];
        assert!(stage.paint(2., &[(0, Text("three")), (1, Bool(true))]));
        assert_eq!((stage.swaps()[0].id, stage.swaps()[0].turn), (before.id, before.turn + 1));
    });
}

#[test]
fn reduced_motion_stops_numbers_and_leaves_the_rest_to_the_document() {
    run(r#"state n = 1
VStack { Text("\(n)").counter() Text("\(n)").contentTransition("pushNumeric") }"#, true, |stage| {
        assert!(!stage.paint(1., &[(0, Int(2))]));
    });
    run(r#"state n = 1
VStack { Text("\(n)").contentTransition("push") }"#, true, |stage| {
        assert!(stage.paint(1., &[(0, Int(2))]));
        assert_eq!(stage.swaps()[0].motion.unwrap().movement, SwapMove::Push(Edge::Bottom));
    });
}

#[test]
fn a_changed_text_leaves_as_it_looked_last() {
    let source = r##"state text = "one"
state lead = 0
state tone = 1.0
state ink = "#ff0000"
VStack(align: .start) { HStack(spacing: 0) { Rect().frame(width: lead, height: 10) HStack { Text(text).foreground(ink).opacity(tone).contentTransition("push") } } }.fillWidth()"##;
    let red = [1., 0., 0., 1.];
    for (change, lead, tone, ink) in [
        ((1, Int(30)), 30., 1., red), ((2, Double(0.5)), 0., 0.5, red), ((3, Text("#00ff00")), 0., 1., [0., 1., 0., 1.]),
    ] {
        run(source, false, |stage| {
            assert!(!stage.paint(1., &[change]));
            let before = stage.swaps()[0];
            let snapshot = stage.page.snapshot().unwrap();
            let (layer, color) = snapshot.display.layers.iter().enumerate().find_map(|(i, layer)| {
                snapshot.display.ops(i).iter().find_map(|op| match op {
                    Op::Text { color, .. } => Some((*layer, *color)),
                    _ => None,
                })
            }).unwrap();
            assert_eq!(snapshot.layout.identity(layer.element).0, before.id);
            assert!(stage.paint(2., &[(0, Text("two")), (1, Int(60)), (2, Double(0.25)), (3, Text("#0000ff"))]));
            let next = stage.swaps()[0];
            assert_eq!((next.id, next.turn), (before.id, before.turn + 1));
            assert_eq!((layer.frame.x, layer.opacity, color), (lead, tone, ink));
        });
    }
}

#[test]
fn a_text_that_is_drawn_twice_keeps_its_swap() {
    let source = "state text = \"one\"\nVStack { VStack { Text(text).contentTransition(\"push\") }.replicate(2, x: 40) }";
    run(source, false, |stage| {
        assert_eq!(stage.shown(), "one");
        assert!(stage.paint(1., &[(0, Text("two"))]));
        let first = stage.swaps()[0];
        assert!(stage.paint(1.1, &[]));
        assert!(stage.swaps().iter().all(|swap| swap.id == first.id && swap.turn == first.turn && swap.motion.is_some()));
    });
}

#[test]
fn a_recycled_row_does_not_animate_from_its_old_text() {
    let source = r#"state rows = range(0, 400)
VStack { ScrollView { List { for row in rows { Text("row \(row)").contentTransition("fade").frame(height: 20) } } }.frame(width: 200, height: 100) }"#;
    run(source, false, |stage| {
        let instance = stage.page.scroll_instance(None).unwrap();
        let mut rows = HashMap::<_, HashSet<_>>::new();
        for frame in 1..=20 {
            let scroll = Scroll { instance, distance: f64::from(frame) * 90. };
            stage.frame(f64::from(frame) / 60., &[], &[scroll]);
            let snapshot = stage.page.snapshot().unwrap();
            let scene = snapshot.display.drawing().unwrap();
            assert_eq!(scene.wake, None, "{frame}");
            assert_eq!(scene.next_wake(), Some(1.), "{frame}");
            for swap in stage.swaps() {
                assert!(swap.motion.is_none());
                let instance = snapshot.layout.mounted_instance(InstanceId(swap.id)).unwrap();
                let element = snapshot.layout.element(instance as usize).unwrap();
                let text = snapshot.layout.content(snapshot.session, instance).unwrap().0;
                rows.entry(element).or_default().insert(text);
            }
        }
        assert!(rows.values().any(|texts| texts.len() > 1));
    });
}

#[cfg(feature = "capture")]
#[path = "desktop_first_line_tests.rs"]
mod first_line_tests;
