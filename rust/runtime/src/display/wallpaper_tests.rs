use super::*;

#[path = "../../tests/fixtures/motion_reference.rs"]
mod reference;

const COLORS: [[f32; 3]; 4] = [[0.5, 0.6, 0.5], [1.0, 0.96, 0.77], [0.2, 0.43, 0.33], [0.98, 0.89, 0.49]];

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

#[test]
fn phases_wrap_around_the_eight_places() {
    assert_eq!(places(0), [[0.80, 0.10], [0.35, 0.25], [0.20, 0.90], [0.65, 0.75]]);
    assert_eq!(places(7), [[0.75, 0.40], [0.60, 0.20], [0.25, 0.60], [0.40, 0.80]]);
    assert_eq!(places(-1), places(7));
    assert_eq!(places(8), places(0));
}

#[test]
fn a_picture_fits_sixteen_pixels() {
    assert_eq!(picture_size([200.0, 100.0]), [16.0, 8.0]);
    assert_eq!(picture_size([240.0, 120.0]), [16.0, 8.0]);
    assert_eq!(picture_size([100.0, 300.0]), [6.0, 16.0]);
    assert_eq!(picture_size([10.7, 16.0]), [10.0, 16.0]);
    assert_eq!(picture_size([0.0, 0.0]), [0.0, 0.0]);
}

#[test]
fn turning_rises_to_the_end_and_short_turns_have_no_steps() {
    assert_eq!((steps(0.0), steps(0.05), steps(f64::NAN)), (0, 0, 0));
    let count = steps(0.5);
    let all: Vec<_> = (0..count).map(|at| step(at, count)).collect();
    assert_eq!((count, all[0], all[count - 1]), (15, 0.0, 1.0));
    assert!(all.is_sorted());
}

#[test]
fn a_line_starts_at_the_bottom_and_corrects_its_angle_for_the_shape() {
    let slant = 0.5f64.sqrt() / 2.0;
    for (size, rotation, from, to) in [
        ([300.0, 400.0], 0.0, [0.5, 1.0], [0.5, 0.0]),
        ([300.0, 400.0], 180.0, [0.5, 0.0], [0.5, 1.0]),
        ([100.0, 100.0], 45.0, [0.5 - slant, 0.5 + slant], [0.5 + slant, 0.5 - slant]),
        ([200.0, 100.0], 90.0, [0.25, 0.5], [0.75, 0.5]),
    ] {
        let (a, b) = ends(size, rotation);
        for (value, wanted) in a.into_iter().chain(b).zip(from.into_iter().chain(to)) {
            assert!((value - wanted).abs() < 1e-9);
        }
    }
}

#[test]
fn tiles_cover_the_width_or_fill_the_frame() {
    let row = [0.0, 400.0, 800.0].map(|x| frame(x, 0.0, 400.0, 600.0));
    assert_eq!(tiles([1000.0, 600.0], [200.0, 300.0], true), row);
    assert_eq!(tiles([1000.0, 100.0], [200.0, 300.0], false), [frame(0.0, -500.0, 1000.0, 1500.0)]);
    assert_eq!(tiles([10_000.0, 600.0], [1.0, 600.0], true).len(), MOST_TILES);
    assert_eq!(tiles([100.0, 100.0], [0.0, 0.0], true), []);
}

#[test]
fn tiles_stand_on_the_edge_they_start_from() {
    let mut pattern =
        Pattern { name: None, size: Some([100.0, 200.0]), tiled: true, blends: false, opacity: 1.0, from_bottom: false };
    let whole = frame(10.0, 20.0, 600.0, 300.0);
    let row = |y| [10.0, 260.0, 510.0].map(|x| frame(x, y, 250.0, 500.0));
    assert_eq!(pattern.tiles([1.0, 1.0], whole), row(20.0));
    pattern.from_bottom = true;
    assert_eq!(pattern.tiles([1.0, 1.0], whole), row(-180.0));
}

#[test]
fn pictures_are_the_same_as_in_swift() {
    let mut turns = Turns::default();
    for line in reference::read(include_bytes!("../../tests/fixtures/wallpaper.zlib")).lines() {
        let words: Vec<_> = line.split(' ').collect();
        let number = |at: usize| words[at].parse::<f64>().unwrap();
        let colors = &COLORS[..number(0) as usize];
        let found = turns.picture(colors, number(1) as i64, 0.5, [number(3), number(4)], Some(number(2)));
        let (picture, moves) = found.unwrap();
        assert_eq!([f64::from(picture.width), f64::from(picture.height)], [number(5), number(6)]);
        assert_eq!(moves.to_string(), words[7], "{line}");
        let bytes: String = picture.bgra.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(bytes, words[8], "phase {} at {}", words[1], words[2]);
    }
}

#[test]
fn calm_and_endless_turns_stand_still() {
    let mut turns = Turns::default();
    let size = [240.0, 120.0];
    assert!(!turns.picture(&COLORS, 0, 0.5, size, Some(0.0)).unwrap().1);
    assert!(turns.picture(&COLORS, 1, 0.5, size, Some(1.0)).unwrap().1);
    assert!(!turns.picture(&COLORS, 2, 0.5, size, None).unwrap().1);
    assert!(!turns.picture(&COLORS, 3, f64::INFINITY, size, Some(2.0)).unwrap().1);
}

#[test]
fn separate_instances_share_cached_mesh_pictures() {
    let mut first = Turns::default();
    let mut second = Turns::default();
    let size = [320.0, 240.0];
    let (a, _) = first.picture(&COLORS, 2, 0.5, size, Some(0.0)).unwrap();
    let (b, _) = second.picture(&COLORS, 2, 0.5, size, Some(0.0)).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(a.as_ref(), &picture(picture_size(size), &COLORS, places(2)));
}

#[test]
fn morph_steps_reject_nonfinite_input_and_cap_huge_durations() {
    for duration in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -10.] {
        assert_eq!(steps(duration), 0);
    }
    let count = steps(1e20);
    assert_eq!(count, 3600);
    assert_eq!(step(0, count), 0.);
    assert_eq!(step(count - 1, count), 1.);
    for x in [0., 1.] {
        assert_eq!(snapping_bezier(0.23, 1., 0.32, 1., x), x);
    }
}

#[test]
fn morphing_interpolates_each_point() {
    let start = [[0., 1.]; 4];
    let end = [[1., 0.]; 4];
    assert_eq!(blended(start, end, 0.), start);
    assert_eq!(blended(start, end, 0.25), [[0.25, 0.75]; 4]);
    assert_eq!(blended(start, end, 1.), end);
}

#[test]
fn animation_requires_a_clock_and_a_finite_duration_above_the_threshold() {
    assert!(Pixels::animates(0.5));
    for duration in [0.001, f64::INFINITY, f64::NAN] {
        assert!(!Pixels::animates(duration));
    }
    let mut picture = Pixels::animator();
    let size = [320., 480.];
    assert!(!picture(&COLORS, 0, 0.5, size, Some(0.)).unwrap().1);
    assert!(picture(&COLORS, 1, 0.5, size, Some(1.)).unwrap().1);
    assert!(!picture(&COLORS, 2, 0.5, size, None).unwrap().1);
}
