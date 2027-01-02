use crate::{EIGHTH, Noise, Ramp, Scene, level, loudest, power, side, tone};
use loom_audio_mixer::resampler::{FRACTION_BITS, Pace, WHOLE};
use loom_audio_mixer::{Clip, Kind, Listener, Player, SAMPLE_RATE, Volumes};
use std::slice::from_mut;
use std::sync::Arc;

struct Voice {
    clip: Arc<Clip>,
    kind: Kind,
    loops: bool,
    start: i64,
    pace: Pace,
    player: Player,
    ramps: [Ramp; 2],
    place: i64,
}

impl Voice {
    fn new(scene: &mut Scene, kind: Kind, clip: Arc<Clip>, loops: bool, start: i64) -> Self {
        let player = scene.player(kind);
        let offset = (start as f64 + 0.5) / f64::from(clip.rate());
        scene.control.load(player, &clip, loops, offset);
        scene.control.play(player);
        let mut voice = Self {
            pace: Pace::new(f64::from(clip.rate()) / SAMPLE_RATE, 1.0),
            clip,
            kind,
            loops,
            start,
            player,
            ramps: [Ramp::new(0.0); 2],
            place: 0,
        };
        voice.ramps = voice.gains(1.0).map(Ramp::new);
        voice
    }

    fn set_rate(&mut self, scene: &mut Scene, rate: f32) {
        scene.control.set_rate(self.player, rate);
        self.pace = Pace::new(f64::from(self.clip.rate()) / SAMPLE_RATE, rate);
    }

    fn set_volume(&mut self, scene: &mut Scene, volume: f32) {
        scene.control.set_volume(self.player, volume);
        let gains = self.gains(volume);
        for (ramp, gain) in self.ramps.iter_mut().zip(gains) {
            ramp.aim(gain);
        }
    }

    fn gains(&self, volume: f32) -> [f32; 2] {
        match self.kind {
            Kind::Spatial => [EIGHTH.cos() * volume, EIGHTH.sin() * volume],
            _ => [volume; 2],
        }
    }

    fn frame(&self, index: i64) -> [f32; 2] {
        let frames = self.clip.frames() as i64;
        if index < -self.start || (!self.loops && index >= frames - self.start) {
            return [0.0; 2];
        }
        let place = ((self.start + index) % frames) as usize;
        [0, self.clip.channels() - 1].map(|channel| self.clip.channel(channel)[place])
    }

    fn next(&mut self) -> [f32; 2] {
        let (base, fraction) = (self.place >> FRACTION_BITS, self.place & (WHOLE - 1));
        if !self.loops && self.start + base >= self.clip.frames() as i64 {
            return [0.0; 2];
        }
        let mut heard = self.frame(base);
        if self.pace.step() != 1.0 {
            let half = self.pace.filter().half() as i64;
            let window: Vec<_> = (base - half + 1..=base + half)
                .map(|index| self.frame(index))
                .collect();
            let (left, right) = (side(&window, 0), side(&window, 1));
            let [first, second] = &mut heard;
            let outputs = [from_mut(first), from_mut(second)].map(|value| &mut value[..]);
            let stride = self.pace.stride();
            let filter = self.pace.filter();
            filter.read([&left, &right], fraction, stride, outputs);
        }
        if self.kind == Kind::Spatial && self.clip.channels() > 1 {
            heard = [(heard[0] + heard[1]) * 0.5; 2];
        }
        self.place += self.pace.stride();
        let gains = self.ramps.each_mut().map(Ramp::next);
        [heard[0] * gains[0], heard[1] * gains[1]]
    }
}

#[test]
fn a_sound_plays_on_both_sides_and_ends() {
    let mut scene = Scene::new();
    scene.playing(Kind::Stereo, &tone(440.0, 48_000, 24_000), false);
    let heard = scene.render_in(24_000, 480);
    assert!((power(&side(&heard, 0)) - 0.354).abs() < 0.01);
    assert_eq!(side(&heard, 0), side(&heard, 1));
    assert_eq!(loudest(&scene.render(4_800)), 0.0);
}

#[test]
fn the_mix_is_exactly_the_sum_of_the_sounds() {
    let mut noise = Noise(41);
    for round in 0..60 {
        let mut scene = Scene::new();
        let mut volumes = [Ramp::new(1.0); 3];
        let mut voices: Vec<_> = (0..noise.pick(12))
            .map(|_| {
                let (channels, frames) = (1 + noise.pick(2), 1 + noise.pick(3_000));
                let rate = [48_000, 48_000, 44_100, 22_050, 96_000][noise.pick(5)];
                let clip = Noise::clip(noise.pick(1 << 20) as u64, frames, channels, rate);
                let kind = [Kind::Stereo, Kind::Spatial, Kind::Music][noise.pick(3)];
                let (loops, start) = (noise.pick(2) == 0, noise.pick(frames + 1) as i64);
                let mut voice = Voice::new(&mut scene, kind, clip, loops, start);
                if kind == Kind::Spatial {
                    voice.set_rate(&mut scene, [1.0, 0.5, 1.3][noise.pick(3)]);
                }
                voice
            })
            .collect();
        for block in 0..8 {
            if block % 3 == 2 {
                let [master, effects, music] = [(); 3].map(|()| noise.next().abs() * 2.5);
                for (ramp, goal) in volumes.iter_mut().zip([master, effects, music]) {
                    ramp.aim(goal);
                }
                let volumes = Volumes {
                    master,
                    effects,
                    music,
                };
                scene.control.set_volumes(scene.graph, volumes);
            }
            if block % 3 == 1 {
                for voice in &mut voices {
                    voice.set_volume(&mut scene, noise.next().abs() * 2.5);
                }
            }
            let heard = scene.render([1, 100, 480, 1_024][noise.pick(4)]);
            for (index, heard) in heard.into_iter().enumerate() {
                let mut sums = [[0.0; 2]; 2];
                for voice in &mut voices {
                    let frame = voice.next();
                    let sum = &mut sums[usize::from(voice.kind == Kind::Music)];
                    *sum = [sum[0] + frame[0], sum[1] + frame[1]];
                }
                let [master, effects, music] = volumes.each_mut().map(Ramp::next);
                let wanted = [0, 1].map(|side| {
                    let sum: f32 = (sums[0][side] * effects + sums[1][side] * music) * master;
                    sum.clamp(-1.0, 1.0)
                });
                assert_eq!(heard, wanted, "round {round}, block {block}, frame {index}");
            }
        }
    }
}

#[test]
fn short_loops_fast_pitches_and_long_blocks_read_the_same_frames() {
    let rates = [
        (48_000, 1.0),
        (44_100, 1.0),
        (96_000, 1.0),
        (96_000, 4.0),
        (24_000, 2.0),
        (22_050, 0.25),
    ];
    for frames in [1, 2, 3, 5, 1_021, 1_022, 1_023, 1_024, 1_025, 2_047, 5_000] {
        for (rate, pitch) in rates {
            for loops in [false, true] {
                let mut scene = Scene::new();
                let clip = Noise::clip(frames as u64, frames, 2, rate);
                let mut voice = Voice::new(&mut scene, Kind::Spatial, clip, loops, 0);
                voice.set_rate(&mut scene, pitch);
                for count in [700, 1, 3_000] {
                    let heard = scene.render(count);
                    let wanted: Vec<_> = (0..count).map(|_| voice.next()).collect();
                    assert_eq!(
                        heard, wanted,
                        "{frames} at {rate}, pitch {pitch}, loops {loops}"
                    );
                }
            }
        }
    }
}

#[test]
fn volumes_keep_moving_while_nothing_plays() {
    let mut scene = Scene::new();
    let volumes = Volumes {
        master: 0.5,
        effects: 0.25,
        music: 0.0,
    };
    scene.control.set_volumes(scene.graph, volumes);
    assert_eq!(loudest(&scene.render(100)), 0.0);
    scene.playing(Kind::Stereo, &level(1.0, 400), false);
    let (mut master, mut effects) = (Ramp::new(1.0), Ramp::new(1.0));
    master.aim(0.5);
    effects.aim(0.25);
    let wanted: Vec<_> = (0..300).map(|_| effects.next() * master.next()).collect();
    assert_eq!(side(&scene.render(200), 0), wanted[100..]);
    assert_eq!(wanted[299], 0.125);
}

#[test]
fn pan_moves_a_sound_to_one_side() {
    let mut scene = Scene::new();
    let player = scene.player(Kind::Stereo);
    scene.control.set_pan(player, 1.0);
    scene.start(player, &tone(440.0, 48_000, 48_000), false);
    let heard = scene.render(9_600);
    assert_eq!(power(&side(&heard, 0)), 0.0);
    assert!((power(&side(&heard, 1)) - 0.354).abs() < 0.01);
}

#[test]
fn a_placed_sound_follows_the_listener() {
    let mut scene = Scene::new();
    let player = scene.player(Kind::Spatial);
    scene.control.set_position(player, [1.0, 0.0, 0.0]);
    scene.start(player, &tone(440.0, 48_000, 96_000), false);
    let right = scene.render(9_600);
    assert!(power(&side(&right, 1)) > 0.3 && power(&side(&right, 0)) < 0.01);
    let listener = Listener {
        position: [5.0, 0.0, 0.0],
        ..Listener::default()
    };
    scene.control.set_listener(scene.graph, listener);
    scene.render(2_400);
    let left = scene.render(9_600);
    assert!(power(&side(&left, 1)) < 0.01);
    assert!((power(&side(&left, 0)) - 0.354 / 4.0).abs() < 0.01);
}

#[test]
fn many_loud_sounds_stay_in_range() {
    let mut scene = Scene::new();
    let (loud, broken) = (level(0.9, 4_800), level(f32::NAN, 4_800));
    for _ in 0..16 {
        scene.playing(Kind::Stereo, &loud, true);
    }
    assert!(scene.render(4_800).iter().all(|frame| *frame == [1.0; 2]));
    scene.playing(Kind::Stereo, &broken, true);
    assert!(scene.render(4_800).iter().all(|frame| *frame == [-1.0; 2]));
}

#[test]
fn a_graph_is_heard_only_while_it_is_attached() {
    let mut scene = Scene::new();
    let clip = level(0.5, 48_000);
    let quiet = scene.control.add_graph();
    let player = scene.control.add_player(quiet, Kind::Music).unwrap();
    scene.start(player, &clip, true);
    assert_eq!(loudest(&scene.render(480)), 0.0);
    scene.control.attach(quiet);
    assert_eq!(loudest(&scene.render(480)), 0.5);
    scene.control.detach(quiet);
    assert_eq!(loudest(&scene.render(480)), 0.0);
}

#[test]
fn both_channels_of_a_clip_stay_apart() {
    let samples = [[0.25; 960], [-0.5; 960]].concat();
    let clip = Arc::new(Clip::new(samples, 2, 48_000).unwrap());
    let mut scene = Scene::new();
    scene.playing(Kind::Stereo, &clip, false);
    let heard = scene.render(960);
    assert!(heard.iter().all(|frame| *frame == [0.25, -0.5]));
    let mut scene = Scene::new();
    scene.playing(Kind::Spatial, &clip, false);
    let heard = scene.render(960);
    let wanted = -0.125 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        heard
            .as_flattened()
            .iter()
            .all(|value| (value - wanted).abs() < 1e-6)
    );
}

#[test]
fn far_and_nonfinite_spatial_offsets_keep_pan_direction() {
    let clip = level(1.0, 48_000);
    let center = std::f32::consts::FRAC_1_SQRT_2;

    let mut scene = Scene::new();
    let player = scene.player(Kind::Spatial);
    scene.control.set_distance(scene.graph, 60.0, 0.0);
    scene.control.set_position(player, [1e20, 0.0, 0.0]);
    scene.start(player, &clip, true);
    let far_right = scene.render(512)[511];

    scene.control.set_position(player, [f32::INFINITY, 0.0, 0.0]);
    let infinite = scene.render(512)[511];

    scene.control.set_listener(
        scene.graph,
        Listener {
            position: [0.0; 3],
            forward: [1e20, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
        },
    );
    scene.control.set_position(player, [0.0, 0.0, f32::MAX]);
    let overflowing_axis = scene.render(512)[511];

    let mut scene = Scene::new();
    let player = scene.player(Kind::Spatial);
    scene.control.set_position(player, [1.0, 0.0, 0.0]);
    scene.control.set_listener(
        scene.graph,
        Listener {
            position: [f32::NAN, 0.0, 0.0],
            ..Listener::default()
        },
    );
    scene.start(player, &clip, true);
    let nan_listener = scene.render(512)[511];

    let mut failures = Vec::new();
    if far_right[0].abs() >= 1e-6 || (far_right[1] - 1.0).abs() >= 1e-6 {
        failures.push(format!("far right: {far_right:?}"));
    }
    if (infinite[0] - center).abs() >= 1e-5 || (infinite[1] - center).abs() >= 1e-5 {
        failures.push(format!("infinite offset: {infinite:?}"));
    }
    if (overflowing_axis[0] - center).abs() >= 1e-5 || (overflowing_axis[1] - center).abs() >= 1e-5 {
        failures.push(format!("overflowing listener axis: {overflowing_axis:?}"));
    }
    if (nan_listener[0] - center).abs() >= 1e-5 || (nan_listener[1] - center).abs() >= 1e-5 {
        failures.push(format!("nan listener: {nan_listener:?}"));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
