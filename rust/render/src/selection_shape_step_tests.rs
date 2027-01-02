use super::*;

fn counts(lines: &[[f64; 4]]) -> [usize; 2] {
    let lines: Vec<Frame> = lines.iter().map(|&[x, y, width, height]| Frame { x, y, width, height }).collect();
    let mut counts = [0, 0];
    path(&lines, 5., 5., 0., |step| match step {
        Step::Curve(..) => counts[0] += 1,
        Step::Close => counts[1] += 1,
        _ => {}
    });
    counts
}

#[test]
fn the_steps_of_a_selection_cover_all_line_layouts() {
    assert_eq!(counts(&[[10., 10., 80., 20.]])[0], 4);
    assert_eq!(counts(&[[10., 10., 120., 20.], [10., 34., 60., 20.]]), [6, 1]);
    assert_eq!(counts(&[[10., 10., 80., 20.], [10., 60., 80., 20.]])[1], 2);
    assert_eq!(counts(&[[40., 10., 100., 20.], [80., 34., 60., 20.]])[1], 1);
}
