use super::*;
use Change::{Layout as Relayout, Selection};
use SelectionChange::{Clear, Keep, Move};

const VALUES: [f64; 10] = [
    -1.,
    -0.5,
    0.,
    1.9,
    2.,
    3.,
    1e300,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
];
const EXACT: [Option<usize>; 10] = [
    None,
    Some(0),
    Some(0),
    Some(1),
    Some(2),
    None,
    None,
    None,
    None,
    None,
];

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

fn middle(s: &Segments) -> Point {
    p(
        center(&s.layout.slots(s.scroll_offset).nth(1).unwrap()),
        20.,
    )
}
fn state(overlapping: bool, width: f64, label: f64) -> Segments {
    let mut s = Segments::default();
    s.layout.set(
        Style {
            size: p(width, 40.),
            overlapping,
            ..Default::default()
        },
        &[label; 3],
    );
    s
}
fn pressed(overlapping: bool, selected: usize, pos: Option<f64>) -> Segments {
    let mut s = state(overlapping, 306., 40.);
    s.follow(Some(1), overlapping, Some(selected), 3);
    s.apply(Some(selected), pos, 3, false, false);
    assert!(s.press(middle(&s)));
    s.lift(true);
    s
}

#[test]
fn overlapping_titles_respect_a_document_selection_while_pressed() {
    for (overlap, next, hold) in [(true, 2, false), (true, 0, true), (false, 2, true)] {
        let mut s = state(overlap, 240., 30.);
        s.follow(Some(1), overlap, Some(0), 3);
        s.apply(Some(0), None, 3, false, true);
        let point = middle(&s);
        assert!(s.press(point));
        s.lift(true);
        s.follow(Some(1), overlap, Some(next), 3);
        s.apply(Some(next), None, 3, false, true);
        assert_eq!(s.tracking(), hold);
        if !hold {
            assert!(!s.lifted);
            assert_eq!(s.choice.index, Some(next));
        }
        assert_eq!(s.release(point).0.map(|p| p.index), hold.then_some(1));
    }
}
#[test]
fn exact_index_rejects_values_outside_the_titles() {
    assert_eq!(VALUES.map(|x| SegmentSelection::exact_index(x, 3)), EXACT);
    assert_eq!(SegmentSelection::exact_index(0., 0), None);
}
#[test]
fn nearest_index_clamps_values_to_the_titles() {
    assert_eq!(
        VALUES.map(|x| SegmentSelection::nearest_index(x, 3)),
        [
            Some(0),
            Some(0),
            Some(0),
            Some(1),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(0),
            None
        ]
    );
    assert_eq!(SegmentSelection::nearest_index(0., 0), None);
}

#[test]
fn only_some_controls_allow_no_selection() {
    assert_eq!(
        VALUES.map(|x| SegmentSelection::index(x, 3, false)),
        [
            None,
            Some(0),
            Some(0),
            Some(1),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(0),
            None
        ]
    );
    assert_eq!(VALUES.map(|x| SegmentSelection::index(x, 3, true)), EXACT);
    assert_eq!(
        VALUES.map(|x| SegmentSelection::allows_none(x, false)),
        VALUES.map(|x| x == -1.)
    );
    assert!(SegmentSelection::allows_none(1., true));
}

#[test]
fn a_press_goes_on_until_titles_change_or_disappear() {
    for (overlap, id, count, index, holds, restarts) in [
        (false, 1, 3, 0, true, false),
        (false, 1, 3, 2, true, false),
        (false, 2, 3, 0, true, false),
        (false, 3, 4, 0, true, false),
        (false, 4, 2, 0, false, false),
        (true, 1, 3, 0, true, false),
        (true, 1, 3, 2, false, true),
        (true, 2, 3, 0, false, true),
        (true, 4, 2, 0, false, true),
    ] {
        let mut s = pressed(overlap, 0, None);
        assert_eq!(
            s.follow(Some(id), overlap, Some(index), count),
            (
                restarts,
                if holds {
                    Change::None
                } else {
                    Selection(0., true)
                }
            )
        );
        assert_eq!((s.tracking(), s.lifted), (holds, holds));
        assert_eq!(
            s.follow(Some(id), overlap, Some(index), count),
            (false, Change::None)
        );
        assert_eq!(s.release(middle(&s)).0.map(|p| p.index), holds.then_some(1));
    }
}

#[test]
fn overlapping_titles_restart_once_and_after_reset() {
    let mut s = Segments::default();
    assert_eq!(
        [1, 2].map(|_| s.follow(Some(1), true, Some(0), 3).0),
        [true, false]
    );
    s.reset();
    assert!(s.follow(Some(1), true, Some(0), 3).0);
    assert!(s.follow(Some(1), false, Some(0), 3).0);
}

#[test]
fn fewer_titles_restore_document_position() {
    for (overlap, change) in [(false, Selection(0.5, false)), (true, Selection(0., true))] {
        let mut s = pressed(overlap, 0, Some(0.5));
        let (restarts, end) = s.follow(Some(2), overlap, Some(0), 2);
        assert_eq!(end, Selection(0., true));
        assert_eq!(s.apply(Some(0), Some(0.5), 2, restarts, false), change);
    }
}

#[test]
fn a_restart_forgets_the_requested_title() {
    let mut s = pressed(true, 0, None);
    s.request(Some(StringId(2)));
    s.follow(Some(1), true, Some(0), 3);
    assert!(!s.selected(StringId(1), 0));
    s.follow(Some(2), true, Some(0), 3);
    assert!(s.selected(StringId(1), 0));
}

#[test]
fn release_uses_the_current_document_value() {
    for (selected, next, changed) in [(0, 1, false), (1, 2, true)] {
        let mut s = pressed(false, selected, None);
        assert_eq!(s.apply(Some(next), None, 3, false, false), Relayout);
        assert_eq!(s.release(middle(&s)).0, Some(Pick { index: 1, changed }));
    }
    for (next, change) in [(Some(2), Selection(2., true)), (None, Relayout)] {
        let mut s = pressed(false, 0, None);
        s.select(1., false, 0., true);
        s.apply(next, None, 3, false, next.is_none());
        assert_eq!(s.release(p(153., 90.)).1, change);
        assert_eq!(s.position, next.map(|_| 1.));
    }
    let mut s = pressed(false, 0, None);
    s.apply(None, None, 3, false, false);
    assert_eq!(s.choice.index, Some(0));
}

fn tap(s: &mut Segments, index: usize) {
    let x = center(&s.layout.slots(s.scroll_offset).nth(index).unwrap());
    assert!(s.press(p(x, 20.)));
    assert_eq!(s.release(p(x, 20.)).0.map(|pick| pick.index), Some(index));
}

fn shown(index: usize) -> Segments {
    let mut s = state(false, 306., 40.);
    s.follow(Some(1), false, Some(index), 3);
    s.apply(Some(index), None, 3, false, false);
    s
}

fn follow(s: &mut Segments, value: usize, shown: usize) -> SelectionChange {
    s.choice
        .update(Some(value), None, Some(shown as f64), 3, false, false)
}

fn moved(target: f64) -> SelectionChange {
    Move {
        target,
        animated: true,
    }
}

#[test]
fn the_selection_follows_the_value_but_not_its_own_release() {
    let mut s = shown(0);
    assert_eq!(follow(&mut s, 0, 0), Keep);
    tap(&mut s, 1);
    assert_eq!(follow(&mut s, 1, 1), Keep);
    assert_eq!(follow(&mut s, 0, 1), moved(0.));
    assert!(s.press(middle(&s)));
    assert_eq!(s.apply(Some(1), None, 3, false, false), Relayout);
    assert_eq!(s.cancel(), Selection(1., true));
    assert_eq!(follow(&mut s, 1, 1), Keep);
}

#[test]
fn the_selection_goes_back_when_the_document_refuses_a_release() {
    let mut s = shown(0);
    tap(&mut s, 2);
    assert_eq!(follow(&mut s, 0, 2), moved(0.));
    assert_eq!(follow(&mut s, 0, 0), Keep);
    tap(&mut s, 2);
    assert_eq!(follow(&mut s, 1, 2), moved(1.));
    tap(&mut s, 2);
    assert_eq!(follow(&mut s, 2, 2), Keep);
    assert_eq!(follow(&mut s, 2, 2), Keep);
}

#[test]
fn a_position_during_a_press_still_moves_the_pill_after_release() {
    let mut s = pressed(false, 0, Some(0.));
    s.apply(Some(1), Some(0.6), 3, false, false);
    assert_eq!(s.release(middle(&s)).1, Selection(1., true));
    assert_eq!(
        s.apply(Some(1), Some(0.6), 3, false, false),
        Selection(0.6, false)
    );
}
#[test]
fn only_alater_selection_is_animated() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(1), None, None, 3, false, false),
        Move {
            target: 1.,
            animated: false
        }
    );
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, false, false),
        Keep
    );
    assert_eq!(
        s.choice.update(Some(2), None, Some(1.), 3, false, false),
        Move {
            target: 2.,
            animated: true
        }
    );
    assert_eq!(s.choice.index, Some(2));
}

#[test]
fn amissing_selection_clears_only_overlapping_segments() {
    let mut s = Segments::default();
    s.choice.index = Some(1);
    assert_eq!(s.choice.update(None, None, Some(1.), 3, false, false), Keep);
    assert_eq!(s.choice.index, Some(1));
    assert_eq!(s.choice.update(None, None, Some(1.), 3, true, false), Clear);
    assert!(s.choice.index.is_none());
    assert_eq!(s.choice.update(None, None, None, 3, true, false), Keep);
    assert_eq!(s.choice.update(None, None, None, 3, true, true), Clear);
    assert_eq!(
        s.choice.update(Some(2), None, None, 3, true, false),
        Move {
            target: 2.,
            animated: false
        }
    );
}

#[test]
fn new_content_places_only_an_overlapping_selection_again() {
    let mut s = Segments::default();
    s.choice.index = Some(1);
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, false, true),
        Keep
    );
    assert_eq!(
        s.choice.update(Some(1), None, Some(1.), 3, true, true),
        Move {
            target: 1.,
            animated: true
        }
    );
}

#[test]
fn anew_position_moves_the_selection_once() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(0), Some(0.), None, 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.4), Some(0.), 3, false, false),
        Move {
            target: 0.4,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.4), Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.), Some(0.4), 3, false, false),
        Move {
            target: 0.,
            animated: true
        }
    );
    assert_eq!(
        s.choice.update(Some(0), None, Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(s.choice.followed_position, Some(0.));
}

#[test]
fn aposition_stays_inside_the_titles() {
    let mut s = Segments::default();
    s.choice.index = Some(0);
    assert_eq!(
        s.choice
            .update(Some(0), Some(-3.), Some(0.), 3, false, false),
        Keep
    );
    assert_eq!(s.choice.followed_position, Some(-3.));
    assert_eq!(
        s.choice
            .update(Some(0), Some(9.), Some(0.), 3, false, false),
        Move {
            target: 2.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(-9.), Some(2.), 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice.update(None, Some(5.), Some(0.), 0, true, false),
        Clear
    );
    assert_eq!(s.choice.followed_position, Some(5.));
}

#[test]
fn aposition_given_with_anew_selection_places_it_there() {
    let mut s = Segments::default();
    assert_eq!(
        s.choice.update(Some(0), Some(0.), None, 3, false, false),
        Move {
            target: 0.,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(0.6), Some(0.), 3, false, false),
        Move {
            target: 0.6,
            animated: false
        }
    );
    assert_eq!(
        s.choice
            .update(Some(2), Some(0.6), Some(0.6), 3, false, false),
        Move {
            target: 2.,
            animated: true
        }
    );
    assert_eq!(
        s.choice
            .update(Some(1), Some(1.), Some(2.), 3, false, false),
        Move {
            target: 1.,
            animated: true
        }
    );
}

#[test]
fn only_a_selection_change_animates_the_followed_position() {
    let mut s = Segments::default();
    s.choice.index = Some(0);
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.5), Some(0.), 3, false, false),
        Move {
            target: 0.5,
            animated: false
        }
    );
    assert_eq!(s.choice.index, Some(0));
    assert_eq!(
        s.choice
            .update(Some(1), Some(0.5), Some(0.5), 3, false, false),
        Move {
            target: 1.,
            animated: true
        }
    );
    assert_eq!(s.choice.index, Some(1));
}

#[test]
fn arequested_segment_reads_as_selected_until_the_selection_changes() {
    let mut s = Segments::default();
    s.choice.index = Some(0);
    assert!(s.selected(StringId(1), 0));
    s.request(Some(StringId(2)));
    assert!(!s.selected(StringId(1), 0));
    assert!(s.selected(StringId(2), 1));
    assert_eq!(
        s.choice
            .update(Some(0), Some(0.5), Some(0.), 3, false, false),
        Move {
            target: 0.5,
            animated: false
        }
    );
    assert_eq!(s.choice.requested_id, Some(StringId(2)));
    assert_eq!(
        s.choice
            .update(Some(1), Some(0.5), Some(0.5), 3, false, false),
        Move {
            target: 1.,
            animated: true
        }
    );
    assert!(s.choice.requested_id.is_none());
    assert!(!s.selected(StringId(2), 0));
    assert!(s.selected(StringId(2), 1));
}

fn regular() -> Segments {
    state(false, 306., 40.)
}
fn compact(selection_inset: f64) -> Segments {
    let mut s = state(false, 150., 40.);
    s.layout.set(
        Style {
            compact: true,
            custom: Some(Compact {
                height: 28.,
                minimum: 50.,
                inset: 5.,
                selection: selection_inset,
                spring: 0.2,
                font: 12.,
                rtl: false,
            }),
            ..s.layout.style
        },
        &[40.; 3],
    );
    s
}
fn chosen(index: usize, changed: bool) -> Option<Pick> {
    Some(Pick { index, changed })
}
#[test]
fn tall_control_height() {
    for (fills_height, h) in [(false, 34.), (true, 94.)] {
        let mut s = regular();
        s.layout.style.size.y = 100.;
        s.layout.style.fills_height = fills_height;
        assert_eq!(
            s.layout.slots(0.).map(|s| s.height).collect::<Vec<_>>(),
            [h; 3]
        );
    }
}
#[test]
fn first_selection_placed_then_springs() {
    let mut s = regular();
    assert_eq!(
        s.apply(Some(0), None, 3, false, false),
        Selection(0., false)
    );
    assert_eq!(s.apply(Some(2), None, 3, false, false), Selection(2., true));
    assert_eq!(s.apply(Some(2), None, 3, false, false), Relayout);
    assert_eq!(s.apply(None, None, 3, false, false), Relayout);
    assert_eq!(s.choice.index, Some(2));
}
#[test]
fn pager_position_moves_pill() {
    let mut s = regular();
    s.apply(Some(0), Some(0.), 3, false, false);
    for (i, x, expect) in [
        (0, 0.4, Selection(0.4, false)),
        (0, 0.4, Relayout),
        (1, 9., Selection(2., false)),
        (1, 1., Selection(1., true)),
    ] {
        assert_eq!(s.apply(Some(i), Some(x), 3, false, false), expect);
    }
}
#[test]
fn slots_mirror_for_right_to_left() {
    let mut s = regular();
    let l = &mut s.layout;
    let label = p(50., 18.);
    assert_eq!(
        l.slots(0.).map(|f| f.x).collect::<Vec<_>>(),
        [3., 103., 203.]
    );
    assert_eq!(l.style.icon_frame(0, 30., label, 2.).x, 32.);
    l.style.rtl = true;
    assert_eq!(
        l.slots(0.).map(|f| f.x).collect::<Vec<_>>(),
        [203., 103., 3.]
    );
    assert_eq!(
        l.style.text_frame(p(30., 10.), label, 2.),
        Frame {
            x: 20.,
            y: 4.,
            width: 30.,
            height: 10.
        }
    );
    assert_eq!(
        l.style.icon_frame(0, 30., label, 2.),
        Frame {
            x: 0.,
            y: 0.,
            width: 18.,
            height: 18.
        }
    );
}
#[test]
fn labels_sit_on_whole_pixels() {
    let l = regular().layout;
    let slot = l.slots(0.).next().unwrap();
    assert_eq!(slot, frame(3., 3., 100., 34.));
    for (scale, x) in [(2., 32.5), (0., 32.)] {
        assert_eq!(l.style.label_frame(p(40.7, 16.), slot, scale).x, x);
    }
}

#[test]
fn selection_between_slots_interpolates_origin_and_width() {
    let layout = strip(300., Style::default(), &[118., 68., 28.]);
    assert_eq!(layout.selection(0., 0.5), Some(frame(78., 3., 125., 34.)));
    assert_eq!(layout.selection(0., 9.), layout.slots(0.).last());
    assert_eq!(strip(300., Style::default(), &[]).selection(0., 1.), None);
}

#[test]
fn widths_fit_the_space_or_are_refused() {
    let fit = |widths: &mut [f64], space, allowance| fit_widths(widths, space, allowance, &mut Vec::new());
    assert!(fit(&mut [], 0., 0.));
    for (mut widths, allowance, fitted) in [
        ([80., 80.], 10., None),
        ([40., 20.], 10., Some([50., 50.])),
        ([60., 60.], 6., None),
        ([52., 52.], 6., Some([50., 50.])),
        ([60., 60.], 20., Some([50., 50.])),
    ] {
        let given = widths;
        assert_eq!(fit(&mut widths, 100., allowance), fitted.is_some());
        assert_eq!(widths, fitted.unwrap_or(given));
    }
}

#[test]
fn a_centre_between_two_slots_is_a_position_between_them() {
    assert_eq!(position(45., &[frame(0., 0., 40., 30.), frame(40., 0., 60., 30.)]), 0.5);
    assert_eq!(position(90.5, &[frame(3., 3., 100., 34.), frame(103., 3., 50., 34.)]), 0.5);
    assert_eq!(position(10., &[]), 0.);
}

fn selected_strip(width: f64, labels: &[f64], index: usize) -> Segments {
    let mut s = Segments::default();
    s.choice.index = Some(index);
    s.select(index as f64, false, 0., true);
    s.layout.set(
        Style {
            size: p(width, 36.),
            ..Default::default()
        },
        labels,
    );
    s
}

#[test]
fn a_wide_strip_fits_the_selection_without_scrolling() {
    let mut s = selected_strip(300., &[40., 40.], 1);
    assert_eq!(s.fit_viewport(), 0.);
    assert_eq!(s.scroll_offset, 0.);
    let slots: Vec<_> = s.layout.slots(s.scroll_offset).collect();
    assert_eq!(s.layout.selection(s.scroll_offset, 1.), Some(slots[1]));
    assert_eq!(s.layout.pill(s.scroll_offset, 1.), Some(slots[1]));
}

#[test]
fn a_narrow_strip_reveals_the_selected_title_first() {
    let mut s = selected_strip(150., &[90.; 4], 3);
    assert!(s.fit_viewport() > 0.);
    assert!(s.scroll_offset > 0.);
    let pill = s.layout.selection(s.scroll_offset, 3.).unwrap();
    assert_eq!(s.layout.pill(s.scroll_offset, 3.), Some(pill));
    let right_edge = s.layout.style.size.x - s.layout.style.inset();
    assert!((pill.x + pill.width - right_edge).abs() <= 0.001);
}

#[test]
fn text_and_both_icons_swap_sides_right_to_left() {
    let left = Style::default();
    let right = Style { rtl: true, ..left };
    let label = p(100., 18.);
    let text = p(40., 14.);
    assert_eq!(left.text_frame(text, label, 1.), frame(0., 2., 40., 14.));
    assert_eq!(right.text_frame(text, label, 1.), frame(60., 2., 40., 14.));
    let icons = [0, 1].map(|i| left.icon_frame(i, text.x, label, 1.));
    for (i, icon) in icons.iter().enumerate() {
        let mirrored = right.icon_frame(i, text.x, label, 1.);
        assert!(icon.x > text.x);
        assert!((mirrored.x - (label.x - (icon.x + icon.width))).abs() <= 0.001);
        assert_eq!(mirrored.y, icon.y);
    }
    assert!(icons[1].x > icons[0].x);
}

#[test]
fn press_drag_and_release_pick_nearest() {
    let mut s = regular();
    s.apply(Some(0), None, 3, false, false);
    assert!(s.press(p(20., 20.)));
    assert_eq!(s.lift(true), Selection(0., true));
    assert!(s.lifted);
    assert_eq!(s.drag(p(21., 20.)), Change::None);
    assert_eq!(s.drag(p(170., 20.)), Selection(1.5, false));
    assert_eq!(
        s.release(p(170., 20.)),
        (chosen(2, true), Selection(2., true))
    );
    assert!(!s.lifted && !s.tracking());
}
#[test]
fn press_without_lens_keeps_selected_still() {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    assert!(s.press(p(150., 20.)));
    assert_eq!(s.lift(false), Change::None);
    assert_eq!(s.release(p(150., 20.)).0, chosen(1, false));
}
#[test]
fn release_outside_restores_selection() {
    let mut s = regular();
    s.apply(Some(0), None, 3, false, false);
    s.press(p(250., 20.));
    assert_eq!(s.release(p(250., 90.)), (None, Selection(0., true)));
    let mut s = regular();
    s.press(p(250., 20.));
    assert_eq!(s.release(p(250., 90.)).1, Relayout);
    assert_eq!(s.position, None);
}
#[test]
fn requested_empty_selection_hides_pill() {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    s.apply(None, None, 3, false, false);
    assert_eq!(s.choice.index, Some(1));
    assert_eq!(s.apply(None, None, 3, false, true), Relayout);
    assert_eq!(s.choice.index, None);
    assert_eq!(s.position, None);
    s.press(p(20., 20.));
    assert_eq!(s.release(p(20., 20.)).0, chosen(0, true));
}
#[test]
fn wide_strip_scrolls() {
    let mut s = state(false, 150., 60.);
    assert_eq!(s.layout.maximum, 132.);
    s.apply(Some(0), None, 3, false, false);
    s.press(p(100., 20.));
    assert_eq!(s.lift(true), Change::None);
    assert!(!s.lifted);
    assert_eq!(s.drag(p(60., 20.)), Relayout);
    assert_eq!(s.scroll_offset, 40.);
    assert_eq!(s.drag(p(-500., 20.)), Relayout);
    assert_eq!(s.scroll_offset, s.layout.maximum);
    assert_eq!(s.release(p(-500., 20.)).0, None);
    assert_eq!(s.choice.index, Some(0));
}
#[test]
fn wheel_needs_room_and_horizontal_direction() {
    assert_eq!(regular().wheel(-10., 0., false), None);
    let mut s = state(false, 150., 60.);
    assert_eq!(s.wheel(-4., 9., false), None);
    assert_eq!(s.wheel(-10., 0., false), Some(Relayout));
    assert_eq!(s.wheel(0., -10., true), Some(Relayout));
    assert_eq!(s.scroll_offset, 20.);
    assert_eq!(s.wheel(50., 0., false), Some(Relayout));
    assert_eq!(s.wheel(50., 0., false), Some(Change::None));
    s.layout.style.rtl = true;
    s.wheel(10., 0., false);
    assert_eq!(s.scroll_offset, 10.);
}
#[test]
fn selection_revealed_after_resize() {
    let mut s = state(false, 150., 60.);
    s.apply(Some(2), None, 3, false, false);
    assert_eq!(s.scroll_offset, 132.);
    s.fit_viewport();
    for (w, max) in [(120., 162.), (400., 0.)] {
        s.layout.set(
            Style {
                size: p(w, 40.),
                ..s.layout.style
            },
            &[60.; 3],
        );
        assert_eq!(s.fit_viewport(), max);
        assert_eq!(s.scroll_offset, max);
    }
}
#[test]
fn compact_drag_outside_then_back() {
    for mut s in [compact(0.), compact(2.)] {
        assert_eq!(
            s.layout.slots(0.).map(|f| f.width).collect::<Vec<_>>(),
            [50.; 3]
        );
        assert!(!s.press(p(151., 10.)));
        s.apply(Some(0), None, 3, false, false);
        s.press(p(75., 10.));
        assert_eq!(s.drag(p(75., 100.)), Selection(0., true));
        assert_eq!(s.drag(p(75., 101.)), Change::None);
        assert_eq!(s.drag(p(100., 10.)), Selection(1.5, false));
        assert_eq!(s.release(p(100., 100.)).1, Selection(0., true));
    }
}
#[test]
fn compact_motion_respects_reduce_motion() {
    use Transition::*;
    for mut s in [compact(0.), compact(2.)] {
        assert_eq!(
            s.select(1., true, 5., true),
            Movement {
                transition: Immediate,
                fades_labels: false
            }
        );
        assert!(!s.keeps_settling(5.));
        assert_eq!(
            s.select(1., true, 5., false),
            Movement {
                transition: Spring(0.2),
                fades_labels: true
            }
        );
        assert!(s.keeps_settling(5.1));
        assert!(!s.keeps_settling(5.3));
        s.press(p(25., 10.));
        s.drag(p(60., 10.));
        assert_eq!(s.select(0.7, false, 5.1, false).transition, EaseOut(0.1));
        assert_eq!(s.select(0.7, false, 5.3, false).transition, Immediate);
    }
    assert_eq!(regular().select(1., true, 5., true).transition, Spring(0.4));
}
#[test]
fn only_compact_labels_highlight() {
    let mut r = regular();
    r.select(1., false, 0., false);
    assert_eq!(r.highlight(), None);
    let mut s = compact(0.);
    s.layout.style.compact = false;
    s.select(0.6, false, 0., false);
    assert_eq!(s.highlight(), Some((None, Some(1))));
    assert_eq!(s.highlight(), None);
    s.select(0.4, false, 0., false);
    assert_eq!(s.highlight(), Some((Some(1), Some(0))));
}
#[test]
fn overlapping_items_leave_selection_to_document() {
    let mut s = regular();
    s.layout.set(
        Style {
            overlapping: true,
            ..s.layout.style
        },
        &[40.; 3],
    );
    assert_eq!(s.layout.maximum, 0.);
    assert_eq!(s.apply(Some(0), None, 3, true, false), Selection(0., false));
    s.press(p(80., 20.));
    assert_eq!(
        s.release(p(80., 300.)),
        (chosen(1, true), Selection(1., true))
    );
    assert_eq!(s.choice.index, Some(0));
    s.press(p(20., 20.));
    s.drag(p(24., 20.));
    assert_eq!(s.release(p(24., 20.)).0, None);
    assert_eq!(s.apply(None, None, 3, false, false), Relayout);
    assert_eq!(s.position, None);
}
fn cancelled_press() -> Segments {
    let mut s = regular();
    s.apply(Some(1), None, 3, false, false);
    assert_eq!(s.cancel(), Change::None);
    assert!(s.press(p(20., 20.)));
    assert_eq!(s.cancel(), Selection(1., true));
    s
}

#[test]
fn cancellation_restores_selection_until_the_next_update() {
    let mut s = cancelled_press();
    s.apply(Some(2), None, 3, false, false);
    assert_eq!(s.choice.index, Some(2));
    assert_eq!(s.layout.count(), 3);
}

#[test]
fn cancel_and_accessibility_request() {
    let mut s = cancelled_press();
    s.request(Some(StringId(1)));
    assert!(s.selected(StringId(1), 0));
    assert!(!s.selected(StringId(2), 1));
    s.apply(Some(2), None, 3, false, false);
    assert!(s.selected(StringId(2), 2));
    s.reset();
    assert_eq!(s.choice.index, None);
    assert_eq!(s.layout.count(), 3);
}

#[test]
fn labels_sit_in_their_slots() {
    let mut s = Segments::default();
    let style = Style {
        size: p(300., 36.),
        ..Default::default()
    };
    s.layout.set(style, &[40., 60.]);
    let slots: Vec<_> = s.layout.slots(0.).collect();
    assert_eq!(slots.len(), 2);
    for (width, slot) in [40., 60.].into_iter().zip(slots) {
        let label = s.layout.style.label_frame(p(width, 14.), slot, 2.);
        assert_eq!((label.width, label.height), (width, 14.));
        assert!((label.x + label.width / 2. - (slot.x + slot.width / 2.)).abs() <= 0.5);
        assert!((label.y + label.height / 2. - 18.).abs() <= 0.5);
    }
}

#[test]
fn scroll_offsets_stay_inside_the_strip() {
    let mut s = Segments::default();
    let style = Style {
        size: p(306., 40.),
        ..Default::default()
    };
    s.layout.set(style, &[20., 30., 40.]);
    for offset in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300] {
        s.scroll(offset);
        assert_eq!(s.scroll_offset, 0.);
    }
    let narrow = Style {
        size: p(100., 40.),
        ..style
    };
    s.layout.set(narrow, &[200.; 3]);
    let limit = s.fit_viewport();
    assert!(limit > 0. && s.viewport == 100.);
    assert_eq!(s.scroll(f64::INFINITY), Relayout);
    assert_eq!(s.scroll_offset, limit);
    for offset in [f64::NAN, -1e300] {
        s.scroll(f64::INFINITY);
        s.scroll(offset);
        assert_eq!(s.scroll_offset, 0.);
    }
}

#[test]
fn the_first_icon_starts_after_the_title() {
    let style = Style {
        size: p(100., 40.),
        ..Default::default()
    };
    assert_eq!(style.icon_frame(0, 40., p(80., 18.), 2.).x, 42.);
}

fn strip(width: f64, style: Style, labels: &[f64]) -> Layout {
    let mut layout = Layout::default();
    layout.set(
        Style {
            size: p(width, 40.),
            ..style
        },
        labels,
    );
    layout
}

fn widths(layout: &Layout) -> Vec<f64> {
    layout.slots(0.).map(|slot| slot.width).collect()
}

#[test]
fn separate_slots_share_the_width() {
    let layout = strip(306., Style::default(), &[20., 30., 40.]);
    assert_eq!(widths(&layout), [100., 100., 100.]);
}

#[test]
fn pressing_the_end_of_a_wide_title_does_not_pick_its_short_neighbour() {
    for rtl in [false, true] {
        let style = Style {
            overlapping: true,
            rtl,
            ..Default::default()
        };
        let mut s = Segments::default();
        s.layout = strip(180., style, &[120., 20.]);
        for (x, index) in [(125., 0), (140., 1), (158., 1)] {
            let point = p(if rtl { 180. - x } else { x }, 20.);
            assert!(s.press(point));
            assert_eq!(s.release(point).0.unwrap().index, index);
        }
    }
}

#[test]
fn overlapping_slots_step_back_by_the_overlap() {
    let style = Style {
        overlapping: true,
        ..Default::default()
    };
    let layout = strip(306., style, &[20., 30.]);
    let slots: Vec<_> = layout.slots(5.).collect();
    assert_eq!(slots.len(), 2);
    assert_eq!(
        (slots[0].x, slots[0].width, slots[1].x, slots[1].width),
        (0., 44., 36., 54.)
    );
    assert_eq!((slots[0].y, slots[0].height), (0., 40.));
    assert_eq!(layout.maximum, 0.);
}

#[test]
fn a_custom_strip_uses_its_own_sizes() {
    let style = Style {
        custom: Some(Compact {
            height: 28.,
            minimum: 50.,
            inset: 8.,
            selection: 2.,
            spring: 0.,
            font: 0.,
            rtl: false,
        }),
        ..Default::default()
    };
    let layout = strip(200., style, &[10.5, 60.]);
    assert_eq!(widths(&layout), [50., 76.]);
    assert_eq!(layout.style.height(), 28.);
    let slots = [frame(0., 3., 50., 34.), frame(50., 3., 76., 34.)];
    assert_eq!(layout.hit(60., &slots), Some(1));
    assert_eq!(layout.hit(200., &slots), None);
}

#[test]
fn no_titles_give_no_hit_and_no_press() {
    assert_eq!(strip(100., Style::default(), &[]).hit(10., &[]), None);
    assert!(!Segments::default().press(p(50., 20.)));
}

#[test]
fn slot_widths_follow_a_filled_glass_strip() {
    let shown = |labels: &[f64]| widths(&strip(300., Style::default(), labels));
    assert_eq!(shown(&[62., 62., 67.]), [98., 97., 99.]);
    assert_eq!(shown(&[168., 8., 28.]), [198., 38., 58.]);
    assert_eq!(shown(&[118., 8., 28.]), [150., 72., 72.]);
    assert_eq!(shown(&[118., 68., 28.]), [150., 100., 60.]);
    assert_eq!(shown(&[]), [0.; 0]);
    let mut s = Segments {
        layout: strip(300., Style::default(), &[58., 58., 58.]),
        ..Default::default()
    };
    assert_eq!(widths(&s.layout), [98., 98., 98.]);
    let slots = [
        frame(3., 3., 98., 34.),
        frame(101., 3., 98., 34.),
        frame(199., 3., 98., 34.),
    ];
    assert_eq!(s.layout.selection(0., 1.5), Some(frame(150., 3., 98., 34.)));
    assert_eq!(s.layout.slots(0.).collect::<Vec<_>>(), slots);
    assert!(s.press(p(150., 20.)));
    assert_eq!(s.drag(p(101., 20.)), Selection(0.5, false));
    assert_eq!(s.drag(p(400., 20.)), Selection(2., false));
    assert_eq!(s.release(p(400., 20.)).0.map(|pick| pick.index), Some(2));
}

#[test]
fn the_scroll_limit_follows_the_layout() {
    let wide = [200.; 3];
    let mut s = state(false, 100., 40.);
    let narrow = s.layout.style;
    let roomy = Style {
        size: p(306., 40.),
        ..narrow
    };
    s.layout.set(narrow, &wide);
    let limit = s.fit_viewport();
    assert!(limit > 0.);
    s.layout.set(roomy, &wide);
    assert_eq!(s.fit_viewport(), limit - 206.);
    s.layout.set(roomy, &[20., 30., 40.]);
    assert_eq!(s.fit_viewport(), 0.);
    s.layout.set(narrow, &wide);
    assert_eq!(s.fit_viewport(), limit);
    s.layout.set(narrow, &[]);
    assert_eq!(s.fit_viewport(), 0.);
}

#[test]
fn a_restart_without_a_selection_lays_the_strip_out_again() {
    let mut s = state(true, 306., 40.);
    s.follow(Some(1), true, None, 3);
    assert!(s.press(p(150., 20.)));
    assert_eq!(s.follow(Some(2), true, None, 3), (true, Relayout));
    assert!(!s.tracking());
    assert_eq!(s.cancel(), Change::None);
}

#[test]
fn a_spring_is_remembered_until_it_settles() {
    let mut s = regular();
    assert_eq!(s.select(1., true, 10., false).transition, Transition::Spring(0.4));
    assert_eq!((s.settles_at, s.position), (10.4, Some(1.)));
    assert_eq!(s.select(2., false, 10.1, false).transition, Transition::Immediate);
    assert_eq!(s.position, Some(2.));
}

#[test]
fn zero_width_adjacent_slots_do_not_produce_nan_position_during_drag() {
    assert_eq!(position(-5., &[frame(0., 0., 0., 30.), frame(0., 0., 0., 30.)]), 0.);
    assert_eq!(
        position(-5., &[frame(0., 0., 0., 30.), frame(0., 0., 0., 30.), frame(0., 0., 20., 30.)]),
        0.
    );
    assert_eq!(
        position(5., &[frame(0., 0., 0., 30.), frame(0., 0., 0., 30.), frame(0., 0., 20., 30.)]),
        1.5
    );
    assert_eq!(
        position(25., &[frame(20., 0., 0., 30.), frame(20., 0., 0., 30.), frame(0., 0., 20., 30.)]),
        0.
    );
    assert_eq!(
        position(0., &[frame(-f64::MAX, 0., 0., 30.), frame(f64::MAX, 0., 0., 30.)]),
        0.
    );
    assert_eq!(
        position(0., &[frame(40., 0., 20., 30.), frame(10., 0., 20., 30.), frame(80., 0., 20., 30.)]).to_bits(),
        0.0f64.to_bits()
    );
    let compact = Compact::read([30., 12., 0., 0., 0., 0.2, 0.]).unwrap();
    let style = Style {
        size: p(20., 30.),
        custom: Some(compact),
        ..Default::default()
    };
    let mut s = Segments::default();
    s.choice.index = Some(2);
    s.layout.set(style, &[0., 0., 20.]);
    assert!(s.press(p(10., 15.)));
    assert_eq!(s.drag(p(-5., 15.)), Selection(0., false));
    assert_eq!(s.release(p(-5., 15.)), (Some(Pick { index: 0, changed: true }), Selection(0., true)));
}
