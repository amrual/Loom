use loom_editor_blocks::{
    ButtonAlignment,
    button_row::{ButtonRow, Fit, Style, nearest_index},
};
use loom_runtime::model::Frame;
use std::fmt::Write;

fn answer(line: &str) -> String {
    let mut words = line.split_ascii_whitespace();
    let mut next = || words.next().expect("a word");
    let number = |word: &str| f64::from_bits(u64::from_str_radix(word, 16).expect("bits"));
    let whole = |word: &str| word.parse::<usize>().expect("a count");
    if next() == "n" {
        let count = whole(next());
        let (x, y) = (number(next()), number(next()));
        let frames: Vec<Frame> = (0..count)
            .map(|_| Frame { x: number(next()), y: number(next()), width: number(next()), height: number(next()) })
            .collect();
        let best = nearest_index(x, y, &frames).map_or(-1, |index| index as i64);
        return best.to_string();
    }
    let count = whole(next());
    let alignment = [ButtonAlignment::Justify, ButtonAlignment::Left, ButtonAlignment::Center, ButtonAlignment::Right]
        [whole(next())];
    let is_rtl = whole(next()) == 1;
    let limit = whole(next());
    let width = number(next());
    let row = ButtonRow {
        height: number(next()),
        spacing: number(next()),
        limit,
        padding: number(next()),
        minimum_padding: number(next()),
    };
    let buttons: Vec<(bool, f64, f64)> =
        (0..count).map(|_| (whole(next()) == 1, number(next()), number(next()))).collect();
    let packed = row.pack(
        count,
        alignment,
        width,
        is_rtl,
        |index| Style { is_link: buttons[index].0, badge_reserve: buttons[index].1 },
        |index, available, inset| {
            let wanted = buttons[index].2 + 2.0 * inset;
            Fit {
                attachment: (index, available.to_bits(), inset.to_bits()),
                width: if available < wanted { available } else { wanted },
                truncated: wanted > available,
            }
        },
    );
    let bits = |value: f64| if value.is_nan() { "nan".to_string() } else { format!("{:x}", value.to_bits()) };
    let mut output = bits(packed.total_height);
    for (index, available, inset) in packed.attachments {
        write!(output, " {index}:{}:{}", bits(f64::from_bits(available)), bits(f64::from_bits(inset)))
            .expect("written");
    }
    for frame in packed.frames {
        for value in [frame.x, frame.y, frame.width, frame.height] {
            write!(output, " {}", bits(value)).expect("written");
        }
    }
    output
}

#[test]
fn answers_as_swift_recorded_them() {
    let mut count = 0;
    for line in include_str!("button_row.txt").lines() {
        let (case, expected) = line.split_once('\t').expect("a case and its answer");
        assert_eq!(answer(case), expected, "{case}");
        count += 1;
    }
    assert_eq!(count, 400);
}

#[test]
fn the_wrap_test_and_the_next_origin_round_separately() {
    let row = ButtonRow { height: 32.0, spacing: 0.1, limit: 4, padding: 7.0, minimum_padding: 6.0 };
    let packed = row.pack(
        4,
        ButtonAlignment::Left,
        73.8,
        false,
        |_| Style { is_link: false, badge_reserve: 0.0 },
        |i, _, _| Fit { attachment: i, width: [12.4, 61.2, 0.0, 12.4][i], truncated: false },
    );
    assert_eq!(packed.frames[2].x, 73.80000000000001);
    assert_eq!(packed.frames[2].y, 0.0);
    assert_eq!(packed.frames[3].x, 0.0);
    assert_eq!(packed.frames[3].y, 32.1);
}

#[test]
fn measuring_again_and_reversing_a_row_keep_the_attachment_order() {
    let row = ButtonRow { height: 32.0, spacing: 6.0, limit: 3, padding: 7.0, minimum_padding: 6.0 };
    let mut measured = Vec::new();
    let packed = row.pack(
        4,
        ButtonAlignment::Right,
        200.0,
        true,
        |i| Style { is_link: i == 1, badge_reserve: 0.0 },
        |i, _, inset| {
            measured.push((i, inset));
            Fit { attachment: i, width: [20.0, 30.0, 50.0, 20.0][i], truncated: i < 2 }
        },
    );
    assert_eq!(measured, [(0, 7.0), (0, 6.0), (1, 0.0), (2, 7.0), (3, 7.0)]);
    assert_eq!(packed.attachments, [0, 1, 2, 3]);
    assert_eq!(packed.frames.iter().map(|f| f.x).collect::<Vec<_>>(), [92.0, 56.0, 0.0, 0.0]);
    assert_eq!(packed.frames[3].y, 38.0);
    assert_eq!(packed.total_height, 70.0);
}

#[test]
fn the_next_row_can_win_at_a_shared_edge() {
    let frame = |y| Frame { x: 2.0, y, width: 20.0, height: 12.0 };
    assert_eq!(nearest_index(5.0, 12.0, &[frame(0.0), frame(12.0)]), Some(1));
    assert_eq!(nearest_index(5.0, 15.0, &[frame(0.0), frame(18.0)]), Some(0));
    assert_eq!(nearest_index(5.0, 9.0, &[frame(0.0), frame(8.0)]), Some(0));
    assert_eq!(nearest_index(5.0, 0.0, &[]), None);
}

const ROW: ButtonRow = ButtonRow { height: 32., spacing: 6., limit: 3, padding: 7., minimum_padding: 6. };

#[test]
fn canvas_packing_wraps_mirrors_and_keeps_attachment_order() {
    use ButtonAlignment::*;
    for rtl in [false, true] {
        let pack = |alignment, width, widths: &[f64]| {
            let packed = ROW.pack(
                widths.len(),
                alignment,
                width,
                rtl,
                |_| Style { is_link: false, badge_reserve: 0. },
                |i, available, _| Fit { attachment: i, width: widths[i].min(available), truncated: false },
            );
            let count = if width > 0. { widths.len() } else { 0 };
            assert_eq!(packed.attachments, (0..count).collect::<Vec<_>>());
            assert_eq!(packed.total_height, packed.frames.last().map_or(0., |frame| frame.y + frame.height));
            packed.frames
        };
        assert!(pack(Justify, 0., &[10.]).is_empty());
        assert!(pack(Left, 100., &[]).is_empty());
        let widths = &[20., 30., 50., 20.];
        let frames = |alignment, width| <[Frame; 4]>::try_from(pack(alignment, width, widths)).unwrap();
        let justified = frames(Justify, 102.);
        assert_eq!(justified.map(|f| f.width), [30., 30., 30., 102.]);
        assert_eq!(justified.map(|f| f.x), if rtl { [72., 36., 0., 0.] } else { [0., 36., 72., 0.] });
        assert_eq!(justified.map(|f| f.y), [0., 0., 0., 38.]);
        assert_eq!(frames(Justify, 8.).map(|f| f.width), [0., 0., 0., 8.]);
        for (alignment, normal, mirrored) in [
            (Left, [0., 26., 0., 56.], [80., 44., 50., 24.]),
            (Right, [44., 70., 24., 80.], [36., 0., 26., 0.]),
            (Center, [22., 48., 12., 68.], [58., 22., 38., 12.]),
        ] {
            assert_eq!(frames(alignment, 100.).map(|f| f.x), if rtl { mirrored } else { normal });
        }
        assert_eq!(frames(Center, 112.).map(|f| f.y), [0., 0., 0., 38.]);
        let wide = frames(Left, 200.);
        assert_eq!(wide.map(|f| f.y), [0., 0., 0., 38.]);
        assert_eq!(nearest_index(wide[2].x + 1., 25., &wide), Some(2));
        assert_eq!(nearest_index(wide[3].x + 1., 90., &wide), Some(3));
    }
}

#[test]
fn canvas_packing_retries_truncated_labels_after_reserving_the_badge() {
    let mut limits = Vec::new();
    let packed = ROW.pack(
        3,
        ButtonAlignment::Left,
        80.,
        false,
        |i| Style { is_link: i == 1, badge_reserve: if i == 2 { 55. } else { 28. } },
        |_, maximum, padding| {
            limits.push(maximum);
            Fit { attachment: padding, width: maximum.min(29.), truncated: true }
        },
    );
    assert_eq!(limits, [38., 36., 24., 0., 0.]);
    assert_eq!(packed.attachments, [6., 0., 6.]);
    assert_eq!(packed.frames.iter().map(|frame| frame.width).collect::<Vec<_>>(), [73., 80., 80.]);
}
