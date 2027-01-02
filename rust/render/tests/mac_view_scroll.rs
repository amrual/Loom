//! The Rust page answers what the Mac's layer tests of scrolling asked of the Swift drawing that is gone.
//! Each test keeps the document and the numbers of the Swift test it replaces.
#![forbid(unsafe_code)]

pub mod desktop_input;

use desktop_input::{Screen, at};
use loom_runtime::{
    controls::Point,
    display::{Effect, Op, Step},
    layout::box_model::Size,
    model::{Frame, Trust},
    page::{Page, Surface},
    session::Input,
};

const WIDTH: f64 = 300.;

fn size(width: f64, height: f64) -> Surface {
    Surface { viewport: Size { width, height }, renders_frames: true, ..Surface::default() }
}

#[test]
fn prepending_rows_respects_each_held_key_until_its_list_scrolls_even_by_zero() {
    use desktop_input::{Host, compiled};
    use loom_runtime::{model::{SlotId, Value}, session::Event};

    let document = compiled(include_str!("../../../Tests/Fixtures/held-two-scrolls.loom"));
    let surface = size(200., 300.);
    let rows_a: Vec<_> = (-9..=30).map(Input::Int).collect();
    let rows_b: Vec<_> = (91..=130).map(Input::Int).collect();
    for (both, release, expected) in [(false, false, [400., 0.]), (true, false, [400., 400.]), (true, true, [0., 400.])] {
        let mut page = Page::open_owned(&document, Trust::Untrusted, &[], &[], surface, &mut Host).unwrap();
        let initial = [
            Event::Set(SlotId(1), Input::List(&rows_a[10..])),
            Event::Set(SlotId(2), Input::List(&rows_b[10..])),
        ];
        page.step(&initial, &[], surface, &mut Host).unwrap();
        let a = page.scroll_instance(Some("a")).unwrap();
        let b = page.scroll_instance(Some("b")).unwrap();
        assert_ne!(a, b);
        let first = page.scroll_instance(None).unwrap();
        assert_eq!(first, a);
        assert_eq!(page.scroll_instance(Some("a")), Some(a));
        assert_eq!(page.scroll_instance(Some("missing")), None);
        assert!(page.named_instance("a1").is_some());
        assert_eq!(page.scroll_instance(Some("a1")), None);
        let owners = [a, b].map(|id| page.session().instances()[id as usize].identity);
        let mut anchor = |scroll: u32| {
            let layout = page.snapshot().unwrap().layout;
            let element = layout.element(scroll as usize).unwrap();
            let (list, index, y) = layout.held_row_in_view(element, 0.).unwrap();
            let index = index as u32;
            let Value::Int(key) = page.with_session(|s| s.with_row_keys(list, index..index + 1, |_, keys| keys[0])).unwrap() else {
                panic!("expected an integer row key");
            };
            (key, y)
        };
        let (key_a, y_a) = anchor(first);
        let (key_b, y_b) = anchor(b);
        assert_eq!((key_a, y_a), (1, 50.));
        assert_eq!((key_b, y_b), (101, 0.));
        assert_eq!(anchor(a), (key_a, y_a));
        assert_eq!(anchor(b), (key_b, y_b));
        page.hold_row(Some(a), Some(Input::Int(key_a)), y_a, false).unwrap();
        if both {
            page.hold_row(Some(b), Some(Input::Int(key_b)), y_b, false).unwrap();
        }
        if release {
            page.scroll_by_key(owners[0], 0., false).unwrap();
            page.step(&[], &[], surface, &mut Host).unwrap();
        }
        let prepended = [
            Event::Set(SlotId(1), Input::List(&rows_a)),
            Event::Set(SlotId(2), Input::List(&rows_b)),
        ];
        let changes = if both { &prepended[..] } else { &prepended[..1] };
        page.step(changes, &[], surface, &mut Host).unwrap();
        let offsets = ["a", "b"].map(|name| {
            let id = page.scroll_instance(Some(name)).unwrap();
            let layout = page.snapshot().unwrap().layout;
            let element = layout.element(id as usize).unwrap();
            (layout.identity(element), layout.layout.offset(element).y)
        });
        assert_eq!(offsets, [(owners[0], expected[0]), (owners[1], expected[1])]);
        assert_eq!(page.inspected_frame(page.named_instance("a1").unwrap()).unwrap().y, if release { 450. } else { 50. });
        assert_eq!(page.inspected_frame(page.named_instance("b101").unwrap()).unwrap().y, 0.);
    }
}

/// `HorizontalScrollViewTests.source`, with ids on the two scroll views.
fn strip_page(count: usize, reveal: &str, center: bool) -> String {
    let center = if center { ", justify: .center" } else { "" };
    format!(
        r#"
state count = {count}
state selected = "{reveal}"
ScrollView {{
    VStack(spacing: 0) {{
        Rect().frame(height: 300).fillWidth()
        ScrollView(.horizontal, reveal: selected{center}) {{
            Spacer().frame(width: 5)
            for i in range(count) key i {{ Rect().frame(width: 90, height: 74).background(.card).id("t\(i)").onTap {{ emit("open", i) }} }}
            Spacer().frame(width: 10)
        }}.id("strip")
        Rect().frame(height: 400).fillWidth()
    }}
}}.id("page")
"#
    )
}

fn open(count: usize, reveal: &str, center: bool, right_to_left: bool) -> Screen {
    let mut surface = size(WIDTH, 400.);
    surface.right_to_left = right_to_left;
    Screen::open(&strip_page(count, reveal, center), surface)
}

const ON_STRIP: Point = Point { x: 150., y: 330. };

fn strip(screen: &Screen) -> f64 {
    screen.offset("strip").x
}

fn select(screen: &mut Screen, target: &str) {
    screen.set("selected", Input::Text(target));
    screen.frame();
}

/// Lets a reveal that moves come to rest.
fn rest(screen: &mut Screen) {
    screen.frame_at(screen.now + 5.);
}

#[test]
fn revealing_a_card_moves_its_strip_and_then_its_containing_list() {
    use loom_runtime::controls::batch::Input as Touch;

    let mut screen = open(12, "", false, false);
    let strip_id = screen.page.named_instance("strip").unwrap();
    let list_id = screen.page.named_instance("page").unwrap();
    let reveal = |screen: &mut Screen, name: &str| {
        let card = screen.page.named_instance(name).unwrap();
        for (instance, distance) in screen.page.reveal_steps(card).unwrap() {
            if distance != 0. {
                screen.input(&[Touch::ScrollBy { instance, distance }]);
            }
        }
    };
    reveal(&mut screen, "t9");
    assert_eq!((strip(&screen), screen.offset("page").y), (605., 0.));
    screen.scroll(ON_STRIP, 605., 0., true);
    assert_eq!((strip(&screen), screen.offset("page").y), (0., 0.));
    reveal(&mut screen, "t9");
    assert_eq!((strip(&screen), screen.offset("page").y), (605., 0.));
    screen.input(&[Touch::ScrollBy { instance: strip_id, distance: -605. }]);
    screen.input(&[Touch::ScrollBy { instance: list_id, distance: 374. }]);
    assert_eq!((strip(&screen), screen.offset("page").y), (0., 374.));
    reveal(&mut screen, "t1");
    assert_eq!((strip(&screen), screen.offset("page").y), (0., 300.));
}

#[test]
fn a_tap_in_a_scrolled_strip_hits_the_card_under_the_pointer() {
    use loom_runtime::controls::batch::Input as Touch;

    let mut screen = open(12, "", false, false);
    let instance = screen.page.named_instance("strip").unwrap();
    screen.input(&[Touch::ScrollBy { instance, distance: 200. }]);
    assert_eq!(strip(&screen), 200.);
    let hit = screen.page.hit_target(ON_STRIP, |_, target| target.control.tap).unwrap().unwrap();
    assert_eq!(hit.instance, screen.page.named_instance("t3").unwrap());
}

// testVerticalDeltasMoveTheStripAndNeverTheList
#[test]
fn vertical_deltas_move_the_strip_and_never_the_list() {
    let mut screen = open(12, "", false, false);
    screen.scroll(ON_STRIP, 0., -40., true);
    assert_eq!((strip(&screen), screen.offset("page").y), (40., 0.));
    screen.scroll(ON_STRIP, 0., 25., true);
    assert_eq!(strip(&screen), 15.);
    screen.scroll(ON_STRIP, 0., 500., true);
    assert_eq!(strip(&screen), 0.);
    screen.scroll(ON_STRIP, 0., -100_000., true);
    assert_eq!(strip(&screen), 795., "5 + 12 cards of 90 + 10, less the width of 300");
    assert_eq!(screen.offset("page").y, 0.);
}

#[test]
fn outside_the_strip_the_list_scrolls() {
    let mut screen = open(12, "", false, false);
    screen.scroll(at(150., 200.), 0., -40., true);
    assert_eq!(screen.offset("page").y, 40.);
    assert_eq!(strip(&screen), 0.);
}

#[test]
fn two_wheel_lines_move_the_strip_24_points() {
    use loom_runtime::controls::{batch::Input as Touch, wheel::Phase};

    let mut surface = size(WIDTH, 400.);
    surface.host_row_tracks = true;
    let mut screen = Screen::open(&strip_page(12, "", false), surface);
    screen.input(&[
        Touch::WheelRules { rolls: false, embedded: false },
        Touch::Wheel {
            point: ON_STRIP,
            dx: 0.,
            dy: -2.,
            phase: Phase::None,
            momentum: Phase::None,
            precise: false,
            modifiers: 0,
            inverted: false,
        },
    ]);
    assert_eq!(strip(&screen), 24.);
    assert_eq!(screen.offset("page").y, 0.);
}

// testTheFirstFrameIsAlreadyRevealed
#[test]
fn the_first_frame_is_already_revealed() {
    let screen = open(12, "t8", false, false);
    assert_eq!(strip(&screen), 620.);
}

// testTheFirstCenteredRevealDoesNotAnimateAfterStartingWithoutATarget
#[test]
fn a_first_centered_reveal_after_no_target_does_not_animate() {
    let mut screen = open(12, "", true, false);
    select(&mut screen, "t8");
    assert_eq!(strip(&screen), 620.);
    assert!(!screen.page.snapshot().unwrap().moves_on);
}

// testReselectingTheSameTargetAfterClearingRevealsItAgain
#[test]
fn a_target_selected_again_after_clearing_is_revealed_again() {
    for center in [false, true] {
        let mut screen = open(12, "t8", center, false);
        assert_eq!(strip(&screen), 620.);
        select(&mut screen, "");
        assert_eq!(strip(&screen), 620., "clearing the target keeps the offset");
        screen.scroll(ON_STRIP, 0., 620., true);
        assert_eq!(strip(&screen), 0.);
        select(&mut screen, "t8");
        assert_eq!(screen.page.snapshot().unwrap().moves_on, center, "only a centered reveal moves there");
        rest(&mut screen);
        assert_eq!(strip(&screen), 620.);
    }
}

// testCenterRevealSpringsTheContentAndAWheelCancelsIt
#[test]
fn a_centered_reveal_springs_and_a_wheel_ends_it() {
    let mut screen = open(12, "t8", true, false);
    assert_eq!(strip(&screen), 620.);
    assert!(!screen.page.snapshot().unwrap().moves_on, "the first reveal is not animated");
    select(&mut screen, "t2");
    assert!(screen.page.snapshot().unwrap().moves_on);
    screen.scroll(ON_STRIP, 0., -40., true);
    screen.lift();
    let held = strip(&screen);
    rest(&mut screen);
    assert_eq!(strip(&screen), held, "the wheel took the strip from the reveal");
}

// testDirectionChangesRevealTheSameTargetAgain
#[test]
fn a_change_of_direction_reveals_the_target_again() {
    let mut screen = open(12, "t8", true, false);
    for right_to_left in [true, false] {
        screen.surface.right_to_left = right_to_left;
        screen.frame();
        rest(&mut screen);
        let (tile, area) = (screen.place("t8"), screen.place("strip"));
        let (middle, of_area) = (tile.x + tile.width / 2., area.x + area.width / 2.);
        assert!((middle - of_area).abs() <= 0.5, "{right_to_left}: {middle} {of_area}");
    }
}

// testNarrowingKeepsAVisibleTargetWithoutUndoingManualScroll
#[test]
fn narrowing_keeps_a_visible_target_and_leaves_a_manual_scroll() {
    for center in [false, true] {
        let mut screen = open(12, "t8", center, false);
        for (width, offset) in [(190., 625.), (130., 685.)] {
            screen.surface.viewport.width = width;
            screen.frame();
            rest(&mut screen);
            assert_eq!(strip(&screen), offset, "{center} {width}");
            let (tile, area) = (screen.place("t8"), screen.place("strip"));
            assert!(tile.x >= area.x && tile.x + tile.width <= area.x + area.width);
        }
        screen.scroll(at(50., 330.), 0., 1000., true);
        screen.lift();
        screen.surface.viewport.width = 110.;
        screen.frame();
        rest(&mut screen);
        assert_eq!(strip(&screen), 0.);
    }
}

// testNarrowingUsesTheNewPositionWhenTheStripReflows
#[test]
fn narrowing_uses_the_new_place_when_the_strip_reflows() {
    let source = r#"
state leading = 220
ScrollView(.horizontal, reveal: "item") {
    Spacer().frame(width: leading)
    Rect().frame(width: 50, height: 40).id("item")
    Spacer().frame(width: 520 - leading)
}
"#;
    let mut screen = Screen::open(source, size(300., 40.));
    assert_eq!(screen.place("item").x, 220.);
    screen.set("leading", Input::Int(20));
    screen.surface.viewport.width = 200.;
    screen.frame();
    rest(&mut screen);
    assert_eq!(screen.place("item").x, 20.);
}

// testADocumentCollapsesAHeaderWithHysteresisFromTheOffsetBinding
#[test]
fn a_document_collapses_a_header_with_hysteresis_from_the_offset_binding() {
    let source = r#"
state y = 0
state collapsed = false
state toggles = []
VStack(spacing: 0) {
    Rect().frame(height: collapsed ? 56 : 200).fillWidth().id("header")
    ScrollView(offset: $y) {
        List { for i in range(60) key i { Text("Row \(i)").frame(height: 40).fillWidth() } }
    }.onChange {
        if !collapsed && newValue >= 0.6 * 100 {
            collapsed = true
            toggles.append(newValue)
        } else if collapsed && newValue <= 0.5 * 100 {
            collapsed = false
            toggles.append(newValue)
        }
    }.grow().id("s")
}
"#;
    let mut screen = Screen::open(source, size(400., 600.));
    let toggles = |screen: &Screen| {
        let session = screen.page.snapshot().unwrap().session;
        let loom_runtime::model::Value::List(list) = screen.value("toggles") else { panic!() };
        let items = session.values().list(list).unwrap();
        items.iter().map(|value| session.values().text(*value).unwrap()).collect::<Vec<_>>()
    };
    let to = |screen: &mut Screen, value: f64| {
        let from = screen.offset("s").y;
        let area = screen.place("s");
        screen.scroll(at(100., area.y + 100.), 0., from - value, true);
        screen.frame();
        assert_eq!(screen.offset("s").y, value);
    };
    assert_eq!(screen.place("header").height, 200.);
    for value in [10., 30., 59.] {
        to(&mut screen, value);
    }
    assert_eq!(toggles(&screen), Vec::<String>::new());
    to(&mut screen, 61.);
    assert_eq!(toggles(&screen), ["61"]);
    assert_eq!(screen.place("header").height, 56.);
    for value in [55., 52., 51., 58., 70.] {
        to(&mut screen, value);
    }
    assert_eq!(toggles(&screen), ["61"]);
    to(&mut screen, 49.);
    assert_eq!(toggles(&screen), ["61", "49"]);
    assert_eq!(screen.place("header").height, 200.);
}

/// A screen whose page also keeps the list of what it draws.
fn drawing_screen(source: &str, surface: Surface) -> Screen {
    let bytes: &'static [u8] = desktop_input::compiled(source).leak();
    let page = Page::open_scene_only_with_environment(bytes, Trust::App, &[], &[], Default::default(), surface, &mut desktop_input::Host).unwrap();
    let mut screen = Screen { page, surface, now: 0., events: Vec::new(), calls: Vec::new(), hears_wheel: false, rolls: false, moves: false, glide_from: None, touched: None };
    screen.frame();
    screen
}

/// The frames of the shapes the page draws, with the moves of their groups.
fn drawn(screen: &Screen) -> Vec<Frame> {
    let snapshot = screen.page.snapshot().unwrap();
    let commands = &snapshot.display.drawing().unwrap().commands;
    let mut frames = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let Step::Fill { shell, .. } = command.step else { continue };
        let mut frame = shell.frame;
        for (at, group) in commands[..index].iter().enumerate() {
            let Step::Group { effect: Effect::Transform(by), end } = group.step else { continue };
            if at < index && index < end as usize {
                frame = Frame { x: by.a * frame.x + by.tx, y: by.d * frame.y + by.ty, width: by.a * frame.width, height: by.d * frame.height };
            }
        }
        frames.push(frame);
    }
    frames
}

// testCardsFarOutsideTheStripHaveNoLayers
#[test]
fn cards_far_outside_the_strip_are_not_drawn() {
    let mut screen = drawing_screen(&strip_page(40, "", false), size(WIDTH, 400.));
    let cards = |screen: &mut Screen| {
        let found: Vec<f64> = drawn(screen).into_iter().filter(|frame| frame.width == 90.).map(|frame| frame.x).collect();
        assert!(!found.is_empty());
        found
    };
    let first = cards(&mut screen);
    assert!(first.iter().any(|&x| x == 5.));
    assert!(first.iter().all(|&x| x < 3. * WIDTH), "{first:?}");
    screen.scroll(ON_STRIP, 0., -3000., true);
    let later = cards(&mut screen);
    assert!(later.iter().all(|&x| x > -3. * WIDTH && x < 3. * WIDTH), "{later:?}");
}

// testAJumpLeavesNoEmptyPlace
#[test]
fn a_jump_leaves_no_empty_place() {
    let source = r##"
ScrollView {
    List(spacing: 8) {
        for i in range(1000) key i {
            VStack(spacing: 4, alignment: .leading) {
                Text("Row \(i)").font(size: 13)
                if i < 14 { for j in range(8) { Text("Line \(j)").font(size: 40) } }
            }.padding(8).fillWidth().background("#c0e0ff")
        }
    }
}.background("#ff0000").id("list")
"##;
    let mut screen = drawing_screen(source, size(300., 900.));
    let point = at(100., 100.);
    for k in 0..200 {
        let target = screen.end("list") * f64::from(k * 7919 % 1000) / 1000.;
        screen.scroll(point, 0., screen.offset("list").y - target, true);
        screen.frame();
        let end = screen.end("list");
        let lowest = drawn(&screen).into_iter().filter(|frame| frame.height < 900.).map(|frame| frame.y + frame.height).fold(0., f64::max);
        let shown = 900_f64.min(end + 900. - screen.offset("list").y);
        assert!(shown - lowest <= 10., "jump {k}: rows end at {lowest} of {shown}");
    }
}

// testTextIsDrawnBeforeAFlingBringsItIntoView
#[test]
fn text_is_drawn_before_a_fling_brings_it_into_view() {
    let source = r#"
ScrollView {
    List(spacing: 0) {
        for i in range(2000) key i {
            if i % 25 == 0 { Text("Section \(i)").font(size: 12).padding(6).fillWidth().background(.surface).sticky() }
            else {
                HStack(spacing: 8) {
                    VStack(spacing: 3, alignment: .leading) { Text("Title \(i)").font(size: 14, weight: "semibold"); Text("Details of the row \(i)").font(size: 13) }.grow()
                    Progress(0.5).frame(width: 40)
                }.padding(9).fillWidth()
            }
        }
    }
}.id("list")
"#;
    let mut screen = drawing_screen(source, size(320., 600.));
    let point = at(100., 100.);
    let start = screen.offset("list").y;
    for step in 0..66 {
        let delta = if step < 7 { -120. } else { -120. * 0.95_f64.powi(step - 7) };
        screen.scroll(point, 0., delta, true);
        screen.frame();
        let texts = texts(&screen);
        let shown: Vec<_> = texts.iter().filter(|frame| frame.y < 600. && frame.y + frame.height > 0.).collect();
        assert!(shown.len() > 10, "frame {step}: {shown:?}");
        let highest = shown.iter().map(|frame| frame.y).fold(600., f64::min);
        let lowest = shown.iter().map(|frame| frame.y + frame.height).fold(0., f64::max);
        assert!(highest < 60. && lowest > 540., "frame {step}: text from {highest} to {lowest}");
    }
    assert!(screen.offset("list").y - start > 2000.);
}

/// The frames of the texts the page draws, with the moves of their groups.
fn texts(screen: &Screen) -> Vec<Frame> {
    let snapshot = screen.page.snapshot().unwrap();
    let commands = &snapshot.display.drawing().unwrap().commands;
    let mut frames = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let Step::Content(Op::Text { mut frame, .. }) = command.step else { continue };
        for (at, group) in commands[..index].iter().enumerate() {
            let Step::Group { effect: Effect::Transform(by), end } = group.step else { continue };
            if at < index && index < end as usize {
                frame = Frame { x: by.a * frame.x + by.tx, y: by.d * frame.y + by.ty, width: by.a * frame.width, height: by.d * frame.height };
            }
        }
        frames.push(frame);
    }
    frames
}

// DeclaredRowSlideTests
const THREAD: &str = r#"
state rows = []
state selecting = false
ScrollView(anchor: .bottom) {
    List(spacing: 0) {
        for row in rows key row.id {
            HStack(spacing: 0) {
                Rect().fill(.accent).frame(width: selecting ? 44 : 0, height: 22)
                Rect().fill(.accent).frame(width: 120, height: row.height).animation(.snappy).id("part-\(row.id)")
                Spacer()
            }.fillWidth()
        }
    }
}.grow().id("thread")
"#;

fn thread() -> Screen {
    let rows: Vec<Input<'static>> = (0..80i64)
        .map(|i| {
            let height = if i % 5 == 0 { 210 } else { 24 + i * 37 % 60 };
            Input::Record(vec![("id", Input::Int(i)), ("height", Input::Double(height as f64))].leak())
        })
        .collect();
    let mut screen = drawing_screen(THREAD, size(300., 400.));
    screen.set("rows", Input::List(rows.leak()));
    screen.frame_at(10.);
    screen
}

/// The drawn parts: element and left and top edges.
fn parts(screen: &Screen) -> Vec<(u32, f64, f64)> {
    let snapshot = screen.page.snapshot().unwrap();
    let commands = &snapshot.display.drawing().unwrap().commands;
    let mut found = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let Step::Fill { shell, .. } = command.step else { continue };
        let mut frame = shell.frame;
        if frame.width != 120. {
            continue;
        }
        for (at, group) in commands[..index].iter().enumerate() {
            let Step::Group { effect: Effect::Transform(by), end } = group.step else { continue };
            if at < index && index < end as usize {
                frame = Frame { x: by.a * frame.x + by.tx, y: by.d * frame.y + by.ty, width: by.a * frame.width, height: by.d * frame.height };
            }
        }
        found.push((command.element, frame.x, frame.y));
    }
    found
}

/// Scrolls towards older rows and returns the parts that stayed drawn and moved.
fn shifted(screen: &mut Screen) -> Vec<(u32, f64, f64)> {
    let before = parts(screen);
    screen.scroll(at(100., 200.), 0., 90., true);
    screen.frame_at(screen.now);
    parts(screen).into_iter().filter(|&(element, _, y)| before.iter().any(|&(old, _, was)| old == element && was != y)).collect()
}

// testARowThatOnlyFollowsItsListStartsNoSlide
#[test]
fn a_row_that_only_follows_its_list_starts_no_slide() {
    let mut screen = thread();
    let mut followed = 0;
    for _ in 0..20 {
        for (_, x, _) in shifted(&mut screen) {
            followed += 1;
            assert_eq!(x, 0.);
        }
    }
    assert!(followed > 0);
}

// testARunningSlideContinuesWhileTheListShifts
#[test]
fn a_running_slide_continues_while_the_list_shifts() {
    let mut screen = thread();
    screen.set("selecting", Input::Bool(true));
    screen.frame_at(screen.now);
    let first = parts(&screen);
    assert!(!first.is_empty() && first.iter().all(|&(_, x, _)| x.abs() < 1e-6), "the slide starts 44 to the left: {first:?}");
    screen.frame_at(screen.now + 0.05);
    let under_way = parts(&screen)[0].1;
    assert!(under_way > 0. && under_way < 44., "{under_way}");
    let mut continued = 0;
    for _ in 0..3 {
        for (_, x, _) in shifted(&mut screen) {
            if x != 44. {
                continued += 1;
                assert!(x >= under_way - 1e-6 && x < 44., "{x} {under_way}");
            }
        }
    }
    assert!(continued > 0);
}

// testARowThatMovesInItsListSlidesFromWhereItWasShown
#[test]
fn a_row_that_moves_in_its_list_slides_from_where_it_was_shown() {
    let mut screen = thread();
    let start = parts(&screen);
    screen.set("selecting", Input::Bool(true));
    screen.frame_at(screen.now);
    screen.set("selecting", Input::Bool(false));
    screen.frame_at(screen.now);
    for (element, x, y) in parts(&screen) {
        assert!((0. ..=44.).contains(&x), "{x}");
        if let Some(&(_, _, was)) = start.iter().find(|&&(old, ..)| old == element) {
            assert!((y - was).abs() < 0.001);
        }
    }
    screen.frame_at(screen.now + 5.);
    assert!(parts(&screen).iter().all(|&(_, x, _)| x.abs() < 1e-6));
}

// testAStripScrolledFarFromItsTabStaysThereWhenItGrows
#[test]
fn a_strip_scrolled_far_from_its_target_stays_when_it_grows() {
    for center in ["", ", justify: .center"] {
        let source = format!(
            r#"
state count = 200
ScrollView(.horizontal, reveal: "t20"{center}) {{
    List(.horizontal, spacing: 0) {{ for i in range(count) key i {{ Rect().frame(width: 36, height: 20).id("t\(i)") }} }}
}}.fillWidth().id("strip")
"#
        );
        let mut screen = Screen::open(&source, size(200., 40.));
        assert!(strip(&screen) > 0.);
        while strip(&screen) < 5000. {
            screen.scroll(at(100., 20.), 0., -400., true);
        }
        screen.lift();
        let held = strip(&screen);
        screen.set("count", Input::Int(201));
        for _ in 0..2 {
            screen.frame();
            assert_eq!(strip(&screen), held, "{center}");
        }
        rest(&mut screen);
        assert_eq!(strip(&screen), held, "{center}");
    }
}

// testAStripOfGroupsStaysWhereItWasScrolledWhenItsBadgeChanges
#[test]
fn a_strip_of_groups_stays_where_it_was_scrolled_when_its_badge_changes() {
    for center in ["", ", justify: .center"] {
        let source = format!(
            r#"
state badge = 5
ScrollView(.horizontal, reveal: "t10"{center}) {{
    HStack(spacing: 0) {{
        Rect().frame(width: badge, height: 5)
        List(.horizontal, spacing: 0) {{ for g in range(1) key g {{ List(.horizontal, spacing: 0) {{ for t in range(100) key t {{ Rect().frame(width: 50, height: 20).id("t\(t)") }} }} }} }}
    }}
}}.frame(height: 40).fillWidth().id("strip")
"#
        );
        let mut screen = Screen::open(&source, size(200., 40.));
        while strip(&screen) < 2600. {
            screen.scroll(at(100., 20.), 0., -100., true);
        }
        screen.lift();
        let held = strip(&screen);
        for badge in [25, 5, 25] {
            screen.set("badge", Input::Int(badge));
            screen.frame();
            assert_eq!(strip(&screen), held, "{badge}{center}");
            rest(&mut screen);
            assert_eq!(strip(&screen), held, "{badge}{center} at rest");
        }
    }
}

// testALazyListCostsTheSameAtAHundredAndAHundredThousandRows
#[test]
fn a_lazy_list_costs_the_same_at_a_hundred_and_at_almost_a_hundred_thousand_rows() {
    let work = |rows: usize| {
        let source = format!(
            r#"
state first = 0
state tall = -1
ScrollView {{
    VStack(spacing: 0) {{
        Text("Header")
        List(spacing: 2) {{
            for i in range(first, {rows}) key i {{
                HStack {{ Text("Item"); Spacer(); Rect().frame(width: 20, height: i == tall ? 60 : 20) }}.padding(horizontal: 10, vertical: 6)
            }}
        }}
    }}
}}.id("list")
"#
        );
        let mut screen = Screen::open(&source, size(320., 600.));
        let counts = |screen: &Screen| {
            let engine = &screen.page.snapshot().unwrap().layout.layout;
            [engine.measure_count, engine.place_count, engine.arrange_count, screen.page.session().instances().len()]
        };
        let mut before = counts(&screen);
        let mut steps = vec![before];
        let mut note = |screen: &mut Screen| {
            screen.frame();
            let now = counts(screen);
            steps.push([now[0] - before[0], now[1] - before[1], now[2] - before[2], now[3]]);
            before = now;
        };
        for distance in [-1200., -300., 450.] {
            screen.scroll(at(100., 300.), 0., distance, true);
            note(&mut screen);
        }
        assert_eq!(screen.offset("list").y, 1050.);
        screen.set("first", Input::Int(-1));
        note(&mut screen);
        screen.set("tall", Input::Int(35));
        note(&mut screen);
        steps
    };
    let small = work(100);
    assert_eq!(small, work(99_000));
    assert!(small.iter().flatten().all(|&count| count < 1000), "{small:?}");
    assert!(small[1][0] > 0 && small[5][0] > 0, "{small:?}");
}

fn fill_numbered_items(screen: &mut Screen, count: i64) {
    let ids: Vec<_> = (0..count).map(|id| [("id", Input::Int(id))]).collect();
    let items: Vec<_> = ids.iter().map(|row| Input::Record(row)).collect();
    screen.set("items", Input::List(&items));
    screen.frame();
}

#[test]
fn reveal_finds_both_shapes_of_an_unrealised_row() {
    let mut screen = Screen::open(include_str!("../../../Tests/Fixtures/platform-scroll-unrealized.loom"), size(347., 400.));
    fill_numbered_items(&mut screen, 2000);
    assert_eq!(screen.page.named_instance("c1500"), None);
    assert!(screen.page.reveal_row("c1500", 1., false, false));
    screen.frame();
    let y = screen.place("c1500").y;
    assert!(y >= -0.5 && y + 40. <= 400.5, "{y}");
    let scroll = screen.page.scroll_instance(None).unwrap();
    let id = screen.page.session().instances()[scroll as usize].identity;
    assert!(screen.page.scroll_offsets(id).unwrap().0.y > 10_000.);
    assert!(screen.page.reveal_row("c1001", 1., false, false));
    screen.frame();
    assert!(screen.page.named_instance("c1001").is_some());
    assert!(!screen.page.reveal_row("missing", 1., false, false));
}

#[test]
fn an_initial_column_target_survives_an_empty_list_then_moves_to_a_distant_column() {
    let mut screen = Screen::open(include_str!("../../../Tests/Fixtures/platform-scroll-column.loom"), size(300., 30.));
    fill_numbered_items(&mut screen, 300);
    let frame = screen.place("c250");
    assert!(frame.x >= -0.5 && frame.x + frame.width <= 300.5, "{frame:?}");
    select(&mut screen, "c20");
    let frame = screen.place("c20");
    assert!(frame.x >= -0.5 && frame.x + frame.width <= 300.5, "{frame:?}");
}

#[test]
fn a_plain_strip_prefers_vertical_deltas_and_passes_the_wheel_when_it_fits() {
    let mut screen = open(12, "", false, false);
    screen.scroll(ON_STRIP, -30., 0., true);
    assert_eq!(strip(&screen), 30.);
    screen.scroll(ON_STRIP, 50., -10., true);
    assert_eq!(strip(&screen), 40.);

    let mut fitting = open(2, "", false, false);
    fitting.scroll(ON_STRIP, 0., -40., true);
    assert_eq!((strip(&fitting), fitting.offset("page").y), (0., 40.));
}

#[test]
fn a_wheel_moves_the_tappable_card_under_the_pointer() {
    let mut screen = open(12, "", false, false);
    screen.scroll(ON_STRIP, -200., 0., true);
    assert_eq!(strip(&screen), 200.);
    let hit = screen.page.control_hit(ON_STRIP).unwrap().unwrap();
    assert!(screen.page.anchor(hit.instance, None).unwrap().is_some());
    let shown = screen.page.snapshot().unwrap();
    let element = shown.layout.element(hit.instance as usize).unwrap();
    assert_eq!(shown.layout.id(shown.session, element), "t3");
}

#[test]
fn a_horizontal_only_strip_routes_vertical_gestures_to_its_list() {
    use desktop_input::Wheel;
    use loom_runtime::controls::wheel::Phase;

    let source = r#"ScrollView {
        VStack(spacing: 0) {
            Rect().frame(height: 300).fillWidth()
            ScrollView(.horizontal, wheel: "horizontal") {
                for i in range(12) key i { Rect().frame(width: 90, height: 74).background(.card).id("t\(i)") }
            }.id("strip")
            Rect().frame(height: 400).fillWidth()
        }
    }.id("page")"#;
    let surface = Surface { host_row_tracks: true, host_window_input: true, ..size(300., 400.) };
    let mut gesture = Screen::open(source, surface);
    for phase in [Phase::MayBegin, Phase::Began] {
        gesture.turn(Wheel { point: ON_STRIP, delta: at(0., 0.), precise: true, phase, momentum: Phase::None });
    }
    assert_eq!(gesture.offset("page").y, 0.);
    gesture.turn(Wheel { point: ON_STRIP, delta: at(0., -20.), precise: true, phase: Phase::Changed, momentum: Phase::None });
    assert_eq!((strip(&gesture), gesture.offset("page").y), (0., 20.));
}

#[test]
fn each_list_keeps_its_anchor_until_its_own_scroll() {
    use desktop_input::{Host, Wheel, near};
    use loom_runtime::{controls::wheel::Phase, model::Value, session::Event};
    let source = include_str!("../../../Tests/Fixtures/held-two-scrolls.loom");
    let surface = Surface { host_row_tracks: true, host_window_input: true, ..size(200., 300.) };
    let rows = |first, last| (first..=last).map(Input::Int).collect::<Vec<_>>();
    for action in ["hold", "programmatic", "gesture"] {
        let mut screen = Screen::open(source, surface);
        let (a, b) = (screen.slot("rowsA"), screen.slot("rowsB"));
        let initial = [Event::Set(a, Input::List(&rows(1, 30))), Event::Set(b, Input::List(&rows(101, 130)))];
        screen.page.step(&initial, &[], surface, &mut Host).unwrap();
        let [left, right] = ["a", "b"].map(|name| screen.page.named_instance(name).unwrap());
        let other = screen.page.scroll_instance(Some("b")).unwrap();
        let mut anchor = |instance: u32| {
            let shown = screen.page.snapshot().unwrap();
            let scroll = shown.layout.element(instance as usize).unwrap();
            let (list, index, offset) = shown.layout.held_row_in_view(scroll, 0.).unwrap();
            let index = index as u32;
            let key = screen.page.with_session(|s| s.with_row_keys(list, index..index + 1, |_, keys| keys[0])).unwrap();
            let Value::Int(key) = key else { panic!() };
            (key, offset)
        };
        let (first, second) = (anchor(left), anchor(right));
        assert_eq!(anchor(other), second);
        assert_ne!(first.0, second.0);
        for (instance, (key, y)) in [(left, first), (right, second)] {
            screen.page.hold_row(Some(instance), Some(Input::Int(key)), y, false).unwrap();
        }
        if action == "programmatic" {
            let id = screen.page.session().instances()[left as usize].identity;
            screen.page.scroll_by_key(id, -screen.offset("a").y, false).unwrap();
            screen.frame();
        } else if action == "gesture" {
            let rect = screen.place("a");
            let point = at(rect.x + rect.width / 2., rect.y + rect.height / 2.);
            for (dy, phase) in [(0., Phase::Began), (-5., Phase::Changed), (5., Phase::Changed)] {
                screen.turn(Wheel { point, delta: at(0., dy), precise: true, phase, momentum: Phase::None });
                screen.frame();
            }
        }
        let merged = [Event::Set(a, Input::List(&rows(-9, 30))), Event::Set(b, Input::List(&rows(91, 130)))];
        screen.page.step(&merged, &[], surface, &mut Host).unwrap();
        if action == "hold" {
            assert!(near(screen.place("a1").y, 50., 0.5));
            assert!(near(screen.place("b101").y, 0., 0.5));
        }
        let expected = if action == "hold" { 10. * 40. } else { 0. };
        assert!(near(screen.offset("a").y, expected, 0.5), "{action} {:?}", screen.offset("a"));
        assert!(near(screen.offset("b").y, 10. * 40., 0.5));
        if action == "gesture" {
            let right = screen.page.scroll_instance(Some("b")).unwrap();
            screen.page.hold_row(Some(right), None, 0., false).unwrap();
            let id = screen.page.session().instances()[right as usize].identity;
            screen.page.scroll_by_key(id, -screen.offset("b").y, false).unwrap();
            screen.frame();
            screen.set("rowsB", Input::List(&rows(81, 130)));
            assert!(near(screen.offset("b").y, 0., 0.5));
        }
    }
}
