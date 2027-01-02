use super::*;
use loom_raster_3d::{Clouds, Light, PointLight, Texture};
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    Sun { direction: V, shadows: bool },
    Ambient,
    Point { range: f32 },
}
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub kind: LightKind,
    pub color: u32,
    pub intensity: f32,
}
pub fn rgb(c: u32) -> V {
    let [r, g, b, _] = c.to_le_bytes();
    [r, g, b].map(|v| v as f32 / 255.)
}
pub fn linear(c: u32) -> V4 {
    let [r, g, b] = rgb(c).map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    [r, g, b, (c >> 24) as f32 / 255.]
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Unlit,
    Lambert,
    Pbr,
    Glyphs,
    Shader,
}
impl Material {
    pub fn resolve(kind: &str, shader: &str, portable: bool, trust: Trust) -> Self {
        match kind {
            "unlit" => Self::Unlit,
            "pbr" | "gloss" => Self::Pbr,
            "glyphs" | "water" => Self::Glyphs,
            "shader"
                if !shader.is_empty()
                    && shader.len() <= 200
                    && (portable || trust == Trust::App) =>
            {
                Self::Shader
            }
            _ => Self::Lambert,
        }
    }
    pub fn factors(roughness: f64, metalness: f64) -> [u8; 2] {
        [scalar(roughness, 0.5), scalar(metalness, 0.)].map(|x| (x.clamp(0., 1.) * 255.) as u8)
    }
}
pub fn sprite(w: usize, h: usize, mut bgra: Vec<u8>) -> Option<Texture> {
    if !accepts_sprite(w, h) || bgra.len() != 4 * w * h {
        return None;
    }
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2)
    }
    Texture::sprite(w, h, bgra).ok()
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Atmosphere {
    pub mist: f32,
    pub clouds: V4,
    pub velocity: Option<[f32; 2]>,
}
impl Atmosphere {
    pub fn configure(self, light: &mut Light, phases: &Phases) {
        light.mist = scalar(self.mist.into(), 0.).clamp(0., 1.);
        let [a, b, c, d] = self.clouds;
        light.clouds = (a > 0. && d > 0.).then(|| {
            Clouds::new(
                [a.min(1.), b.clamp(0.5, 500.), c.clamp(0., 1.), d.min(1.)],
                phases.clouds.map(|x| x as f32),
            )
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Phases {
    time: Option<f64>,
    pub gust: f64,
    pub wind: f64,
    pub turns: f64,
    pub sway: f64,
    pub clouds: [f64; 2],
    pub moving: bool,
    pub direction: V,
}
impl Default for Phases {
    fn default() -> Self {
        Self {
            time: None,
            gust: 1.,
            wind: 1.,
            turns: 0.,
            sway: 0.,
            clouds: [0.; 2],
            moving: false,
            direction: [0.94, 0., 0.34],
        }
    }
}
impl Phases {
    pub fn wave(self, root: V, t: f32) -> f32 {
        let p = dot(root, self.direction) * 0.8;
        let [a, b] = [847., 1890.].map(|n| (std::f64::consts::TAU * n / 4096.) as f32);
        (self.wind * self.gust) as f32
            * (-0.3 / a * (a * t - p).cos() - 0.15 / b * (b * t - p * 1.7 + root[0] * 0.3).cos())
    }
    pub fn advance(&mut self, now: f64, wind: V, target: f32, speed: Option<[f32; 2]>) {
        let flat = [wind[0], 0., wind[2]];
        let s = length(flat);
        let is_windy = s.is_finite() && s > 1e-3;
        self.direction = if is_windy {
            normalized(flat)
        } else {
            [0.94, 0., 0.34]
        };
        let factor = if is_windy {
            (0.4 + s * 0.3).min(2.) as f64
        } else {
            1.
        };
        let wind_len = length(wind);
        let velocity = |g: f64| {
            if let Some(v) = speed {
                v.map(|x| x.clamp(-100., 100.) as f64)
            } else if wind_len.is_finite() && wind_len > 1e-3 {
                [wind[0] as f64 * g, wind[2] as f64 * g]
            } else {
                [1.2, 0.4]
            }
        };
        if let Some(dt) = self.time.map(|t| now - t).filter(|d| (0.0..5.).contains(d)) {
            let k = 1. - (-dt / 0.6).exp();
            self.wind += (factor - self.wind) * k;
            self.gust += (target as f64 - self.gust) * k;
            self.turns += 0.55 * self.wind * self.gust * dt;
            self.sway = (self.sway + 1.05 * self.gust * dt) % std::f64::consts::TAU;
            for (x, v) in self.clouds.iter_mut().zip(velocity(self.gust)) {
                *x -= v * dt
            }
        } else {
            self.wind = factor;
            self.gust = target.into();
            self.turns = 0.55 * factor * self.gust * now;
            self.sway = 1.05 * self.gust * now % std::f64::consts::TAU;
            self.clouds = velocity(self.gust).map(|x| -x * now);
        }
        self.moving = velocity(if target > 0. || self.gust > 1e-4 {
            1.
        } else {
            0.
        }) != [0.; 2];
        self.time = Some(now)
    }
}
pub fn illuminate(light: &mut Light, lamps: impl Iterator<Item = (Lamp, V)>, linear: bool) -> bool {
    light.points.clear();
    light.ambient = [0.; 3];
    light.sun = [0.; 3];
    light.towards_sun = normalized([0.4, 1., 0.3]);
    let mut sun = None;
    let mut ambient = false;
    for (lamp, position) in lamps {
        let c = scale(
            if linear { xyz(self::linear(lamp.color)) } else { rgb(lamp.color) },
            lamp.intensity.clamp(0., if linear { 10000. } else { 100. }),
        );
        match lamp.kind {
            LightKind::Ambient => {
                light.ambient = add(light.ambient, c);
                ambient = true
            }
            LightKind::Point { range } if light.points.len() < 4 => light.points.push(PointLight {
                position,
                range: range.max(0.01),
                color: c,
            }),
            LightKind::Sun { direction, shadows } if sun.is_none() => {
                light.sun = c;
                let len = length(direction);
                light.towards_sun = if len.is_finite() && len >= 1e-4 {
                    normalized(direction).map(|x| -x)
                } else {
                    [0., 1., 0.]
                };
                sun = Some(shadows)
            }
            _ => (),
        }
    }
    let fallback = sun.is_none() && !ambient && light.points.is_empty();
    if fallback {
        let defaults = if linear { Light::linear_default() } else { Light::default() };
        light.sun = defaults.sun;
        light.ambient = defaults.ambient;
    }
    !linear && sun.unwrap_or(fallback)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub casts: bool,
    pub receives: bool,
    pub mesh: u32,
    pub material: Material,
    pub shader: Option<u32>,
    pub color: u32,
    pub roughness: u8,
    pub metalness: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lights_of_a_scene_are_one_sun_the_sum_of_the_ambient_ones_and_four_points() {
        let (orange, white, blue) = (0xff00_80ff, u32::MAX, 0xffff_0000);
        let point = |x: usize| {
            let lamp = Lamp { kind: LightKind::Point { range: 8. }, color: orange, intensity: 0.5 };
            (lamp, [x as f32, 0., 3.])
        };
        let sun = |z: f32, color, intensity| {
            let kind = LightKind::Sun { direction: [0., 0., z], shadows: false };
            (Lamp { kind, color, intensity }, [0.; 3])
        };
        let ambient = |color, intensity| (Lamp { kind: LightKind::Ambient, color, intensity }, [0.; 3]);
        let mut lamps: Vec<_> = (0..6).map(point).collect();
        lamps.extend([sun(-1., orange, 0.5), sun(1., white, 1.), ambient(white, 0.5), ambient(blue, 0.25)]);
        let mut light = Light::default();
        assert!(!illuminate(&mut light, lamps.into_iter(), false));
        let color = [0.5, 128. / 255. * 0.5, 0.];
        assert_eq!(light.towards_sun, [0., 0., 1.]);
        assert_eq!(light.sun, color);
        assert_eq!(light.ambient, [0.5, 0.5, 0.75]);
        let points: Vec<_> = light.points.iter().map(|lamp| (lamp.position, lamp.range, lamp.color)).collect();
        assert_eq!(points, [0., 1., 2., 3.].map(|x| ([x, 0., 3.], 8., color)));
        assert!(illuminate(&mut light, std::iter::empty(), false));
        let default = Light::default();
        assert_eq!((light.sun, light.ambient), (default.sun, default.ambient));
        assert!(light.points.is_empty());
    }

    #[test]
    fn non_finite_or_overflowing_sun_direction_falls_back_to_up() {
        for direction in [
            [1e20, 0., 0.],
            [1e20, 1e20, 0.],
            [f32::MAX, 0., 0.],
            [f32::INFINITY, 0., 0.],
            [f32::NEG_INFINITY, 0., 0.],
            [f32::INFINITY, 1., 0.],
            [f32::NAN, 0., 0.],
            [0., 1e-5, 0.],
            [0., 0., 0.],
        ] {
            let lamp = Lamp { kind: LightKind::Sun { direction, shadows: true }, color: u32::MAX, intensity: 1. };
            let mut light = Light::default();
            illuminate(&mut light, [(lamp, [0.; 3])].into_iter(), false);
            assert_eq!(light.towards_sun, [0., 1., 0.], "{direction:?}");
        }
        let finite_large =
            Lamp { kind: LightKind::Sun { direction: [1e19, 0., 0.], shadows: true }, color: u32::MAX, intensity: 1. };
        let mut light = Light::default();
        illuminate(&mut light, [(finite_large, [0.; 3])].into_iter(), false);
        assert_eq!(light.towards_sun, [-1., 0., 0.]);
    }

    #[test]
    fn non_finite_or_overflowing_wind_falls_back_to_calm_in_phases_advance() {
        let mut calm = Phases::default();
        calm.advance(1., [0.; 3], 1., None);
        for wind in [
            [1e20, 0., 0.],
            [1e20, 0., 1e20],
            [f32::MAX, 0., 0.],
            [f32::INFINITY, 0., 0.],
            [f32::NEG_INFINITY, 0., 0.],
            [f32::INFINITY, 0., 1.],
            [f32::NAN, 0., 0.],
            [0., 1e20, 0.],
            [0., f32::INFINITY, 0.],
            [0., 0., 1e-4],
            [0., 0., 0.],
        ] {
            let mut phases = Phases::default();
            phases.advance(1., wind, 1., None);
            assert_eq!(phases.direction, calm.direction, "{wind:?}");
            assert_eq!(phases.wind, calm.wind, "{wind:?}");
            assert_eq!(phases.clouds, calm.clouds, "{wind:?}");
            assert_eq!(phases.moving, calm.moving, "{wind:?}");
            assert!(phases.wave([1., 0., 1.], 0.5).is_finite(), "{wind:?}");
        }
        let mut finite_large = Phases::default();
        finite_large.advance(1., [1e19, 0., 0.], 1., None);
        assert_eq!(finite_large.direction, [1., 0., 0.]);
        assert_eq!(finite_large.wind, 2.);
        assert_eq!(finite_large.clouds, [-(1e19_f32 as f64), 0.]);
        assert!(finite_large.moving);
    }
}
