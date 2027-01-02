use super::{guard, lend_written};
use crate::{
    find, keep,
    pixels::cache::{Book, Change, Picture, Policy, Probe},
};
use std::sync::Mutex;

impl super::Number for Probe {}

#[repr(C)]
pub struct Storage {
    index: u64,
    policy: Policy,
    automatic: bool,
}

fn with_book<R: Default>(id: u64, work: impl FnOnce(&mut Book) -> R) -> R {
    if id == 0 { return R::default(); }
    find::<Mutex<Book>>(id)
        .and_then(|held| held.lock().ok().map(|mut book| work(&mut book)))
        .unwrap_or_default()
}

fn keeps_timer(scheduled: f64, target: f64) -> bool {
    scheduled.is_finite() && scheduled <= target + 0.05
}

control_calls! {
    fn loom_image_expired(id:u64, now:f64, pressure:bool, finishing:bool, probes:*mut Probe, count:usize) -> Change = Change::default(),
        with_book(id, |book| {
            if count != book.capacity() { return book.totals(); }
            lend_written(probes, count, |probes| match probes {
                Some(probes) => book.sweep(now, pressure, finishing, probes),
                None => book.totals(),
            })
        });
    fn loom_image_due(id:u64, key:isize, touch:bool, now:f64) -> usize = 0,
        with_book(id, |book| book.lookup(key, touch.then_some(now)).map_or(0, |slot| slot + 1));
    fn loom_image_keeps_timer(storage:&mut Storage, key:isize, picture:Picture, restoring:bool, now:f64, wall:f64, scheduled:f64, removed:*mut usize, capacity:usize) -> Change = Change::default(),
        {
            if storage.index == 0 {
                if picture.image == 0 || restoring || removed.is_null() || capacity == 0 {
                    return Change::default();
                }
                let policy = storage.policy.resolved(storage.automatic);
                storage.index = keep(|_| 0, || Some(Mutex::new(Book::new(policy)))).id;
            }
            with_book(storage.index, |book| {
                if capacity < book.capacity() { return book.totals(); }
                lend_written(removed, capacity, |slots| {
                    let Some(slots) = slots else { return book.totals() };
                    let mut removed = 0;
                    let slot = book.write(key, picture, restoring, now, |slot| {
                        slots[removed] = slot;
                        removed += 1;
                    });
                    let delay = book.first_delay();
                    Change {
                        removed,
                        slot: slot.map_or(0, |slot| slot + 1),
                        delay,
                        keep_timer: keeps_timer(scheduled, wall + delay),
                        ..book.totals()
                    }
                })
            })
        };
    fn loom_image_scope_exit(id:u64, scope:isize, image:usize, now:f64, removed:*mut usize, capacity:usize) -> Change = Change::default(),
        with_book(id, |book| {
            if image != 0 {
                return Change { found: book.attach(image, scope, now), ..book.totals() };
            }
            if capacity < book.capacity() { return book.totals(); }
            lend_written(removed, capacity, |slots| {
                let Some(slots) = slots else { return book.totals() };
                let mut removed = 0;
                let orphaned = book.close(scope, now, |slot| {
                    slots[removed] = slot;
                    removed += 1;
                });
                Change { removed, orphaned, ..book.totals() }
            })
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loom_bridge_free;

    fn limit(bytes: isize) -> isize {
        Policy { bytes, ..Policy::default() }.resolved(true).volatile
    }

    #[test]
    fn the_default_volatile_budget_saturates_and_timer_tolerance_includes_the_boundary() {
        assert_eq!(limit(100), 400);
        assert_eq!(limit(isize::MAX), isize::MAX);
        assert_eq!(limit(isize::MAX / 4), isize::MAX / 4 * 4);
        assert!(keeps_timer(10.05, 10.));
        assert!(!keeps_timer(10.06, 10.));
        assert!(!keeps_timer(f64::INFINITY, 10.));
    }

    #[test]
    fn the_volatile_limit_defaults_to_four_times_the_byte_limit_without_overflow() {
        assert_eq!(limit(100), 400);
        assert_eq!(limit(0), 0);
        assert_eq!(limit(isize::MAX), isize::MAX);
        assert_eq!(limit(isize::MAX / 4), isize::MAX / 4 * 4);
    }

    #[test]
    fn an_armed_timer_stays_unless_the_new_deadline_is_clearly_earlier() {
        assert!(!keeps_timer(f64::INFINITY, 10.));
        assert!(keeps_timer(10., 10.));
        assert!(keeps_timer(5., 10.));
        assert!(keeps_timer(10.04, 10.));
        assert!(!keeps_timer(10.06, 10.));
    }

    #[test]
    fn independent_caches_own_their_keys_and_never_exceed_the_slot_buffer() {
        let policy = Policy {
            count: 1,
            bytes: 100,
            volatile: 7,
            idle: 60.,
            grace: 0.,
            park_after: 30.,
            sweep: 5.,
        };
        let mut a = Storage { index: 0, policy, automatic: false };
        let mut b = Storage { index: 0, policy, automatic: true };
        let mut released = [78, 79, 80];
        let picture = Picture {
            image: 4,
            cost: 8,
            sample: false,
        };
        assert_eq!(loom_image_due(a.index, isize::MIN, true, 2.), 0);
        let empty = Picture { image: 0, ..picture };
        loom_image_keeps_timer(&mut a, 0, empty, false, 1., 9., 39.05, released.as_mut_ptr(), 1);
        assert_eq!(a.index, 0);
        let change = loom_image_keeps_timer(
            &mut a,
            isize::MIN,
            picture,
            false,
            1.,
            9.,
            39.05,
            released.as_mut_ptr(),
            1,
        );
        assert_eq!((change.count, change.slot, change.delay), (1, 1, 30.));
        assert!(change.keep_timer);
        loom_image_keeps_timer(&mut b, 2, picture, false, 1., 9., 39.05, released.as_mut_ptr(), 1);
        assert_ne!(a.index, b.index);
        let budget = |id| with_book(id, |book| book.volatile_limit());
        assert_eq!((budget(a.index), budget(b.index)), (7, 400));
        assert_eq!(loom_image_due(a.index, isize::MIN, true, 2.), 1);
        assert_eq!(loom_image_due(b.index, isize::MIN, true, 2.), 0);
        assert!(loom_image_scope_exit(a.index, 3, 4, 3., std::ptr::null_mut(), 0).found);
        let refused =
            loom_image_keeps_timer(&mut a, 1, picture, false, 4., 0., 0., std::ptr::null_mut(), 0);
        assert_eq!(refused.count, 1);
        assert_eq!(loom_image_due(a.index, 1, false, 0.), 0);
        let closed = loom_image_scope_exit(a.index, 3, 0, 4., released.as_mut_ptr(), 1);
        assert_eq!((closed.count, closed.removed), (0, 1));
        assert_eq!(released, [0, 79, 80]);
        assert!(loom_bridge_free(a.index));
        assert!(loom_bridge_free(b.index));
        assert_eq!(loom_image_due(a.index, isize::MIN, true, 3.), 0);
    }
}
