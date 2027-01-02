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

fn lift() -> Act {
    scrolled(260., ScrollDelta::Pixels(Point::default()), TouchPhase::Ended)
}

fn down(y: f32) -> Act {
    Box::new(move |page| hold(page, 150., y))
}

fn up(y: f32) -> Act {
    Box::new(move |page| let_go(page, 150., y))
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
        let Some(act) = acts.get(index as usize) else {
            told = loom_bridge::with_page_snapshot(page.0.id, |page| page.session.values().text(page.session.state()[log]).unwrap().to_owned()).unwrap();
            return false;
        };
        let first = loom_bridge::with_page_snapshot(page.0.id, |page| page.layout.layout.tree.scroll_places().find(|place| place[3] > 400.));
        offsets.push(first.flatten().map_or(-1., |place| place[1]));
        act(page);
        true
    });
    (offsets, told)
}

fn differs(offsets: &[f64], expected: &[(f64, usize)]) -> Option<String> {
    let expected: Vec<f64> = expected.iter().flat_map(|&(offset, count)| std::iter::repeat_n(offset, count)).collect();
    let first = (0..offsets.len().max(expected.len())).find(|&at| !matches!((offsets.get(at), expected.get(at)), (Some(a), Some(b)) if (a - b).abs() <= 0.01))?;
    let around = |list: &[f64]| list.iter().skip(first.saturating_sub(2)).take(8).copied().collect::<Vec<_>>();
    let runs = |list: &[f64]| list.chunk_by(|a, b| a == b).map(|run| format!("({}, {})", run[0], run.len())).collect::<Vec<_>>().join(" ");
    Some(format!("step {first} of {}/{}: {:?} is not {:?}\nSEEN {}\nWANT {}", offsets.len(), expected.len(), around(offsets), around(&expected), runs(offsets), runs(&expected)))
}

#[derive(Default)]
struct List<'a> {
    stack: &'a str,
    special: &'a str,
}

impl List<'_> {
    fn source(&self) -> String {
        let Self { stack, special } = *self;
        let row = r##"Text("Row \(i) \(last == i ? "on" : "")").padding(6).frame(width: 280, height: 24 + (i % 5) * 7).background(last == i ? "#ff8800" : "#dde4ff").onTap { last = i; log = log + "\(i)," }"##;
        format!(
            r##"
            state last = -1
            state draft = "a"
            state log = ""
            VStack(spacing: 0) {{ Text("Last \(log)").frame(width: 300, height: 40)
                ScrollView {{ {stack} {{ for i in range(100, 300) key i {{ {special}{row} }} }} }} }}.frame(width: 300, height: 360)
            }}
            "##
        )
    }
}

const STACKS: [&str; 2] = ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"];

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
