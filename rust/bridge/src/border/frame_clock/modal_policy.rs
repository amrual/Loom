use super::{
    Frame, LandingPlace, Point, Rect, Style, loom_modal_advance, loom_modal_end, loom_modal_player, loom_modal_redirect,
};

#[test]
fn only_the_animation_in_play_ends_an_opening_and_only_an_opening_is_retargeted() {
    let control = Rect::new(10., 20., 40., 30.);
    let modal = Rect::new(100., 50., 300., 400.);
    let next = Rect::new(110., 70., 280., 360.);
    let mut frames = [Frame::default(); 256];
    let open = |opening, modal: Rect, frames: &mut [Frame]| {
        let style = Style { radius: 18., control_radius: 8., border: 1., alpha: 1., shadow: 0.26, corners: 15, has_control: true };
        let landing =
            LandingPlace { frame: Rect::ZERO, viewport: Rect::ZERO, origin: Point::default(), unit: Point::default(), live: false };
        loom_modal_player(style, control, modal, opening, modal, false, modal.size, Point::default(), landing, false, true, 1.,
                          frames.as_mut_ptr(), frames.len())
    };
    let redirect = |id, to: Rect, frames: &mut [Frame]| {
        loom_modal_redirect(id, to, to.size, 0.1, 1., 0.26, frames.as_mut_ptr(), frames.len())
    };
    assert_ne!(open(true, Rect::ZERO, &mut frames).answer.state, 0);
    let closing = open(false, modal, &mut frames).answer;
    assert_eq!(closing.state, 0);
    assert_eq!(redirect(closing.id, next, &mut frames).count, 0);
    let opened = open(true, modal, &mut frames);
    let (player, first) = (opened.answer.id, opened.track);
    assert!(first.count > 2 && first.duration > 0.);
    assert_eq!((frames[0].rect, frames[first.count - 1].rect, frames[first.count].valid), (control, modal, false));
    let mut short = vec![Frame::default(); first.count - 1];
    let fitted = open(true, modal, &mut short);
    assert_eq!((fitted.track.count, fitted.track.duration), (first.count - 1, first.duration));
    assert_eq!((short[0].rect, short[first.count - 2].rect, short[first.count - 2].fraction), (control, modal, 1.));
    assert_eq!(redirect(player, modal, &mut frames).count, 0);
    let second = redirect(player, next, &mut frames);
    assert!(second.count > 0);
    assert_eq!((frames[0].valid, frames[second.count - 1].valid, frames[second.count].valid), (true, true, false));
    assert_eq!(frames[second.count - 1].rect, next);
    let stale = loom_modal_end(player, first.generation, false);
    assert!(stale.outdated && !stale.restore);
    let ended = loom_modal_end(player, second.generation, false);
    assert!(!ended.outdated && ended.restore && ended.show && ended.remove);
    assert_eq!(redirect(player, modal, &mut frames).count, 0);
    assert!(!loom_modal_end(player, 0, true).restore);
    for id in [closing.id, player, fitted.answer.id] {
        crate::loom_bridge_free(id);
    }
}

#[test]
fn a_flight_that_ended_or_was_cancelled_has_nothing_to_show_on_a_tick() {
    let control = Rect::new(10., 20., 40., 30.);
    let modal = Rect::new(100., 50., 300., 400.);
    let open = || {
        let style = Style { radius: 18., control_radius: 8., border: 1., alpha: 1., shadow: 0.26, corners: 15, has_control: true };
        let landing =
            LandingPlace { frame: Rect::ZERO, viewport: Rect::ZERO, origin: Point::default(), unit: Point::default(), live: false };
        let mut frames = [Frame::default(); 256];
        loom_modal_player(style, control, modal, true, modal, false, modal.size, Point::default(), landing, false, false, 1.,
                          frames.as_mut_ptr(), frames.len())
    };
    let tick = |id, time| loom_modal_advance(id, time, 0.26);
    let flight = open();
    let (id, duration) = (flight.answer.id, flight.track.duration);
    assert_eq!(flight.answer.state, 0);
    let first = tick(id, 10.);
    assert!(first.frame.valid && !first.completed);
    let middle = tick(id, 10. + duration / 4.);
    assert!(middle.frame.rect != first.frame.rect && !middle.completed);
    let still = tick(id, 10. + duration / 4.);
    assert_eq!((still.frame.rect, still.frame.fraction, still.completed), (middle.frame.rect, middle.frame.fraction, false));
    let last = tick(id, 10. + duration * 2.);
    assert!(last.completed && last.finish.restore && last.frame.rect == modal);
    for time in [10. + duration * 2., 10. + duration * 3.] {
        let after = tick(id, time);
        assert!(!after.frame.valid && !after.completed && !after.finish.restore);
    }
    let cancelled = open().answer.id;
    assert!(tick(cancelled, 20.).frame.valid);
    assert!(loom_modal_end(cancelled, 0, true).restore);
    let after = tick(cancelled, 20. + duration / 4.);
    assert!(!after.frame.valid && !after.completed && !after.finish.restore);
    for id in [id, cancelled] {
        crate::loom_bridge_free(id);
    }
}
