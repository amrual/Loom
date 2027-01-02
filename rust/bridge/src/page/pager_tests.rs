use super::{queries::query, stage::{Reply, Stage, near, within}};
use loom_runtime::{layout::tree::Kind, session::Input};
use Input::{Bool, Double, Int, List, Text};

/// The pages one wheel packet turns: the pager that owns the swipe and each pager's new offset.
type Turn = Option<(u64, Vec<(u64, f64)>)>;

/// Asks what `Screen.scroll` asks for a precise sideways packet.
fn turn(stage: &Stage, at: [f64; 2], dx: f64) -> Turn {
    owned_turn(stage, at, dx, None)
}

fn owned_turn(stage: &Stage, [x, y]: [f64; 2], dx: f64, owner: Option<u64>) -> Turn {
    let [x, y, dx, dy] = [x, y, dx, 0.].map(Input::Double);
    let (owner, locked) = (owner.map_or(Input::Null, |id| Input::Int(id as i64)), Input::Bool(owner.is_some()));
    let reply = query(stage.id, &[Input::Text("wheelTargets"), x, y, dx, dy, owner, locked, Input::Bool(true)]).unwrap();
    let word = |bytes: &[u8]| u64::from_le_bytes(bytes.try_into().unwrap());
    // Three targets and the tokens byte stand before the pager's part.
    let pager = &reply[25..];
    (!pager.is_empty()).then(|| {
        let steps = pager[9..].chunks_exact(16).map(|step| (word(&step[..8]), f64::from_bits(word(&step[8..])))).collect();
        (word(&pager[1..9]), steps)
    })
}

#[test]
fn a_swipe_over_a_strip_that_blocks_paging_keeps_the_page() {
    let strip = r#"HStack { Text("Emoji") }.frame(width: 200, height: 40).background(.card)"#;
    let blocking = format!("{strip}.blocksPaging()");
    for (overlay, y, turns) in [
        (strip.to_owned(), 20., true),
        (blocking.clone(), 20., false),
        (format!("{strip}.blocksPaging(false)"), 20., true),
        (blocking.clone(), 100., true),
        (format!("{blocking}\nRect().frame(width: 200, height: 40)"), 20., true),
    ] {
        let stage = Stage::ready(&format!(r#"
            state page = 0
            ZStack(alignment: .topLeading) {{
                Pager(selection: $page) {{ Rect(); Rect() }}.frame(width: 200, height: 200).onChange {{ emit("page", newValue) }}.id("pager")
                {overlay}
            }}
        "#));
        let pager = stage.identity("pager");
        let wanted = turns.then(|| (pager, vec![(pager, 120.)]));
        assert_eq!(turn(&stage, [100., y], -120.), wanted, "{overlay} at {y}");
    }
}

#[test]
fn the_wheel_ask_says_that_a_swipe_takes_the_packet() {
    let stage = Stage::ready(r##"
        state page = 0
        ZStack(alignment: .topLeading) {
        Pager(selection: $page) {
            VStack(spacing: 0) {
                Rect().frame(width: 200, height: 40).reveal(leading: [["id": "read", "title": "Read", "color": "#8e8e93"]]) { emit("read") }
                Rect().frame(width: 200, height: 40).onSwipe { emit("swipe") }
                Spacer()
            }.fillWidth().fillHeight()
            Rect()
        }.frame(width: 200, height: 200)
        }
    "##);
    for (y, row, taken) in [
        (20., Input::Bool(true), true),
        (20., Input::Bool(false), false),
        (20., Input::Null, false),
        (60., Input::Bool(false), true),
        (60., Input::Null, false),
        (150., Input::Bool(true), false),
    ] {
        let [x, dx, dy] = [100., -120., 0.].map(Input::Double);
        let asked = [Input::Text("wheelTargets"), x, Input::Double(y), dx, dy, Input::Null, Input::Bool(false), Input::Bool(true), row];
        assert_eq!(query(stage.id, &asked).unwrap()[25] & 4 != 0, taken, "{y} {row:?}");
    }
}

#[test]
fn a_page_that_was_left_is_not_drawn() {
    let mut stage = Stage::open(r#"
        state page = 0
        Pager(selection: $page) {
            VStack { Image("first").frame(width: 40, height: 40).offset(x: 100) }.fillWidth().fillHeight()
            VStack { Image("second").frame(width: 40, height: 40) }.fillWidth().fillHeight()
        }.fillWidth().fillHeight().id("pager")
    "#);
    let shown = |stage: &mut Stage, time| {
        for _ in 0..2 {
            stage.draw(time, &[]);
        }
        stage.art().into_iter().map(|picture| picture.name).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut stage, 0.), ["first"]);
    let pager = stage.identity("pager");
    assert_eq!(turn(&stage, [100., 100.], -90.), Some((pager, vec![(pager, 90.)])));
    stage.scroll("pager", 90.);
    assert_eq!(shown(&mut stage, 0.1), ["first", "second"]);
    // The finger lifts before half a page, so the host puts the pager back.
    stage.scroll("pager", 0.);
    shown(&mut stage, 4.);
    assert_eq!(shown(&mut stage, 5.), ["first"]);
    stage.set("page", Input::Int(1));
    shown(&mut stage, 5.5);
    assert_eq!(shown(&mut stage, 6.), ["second"]);
}

const PAGES: &str = r#"
    state page = 0
    Pager(selection: $page) { for i in range(4) { Media("\(i)").fillWidth().fillHeight() } }.fillWidth().fillHeight().opacity(env.reduceMotion ? 1 : 0.5).id("pager")
"#;

#[test]
fn a_swipe_catches_a_moving_page() {
    let mut stage = Stage::ready(PAGES);
    let pager = stage.identity("pager");
    stage.set("page", Input::Int(1));
    stage.draw(0., &[]);
    stage.draw(0.1, &[]);
    let caught = stage.pictures()["1"].x;
    assert!(caught > 1. && caught < 199., "{caught}");
    let Some((owner, steps)) = turn(&stage, [100., 100.], 10.) else { panic!("no turn") };
    assert_eq!((owner, steps.len(), steps[0].0), (pager, 1, pager));
    within(steps[0].1, 200. - caught - 10., 0.01);
    // The host sends the pager's new offset as a distance from the page it is going to, one width in.
    let scroll = [Input::Int(stage.instance("pager").into()), Input::Double(steps[0].1 - 200.)];
    stage.ask(&[Input::Text("render"), Input::List(&stage.surface()), Input::List(&[Input::List(&scroll)])]);
    within(stage.pictures()["1"].x, caught + 10., 0.01);
    stage.draw(0.2, &[]);
    within(stage.pictures()["1"].x, caught + 10., 0.01);
}

const FEED: &str = r#"
    state page = 0
    state loaded = 0
    state height = 50
    Pager(selection: $page) {
        Rect()
        ScrollView { List(spacing: 0) {
            for i in range(100) key i { Media("\(i)").fillWidth().frame(height: height).onAppear { loaded += 1 } }
        } }.fillWidth().fillHeight()
    }.fillWidth().fillHeight().id("pager")
"#;

#[test]
fn rows_of_a_page_are_built_when_the_page_shows() {
    let built = |stage: &Stage| {
        stage.page(|live| live.page.session().instances().iter().filter(|item| item.kind == Kind::Media as u8).count())
    };
    for swipes in [false, true] {
        let mut stage = Stage::ready(FEED);
        stage.draw(1., &[]);
        assert_eq!((built(&stage), stage.value("loaded")), (0, "0".to_owned()), "{swipes}");
        if swipes {
            let pager = stage.identity("pager");
            assert_eq!(turn(&stage, [100., 100.], -60.), Some((pager, vec![(pager, 60.)])));
            stage.scroll("pager", 60.);
            stage.draw(1., &[]);
            let shown = stage.pictures();
            for row in 0..4 {
                near(shown[&row.to_string()].x, 140.);
            }
        } else {
            stage.set("page", Input::Int(1));
            stage.draw(1., &[]);
        }
        assert_eq!((built(&stage), stage.value("loaded")), (7, "7".to_owned()), "{swipes}");
    }
}

#[test]
fn probing_nested_pagers_returns_inside_out_absolute_offsets_but_keeps_both_at_rest() {
    let mut stage = Stage::ready(r#"
        state outerPage = 1
        state innerPage = 0
        state reports = 0
        Pager(selection: $outerPage) {
            Rect()
            Pager(selection: $innerPage) { Rect(); Rect() }.fillWidth().fillHeight().onPage { reports += 1 }.id("inner")
            Rect()
        }.fillWidth().fillHeight().onPage { reports += 1 }.id("outer")
    "#);
    let (inner, outer) = (stage.identity("inner"), stage.identity("outer"));
    // The inner pager can take one width; the remaining 30 points move the outer
    // pager from its selected second page. Neither number is a relative delta.
    let probe = |stage: &Stage| {
        let (owner, steps) = turn(stage, [100., 100.], -230.).unwrap();
        assert_eq!(owner, inner);
        assert_eq!(steps, [(inner, 200.), (outer, 230.)]);
        steps
    };
    // The host may still give the first packet to a child screen or refuse it.
    let reports = stage.value("reports");
    probe(&stage);
    assert_eq!((stage.wake(), stage.due()), (None, None));
    assert_eq!(stage.draw(1., &[]), None);
    assert_eq!((stage.offset("inner"), stage.offset("outer")), (0., 200.));
    assert_eq!(stage.value("reports"), reports);

    // After accepting another, identical probe, project its returned offsets.
    for ((_, x), name) in probe(&stage).into_iter().zip(["inner", "outer"]) {
        stage.scroll(name, x);
    }
    stage.draw(1., &[]);
    assert_eq!((stage.offset("inner"), stage.offset("outer")), (200., 230.));
    assert_eq!(stage.value("innerPage"), "0");
    assert_eq!(stage.value("outerPage"), "1");
}

const NESTED_TURNS: &str = r#"
    state outerPage = 1
    state innerPage = 0
    state reports = 0
    Pager(selection: $outerPage) {
        Rect()
        Pager(selection: $innerPage) { Rect(); Rect() }.fillWidth().fillHeight().onPage { reports += 1 }.id("inner")
        Rect()
    }.fillWidth().fillHeight().onPage { reports += 1 }.id("outer")
"#;

fn accept_turn(stage: &Stage, chain: &[(u64, f64)]) {
    let steps: Vec<_> = chain.iter().map(|&(id, x)| [Input::Int(id as i64), Input::Double(x)]).collect();
    let steps: Vec<_> = steps.iter().map(|step| Input::List(step)).collect();
    stage.ask(&[Input::Text("turnPagers"), Input::Double(stage.time), Input::Double(0.25), Input::List(&steps)]);
}

#[test]
fn accepted_chain_tracks_absolute_positions_and_releases_or_cancels_once() {
    for cancel in [false, true] {
        let mut stage = Stage::ready(NESTED_TURNS);
        let reports: usize = stage.value("reports").parse().unwrap();
        let (_, steps) = turn(&stage, [100.; 2], -230.).unwrap();
        accept_turn(&stage, &steps);
        assert_eq!((stage.offset("inner"), stage.offset("outer")), (200., 230.));
        assert_eq!(stage.value("reports"), (reports + 2).to_string());
        assert_eq!(stage.due(), Some(0.25));
        stage.time = 0.04;
        if cancel { stage.events([0.; 2], &[&[Input::Int(27)]]); }
        else { stage.events([0.; 2], &[&[Input::Int(22), Input::Double(0.), Input::Double(0.)]]); }
        assert_eq!(stage.value("innerPage"), if cancel { "0" } else { "1" });
        assert_eq!(stage.value("outerPage"), if cancel { "1" } else { "2" });
        assert_eq!(stage.value("reports"), (reports + 4).to_string());
        stage.draw(1., &[]);
        assert_eq!(stage.value("reports"), (reports + 4).to_string());
        assert_eq!(stage.due(), None);
    }
}

#[test]
fn accepted_chain_refreshes_only_the_pagers_that_moved() {
    let mut stage = Stage::ready(NESTED_TURNS);
    stage.reduces_motion = true;
    stage.draw(0., &[]);
    let (_, steps) = turn(&stage, [100.; 2], -230.).unwrap();
    accept_turn(&stage, &steps);
    stage.time = 0.2;
    let inner = stage.identity("inner");
    accept_turn(&stage, &[(inner, 190.)]);
    within(stage.due().unwrap(), 0.05, 1e-9);
    stage.draw(0.26, &[]);
    assert_eq!((stage.value("innerPage"), stage.value("outerPage")), ("0".into(), "1".into()));
    assert_eq!((stage.offset("inner"), stage.offset("outer")), (190., 200.));
    within(stage.due().unwrap(), 0.19, 1e-9);
    stage.draw(0.46, &[]);
    assert_eq!(stage.value("innerPage"), "1");
    assert_eq!(stage.due(), None);
}

#[test]
fn an_accepted_rtl_turn_uses_logical_travel_and_drops_detached_owners() {
    let mut stage = Stage::open(r#"
        state page = 1
        state visible = true
        state reports = 0
        VStack { if visible { Pager(selection: $page) { Rect(); Rect(); Rect() }.fillWidth().fillHeight().onPage { reports += 1 }.id("pager") } }
    "#);
    stage.right_to_left = true;
    stage.draw(0., &[]);
    let pager = stage.identity("pager");
    accept_turn(&stage, &[(pager, 190.)]);
    stage.time = 0.03;
    stage.events([0.; 2], &[&[Input::Int(22), Input::Double(0.), Input::Double(0.)]]);
    assert_eq!(stage.value("page"), "2");
    stage.draw(1., &[]);
    accept_turn(&stage, &[(pager, 30.)]);
    let reports = stage.value("reports");
    stage.draw(1.1, &[("visible", Input::Bool(false))]);
    stage.draw(2., &[]);
    assert_eq!(stage.value("reports"), reports);
    assert_eq!(stage.value("page"), "2");
    assert_eq!(stage.due(), None);
}

#[test]
fn lifting_short_of_a_second_turn_slides_back_from_the_current_offset() {
    let mut stage = Stage::ready(PAGES);
    let id = stage.identity("pager");
    let lift = |stage: &Stage| { stage.events([0.; 2], &[&[Input::Int(22), Input::Double(0.), Input::Double(0.)]]); };
    accept_turn(&stage, &[(id, 120.)]);
    stage.draw(0., &[]);
    lift(&stage);
    stage.draw(0.1, &[]);
    stage.draw(1.1, &[]);
    assert_eq!(stage.value("page"), "1");
    let (_, steps) = turn(&stage, [100.; 2], -40.).unwrap();
    assert_eq!(steps, [(id, 240.)]);
    accept_turn(&stage, &steps);
    stage.time += 0.2;
    lift(&stage);
    assert_eq!(stage.value("page"), "1");
    near(stage.offset("pager"), 240.);
    stage.draw(stage.time, &[]);
    near(stage.pictures()["1"].x, -40.);
    stage.draw(2.3, &[]);
    near(stage.pictures()["1"].x, 0.);
}

fn lift(stage: &Stage) -> Vec<String> {
    stage.events([0.; 2], &[&[Input::Int(22), Input::Double(0.), Input::Double(0.)]]).1
}

fn swipe(stage: &Stage, at: [f64; 2], dx: f64, owner: &mut Option<u64>) {
    match owned_turn(stage, at, dx, *owner) {
        Some((found, steps)) => {
            accept_turn(stage, &steps);
            *owner = Some(found);
        }
        None => {
            stage.wheel(at, dx, 0.);
        }
    }
}

#[test]
fn a_swipe_that_turns_the_page_goes_on_over_a_view_that_blocks_paging() {
    let mut stage = Stage::ready(r#"
        state page = 0
        ZStack {
            Pager(selection: $page) { Rect(); Rect().frame(width: 200, height: 200).blocksPaging() }.frame(width: 200, height: 200).id("pager")
        }
    "#);
    let mut owner = None;
    for step in 1..=6 {
        swipe(&stage, [180., 100.], -20., &mut owner);
        stage.draw(f64::from(step) / 60., &[]);
    }
    stage.draw(5., &[]);
    assert_eq!(stage.value("page"), "1");
    assert_eq!(turn(&stage, [100., 100.], 120.), None);
    swipe(&stage, [100., 100.], 120., &mut None);
    stage.draw(10., &[]);
    assert_eq!(stage.value("page"), "1");
}

#[test]
fn a_tap_during_a_turn_lands_on_the_page_under_it() {
    let mut stage = Stage::ready(r#"
        state page = 0
        Pager(selection: $page) {
            Rect().onTap { emit("tap", 0) }
            Rect().onTap { emit("tap", 1) }
            Rect().onTap { emit("tap", 2) }
        }.frame(width: 200, height: 200).onChange { emit("page", newValue) }
    "#);
    swipe(&stage, [100., 100.], -120., &mut None);
    assert_eq!(stage.click([150., 100.]), ["tap 1"]);
    stage.time = 5.;
    let reply = stage.ask(&[Input::Text("render"), Input::List(&stage.surface()), Input::List(&[])]);
    assert_eq!(Reply(&reply).emitted(), ["page 1"]);
    assert_eq!(stage.value("page"), "1");
}

#[test]
fn a_released_page_slides_to_its_place() {
    let mut stage = Stage::ready(PAGES);
    let shown = |stage: &Stage| {
        let mut shown: Vec<_> = stage.pictures().into_iter().map(|(name, picture)| (name, picture.x)).collect();
        shown.sort_by(|a, b| a.0.cmp(&b.0));
        shown
    };
    swipe(&stage, [100., 100.], -120., &mut None);
    stage.draw(0., &[]);
    assert_eq!(shown(&stage), [("0".to_owned(), -120.), ("1".to_owned(), 80.)]);
    lift(&stage);
    stage.draw(0., &[]);
    near(stage.pictures()["1"].x, 80.);
    stage.draw(0.1, &[]);
    let moving = stage.pictures()["1"].x;
    assert!((1. ..=79.).contains(&moving), "{moving}");
    stage.draw(1.1, &[]);
    assert_eq!(shown(&stage), [("1".to_owned(), 0.)]);
    swipe(&stage, [100., 100.], -40., &mut None);
    stage.time += 0.2;
    lift(&stage);
    stage.draw(stage.time, &[]);
    near(stage.pictures()["1"].x, -40.);
    stage.draw(stage.time + 1., &[]);
    assert_eq!(shown(&stage), [("1".to_owned(), 0.)]);
}

#[test]
fn disabling_a_pager_in_a_swipe_cancels_the_page_change() {
    let mut stage = Stage::ready(r#"
        state page = 0
        state locked = false
        Pager(selection: $page) {
            Rect().fillWidth().fillHeight()
            Rect().fillWidth().fillHeight()
        }.fillWidth().fillHeight().disabled(locked)
    "#);
    swipe(&stage, [100., 100.], -120., &mut None);
    assert_eq!(stage.due(), Some(0.25));
    stage.set("locked", Input::Bool(true));
    stage.draw(0., &[]);
    lift(&stage);
    assert_eq!(stage.value("page"), "0");
}

#[test]
fn a_page_selected_during_a_swipe_stays() {
    let mut stage = Stage::ready(PAGES);
    let mut owner = None;
    swipe(&stage, [100., 100.], -120., &mut owner);
    assert_eq!(stage.due(), Some(0.25));
    stage.set("page", Input::Int(1));
    stage.draw(0., &[]);
    swipe(&stage, [100., 100.], -120., &mut owner);
    lift(&stage);
    assert_eq!(stage.value("page"), "1");
}

#[test]
fn a_strip_over_the_pages_keeps_their_swipes() {
    let (strip, page) = ([100., 15.], [100., 120.]);
    for (blocks, points, wanted) in
        [(true, &[strip][..], 0.), (false, &[strip], 30.), (true, &[page], 30.), (true, &[page, strip], 60.)]
    {
        let mut stage = Stage::ready(&format!(r#"
            state blocks = {blocks}
            ZStack(alignment: .top) {{
                Pager {{
                    Rect()
                    Rect()
                }}.frame(width: 200, height: 200).id("pager")
                HStack {{ Rect().frame(width: 40, height: 30) }}.frame(width: 200, height: 40).background(.white).blocksPaging(blocks)
            }}
        "#));
        let mut owner = None;
        for (step, &point) in points.iter().enumerate() {
            stage.draw(step as f64 * 0.01, &[]);
            swipe(&stage, point, -30., &mut owner);
        }
        assert_eq!(stage.offset("pager"), wanted, "{blocks} {points:?}");
    }
}

#[test]
fn a_strip_at_its_end_keeps_the_page() {
    let strip = |width: u32| format!(r#"
        VStack(spacing: 0) {{
            ScrollView(.horizontal, wheel: "horizontal") {{ Rect().frame(width: {width}, height: 40) }}.frame(width: 200, height: 40).id("strip")
            Spacer()
        }}.fillWidth().fillHeight()
    "#);
    let pager = r#"Pager(selection: $inner) { Rect(); Rect() }.fillWidth().fillHeight().id("strip")"#.to_owned();
    for (index, (first, start, end, page, offset)) in
        [(strip(260), 20., 20., "0", 60.), (strip(260), 120., 120., "1", 0.), (strip(260), 120., 20., "1", 0.), (strip(200), 20., 20., "1", 0.), (pager, 20., 20., "1", 200.)]
            .into_iter()
            .enumerate()
    {
        let mut stage = Stage::ready(&format!(r#"
            state page = 0
            state inner = 1
            Pager(selection: $page) {{ {first}; Rect() }}.fillWidth().fillHeight()
        "#));
        let mut owner = None;
        for step in 0..10 {
            swipe(&stage, [100., if step == 0 { start } else { end }], -20., &mut owner);
            stage.draw(f64::from(step + 1) / 60., &[]);
        }
        stage.draw(stage.time + 5., &[]);
        assert_eq!(stage.value("page"), page, "swipe {index}");
        assert_eq!(stage.offset("strip"), offset, "swipe {index}");
    }
}

#[test]
fn mac_page_distinguishes_a_pager_a_strip_and_a_drag_target() {
    use Input::{Double, Int, Text};
    let mut page = Stage::open(r#"
        state page = 1
        VStack(spacing: 0) {
            Pager(selection: $page) { Rect().fill(.accent) Rect().fill(.separator) }.frame(width: 100, height: 40)
            ScrollView(.horizontal) { Rect().fill(.accent).frame(width: 300, height: 40) }.frame(width: 100, height: 40)
            Rect().fill(.accent).frame(width: 100, height: 40).id("tile").onDrag { page = 1 }
        }
    "#);
    page.on_mac = true;
    page.size = [100., 120.];
    page.draw(0., &[]);
    assert_eq!(query(page.id, &[Text("pagerBlocksSwipeBack")]).unwrap(), [1]);
    for (y, strip, drag, id) in [(20., 0, 0, ""), (60., 1, 0, ""), (100., 0, 1, "tile")] {
        let hit = |name| query(page.id, &[Text(name), Double(50.), Double(y)]).unwrap();
        assert_eq!(hit("horizontalSwipe"), [strip]);
        assert_eq!(hit("hitStrip"), [strip]);
        assert_eq!(hit("hitDrag"), [drag]);
        let data = hit("hitIDs");
        let mut ids = Reply(&data);
        let first = std::iter::from_fn(|| (!ids.0.is_empty()).then(|| ids.text())).find(|s| !s.is_empty());
        assert_eq!(first.as_deref().unwrap_or_default(), id);
    }
    page.draw(0., &[("page", Int(0))]);
    assert_eq!(query(page.id, &[Text("pagerBlocksSwipeBack")]).unwrap(), [0]);
}

const TABS: &str = r#"
state page = 0
state pos = 0.0
state anim = false
state positions = []
VStack(spacing: 0) {
    Segments(titles: ["One", "Two", "Three"], selected: page, position: pos, compact: true).frame(width: 300, height: 30).id("tabs")
    Pager(selection: $page) {
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\(i)").frame(height: 40) } } }.id("p0")
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\(i)").frame(height: 40) } } }.id("p1")
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("c\(i)").frame(height: 40) } } }.id("p2")
    }.onPage {
        pos = position
        anim = animated
        positions.append(position)
    }.fillWidth().fillHeight().id("pager")
}
on key(name) { if name == "tab" { page = (page + 1) % 3 } }
"#;

fn tabs(source: &str, rtl: bool) -> Stage {
    let mut stage = Stage::open(source);
    stage.size = [400., 330.];
    stage.right_to_left = rtl;
    stage.on_mac = true;
    stage.draw(3000., &[]);
    stage
}

fn gesture(stage: &mut Stage, steps: &[(i32, f64, i64)]) {
    for &(ms, dx, phase) in steps {
        stage.time = 3000. + ms as f64 / 1000.;
        stage.touch(3, [200., 180.], &[Double(dx), Double(0.), Int(phase), Int(0), Bool(true), Int(0), Bool(true)]);
    }
}

fn layout(stage: &Stage) -> (usize, Vec<(bool, bool, [f64; 4])>) {
    let bytes = query(stage.id, &[Text("pagerLayout"), Int(stage.instance("pager").into())]).unwrap();
    let mut reply = Reply(&bytes);
    let count = reply.count();
    reply.byte();
    let pages = reply.count();
    reply.count();
    reply.count();
    reply.numbers::<4>();
    (count, (0..pages).map(|_| {
        let flags = reply.byte();
        (flags & 4 != 0, flags & 8 != 0, reply.numbers())
    }).collect())
}

fn spring(stage: &Stage) -> Option<[f64; 6]> {
    let bytes = query(stage.id, &[Text("slidePosition"), Int(stage.instance("pager").into())])?;
    Some(Reply(&bytes[8..]).numbers())
}

#[test]
fn tabs_park_then_follow_and_clamp() {
    let mut stage = tabs(TABS, false);
    let (_, pages) = layout(&stage);
    assert_eq!(pages[0], (true, false, [0., 0., 400., 300.]));
    for page in &pages[1..] {
        assert!(!page.0);
        assert_eq!(page.2[0], 400.);
    }
    assert_eq!(query(stage.id, &[Text("pagerBlocksSwipeBack")]).unwrap(), [0]);
    gesture(&mut stage, &[(0, 0., 1), (16, -30., 4)]);
    assert!(layout(&stage).1[1].0);
    assert_eq!(stage.offset("pager"), 0.);
    assert_eq!(stage.value("positions"), "[]");
    gesture(&mut stage, &[(32, -30., 4)]);
    assert_eq!(stage.offset("pager"), 60.);
    assert_eq!(stage.value("pos"), "0.15");
    assert_eq!(stage.value("anim"), "false");
    gesture(&mut stage, &[(48, 500., 4)]);
    assert_eq!(stage.offset("pager"), 0.);
    assert_eq!(stage.value("page"), "0");
}

#[test]
fn tabs_settle_from_the_finger_in_either_direction() {
    for (rtl, start, sign) in [(false, 0., 1.), (true, 800., -1.)] {
        for delta in [60., 30.] {
            let mut stage = tabs(TABS, rtl);
            let dx = -sign * delta;
            let time = if delta == 30. {
                gesture(&mut stage, &[(0, 0., 1), (16, -dx, 4), (32, -dx, 4), (600, 0., 8)]);
                assert_eq!(stage.offset("pager"), start);
                assert!(!layout(&stage).1[1].0);
                1000
            } else { 0 };
            gesture(&mut stage, &[(time, 0., 1), (time+16, dx, 4), (time+32, dx, 4), (time+48, dx, 4)]);
            let from = start - 3. * dx;
            assert_eq!(stage.offset("pager"), from);
            assert!(layout(&stage).1[1].0);
            near(stage.value("pos").parse().unwrap(), 3. * delta / 400.);
            gesture(&mut stage, &[(time+600, 0., 8)]);
            let selected = usize::from(delta > 40.);
            let to = if selected == 1 { 400. } else { start };
            assert_eq!(stage.value("page"), selected.to_string());
            near(stage.value("pos").parse().unwrap(), selected as f64);
            assert_eq!(stage.value("anim"), "true");
            assert_eq!(spring(&stage), Some([from, to, 0.4, 3., 1000., 500.]));
            assert!(layout(&stage).1[0].0);
            assert_eq!(query(stage.id, &[Text("pagerBlocksSwipeBack")]).unwrap(), [selected as u8]);
            stage.draw(stage.time + 0.5, &[]);
            assert_eq!(stage.offset("pager"), to);
            let pages = layout(&stage).1;
            assert!(pages[selected].0 && !pages[1-selected].0);
        }
    }
}

fn next_tab(stage: &mut Stage) {
    stage.ask(&[Text("send"), Double(stage.time), List(&[Int(1), Text("key"), List(&[Text("tab")])])]);
    stage.draw(stage.time, &[]);
}

#[test]
fn tabs_slide_one_slot_for_keys_or_a_far_selection() {
    for (rtl, page, from, to) in [(false, 1, 0., 400.), (true, 1, 800., 400.), (false, 2, 400., 800.)] {
        let mut stage = tabs(TABS, rtl);
        if rtl {
            assert_eq!(stage.offset("pager"), 800.);
            assert_eq!(layout(&stage).1[0].2[0], 800.);
            assert_eq!(query(stage.id, &[Text("pagerBlocksSwipeBack")]).unwrap(), [0]);
        }
        if page == 1 {
            next_tab(&mut stage);
        } else {
            stage.draw(stage.time, &[("page", Int(page))]);
        }
        assert_eq!(stage.value("page"), page.to_string());
        let pages = layout(&stage).1;
        assert!(pages[0].0 && pages[page as usize].0);
        assert_eq!(pages[0].2[0], from);
        assert_eq!(pages[page as usize].2[0], to);
        assert_eq!(pages[1].0, page == 1);
        assert_eq!(spring(&stage), Some([from, to, 0.4, 3., 1000., 500.]));
        stage.draw(3000.5, &[]);
        assert_eq!(stage.offset("pager"), to);
        assert!(!layout(&stage).1[0].0);
        if rtl {
            next_tab(&mut stage);
            stage.draw(3001., &[]);
            assert_eq!(stage.offset("pager"), 0.);
        }
    }
}

#[test]
fn tabs_take_over_a_slide_from_the_presented_offset() {
    let mut stage = tabs(TABS, false);
    gesture(&mut stage, &[(0, 0., 1), (16, -60., 4), (32, -60., 4), (48, -60., 4), (600, 0., 8)]);
    assert!(spring(&stage).is_some());
    stage.draw(3000.7, &[]);
    gesture(&mut stage, &[(700, 0., 1), (716, 10., 4)]);
    assert!(spring(&stage).is_none());
    let x = stage.offset("pager");
    assert!(x > 160. && x < 380., "{x}");
    let pager = stage.element("pager");
    let shift = |stage: &Stage| stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.scroll(pager).unwrap().pager_offset);
    near(shift(&stage), 400. - x);
    gesture(&mut stage, &[(1300, 0., 8)]);
    let motion = spring(&stage).unwrap();
    near(motion[0], x);
    near(motion[1], 400.);
    stage.draw(3001.8, &[]);
    near(shift(&stage), 0.);
}

#[test]
fn tabs_consume_momentum_then_let_the_next_vertical_gesture_scroll() {
    let mut stage = tabs(TABS, false);
    gesture(&mut stage, &[(0, 0., 1), (16, -30., 4), (32, -30., 4), (600, 0., 8)]);
    for (ms, dx, dy, phase, momentum) in [
        (610, 0., -40., 0, 1), (620, 0., -40., 0, 8),
        (700, 0., 0., 1, 0), (716, -2., -40., 4, 0), (732, 0., -40., 4, 0)
    ] {
        stage.time = 3000. + ms as f64 / 1000.;
        stage.touch(3, [200., 180.], &[Double(dx), Double(dy), Int(phase), Int(momentum), Bool(true), Int(0), Bool(true)]);
        if momentum != 0 {
            assert_eq!(stage.offset("p0"), 0.);
        }
    }
    assert!(stage.offset("p0") > 0.);
    assert_eq!(stage.value("page"), "0");
}

#[test]
fn tabs_keep_the_scroll_offset_of_each_page() {
    let mut stage = tabs(TABS, false);
    stage.scroll("p0", 200.);
    stage.draw(stage.time, &[]);
    assert_eq!(stage.offset("p0"), 200.);
    for (selected, id, offset) in [(1, "p1", 0.), (0, "p0", 200.)] {
        stage.draw(stage.time, &[("page", Int(selected))]);
        stage.draw(stage.time + 0.5, &[]);
        assert!(!layout(&stage).1[1-selected as usize].0);
        assert_eq!(stage.offset(id), offset);
    }
}

const FRAMED: &str = r#"
meta widthState = "width"
meta heightState = "height"
state width = 400
state height = 330
state page = 0
Pager(selection: $page) {
    ScrollView { VStack(spacing: 0, alignment: .leading) { for i in range(24) { Text("Post \(i): a long line of news text that wraps over several lines and is cut after the third one when the column gets narrow").lineLimit(3).padding(h: 12, v: 8) } } }.frame(width: width, height: height).id("p0")
    ScrollView { VStack(spacing: 0, alignment: .leading) { for i in range(24) { Text("Post \(i): a long line of news text that wraps over several lines and is cut after the third one when the column gets narrow").lineLimit(3).padding(h: 12, v: 8) } } }.frame(width: width, height: height).id("p1")
}.frame(width: width, height: height).id("pager")
"#;

const LISTS: &str = r#"
state page = 0
state pos = 0.0
state first = []
state second = []
state third = []
component Rows(rows) {
    ScrollView { List(spacing: 0) { for r in rows key r.id {
        VStack(spacing: 2, alignment: .leading) {
            HStack { Text(r.title).lineLimit(1); Spacer(); if r.count > 0 { Text("\(r.count)") } }
            Text(r.text)
        }.padding(h: 12, v: 8).fillWidth()
    } } }.fillWidth().fillHeight()
}
VStack(spacing: 0) {
    Text("header").frame(height: 30)
    Pager(selection: $page) {
        ZStack { Rows(rows: first) }.id("p0")
        ZStack { Rows(rows: second) }.id("p1")
        ZStack { Rows(rows: third) }.id("p2")
    }.onPage { pos = position }.fillWidth().fillHeight().id("pager")
}
on key(name) { if name == "tab" { page = (page + 1) % 3 } }
"#;

fn labels(stage: &Stage, name: &str) -> Vec<(String, bool, [f64; 4])> {
    let slot = stage.element(name);
    stage.page(|live| {
        let snap = live.page.snapshot().unwrap();
        let layout = snap.layout;
        layout.layout.tree.nodes.iter().enumerate().filter_map(|(i, node)| {
            if node.kind != Kind::Text || !layout.is_inside(i as u32, slot) { return None }
            let f = node.frame;
            let instance = layout.instance(i as u32)?;
            let text = layout.searched_text(snap.session, instance).unwrap()?.text;
            Some((text, node.has(loom_runtime::layout::tree::bit::MEASURED), [f.x, f.y, f.width, f.height]))
        }).collect()
    })
}

fn resize(stage: &mut Stage, width: f64, live_resize: bool) {
    stage.size[0] = width;
    stage.ask(&[Text("send"), Double(stage.time), List(&[Int(0), Input::Null, Double(width), Double(330.)])]);
    stage.page(|live| {
        let options = loom_runtime::page::HostPlacement {
            curve: None, heights: vec![], holds_hidden_pages: true, resize: live_resize, reflow: false,
            margin: 200., least_pass_limit: 16_384, measures_per_view: 64, fractional: false,
        };
        live.surface.viewport.width = width;
        live.page.place_host_frames(&mut live.metrics, live.surface, options, &[], vec![], (false, 0, None)).unwrap();
    });
}

#[test]
fn tabs_resize_only_the_shown_page_until_a_selection_or_swipe() {
    for swipe in [false, true] {
        let mut stage = tabs(FRAMED, false);
        let pages = layout(&stage).1;
        assert_eq!(pages[0].2, [0., 0., 400., 330.]);
        assert_eq!(pages[1].2, [400., 0., 400., 330.]);
        let hidden = labels(&stage, "p1");
        assert_eq!(hidden.len(), 24);
        assert!(hidden.iter().all(|label| !label.1));
        let width = if swipe { 360 } else { 340 };
        if swipe {
            resize(&mut stage, 360., true);
        } else {
            for w in (width..=398).rev().step_by(2) {
                resize(&mut stage, f64::from(w), true);
            }
        }
        let w = f64::from(width);
        let pages = layout(&stage).1;
        assert_eq!(pages[0].2, [0., 0., w, 330.]);
        assert_eq!(pages[1].2, [w, 0., w, 330.]);
        assert!(!pages[1].0);
        assert!(labels(&stage, "p1").iter().all(|label| !label.1));
        let visible = |stage: &Stage, name| labels(stage, name).into_iter().filter(|label| label.2[1] < 330.).collect::<Vec<_>>();
        assert!(visible(&stage, "p0").iter().all(|label| label.2[0] + label.2[2] <= w));
        if swipe {
            gesture(&mut stage, &[(0, 0., 1), (16, -30., 4)]);
            assert!(layout(&stage).1[1].0);
            assert_eq!(visible(&stage, "p1"), visible(&stage, "p0"));
            gesture(&mut stage, &[(32, -60., 4), (48, -60., 4), (64, -60., 4), (600, 0., 8)]);
            assert_eq!(stage.value("page"), "1");
            resize(&mut stage, 350., true);
            assert_eq!(layout(&stage).1[1].2, [350., 0., 350., 330.]);
        }
        if query(stage.id, &[Text("finishResize")]).unwrap() == [1] {
            let width = stage.size[0];
            resize(&mut stage, width, false);
        }
        assert_eq!(query(stage.id, &[Text("finishResize")]).unwrap(), [0]);
        if !swipe {
            assert!(labels(&stage, "p1").iter().all(|label| !label.1));
            let settled = labels(&stage, "p0");
            assert!(settled.iter().all(|label| label.2[0] + label.2[2] <= 340.));
            stage.draw(stage.time, &[("page", Int(1))]);
            assert_eq!(labels(&stage, "p1"), settled);
            stage.size[0] = 360.;
            stage.draw(stage.time, &[("width", Int(360))]);
        }
        let settled = labels(&stage, "p1");
        stage.draw(stage.time, &[("page", Int(0))]);
        assert_eq!(layout(&stage).1[0].2, [0., 0., stage.size[0], 330.]);
        assert_eq!(labels(&stage, "p0"), settled);
    }
}

const GROWN: &str = "changed while hidden into a much longer text that wraps over several lines in a narrow column of four hundred points or fewer";

fn rows(stage: &Stage, name: &str, long: i64) {
    let titles: Vec<_> = (0..20).map(|i| format!("{name} {i}")).collect();
    let texts: Vec<_> = titles.iter().map(|title| format!("{title} grew into a much longer text that wraps over several lines in a narrow column of four hundred points or fewer")).collect();
    let records: Vec<_> = (0..20).map(|i| {
        let title = Text(&titles[i]);
        let grows = (i as i64) < long;
        [("id", Int(i as i64)), ("title", title), ("count", Int(if grows { i as i64 + 1 } else { 0 })), ("text", if grows { Text(&texts[i]) } else { title })]
    }).collect();
    stage.set(name, List(&records.iter().map(|row| Input::Record(row)).collect::<Vec<_>>()));
}

fn change(stage: &mut Stage, slot: i64, row: i64, text: Option<&str>) {
    let fields = [("text", Text(text.unwrap_or_default())), ("count", Int(row + 1))];
    let op = [Int(2), Int(row), Input::Record(&fields), Int(row)];
    let remove = [Int(3), Int(row), Int(row)];
    let edits = [List(if text.is_some() { &op } else { &remove })];
    stage.ask(&[Text("send"), Double(stage.time), List(&[Int(7), Int(slot), Input::Null, Input::Null, List(&edits), Bool(true)])]);
    stage.draw(stage.time, &[]);
}

fn feeds() -> Stage {
    let mut stage = tabs(LISTS, false);
    for name in ["first", "second", "third"] {
        rows(&stage, name, 0);
    }
    stage.draw(stage.time, &[]);
    stage
}

fn check_layout(stage: &mut Stage, index: usize) {
    let name = format!("p{index}");
    let key = stage.identity(&name);
    let frames = |stage: &Stage| labels(stage, &name).into_iter().map(|(text, _, frame)| (text, frame)).collect::<Vec<_>>();
    stage.draw(stage.time, &[]);
    let shown = frames(stage);
    assert!(layout(stage).1[index].0);
    assert!(!shown.is_empty());
    query(stage.id, &[Text("invalidateLayout")]).unwrap();
    stage.draw(stage.time, &[]);
    assert_eq!(stage.identity(&name), key);
    assert_eq!(frames(stage), shown);
}

#[test]
fn tabs_measure_edited_rows_on_attachment_but_never_during_the_drag() {
    let mut stage = feeds();
    for row in 0..4 {
        change(&mut stage, 3, row, Some(GROWN));
    }
    assert!(labels(&stage, "p1").iter().all(|label| !label.1));
    gesture(&mut stage, &[(0, 0., 1), (16, -30., 4)]);
    let parked = stage.offset("pager");
    let (measures, pages) = layout(&stage);
    assert!(pages[1].0 && !pages[1].1);
    assert!(labels(&stage, "p1").iter().any(|label| label.1 && label.0 == GROWN));
    gesture(&mut stage, &[(32, -30., 4), (48, -30., 4)]);
    assert_eq!(layout(&stage).0, measures);
    assert_eq!(stage.offset("pager"), 90.);
    near(stage.value("pos").parse().unwrap(), 0.225);
    change(&mut stage, 4, 0, Some(GROWN));
    assert!(labels(&stage, "p2").iter().all(|label| !label.1));
    check_layout(&mut stage, 1);
    assert_eq!(parked, 0.);
}

#[test]
fn tabs_show_edits_after_two_keys_direct_selection_replacement_or_two_flicks() {
    for way in 0..4 {
        let mut stage = feeds();
        for row in 0..4 {
            for slot in [3, 4] {
                change(&mut stage, slot, row, Some(GROWN));
            }
        }
        match way {
            0 => {
                next_tab(&mut stage);
                next_tab(&mut stage);
            }
            1 | 2 => {
                if way == 2 { rows(&stage, "third", 9) }
                stage.draw(stage.time, &[("page", Int(2))]);
            }
            _ => for start in [1000, 1100] {
                gesture(&mut stage, &[(start, 0., 1), (start+8, -60., 4), (start+16, -60., 4), (start+24, -60., 4), (start+32, 0., 8)]);
            }
        }
        assert_eq!(stage.value("page"), "2", "way {way}");
        check_layout(&mut stage, 2);
    }
}

#[test]
fn tabs_update_hidden_content_before_selection_or_a_swipe() {
    for edit in 0..5 {
        for swipe in [false, true] {
            let mut stage = feeds();
            for row in 0..4 {
                change(&mut stage, 3, row, Some(GROWN));
            }
            match edit {
                0 => stage.size[0] = 300.,
                1 => stage.wear(&[("text", [1., 1., 1., 1.]), ("background", [0., 0., 0., 1.])]),
                2 => rows(&stage, "second", 7),
                3 => change(&mut stage, 3, 2, None),
                _ => resize(&mut stage, 280., true),
            }
            stage.draw(stage.time, &[]);
            change(&mut stage, 3, 1, Some("short again"));
            if swipe {
                gesture(&mut stage, &[(0, 0., 1), (16, -30., 4)]);
            } else {
                stage.draw(stage.time, &[("page", Int(1))]);
            }
            if edit == 4 && query(stage.id, &[Text("finishResize")]).unwrap() == [1] {
                resize(&mut stage, 280., false);
            }
            check_layout(&mut stage, 1);
        }
    }
}

#[test]
fn tabs_scroll_a_changed_page_with_its_new_height() {
    let mut stage = feeds();
    let height = |stage: &Stage| {
        let page = stage.element("p1");
        stage.page(|live| {
            let snap = live.page.snapshot().unwrap();
            let tree = &snap.layout.layout.tree;
            let scroll = tree.id(tree.n(page).laid, 0);
            tree.content(scroll).height
        })
    };
    let before = height(&stage);
    for row in 0..4 {
        change(&mut stage, 3, row, Some(GROWN));
    }
    assert_eq!(height(&stage), before);
    query(stage.id, &[Text("scrollEnqueue"), Text("p1"), Int(1), Text(""), Double(0.), Bool(false), Double(f64::NAN), Bool(true)]).unwrap();
    stage.draw(stage.time, &[]);
    assert!(height(&stage) > before);
    assert!(!layout(&stage).1[1].1);
}

#[test]
fn tabs_track_the_pill_during_a_drag_and_spring_back_on_release() {
    let mut stage = tabs(TABS, false);
    gesture(&mut stage, &[(0, 0., 1), (16, -30., 4), (32, -100., 4)]);
    near(stage.value("pos").parse().unwrap(), 0.325);
    let pill = || query(stage.id, &[Text("segmentSelection"), Text("tabs")]).unwrap();
    let selection = pill();
    assert_eq!(selection[4], 0);
    let slots = query(stage.id, &[Text("segmentSlots"), Text("tabs")]).unwrap();
    let mut slots = Reply(&slots[32..]);
    assert_eq!(slots.count(), 3);
    let first = slots.numbers::<4>();
    let second = slots.numbers::<4>();
    within(Reply(&selection[5..]).number(), first[0] * 0.675 + second[0] * 0.325, 0.5);
    gesture(&mut stage, &[(600, 0., 8)]);
    assert_eq!(stage.value("page"), "0");
    assert_eq!(query(stage.id, &[Text("segmentSelection"), Text("tabs")]).unwrap()[4], 1);
}

#[test]
fn tabs_direct_keyboard_scroll_to_the_new_selection() {
    let mut stage = tabs(TABS, false);
    stage.draw(stage.time, &[("page", Int(1))]);
    let selected = stage.instance("p1");
    stage.page(|live| assert_eq!(live.page.wheel_hit(None, false, false, None).unwrap(), Some(selected)));
}

#[test]
fn both_media_pages_travel_together_until_the_settling_spring_lands() {
    let mut stage = Stage::open(r#"state page = 0
        Pager(selection: $page) {
            Media("p0").frame(width: 300, height: 200).id("p0")
            Media("p1").frame(width: 300, height: 200).id("p1")
        }.frame(width: 300, height: 200).id("pager")"#);
    stage.size = [300., 400.];
    stage.draw(0., &[]);
    near(stage.pictures()["p0"].x, 0.);
    let pager = stage.instance("pager");
    stage.draw(1., &[("page", Input::Int(1))]);
    let (_, from, to, curve) = stage.page(|live| live.page.slide_motion(pager).unwrap());
    assert!(matches!(curve.kind, loom_motion::CurveKind::Spring { .. }));
    near((to - from).abs(), 300.);
    assert!(curve.duration > 0.);
    for fraction in [0.1, 0.2] {
        stage.draw(1. + fraction * curve.duration, &[]);
        let pictures = stage.pictures();
        let offset = 300. * curve.progress(fraction * curve.duration);
        within(stage.offset("pager"), offset, 0.001);
        let offset = offset.round();
        within(pictures["p0"].x, -offset, 0.001);
        within(pictures["p1"].x, 300. - offset, 0.001);
    }
    stage.draw(1. + curve.duration, &[]);
    near(stage.pictures()["p1"].x, 0.);
    assert_eq!(stage.due(), None);
}
