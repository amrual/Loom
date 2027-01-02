use crate::{
    desktop_input::{Host, Screen},
    pointer::surface,
};
use loom_runtime::{model::Value, session::Event};

#[test]
fn a_repeating_timer_keeps_its_interval_at_every_frame_rate() {
    for rate in [60., 144.] {
        for (interval, expected) in [(0.01, 1000), (0.04, 250), (0.42, 23)] {
            let mut screen = Screen::open(
                &format!(
                    r#"state kept = 0
                    state late = 0
                    state first = ""
                    state second = ""
                    on start {{ first = every({interval}) {{ kept += 1 }}; second = every({interval}) {{ late += 1 }} }}
                    on stop {{ first.cancel() }}
                    Rect()"#
                ),
                surface(100., 100.),
            );
            let step = |screen: &mut Screen, events: Vec<Event<'_>>, now: f64| {
                screen.page.with_session(|session| session.step_at(now, events, false, false, false).map(|_| ())).unwrap();
            };
            step(&mut screen, vec![Event::Handler("start", &[])], 0.);
            let frames = (rate * 10.005) as u32;
            for frame in 1..=frames {
                step(&mut screen, Vec::new(), f64::from(frame) / rate);
            }
            let count = |screen: &Screen, name: &str| screen.value(name);
            assert_eq!(count(&screen, "kept"), Value::Int(expected), "{interval} at {rate}");
            let last = f64::from(frames) / rate;
            step(&mut screen, vec![Event::Handler("stop", &[])], last);
            step(&mut screen, Vec::new(), last + 60.);
            assert_eq!([count(&screen, "kept"), count(&screen, "late")], [Value::Int(expected), Value::Int(expected + 1)], "{interval} at {rate}");
        }
    }
}
