use loom_vectors::path::Path;

fn read(data: &str) -> Option<(String, Vec<[f64; 2]>)> {
    let path = Path::parse(data.as_bytes())?;
    Some((path.verbs.iter().map(|verb| ["M", "L", "Q", "C", "Z"][usize::from(*verb)]).collect(), path.points))
}

#[test]
fn relative_and_short_commands_become_absolute_points() {
    let (verbs, points) = read("m1 1 h4 v4 c0 1 1 1 1 0 s2 2 3 3 q1 1 2 0 t2 0 z l1 0").unwrap();
    assert_eq!(verbs, "MLLCCQQZML");
    let expected = [1, 1, 5, 1, 5, 5, 5, 6, 6, 6, 6, 5, 6, 4, 8, 7, 9, 8, 10, 9, 11, 8, 12, 7, 13, 8, 1, 1, 2, 1];
    assert_eq!(points.as_flattened(), expected.map(f64::from));
}

#[test]
fn a_closed_path_opens_again_at_its_start_without_the_last_curve() {
    assert_eq!(read("ZM1 2"), None);
    let (verbs, points) = read("M1\u{c}2q3 4 5 6zt2 3 4 5").unwrap();
    assert_eq!(verbs, "MQZMQQ");
    assert_eq!(points[3..], [[1.0, 2.0], [1.0, 2.0], [3.0, 5.0], [5.0, 8.0], [7.0, 10.0]]);
}

#[test]
fn arcs_end_exactly_on_their_point() {
    let (verbs, points) = read("M0 0 A10 10 0 0 1 20 0").unwrap();
    assert_eq!(verbs, "MCC");
    assert_eq!(points[6], [20.0, 0.0]);
    assert!((points[3][0] - 10.0).abs() < 1e-9 && (points[3][1] + 10.0).abs() < 1e-9);
    assert_eq!(read("M0 0 A0 5 0 0 1 9 9").unwrap().0, "ML");
}

#[test]
fn an_arc_with_a_radius_too_small_to_square_is_a_line() {
    for radii in ["1e-154 1e-154", "1e-200 1e-200", "1e-200 5", "5 1e-200"] {
        let (verbs, points) = read(&format!("M0 0 A{radii} 0 0 1 10 10")).unwrap();
        assert_eq!(verbs, "ML", "{radii}");
        assert_eq!(points, [[0., 0.], [10., 10.]], "{radii}");
    }
    assert_eq!(read("M0 0 A10 10 0 0 1 10 10").unwrap().0, "MC");
}

#[test]
fn arc_continuations_and_degenerate_inputs() {
    use loom_vectors::path::{ArcSegment, arc};
    let segments = |start, radii, rotation, large, sweep, end| {
        let mut result = Vec::new();
        arc(start, radii, rotation, large, sweep, end, |segment| result.push(segment));
        result
    };
    assert!(segments([5.; 2], [10.; 2], 0., false, true, [5.; 2]).is_empty());
    for (radii, rotation) in [([0., 5.], 0.), ([10.; 2], f64::NAN), ([10.; 2], f64::INFINITY)] {
        assert_eq!(segments([0.; 2], radii, rotation, false, true, [8., 9.]), [ArcSegment::Line([8., 9.])]);
    }
    for (radii, rotation, large, sweep, end, count) in [
        ([10.; 2], 0., false, true, [20., 0.], 2),
        ([10.; 2], 0., true, true, [10.; 2], 3),
        ([10.; 2], 30., true, true, [0.1, 0.], 4),
        ([2., 1.], 45., false, false, [20., 10.], 2),
    ] {
        let parts = segments([0.; 2], radii, rotation, large, sweep, end);
        assert_eq!(parts.len(), count);
        for (index, part) in parts.iter().enumerate() {
            let ArcSegment::Cubic { to, continues, .. } = part else { panic!() };
            assert_eq!(*continues, index + 1 < count);
            if !continues {
                assert_eq!(*to, end);
            }
        }
    }
}

#[test]
fn only_path_letters_are_commands() {
    for letter in '\0'..='\x7f' {
        let arguments = match letter {
            'M' | 'm' | 'L' | 'l' | 'T' | 't' => " 1 1",
            'H' | 'h' | 'V' | 'v' => " 1",
            'S' | 's' | 'Q' | 'q' => " 1 1 1 1",
            'C' | 'c' => " 1 1 1 1 1 1",
            'A' | 'a' => " 1 1 0 0 0 9 9",
            'Z' | 'z' => "",
            '0'..='9' | ' ' | ',' | '\n' | '\t' | '\r' | '\x0c' => continue,
            _ => {
                assert_eq!(read(&format!("M0 0 {letter}")), None, "{letter:?}");
                continue;
            }
        };
        assert!(read(&format!("M0 0 {letter}{arguments}")).is_some(), "{letter:?}");
    }
}

#[test]
fn broken_and_long_data_is_refused() {
    for data in
        ["", "L10 10", "M0 0 Z 5", "M0 0 A10 10 0 2 1 20 0", "M0 0 L", "5 5", "M0 0 X3", "M1000000001 1", "M1e400 1"]
    {
        assert_eq!(read(data), None, "{data}");
    }
    assert!(Path::parse(format!("M0 0{}", "l1 1".repeat(16_383)).as_bytes()).is_some());
    assert!(Path::parse(format!("M0 0{}", " L1 1".repeat(14_000)).as_bytes()).is_none());
    assert!(Path::parse(format!("M0 0{}", " ".repeat(65_532)).as_bytes()).is_some());
    assert!(Path::parse(format!("M0 0{}", " ".repeat(65_533)).as_bytes()).is_none());
    assert!(Path::parse(format!("M1.{} 1", "0".repeat(16_382)).as_bytes()).is_some());
    assert!(Path::parse(format!("M1.{} 1", "0".repeat(16_383)).as_bytes()).is_none());
}

#[test]
fn numbers_are_the_same_as_their_text() {
    assert_eq!(read("M1\u{c}2"), read("M1 2"));
    for text in [
        "-0",
        "00012.50",
        "5.",
        "-.25",
        "53.3888407",
        "999999999.999999",
        "123456789.1234567",
        "900719.9254740993",
        "1.8446744073709551617",
    ] {
        let number: f64 = text.parse().unwrap();
        assert_eq!(read(&format!("M{text} 1")).unwrap().1[0][0].to_bits(), number.to_bits(), "{text}");
    }
}

#[test]
fn numbers_without_spaces_are_read_at_every_place() {
    let expected = [[-0.5, 5.0], [-7.25, 1.0], [3.0, 12_345_678.5], [-0.0, 0.25], [2.0, 9.0], [1.5, 0.5]];
    for place in 0..200 {
        let data = format!("{}M-.5.5e1-7.25 1e0,3 12345678.5-0 .25+2 9A0 5 0 011.5.5", " ".repeat(place));
        assert_eq!(read(&data).unwrap(), ("MLLLLL".into(), expected.to_vec()), "{place}");
    }
}

#[test]
fn svg_smooth_curves_and_relative_commands_match_their_expanded_paths() {
    for (short, expanded) in [
        ("M0 0 C10 0 20 10 20 20 S30 40 40 40", "M0 0 C10 0 20 10 20 20 C20 30 30 40 40 40"),
        ("M0 0 C10 0 20 10 20 20 s10 20 20 20", "M0 0 C10 0 20 10 20 20 C20 30 30 40 40 40"),
        ("M0 0 L5 5 S10 10 20 20", "M0 0 L5 5 C5 5 10 10 20 20"),
        ("M0 0 Q10 10 20 0 T40 0 t20 0", "M0 0 Q10 10 20 0 Q30 -10 40 0 Q50 10 60 0"),
        ("M0 0 L10 0 T20 0", "M0 0 L10 0 Q10 0 20 0"),
        ("M10 10 L20 10 L20 20 Z l5 0", "M10 10 L20 10 L20 20 Z M10 10 L15 10"),
        ("M10 10 L20 10 L20 20 z m5 0 l1 1", "M10 10 L20 10 L20 20 Z M15 10 L16 11"),
        ("M.5.5L1e1-2", "M0.5 0.5 L10 -2"),
        ("m1 1 2 2 3 3", "M1 1 L3 3 L6 6"),
        ("M0 0a10 10 0 0120 0", "M0 0 a10 10 0 0 1 20 0"),
        ("M0 0 A0 10 0 0 1 20 0", "M0 0 L20 0"),
    ] {
        assert_eq!(read(short).unwrap(), read(expanded).unwrap(), "{short} vs {expanded}");
    }
}

#[test]
fn svg_arc_bounds_follow_the_sweep_radii_and_rotation() {
    use loom_vectors::extent::path_bounds;
    let bounds = |data: &str| {
        let path = Path::parse(data.as_bytes()).unwrap();
        let frame = path_bounds(&path.verbs, path.points.iter().copied(), true).unwrap().unwrap();
        (frame, *path.points.last().unwrap())
    };
    let near = |actual: f64, expected: f64, accuracy: f64, what: &str| {
        assert!((actual - expected).abs() <= accuracy, "{what}: {actual} vs {expected}");
    };
    let (half, end) = bounds("M0 0 A10 10 0 0 1 20 0");
    near(half.min_x(), 0., 0.01, "half arc min x");
    near(half.max_x(), 20., 0.01, "half arc max x");
    near(half.min_y(), -10., 0.05, "half arc min y");
    near(half.max_y(), 0., 0.01, "half arc max y");
    near(end[0], 20., 1e-9, "half arc endpoint x");
    let (other, _) = bounds("M0 0 A10 10 0 0 0 20 0");
    near(other.max_y(), 10., 0.05, "opposite sweep");
    let (scaled, _) = bounds("M0 0 A1 1 0 0 1 20 0");
    near(scaled.min_y(), -10., 0.05, "scaled radii");
    let (large, _) = bounds("M0 0 A20 20 0 1 1 20 0");
    assert!(large.height > 30., "large arc height: {}", large.height);
    let (rotated, _) = bounds("M0 0 A20 10 90 0 1 0 40");
    near(rotated.width, 10., 0.05, "rotated arc width");
    near(rotated.height, 40., 0.05, "rotated arc height");
}

#[test]
fn arcs_preserve_geometry_when_fourth_power_of_radii_overflows_or_underflows() {
    use loom_vectors::path::{ArcSegment, arc};
    let segments = |start, radii, rotation, large, sweep, end| {
        let mut result = Vec::new();
        arc(start, radii, rotation, large, sweep, end, |segment| result.push(segment));
        result
    };
    let apex_ratio = (3.0_f64.sqrt() - 2.0) / 2.0;
    for r in [1e80_f64, -1e80, 1e120, 1e-80, 1e-85, 1e-100, 1e-154] {
        let abs_r = r.abs();
        let small = segments([0.0, 0.0], [r, r], 0.0, false, true, [abs_r, 0.0]);
        assert_eq!(small.len(), 1, "small arc for {r:e}: {small:?}");
        let ArcSegment::Cubic { first, second, to, continues } = small[0] else {
            panic!("expected cubic for {r:e}");
        };
        assert!(!continues);
        assert_eq!(to, [abs_r, 0.0]);
        let mid_y = 0.375 * (first[1] + second[1]);
        assert!(
            ((mid_y / abs_r) - apex_ratio).abs() < 1e-3,
            "small arc apex ratio for {r:e}: {} vs {apex_ratio}",
            mid_y / abs_r
        );
        let large = segments([0.0, 0.0], [r, r], 0.0, true, false, [abs_r, 0.0]);
        assert_eq!(large.len(), 4, "large arc for {r:e}: {}", large.len());
    }
    let flat = segments([0.0, 0.0], [1e120, 1e120], 0.0, false, true, [2.0, 0.0]);
    assert_eq!(flat.len(), 1);
    assert!(matches!(flat[0], ArcSegment::Cubic { to: [2.0, 0.0], continues: false, .. }));
    assert_eq!(segments([0.0, 0.0], [f64::INFINITY, 10.0], 0.0, false, true, [10.0, 0.0]), [ArcSegment::Line([10.0, 0.0])]);
}

#[test]
fn path_bounds_preserve_curve_extrema_across_finite_f64_scales() {
    use loom_vectors::extent::{Error, path_bounds};
    let cubic_peak = 4.0 / 9.0;
    for scale in [1e154_f64, 1e200, 1e308, f64::MAX, 1e-160, 1e-200, 1e-308, f64::from_bits(100)] {
        let points = [[0.0, 0.0], [scale, 0.0], [0.0, 0.0], [0.0, 0.0]];
        let frame = path_bounds(&[0, 3], points.into_iter(), true).unwrap().unwrap();
        let expected = cubic_peak * scale;
        let rel = ((frame.max_x() - expected) / expected).abs();
        let tol = if scale < 1e-308 { 0.05 } else { 1e-12 };
        assert!(rel <= tol, "cubic max for {scale:e}: {} vs {expected:e} (rel {rel:e})", frame.max_x());
        assert_eq!(frame.min_x(), 0.0);
        let neg_points = [[0.0, 0.0], [0.0, -scale], [0.0, 0.0], [0.0, 0.0]];
        let neg_frame = path_bounds(&[0, 3], neg_points.into_iter(), true).unwrap().unwrap();
        let neg_rel = ((neg_frame.min_y() + expected) / expected).abs();
        assert!(neg_rel <= tol, "cubic min for -{scale:e}: {} vs -{expected:e}", neg_frame.min_y());
    }
    let s_peak = 3.0_f64.sqrt() / 6.0 * f64::MAX;
    let s_points = [[0.0, 0.0], [f64::MAX, 0.0], [-f64::MAX, 0.0], [0.0, 0.0]];
    let s_frame = path_bounds(&[0, 3], s_points.into_iter(), true).unwrap().unwrap();
    assert!(((s_frame.max_x() - s_peak) / s_peak).abs() <= 1e-12, "s max: {}", s_frame.max_x());
    assert!(((s_frame.min_x() + s_peak) / s_peak).abs() <= 1e-12, "s min: {}", s_frame.min_x());
    let base = 1e-140_f64;
    let bump = base * (1.0 + 1e-14);
    let cancel_points = [[base, 0.0], [bump, 0.0], [base, 0.0], [base, 0.0]];
    let cancel_frame = path_bounds(&[0, 3], cancel_points.into_iter(), true).unwrap().unwrap();
    let expected_delta = cubic_peak * (bump - base);
    let actual_delta = cancel_frame.max_x() - base;
    assert!(
        ((actual_delta - expected_delta) / expected_delta).abs() <= 1e-2,
        "cancel cubic delta: {actual_delta:e} vs {expected_delta:e}"
    );
    for scale in [1e308_f64, f64::MAX, -1e308, 1e-308, f64::from_bits(100)] {
        let points = [[0.0, 0.0], [scale, 0.0], [0.0, 0.0]];
        let frame = path_bounds(&[0, 2], points.into_iter(), true).unwrap().unwrap();
        let expected = 0.5 * scale;
        let bound = if scale >= 0.0 { frame.max_x() } else { frame.min_x() };
        let rel = ((bound - expected) / expected).abs();
        let tol = if scale.abs() < 1e-308 { 0.05 } else { 1e-12 };
        assert!(rel <= tol, "quad extremum for {scale:e}: {bound:e} vs {expected:e}");
    }
    assert_eq!(path_bounds(&[0, 2], [[0.0, 0.0], [f64::NAN, 0.0], [1.0, 0.0]].into_iter(), true), Err(Error::Geometry));
    assert_eq!(path_bounds(&[0, 3], [[0.0, 0.0], [f64::INFINITY, 0.0], [0.0, 0.0], [1.0, 0.0]].into_iter(), true), Err(Error::Geometry));
    assert_eq!(path_bounds(&[0, 3], [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]].into_iter(), true).unwrap().unwrap().width, 0.0);
}
