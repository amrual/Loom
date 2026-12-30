#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_motion::{Point, Rect, Size, menu::*, menu_bubble::*};
fn panel(body: Option<Rect>, collapsed: Option<Rect>, glass: bool, hosts: bool) -> PanelLayout {
    PanelLayout::new(B, body, collapsed, 12., glass, hosts, false)
}
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn s(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}
const B: Rect = Rect::new(0., 0., 200., 100.);
const BODY: Rect = Rect::new(10., 5., 180., 90.);
const C: Rect = Rect::new(30., 20., 80., 40.);
const V: Rect = Rect::new(100., 50., 800., 600.);
const S: Size = Size { width: 240., height: 140. };
fn frame(x: f64, y: f64) -> Rect {
    Rect { origin: p(x, y), size: S }
}
#[test]
fn testPlainPanelFillsItsBounds() {
    let a = panel(None, None, false, false);
    assert_eq!([a.shape, a.backdrop, a.effect, a.content_host, a.content], [B; 5]);
    assert_eq!([a.rim.frame, a.hairline.frame], [B, r(-0.5, -0.5, 201., 101.)])
}
#[test]
fn testBodyMovesTheContentAndBackdropButKeepsTheOuterShape() {
    let a = panel(Some(BODY), None, false, false);
    assert_eq!([a.shape, a.backdrop, a.effect, a.content], [B, BODY, BODY, BODY])
}
#[test]
fn testGlassPlacesTheEffectAtTheClipOriginAndOffsetsHostedContent() {
    let a = panel(Some(BODY), Some(C), true, true);
    assert_eq!(
        [a.shape, a.backdrop, a.effect, a.content_host, a.content],
        [C, C, r(0., 0., 80., 40.), a.effect, r(-20., -15., 180., 90.)]
    );
    assert_eq!(panel(Some(BODY), Some(C), true, false).content, BODY)
}
#[test]
fn a_panel_has_a_light_edge_inside_a_dark_one() {
    for (dark, light, line, ground) in [(false, 0.5, 0.2, 1.), (true, 0.1, 0.85, 0.16)] {
        let a = PanelLayout::new(B, None, Some(C), 12., false, false, dark);
        assert_eq!(a.rim, Edge { frame: C, width: 1., gray: 1., alpha: light, radius: 12. });
        let frame = r(29.5, 19.5, 81., 41.);
        assert_eq!(a.hairline, Edge { frame, width: 0.5, gray: 0., alpha: line, radius: 12.5 });
        assert_eq!(a.ground, ground)
    }
}
#[test]
fn only_a_collapsed_backdrop_without_glass_limits_the_hits_of_the_content() {
    assert_eq!(panel(Some(BODY), Some(C), false, false).hits, C);
    assert_eq!(panel(None, Some(C), false, false).hits, C);
    for (body, collapsed, glass) in
        [(Some(BODY), Some(C), true), (Some(BODY), Some(BODY), false), (Some(BODY), None, false), (None, None, false)]
    {
        assert!(panel(body, collapsed, glass, glass).hits.width().is_nan())
    }
}
#[test]
fn testSurfaceKeepsTheInsetAroundThePanelAndNeverGoesNegative() {
    assert_eq!(surface_size(s(120., 60.)), s(160., 100.));
    assert_eq!(panel_frame(s(160., 100.)), r(20., 20., 120., 60.));
    assert_eq!(panel_frame(s(30., 40.)), r(20., 20., 0., 0.))
}
#[test]
fn testTopPanelContentIsCenteredOnWholePointsAboveTheExtraSpace() {
    let f = r(300., 400., 101., 110.);
    assert_eq!(top_panel_content_frame(f, s(60., 70.), 40.), r(20., 40., 60., 70.));
    assert_eq!(top_panel_content_frame(f, s(120., 70.), 0.).min_x(), -10.)
}
#[test]
fn testRootFollowsTheTriggerOrTheLeadingEdgeOfTheButton() {
    let t = p(400., 400.);
    let b = Some(r(380., 380., 100., 30.));
    assert_eq!(root_frame(t, None, S, false, false), frame(382., 280.));
    assert_eq!(root_frame(t, b, S, false, false).origin, p(362., 255.));
    assert_eq!(root_frame(t, b, S, true, true).origin, p(258., 355.))
}
#[test]
fn testRootAdjustsToAnOffsetScreenButCanExtendAboveFullScreen() {
    let l = frame(90., 30.);
    let h = frame(800., 540.);
    for (a, rtl, full, q) in [
        (l, false, false, p(140., 50.)),
        (l, true, false, p(290., 50.)),
        (h, false, false, p(600., 510.)),
        (h, false, true, p(600., 540.)),
    ] {
        assert_eq!(adjusted(a, V, full, None, rtl).origin, q)
    }
}
#[test]
fn testSubmenuFlipsAtEitherEdgeAndOpensFromTheSideFacingItsParent() {
    for (rtl, x, y, z, w) in [(false, 670., 825., 475., 200.), (true, 110., -85., 290., 0.)] {
        let parent = r(x, 250., 220., 260.);
        let item = r(x + 20., 400., 180., 30.);
        let proposed = submenu_frame(item, s(160., 25.), S, rtl);
        assert_eq!(proposed.origin, p(y, 315.));
        let f = adjusted(proposed, V, false, Some(parent), rtl);
        assert_eq!(f.origin, p(z, 315.));
        assert_eq!(submenu_anchor(f, item, r(20., 20., 200., 100.)), p(w, 80.))
    }
}
#[test]
fn testAnchorUsesTheNearButtonEdgeOrClampsTheCursorToThePanel() {
    let a = |b| anchor(frame(200., 300.), p(100., 500.), b);
    assert_eq!(a(Some(r(260., 390., 40., 20.))), p(60., 70.));
    assert_eq!(a(Some(r(260., 330., 40., 20.))), p(60., 30.));
    assert_eq!(a(None), p(0., 100.))
}
#[test]
fn testTopPanelAlignsToTheVisibleOrOuterEdgeAndStaysInsideTheTopRightCorner() {
    let f = |outer| top_panel_frame(r(760., 350., 240., 300.), s(260., 70.), 40., outer);
    assert_eq!(f(false), r(760., 585., 260., 110.));
    assert_eq!(f(true), f(false).moved(20., 0.));
    assert_eq!(constrained(f(true), V, true).origin, p(640., 540.))
}
#[test]
fn testTopPanelAnchorSwitchesAtTheOverlapAndClampsToBothEdges() {
    let a = |x, y| top_panel_anchor(frame(200., 300.), r(250., y, 200., 80.), p(x, 420.));
    assert_eq!(a(240., 400.), Point::default());
    assert_eq!(a(480., 399.5), p(200., 80.));
    assert_eq!(a(300., 410.), p(50., 0.));
    let above = |x| top_panel_anchor(r(100., 100., 200., 300.), r(100., 408., 200., 40.), p(x, 0.));
    assert_eq!([above(150.), above(900.)], [p(50., 0.), p(200., 0.)])
}
#[test]
fn testAppearanceOriginFlipsBeforeClampingAndUsesTheLayerAnchor() {
    for flip in [false, true] {
        assert_eq!(appearance_origin(p(220., 25.), B, p(0.25, 0.5), flip), p(150., if flip { 25. } else { -25. }))
    }
}
#[test]
fn testResizingKeepsTheTopLeftCornerAndAddsInsetsAroundTheContent() {
    assert_eq!(resized_frame(frame(-50., 300.), s(120., 180.)), r(-50., 220., 160., 220.))
}
#[test]
fn testOnlyTheResizedMenuIsRaisedToTheLowerScreenEdge() {
    for top in [false, true] {
        assert_eq!(constrained(frame(70., 20.), V, top).origin, p(100., if top { 20. } else { 50. }))
    }
}
#[test]
fn testConstrainedShrinksMenusWiderThanTheVisibleFrame() {
    let wide = r(100., 200., 900., S.height);
    assert_eq!(constrained(wide, V, false), r(100., 200., V.width(), S.height));
    assert_eq!(constrained(frame(200., 200.), V, false), frame(200., 200.))
}
#[test]
fn testSubmenuPlacementStaysInsideANarrowVisibleFrame() {
    let narrow = r(100., 50., 300., 600.);
    let reach = narrow.inset(-INSET, -INSET);
    for size in [S, s(500., 140.)] {
        let proposed = submenu_frame(r(270., 400., 80., 30.), s(80., 30.), size, false);
        let turned = adjusted(proposed, narrow, false, Some(r(250., 250., 120., 260.)), false);
        let frame = constrained(turned, reach, false);
        assert!(frame.min_x() >= reach.min_x() && frame.max_x() <= reach.max_x(), "{frame:?}")
    }
}
#[test]
fn testAMenuTurnsBackAtTheEdgeOfItsWindow() {
    assert_eq!(fit(40., 120., 400., 0.), 40.);
    assert_eq!(fit(350., 120., 400., 0.), 230.);
    assert_eq!(fit(80., 120., 150., 4.), 26.)
}
const AWAY: Rect = Rect::new(0., 0., f64::NAN, 0.);
fn menu() -> Place {
    Place {
        shown: AWAY,
        row: AWAY,
        button: AWAY,
        source: AWAY,
        parent: AWAY,
        owner: r(200., 100., 400., 300.),
        screen: V,
        trigger: p(400., 400.),
        pointer: p(430., 380.),
        content: s(200., 100.),
        row_size: s(160., 25.),
        panel: s(260., 70.),
        strip: s(200., 60.),
        extra: 40.,
        event: 0,
        numbered: false,
        bottom: false,
        stays: false,
        inside: false,
        full: false,
        rtl: false,
        outer: false,
    }
}
#[test]
fn a_menu_opens_at_its_trigger_inside_the_screen_or_its_window() {
    let placed = menu().placed();
    assert_eq!((placed.frame, placed.anchor), (frame(382., 280.), p(0., 100.)));
    assert_eq!((placed.panel, placed.panel_anchor), (r(382., 355., 260., 110.), p(18., 110.)));
    assert_eq!(placed.strip, r(30., 40., 200., 60.));
    let window = Place { inside: true, ..menu() }.placed();
    assert_eq!((window.frame, window.anchor), (frame(182., 260.), p(198., 100.)));
    assert_eq!(window.panel, r(200., 290., 260., 110.));
    assert_eq!(Place { full: true, ..menu() }.placed().frame, frame(182., 280.));
    let corner = Place { trigger: p(890., 60.), ..menu() };
    assert_eq!(corner.placed().frame, frame(672., 50.));
    assert_eq!(Place { stays: true, ..corner }.placed().frame, frame(676., 34.));
    let nowhere = Place { owner: AWAY, screen: AWAY, outer: true, ..corner }.placed();
    assert_eq!((nowhere.frame, nowhere.panel), (frame(872., -60.), r(892., 15., 260., 110.)))
}
#[test]
fn a_menu_opens_at_its_button_and_grows_out_of_its_source() {
    let button = r(380., 380., 100., 30.);
    let below = Place { button, bottom: true, rtl: true, ..menu() };
    assert_eq!((below.placed().frame, below.placed().anchor), (frame(258., 355.), p(152., 35.)));
    let source = r(300., 500., 20., 10.);
    assert_eq!(Place { source, ..below }.placed().anchor, p(32., 100.))
}
#[test]
fn a_submenu_opens_beside_its_row_on_the_whole_screen() {
    let parent = r(670., 250., 220., 260.);
    for inside in [false, true] {
        let submenu = Place { row: r(690., 400., 180., 30.), parent, inside, ..menu() }.placed();
        assert_eq!((submenu.frame, submenu.anchor), (frame(475., 315.), p(200., 80.)))
    }
}
#[test]
fn a_shown_menu_keeps_its_top_left_corner_and_only_a_submenu_turns() {
    let grown = Place { shown: r(700., 500., 240., 140.), content: s(300., 200.), ..menu() };
    assert_eq!(grown.placed().frame, r(560., 400., 340., 240.));
    let submenu = Place { parent: r(500., 300., 220., 260.), ..grown };
    assert_eq!(submenu.placed().frame, r(205., 400., 340., 240.))
}
#[test]
fn a_menu_follows_the_pointer_only_for_numbered_button_events() {
    for event in 0..22 {
        let click = |numbered| Place { event, numbered, ..menu() }.placed();
        let pressed = event < 9 && event % 3 != 1;
        assert_eq!(click(true).cursor, if pressed { p(430., 380.) } else { p(400., 400.) });
        assert_eq!(click(true).anchor, if pressed { p(28., 80.) } else { p(0., 100.) });
        assert_eq!(click(false).cursor, p(400., 400.))
    }
}
fn bubbles(scale: f64, radius: f64, size: Size) -> Vec<Bubble> {
    let count = frame_count(duration(), 0);
    let pill = pill(radius, size.width, size.height);
    (0..count).map(|i| bubble(open(i, count), i as f64 / (count - 1) as f64, scale, pill, radius)).collect()
}
#[test]
fn testBubbleOvershootsAndSettlesExactlyAtFullSize() {
    let count = frame_count(duration(), 0);
    let values = (0..count).map(|i| open(i, count)).collect::<Vec<_>>();
    assert!((duration() - 1. / 3.).abs() <= 1e-10);
    assert_eq!([values[0], values[count - 1]], [0., 1.]);
    assert!((values.into_iter().fold(0., f64::max) - 1.00772).abs() <= 1e-5);
    assert_eq!([-0.1, 0.175, 0.5].map(opacity), [0., 0.5, 1.])
}
#[test]
fn testBubbleFramesGrowFromTheGivenScaleAndSettleOnTheRestingCorner() {
    let frames = bubbles(0.4, 12., s(200., 61.));
    let first = frames[0];
    assert_eq!(first.fraction, 0.);
    for (value, expected) in [(first.scale, 0.4), (first.opacity, 0.), (first.radius, 30.)] {
        assert!((value - expected).abs() <= 1e-6, "{value} {expected}")
    }
    assert_eq!(frames.last(), Some(&Bubble { fraction: 1., scale: 1., opacity: 1., radius: 12. }))
}
#[test]
fn testBubbleKeepsTheCornerWhenThePanelIsNoTallerThanItsRounding() {
    for height in [10., 24., 25.] {
        assert_eq!(pill(12., 200., height), 12.);
        assert!(bubbles(0.4, 12., s(200., height)).iter().all(|frame| frame.radius == 12.))
    }
    assert!(pill(12., 26., 200.) > 12.)
}
#[test]
fn testAClosedMenuFadesOnceAndIsGone() {
    assert_eq!([fade(0.), fade(0.2)], [Some(1.), None]);
    let [early, late] = [0.05, 0.15].map(|time| fade(time).unwrap());
    assert!(early > late && late > 0.)
}
