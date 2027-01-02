use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};

type Act = Box<dyn Fn(&Page)>;

const SIZE: [f32; 2] = [300., 400.];

fn scrolled(y: f32, delta: ScrollDelta, touch_phase: TouchPhase) -> Act {
    Box::new(move |page| {
        window::end_scroll_at_rest(false);
        window::glide_after_lift(true);
        page.input(PlatformInput::Scroll(ScrollEvent { position: at(150., y), delta, touch_phase, ..Default::default() }))
    })
}

fn wheel_at(y: f32, x: f32, dy: f32) -> Act {
    scrolled(y, ScrollDelta::Pixels(at(x, dy)), TouchPhase::Moved)
}

fn wheel(dy: f32) -> Act {
    wheel_at(260., 0., dy)
}

fn notch(count: f32) -> Act {
    let turn = scrolled(260., ScrollDelta::Lines(gpui::point(0., -3. * count)), TouchPhase::Moved);
    Box::new(move |page| {
        page.0.view.set(View { is_capturing: false, ..page.0.view.get() });
        turn(page);
    })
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
        crate::desktop::window::set_test_time(Some(1.));
        page.wait(1. / 60.);
        let Some(act) = acts.get(index as usize) else {
            told = loom_bridge::with_page_snapshot(page.0.id, |page| page.session.values().text(page.session.state()[log]).unwrap().to_owned())
            .unwrap();
            return false;
        };
        let first = loom_bridge::with_page_snapshot(page.0.id, |page| page.layout.layout.tree.scroll_places().find(|place| place[3] > 400.));
        offsets.push(first.flatten().map_or(-1., |place| place[1]));
        act(page);
        true
    });
    crate::desktop::window::set_test_time(None);
    (offsets, told)
}

fn differs(offsets: &[f64], expected: &[(f64, usize)]) -> Option<String> {
    let expected: Vec<f64> = expected.iter().flat_map(|&(offset, count)| std::iter::repeat_n(offset, count)).collect();
    let first = (0..offsets.len().max(expected.len())).find(|&at| !matches!((offsets.get(at), expected.get(at)), (Some(a), Some(b)) if (a - b).abs() <= 0.01))?;
    let around = |list: &[f64]| list.iter().skip(first.saturating_sub(2)).take(8).copied().collect::<Vec<_>>();
    let runs = |list: &[f64]| list.chunk_by(|a, b| a == b).map(|run| format!("({}, {})", run[0], run.len())).collect::<Vec<_>>().join(" ");
    Some(format!("step {first} of {}/{}: {:?} is not {:?}\nSEEN {}\nWANT {}", offsets.len(), expected.len(), around(offsets), around(&expected), runs(offsets), runs(&expected)))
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
fn a_press_after_a_jump_meets_the_row_under_it() {
    let middle = || joined([vec![wheel(-4000.)], tap(200.), vec![wheel(-35.)], tap(200.), vec![rest(), wheel(1500.)], tap(200.), vec![wheel(-70.), rest()]]);
    let end = || joined([vec![wheel(-90000.), rest()], tap(200.), vec![wheel(300.)], tap(200.), vec![wheel(-90.)], tap(200.), vec![rest()]]);
    let expected = [
        ("24 + (i % 5) * 7", middle(), STACKS[0], "241,242,192,"),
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
        (joined([vec![notch(1.)], rests(24), vec![down(200.), up(200.), rest()]]), &[(0., 1), (17., 1), (32., 1), (46., 1), (60., 1), (71., 1), (81., 1), (89., 1), (96., 1), (101., 1), (106., 1), (109., 1), (112., 1), (114., 1), (115., 1), (116., 1), (117., 1), (118., 2), (119., 1), (120., 8)], "107,"),
        (joined([vec![notch(2.), rest(), notch(1.), rest(), notch(1.)], rests(24), vec![notch(3.), rest(), rest(), notch(-1.)], rests(24), vec![down(260.), up(260.), rest()]]), &[(0., 1), (35., 1), (63., 1), (98., 1), (136., 1), (180., 1), (226., 1), (270., 1), (310., 1), (344., 1), (372., 1), (395., 1), (414., 1), (429., 1), (441., 1), (450., 1), (457., 1), (463., 1), (467., 1), (470., 1), (472., 1), (474., 1), (476., 1), (477., 1), (478., 2), (479., 1), (480., 3), (532., 1), (575., 1), (619., 1), (602., 1), (587., 1), (573., 1), (559., 1), (548., 1), (538., 1), (530., 1), (523., 1), (518., 1), (513., 1), (510., 1), (507., 1), (505., 1), (504., 1), (503., 1), (502., 1), (501., 2), (500., 1), (499., 8)], "118,"),
        (joined([vec![notch(-1.), rest(), notch(100.)], rests(24), vec![notch(2.)], rests(24), vec![notch(-1.)], rests(24)]), &[(0., 3), (1131., 1), (2071., 1), (3017., 1), (3890., 1), (4655., 1), (5304., 1), (5840., 1), (6276., 1), (6625., 1), (6902., 1), (7119., 1), (7288., 1), (7419., 1), (7520., 1), (7597., 1), (7656., 1), (7701., 1), (7735., 1), (7761., 1), (7780., 1), (7794., 1), (7805., 1), (7813., 1), (7819., 1), (7824., 1), (7827., 1), (7830., 1), (7832., 1), (7833., 1), (7834., 1), (7835., 2), (7836., 1), (7837., 17), (7820., 1), (7805., 1), (7791., 1), (7777., 1), (7766., 1), (7756., 1), (7748., 1), (7741., 1), (7736., 1), (7731., 1), (7728., 1), (7725., 1), (7723., 1), (7722., 1), (7721., 1), (7720., 1), (7719., 2), (7718., 1), (7717., 5)], ""),
        (joined([vec![notch(3.)], rests(5), vec![down(200.), up(200.)], rests(5), vec![notch(1.)], rests(5), vec![wheel(-30.), wheel(-20.)], rests(5)]), &[(0., 1), (52., 1), (95., 1), (139., 1), (179., 1), (214., 1), (244., 8), (261., 1), (276., 1), (290., 1), (304., 1), (315., 1), (325., 1), (355., 1), (375., 5)], "109,"),
        (joined([vec![notch(3.)], rests(5), vec![key("pagedown")], rests(120), vec![notch(1.)], rests(5), vec![Box::new(|page: &Page| page.cancel_rolling()) as Act], rests(5)]), &[(0., 1), (52., 1), (95., 1), (139., 1), (179., 1), (214., 1), (244., 1), (268.34409160460865, 1), (317.8731350881336, 1), (371.593403205379, 1), (420.25860406872937, 1), (460.66930392120946, 1), (492.54129431887577, 1), (516.8366546457926, 1), (534.9132006084593, 1), (548.1212964614041, 1), (557.6374028078732, 1), (564.4169666683051, 1), (569.2028188673776, 1), (572.5555546454515, 1), (574.8891983265742, 1), (576.5045505240505, 1), (577.6173550390702, 1), (578.3807521281775, 1), (578.9025194423785, 1), (579.2579680845104, 1), (579.4994035215439, 1), (579.6629635721878, 1), (580., 100), (597., 1), (612., 1), (626., 1), (640., 1), (651., 1), (661., 1), (669., 1), (676., 1), (681., 1), (686., 1), (689., 1)], ""),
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
    assert_eq!(told, "a100,a101,a102,a103,a104,a105,a106,a107,a108,a109,a110,a111,a112,a113,d100,d101,d102,d103,d104,a114,a115,a116,a117,a118,a119,a120,a121,a122,a123,a124,a125,a126,a127,a128,a129,a130,a131,a132,a133,d133,a103,a104,112,");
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

#[test]
fn keys_page_a_wheeled_list_to_the_recorded_places() {
    let runs: [(Vec<Act>, &[(f64, usize)], [&str; 2]); 4] = [
        (joined([vec![wheel(-333.), key("pagedown")], rests(120), vec![wheel(-41.), down(200.), up(200.)], rests(120), vec![key("down"), rest(), wheel(-7.), key("pageup")], rests(120), vec![wheel(12.), down(260.), up(260.), rest()]]), &[(0., 1), (333., 1), (357.34409160460876, 1), (406.87313508813406, 1), (460.5934032053796, 1), (509.25860406872937, 1), (549.6693039212096, 1), (581.541294318876, 1), (605.8366546457929, 1), (623.9132006084593, 1), (637.1212964614042, 1), (646.6374028078732, 1), (653.4169666683051, 1), (658.2028188673776, 1), (661.5555546454515, 1), (663.8891983265742, 1), (665.5045505240505, 1), (666.6173550390702, 1), (667.3807521281775, 1), (667.9025194423785, 1), (668.2579680845104, 1), (668.4994035215439, 1), (669., 101), (710., 123), (750., 2), (757., 1), (732.6559083953914, 1), (683.1268649118664, 1), (629.406596794621, 1), (580.7413959312712, 1), (540.3306960787911, 1), (508.45870568112457, 1), (484.16334535420765, 1), (466.08679939154115, 1), (452.8787035385962, 1), (443.36259719212705, 1), (436.58303333169505, 1), (431.79718113262254, 1), (428.4444453545487, 1), (426.11080167342595, 1), (424.4954494759496, 1), (423.3826449609299, 1), (422.6192478718225, 1), (422.09748055762145, 1), (421.7420319154897, 1), (421.50059647845615, 1), (421.3370364278122, 1), (421., 100), (409., 3)], ["121,115,", "121,115,"]),
        (joined([vec![wheel(-500.), key("pagedown"), rest(), rest(), wheel(-30.), wheel(-30.)], rests(120), vec![key("end")], rests(120), vec![wheel(55.), key("home")], rests(120), vec![wheel(-20.), down(200.), up(200.), rest()]]), &[(0., 1), (500., 1), (524.3440916046088, 1), (573.8731350881341, 1), (627.5934032053797, 1), (657.5934032053797, 1), (687.5934032053797, 121), (7503.0829552906525, 1), (7556.149787594429, 1), (7613.707217720049, 1), (7665.848504359352, 1), (7709.145682772724, 1), (7743.294243913081, 1), (7769.324987120492, 1), (7788.692714937634, 1), (7802.844246208647, 1), (7813.040074437006, 1), (7820.3038928588985, 1), (7825.431591643619, 1), (7829.023808548698, 1), (7831.524141064187, 1), (7833.254875561483, 1), (7834.447166113289, 1), (7835.265091565904, 1), (7835.824127973977, 1), (7836.204965804833, 1), (7836.463646630225, 1), (7836.638889541629, 1), (7837., 100), (7782., 1), (333.9170447093479, 1), (280.8502124055711, 1), (223.29278227995107, 1), (171.1514956406477, 1), (127.85431722727616, 1), (93.70575608691921, 1), (67.67501287950817, 1), (48.307285062365516, 1), (34.15575379135307, 1), (23.959925562993295, 1), (16.696107141101816, 1), (11.568408356381315, 1), (7.976191451302146, 1), (5.475858935813531, 1), (3.7451244385174443, 1), (2.552833886710575, 1), (1.7349084340955168, 1), (1.1758720260230149, 1), (0.79503419516751, 1), (0.536353369774436, 1), (0.36111045837025735, 1), (0., 100), (20., 3)], ["104,", "104,"]),
        (joined([vec![wheel(9.), wheel(20.), key("pagedown")], rests(120), vec![wheel(-15.), down(200.), up(200.), rest()]]), &[(0., 2), (-2., 1), (24.199186297438473, 1), (73.43341404594275, 1), (126.83391866249042, 1), (175.20944571117744, 1), (215.37960568358326, 1), (247.06188185269224, 1), (271.21262693956794, 1), (289.1815744143613, 1), (302.3110506491339, 1), (311.77051350544536, 1), (318.50972281908906, 1), (323.2670878026908, 1), (326.5998668201809, 1), (328.91961976510646, 1), (330.5253567709311, 1), (331.63153744955196, 1), (332.390390508367, 1), (332.90905206474537, 1), (333.2623849411501, 1), (333.5023832624871, 1), (334., 101), (349., 3)], ["", ""]),
        (joined([(0..12).map(|_| wheel(-900.)).collect(), vec![wheel(-40.), key("pageup")], rests(120), vec![wheel(25.), down(200.), up(200.), rest()]]), &[(0., 1), (900., 1), (1800., 1), (2700., 1), (3600., 1), (4500., 1), (5400., 1), (6300., 1), (7200., 1), (7855., 1), (7907., 1), (7945., 1), (7974., 1), (7975., 1), (7837., 3), (7798.741395931271, 1), (7758.33069607879, 1), (7726.458705681124, 1), (7702.163345354207, 1), (7684.086799391541, 1), (7670.878703538596, 1), (7661.3625971921265, 1), (7654.583033331694, 1), (7649.797181132622, 1), (7646.444445354548, 1), (7644.110801673426, 1), (7642.4954494759495, 1), (7641.38264496093, 1), (7640.619247871822, 1), (7640.097480557622, 1), (7639.74203191549, 1), (7639.500596478456, 1), (7639., 101), (7614., 3)], ["289,", "289,"]),
    ];
    let mut wrong = Vec::new();
    for (run, (acts, offsets, logs)) in runs.into_iter().enumerate() {
        for (stack, log) in STACKS.into_iter().zip(logs) {
            let (seen, told) = played(&List { stack, ..Default::default() }.source(), 2, &acts);
            let places = (stack == STACKS[1]).then(|| differs(&seen, offsets)).flatten();
            wrong.extend(places.into_iter().chain((told != log).then(|| format!("{told} is not {log}"))).map(|what| format!("{run} {stack}: {what}")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
