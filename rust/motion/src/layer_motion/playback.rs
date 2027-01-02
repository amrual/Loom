use crate::number::unit;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    pub begin: f64,
    pub duration: f64,
    pub offset: f64,
    pub speed: f64,
    pub repeats: bool,
    pub discrete: bool,
    pub fills_before: bool,
    pub fills_after: bool,
}

impl Playback {
    pub fn new(begin: f64, duration: f64) -> Self {
        Self {
            begin,
            duration,
            offset: 0.0,
            speed: 1.0,
            repeats: false,
            discrete: false,
            fills_before: false,
            fills_after: false,
        }
    }

    pub fn is_playable(&self) -> bool {
        self.begin.is_finite()
            && self.duration.is_finite()
            && self.duration >= 0.0
            && self.offset.is_finite()
            && self.speed.is_finite()
            && self.speed >= 0.0
    }

    fn end(&self) -> f64 {
        self.begin + (self.duration - self.offset) / self.speed
    }

    pub fn transition_end(&self) -> Option<f64> {
        if self.repeats || self.speed <= 0.0 {
            return None;
        }
        Some(self.end())
    }

    pub fn has_ended(&self, now: f64) -> bool {
        !self.repeats && self.speed > 0.0 && now >= self.end().next_down().next_down()
    }

    pub fn is_running(&self, now: f64, count: usize) -> bool {
        self.speed > 0.0 && count > 1 && now >= self.begin && !self.has_ended(now)
    }

    pub fn next_event(&self, now: f64, count: usize, has_completion: bool) -> Option<f64> {
        if now < self.begin {
            return Some(self.begin);
        }
        if self.speed > 0.0 && !self.has_ended(now) && (has_completion || count < 2) {
            return self.transition_end();
        }
        None
    }

    pub fn sample(
        &self,
        now: f64,
        count: usize,
        sample: impl FnOnce(f64) -> Option<(usize, usize, f64)>,
    ) -> Option<(usize, usize, f64)> {
        let last = count.checked_sub(1)?;
        let first_sample = (0, 0, 0.0);
        let last_sample = (last, last, 0.0);
        if self.has_ended(now) {
            return self.fills_after.then_some(last_sample);
        }
        if now < self.begin {
            return self.fills_before.then_some(first_sample);
        }
        if self.duration <= 0.0 || self.duration.is_nan() {
            return None;
        }
        let turns = ((now - self.begin) * self.speed + self.offset) / self.duration;
        if !turns.is_finite() {
            return Some(if self.repeats { first_sample } else { last_sample });
        }
        let part = if self.repeats { turns - turns.floor() } else { unit(turns) };
        if self.discrete {
            let index = ((part * count as f64) as usize).min(last);
            return Some((index, index, 0.0));
        }
        if let Some((from, to, fraction)) = sample(part)
            && from < count
            && to < count
            && fraction.is_finite()
        {
            return Some((from, to, fraction));
        }
        Some(last_sample)
    }
}

#[cfg(test)]
mod tests {
    use super::Playback;

    fn linear(part: f64) -> Option<(usize, usize, f64)> {
        Some((0, 1, part))
    }

    #[test]
    fn begin_times_fill_and_speed() {
        let mut delayed = Playback::new(10.5, 1.0);
        delayed.fills_before = true;
        assert_eq!(delayed.sample(10.0, 2, |_| unreachable!()), Some((0, 0, 0.0)));
        for (now, expected) in [(10.5, 0.0), (11.0, 0.5), (11.4, 0.9)] {
            let (_, _, part) = delayed.sample(now, 2, linear).unwrap();
            assert!((part - expected).abs() < 1e-9);
        }
        assert_eq!(delayed.sample(11.5, 2, |_| unreachable!()), None);

        let mut fast = Playback::new(1.0, 1.0);
        fast.speed = 2.0;
        assert_eq!(fast.transition_end(), Some(1.5));
        assert_eq!(fast.sample(0.5, 2, linear), None);
        assert_eq!(fast.sample(1.25, 2, linear), Some((0, 1, 0.5)));
        assert_eq!(fast.sample(1.5, 2, linear), None);

        fast.speed = 0.0;
        fast.offset = 0.25;
        assert_eq!(fast.sample(1000.0, 2, linear), Some((0, 1, 0.25)));
        assert!(!fast.is_running(1000.0, 2));
        assert_eq!(fast.transition_end(), None);
        assert_eq!(fast.next_event(1000.0, 2, true), None);
    }

    #[test]
    fn delayed_and_repeating_events() {
        let delayed = Playback::new(10.5, 1.0);
        assert_eq!(
            [10.0, 10.4, 10.5, 11.4, 11.5].map(|now| delayed.is_running(now, 2)),
            [false, false, true, true, false],
        );
        assert_eq!(
            [10.0, 10.4, 10.5, 11.4, 11.5].map(|now| delayed.next_event(now, 2, true)),
            [Some(10.5), Some(10.5), Some(11.5), Some(11.5), None],
        );
        assert_eq!(delayed.next_event(10.6, 2, false), None);
        assert_eq!(delayed.next_event(10.6, 1, false), Some(11.5));
        assert!(!delayed.is_running(10.6, 1));

        let looped = Playback { repeats: true, offset: -0.5, ..Playback::new(20.0, 1.0) };
        assert_eq!(looped.next_event(10.0, 2, false), Some(20.0));
        assert_eq!(looped.next_event(25.0, 2, true), None);
        assert_eq!(looped.transition_end(), None);
        assert_eq!(looped.sample(20.25, 2, linear), Some((0, 1, 0.75)));
        assert_eq!(looped.sample(20.5, 2, linear), Some((0, 1, 0.0)));
    }

    #[test]
    fn instant_and_invalid_playback() {
        let mut instant = Playback::new(1.0, 0.0);
        instant.fills_after = true;
        assert!(instant.is_playable());
        assert_eq!(instant.transition_end(), Some(1.0));
        assert!(instant.has_ended(1.0_f64.next_down().next_down()));
        assert!(!instant.has_ended(1.0_f64.next_down().next_down().next_down()));
        assert_eq!(instant.sample(2.0, 2, |_| unreachable!()), Some((1, 1, 0.0)));
        assert_eq!(instant.sample(2.0, 0, |_| unreachable!()), None);
        assert_eq!(instant.next_event(1.0, 2, true), None);

        for invalid in [
            Playback::new(f64::NAN, 1.0),
            Playback::new(0.0, f64::INFINITY),
            Playback::new(0.0, f64::NAN),
            Playback::new(0.0, -1.0),
            Playback { offset: f64::NEG_INFINITY, ..instant },
            Playback { speed: f64::NAN, ..instant },
            Playback { speed: -1.0, ..instant },
        ] {
            assert!(!invalid.is_playable(), "{invalid:?}");
        }
    }

    #[test]
    fn extreme_times_stay_within_values() {
        let extremes = [1e-310, f64::from_bits(1), 1.0, 1e300, f64::MAX];
        for duration in extremes {
            for speed in extremes.into_iter().chain([0.0]) {
                for offset in [0.0, -f64::MAX, f64::MAX] {
                    for (repeats, discrete) in [(true, true), (true, false), (false, true), (false, false)] {
                        let run = Playback {
                            speed,
                            offset,
                            repeats,
                            discrete,
                            fills_after: true,
                            ..Playback::new(0.0, duration)
                        };
                        assert!(run.is_playable());
                        for now in [0.0, 0.5, 1e9, f64::MAX] {
                            let (from, to, part) = run.sample(now, 3, |part| Some((0, 2, part))).unwrap();
                            assert!(from < 3 && to < 3 && (0.0..=1.0).contains(&part), "{run:?} at {now}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn discrete_and_invalid_samples_hold_a_value() {
        let mut run = Playback { repeats: true, discrete: true, ..Playback::new(0.0, 1e-310) };
        assert_eq!(run.sample(1.0, 2, |_| unreachable!()), Some((0, 0, 0.0)));
        run.repeats = false;
        run.speed = 0.0;
        run.offset = -f64::MAX;
        assert_eq!(run.sample(1.0, 2, |_| unreachable!()), Some((1, 1, 0.0)));

        run.duration = 2.0;
        run.offset = 1.0;
        assert_eq!(run.sample(1.0, 3, |_| unreachable!()), Some((1, 1, 0.0)));
        run.offset = 2.0;
        assert_eq!(run.sample(1.0, 3, |_| unreachable!()), Some((2, 2, 0.0)));

        let run = Playback::new(0.0, 2.0);
        for invalid in
            [None, Some((0, 1, f64::NAN)), Some((0, 1, f64::INFINITY)), Some((0, 7, 0.5)), Some((usize::MAX, 1, 0.5))]
        {
            assert_eq!(run.sample(1.0, 2, |_| invalid), Some((1, 1, 0.0)));
        }
        assert_eq!(run.sample(1.0, 2, |_| Some((0, 1, 1.2))), Some((0, 1, 1.2)));
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Presentation {
    pub model: [f64; 6],
    pub shown: [f64; 6],
    pub from: [f64; 4],
    pub to: [f64; 4],
    pub time: f64,
    pub inherited: f64,
    pub begin: f64,
    pub duration: f64,
    pub speed: f64,
    pub offset: f64,
    pub repeats: f64,
    pub repeat_duration: f64,
    pub fraction: f64,
    pub count: usize,
    pub lower: usize,
    pub upper: usize,
    pub property: u8,
    pub grouped: bool,
    pub reverses: bool,
    pub removes: bool,
    pub before: bool,
    pub after: bool,
    pub discrete: bool,
    pub additive: bool,
    pub has_from: bool,
    pub has_to: bool,
    pub active: bool,
    pub segment: bool,
}

impl Presentation {
    fn active_time(&self) -> Option<f64> {
        let duration = self.duration;
        if !(duration > 0.) { return None }
        let elapsed = if self.begin == 0. && !self.grouped { 0. } else { self.time - self.begin };
        let mut time = elapsed * self.speed + self.offset;
        let cycle = if self.reverses { duration * 2. } else { duration };
        let repeats = if self.repeat_duration > 0. { self.repeat_duration / cycle } else { self.repeats.max(1.) };
        let total = cycle * repeats;
        if time < 0. {
            if !self.before { return None }
            time = 0.;
        }
        if time >= total {
            if (!self.grouped && self.removes) || !(self.after || self.grouped && time <= total) { return None }
            return Some(if self.reverses { 0. } else { duration });
        }
        let within = time % cycle;
        Some(if self.reverses && within > duration { cycle - within } else { crate::number::min(within, duration) })
    }

    fn select(&mut self, times: &[f64]) {
        let end = self.count - 1;
        let key = |i: usize| if times.is_empty() { i as f64 / end as f64 } else { times[i] };
        let p = self.fraction;
        self.fraction = 0.;
        if end == 0 || p <= key(0) {
            self.lower = 0;
            self.upper = 0;
        } else if p >= key(end) {
            self.lower = end;
            self.upper = end;
        } else {
            self.upper = (1..end).find(|&i| !(p >= key(i))).unwrap_or(end);
            self.lower = self.upper - 1;
            if !self.discrete {
                let start = key(self.lower);
                let span = key(self.upper) - start;
                self.fraction = if span > 0. { (p - start) / span } else { 1. };
            }
        }
        self.segment = true;
    }

    pub fn sample(&mut self, kind: u32, points: [f64; 4], times: &[f64]) {
        let ease = |p| if kind == 6 { crate::bezier(points, p) } else { p };
        if self.segment {
            if self.lower != self.upper { self.fraction = ease(self.fraction); }
        } else {
            self.active = false;
            if !(self.duration > 0.) { self.duration = self.inherited; }
            let Some(time) = self.active_time() else { return };
            if !times.is_empty() && times.len() != self.count { return }
            self.active = true;
            self.fraction = if kind == 7 {
                let [mass, stiffness, damping, velocity] = points;
                if mass > 0. && stiffness > 0. {
                    let omega = (stiffness / mass).sqrt();
                    let ratio = damping / (2. * (mass * stiffness).sqrt());
                    let (remaining, impulse) = crate::curve::spring_response(omega, ratio, time);
                    1. - (remaining - velocity * impulse)
                } else { 1. }
            } else {
                ease(unit(time / self.duration))
            };
            if self.property == 0 {
                self.time = if kind == 6 { self.fraction * self.duration } else { time };
                return;
            }
            if self.count > 0 {
                self.select(times);
                return;
            }
        }
        let (first, width) = match self.property {
            1 => (0, 2),
            2 => (0, 1),
            3 => (1, 1),
            4 => (2, 4),
            5 => (2, 2),
            6..=9 => (self.property as usize - 4, 1),
            _ => return,
        };
        for i in 0..width {
            let index = first + i;
            let default = if self.additive { 0. } else { self.model[index] };
            let from = if self.has_from { self.from[i] } else { default };
            let to = if self.has_to { self.to[i] } else { default };
            let value = from + (to - from) * self.fraction;
            self.shown[index] = if self.additive { self.shown[index] + value } else { value };
        }
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::Presentation;

    fn animation(time: f64) -> Presentation {
        Presentation { time, begin: 1., duration: 2., speed: 1., removes: true, ..Default::default() }
    }

    #[test]
    fn presentation_respects_fills_group_boundaries_and_reversed_cycles() {
        let mut step = animation(0.);
        assert_eq!(step.active_time(), None);
        step.before = true;
        assert_eq!(step.active_time(), Some(0.));
        step.time = 3.;
        step.after = true;
        assert_eq!(step.active_time(), None);
        step.removes = false;
        assert_eq!(step.active_time(), Some(2.));
        step.reverses = true;
        step.repeats = 2.;
        step.time = 8.;
        assert_eq!(step.active_time(), Some(1.));
        step.repeat_duration = 5.;
        assert_eq!(step.active_time(), Some(0.));
        step = Presentation { duration: 0., inherited: 2., grouped: true, ..animation(3.) };
        step.sample(0, [0.; 4], &[]);
        assert!(step.active);
        assert_eq!(step.time, 2.);
        step.time = 3.1;
        step.sample(0, [0.; 4], &[]);
        assert!(!step.active);
    }

    #[test]
    fn presentation_samples_key_times_discrete_steps_and_segment_curves() {
        let mut step = Presentation { property: 3, count: 3, ..animation(2.) };
        step.sample(0, [0.; 4], &[0., 0.25]);
        assert!(!step.active);
        step.sample(0, [0.; 4], &[0., 0.25, 1.]);
        assert_eq!((step.lower, step.upper, step.fraction), (1, 2, 1. / 3.));
        step.has_to = true;
        step.to[0] = 30.;
        step.sample(6, [0., 0., 0.58, 1.], &[]);
        assert!(step.shown[1] > 10.);
        step.segment = false;
        step.discrete = true;
        step.sample(0, [0.; 4], &[]);
        assert_eq!((step.lower, step.upper, step.fraction), (1, 2, 0.));
    }

    #[test]
    fn presentation_blends_model_defaults_and_additive_bounds() {
        let mut step = Presentation {
            model: [10., 20., 30., 40., 50., 60.],
            from: [2., 4., 6., 8.], has_from: true, property: 4, ..animation(2.)
        };
        step.sample(0, [0.; 4], &[]);
        assert_eq!(step.shown, [0., 0., 16., 22., 28., 34.]);
        step.additive = true;
        step.sample(0, [0.; 4], &[]);
        assert_eq!(step.shown, [0., 0., 17., 24., 31., 38.]);
        step.property = 9;
        step.sample(7, [1., 100., 20., 2.], &[]);
        assert!((step.shown[5] - (38. + 18. * (-10_f64).exp())).abs() < 1e-12);
    }
}
