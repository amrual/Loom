use super::{
    Output,
    effects::tests::bind_effects,
    perform,
    queries::query,
    stage::{Reply, Stage},
};
use loom_runtime::{
    page::effects::Options,
    session::{
        Event,
        Input::{Bool, Double, Int, List, Null, Record, Text},
    },
};

#[test]
fn only_a_nonempty_name_installs_a_handler() {
    let page = Stage::ready(r#"Rect().frame(width: 20, height: 20).id("row")"#);
    assert!(crate::page_presented(page.id, crate::with_page_snapshot(page.id, |s| s.revision).unwrap()));
    for (options, expected) in [
        (Null, None),
        (Text("x"), None),
        (Record(&[]), None),
        (Record(&[("then", Text(""))]), None),
        (Record(&[("then", Text("land"))]), Some("land")),
    ] {
        assert!(
            query(
                page.id,
                &[Text("effectPlay"), Text("row"), options, Bool(false), Int(0)]
            )
            .is_some()
        );
        assert_eq!(Options::from_host(options).unwrap().then.as_deref(), expected);
    }
}

#[test]
fn reaction_flights_keep_their_centres_and_elevation() {
    let page = Stage::ready("Rect()");
    for ([x, y], [u, v]) in [
        ([20., 300.], [200., 60.]),
        ([250., 40.], [30., 350.]),
        ([10., 100.], [10., 10.]),
    ] {
        let from = [Double(x - 1.), Double(y - 1.), Int(2), Int(2)];
        let to = [Double(u - 1.), Double(v - 1.), Int(2), Int(2)];
        let options = Record(&[("elevation", Int(50))]);
        let plan = query(page.id, &[Text("effectFly"), List(&from), List(&to), options, Int(0)]).unwrap();
        let mut reply = Reply(&plan);
        reply.numbers::<5>();
        assert_eq!(reply.numbers(), [x, y, u, v, 50.]);
    }
}

#[test]
fn reduce_motion_skips_the_flight_and_calls_land() {
    let mut page = Stage::open(
        r#"import effects
        state landed = false
        on go() { effects.fly("sticker:1", [0, 0, 10, 10], "status", ["then": "land"]) }
        on land() { landed = true }
        Text("x").id("status")
    "#,
    );
    page.size = [100., 100.];
    page.reduces_motion = true;
    bind_effects(page.id);
    page.draw(0., &[]);
    assert_eq!(page.value("landed"), "false");
    page.page(|live| {
        live.surface.draws_named_effects = true;
        for (now, events) in [(1., &[Event::Handler("go", &[])][..]), (1.1, &[][..])] {
            live.surface.now = now;
            perform(live, live.surface, events, &[], Output::Advance).unwrap();
            assert!(live.page.snapshot().unwrap().effects.is_empty());
        }
    });
    assert_eq!(page.value("landed"), "true");
}
