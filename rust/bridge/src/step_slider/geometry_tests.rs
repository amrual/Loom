use super::*;

const TITLE: LoomVectorPoint = LoomVectorPoint { x: 40., y: 14. };

fn track(
    count: isize,
    titled: bool,
    markers: &[f64],
    width: f64,
    scale: f64,
    leading: f64,
    trailing: f64,
) -> Track {
    let extent = LoomVectorPoint {
        x: width,
        y: if titled { 70. } else { 40. },
    };
    Track::new(
        extent,
        count,
        Edges {
            leading,
            trailing,
            top: 12.,
            bottom: 12.,
        },
        titled,
        markers,
        scale,
    )
}

fn plain(count: isize, scale: f64) -> Track {
    track(count, true, &[], 400., scale, 14., 14.)
}

fn rect(frame: impl Into<ControlRect>) -> [f64; 4] {
    let r = frame.into();
    [r.x, r.y, r.width, r.height]
}

fn thumb(track: Track, position: f64) -> ControlRect {
    track.geometry().thumb(position).into()
}

fn lifted(rest: ControlRect) -> ControlRect {
    Geometry::lifted(rest.into()).into()
}

fn title_starts(track: Track) -> Vec<f64> {
    (0..4)
        .map(|index| track.title(index, TITLE, None, None).title.x)
        .collect()
}

#[test]
fn titles_stay_inside_the_track_and_make_room_for_images() {
    let track = plain(4, 1.);
    assert_eq!(rect(track.geometry().line()), [30., 46., 339., 2.]);
    assert_eq!(
        rect(track.geometry().square(step(1))),
        [138., 42., 10., 10.]
    );
    assert_eq!(rect(track.geometry().dot(step(0))), [28., 45., 4., 4.]);
    assert_eq!(title_starts(track), [14., 123., 236., 346.]);
    let pictured = track.title(1, TITLE, Some(LoomVectorPoint { x: 12., y: 10. }), None);
    assert_eq!(rect(pictured.image), [116., 13., 12., 10.]);
    assert_eq!(rect(pictured.title), [130., 13., 40., 14.]);
    assert_eq!(rect(track.caption(TITLE)), [180., 12., 40., 14.]);
    assert_eq!(track.marker(0, TITLE).x, 14.);
    let last = track.marker(1, TITLE);
    assert_eq!(last.x + last.width, 386.);
    assert_eq!(track.geometry().remainder(1.), 226.);
    assert_eq!(track.geometry().remainder(9.), 0.);
}

#[test]
fn the_thumb_and_the_press_area_follow_the_line() {
    let track = plain(4, 2.);
    assert_eq!(rect(thumb(track, 0.)), [14.5, 37., 32., 20.]);
    assert_eq!(rect(thumb(track, 1.)), [127.5, 37., 32., 20.]);
    assert_eq!(rect(thumb(track, 3.)), [353.5, 37., 32., 20.]);
    assert!(lifted(thumb(track, 0.)).x >= 0.);
    let end = lifted(thumb(track, 3.));
    assert!(end.x + end.width <= 400.);
    assert_eq!(rect(lifted(thumb(track, 1.))), [120.5, 33., 46., 28.]);
    assert_eq!(rect(track.press_area()), [10.5, 31., 379., 32.]);
    let none = plain(0, 2.).press_area();
    assert!(
        !(none.x <= 14.
            && 14. < none.x + none.width
            && none.y <= 47.
            && 47. < none.y + none.height)
    );
    assert_eq!(track.geometry().position(f64::NAN), 0.);
    assert_eq!(track.geometry().position(f64::INFINITY), 3.);
    let unpadded = self::track(4, true, &[], 400., 2., 0., 0.);
    assert!(thumb(unpadded, 0.).x >= 0.);
    let far = thumb(unpadded, 3.);
    assert!(far.x + far.width <= 400.);
}

#[test]
fn markers_inset_the_line() {
    let track = track(3, false, &[8., 11.], 400., 2., 14., 14.);
    assert_eq!(rect(track.geometry().line()), [50., 19., 297., 2.]);
    assert_eq!(track.per, 148.5);
    let first = track.marker(0, LoomVectorPoint { x: 8., y: 14. });
    let last = track.marker(1, LoomVectorPoint { x: 11., y: 18. });
    assert_eq!(rect(first), [14., 13., 8., 14.]);
    assert_eq!(rect(last), [375., 11., 11., 18.]);
    assert!(lifted(thumb(track, 0.)).x > first.x + first.width);
    let end = lifted(thumb(track, 2.));
    assert!(end.x + end.width < last.x);
}

#[test]
fn uneven_padding_ends_the_line_and_the_titles_at_the_track() {
    let track = track(4, true, &[], 400., 2., 100., 0.);
    assert_eq!(rect(track.geometry().line()), [116.5, 46., 267., 2.]);
    assert_eq!(track.min_x + track.line_width, 383.5);
    assert_eq!(track.geometry().remainder(3.), 0.);
    assert_eq!(track.geometry().remainder(0.), 267.);
    assert_eq!(title_starts(track), [100., 185.5, 274.5, 360.]);
}

#[test]
fn steps_stay_on_pixels() {
    assert_eq!(
        [1., 2., 0., f64::NAN].map(|scale| plain(12, scale).per),
        [30., 30.5, 30., 30.]
    );
}

#[test]
fn crowded_steps_keep_the_track_without_marks() {
    let crowded = plain(100_000, 2.);
    assert_eq!(crowded.geometry().marks().end, 0);
    assert!((crowded.geometry().position(370.) - 99_999.).abs() <= 0.001);
    assert!((crowded.geometry().center_x(99_999.) - 370.).abs() <= 0.001);
    assert_eq!(crowded.geometry().stride(), 1177);
    assert_eq!(plain(4, 2.).geometry().marks(), 0..4);
    assert_eq!(plain(4, 2.).geometry().stride(), 1);
    let narrow = track(5, true, &[], 20., 2., 14., 14.);
    assert_eq!(narrow.geometry().stride(), 5);
    assert_eq!(narrow.line_width, 0.);
    assert_eq!(narrow.geometry().marks().end, 0);
    assert_eq!(narrow.geometry().position(400.), 0.);
}
