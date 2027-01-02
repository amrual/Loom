use std::ops::Range;

use loom_charts::{
    ChartData, Series, StackedBands, column_runs, column_samples, decimate_bars, decimate_stacked, sample_runs,
};

fn data(x: &[f64], rows: &[&[f64]]) -> ChartData {
    ChartData::new(x.to_vec(), rows.iter().map(|row| Series::new("", row.to_vec())).collect())
}

fn timeline(count: usize) -> Vec<f64> {
    (0..count).map(|index| index as f64).collect()
}

fn bands(stack: &StackedBands) -> Vec<&[f64]> {
    stack.bands().collect()
}

fn samples(x: &[f64], y: &[f64], window: Range<usize>, columns: usize) -> Vec<usize> {
    column_samples(&data(x, &[y]), 0, window, 0.0, 2.0, columns, false)
}

fn runs(x: &[f64], known: bool, window: Range<usize>, lower: f64, upper: f64, columns: usize) -> Vec<Range<usize>> {
    let (data, mut runs) = (known.then(|| data(x, &[])), Vec::new());
    column_runs(data.as_ref(), x, window, lower, upper, columns, |run| runs.push(run));
    runs
}

fn plain_runs(x: &[f64], window: Range<usize>, lower: f64, upper: f64, columns: usize) -> Vec<Range<usize>> {
    let (mut runs, mut last): (Vec<Range<usize>>, _) = (Vec::new(), None);
    for index in window {
        let place = ((x[index] - lower) * (columns as f64 / (upper - lower))).floor();
        let column = (place as i64).clamp(-1, columns as i64);
        match runs.last_mut() {
            Some(run) if last == Some(column) => run.end = index + 1,
            _ => runs.push(index..index + 1),
        }
        last = Some(column);
    }
    runs
}

#[test]
fn runs_follow_the_columns_inside_and_outside_the_range() {
    let quarters: Vec<f64> = (0..200).map(|index| f64::from(index) * 0.25 - 10.0).collect();
    let uneven: Vec<f64> = (0..200).map(|index| f64::from(index * index) * 0.002 - 3.0).collect();
    let back_and_forth: Vec<f64> = (0..200).map(|index| f64::from(index % 23) - f64::from(index % 7) * 0.5).collect();
    for x in [quarters, uneven, back_and_forth] {
        for (window, lower, upper, columns) in
            [(0..200, 0.0, 20.0, 20), (3..190, 0.0, 20.0, 10), (0..200, -10.0, 39.75, 7), (50..60, 5.0, 6.0, 3)]
        {
            let expected = plain_runs(&x, window.clone(), lower, upper, columns);
            for known in [false, true] {
                let found = runs(&x, known, window.clone(), lower, upper, columns);
                assert_eq!(found, expected, "{window:?}, {lower} to {upper}, {columns} columns");
            }
        }
    }
}

#[test]
fn the_samples_of_a_column_are_its_lowest_and_highest() {
    let y = [4.0, 1.0, 7.0, 3.0, 3.0, 9.0, 2.0, 5.0, 6.0];
    for (keeps_ends, expected) in [(false, &[0, 1, 2, 3, 5, 6, 8][..]), (true, &[0, 1, 2, 3, 4, 5, 6, 8])] {
        let mut room = [0; 18];
        let count = sample_runs(None, &y, [0..1, 1..3, 3..5, 5..9].into_iter(), keeps_ends, &mut room);
        assert_eq!(&room[..count], expected);
    }
}

#[test]
fn a_column_keeps_its_extremes_and_the_points_at_the_edges_in_order() {
    let x = [-2.0, 0.0, 0.1, 0.2, 0.9, 1.0, 1.1, 1.9, 2.0, 4.0];
    let y = [3.0, 0.0, 30.0, -20.0, 10.0, 50.0, -40.0, 15.0, 10.0, 5.0];
    assert_eq!(samples(&x, &y, 0..10, 2), [0, 2, 3, 5, 6, 8, 9]);
    assert_eq!(samples(&x, &y, 2..5, 8), [2, 3, 4]);
}

#[test]
fn a_place_that_is_not_a_number_keeps_the_order_of_the_samples() {
    let x = [0.0, 0.5, f64::NAN, 1.5, 2.0];
    let shown = samples(&x, &[1.0, 2.0, 3.0, 4.0, 5.0], 0..5, 2);
    assert_eq!((shown.first(), shown.last()), (Some(&0), Some(&4)));
    assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
    for known in [false, true] {
        let found = runs(&x, known, 0..5, 0.0, 2.0, 2);
        assert_eq!((found[0].start, found[found.len() - 1].end), (0, 5));
        assert!(found.windows(2).all(|pair| pair[0].end == pair[1].start), "{found:?}");
    }
}

#[test]
fn dense_bars_keep_the_first_of_equal_peaks_and_missing_weights_are_whole() {
    let x = timeline(5003);
    let (mut a, mut b) = (vec![-3.0; x.len()], vec![0.0; x.len()]);
    (a[259], a[4998]) = (16.0, 10.0);
    (b[260], b[1166]) = (8.0, 7.0);
    let bars = decimate_bars(&data(&x, &[&a, &b, &b]), &[0.5, 0.0], 3..5003, 8, 1.0).unwrap();
    let indices: Vec<_> = bars.iter().map(|bar| bar.index).collect();
    assert_eq!(indices, [259, 1166, 1253, 1878, 2503, 3128, 3753, 4998]);
    assert_eq!(bars[0].values, [8.0, 0.0, 0.0]);
    assert_eq!((&bars[7].values[..], bars[7].width), (&[5.0, 0.0, 0.0][..], 625.0));
}

#[test]
fn long_series_fit_the_columns_as_bars_and_as_shares() {
    const COUNT: i32 = 10_000;
    let x: Vec<f64> = (0..COUNT).map(|index| 1_700_000_000.0 + f64::from(index) * 86_400.0).collect();
    let a: Vec<f64> = (0..COUNT).map(|index| f64::from(index % 50) + 10.0).collect();
    let b: Vec<f64> = (0..COUNT).map(|index| f64::from(index * 3 % 40) + 5.0).collect();
    let data = data(&x, &[&a, &b]);
    let bars = decimate_bars(&data, &[1.0, 1.0], 0..x.len(), 120, 86_400.0).unwrap();
    assert_eq!(bars.len(), 120);
    assert!(bars.iter().all(|bar| bar.values.len() == 2 && bar.width > 0.0));

    let stack = decimate_stacked(&data, &[1.0, 1.0], 0..x.len(), 150, true).unwrap();
    assert_eq!(stack.xs.len(), 150);
    let bands = bands(&stack);
    assert_eq!([bands[0].len(), bands[1].len()], [150; 2]);
    assert!(bands[1].iter().all(|share| (share - 100.0).abs() < 1e-6));
    assert!(bands[0].iter().all(|share| *share > 0.0 && *share < 100.0));
}

#[test]
fn a_single_band_counts_from_a_positive_zero() {
    for normalized in [false, true] {
        let stack = decimate_stacked(&data(&[0.0], &[&[-0.0]]), &[1.0], 0..1, 16, normalized).unwrap();
        assert_eq!(bands(&stack)[0][0].to_bits(), 0.0f64.to_bits());
    }
}

#[test]
fn hidden_layers_and_empty_columns_keep_their_place() {
    let data = data(&timeline(3), &[&[-1.0, 0.0, 2.0], &[9.0, 9.0, 9.0], &[4.0, 0.0, 0.0]]);
    let stack = |normalized| decimate_stacked(&data, &[0.5, 0.0], 0..3, 16, normalized).unwrap();
    assert_eq!(bands(&stack(false)), [[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [4.0, 0.0, 1.0]]);
    assert_eq!(bands(&stack(true)), [[0.0, 0.0, 100.0], [0.0, 0.0, 100.0], [100.0, 0.0, 100.0]]);
}

fn value(series: usize, index: usize) -> f64 {
    ((index * 37 + series * 101) % 53) as f64 - 6.0
}

#[test]
fn a_bucket_shows_the_sample_with_the_highest_total() {
    const WEIGHTS: [f64; 4] = [1.0, 0.0, 0.5, 0.25];
    let x: Vec<f64> = timeline(600).iter().map(|index| index * 2.0).collect();
    let rows: Vec<Vec<f64>> = (0..4).map(|series| (0..600).map(|index| value(series, index)).collect()).collect();
    let data = data(&x, &rows.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let part = |series: usize, index: usize| value(series, index).max(0.0) * WEIGHTS[series];
    for width in [8, 45, 599] {
        let bars = decimate_bars(&data, &WEIGHTS, 0..600, width, 2.0).unwrap();
        assert_eq!(bars.len(), width);
        let mut start = 0;
        for bar in bars {
            let end = (bar.x / 2.0) as usize + 1;
            let total = |index: usize| (0..4).map(|series| part(series, index)).sum::<f64>();
            let highest = (start..end).fold(start, |best, index| if total(index) > total(best) { index } else { best });
            assert_eq!(bar.index, highest);
            assert_eq!(bar.values, [0, 1, 2, 3].map(|series| part(series, highest)));
            start = end;
        }
        assert_eq!(start, 600);
    }
}

#[test]
fn a_stack_with_a_flat_top_keeps_the_edges_inside() {
    let low: Vec<f64> = (0..400).map(|index| if index % 40 == 21 { 30.0 } else { 10.0 }).collect();
    let high: Vec<f64> = low.iter().map(|value| 50.0 - value).collect();
    let stack = decimate_stacked(&data(&timeline(400), &[&low, &high]), &[1.0, 1.0], 0..400, 40, false).unwrap();
    assert_eq!(stack.xs.len(), 40);
    let bands = bands(&stack);
    assert_eq!(bands[1], [50.0; 40]);
    assert_eq!(bands[0].iter().filter(|edge| **edge == 30.0).count(), 10);
}

#[test]
fn a_column_starting_with_not_a_number_keeps_its_real_extrema() {
    let short = [f64::NAN, 5.0, -2.0, 1.0];
    let mut room = [0; 8];
    let count = sample_runs(None, &short, [0..short.len()].into_iter(), false, &mut room);
    assert_eq!(&room[..count], [0, 1, 2, 3]);

    let mut long = vec![1.0; 30];
    (long[0], long[10], long[20]) = (f64::NAN, -2.0, 5.0);
    let mut long_room = [0; 8];
    let count = sample_runs(None, &long, [0..long.len()].into_iter(), false, &mut long_room);
    assert_eq!(&long_room[..count], [0, 10, 20, 29]);

    let series = Series::new("", long.clone());
    let mut series_room = [0; 8];
    let count = sample_runs(Some(&series), &[], [0..long.len()].into_iter(), false, &mut series_room);
    assert_eq!(&series_room[..count], [0, 10, 20, 29]);

    let x = timeline(long.len());
    let shown = column_samples(&data(&x, &[&long]), 0, 0..long.len(), 0.0, 30.0, 1, false);
    assert_eq!(shown, [0, 10, 20, 29]);

    let missing = [f64::NAN; 24];
    let mut missing_room = [0; 8];
    let count = sample_runs(None, &missing, [0..missing.len()].into_iter(), false, &mut missing_room);
    assert_eq!(&missing_room[..count], [0, 23]);
}
