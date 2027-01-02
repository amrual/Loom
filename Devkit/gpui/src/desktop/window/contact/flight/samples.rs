use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase};
use std::{collections::VecDeque, time::{Duration, Instant}};

const GAP: Duration = Duration::from_millis(40);
const HISTORY: Duration = Duration::from_millis(100);
const MAX: usize = 20;
const MIN_SPEED: f64 = 50.;

#[derive(Default)]
pub(super) struct Samples {
    id: Option<TouchId>,
    touches: usize,
    pan: Option<f32>,
    points: VecDeque<(Instant, f32)>,
    pub at: Option<Point<Pixels>>,
}

impl Samples {
    pub fn push(&mut self, event: &TouchEvent, now: Instant) -> Option<(f64, f32)> {
        if event.phase == TouchPhase::Started {
            self.points.clear();
            self.pan = None;
            self.touches = self.touches.saturating_add(1);
            self.id = (self.touches == 1).then_some(event.id);
            self.at = self.id.map(|_| event.position);
        } else if event.phase == TouchPhase::Cancelled {
            self.touches = 0;
            self.id = None;
        } else if event.phase == TouchPhase::Ended {
            self.touches = self.touches.saturating_sub(1);
        }
        if self.id != Some(event.id) { return None; }
        if event.predicted_position.is_some() {
            self.id = None;
            return None;
        }
        self.point(event.phase, event.position.y.into(), event.timestamp.map_or(now, |time| time.min(now)))
    }

    pub fn pan(&mut self, event: &gpui::ScrollEvent, now: Instant) -> Option<(f64, f32)> {
        if self.touches != 0 { return None; }
        let phase = event.touch_phase;
        if phase == TouchPhase::Started {
            self.points.clear();
            self.pan = Some(0.);
        }
        let mut y = self.pan.take()?;
        let gpui::ScrollDelta::Pixels(delta) = event.delta else { return None };
        if delta.x != Pixels::ZERO || !f32::from(delta.y).is_finite() { return None; }
        y += f32::from(delta.y);
        if matches!(phase, TouchPhase::Started | TouchPhase::Moved) { self.pan = Some(y); }
        self.point(phase, y, now)
    }

    fn point(&mut self, phase: TouchPhase, y: f32, mut time: Instant) -> Option<(f64, f32)> {
        if !y.is_finite() {
            self.id = None;
            return None;
        }
        let previous = self.points.back().copied();
        let gap = previous.map(|(last, _)| {
            time = time.max(last);
            time - last
        });
        match phase {
            TouchPhase::Started | TouchPhase::Moved => {
                if let (Some((_, last_y)), Some(gap)) = (previous, gap)
                    && gap > GAP
                {
                    let moved = gap <= HISTORY
                        && (f64::from(y - last_y) / gap.as_secs_f64()).abs() >= MIN_SPEED;
                    if moved {
                        while self.points.len() > 1 {
                            self.points.pop_front();
                        }
                    } else {
                        self.points.clear();
                    }
                }
                while self.points.len() >= MAX || self.points.front().is_some_and(|&(first, _)| time - first > HISTORY) {
                    self.points.pop_front();
                }
                self.points.push_back((time, y));
                None
            }
            TouchPhase::Ended => {
                self.id = None;
                let (_, last_y) = previous?;
                let dy = y - last_y;
                if !dy.is_finite() {
                    return None;
                }
                let gap = gap?;
                let tail = (gap >= Duration::from_millis(1)).then(|| -f64::from(dy) / gap.as_secs_f64());
                let speed = if gap > GAP {
                    let tail = tail.filter(|&speed| gap <= HISTORY * 2 && speed.is_finite() && speed.abs() >= MIN_SPEED)?;
                    if let Some(velocity) = self.velocity() && velocity * -tail < 0. {
                        return None;
                    }
                    tail as f32
                } else {
                    self.velocity().map(|velocity| -velocity).or(tail)? as f32
                };
                (speed.is_finite() && speed.abs() >= MIN_SPEED as f32 && dy * speed <= 0.)
                    .then_some((f64::from(speed.clamp(-8000., 8000.)), dy))
            }
            TouchPhase::Cancelled => {
                self.id = None;
                None
            }
        }
    }

    fn velocity(&self) -> Option<f64> {
        let &(first, initial) = self.points.front()?;
        let &(last, end) = self.points.back()?;
        let span = (last - first).as_secs_f64();
        if span < 0.001 { return None; }
        let n = self.points.len() as f64;
        let total = f64::from(end) - f64::from(initial);
        let mut moments = [0.; 4];
        let mut values = [0.; 3];
        for &(time, y) in self.points.iter().rev() {
            let x = -(last - time).as_secs_f64() / span;
            let square = x * x;
            for (sum, power) in moments.iter_mut().zip([x, square, square * x, square * square]) {
                *sum += power;
            }
            for (sum, power) in values.iter_mut().zip([1., x, square]) {
                *sum += f64::from(y) * power;
            }
        }
        let [a, b, c, d] = moments;
        let [u, v, w] = values;
        let determinant = n * (b * d - c * c) - a * (a * d - c * b) + b * (a * c - b * b);
        if determinant.abs() < 1e-4 * n.powi(3) { return Some(total / span); }
        let slope = (n * (v * d - c * w) - u * (a * d - c * b) + b * (a * w - v * b)) / determinant / span;
        let direction = self.points.iter().rev().find(|(_, y)| *y != end).map_or(0., |&(_, y)| f64::from(end) - f64::from(y));
        Some(if slope * total < 0. && slope * direction < 0. { 0. } else { slope })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, TouchPhase::{Started, Moved, Ended, Cancelled}};

    #[test]
    fn a_release_uses_hardware_time_and_leaves_other_gestures_alone() {
        let end = Instant::now();
        let mut samples = Samples::default();
        let mut input = |id, phase, at: u64, y| samples.push(&TouchEvent {
            id: TouchId(id), phase, timestamp: Some(end - Duration::from_millis(100 - at)),
            position: point(px(0.), px(y)), ..Default::default()
        }, end);
        for pause in [1, 41] {
            input(0, Started, 0, 60.);
            input(0, Moved, 10, 59.);
            input(0, Moved, 20, 56.);
            input(0, Moved, 30, 51.);
            assert_eq!(input(0, Ended, 30 + pause, 51.), (pause == 1).then_some((600., 0.)));
        }
        input(1, Started, 0, 10.);
        input(1, Moved, 10, 70.);
        assert_eq!(input(1, Ended, 12, 80.), Some((-6000., 10.)));
        input(1, Started, 0, 10.);
        input(1, Moved, 10, 70.);
        assert!(input(1, Ended, 12, 68.).is_none());
        input(2, Started, 0, 10.);
        input(3, Started, 5, 10.);
        input(2, Moved, 10, 70.);
        assert!(input(2, Ended, 12, 70.).is_none());
        assert!(input(3, Cancelled, 13, 70.).is_none());
        input(1, Started, 0, 10.);
        input(1, Moved, 10, 180.);
        assert_eq!(input(1, Ended, 11, 180.), Some((-8000., 0.)));
    }

    #[test]
    fn delayed_swipes_with_history_and_long_release_gap_keep_their_fling_speed() {
        let end = Instant::now();
        let mut samples = Samples::default();
        let mut input = |id, phase, at: u64, y| samples.push(&TouchEvent {
            id: TouchId(id), phase, timestamp: Some(end - Duration::from_millis(200 - at)),
            position: point(px(0.), px(y)), ..Default::default()
        }, end);

        input(1, Started, 0, 640.);
        input(1, Moved, 18, 517.);
        input(1, Moved, 38, 380.);
        let (speed, dy) = input(1, Ended, 94, 160.).expect("56 ms moving release must fling");
        assert!(speed > 3500. && speed < 4500., "speed={speed}");
        assert_eq!(dy, -220.);

        input(2, Started, 0, 640.);
        input(2, Moved, 14, 544.);
        input(2, Moved, 28, 448.);
        let (speed, dy) = input(2, Ended, 119, 160.).expect("91 ms moving release must fling");
        assert!(speed > 3000. && speed < 3500., "speed={speed}");
        assert_eq!(dy, -288.);

        input(3, Started, 0, 640.);
        input(3, Moved, 14, 544.);
        input(3, Moved, 28, 448.);
        assert!(input(3, Ended, 119, 448.).is_none());

        input(4, Started, 0, 640.);
        input(4, Moved, 14, 544.);
        input(4, Moved, 28, 448.);
        assert!(input(4, Ended, 119, 500.).is_none());

        input(5, Started, 0, 640.);
        input(5, Moved, 52, 284.);
        let (speed, dy) = input(5, Ended, 62, 284.).expect("52 ms moving batch must keep speed");
        assert!(speed > 6500. && speed < 7100., "speed={speed}");
        assert_eq!(dy, 0.);
    }
}
