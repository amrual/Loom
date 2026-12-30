use super::*;
use Action::*;
use Key::*;
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn f(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}
#[test]
fn arrows_walk_tokens_and_return_to_text() {
    for (key, selected, n, out) in [
        (Left, None, 3, Select(Some(2))),
        (Left, Some(2), 3, Select(Some(1))),
        (Left, Some(0), 3, Select(Some(0))),
        (Left, None, 0, Keep),
        (Right, Some(1), 3, Select(Some(2))),
        (Right, Some(2), 3, Edit),
    ] {
        assert_eq!(step(Some(key), true, 0..0, selected, n, false), (out, true));
    }
    assert_eq!(step(Some(Right), true, 0..0, None, 3, false), (Keep, false));
}
#[test]
fn backspace_selects_before_removing() {
    let back = |selection, n, remove| step(Some(Backspace), true, 0..0, selection, n, remove);
    assert_eq!(back(None, 2, false), (Select(Some(1)), true));
    assert_eq!(back(Some(1), 2, false), (Remove(1), true));
    assert_eq!(back(None, 0, true), (RemoveAtStart, true));
    assert!(!back(None, 0, false).1);
    assert_eq!(after_removing(0, 2), Select(Some(0)));
    assert_eq!(after_removing(2, 2), Edit);
    assert_eq!(after_removing(3, 2), Select(Some(1)));
    assert_eq!(after_removing(1, 0), Edit);
}
#[test]
fn text_takes_precedence() {
    assert_eq!(
        step(Some(Backspace), true, 0..3, Some(1), 2, false),
        (Select(None), false)
    );
    assert_eq!(
        step(Some(Left), true, 2..2, Some(1), 2, false),
        (Keep, false)
    );
    assert!(!step(None, true, 0..0, Some(1), 2, false).1);
}
#[test]
fn disabled_and_newline_swallow_key() {
    for k in [Some(Left), Some(Right), Some(Backspace), None] {
        assert_eq!(step(k, false, 1..2, Some(0), 2, true), (Keep, true));
    }
    assert_eq!(
        step(Some(Newline), true, 4..6, None, 0, false),
        (Keep, true)
    );
}
#[test]
fn follows_moving_end() {
    let mut c = Caret::default();
    assert_eq!(c.character(4..7, true, 10), 3..4);
    c.moved(Some(4..6), 4..7);
    assert_eq!(c.character(4..7, true, 10), 6..7);
    c.moved(Some(4..7), 3..7);
    assert_eq!(c.character(3..7, true, 10), 2..3);
    c.moved(None, 3..7);
    assert_eq!(c.forward, Caret::default().forward);
}
#[test]
fn empty_or_unfocused_shows_start() {
    let c = Caret::default();
    assert_eq!(c.character(8..8, false, 10), 0..1);
    assert_eq!(c.character(0..0, true, 0), 0..0);
}
#[test]
fn line_is_at_least_field_width() {
    assert_eq!(Caret::line_width(20.2, 100., 5.), 100.);
    assert_eq!(Caret::line_width(120.2, 100., 5.), 131.);
}
#[test]
fn caret_moves_only_as_far_as_needed() {
    let offset = |x, v, w| Caret::offset(f(x, 0., 10., 16.), 5., v, 100., w);
    for (x, v, expected) in [
        (50., 0., 0.),
        (120., 0., 35.),
        (120., 60., 60.),
        (40., 60., 35.),
        (0., 60., 0.),
        (290., 0., 200.),
    ] {
        assert_eq!(offset(x, v, 300.), expected);
    }
    assert_eq!(offset(20., 0., 100.), 0.);
}
fn find(x: f64, y: f64, ids: &[u64]) -> Option<Hit> {
    hit(
        p(x, y),
        ids,
        |id| {
            f(
                match id {
                    1 => 70.,
                    2 => 30.,
                    _ => 5.,
                },
                4.,
                60.,
                22.,
            )
        },
        |_| f(39., 4., 13., 13.),
        true,
        |_| true,
    )
}
fn at(x: f64) -> Option<Hit> {
    find(x, 15., &[0, 1])
}
#[test]
fn hit_names_token_and_clear_button() {
    assert_eq!(
        at(10.),
        Some(Hit {
            token: 0,
            clear: false
        })
    );
    assert!(at(50.).unwrap().clear);
    assert_eq!(
        at(115.),
        Some(Hit {
            token: 1,
            clear: true
        })
    );
    assert!(at(67.).is_none());
    assert!(find(10., 27., &[0, 1]).is_none());
}
#[test]
fn active_tokens_use_absolute_clear_frames() {
    let hit = |active: fn(u64) -> bool| {
        hit(
            p(20., 15.),
            &[1, 2],
            |_| f(10., 4., 60., 22.),
            |i| f(if i == 1 { 14. } else { 49. }, 8., 13., 13.),
            false,
            active,
        )
    };
    assert_eq!(
        hit(|_| true),
        Some(Hit {
            token: 2,
            clear: false
        })
    );
    assert_eq!(
        hit(|i| i == 1),
        Some(Hit {
            token: 1,
            clear: true
        })
    );
    assert_eq!(hit(|_| false), None);
}
#[test]
fn topmost_moving_token_wins() {
    assert_eq!(find(40., 15., &[0, 2]).unwrap().token, 2);
    assert_eq!(find(20., 15., &[0, 2]).unwrap().token, 0);
}
#[test]
fn chip_frames_at_three_image_scales() {
    for scale in [1., 1.5, 2.] {
        let clear = p(26. / scale, 26. / scale);
        for rasterized in [true, false] {
            let item = chip(p(40., 18.), clear, rasterized);
            assert_eq!(item.size, p(74., 22.));
            assert_eq!(item.title, f(9., if rasterized { 1. } else { 2. }, 40., 18.));
            let y = (22. - clear.y) / 2.;
            let expected = if rasterized { y.round() } else { y };
            assert_eq!(item.clear, f(66. - clear.x, expected, clear.x, clear.y));
        }
    }
}

#[test]
fn measuring_stops_at_the_height_limit_and_the_editor_is_inset() {
    for s in [1., 1.5, 2.] {
        for widths in [vec![], vec![60., 90., 120., 200.], vec![300.; 120]] {
            let widths: Vec<_> = widths.into_iter().map(|w| w / s).collect();
            assert_eq!(flow(&widths, 340., false).height.min(108.), flow(&widths, 340., true).height.min(108.));
        }
    }
    assert_eq!(editor(p(5., 4.), 340.), (f(5., 7., 330., 16.), p(11., 7.)));
    assert_eq!(editor(p(210., 30.), 340.), (f(210., 33., 125., 16.), p(216., 33.)));
}
#[test]
fn keys_and_the_caret_use_the_same_indices() {
    assert_eq!(step(Some(Left), true, 0..0, None, 2, false), (Select(Some(1)), true));
    assert_eq!(after_removing(1, 1), Edit);
    let mut caret = Caret::default();
    caret.moved(Some(0..0), 0..3);
    assert_eq!(caret.character(0..3, true, 3), 2..3);
    assert_eq!(step(Some(Backspace), true, 0..3, Some(1), 2, false), (Select(None), false));
}
#[test]
fn a_failed_token_keeps_its_color_when_selected() {
    let inks = [(false, false), (true, false), (false, true), (true, true)].map(|(selected, failed)| Ink::new(selected, failed));
    assert_eq!(inks, [Ink::Accent, Ink::AccentSelected, Ink::Failed, Ink::FailedSelected]);
    assert!((Ink::lighter(0.25) - 0.35).abs() <= 1e-12);
    assert_eq!(Ink::lighter(0.95), 1.);
}
