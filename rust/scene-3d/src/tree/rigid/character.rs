use super::*;
use loom_physics::world_types::{QueryShape, ShapeCastHit};

pub(crate) const BIT: u32 = 0x1000_0000;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    pub step: f32,
    pub slope_cos: f32,
    pub jump: f32,
}

pub(super) struct Character {
    radius: f32,
    half_height: f32,
    offset: V3,
    last: Option<V3>,
    ground: Option<i32>,
    step: f32,
    slope_cos: f32,
    jump: f32,
    vy: f32,
    pub walk: V3,
    pub route: Option<crate::game::Agent>,
}

const SKIN: f32 = 0.02;

impl Character {
    pub(super) fn new(spec: Spec, offset: V3, half: V, limits: BodyLimits) -> Option<Self> {
        Some(Self::configured(
            spec.character?,
            offset,
            half,
            limits.max_extent,
        ))
    }

    fn configured(settings: Settings, offset: V3, half: V, extent: f32) -> Self {
        let radius = half[0].max(half[2]).clamp(0.02, extent);
        Self {
            radius,
            half_height: (half[1].min(extent) - radius).max(0.),
            offset,
            last: None,
            ground: None,
            step: settings.step.clamp(0., radius * 4.),
            slope_cos: settings.slope_cos,
            jump: 0.,
            vy: 0.,
            walk: V3::ZERO,
            route: None,
        }
    }

    pub(super) fn in_motion(&self) -> bool {
        self.ground.is_none() || self.jump > 0. || self.walk != V3::ZERO
    }

    pub(super) fn jump(&mut self, speed: f32) {
        self.jump = speed.clamp(0., 100.);
    }

    pub(super) fn placed(&mut self) {
        self.vy = 0.;
        self.last = None;
    }

    pub(super) fn grounded(&self) -> bool {
        self.ground.is_some()
    }

    fn advance(p: &mut V3, delta: V3, hit: ShapeCastHit) {
        let length = delta.len();
        if length > 1e-9 {
            *p = *p + delta * (hit.fraction - SKIN / length).max(0.);
        }
    }

    fn step_up(&self, p: V3, d: V3, cast: &impl Fn(V3, V3) -> Option<ShapeCastHit>) -> Option<V3> {
        let up = V3::new(0., self.step, 0.);
        let lift = cast(p, up).map_or(self.step, |h| h.fraction * self.step - SKIN);
        if lift <= SKIN {
            return None;
        }
        let mut ahead = p + V3::new(0., lift, 0.);
        let flat = V3::new(d.x, 0., d.z);
        let length = flat.len();
        if length <= 1e-6 {
            return None;
        }
        let flat = flat * (self.radius.max(length) / length);
        if let Some(hit) = cast(ahead, flat) {
            if hit.fraction <= 0.05 {
                return None;
            }
            Self::advance(&mut ahead, flat, hit);
        } else {
            ahead = ahead + flat;
        }
        let down = V3::new(0., -lift - SKIN, 0.);
        let floor = cast(ahead, down)?;
        if floor.normal.y < self.slope_cos {
            return None;
        }
        Self::advance(&mut ahead, down, floor);
        Some(ahead)
    }

    pub(super) fn step(&mut self, world: &mut World, body: i32, spec: Spec, h: f32) -> bool {
        self.advance_body(world, body, spec.shape.mask, spec.body.gravity_scale, h)
    }

    fn advance_body(
        &mut self,
        world: &mut World,
        body: i32,
        mask: u32,
        gravity: f32,
        h: f32,
    ) -> bool {
        let start = world.position(body);
        let mut arrived = false;
        if let Some(route) = &mut self.route {
            if let Some(v) = route.velocity(h, start.to_array()) {
                self.walk = V3::from_array(v);
            } else {
                self.walk = V3::ZERO;
                self.route = None;
                arrived = true;
            }
        }
        let shape = QueryShape::Capsule {
            half_height: self.half_height,
            radius: self.radius,
        };
        let q = world.rotation(body);
        let offset = rotate(
            Quat::from_axis_angle(2. * f64::from(q.y).atan2(f64::from(q.w)) as f32, V3::new(0., 1., 0.)),
            self.offset,
        );
        let swing = offset - self.last.replace(offset).unwrap_or(offset);
        let cast = |from, delta| {
            world.shape_cast_filtered(
                shape,
                Transform::new(from + offset, Quat::IDENTITY),
                delta,
                mask & !BIT,
                true,
                body,
            )
        };
        let carry = self
            .ground
            .filter(|&b| world.is_valid(b) && world.body_type(b) != BodyType::Static)
            .map_or(V3::ZERO, |b| world.linear_velocity(b));
        if self.jump > 0. && self.ground.is_some() {
            self.vy = self.jump;
            self.ground = None;
        }
        self.jump = 0.;
        self.vy = if self.ground.is_some() {
            0.
        } else {
            (self.vy + world.def.gravity.y * gravity * h).max(-200.)
        };
        let motion = V3::new(self.walk.x + carry.x, 0., self.walk.z + carry.z) * h;
        let mut delta = motion + swing;
        let mut p = start - swing;
        for _ in 0..3 {
            if delta.len_sq() <= 1e-12 {
                break;
            }
            let Some(hit) = cast(p, delta) else {
                p = p + delta;
                break;
            };
            let walkable = hit.normal.y >= self.slope_cos;
            if !walkable
                && self.ground.is_some()
                && self.step > 0.
                && motion != V3::ZERO
                && let Some(next) = self.step_up(p, delta, &cast)
            {
                p = next;
                break;
            }
            let before = p;
            Self::advance(&mut p, delta, hit);
            let rest = delta - (p - before);
            let mut normal = hit.normal;
            if !walkable {
                normal.y = 0.;
                if normal.len() <= 1e-6 {
                    break;
                }
                normal = normal.normalize();
            }
            delta = rest - normal * rest.dot(normal).min(0.);
            if !walkable {
                delta.y = 0.;
            }
        }
        let lift = if self.vy > 0. {
            0.
        } else {
            (carry.y * h).max(0.)
        };
        let dy = (self.vy + carry.y) * h - lift;
        let vertical = V3::new(0., dy, 0.);
        let snap = if self.ground.is_some() {
            self.step * 0.5 + SKIN
        } else {
            SKIN
        };
        let down = V3::new(0., dy - snap - SKIN, 0.);
        if dy <= 0.
            && let Some(hit) = cast(p, down)
            && hit.normal.y >= self.slope_cos
        {
            Self::advance(&mut p, down, hit);
            if Some(hit.body) == self.ground && lift > 0. {
                let up = V3::new(0., lift, 0.);
                if let Some(roof) = cast(p, up) {
                    Self::advance(&mut p, up, roof);
                } else {
                    p = p + up;
                }
            }
            self.ground = Some(hit.body);
            self.vy = 0.;
        } else {
            if let Some(hit) = cast(p, vertical) {
                Self::advance(&mut p, vertical, hit);
                if dy > 0. {
                    self.vy = 0.;
                }
            } else {
                p = p + vertical;
            }
            self.ground = None;
        }
        let velocity = (p - start) / h;
        if velocity != world.linear_velocity(body) {
            world.set_linear_velocity(body, velocity);
        }
        if velocity.len_sq() > 0. {
            world.wake(body);
        }
        arrived
    }
}

pub struct Walker {
    state: Character,
    jump: f32,
    gravity: f32,
    mask: u32,
}

impl Walker {
    pub(crate) fn configured(
        settings: Settings,
        offset: V3,
        half: V,
        extent: f32,
        gravity: f32,
        mask: u32,
    ) -> Self {
        Self {
            state: Character::configured(settings, offset, half, extent),
            jump: settings.jump,
            gravity,
            mask,
        }
    }

    pub fn walk(&mut self, x: f32, z: f32) {
        self.state.walk = V3::new(x.clamp(-100., 100.), 0., z.clamp(-100., 100.));
    }

    pub fn jump(&mut self, speed: Option<f32>) {
        self.state.jump(speed.unwrap_or(self.jump));
    }

    pub fn placed(&mut self) {
        self.state.placed();
    }

    pub fn grounded(&self) -> bool {
        self.state.grounded()
    }

    pub fn step(&mut self, world: &mut World, body: i32, h: f32) {
        if world.is_valid(body) && h.is_finite() && h > 0. {
            self.state
                .advance_body(world, body, self.mask, self.gravity, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_physics::shapes::Geometry;
    use loom_physics::world_types::{BodyDef, BodyType, ShapeDef, WorldDef};

    #[test]
    fn walker_step_ignores_non_finite_and_non_positive_dt() {
        let mut world = World::new(WorldDef::default());
        let body = world.create_body(BodyDef::new(BodyType::Kinematic, V3::new(0., 2., 0.), Quat::IDENTITY));
        world.add_shape(body, &Geometry::Capsule { half_height: 0.5, radius: 0.5 }, ShapeDef::default());
        let initial_velocity = V3::new(1., 2., 3.);
        world.set_linear_velocity(body, initial_velocity);

        let settings = Settings { step: 0.3, slope_cos: 0.5, jump: 6.0 };
        let mut walker = Walker::configured(settings, V3::ZERO, [0.5, 1.0, 0.5], 100.0, 1.0, u32::MAX);
        walker.walk(4.0, -2.0);
        walker.jump(Some(5.0));

        for dt in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 0.0, -0.0, -1.0] {
            walker.step(&mut world, body, dt);
            assert_eq!(world.linear_velocity(body), initial_velocity, "dt={dt}");
            assert_eq!(walker.state.vy, 0.0, "dt={dt}");
            assert_eq!(walker.state.last, None, "dt={dt}");
            assert_eq!(walker.state.jump, 5.0, "dt={dt}");
        }

        walker.step(&mut world, body, 1.0 / 60.0);
        let after = world.linear_velocity(body);
        assert!(after.x.is_finite() && after.y.is_finite() && after.z.is_finite());
        assert_eq!(walker.state.jump, 0.0);
        assert!((after.x - 4.0).abs() < 1e-4 && (after.z + 2.0).abs() < 1e-4, "{after:?}");
    }
}
