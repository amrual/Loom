use super::{queries::query, stage::{Reply, Stage, near, within}};
use loom_runtime::{layout::tree::Kind, session::Input};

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
