use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use loom_runtime::model::Value;

type Act = Box<dyn Fn(&Page)>;

fn scrolled(y: f32, delta: ScrollDelta, touch_phase: TouchPhase) -> Act {
    Box::new(move |page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(150., y), delta, touch_phase, ..Default::default() })))
}

fn wheel_at(y: f32, x: f32, dy: f32) -> Act {
    scrolled(y, ScrollDelta::Pixels(at(x, dy)), TouchPhase::Moved)
}

fn wheel(dy: f32) -> Act {
    wheel_at(260., 0., dy)
}

fn turned(y: f32, dy: f32) -> Act {
    scrolled(y, ScrollDelta::Lines(gpui::point(0., dy / 40.)), TouchPhase::Moved)
}

fn lift() -> Act {
    scrolled(260., ScrollDelta::Pixels(Point::default()), TouchPhase::Ended)
}

fn glide(dy: f64) -> Act {
    Box::new(move |page| _ = page.glide([150., 260.], [0., dy]))
}

fn tap(y: f32) -> [Act; 2] {
    [Box::new(move |page| hold(page, 150., y)), Box::new(move |page| let_go(page, 150., y))]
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

fn led(source: &str, names: &[usize], acts: &[Act]) -> (Vec<f64>, Vec<String>) {
    let (mut offsets, mut told) = (Vec::new(), Vec::new());
    film(source, [300., 400.], |index, page| {
        crate::desktop::window::set_test_time(Some(10. + f64::from(index) / 60.));
        page.wait(0.);
        let Some(act) = acts.get(index as usize) else {
            told = loom_bridge::with_page_snapshot(page.0.id, |page| {
                let values = page.session.values();
                names.iter().map(|&name| match page.session.state()[name] {
                    Value::Record(id) => {
                        let (keys, fields) = values.record(id).unwrap();
                        let mut fields = keys.iter().zip(fields).map(|(&key, &field)| format!("{}:{}", values.string(key).unwrap(), values.text(field).unwrap())).collect::<Vec<_>>();
                        fields.sort();
                        format!("{{{}}}", fields.join(","))
                    }
                    value => values.text(value).unwrap(),
                })
                .collect()
            })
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
    Some(format!("step {first} of {}/{}: {:?} is not {:?}", offsets.len(), expected.len(), around(offsets), around(&expected)))
}

const STACKS: [&str; 2] = ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"];

#[test]
fn a_list_glides_after_a_swipe_and_stops_at_a_press_and_at_its_end() {
    let acts = || joined([
        vec![wheel(-60.), wheel(-70.), lift(), glide(-65.), glide(-50.)], tap(200.).into(),
        vec![rest(), wheel(-900.), lift(), glide(300.), glide(400.), glide(400.), glide(100.)], rests(50), tap(200.).into(),
        vec![wheel(-20.), lift(), glide(-20.), rest()],
    ]);
    let expected: [(&[(f64, usize)], &str); 2] = [
        (&[(0., 1), (60., 1), (130., 2), (195., 1), (245., 4), (1222., 2), (992., 1), (592., 1), (192., 1), (92., 53), (112., 2), (132., 1)], r#"109,106,"#),
        (&[(0., 1), (60., 1), (130., 2), (195., 1), (245., 4), (1145., 2), (845., 1), (445., 1), (45., 1), (0., 1), (-25., 1), (-41., 1), (-50., 1), (-54., 1), (-55., 1), (-53., 1), (-50., 1), (-47., 1), (-43., 1), (-39., 1), (-34., 1), (-31., 1), (-27., 1), (-23., 1), (-20., 1), (-18., 1), (-15., 1), (-13., 1), (-11., 1), (-10., 1), (-8., 1), (-7., 1), (-6., 1), (-5., 1), (-4., 2), (-3., 2), (-2., 3), (-1., 5), (0., 16), (20., 2), (40., 1)], r#"109,104,"#),
    ];
    let mut wrong = Vec::new();
    for (stack, (offsets, log)) in STACKS.into_iter().zip(expected) {
        let source = format!(
            r##"
            state last = -1
            state log = ""
            VStack(spacing: 0) {{ Text("Last \(log)").frame(width: 300, height: 40)
                ScrollView {{ {stack} {{ for i in range(100, 300) key i {{ Text("Row \(i) \(last == i ? "on" : "")").padding(6).frame(width: 280, height: 24 + (i % 5) * 7).background(last == i ? "#ff8800" : "#dde4ff").onTap {{ last = i; log = log + "\(i)," }} }} }} }}.frame(width: 300, height: 360)
            }}
            "##
        );
        let (seen, told) = led(&source, &[1], &acts());
        wrong.extend(differs(&seen, offsets).into_iter().chain((told != [log]).then(|| format!("{told:?} is not {log}"))).map(|what| format!("{stack}: {what}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_view_that_reads_the_wheel_beside_a_list_hears_the_steps_the_list_does_not_take() {
    const SOURCE: &str = r##"
        state log = ""
        state sum = 0
        VStack(spacing: 0) {
            Text("\(sum) \(log)").frame(width: 300, height: 100).background("#ffe4dd").onScroll { sum = sum + dy; log = log + phase + "/" + momentumPhase + "," }
            ScrollView { LazyVStack(spacing: 3) { for i in range(200) key i {
                if i % 20 == 19 { Rect().fill("#88cc88").frame(width: 280, height: 60).onScroll { sum = sum + dy; log = log + "r\(i)" + phase + "," } } else { Text("Row \(i)").frame(width: 280, height: 24 + (i % 5) * 7).background("#dde4ff").onTap { log = log + "t\(i)," } }
            } } }.frame(width: 300, height: 300)
        }
    "##;
    let runs = [
        joined([vec![rest(), wheel(-90.), wheel(-60.), wheel_at(50., 0., -20.), wheel(-30.), lift(), rest(), wheel_at(50., 0., -12.), wheel_at(50., 0., -9.), wheel(-30.), lift(), glide(-8.), glide(-4.)], rests(40), vec![wheel(-77.)], tap(300.).into(), vec![lift()], rests(40)]),
        joined([vec![rest(), turned(260., -3.), turned(50., -40.), turned(260., -120.)], tap(200.).into(), vec![rest()], rests(40), vec![wheel(-100.), lift(), glide(-60.), glide(-30.), wheel_at(50., 0., 5.), lift()], rests(40)]),
        joined([vec![rest(), wheel(-470.), rest(), lift()], rests(40), (0..12).flat_map(|step| { let y = 140. + step as f32 * 20.; [wheel_at(y, 0., -9.), lift(), turned(y, -6.), rest()] }).collect(), rests(40)]),
    ];
    let expected: [(&[(f64, usize)], &str, &str); 3] = [
        (&[(0., 2), (90., 1), (150., 2), (180., 49), (257., 43)], r#"began/,changed/,changed/,ended/,/began,/changed,/ended,t11,"#, r#"-63"#),
        (&[(0., 2), (3., 2), (123., 44), (223., 2), (283., 1), (313., 42)], r#"/,t5,began/,ended/,"#, r#"4"#),
        (&[(0., 2), (470., 43), (479., 2), (485., 2), (494., 2), (500., 2), (509., 2), (515., 2), (524., 2), (530., 2), (539., 2), (545., 2), (554., 2), (560., 2), (569., 2), (575., 2), (584., 2), (590., 10), (599., 2), (605., 2), (614., 2), (620., 41)], r#"r19began,r19ended,r19,r19began,r19ended,r19,"#, r#"-18.299999999999997"#),
    ];
    let mut wrong = Vec::new();
    for (run, (acts, (offsets, log, sum))) in runs.into_iter().zip(expected).enumerate() {
        let (seen, told) = led(SOURCE, &[0, 1], &acts);
        wrong.extend(differs(&seen, offsets).into_iter().chain((told != [log, sum]).then(|| format!("{told:?} is not {log} {sum}"))).map(|what| format!("run {run}: {what}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_bound_place_of_a_list_follows_its_scroll() {
    let first = || joined([vec![rest(), wheel(-13.), wheel(-45.), wheel(-300.)], tap(200.).into(), vec![lift(), glide(-60.), glide(-30.), glide(-8.)], rests(40), vec![wheel(200.)], tap(300.).into(), vec![lift()], rests(40)]);
    let second = || joined([vec![rest(), wheel(9.), wheel(20.), wheel(30.), lift()], rests(40), vec![turned(260., -3.), turned(260., -120.), Box::new(|page: &Page| press(page, "end")) as Act], rests(80), vec![wheel(-20.), wheel(60.), lift()], rests(40)]);
    let expected: [(&[(f64, usize)], [&str; 5]); 12] = [
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"256"#, r#"{y:0}"#, r#"0"#, r#"12"#, r#""#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (5268., 1), (5293.096997320835, 1), (5317.039557173027, 1), (5340.091911004853, 1), (5362.3258445456195, 1), (5383.767016029714, 1), (5404.419027989462, 1), (5424.271680867256, 1), (5443.304439971792, 1), (5461.487922457404, 1), (5478.784364592609, 1), (5495.147446276923, 1), (5510.521618182168, 1), (5524.840962608843, 1), (5538.02754528229, 1), (5549.9891497534345, 1), (5560.616209601828, 1), (5569.777647732344, 1), (5577.3151706987, 1), (5583.035305098495, 1), (5586.69802079357, 1), (5588., 60), (5608., 1), (5604., 2), (5601., 1), (5599., 1), (5597., 1), (5595., 1), (5594., 1), (5593., 1), (5592., 1), (5591., 1), (5590., 3), (5589., 5), (5588., 23)], [r#"5588"#, r#"{y:0}"#, r#"0"#, r#"-1"#, r#""#]),
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"256"#, r#"{y:0}"#, r#"7"#, r#"12"#, r#"13,58,358,418,448,456,256,"#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (5268., 1), (5293.096997320835, 1), (5317.039557173027, 1), (5340.091911004853, 1), (5362.3258445456195, 1), (5383.767016029714, 1), (5404.419027989462, 1), (5424.271680867256, 1), (5443.304439971792, 1), (5461.487922457404, 1), (5478.784364592609, 1), (5495.147446276923, 1), (5510.521618182168, 1), (5524.840962608843, 1), (5538.02754528229, 1), (5549.9891497534345, 1), (5560.616209601828, 1), (5569.777647732344, 1), (5577.3151706987, 1), (5583.035305098495, 1), (5586.69802079357, 1), (5588., 60), (5608., 1), (5604., 2), (5601., 1), (5599., 1), (5597., 1), (5595., 1), (5594., 1), (5593., 1), (5592., 1), (5591., 1), (5590., 3), (5589., 5), (5588., 23)], [r#"5588"#, r#"{y:0}"#, r#"43"#, r#"-1"#, r#"-2,-4,-3,-2,-1,0,3,123,5268,5293.096997320835,5317.039557173027,5340.091911004853,5362.3258445456195,5383.767016029714,5404.419027989462,5424.271680867256,5443.304439971792,5461.487922457404,5478.784364592609,5495.147446276923,5510.521618182168,5524.840962608843,5538.02754528229,5549.9891497534345,5560.616209601828,5569.777647732344,5577.3151706987,5583.035305098495,5586.69802079357,5588,5608,5604,5601,5599,5597,5595,5594,5593,5592,5591,5590,5589,5588,"#]),
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"0"#, r#"{contentHeight:5719,contentWidth:300,fromBottom:5143,fromTrailing:0,height:320,rootX:0,rootY:80,width:300,x:0,y:256}"#, r#"0"#, r#"12"#, r#""#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (5268., 1), (5293.096997320835, 1), (5317.039557173027, 1), (5340.091911004853, 1), (5362.3258445456195, 1), (5383.767016029714, 1), (5404.419027989462, 1), (5424.271680867256, 1), (5443.304439971792, 1), (5461.487922457404, 1), (5478.784364592609, 1), (5495.147446276923, 1), (5510.521618182168, 1), (5524.840962608843, 1), (5538.02754528229, 1), (5549.9891497534345, 1), (5560.616209601828, 1), (5569.777647732344, 1), (5577.3151706987, 1), (5583.035305098495, 1), (5586.69802079357, 1), (5588., 60), (5608., 1), (5604., 2), (5601., 1), (5599., 1), (5597., 1), (5595., 1), (5594., 1), (5593., 1), (5592., 1), (5591., 1), (5590., 3), (5589., 5), (5588., 23)], [r#"0"#, r#"{contentHeight:5908,contentWidth:300,fromBottom:0,fromTrailing:0,height:320,rootX:0,rootY:80,width:300,x:0,y:5588}"#, r#"0"#, r#"-1"#, r#""#]),
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"256"#, r#"{y:0}"#, r#"0"#, r#"12"#, r#""#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (7557., 1), (7580.1848491472465, 1), (7627.355366750604, 1), (7678.517526862266, 1), (7724.865337208314, 1), (7763.3517180202, 1), (7793.705994589405, 1), (7816.844432995993, 1), (7834.060191055675, 1), (7846.639329963242, 1), (7855.702288388451, 1), (7862.159015874577, 1), (7866.716970349883, 1), (7869.910052043287, 1), (7872.132569834833, 1), (7873.6710004990955, 1), (7874.730814322924, 1), (7875.457859169693, 1), (7875.9547804213125, 1), (7876.293302937629, 1), (7876.523241449089, 1), (7877., 60), (7897., 1), (7893., 2), (7890., 1), (7888., 1), (7886., 1), (7884., 1), (7883., 1), (7882., 1), (7881., 1), (7880., 1), (7879., 3), (7878., 5), (7877., 23)], [r#"7877"#, r#"{y:0}"#, r#"0"#, r#"-1"#, r#""#]),
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"256"#, r#"{y:0}"#, r#"7"#, r#"12"#, r#"13,58,358,418,448,456,256,"#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (7557., 1), (7580.1848491472465, 1), (7627.355366750604, 1), (7678.517526862266, 1), (7724.865337208314, 1), (7763.3517180202, 1), (7793.705994589405, 1), (7816.844432995993, 1), (7834.060191055675, 1), (7846.639329963242, 1), (7855.702288388451, 1), (7862.159015874577, 1), (7866.716970349883, 1), (7869.910052043287, 1), (7872.132569834833, 1), (7873.6710004990955, 1), (7874.730814322924, 1), (7875.457859169693, 1), (7875.9547804213125, 1), (7876.293302937629, 1), (7876.523241449089, 1), (7877., 60), (7897., 1), (7893., 2), (7890., 1), (7888., 1), (7886., 1), (7884., 1), (7883., 1), (7882., 1), (7881., 1), (7880., 1), (7879., 3), (7878., 5), (7877., 23)], [r#"7877"#, r#"{y:0}"#, r#"43"#, r#"-1"#, r#"-2,-4,-3,-2,-1,0,3,123,7557,7580.1848491472465,7627.355366750604,7678.517526862266,7724.865337208314,7763.3517180202,7793.705994589405,7816.844432995993,7834.060191055675,7846.639329963242,7855.702288388451,7862.159015874577,7866.716970349883,7869.910052043287,7872.132569834833,7873.6710004990955,7874.730814322924,7875.457859169693,7875.9547804213125,7876.293302937629,7876.523241449089,7877,7897,7893,7890,7888,7886,7884,7883,7882,7881,7880,7879,7878,7877,"#]),
        (&[(0., 2), (13., 1), (58., 1), (358., 4), (418., 1), (448., 1), (456., 41), (256., 43)], [r#"0"#, r#"{contentHeight:8197,contentWidth:280,fromBottom:7621,fromTrailing:0,height:320,rootX:0,rootY:80,width:300,x:0,y:256}"#, r#"0"#, r#"12"#, r#""#]),
        (&[(0., 3), (-2., 1), (-4., 2), (-3., 2), (-2., 2), (-1., 5), (0., 31), (3., 1), (123., 1), (7557., 1), (7580.1848491472465, 1), (7627.355366750604, 1), (7678.517526862266, 1), (7724.865337208314, 1), (7763.3517180202, 1), (7793.705994589405, 1), (7816.844432995993, 1), (7834.060191055675, 1), (7846.639329963242, 1), (7855.702288388451, 1), (7862.159015874577, 1), (7866.716970349883, 1), (7869.910052043287, 1), (7872.132569834833, 1), (7873.6710004990955, 1), (7874.730814322924, 1), (7875.457859169693, 1), (7875.9547804213125, 1), (7876.293302937629, 1), (7876.523241449089, 1), (7877., 60), (7897., 1), (7893., 2), (7890., 1), (7888., 1), (7886., 1), (7884., 1), (7883., 1), (7882., 1), (7881., 1), (7880., 1), (7879., 3), (7878., 5), (7877., 23)], [r#"0"#, r#"{contentHeight:8197,contentWidth:280,fromBottom:0,fromTrailing:0,height:320,rootX:0,rootY:80,width:300,x:0,y:7877}"#, r#"0"#, r#"-1"#, r#""#]),
    ];
    let mut expected = expected.into_iter();
    let mut wrong = Vec::new();
    for rows in STACKS {
        for (offset, told_of) in [("(offset: $y)", ""), ("(offset: $y)", r#".onChange { log = log + 1; calls = calls + "\(y)," }"#), ("", ".geometry($box)")] {
            let source = format!(
                r##"
                state y = 0
                state box = ["y": 0]
                state log = 0
                state calls = ""
                state last = -1
                VStack(spacing: 0) {{
                    Text("\(round(y + box.y)) \(log) \(last)").frame(width: 300, height: max(30, 80 - y)).background("#ffe4dd").opacity(clamp(1 - y / 400, 0.3, 1))
                    ScrollView{offset} {{ {rows} {{ for i in range(200) key i {{ Text("Row \(i)").frame(width: 280, height: 24 + (i % 5) * 7).background("#dde4ff").onTap {{ last = i }} }} }} }}.frame(width: 300, height: 320){told_of}
                }}.frame(width: 300, height: 400, alignment: .top)
                "##
            );
            for (run, acts) in [first(), second()].into_iter().enumerate() {
                let (offsets, values) = expected.next().unwrap();
                let (seen, told) = led(&source, &[0, 1, 2, 4, 3], &acts);
                wrong.extend(differs(&seen, offsets).into_iter().chain((told != values).then(|| format!("{told:?} is not {values:?}"))).map(|what| format!("{rows} {offset}{told_of} run {run}: {what}")));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
