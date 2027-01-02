use super::*;

fn run(source: &str, steps: &[&dyn Fn(&Page, &Heard)]) -> Vec<String> {
    let heard = Heard::default();
    let mut next = 0;
    let (outer, _) = film(source, [40., 40.], |_, page| {
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page, &heard);
        true
    });
    assert_eq!(next, steps.len());
    [outer, heard.take()].concat()
}

#[test]
fn a_delay_starts_at_the_call_and_not_at_the_last_frame_before_a_rest() {
    let source = r#"on run { after(0.5) { emit("fired") } } Rect().fillWidth().fillHeight()"#;
    let rest = |page: &Page, _: &Heard| page.wait(2.);
    let call = |page: &Page, _: &Heard| assert!(page.handle("run", &[]));
    let short = |page: &Page, _: &Heard| page.wait(0.4);
    let last = |page: &Page, _: &Heard| page.wait(0.15);
    let frame = |_: &Page, _: &Heard| ();
    assert_eq!(run(source, &[&rest, &call, &short, &frame]), Vec::<String>::new());
    assert_eq!(run(source, &[&rest, &call, &short, &last, &frame]), ["fired"]);
}

#[test]
fn a_delay_set_before_the_first_frame_counts_from_it_and_a_cancelled_timer_stays_quiet() {
    let outer = r#"
        state ticks = ""
        on run { ticks = every(1) { emit("cancelled") }; after(1) { emit("outer") }; ticks.cancel() }
        Media("one").fillWidth().fillHeight()
    "#;
    let inner = r#"on run { after(1) { emit("inner") } } Rect().fillWidth().fillHeight()"#;
    let child = std::cell::OnceCell::new();
    let heard = run(outer, &[
        &|page, heard| {
            assert!(child.set(put_inside(page, "one", inner, heard, "child")).is_ok());
            assert!(page.handle("run", &[]));
            assert!(child.get().unwrap().handle("run", &[]));
        },
        &|page, _| page.wait(0.9),
        &|_, heard| {
            assert!(heard.borrow().is_empty());
        },
        &|page, _| page.wait(0.2),
        &|page, _| page.wait(2.),
        &|_, _| (),
    ]);
    assert_eq!(heard, ["outer", "child inner"]);
}

#[test]
fn the_clock_of_the_window_moves_in_small_steps() {
    let shortest = (0..10).map(|_| {
        let start = window::now();
        std::iter::repeat_with(window::now).find(|&next| next != start).unwrap() - start
    }).fold(f64::INFINITY, f64::min);
    assert!(shortest < 0.002, "{shortest}");
}
