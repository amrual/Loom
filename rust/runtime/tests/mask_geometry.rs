#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_runtime::display::{MaskKind, MaskOperand};
use loom_runtime::model::Frame;

fn geometry(mode: Option<&str>, scale: Option<f64>, width: usize, height: usize) -> Option<Frame> {
    MaskOperand::Image {
        name: "image".into(),
        slice: mode.map(Into::into),
        asset_scale: scale,
        flip_owner: false,
        fallback: None,
    }
    .slice_center(width, height)
}

#[test]
fn testTheCapsKeepTheirSizeAndOnePointBetweenThemStretches() {
    let slice = |mode| geometry(Some(mode), Some(2.), 40, 20).unwrap();
    let r = slice("slice 2 4 3 5");
    for (actual, expected) in [
        (r.x * 20., 4.49),
        (r.width * 20., 10.02),
        (r.y * 10., 2.49),
        (r.height * 10., 4.02),
    ] {
        assert!((actual - expected).abs() < 1e-9);
    }
    assert_eq!(r, slice("slice\t2, 4,3\n5"));
    assert_eq!(slice("slice 0 4 0 5").height, 1.);
    assert_eq!(
        slice("slice 0 0 0 0"),
        Frame {
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.
        }
    );
}

#[test]
fn testTheCapsMustLeaveOnePointOfThePicture() {
    for (mode, scale, w, h, valid) in [
        ("slice 0 10 0 9", 2., 40, 20, true),
        ("slice 0 10 0 9.5", 2., 40, 20, false),
        ("slice 4 0 5 0", 2., 40, 20, true),
        ("slice 5 0 5 0", 2., 40, 20, false),
        ("slice 2 4 3 5", 4., 40, 20, false),
        ("slice 2 4 3 5", 2., 0, 20, false),
        ("slice 2 4 3 5", 2., 40, 0, false),
    ] {
        assert_eq!(geometry(Some(mode), Some(scale), w, h).is_some(), valid);
    }
}

#[test]
fn testAMaskWithoutFourWholeCapsIsNotSliced() {
    assert!(geometry(None, Some(2.), 40, 20).is_none());
    for mode in [
        "",
        "slice",
        "slice 2",
        "slice 2 4",
        "slice 2 4 3",
        "slice 2 4 3 5 6",
        "slice 2 4 3 x",
        "slice 2 4 -3 5",
        "slice 2 4 3 nan",
        "slice 2 4 3 inf",
        "nine 2 4 3 5",
        "slice2 4 3 5",
    ] {
        assert!(geometry(Some(mode), Some(2.), 40, 20).is_none(), "{mode}");
    }
}

#[test]
fn testTheScaleOfThePictureMustBeAPositiveNumber() {
    use loom_runtime::{
        binary::DecodeProfile,
        document::decode,
        model::{SlotId, Trust},
        session::{Event, Input, Session},
    };
    let bytes: Vec<_> = include_str!("fixtures/looks.txt")
        .trim()
        .as_bytes()
        .chunks_exact(2)
        .map(|s| u8::from_str_radix(std::str::from_utf8(s).unwrap(), 16).unwrap())
        .collect();
    let mut session =
        Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    for scale in [
        None,
        Some(Input::Null),
        Some(Input::Text("2")),
        Some(Input::Bool(true)),
        Some(Input::Int(0)),
        Some(Input::Int(-2)),
        Some(Input::Double(f64::NAN)),
        Some(Input::Double(f64::INFINITY)),
        Some(Input::Double(0.5)),
    ] {
        let valid = matches!(scale, Some(Input::Double(0.5)));
        let mut fields = vec![
            ("image", Input::Text("img")),
            ("slice", Input::Text("slice 2 4 3 5")),
        ];
        if let Some(scale) = scale {
            fields.push(("assetScale", scale));
        }
        session
            .step(&[Event::Set(SlotId(3), Input::Record(&fields))])
            .unwrap();
        let mask = MaskOperand::resolve(session.values(), session.state()[3])
            .unwrap()
            .unwrap();
        assert_eq!(mask.slice_center(40, 20).is_some(), valid);
        if valid {
            assert!(matches!(
                mask,
                MaskOperand::Image {
                    asset_scale: Some(0.5),
                    ..
                }
            ));
        }
    }
}

#[test]
fn testACircleIsCenteredAndACapsuleFillsTheView() {
    for (kind, w, h, x, y, width, height, radius) in [
        (MaskKind::Circle, 40., 20., 10., 0., 20., 20., 10.),
        (MaskKind::Circle, 10., 25., 0., 7.5, 10., 10., 5.),
        (MaskKind::Capsule, 40., 20., 0., 0., 40., 20., 10.),
        (MaskKind::Circle, 0., 0., 0., 0., 0., 0., 0.),
    ] {
        let shell = kind
            .shell(Frame {
                x: 0.,
                y: 0.,
                width: w,
                height: h,
            })
            .unwrap();
        assert_eq!(
            shell.frame,
            Frame {
                x,
                y,
                width,
                height
            }
        );
        assert_eq!(shell.radii, [radius; 4]);
    }
}

fn moving(input: loom_runtime::session::Input<'_>) -> Option<MaskOperand> {
    use loom_runtime::{
        binary::DecodeProfile,
        document::decode,
        model::{SlotId, Trust},
        session::{Event, Session},
    };
    let bytes: Vec<_> = include_str!("fixtures/looks.txt")
        .trim()
        .as_bytes()
        .chunks_exact(2)
        .map(|s| u8::from_str_radix(std::str::from_utf8(s).unwrap(), 16).unwrap())
        .collect();
    let mut session =
        Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    session.step(&[Event::Set(SlotId(3), input)]).unwrap();
    MaskOperand::resolve(session.values(), session.state()[3]).unwrap()
}

#[test]
fn testPendingAndThinkingReadTheirOptions() {
    use loom_runtime::session::Input::*;
    for (name, width, half, alpha) in [
        ("pending", 200., 40., 0.3),
        ("thinking", 200., 100., 0.6),
        ("thinking", 20., 40., 0.6),
    ] {
        let mask = moving(Text(name)).unwrap();
        assert!(
            matches!(mask,MaskOperand::Sweep{thinking,period:1.,..} if thinking==(name=="thinking"))
        );
        let sample = mask.at(width, 0.).unwrap();
        assert_eq!((sample.reach, sample.middle), (half, alpha));
    }
    let pending = moving(Record(&[
        ("value", Text("pending")),
        ("period", Int(2)),
        ("alpha", Double(1.5)),
        ("band", Int(-4)),
    ]))
    .unwrap();
    assert!(matches!(
        pending,
        MaskOperand::Sweep {
            band: None,
            alpha: 1.5,
            period: 2.,
            ..
        }
    ));
    assert_eq!(pending.at(50., 0.).unwrap().middle, 1.);
    let fast = moving(Record(&[("value", Text("pending")), ("period", Int(0))])).unwrap();
    assert_eq!(fast.at(50., 0.), fast.at(50., 0.05));
    for other in [
        Text("shimmer"),
        Text("circle"),
        Null,
        Record(&[("image", Text("star"))]),
    ] {
        assert!(!matches!(moving(other), Some(MaskOperand::Sweep { .. })));
    }
}

#[test]
fn testAShimmerIsFullInTheMiddleOfItsBand() {
    let sample = |t| MaskOperand::Shimmer.at(100., t).unwrap();
    let close = |a: f64, b: f64| assert!((a - b).abs() <= 1e-6);
    close(sample(0.).center, -30.);
    close(sample(0.).alpha(0.), 0.35);
    close(sample(0.8).center, 50.);
    for (x, alpha) in [
        (50., 1.),
        (65., 0.675),
        (35., 0.675),
        (80., 0.35),
        (20., 0.35),
        (90., 0.35),
    ] {
        close(sample(0.8).alpha(x), alpha);
    }
    close(sample(2.4).center, 50.);
}

#[test]
fn testAShimmerIsAsWideAsTheGradientOnTheMac() {
    for (time, stops) in [
        (0., [-0.6, -0.3, 0.]),
        (1.6_f64.next_down(), [1., 1.3, 1.6]),
    ] {
        let mask = MaskOperand::Shimmer.at(200., time).unwrap();
        for (edge, stop) in [
            mask.center - mask.reach,
            mask.center,
            mask.center + mask.reach,
        ]
        .into_iter()
        .zip(stops)
        {
            assert!((edge - 200. * stop).abs() <= 1e-6);
        }
    }
}

#[test]
fn testAPendingDipCrossesFromEdgeToEdge() {
    use loom_runtime::session::Input::Text;
    let start = moving(Text("pending")).unwrap().at(100., 3.).unwrap();
    assert_eq!(
        [start.center, start.reach, start.middle, start.rest],
        [-40., 40., 0.3, 1.]
    );
    let half = moving(Text("thinking")).unwrap().at(100., 0.5).unwrap();
    assert!((half.center - 50.).abs() <= 1e-6);
    assert!((half.alpha(50.) - 0.6).abs() <= 1e-6);
    assert!((half.alpha(0.) - 1.).abs() <= 1e-6);
    assert!(moving(Text("circle")).unwrap().at(100., 0.).is_none());
}

#[test]
fn a_mask_stays_at_the_place_of_its_bounds() {
    let bounds = Frame { x: 10., y: 5., width: 40., height: 20. };
    let circle = MaskKind::Circle.shell(bounds).unwrap();
    assert_eq!(circle.frame, Frame { x: 20., y: 5., width: 20., height: 20. });
    assert_eq!(circle.radii, [10.; 4]);
    let capsule = MaskKind::Capsule.shell(bounds).unwrap();
    assert_eq!(capsule.frame, bounds);
    assert_eq!(capsule.radii, [10.; 4]);
}
