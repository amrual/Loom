use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};

type Act = Box<dyn Fn(&Page)>;

const SIZE: [f32; 2] = [300., 400.];

fn scrolled(y: f32, delta: ScrollDelta, touch_phase: TouchPhase) -> Act {
    Box::new(move |page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(150., y), delta, touch_phase, ..Default::default() })))
}

fn wheel_at(y: f32, x: f32, dy: f32) -> Act {
    scrolled(y, ScrollDelta::Pixels(at(x, dy)), TouchPhase::Moved)
}

fn wheel(dy: f32) -> Act {
    wheel_at(260., 0., dy)
}

fn notch(count: f32) -> Act {
    scrolled(260., ScrollDelta::Lines(gpui::point(0., -3. * count)), TouchPhase::Moved)
}

fn lift() -> Act {
    scrolled(260., ScrollDelta::Pixels(Point::default()), TouchPhase::Ended)
}

fn down(y: f32) -> Act {
    Box::new(move |page| hold(page, 150., y))
}

fn up(y: f32) -> Act {
    Box::new(move |page| let_go(page, 150., y))
}

fn tap(y: f32) -> Vec<Act> {
    vec![down(y), up(y)]
}

fn key(name: &'static str) -> Act {
    Box::new(move |page| super::press(page, name))
}

fn rest() -> Act {
    Box::new(|_| ())
}

fn rests(count: usize) -> Vec<Act> {
    (0..count).map(|_| rest()).collect()
}

fn joined<const N: usize>(parts: [Vec<Act>; N]) -> Vec<Act> {
    parts.into_iter().flatten().collect()
}

fn played(source: &str, log: usize, acts: &[Act]) -> (Vec<f64>, String) {
    let (mut offsets, mut told) = (Vec::new(), String::new());
    film(source, SIZE, |index, page| {
        page.wait(1. / 60.);
        let places = loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x: 150., y: 200. });
        let Some(act) = acts.get(index as usize) else {
            told = loom_bridge::with_page_snapshot(page.0.id, |page| page.session.values().text(page.session.state()[log]).unwrap().to_owned()).unwrap();
            return false;
        };
        offsets.push(places.last().map_or(-1., |place| place[1]));
        act(page);
        true
    });
    (offsets, told)
}

fn differs(offsets: &[f64], expected: &[(f64, usize)]) -> Option<String> {
    let expected: Vec<f64> = expected.iter().flat_map(|&(offset, count)| std::iter::repeat_n(offset, count)).collect();
    let first = (0..offsets.len().max(expected.len())).find(|&at| !matches!((offsets.get(at), expected.get(at)), (Some(a), Some(b)) if (a - b).abs() <= 0.01))?;
    let around = |list: &[f64]| list.iter().skip(first.saturating_sub(2)).take(8).copied().collect::<Vec<_>>();
    Some(format!("step {first} of {}/{}: {:?} is not {:?}", offsets.len(), expected.len(), around(offsets), around(&expected)))
}

const PLAIN_HEIGHT: &str = "24 + (i % 5) * 7";

#[derive(Default)]
struct List<'a> {
    stack: &'a str,
    height: &'a str,
    look: &'a str,
    special: &'a str,
    footer: &'a str,
}

impl List<'_> {
    fn source(&self) -> String {
        let Self { stack, height, look, special, footer } = *self;
        let height = if height.is_empty() { PLAIN_HEIGHT } else { height };
        let row = format!(r##"Text("Row \(i) \(last == i ? "on" : "")").padding(6).frame(width: 280, height: {height}).background(last == i ? "#ff8800" : "#dde4ff").onTap {{ last = i; log = log + "\(i)," }}{look}"##);
        let (anchor, room) = if footer.is_empty() { ("", ", height: 360") } else { ("(anchor: .bottom)", "") };
        let end = if special.is_empty() { "" } else { " }" };
        format!(
            r##"
            import scroll
            state last = -1
            state draft = "a"
            state log = ""
            state box = null
            state wide = false
            on timed() {{ withAnimation(0.3) {{ wide = !wide }} }}
            VStack(spacing: 0) {{ Text("Last \(log)").frame(width: 300, height: 40)
                ScrollView{anchor} {{ {stack} {{ for i in range(100, 300) key i {{ {special}{row}{end} }} }} }}.frame(width: 300{room})
                {footer}
            }}
            "##
        )
    }
}

const STACKS: [&str; 2] = ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"];

#[test]
fn a_list_follows_the_wheel_and_keys_and_takes_presses_on_the_row_it_shows() {
    let acts = || joined([
        vec![wheel(-13.), wheel(-400.), wheel(-2000.), wheel(-37.5), down(260.), up(260.), wheel(-90.), wheel(150.), down(300.), up(300.), down(120.), up(120.)], rests(120),
        vec![wheel(-700.), key("home")], rests(120), vec![wheel(-333.), down(200.), up(200.), notch(0.025)], rests(120), vec![down(330.), up(330.), rest()],
    ]);
    let expected: [(&[(f64, usize)], &str); 2] = [
        (&[(0., 1), (13., 1), (413., 1), (2511., 1), (2548.5, 3), (2638.5, 1), (2488.5, 125), (3188.5, 1), (360., 1), (333.9170447093479, 1), (280.8502124055711, 1), (223.29278227995107, 1), (171.1514956406477, 1), (127.85431722727512, 1), (93.7057560869184, 1), (67.6750128795076, 1), (48.307285062365075, 1), (34.15575379135275, 1), (23.959925562993053, 1), (16.696107141101656, 1), (11.568408356381234, 1), (7.976191451301986, 1), (5.475858935813411, 1), (3.7451244385173643, 1), (2.552833886710495, 1), (1.7349084340954768, 1), (1.175872026022975, 1), (0.79503419516751, 1), (0.5363533697743961, 1), (0., 100), (333., 3), (336., 123)], "182,182,177,112,115,"),
        (&[(0., 1), (13., 1), (413., 1), (2413., 1), (2450.5, 3), (2540.5, 1), (2390.5, 125), (3090.5, 1), (360., 1), (333.9170447093479, 1), (280.8502124055711, 1), (223.29278227995107, 1), (171.1514956406477, 1), (127.85431722727512, 1), (93.7057560869184, 1), (67.6750128795076, 1), (48.307285062365075, 1), (34.15575379135275, 1), (23.959925562993053, 1), (16.696107141101656, 1), (11.568408356381234, 1), (7.976191451301986, 1), (5.475858935813411, 1), (3.7451244385173643, 1), (2.552833886710495, 1), (1.7349084340954768, 1), (1.175872026022975, 1), (0.79503419516751, 1), (0.5363533697743961, 1), (0., 100), (333., 3), (336., 123)], "165,164,160,112,115,"),
    ];
    let mut wrong = Vec::new();
    for (stack, (offsets, log)) in STACKS.into_iter().zip(expected) {
        let (seen, told) = played(&List { stack, ..Default::default() }.source(), 2, &acts());
        wrong.extend(differs(&seen, offsets).into_iter().chain((told != log).then_some(told)).map(|what| format!("{stack}: {what}")));
    }
    let footer = List { stack: STACKS[0], look: ".busy(wide)", footer: r#"Text("Footer").frame(height: 30).geometry($box)"#, ..Default::default() };
    let (seen, told) = played(&footer.source(), 2, &[wheel(-21.), wheel(-44.), rest()]);
    wrong.extend(differs(&seen, &[(0., 1), (21., 1), (24., 1)]).into_iter().chain((told != "").then_some(told)).map(|what| format!("footer: {what}")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_press_after_a_jump_meets_the_row_under_it() {
    let middle = || joined([vec![wheel(-4000.)], tap(200.), vec![wheel(-35.)], tap(200.), vec![rest(), wheel(1500.)], tap(200.), vec![wheel(-70.), rest()]]);
    let end = || joined([vec![wheel(-90000.), rest()], tap(200.), vec![wheel(300.)], tap(200.), vec![wheel(-90.)], tap(200.), vec![rest()]]);
    let expected = [
        ("24 + (i % 5) * 7", middle(), STACKS[0], "241,242,189,"),
        ("24 + (i % 5) * 7", middle(), STACKS[1], "202,166,"),
        ("24 + (i % 5) * 7", end(), STACKS[0], "295,288,"),
        ("24 + (i % 5) * 7", end(), STACKS[1], ""),
        ("20 + (i * 37 % 11) * 26", middle(), STACKS[0], "131,131,120,"),
        ("20 + (i * 37 % 11) * 26", middle(), STACKS[1], "126,127,117,"),
        ("20 + (i * 37 % 11) * 26", end(), STACKS[0], "299,296,296,"),
        ("20 + (i * 37 % 11) * 26", end(), STACKS[1], ""),
    ];
    let mut wrong = Vec::new();
    for (height, acts, stack, log) in expected {
        let (_, told) = played(&List { stack, height, ..Default::default() }.source(), 2, &acts);
        if told != log {
            wrong.push(format!("{height} {stack} {}: {told} is not {log}", acts.len()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn notches_of_the_wheel_roll_a_list_to_the_recorded_places() {
    let runs: [(Vec<Act>, &[(f64, usize)], &str); 5] = [
        (joined([vec![notch(1.)], rests(24), vec![down(200.), up(200.), rest()]]), &[(0., 1), (5., 1), (17., 1), (32., 1), (46., 1), (60., 1), (71., 1), (81., 1), (89., 1), (96., 1), (101., 1), (106., 1), (109., 1), (112., 1), (114., 1), (115., 1), (116., 1), (117., 1), (118., 2), (119., 1), (120., 7)], "107,"),
        (joined([vec![notch(2.), rest(), notch(1.), rest(), notch(1.)], rests(24), vec![notch(3.), rest(), rest(), notch(-1.)], rests(24), vec![down(260.), up(260.), rest()]]), &[(0., 1), (11., 1), (35., 1), (69., 1), (110., 1), (156., 1), (206., 1), (254., 1), (296., 1), (333., 1), (364., 1), (389., 1), (409., 1), (425., 1), (438., 1), (448., 1), (455., 1), (461., 1), (466., 1), (469., 1), (472., 1), (474., 1), (475., 1), (477., 2), (478., 1), (479., 2), (480., 2), (496., 1), (532., 1), (575., 1), (570., 1), (558., 1), (543., 1), (529., 1), (515., 1), (504., 1), (494., 1), (486., 1), (479., 1), (474., 1), (469., 1), (466., 1), (463., 1), (461., 1), (460., 1), (459., 1), (458., 1), (457., 2), (456., 1), (455., 7)], ""),
        (joined([vec![notch(-1.), rest(), notch(100.)], rests(24), vec![notch(2.)], rests(24), vec![notch(-1.)], rests(24)]), &[(0., 3), (350., 1), (1131., 1), (2071., 1), (3017., 1), (3890., 1), (4655., 1), (5304., 1), (5840., 1), (6276., 1), (6625., 1), (6902., 1), (7119., 1), (7288., 1), (7419., 1), (7520., 1), (7597., 1), (7656., 1), (7701., 1), (7735., 1), (7761., 1), (7780., 1), (7794., 1), (7805., 1), (7813., 1), (7819., 1), (7825., 1), (7830., 1), (7835., 1), (7837., 22), (7832., 1), (7820., 1), (7805., 1), (7791., 1), (7777., 1), (7766., 1), (7756., 1), (7748., 1), (7741., 1), (7736., 1), (7731., 1), (7728., 1), (7725., 1), (7723., 1), (7722., 1), (7721., 1), (7720., 1), (7719., 2), (7718., 1), (7717., 4)], ""),
        (joined([vec![notch(3.)], rests(5), vec![down(200.), up(200.)], rests(5), vec![notch(1.)], rests(5), vec![wheel(-30.), wheel(-20.)], rests(5)]), &[(0., 1), (16., 1), (52., 1), (95., 1), (139., 1), (179., 1), (214., 8), (219., 1), (231., 1), (246., 1), (260., 1), (274., 1), (285., 1), (315., 1), (335., 5)], "109,"),
        (joined([vec![notch(3.)], rests(5), vec![key("pagedown")], rests(120), vec![notch(1.)], rests(5), vec![rest()], rests(5)]), &[(0., 1), (16., 1), (52., 1), (95., 1), (139., 1), (179., 1), (214., 2), (238.3440916046087, 1), (287.87313508813395, 1), (341.5934032053795, 1), (390.25860406872937, 1), (430.6693039212096, 1), (462.541294318876, 1), (486.8366546457929, 1), (504.9132006084593, 1), (518.1212964614042, 1), (527.6374028078732, 1), (534.4169666683051, 1), (539.2028188673776, 1), (542.5555546454515, 1), (544.8891983265742, 1), (546.5045505240505, 1), (547.6173550390702, 1), (548.3807521281775, 1), (548.9025194423785, 1), (549.2579680845104, 1), (549.4994035215439, 1), (550., 100), (555., 1), (567., 1), (582., 1), (596., 1), (610., 1), (621., 6)], ""),
    ];
    let mut wrong = Vec::new();
    for (run, (acts, offsets, log)) in runs.into_iter().enumerate() {
        let (seen, told) = played(&List { stack: STACKS[1], ..Default::default() }.source(), 2, &acts);
        wrong.extend(differs(&seen, offsets).into_iter().chain((told != log).then_some(told)).map(|what| format!("{run}: {what}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn strips_and_lists_in_a_list_scroll_to_the_recorded_places() {
    const SPECIAL: &str = r##"
        if i % 7 == 3 {
            ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 4) { for j in range(14) key j { Text("\(i) \(j)").frame(width: 60, height: 50).background(last == j ? "#ff8800" : "#cce8cc").onTap { last = j; log = log + "s\(j)," } } } }.frame(width: 280, height: 50)
        } else if i == 109 {
            ScrollView { VStack(spacing: 2) { for j in range(9) key j { Text("in \(j)").frame(width: 260, height: 30).background(last == j ? "#ff8800" : "#eeccee").onTap { last = j; log = log + "n\(j)," } } } }.frame(width: 280, height: 90)
        } else {
    "##;
    let acts = || joined([
        vec![wheel_at(90., -130., 0.), wheel_at(90., -40., 0.), lift(), down(90.), up(90.), wheel_at(90., 0., -120.), lift(), wheel_at(340., 0., -60.), lift(), down(340.), up(340.), wheel_at(340., 0., -300.), lift(), rest(), wheel(-700.), lift(), wheel_at(200., -90., 0.), down(200.), up(200.), rest()],
        vec![Box::new(|page: &Page| { page.set("last", Input::Int(2)); }) as Act, rest(), wheel_at(200., 0., 900.), lift(), down(340.), up(340.)],
        rests(20),
    ]);
    let expected: [(&[(f64, usize)], &str); 2] = [
        (&[(0., 6), (120., 6), (284., 3), (991., 8), (91., 23)], "s5,n3,n6,"),
        (&[(0., 6), (120., 6), (284., 3), (984., 8), (84., 23)], "s5,n3,125,n6,"),
    ];
    let mut wrong = Vec::new();
    for (stack, (offsets, log)) in STACKS.into_iter().zip(expected) {
        let (seen, told) = played(&List { stack, special: SPECIAL, ..Default::default() }.source(), 2, &acts());
        wrong.extend(differs(&seen, offsets).into_iter().chain((told != log).then_some(told)).map(|what| format!("{stack}: {what}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn rows_that_come_and_go_are_heard_as_the_list_scrolls() {
    let source = List { stack: "List(spacing: 0)", height: "44", look: r#".onAppear { log = log + "a\(i)," }.onDisappear { log = log + "d\(i)," }"#, ..Default::default() }.source();
    let (seen, told) = played(&source, 2, &[wheel(-6.), rest(), wheel(-40.), rest(), wheel(-900.), rest(), wheel(600.), rest(), down(240.), up(240.)]);
    assert_eq!(differs(&seen, &[(0., 1), (6., 2), (46., 2), (946., 2), (346., 3)]), None);
    assert_eq!(told, "a100,a101,a102,a103,a104,a105,a106,a107,a108,a109,a110,a111,a112,a113,d100,d101,d102,d103,d104,d105,d106,d107,d108,a117,a118,a119,a120,a121,a122,a123,a124,a125,a126,a127,a128,a129,a130,a131,a132,a133,d129,d130,d131,d132,d133,a103,a104,a105,a106,a107,a108,a114,a115,a116,112,");
}

#[test]
fn a_screen_reader_does_not_interrupt_a_notch_of_the_wheel() {
    let source = List { stack: STACKS[1], ..Default::default() }.source();
    let run = |act: fn() -> Act| played(&source, 2, &joined([vec![notch(2.)], (0..24).map(|_| act()).collect(), vec![rest()]])).0;
    let read = run(|| {
        Box::new(|page| {
            screen_access::set_active_for_test(true);
            page.describe();
            assert!(!screen_access::told_for_test().is_empty());
            screen_access::set_active_for_test(false);
        })
    });
    assert_eq!(read, run(rest));
    assert!((read[read.len() - 1] - 240.).abs() <= 0.01, "{read:?}");
}
