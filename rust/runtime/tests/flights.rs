#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    display::{Op, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::{Frame, SlotId, Trust, Value},
    page::{
        Page, Scroll, Surface,
        flights::{
            FlightDelivery, FlightDeliveryRequest, FlightDrop, Flights, LaunchOptions, MOST_ROUTES,
            STAND_IN_FADE_DURATION, STAND_IN_POLL_INTERVAL,
        },
    },
    session::{Event, Input},
};
use std::collections::HashSet;

const FIXTURES: &str = include_str!("fixtures/flights.txt");

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 120.,
            height: 80.,
        }
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let line = FIXTURES
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap();
    let hex = &line[name.len() + 1..];
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn surface(width: f64, height: f64, now: f64, reduces_motion: bool) -> Surface {
    Surface {
        viewport: Size { width, height },
        now,
        reduces_motion,
        renders_frames: true,
        ..Surface::default()
    }
}

fn open(data: &[u8], width: f64, height: f64, now: f64, reduces_motion: bool) -> Page<'static> {
    let s = surface(width, height, now, reduces_motion);
    let mut page = Page::open_scene_only_with_environment(
        data,
        Trust::App,
        &[],
        &[],
        Default::default(),
        s,
        &mut Host,
    )
    .unwrap();
    page.step(&[], &[], s, &mut Host).unwrap();
    page
}

fn step(page: &mut Page<'_>, events: &[Event<'_>], scrolls: &[Scroll], now: f64) {
    let s = Surface {
        now,
        ..page.surface()
    };
    page.step(events, scrolls, s, &mut Host).unwrap();
}

fn read_seen(page: &Page<'_>, slot: usize) -> Vec<(Vec<f64>, String, Option<String>)> {
    let snap = page.snapshot().unwrap();
    let values = snap.session.values();
    let Value::List(rows) = snap.session.state()[slot] else {
        panic!("expected list in slot {slot}");
    };
    values
        .list(rows)
        .unwrap()
        .iter()
        .map(|&row| {
            let Value::List(fields) = row else {
                panic!("expected list row");
            };
            let items = values.list(fields).unwrap();
            let nums: Vec<f64> = items[..25]
                .iter()
                .map(|&v| values.double(v).unwrap())
                .collect();
            let id = values.text(items[25]).unwrap();
            let ghost = match items[26] {
                Value::Null => None,
                other => Some(values.text(other).unwrap()),
            };
            (nums, id, ghost)
        })
        .collect()
}

fn count_fills(page: &Page<'_>) -> usize {
    let snap = page.snapshot().unwrap();
    let scene = snap.display.drawing().unwrap();
    scene
        .commands
        .iter()
        .filter(|cmd| matches!(cmd.step, Step::Fill { .. } | Step::Content(Op::Fill { .. })))
        .count()
}

#[test]
fn single_target_cross_page_launch_catch_and_on_flight_record() {
    let composer_bytes = fixture("composer");
    let target_bytes = fixture("single_target");
    let mut source = open(&composer_bytes, 300., 80., 1., false);
    let mut target = open(&target_bytes, 300., 300., 1., false);
    let mut flights = Flights::new();

    step(&mut source, &[Event::Handler("send", &[])], &[], 1.);
    let serials = flights.launch_from_emits(&source, 1., &[&target], |_, mut opts| {
        opts.source_offset = [10., 200.];
        opts.snapshot_frame = Some(Frame {
            x: 24.,
            y: 14.,
            width: 170.,
            height: 32.,
        });
        opts.anchors = vec![("baseline".into(), [32., 28.])];
        opts.picture = Some(9);
        opts
    });
    assert_eq!(serials, [1]);
    assert!(flights.is_pending("send"));
    assert_eq!(flights.ghost_picture("loom.flight:1"), Some(9));
    assert_eq!(flights.next_deadline(), Some(2.5));

    let early = flights.catch(&mut target, [10., 0.], None, 1.1).unwrap();
    assert!(early.is_empty());
    assert!(read_seen(&target, 1).is_empty());

    step(&mut target, &[Event::Handler("append", &[])], &[], 2.);
    let caught = flights.catch(&mut target, [10., 0.], None, 2.).unwrap();
    assert_eq!(caught.len(), 1);
    assert_eq!(caught[0].id, "send");
    assert_eq!(caught[0].spots.len(), 1);
    assert!(!flights.is_pending("send"));
    assert!(flights.is_landing("send"));
    assert_eq!(flights.ghost_picture("loom.flight:1"), Some(9));
    assert_eq!(flights.next_deadline(), Some(2.5));

    let rows = read_seen(&target, 1);
    assert_eq!(rows.len(), 1);
    let (nums, id, ghost) = &rows[0];
    assert_eq!(
        nums.as_slice(),
        &[
            2., 20., 160., 180., 40., 12., 260., 50., 32., 178., 24., 164., 170., 32., 40., 5.,
            160., 40., 40., 5., 160., 40., 1., 0., 2.,
        ]
    );
    assert_eq!(id, "send");
    assert_eq!(ghost.as_deref(), Some("loom.flight:1"));

    flights.step(2.5);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);
    assert_eq!(flights.ghost_picture("loom.flight:1"), None);

    let serial = flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                source_offset: [10., 200.],
                anchors: vec![("baseline".into(), [32., 28.])],
                ..LaunchOptions::default()
            },
            3.,
            &[],
        )
        .unwrap();
    assert_eq!(serial, 2);
    let caught = flights.catch(&mut target, [10., 0.], None, 3.).unwrap();
    assert_eq!(caught.len(), 1);
    let rows = read_seen(&target, 1);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].2, None);
    assert_eq!(rows[2].2, None);
}

#[test]
fn multi_target_cross_page_album_projects_union_anchors_and_stand_in_covers() {
    let source_bytes = fixture("media_source");
    let target_bytes = fixture("album_target");
    let source = open(&source_bytes, 320., 150., 1., false);
    let mut target = open(&target_bytes, 300., 240., 1., false);
    let mut flights = Flights::new();

    let serial = flights
        .launch_from_page(
            &source,
            "media",
            LaunchOptions {
                source_offset: [0., 195.],
                snapshot_frame: Some(Frame {
                    x: 18.,
                    y: 24.,
                    width: 260.,
                    height: 88.,
                }),
                anchors: vec![("baseline".into(), [22., 37.])],
                picture: Some(42),
                timeout: 1.,
                ..LaunchOptions::default()
            },
            1.,
            &[&target],
        )
        .unwrap();
    assert_eq!(serial, 1);

    step(&mut target, &[Event::Handler("arrive", &[])], &[], 1.);
    let caught = flights.catch(&mut target, [0., 0.], None, 1.).unwrap();
    assert_eq!(caught.len(), 1);
    assert_eq!(caught[0].spots.len(), 2);

    let rows = read_seen(&target, 1);
    assert_eq!(rows.len(), 2);
    for (i, (nums, id, ghost)) in rows.iter().enumerate() {
        let offset = 100. * i as f64;
        assert_eq!(
            nums.as_slice(),
            &[
                (i + 1) as f64,
                13.,
                210. - offset,
                280.,
                110.,
                7.,
                300.,
                100.,
                22.,
                232. - offset,
                18.,
                219. - offset,
                260.,
                88.,
                20.,
                10.,
                120.,
                80.,
                20.,
                10. - offset,
                120.,
                180.,
                2.,
                i as f64,
                1.,
            ]
        );
        assert_eq!(id, "media");
        assert_eq!(ghost.as_deref(), Some("loom.flight:1"));
    }

    assert_eq!(flights.posters().len(), 2);
    assert_eq!(flights.posters()[0].image_name, "photo_1");
    assert_eq!(flights.posters()[1].image_name, "photo_2");
    assert!((flights.posters()[0].crop.y - 0.).abs() < 1e-9);
    assert!((flights.posters()[0].crop.height - (80. / 180.)).abs() < 1e-9);
    assert!((flights.posters()[1].crop.y - (100. / 180.)).abs() < 1e-9);
    assert!((flights.posters()[1].crop.height - (80. / 180.)).abs() < 1e-9);
    assert_eq!(flights.next_deadline(), Some(1. + STAND_IN_POLL_INTERVAL));

    assert!(flights.sync_page(&mut target, [0., 0.], 1.));
    step(&mut target, &[], &[], 1.);
    {
        let snap = target.snapshot().unwrap();
        for poster in flights.posters() {
            let inst = snap.layout.mounted_instance(poster.element).unwrap();
            let elem = snap.layout.element(inst as usize).unwrap();
            let cover = snap.layout.flight_cover(elem).unwrap();
            assert_eq!(cover.picture, 42);
            assert_eq!(cover.opacity, 1.);
            assert_eq!(cover.crop, poster.crop);
        }
    }

    flights.check_stand_ins(1.05, |_, _| true, |_, _, _| false);
    assert_eq!(flights.posters().len(), 2);
    assert!(flights.posters().iter().all(|p| p.faded_at.is_none()));
    assert_eq!(flights.next_deadline(), Some(1.05 + STAND_IN_POLL_INTERVAL));

    flights.check_stand_ins(1.10, |_, _| true, |_, _, name| name == "photo_1");
    assert_eq!(flights.posters()[0].faded_at, Some(1.10));
    assert_eq!(flights.posters()[1].faded_at, None);
    let mid_opacity = flights.posters()[0].opacity(1.15);
    assert!(mid_opacity > 0. && mid_opacity < 1.);

    flights.step(1.10 + STAND_IN_FADE_DURATION);
    assert_eq!(flights.posters().len(), 1);
    assert_eq!(flights.posters()[0].image_name, "photo_2");

    flights.step(1.67);
    assert!(!flights.is_landing("media"));
    assert_eq!(flights.posters().len(), 1);

    let stand_in_end = 1. + 0.67 + 1.;
    flights.step(stand_in_end);
    assert_eq!(flights.posters()[0].faded_at, Some(stand_in_end));
    assert_eq!(
        flights.next_deadline(),
        Some(stand_in_end + STAND_IN_FADE_DURATION)
    );

    flights.step(stand_in_end + STAND_IN_FADE_DURATION);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);
    assert!(flights.sync_page(&mut target, [0., 0.], stand_in_end + STAND_IN_FADE_DURATION));
    step(&mut target, &[], &[], stand_in_end + STAND_IN_FADE_DURATION);
    let snap = target.snapshot().unwrap();
    for at in 0..snap.session.instances().len() {
        if let Some(elem) = snap.layout.element(at) {
            assert!(snap.layout.flight_cover(elem).is_none());
        }
    }
}

#[test]
fn stand_in_and_concealment_visibility_suppresses_and_restores_on_land_cancel_and_expiry() {
    let composer_bytes = fixture("composer");
    let target_bytes = fixture("single_target");
    let mut source = open(&composer_bytes, 300., 80., 1., false);
    let mut target = open(&target_bytes, 300., 300., 1., false);
    let mut flights = Flights::new();

    let source_id = source.flight_source("send").unwrap().unwrap().identity;
    assert_eq!(count_fills(&source), 1);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                conceals: true,
                timeout: 0.5,
                ..LaunchOptions::default()
            },
            1.,
            &[&target],
        )
        .unwrap();
    assert!(flights.holds_concealed(source.id(), source_id));
    assert!(flights.sync_page(&mut source, [0., 0.], 1.));
    step(&mut source, &[], &[], 1.);
    assert_eq!(count_fills(&source), 0);

    step(&mut target, &[Event::Handler("append", &[])], &[], 1.1);
    let caught = flights.catch(&mut target, [0., 0.], None, 1.1).unwrap();
    assert_eq!(caught.len(), 1);
    let landed_id = caught[0].spots[0].identity;
    assert!(flights.holds_concealed(source.id(), source_id));
    assert!(flights.holds_back(target.id(), landed_id));
    assert!(flights.sync_page(&mut target, [0., 0.], 1.1));
    step(&mut target, &[], &[], 1.1);
    assert!(target.snapshot().unwrap().display.drawing().unwrap().airborne > 0);

    flights.step(1.6);
    assert!(!flights.holds_concealed(source.id(), source_id));
    assert!(!flights.holds_back(target.id(), landed_id));
    assert!(flights.sync_page(&mut source, [0., 0.], 1.6));
    assert!(flights.sync_page(&mut target, [0., 0.], 1.6));
    step(&mut source, &[], &[], 1.6);
    step(&mut target, &[], &[], 1.6);
    assert_eq!(count_fills(&source), 1);
    assert_eq!(target.snapshot().unwrap().display.drawing().unwrap().airborne, 0);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                conceals: true,
                timeout: 0.5,
                ..LaunchOptions::default()
            },
            2.,
            &[&target],
        )
        .unwrap();
    assert!(flights.sync_page(&mut source, [0., 0.], 2.));
    step(&mut source, &[], &[], 2.);
    assert_eq!(count_fills(&source), 0);

    flights.cancel("send", false, 2.1);
    assert!(!flights.holds_concealed(source.id(), source_id));
    assert!(flights.sync_page(&mut source, [0., 0.], 2.1));
    step(&mut source, &[], &[], 2.1);
    assert_eq!(count_fills(&source), 1);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                conceals: true,
                timeout: 0.5,
                ..LaunchOptions::default()
            },
            3.,
            &[&target],
        )
        .unwrap();
    assert!(flights.sync_page(&mut source, [0., 0.], 3.));
    step(&mut source, &[], &[], 3.);
    assert_eq!(count_fills(&source), 0);

    flights.step(3.5);
    assert!(!flights.holds_concealed(source.id(), source_id));
    assert!(flights.sync_page(&mut source, [0., 0.], 3.5));
    step(&mut source, &[], &[], 3.5);
    assert_eq!(count_fills(&source), 1);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);
}

#[test]
fn reduces_motion_skip_and_prevents_capture_guards() {
    let composer_bytes = fixture("composer");
    let target_bytes = fixture("single_target");
    let group_bytes = fixture("protected_source_group");
    let album_bytes = fixture("album_target");
    let media_bytes = fixture("media_source");

    let mut source = open(&composer_bytes, 300., 80., 1., false);
    let mut target = open(&target_bytes, 300., 300., 1., false);
    let mut flights = Flights::new();

    assert!(flights.launch_from_page(&source, "send", LaunchOptions::default(), 1., &[&target]).is_some());
    assert!(flights.is_pending("send"));

    let reduced = surface(300., 80., 1.1, true);
    source.step(&[], &[], reduced, &mut Host).unwrap();
    assert!(flights.launch_from_page(&source, "send", LaunchOptions::default(), 1.1, &[&target]).is_none());
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    let normal = surface(300., 80., 1.2, false);
    source.step(&[], &[], normal, &mut Host).unwrap();
    assert!(flights.launch_from_page(&source, "send", LaunchOptions::default(), 1.2, &[&target]).is_some());

    let reduced_target = surface(300., 300., 1.3, true);
    target.step(&[Event::Handler("append", &[])], &[], reduced_target, &mut Host).unwrap();
    assert!(flights.catch(&mut target, [0., 0.], None, 1.3).unwrap().is_empty());
    assert!(read_seen(&target, 1).is_empty());

    let locked_target = surface(300., 300., 1.4, false);
    target
        .step(&[Event::Set(SlotId(2), Input::Bool(true))], &[], locked_target, &mut Host)
        .unwrap();
    assert!(flights.catch(&mut target, [0., 0.], None, 1.4).unwrap().is_empty());
    let delivery = target
        .deliver_flight(&FlightDeliveryRequest {
            name: "send",
            since: 1.4,
            source: Frame { x: 0., y: 0., width: 40., height: 30. },
            snapshot: Frame { x: 0., y: 0., width: 40., height: 30. },
            corner_radius: 0.,
            ghost: Some("loom.flight:1"),
            anchors: &[],
            visible: Frame { x: 0., y: 0., width: 300., height: 300. },
            known: &HashSet::new(),
            deadline: Some(2.),
            reduces_motion: false,
            limit: MOST_ROUTES,
        })
        .unwrap();
    assert_eq!(delivery, FlightDelivery::Excluded);
    assert!(read_seen(&target, 1).is_empty());

    let mut group = open(&group_bytes, 200., 200., 1., false);
    for name in ["picture", "group", "public"] {
        assert!(group.flight_source(name).unwrap().is_some(), "{name} unlocked");
    }
    step(&mut group, &[Event::Set(SlotId(0), Input::Bool(true))], &[], 1.1);
    assert!(group.flight_source("picture").unwrap().is_none());
    assert!(group.flight_source("group").unwrap().is_none());
    assert!(group.flight_source("public").unwrap().is_some());
    assert!(flights.launch_from_page(&group, "picture", LaunchOptions::default(), 1.1, &[]).is_none());
    assert!(flights.launch_from_page(&group, "group", LaunchOptions::default(), 1.1, &[]).is_none());

    step(&mut source, &[Event::Set(SlotId(0), Input::Bool(true))], &[], 1.5);
    assert!(flights.launch_from_page(&source, "send", LaunchOptions::default(), 1.5, &[]).is_none());

    let media_source = open(&media_bytes, 320., 150., 1., false);
    let mut album = open(&album_bytes, 300., 240., 1., false);
    step(
        &mut album,
        &[Event::Set(SlotId(2), Input::Bool(true)), Event::Handler("arrive", &[])],
        &[],
        1.,
    );
    flights.end();
    flights
        .launch_from_page(
            &media_source,
            "media",
            LaunchOptions {
                picture: Some(55),
                ..LaunchOptions::default()
            },
            1.,
            &[],
        )
        .unwrap();
    let caught = flights.catch(&mut album, [0., 0.], None, 1.).unwrap();
    assert!(caught.is_empty());
    assert!(flights.posters().is_empty());
    assert!(read_seen(&album, 1).is_empty());
    let delivery = album
        .deliver_flight(&FlightDeliveryRequest {
            name: "media",
            since: 1.,
            source: Frame { x: 0., y: 0., width: 40., height: 30. },
            snapshot: Frame { x: 0., y: 0., width: 40., height: 30. },
            corner_radius: 0.,
            ghost: Some("loom.flight:1"),
            anchors: &[],
            visible: Frame { x: 0., y: 0., width: 300., height: 240. },
            known: &HashSet::new(),
            deadline: Some(2.),
            reduces_motion: false,
            limit: MOST_ROUTES,
        })
        .unwrap();
    assert_eq!(delivery, FlightDelivery::Excluded);
}

#[test]
fn timeout_parked_drop_cancellation_and_page_close_leave_zero_lingering_deadlines() {
    let composer_bytes = fixture("composer");
    let target_bytes = fixture("single_target");
    let source = open(&composer_bytes, 300., 80., 1., false);
    let mut target = open(&target_bytes, 300., 300., 1., false);
    let mut flights = Flights::new();

    let drop = FlightDrop::shrink(0.5, 0.3, 0.15);
    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                picture: Some(9),
                parks: true,
                timeout: 0.4,
                drop,
                conceals: true,
                ..LaunchOptions::default()
            },
            1.,
            &[&target],
        )
        .unwrap();
    assert_eq!(flights.next_deadline(), Some(1.4));
    let visuals = flights.parked_visuals(1.1);
    assert_eq!(visuals.len(), 1);
    assert_eq!((visuals[0].opacity, visuals[0].scale), (1., 1.));

    flights.step(1.4);
    assert!(!flights.is_pending("send"));
    assert!(!flights.is_idle());
    assert_eq!(flights.next_deadline(), Some(1.4 + drop.span()));
    let mid = flights.parked_visuals(1.55);
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].opacity, 0.);
    assert!(mid[0].scale < 1.);

    flights.step(1.4 + drop.span());
    assert!(flights.parked_visuals(1.7).is_empty());
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                picture: Some(9),
                parks: true,
                timeout: 1.,
                drop: FlightDrop::fade(),
                ..LaunchOptions::default()
            },
            2.,
            &[&target],
        )
        .unwrap();
    flights.cancel("send", true, 2.2);
    assert!(!flights.is_pending("send"));
    assert_eq!(flights.next_deadline(), Some(2.35));
    flights.step(2.35);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                picture: Some(9),
                parks: true,
                timeout: 1.,
                ..LaunchOptions::default()
            },
            3.,
            &[&target],
        )
        .unwrap();
    flights.cancel("send", false, 3.1);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                conceals: true,
                ..LaunchOptions::default()
            },
            4.,
            &[&target],
        )
        .unwrap();
    step(&mut target, &[Event::Handler("append", &[])], &[], 4.);
    assert_eq!(flights.catch(&mut target, [0., 0.], None, 4.).unwrap().len(), 1);
    assert!(flights.is_landing("send"));
    flights.end_page(target.id());
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);

    step(&mut target, &[Event::Handler("clear", &[])], &[], 5.);
    flights
        .launch_from_page(&source, "send", LaunchOptions::default(), 5., &[&target])
        .unwrap();
    step(&mut target, &[Event::Handler("append", &[])], &[], 5.);
    assert_eq!(flights.catch(&mut target, [0., 0.], None, 5.).unwrap().len(), 1);
    assert!(flights.is_landing("send"));
    step(&mut target, &[Event::Handler("clear", &[])], &[], 5.1);
    assert!(flights.catch(&mut target, [0., 0.], None, 5.1).unwrap().is_empty());
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);
}

#[test]
fn anchored_bottom_scroll_waits_while_scrolled_away_and_lands_at_bottom() {
    let composer_bytes = fixture("composer");
    let scroll_bytes = fixture("scroll_target");
    let source = open(&composer_bytes, 300., 80., 1., false);
    let mut target = open(&scroll_bytes, 300., 300., 1., false);
    let scroll_instance = target
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .position(|i| i.kind == Kind::Scroll as u8)
        .unwrap() as u32;

    let mut flights = Flights::new();
    flights
        .launch_from_page(
            &source,
            "send",
            LaunchOptions {
                source_offset: [0., 238.],
                ..LaunchOptions::default()
            },
            1.,
            &[&target],
        )
        .unwrap();

    step(&mut target, &[Event::Handler("send", &[])], &[], 1.);
    step(
        &mut target,
        &[],
        &[Scroll {
            instance: scroll_instance,
            distance: -36.,
        }],
        1.05,
    );
    assert!(flights.catch(&mut target, [0., 0.], None, 1.05).unwrap().is_empty());
    assert_eq!(
        target.snapshot().unwrap().session.values().double(target.snapshot().unwrap().session.state()[1]),
        Some(-1.)
    );

    step(
        &mut target,
        &[],
        &[Scroll {
            instance: scroll_instance,
            distance: 36.,
        }],
        1.1,
    );
    let caught = flights.catch(&mut target, [0., 0.], None, 1.1).unwrap();
    assert_eq!(caught.len(), 1);
    assert_eq!(
        target.snapshot().unwrap().session.values().double(target.snapshot().unwrap().session.state()[1]),
        Some(44.)
    );

    flights.step(1.6);
    assert!(flights.is_idle());
    assert_eq!(flights.next_deadline(), None);
}
