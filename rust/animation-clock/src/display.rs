use crate::swift::{max, min};

pub fn interval(limit: f64) -> f64 {
    if limit.is_finite() && limit > 0. {
        1. / limit
    } else {
        0.
    }
}

pub fn ticks(interval: f64, rate: f64) -> f64 {
    rate / max(1., (rate * interval * 0.9 - 1e-9).ceil())
}

pub fn rate(intervals: &[f64], top: f64) -> f64 {
    if !top.is_finite() || top <= 0. {
        return 60.;
    }
    if intervals.is_empty() || intervals.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return top;
    }
    let wanted: Vec<_> = intervals.iter().map(|&v| ticks(v, top)).collect();
    let fastest = wanted.iter().copied().fold(0., max);
    if !fastest.is_finite() || fastest <= 0. {
        return top;
    }
    let limit = (top / fastest).ceil().clamp(1., 4096.) as u32;
    for divisor in (2..=limit).rev() {
        let rate = top / f64::from(divisor);
        if intervals
            .iter()
            .zip(&wanted)
            .all(|(&interval, &needed)| ticks(interval, rate) >= needed - 1e-9)
        {
            return rate;
        }
    }
    top
}

pub fn model_time(host: f64, frame: f64) -> f64 {
    if frame > 0. && (host - frame).abs() < 0.25 {
        frame
    } else {
        host
    }
}

pub fn due(last: f64, interval: f64, now: f64, elapsed: bool) -> bool {
    if last > 0. {
        (interval <= 0. || now - last >= interval * 0.9) && (!elapsed || now > last)
    } else {
        true
    }
}

pub fn duration(last: f64, interval: f64, now: f64, vsync: f64, period: f64, elapsed: bool) -> f64 {
    if elapsed && last > 0. {
        min(now - last, interval + 0.1)
    } else if interval > 0. {
        interval
    } else if elapsed && vsync > 0. {
        vsync
    } else {
        period
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Window {
    pub rate: isize,
    pub refresh: f64,
    pub period: f64,
    pub beat: f64,
    pub target: f64,
    pub stepped: f64,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            rate: 60,
            refresh: 0.,
            period: 1. / 60.,
            beat: f64::NEG_INFINITY,
            target: f64::NEG_INFINITY,
            stepped: 0.,
        }
    }
}

impl Window {
    pub const PATIENCE: f64 = 0.09;
    pub const SOON: f64 = 0.02;

    pub fn refresh(mut self, period: f64) -> Self {
        let rate = (1. / period).round();
        if period > 0. && period.is_finite() && rate < isize::MAX as f64 {
            self.rate = (rate as isize).max(1);
            self.refresh = period;
            self.period = period;
        } else {
            self.refresh = 0.;
            self.period = 1. / self.rate as f64;
        }
        self
    }

    fn even(self, time: f64) -> f64 {
        let elapsed = time - self.beat;
        if !(elapsed < 1.) {
            return time;
        }
        let next =
            self.beat + max(1., (elapsed / self.period + 0.2).round()) * self.period * (1. + 1e-6);
        let late = time - next;
        let even = if late > 0. {
            next + late * 0.2
        } else if late < self.period * -0.4 {
            next - self.period * 0.08
        } else {
            next
        };
        if even - time < self.period {
            even
        } else {
            max(self.beat, time)
        }
    }

    pub fn advance(mut self, time: f64, fallback: bool) -> Self {
        self.stepped = time;
        self.beat = if fallback {
            max(self.beat, time)
        } else if self.refresh > 0. {
            self.refresh = max(self.refresh, 1. / self.rate as f64);
            self.period = self.refresh;
            self.even(time)
        } else {
            time
        };
        self.target = self.next_target(self.beat);
        self
    }

    pub fn next_target(self, now: f64) -> f64 {
        max(self.target, now + self.period)
    }

    pub fn gap(self, minimum: f32, maximum: f32, preferred: f32) -> f64 {
        if !(preferred > 0.) {
            return 0.;
        }
        let ratio = self.rate as f64 / f64::from(preferred);
        let whole = ratio.round();
        let spacing = if minimum == maximum && whole >= 1. && (ratio - whole).abs() < 1e-3 {
            whole as isize
        } else {
            let least = ((ratio * 0.9 - 1e-9).ceil() as isize).max(1);
            if least > 1 && (self.rate as f32) / (least as f32) < minimum * 0.95 {
                least - 1
            } else {
                least
            }
        };
        if spacing <= 1 {
            0.
        } else if self.refresh > 0. {
            (spacing as f64 - 0.5) * self.refresh
        } else {
            0.9 / f64::from(preferred) + 1e-7
        }
    }

    pub fn wait(self, last: f64, gap: f64, now: f64) -> f64 {
        if gap == 0. {
            0.
        } else {
            max(0., last + gap - self.refresh * 0.1 + 0.004 - now)
        }
    }

    pub fn fallback(self, time: f64, shortest: f64) -> bool {
        time - self.stepped >= Self::patience(shortest)
    }

    pub fn look(&mut self, links: &mut [Link], time: f64, refresh: f64, drawn: bool) -> Frame {
        if self.rate == 0 {
            *self = Self::default();
        }
        for link in links.iter_mut() {
            if link.target == f64::NEG_INFINITY {
                link.target = self.next_target(link.made);
            }
        }
        if drawn {
            let rate = self.rate;
            *self = self.refresh(refresh);
            if self.rate != rate {
                return Frame {
                    changed: true,
                    ..Frame::default()
                };
            }
        }
        if drawn || self.fallback(time, self.shortest_gap(links)) {
            *self = self.advance(time, !drawn);
            for link in links.iter_mut() {
                link.step(*self);
            }
        } else {
            for link in links.iter_mut().filter(|link| link.changed) {
                link.step(*self);
            }
        }
        let waits = links.iter().map(|link| {
            let last = if link.due { self.beat } else { link.last };
            self.wait(last, self.link_gap(link), time)
        });
        let wait = waits.reduce(min).unwrap_or_default();
        Frame {
            wait,
            grace: Self::grace(wait),
            patience: Self::patience(self.shortest_gap(links)),
            changed: false,
        }
    }

    fn link_gap(self, link: &Link) -> f64 {
        self.gap(link.minimum, link.maximum, link.preferred)
    }

    fn shortest_gap(self, links: &[Link]) -> f64 {
        let gaps = links.iter().map(|link| self.link_gap(link));
        gaps.reduce(min).unwrap_or_default()
    }

    fn patience(shortest: f64) -> f64 {
        max(Self::PATIENCE * 0.95, shortest + Self::PATIENCE / 2.)
    }

    fn grace(wait: f64) -> f64 {
        if wait <= Self::SOON {
            wait + Self::SOON
        } else {
            f64::NEG_INFINITY
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Frame {
    pub wait: f64,
    pub grace: f64,
    pub patience: f64,
    pub changed: bool,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Link {
    pub minimum: f32,
    pub maximum: f32,
    pub preferred: f32,
    pub made: f64,
    pub last: f64,
    pub target: f64,
    pub timestamp: f64,
    pub due: bool,
    pub changed: bool,
}

impl Link {
    fn step(&mut self, window: Window) {
        let ready = window.beat - self.last >= window.link_gap(self);
        let waiting = self.due && !self.changed;
        self.due = waiting || ready && (self.last < 0. || window.target > self.target);
        self.changed = false;
        if self.due {
            self.timestamp = min(self.target, window.target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FrameClockRegistry, RatePreference, clamped_frame_period};

    #[test]
    fn an_empty_list_uses_the_screen_and_an_unlimited_link_keeps_it() {
        assert_eq!(rate(&[], 75.), 75.);
        let intervals = [interval(30.), interval(0.)];
        assert_eq!(rate(&intervals[..1], 120.), 30.);
        assert_eq!(rate(&intervals, 120.), 120.);
    }

    #[test]
    fn only_use_a_slower_rate_if_all_links_keep_their_ticks() {
        assert_eq!(rate(&[1. / 25.], 120.), 24.);
        assert_eq!(rate(&[1. / 25.], 60.), 20.);
        assert_eq!(rate(&[1. / 120.], 60.), 60.);
        assert_eq!(rate(&[1. / 25., 1. / 30., 1. / 60.], 60.), 60.);
        assert_eq!(rate(&[1. / 60., 1. / 30.], 120.), 60.);
        assert_eq!(rate(&[1. / 60., 1. / 25.], 120.), 120.);
        let three = [1. / 25., 1. / 30., 1. / 60.];
        for intervals in [&three[..1], &three[..], &three[1..]] {
            for top in [60., 120.] {
                let actual = rate(intervals, top);
                for &dt in intervals {
                    assert!(ticks(dt, actual) >= ticks(dt, top));
                }
            }
        }
        for top in [24., 59.94, 60., 90., 120., 144., 240.] {
            for fps in 1..=165 {
                let intervals = [1. / f64::from(fps), 1. / f64::from(fps + 13)];
                let actual = rate(&intervals, top);
                for dt in intervals {
                    assert!(ticks(dt, actual) >= ticks(dt, top) - 1e-9);
                }
            }
        }
    }

    #[test]
    fn a_bad_link_or_an_unknown_refresh_never_stops_the_clock() {
        assert_eq!(rate(&[], 90.), 90.);
        for limit in [0., -1., f64::INFINITY, f64::NAN] {
            assert_eq!(interval(limit), 0.);
            assert_eq!(rate(&[limit, 1. / 60.], 120.), 120.);
            assert_eq!(rate(&[1. / 60.], limit), 60.);
        }
        assert_eq!(rate(&[1e20], 120.), 120. / 4096.);
        assert_eq!(rate(&[f64::MAX], 120.), 120.);
        assert_eq!(rate(&[1. / 60., 86400.], 120.), 60.);
    }

    #[test]
    fn nominal_and_elapsed_links_disagree_only_on_repeated_or_late_ticks() {
        assert!(due(0., 0., 0., true));
        assert!(!due(10., 0., 10., true));
        assert!(due(10., 0., 10., false));
        assert!(!due(1., 0.01, 1.008, true));
        assert!(due(1., 0.01, 1.0091, true));
        assert_eq!(duration(0., 0., 2., 0.015, 0.02, true), 0.015);
        assert_eq!(duration(0., 0., 2., 0., 0.02, true), 0.02);
        assert_eq!(duration(0., 0., 2., 0.015, 0.02, false), 0.02);
        assert_eq!(duration(1., 0.05, 3., 0.015, 0.02, false), 0.05);
        assert_eq!(duration(1., 0.05, 3., 0.015, 0.02, true), 0.05 + 0.1);
        assert_eq!(duration(1., 0.05, 1.125, 0.015, 0.02, true), 0.125);
    }

    #[test]
    fn a_recent_frame_supplies_model_time() {
        assert_eq!(model_time(2., 2.125), 2.125);
        assert_eq!(model_time(2., 1.75), 2.);
        assert_eq!(model_time(0.1, 0.), 0.1);
    }
    #[test]
    fn a_missing_or_unrepresentable_refresh_keeps_the_known_rate() {
        let window = Window::default().refresh(1. / 120.);
        for invalid in [
            0.,
            -1.,
            f64::NAN,
            f64::INFINITY,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
        ] {
            let sample = window.refresh(invalid);
            assert_eq!(sample.rate, 120);
            assert_eq!(sample.refresh, 0.);
            assert_eq!(sample.period, 1. / 120.);
        }
        assert_eq!(window.refresh(1. / 59.94).rate, 60);
        assert_eq!(window.refresh(2.).rate, 1);
    }

    #[test]
    fn unknown_and_known_periods_use_their_own_wake_margins() {
        let mut w = Window::default();
        assert_eq!(w.gap(60., 60., 60.), 0.);
        assert_eq!(w.gap(30., 30., 30.), 0.9 / 30. + 1e-7);
        assert_eq!(w.wait(1., 0., 0.), 0.);
        w = w.refresh(1. / 120.).advance(5., false);
        let gap = w.gap(30., 30., 30.);
        assert_eq!(gap, 3.5 * (1. / 120.));
        assert_eq!(w.wait(1., gap, 1.), 1. + gap - w.period * 0.1 + 0.004 - 1.);
        assert_eq!(w.wait(1., gap, 2.), 0.);
        assert_eq!(w.gap(59., 90., 59.), 1.5 * w.period);
        assert_eq!(w.gap(0., 0., 0.), 0.);
    }

    #[test]
    fn window_ticks_smooth_jitter_without_rewinding_the_next_target() {
        let period = 1. / 120.;
        let w = Window::default().refresh(period).advance(1., false);
        assert_eq!(w.target, 1. + period);
        let next = 1. + period * (1. + 1e-6);
        let late = w.advance(1.01, false);
        assert_eq!(late.beat, next + (1.01 - next) * 0.2);
        let early = w.advance(1.001, false);
        assert_eq!(early.beat, next - period * 0.08);
        assert!(early.target > w.target);
        let back = early.advance(0.9, true);
        assert_eq!(back.target, early.target);
        assert_eq!(back.beat, early.beat);
        assert_eq!(back.advance(10., false).beat, 10.);
    }

    #[test]
    fn a_window_waits_for_its_shortest_gap_before_using_the_fallback() {
        let w = Window::default().advance(1., false);
        assert!(!w.fallback(1.08, 0.));
        assert!(w.fallback(1.09, 0.));
        assert!(!w.fallback(1.09, 0.2));
        assert!(w.fallback(1.25, 0.2));
    }

    fn link(made: f64) -> Link {
        Link {
            minimum: 0.,
            maximum: 0.,
            preferred: 0.,
            made,
            last: f64::NEG_INFINITY,
            target: f64::NEG_INFINITY,
            timestamp: 0.,
            due: false,
            changed: false,
        }
    }

    fn take(window: Window, link: &mut Link) -> bool {
        let due = std::mem::take(&mut link.due);
        if due {
            (link.last, link.target) = (window.beat, window.target);
        }
        due
    }

    struct Tick {
        timestamp: f64,
        target: f64,
        duration: f64,
    }

    struct Host {
        window: Window,
        links: Vec<Link>,
        intervals: Vec<f64>,
        time: f64,
        due: f64,
        grace: f64,
        patience: f64,
        asked: Vec<f64>,
        drawn: usize,
        known: bool,
    }

    impl Host {
        fn new(limits: &[f64]) -> Self {
            let mut host = Self {
                window: Window {
                    stepped: 1000.,
                    ..Window::default()
                },
                links: vec![link(1000.)],
                intervals: Vec::new(),
                time: 1000.,
                due: 0.,
                grace: 0.,
                patience: 0.,
                asked: Vec::new(),
                drawn: 0,
                known: true,
            };
            host.ask(Frame::default());
            limits.iter().for_each(|&limit| host.add(limit));
            host
        }

        fn ask(&mut self, frame: Frame) {
            self.asked.push(frame.wait);
            (self.grace, self.patience) = (frame.grace, frame.patience);
            self.due = self.time + frame.wait - 0.004;
        }

        fn choose(&mut self, choice: Option<RatePreference>) {
            let link = &mut self.links[0];
            let old = (link.minimum, link.maximum, link.preferred);
            let new = choice.map_or((0., 0., 0.), |c| (c.minimum, c.maximum, c.preferred));
            if old != new {
                (link.minimum, link.maximum, link.preferred) = new;
                self.ask(Frame::default());
            }
        }

        fn add(&mut self, limit: f64) {
            self.intervals.push(interval(limit));
            self.follow();
        }

        fn follow(&mut self) {
            if !self.intervals.is_empty() {
                let top = self.window.rate as f64;
                let rate = rate(&self.intervals, top);
                self.choose((rate < top).then(|| RatePreference::steady(rate as f32)));
            }
        }

        fn look(&mut self, refresh: f64, drawn: bool) -> Option<Tick> {
            let mut frame = self.window.look(&mut self.links, self.time, refresh, drawn);
            if frame.changed {
                self.follow();
                frame = self.window.look(&mut self.links, self.time, refresh, drawn);
            }
            self.ask(frame);
            take(self.window, &mut self.links[0]).then(|| Tick {
                timestamp: self.links[0].timestamp,
                target: self.window.target,
                duration: self.window.period,
            })
        }

        fn draw(&mut self, rate: f64) -> Option<Tick> {
            self.time += 1. / rate;
            self.look(if self.known { 1. / rate } else { 0. }, true)
        }

        fn refresh(&mut self, rate: f64) -> Option<Tick> {
            if self.time + 1. / rate < self.due {
                self.time += 1. / rate;
                return None;
            }
            self.drawn += 1;
            self.draw(rate)
        }

        fn frames(&mut self, count: usize, rate: f64, amount: f64) -> Vec<Tick> {
            let start = self.time;
            (1..=count)
                .filter_map(|frame| {
                    let shift = if frame % 4 < 2 { amount } else { -amount };
                    self.time = start + (frame as f64 + shift - 1.) / rate;
                    self.refresh(rate)
                })
                .collect()
        }

        fn without_frames(&mut self) -> Option<Tick> {
            if self.time - self.window.stepped < self.patience {
                return None;
            }
            self.look(0., false)
        }
    }

    struct Player {
        interval: f64,
        last: f64,
        steps: Vec<f64>,
    }

    struct Screen {
        players: Vec<Player>,
        elapsed: bool,
        now: f64,
    }

    impl Screen {
        fn new(limits: &[f64]) -> Self {
            let mut screen = Self {
                players: Vec::new(),
                elapsed: true,
                now: 0.,
            };
            limits.iter().for_each(|&limit| screen.add(limit));
            screen
        }

        fn add(&mut self, limit: f64) {
            self.players.push(Player {
                interval: interval(limit),
                last: 0.,
                steps: Vec::new(),
            });
        }

        fn show(&mut self, ticks: impl IntoIterator<Item = Tick>) {
            for tick in ticks {
                self.now = if self.elapsed {
                    max(tick.target, self.now)
                } else {
                    tick.target
                };
                let period = clamped_frame_period(tick.target - tick.timestamp);
                for player in &mut self.players {
                    if due(player.last, player.interval, self.now, self.elapsed) {
                        player.steps.push(duration(
                            player.last,
                            player.interval,
                            self.now,
                            tick.duration,
                            period,
                            self.elapsed,
                        ));
                        player.last = self.now;
                    }
                }
            }
        }

        fn take(&mut self, player: usize) -> Vec<f64> {
            std::mem::take(&mut self.players[player].steps)
        }
    }

    fn near(actual: f64, expected: f64, accuracy: f64, name: &str) {
        assert!(
            (actual - expected).abs() <= accuracy,
            "{name}: {actual} instead of {expected}"
        );
    }

    #[test]
    fn a_twenty_step_link_waits_for_the_frame_it_needs() {
        let mut host = Host::new(&[]);
        host.choose(Some(RatePreference::steady(20.)));
        let ticks = (0..60).filter_map(|_| host.draw(60.)).count();
        assert_eq!(ticks, 20);
        let longest = host.asked.iter().copied().fold(0., max);
        near(longest, 2.4 / 60. + 0.004, 1e-5, "longest wait");
        host.asked.clear();
        for _ in 0..30 {
            host.draw(60.);
        }
        assert_eq!(host.asked.len(), 30);
        assert!(!host.asked.contains(&0.));
    }

    #[test]
    fn a_full_and_a_sixty_step_link_share_a_144_hertz_window() {
        let limits = [0., 60.];
        let (mut host, mut screen) = (Host::new(&limits), Screen::new(&limits));
        screen.show((0..20).filter_map(|_| host.draw(144.)));
        assert_eq!(host.window.rate, 144);
        screen.players.iter_mut().for_each(|p| p.steps.clear());
        screen.show((0..144).filter_map(|_| host.draw(144.)));
        assert_eq!([screen.take(0).len(), screen.take(1).len()], [144, 48]);
        screen.show((0..20).filter_map(|_| host.draw(60.)));
        assert_eq!(host.window.rate, 60);
    }

    #[test]
    fn a_frame_clock_and_the_screen_frames_draw_the_same_steps() {
        for (rate, sixty, most) in [
            (60, 60, 60),
            (75, 38, 75),
            (100, 50, 100),
            (120, 60, 120),
            (144, 48, 144),
            (165, 55, 83),
            (240, 60, 120),
        ] {
            let (name, hertz) = (format!("{rate} Hz"), rate as f64);
            let (mut host, mut other) = (Host::new(&[]), Host::new(&[60.]));
            let mut screen = Screen::new(&[60.]);
            let mut clock = FrameClockRegistry::new();
            let slow = clock.add(60., false, None);
            host.choose(RatePreference::resolve(
                false,
                None,
                clock.max_rate(),
                rate as f32,
                false,
            ));
            for tick in host.frames(30, hertz, 0.) {
                clock.notify(slow, tick.target);
            }
            screen.show(other.frames(30, hertz, 0.));
            screen.take(0);
            (host.drawn, other.drawn) = (0, 0);
            let ticks = host.frames(rate, hertz, 0.);
            let steps = ticks
                .iter()
                .filter(|tick| clock.notify(slow, tick.target).is_some())
                .count();
            screen.show(other.frames(rate, hertz, 0.));
            let shown = screen.take(0).len();
            near(steps as f64, f64::from(sixty), 1., &name);
            near(shown as f64, f64::from(sixty), 1., &name);
            assert_eq!([host.drawn, other.drawn], [steps, shown], "{name}");
            clock.remove(slow);
            let fast = clock.add(0., true, None);
            host.choose(RatePreference::resolve(
                clock.wants_fast(),
                None,
                clock.max_rate(),
                rate as f32,
                false,
            ));
            let steps = host
                .frames(rate, hertz, 0.)
                .iter()
                .filter(|tick| clock.notify(fast, tick.target).is_some())
                .count();
            near(steps as f64, f64::from(most), 1., &name);
        }
    }

    #[test]
    fn uneven_frames_lose_no_step() {
        let (mut host, mut screen) = (Host::new(&[60.]), Screen::new(&[60.]));
        let start = host.time;
        for frame in 1..=120 {
            let shift = [0., 0.18, -0.16, 0.1][frame % 4];
            host.time = start + (frame as f64 + shift) / 60. - 1. / 60.;
            screen.show(host.refresh(60.));
        }
        assert_eq!([screen.take(0).len(), host.drawn], [120, 120]);
    }

    #[test]
    fn an_early_frame_steps_a_sixty_step_link() {
        let (mut host, mut screen) = (Host::new(&[60.]), Screen::new(&[60.]));
        let start = host.time;
        for frame in 1..=60 {
            let shift = if frame > 30 { -0.6 } else { 0. };
            host.time = start + (f64::from(frame) + shift) / 60. - 1. / 60.;
            screen.show(host.refresh(60.));
        }
        assert_eq!(screen.take(0).len(), 60);
    }

    #[test]
    fn extra_frames_step_a_full_rate_link_in_order() {
        let mut window = Window::default();
        let mut links = [link(1000.)];
        let mut targets = Vec::new();
        for frame in 0..240 {
            let time = 1000. + f64::from(frame) / 240.;
            window.look(&mut links, time, 1. / 60., true);
            targets.extend(take(window, &mut links[0]).then_some(window.target));
        }
        assert!(targets.len() >= 60, "{}", targets.len());
        assert!(targets.is_sorted_by(|a, b| a < b));
        near(
            targets[targets.len() - 1],
            1000. + 239. / 240.,
            2. / 60.,
            "end",
        );
    }

    #[test]
    fn a_thirty_step_link_draws_thirty_frames() {
        let (mut host, mut screen) = (Host::new(&[30.]), Screen::new(&[30.]));
        screen.show(host.frames(120, 60., 0.));
        assert_eq!([screen.take(0).len(), host.drawn], [60, 60]);
    }

    #[test]
    fn every_limit_gets_the_steps_of_the_shared_rule() {
        let mut fewer = Vec::new();
        for hertz in [
            60., 75., 100., 100.003, 120., 143., 144., 165., 200.02, 240.,
        ] {
            for known in [true, false] {
                let whole = hertz as usize;
                if !known && whole.is_multiple_of(100) {
                    continue;
                }
                for limit in [10., 20., 24., 25., 30., 60.] {
                    for amount in [0., 0.15] {
                        if !known && amount != 0. {
                            continue;
                        }
                        let name = format!("{limit} at {whole} Hz");
                        let detail = format!("{name}, known {known}, {amount}");
                        let mut host = Host::new(&[limit]);
                        let mut screen = Screen::new(&[limit]);
                        host.known = known;
                        screen.show(host.frames(whole, hertz, amount));
                        let first = screen.take(0).len();
                        if known && hertz == 60. && limit == 30. && amount == 0. {
                            assert_eq!([first, host.drawn], [30, 30], "from the first frame");
                        }
                        host.drawn = 0;
                        screen.show(host.frames(whole * 4, hertz, amount));
                        let steps = screen.take(0).len();
                        let timer = ticks(1. / limit, 60.);
                        let asked = if known { limit } else { timer };
                        let expected = ticks(1. / asked, hertz.round());
                        near(steps as f64 / 4., expected, 0.5, &detail);
                        if known || limit < 60. {
                            assert_eq!(steps, host.drawn, "{detail}");
                        }
                        if known && expected < timer - 0.01 {
                            fewer.push((name, (expected * 10.).round() / 10.));
                        }
                    }
                }
            }
        }
        fewer.sort_by(|a, b| a.0.cmp(&b.0));
        fewer.dedup();
        let expected = [
            ("20 at 75 Hz", 18.8),
            ("30 at 143 Hz", 28.6),
            ("30 at 144 Hz", 28.8),
            ("30 at 75 Hz", 25.),
            ("60 at 100 Hz", 50.),
            ("60 at 143 Hz", 47.7),
            ("60 at 144 Hz", 48.),
            ("60 at 165 Hz", 55.),
            ("60 at 75 Hz", 37.5),
        ];
        assert_eq!(fewer, expected.map(|(name, rate)| (name.to_owned(), rate)));
    }

    #[test]
    fn an_unknown_rate_on_the_edge_of_the_rule_keeps_the_time() {
        for amount in [0., 0.05, 0.15] {
            let (mut host, mut screen) = (Host::new(&[30.]), Screen::new(&[30.]));
            host.known = false;
            screen.show(host.frames(100, 100., amount));
            screen.take(0);
            let start = host.time;
            screen.show(host.frames(400, 100., amount));
            let steps = screen.take(0);
            assert!(
                (99..=134).contains(&steps.len()),
                "{} {amount}",
                steps.len()
            );
            let played = steps.iter().sum();
            near(played, host.time - start, 0.08, &format!("{amount}"));
        }
    }

    #[test]
    fn a_link_that_starts_beside_a_slow_one_begins_with_one_step() {
        for (limit, first) in [(0., 1. / 60.), (60., 1. / 60.), (30., 1. / 30.)] {
            let (mut host, mut screen) = (Host::new(&[10.]), Screen::new(&[10.]));
            screen.show(host.frames(65, 60., 0.));
            host.add(limit);
            screen.add(limit);
            screen.show(host.frames(12, 60., 0.));
            let steps = screen.take(1);
            near(steps[0], first, 1e-6, &format!("{limit}"));
            assert!(steps.iter().all(|&step| step < first * 1.1), "{limit}");
        }
    }

    #[test]
    fn the_time_of_the_steps_is_the_time_that_passed() {
        for hertz in [60., 75., 144.] {
            for limit in [0., 10., 24., 30., 60.] {
                let name = format!("{limit} at {hertz} Hz");
                let mut host = Host::new(&[limit]);
                let mut screen = Screen::new(&[limit]);
                screen.show(host.frames(hertz as usize, hertz, 0.));
                screen.take(0);
                let start = host.time;
                screen.show(host.frames(hertz as usize * 3, hertz, 0.));
                let played = screen.take(0).iter().sum();
                near(played, host.time - start, 0.11, &name);
                let start = host.time;
                for _ in 0..33 {
                    host.time += 1. / 11.;
                    screen.show(host.without_frames());
                }
                let played = screen.take(0).iter().sum();
                near(played, host.time - start, 0.11, &name);
            }
        }
    }

    #[test]
    fn a_limited_link_adds_up_to_a_second_or_keeps_its_nominal_duration() {
        for (elapsed, expected) in [(true, 1.), (false, 48. / 60.)] {
            let (mut host, mut screen) = (Host::new(&[60.]), Screen::new(&[60.]));
            screen.elapsed = elapsed;
            screen.show(host.frames(144, 144., 0.));
            screen.take(0);
            screen.show(host.frames(144, 144., 0.));
            let steps = screen.take(0);
            near(steps.iter().sum(), expected, 0.025, "played");
            assert!(elapsed || steps.iter().all(|&step| step == 1. / 60.));
        }
    }

    #[test]
    fn a_frame_clock_tracks_elapsed_time_without_frames() {
        let mut host = Host::new(&[]);
        let mut clock = FrameClockRegistry::new();
        let id = clock.add(0., false, None);
        for tick in host.frames(60, 60., 0.) {
            clock.notify(id, tick.target);
        }
        let start = host.time;
        let mut played = 0.;
        for _ in 0..33 {
            host.time += 1. / 11.;
            if let Some(tick) = host.without_frames() {
                played += clock.notify(id, tick.target).unwrap().dt;
            }
        }
        near(played, host.time - start, 0.02, "clock without frames");
        clock.remove(id);
    }

    #[test]
    fn the_time_of_a_link_never_goes_back() {
        let steady = |rate| Some(RatePreference::steady(rate));
        for (name, before, first, after, second) in [
            ("60 to 144 Hz", None, 60., None, 144.),
            ("60 to 240 Hz", None, 60., None, 240.),
            ("240 to 60 Hz", None, 240., None, 60.),
            ("20 to every frame", steady(20.), 60., None, 60.),
            ("every frame to 20", None, 60., steady(20.), 60.),
            ("30 at 60 to 144 Hz", steady(30.), 60., steady(28.8), 144.),
        ] {
            for amount in [0., 0.2] {
                for lead in 20..=23 {
                    let name = format!("{name}, {lead}, {amount}");
                    let mut host = Host::new(&[]);
                    host.choose(before);
                    let mut ticks = host.frames(lead, first, amount);
                    host.choose(after);
                    let (start, count) = (host.time, ticks.len());
                    ticks.extend(host.frames(second as usize, second, amount));
                    assert!(ticks.is_sorted_by(|a, b| a.target <= b.target), "{name}");
                    assert!(ticks.iter().all(|t| t.timestamp <= t.target), "{name}");
                    assert!(ticks.len() > count, "{name}");
                    let end = ticks[ticks.len() - 1].target;
                    near(end - start, 1., 0.06, &name);
                }
            }
        }
    }

    #[test]
    fn a_link_follows_a_screen_that_is_faster_than_its_rate() {
        let (mut host, mut screen) = (Host::new(&[30.]), Screen::new(&[30.]));
        for _ in 0..5994 {
            host.time += 1. / 59.94 - 1. / 59.;
            screen.show(host.refresh(59.));
        }
        near(screen.take(0).len() as f64 / 100., 29.97, 1., "steps");
        near(screen.players[0].last, host.time, 0.06, "time");
    }

    #[test]
    fn links_follow_a_change_of_the_refresh_rate() {
        let (mut host, mut screen) = (Host::new(&[60.]), Screen::new(&[60.]));
        for (rate, expected) in [(144, 48.), (60, 60.), (75, 38.), (60, 60.), (120, 60.)] {
            screen.show(host.frames(60, rate as f64, 0.));
            screen.take(0);
            screen.show(host.frames(rate, rate as f64, 0.));
            let steps = screen.take(0).len() as f64;
            near(steps, expected, 1., &format!("{rate} Hz"));
        }
    }

    #[test]
    fn a_screen_without_a_known_rate_steps_the_links_in_every_frame() {
        let mut host = Host::new(&[]);
        host.known = false;
        let ticks = (0..144).filter_map(|_| host.draw(144.)).count();
        assert_eq!((ticks, host.window.rate), (144, 60));
    }

    #[test]
    fn a_slow_picture_waits_only_for_a_frame_that_a_link_brings_soon() {
        let mut host = Host::new(&[]);
        host.choose(Some(RatePreference::steady(60.)));
        let brings = |host: &Host, after: f64| after <= host.grace;
        host.draw(120.);
        assert!(brings(&host, 0.008));
        assert!(!brings(&host, 0.062));
        for _ in 0..3 {
            host.draw(120.);
        }
        assert!(brings(&host, 0.004));
        host.choose(Some(RatePreference::steady(10.)));
        for _ in 0..3 {
            host.draw(120.);
        }
        assert!(!brings(&host, 0.004));
    }

    #[test]
    fn a_new_link_steps_in_the_first_frame_of_a_faster_screen() {
        let mut host = Host::new(&[]);
        let promised = host.window.next_target(host.links[0].made);
        let tick = host.draw(240.).expect("the first frame steps the link");
        assert!(tick.target < promised);
        assert_eq!(tick.timestamp, tick.target);
        assert!(host.draw(240.).is_some());
    }

    #[test]
    fn a_faster_screen_never_moves_the_next_target_back() {
        let slow = Window::default().refresh(1. / 60.).advance(1000., false);
        let fast = slow.refresh(1. / 240.).advance(1000. + 1. / 240., false);
        assert!(fast.beat + fast.period < slow.target);
        assert_eq!(fast.target, slow.target);
        assert_eq!(fast.next_target(1000.), slow.target);
    }

    #[test]
    fn an_empty_window_starts_at_sixty_and_asks_at_once() {
        let mut window = Window {
            rate: 0,
            refresh: 0.,
            period: 0.,
            beat: 0.,
            target: 0.,
            stepped: 0.,
        };
        let frame = window.look(&mut [], 0., 0., false);
        assert_eq!((window.rate, window.period), (60, 1. / 60.));
        assert_eq!((window.beat, window.stepped), (f64::NEG_INFINITY, 0.));
        assert_eq!((frame.wait, frame.grace, frame.changed), (0., 0.02, false));
    }

    #[test]
    fn a_new_rate_is_told_before_the_links_step() {
        let mut window = Window::default();
        let mut links = [link(1.)];
        let first = window.look(&mut links, 1., 1. / 144., true);
        assert!(first.changed && !links[0].due);
        assert_eq!((window.rate, window.stepped), (144, 0.));
        let second = window.look(&mut links, 1., 1. / 144., true);
        assert!(!second.changed && links[0].due);
        assert_eq!(window.stepped, 1.);
    }

    #[test]
    fn a_look_without_a_frame_only_steps_links_that_waited_too_long() {
        let mut window = Window::default();
        let mut links = [link(1.), link(1.)];
        let ten = RatePreference::steady(10.);
        for link in &mut links {
            (link.minimum, link.maximum, link.preferred) =
                (ten.minimum, ten.maximum, ten.preferred);
        }
        let period = 1. / 60.;
        let first = window.look(&mut links, 1., period, true);
        assert_eq!(links.each_mut().map(|link| take(window, link)), [true; 2]);
        let again = window.look(&mut links, 1., 0., false);
        assert!(links.iter().all(|link| !link.due));
        assert_eq!((again.wait, window.stepped), (first.wait, 1.));
        assert_eq!([first.patience, again.patience], [5.5 * period + 0.045; 2]);
        window.look(&mut links, 1. + again.patience - 0.001, 0., false);
        assert!(links.iter().all(|link| !link.due));
        links[1].preferred = 0.;
        let faster = window.look(&mut links, 1., 0., false);
        assert_eq!(faster.wait, 0.);
        near(faster.patience, 0.0855, 1e-9, "a faster link");
        window.look(&mut links, 1.09, 0., false);
        assert_eq!(links.map(|link| link.due), [false, true]);
        assert_eq!(window.stepped, 1.09);
    }

    #[test]
    fn a_step_that_was_not_delivered_moves_to_the_next_frame() {
        let period = 1. / 60.;
        let mut window = Window::default();
        let mut links = [link(1.), link(1.)];
        window.look(&mut links, 1., period, true);
        for link in &mut links {
            take(window, link);
        }
        let first = window.target;
        window.look(&mut links, 1. + period, period, true);
        assert!(take(window, &mut links[0]));
        let second = window.target;
        window.look(&mut links, 1. + period, 0., false);
        assert_eq!(links.map(|link| link.due), [false, true]);
        window.look(&mut links, 1. + 2. * period, period, true);
        assert_eq!(links.map(|link| link.due), [true, true]);
        assert_eq!(links.map(|link| link.timestamp), [second, first]);
    }

    #[test]
    fn a_new_rate_decides_again_for_a_link_that_waits_for_its_step() {
        let period = 1. / 60.;
        let mut window = Window::default();
        let mut links = [1.; 4].map(link);
        window.look(&mut links, 1., period, true);
        for link in &mut links {
            take(window, link);
        }
        (links[1].preferred, links[3].preferred) = (1., 1.);
        window.look(&mut links, 1. + period, period, true);
        assert_eq!(links.map(|link| link.due), [true, false, true, false]);
        let before = window;
        (links[0].preferred, links[1].preferred) = (1., 0.);
        (links[2].preferred, links[3].preferred) = (1., 0.);
        (links[0].changed, links[1].changed) = (true, true);
        window.look(&mut links, window.stepped, 0., false);
        assert_eq!(links.map(|link| link.due), [false, true, true, false]);
        assert_eq!(links.map(|link| link.changed), [false; 4]);
        assert_eq!((window.beat, window.target), (before.beat, before.target));
        assert_eq!(links[1].timestamp, 1. + period);
    }

    #[test]
    fn a_due_link_stays_due_when_a_frame_of_an_unknown_rate_comes_first() {
        let period = 1. / 60.;
        let mut window = Window::default();
        let mut links = [link(1.)];
        (links[0].minimum, links[0].maximum, links[0].preferred) = (30., 30., 30.);
        let mut due = [0., 1., 2.].map(|frame| {
            window.look(&mut links, 1. + frame * period, period, true);
            frame < 2. && take(window, &mut links[0])
        });
        due[2] = links[0].due;
        assert_eq!(due, [true, false, true]);
        window.look(&mut links, 1. + 1.6 * period, 0., true);
        assert!(window.beat - links[0].last < window.link_gap(&links[0]));
        assert!(take(window, &mut links[0]));
        window.look(&mut links, 1. + 1.7 * period, 0., true);
        assert!(!links[0].due);
    }
}
