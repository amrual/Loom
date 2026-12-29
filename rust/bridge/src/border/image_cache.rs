use super::{guard, lend_written};
use crate::pixels::cache::{self, Policy};

control_calls! {
    fn loom_image_volatile_limit(bytes:isize) -> isize = 0, bytes.saturating_mul(4);
    fn loom_image_over_limit(policy:Policy, count:isize, cost:isize, parked:isize) -> bool = true, policy.over_limit(count,cost,parked);
    fn loom_image_evictable(policy:Policy, resident:bool, count:isize, cost:isize, parked:isize) -> bool = false,
        policy.evictable(resident, count, cost, parked);
    fn loom_image_evicts(orphaned:bool, used:f64, other_orphaned:bool, other_used:f64) -> bool = false,
        cache::evicts(orphaned,used,other_orphaned,other_used);
    fn loom_image_expired(policy:Policy, used:f64, orphaned:bool, closed:f64, now:f64) -> bool = false,
        policy.expired(used,orphaned.then_some(closed),now);
    fn loom_image_can_park(policy:Policy, sample:bool, rejected:bool) -> bool = false, policy.can_park(sample,rejected);
    fn loom_image_idle(policy:Policy, used:f64, now:f64) -> bool = false, policy.idle(used,now);
    fn loom_image_due(policy:Policy, earliest:f64, used:f64, orphaned:bool, closed:f64, purged:bool, parks:bool, now:f64) -> f64 = 0.,
        policy.due(earliest,used,orphaned.then_some(closed),purged,parks,now);
    fn loom_image_delay(policy:Policy, due:f64) -> f64 = due, policy.delay(due);
    fn loom_image_keeps_timer(scheduled:bool, time:f64, target:f64) -> bool = false, scheduled && time <= target + 0.05;
    fn loom_image_scope_exit(policy:Policy, remaining:isize) -> u8 = 0, policy.exit(remaining);
    fn loom_image_regions(lengths:*mut isize, count:usize, limit:isize) -> usize = 0,
        lend_written(lengths,count,|values| values.map_or(0,|values| cache::regions(values,limit)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_volatile_budget_saturates_and_timer_tolerance_includes_the_boundary() {
        assert_eq!(loom_image_volatile_limit(100), 400);
        assert_eq!(loom_image_volatile_limit(isize::MAX), isize::MAX);
        assert_eq!(
            loom_image_volatile_limit(isize::MAX / 4),
            isize::MAX / 4 * 4
        );
        assert!(loom_image_keeps_timer(true, 10.05, 10.));
        assert!(!loom_image_keeps_timer(true, 10.06, 10.));
        assert!(!loom_image_keeps_timer(false, 0., 10.));
    }

    #[test]
    fn an_armed_timer_stays_unless_the_new_deadline_is_clearly_earlier() {
        assert!(!loom_image_keeps_timer(false, 0., 10.));
        assert!(loom_image_keeps_timer(true, 10., 10.));
        assert!(loom_image_keeps_timer(true, 5., 10.));
        assert!(loom_image_keeps_timer(true, 10.04, 10.));
        assert!(!loom_image_keeps_timer(true, 10.06, 10.));
    }

    #[test]
    fn regions_write_only_the_provided_slice() {
        let mut data = [4, 7, 3, 1, 97];
        let n = loom_image_regions(data.as_mut_ptr(), 4, 10);
        assert_eq!(&data[..n], &[1, 3, 4]);
        assert_eq!(data[4], 97);
        assert_eq!(loom_image_regions(std::ptr::null_mut(), 0, 10), 0);
    }
}
