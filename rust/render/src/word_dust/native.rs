use super::HostedWord;

const MAX_BIRTHS: f64 = 100_000.;
const WORD_LIMIT: f64 = 6000.;
const WORD_DENSITY: f64 = 0.35;

pub fn word(width: f64, height: f64) -> ([f64; 4], f32) {
    let (width, height) = (width - 4., height - 4.);
    if width < 0. || height < 0. {
        return ([0.; 4], 0.);
    }
    ([2., 2., width, height], MAX_BIRTHS.min(width * height * WORD_DENSITY) as f32)
}

pub fn attractor(width: f64, height: f64) -> (f64, f64) {
    let radius = width.max(height);
    (radius, radius * -0.5)
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub struct Clock {
    pub offset: f64,
    pub local: f64,
    pub frozen: bool,
}

impl Clock {
    pub fn sample(mut self, now: f64, frozen: bool) -> Self {
        if !self.frozen {
            self.local = now - self.offset;
        } else if !frozen {
            self.offset = now - self.local;
        }
        self.frozen = frozen;
        self
    }
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub struct Update {
    pub made: u64,
    pub count: usize,
    pub filled: bool,
    pub changed: bool,
}

impl Update {
    pub fn replace(
        mut self,
        words: &[HostedWord],
        rects: impl DoubleEndedIterator<Item = [f64; 4]> + Clone,
        rate: f64,
        clock: Clock,
        output: &mut [HostedWord],
    ) -> Self {
        self.changed = false;
        let now = clock.local;
        let valid = rects.filter(|r| r[2] > 0. && r[3] > 0.);
        let (count, area) = valid.clone().fold((0, 0.), |(n, area), r| (n + 1, area + r[2] * r[3]));
        let density = if area > 0. { rate.clamp(0., WORD_LIMIT) / area } else { 0. };
        let enabled = density > 0. && density.is_finite();
        let count = if enabled { count } else { 0 };
        let next = valid.filter(|_| enabled);
        let (past, live) = words.split_at(words.partition_point(|w| w.until < f64::INFINITY));
        let same = |(w, r): (&HostedWord, [f64; 4])| {
            let births = r[2] * r[3] * density;
            w.rect == r && (w.births - births).abs() <= births * 1e-3
        };
        let head = live.iter().zip(next.clone()).take_while(|pair| same(*pair)).count();
        if head == live.len().max(count) || output.len() < words.len().saturating_add(count) {
            return self;
        }
        let tail = live[head..].iter().rev().zip(next.clone().rev().take(count - head)).take_while(|pair| same(*pair)).count();
        let full = clock.frozen || !self.filled;
        let mut n = 0;
        let mut push = |word| {
            output[n] = word;
            n += 1;
        };
        if !full {
            for word in past {
                if word.until > now - 1. {
                    push(*word);
                }
            }
            for word in &live[head..live.len() - tail] {
                if (now * word.births).floor() > (word.from.max(now - 1.) * word.births).floor() {
                    push(HostedWord { until: now, ..*word });
                }
            }
        }
        live[..head].iter().copied().for_each(&mut push);
        for rect in next.skip(head).take(count - head - tail) {
            self.made = self.made.wrapping_add(1);
            push(HostedWord {
                rect,
                births: rect[2] * rect[3] * density,
                stream: self.made,
                from: if full { f64::NEG_INFINITY } else { now },
                until: f64::INFINITY,
            });
        }
        live[live.len() - tail..].iter().copied().for_each(push);
        self.changed = true;
        self.filled |= count != 0;
        self.count = n;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_update_insets_two_points_and_clamps_birth_rate() {
        assert_eq!(word(104., 24.), ([2., 2., 100., 20.], 700.));
        assert_eq!(word(2., 2.), ([0.; 4], 0.));
        assert_eq!(word(2000., 2000.).1, 100000.);
    }

    #[test]
    fn attractor_radius_and_falloff_follow_the_longest_side() {
        assert_eq!(attractor(240., 80.), (240., -120.));
        assert_eq!(attractor(40., 150.), (150., -75.));
    }

    type Rect = [f64; 4];
    const FIRST: Rect = [0., 2., 40., 12.];
    const SECOND: Rect = [50., 2., 20., 12.];
    const THIRD: Rect = [80., 2., 30., 12.];

    #[derive(Default)]
    struct Dust {
        update: Update,
        words: Vec<HostedWord>,
        clock: Clock,
    }

    impl Dust {
        fn cover(&mut self, rects: &[Rect]) {
            let area: f32 = rects.iter().map(|r| (r[2] * r[3]) as f32).sum();
            self.rate(rects, (area * 0.35).into());
        }
        fn rate(&mut self, rects: &[Rect], rate: f64) {
            let mut next = vec![HostedWord::default(); self.words.len() + rects.len()];
            self.update = self.update.replace(&self.words, rects.iter().copied(), rate, self.clock, &mut next);
            if self.update.changed {
                next.truncate(self.update.count);
                self.words = next;
            }
        }
        fn living(&self) -> Vec<HostedWord> {
            self.words.iter().copied().filter(|w| w.until.is_infinite()).collect()
        }
    }

    #[test]
    fn words_that_stay_keep_their_particles_and_the_others_fade() {
        let mut dust = Dust::default();
        dust.cover(&[FIRST, SECOND, THIRD]);
        let before = dust.words.clone();
        let longer = [50., 2., 26., 12.];
        dust.clock.local += 5.;
        let changed = dust.clock.local;
        dust.cover(&[FIRST, longer, THIRD]);
        let live = dust.living();
        assert_eq!(live.iter().map(|w| w.rect).collect::<Vec<_>>(), [FIRST, longer, THIRD]);
        assert_eq!([live[0], live[2]], [before[0], before[2]]);
        assert_eq!(live[1].from, changed);
        assert!(!before.iter().any(|w| w.stream == live[1].stream));
        assert_eq!(dust.words.len(), 4);
        assert_eq!(dust.words[0].rect, SECOND);
        assert_eq!(dust.words[0].until, changed);
        dust.clock.local += 1.5;
        dust.cover(&[FIRST, THIRD]);
        assert_eq!(dust.words.iter().map(|w| w.rect).collect::<Vec<_>>(), [longer, FIRST, THIRD]);
    }

    #[test]
    fn words_replaced_before_they_had_a_particle_are_forgotten() {
        let mut dust = Dust::default();
        dust.cover(&[FIRST]);
        dust.clock.local += 2.;
        for step in 0..1000 {
            dust.clock.local += 1e-6;
            dust.cover(&[FIRST, [50., 2., 20. + f64::from(step % 40), 12.]]);
        }
        assert_eq!(dust.living().len(), 2);
        assert!(dust.words.len() < 8);
    }

    #[test]
    fn dust_without_births_runs_out() {
        let mut dust = Dust::default();
        dust.cover(&[FIRST]);
        dust.clock.local += 1.;
        dust.rate(&[FIRST], 0.);
        assert!(dust.living().is_empty());
        assert_eq!(dust.words.iter().map(|w| w.until).collect::<Vec<_>>(), [dust.clock.local]);
    }

    #[test]
    fn a_frozen_clock_goes_on_from_where_it_stopped() {
        let mut clock = Clock::default();
        let steps = [(10., false, 10.), (12.5, true, 12.5), (20., true, 12.5), (20., false, 12.5), (21., false, 13.5)];
        for (now, frozen, local) in steps {
            clock = clock.sample(now, frozen);
            assert_eq!((clock.local, clock.frozen), (local, frozen));
        }
        assert_eq!(clock.offset, 7.5);
    }

    #[test]
    fn a_frozen_layer_covers_new_words_at_once() {
        let mut dust = Dust::default();
        dust.clock = dust.clock.sample(10., true);
        dust.cover(&[FIRST, SECOND]);
        let kept = dust.words[0];
        dust.cover(&[FIRST, THIRD]);
        assert_eq!(dust.words.iter().map(|w| w.rect).collect::<Vec<_>>(), [FIRST, THIRD]);
        assert_eq!(dust.words[0], kept);
        assert!(dust.words.iter().all(|w| w.from == f64::NEG_INFINITY));
    }

    #[test]
    fn a_million_births_stay_within_the_limit() {
        let mut dust = Dust::default();
        dust.rate(&[[0., 0., 120., 9000.]], MAX_BIRTHS);
        assert_eq!(dust.words.iter().map(|w| w.births).sum::<f64>(), 6000.);
    }
}
