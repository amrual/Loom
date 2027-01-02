use super::tables::HALF_WINDOW;
use std::{f64::consts::PI, sync::LazyLock};
fn cos(n: usize, d: usize) -> f32 {
    (n as f64 * PI / d as f64).cos() as f32
}
fn sin(n: usize, d: usize) -> f32 {
    (n as f64 * PI / d as f64).sin() as f32
}
const RT: f32 = 0.8660254;
#[derive(Clone, Copy)]
struct Lanes([f32; 8]);

impl std::ops::Add for Lanes {
    type Output = Self;
    #[inline(always)]
    fn add(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + rhs.0[i]))
    }
}
impl std::ops::Sub for Lanes {
    type Output = Self;
    #[inline(always)]
    fn sub(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - rhs.0[i]))
    }
}
impl std::ops::Mul<f32> for Lanes {
    type Output = Self;
    #[inline(always)]
    fn mul(self, rhs: f32) -> Self {
        Self(self.0.map(|x| x * rhs))
    }
}

#[inline(always)]
fn dct6(x: [Lanes; 6]) -> [Lanes; 6] {
    let [x0, x1, x2, x3, x4, x5] = x;
    let c = cos(1, 8);
    let s = sin(1, 8);
    let c10 = x1 * c + x4 * s;
    let c11 = x1 * s - x4 * c;
    let a0 = x0 + x2;
    let a1 = x3 + x5;
    let c20 = a0 * c + a1 * s;
    let c21 = a0 * s - a1 * c;
    let b0 = x0 - x2;
    let b1 = x3 - x5;
    let s20 = b0 * s + b1 * c;
    let s21 = b0 * c - b1 * s;
    let p0a = c20 * cos(1, 12) + s20 * sin(1, 12);
    let p0b = s20 * cos(1, 12) - c20 * sin(1, 12);
    let d0 = p0a * 0.5 - c10;
    let e0 = p0b * RT;
    let p1a = (c21 + s21) * cos(1, 4);
    let p1b = (s21 - c21) * cos(1, 4);
    let d1 = p1a * 0.5 - c11;
    let e1 = p1b * RT;
    [c10 + p0a, c11 + p1a, d1 + e1, d0 + e0, d0 - e0, d1 - e1]
}
#[derive(Clone, Copy)]
struct Quad([f32; 4]);

impl std::ops::Add for Quad {
    type Output = Self;
    #[inline(always)]
    fn add(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + rhs.0[i]))
    }
}
impl std::ops::Sub for Quad {
    type Output = Self;
    #[inline(always)]
    fn sub(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - rhs.0[i]))
    }
}
impl std::ops::Mul<f32> for Quad {
    type Output = Self;
    #[inline(always)]
    fn mul(self, rhs: f32) -> Self {
        Self(self.0.map(|x| x * rhs))
    }
}
impl std::ops::Neg for Quad {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self(self.0.map(|x| -x))
    }
}

#[inline(always)]
fn cosine_four(x: [Quad; 4]) -> [Quad; 4] {
    let u = x[0] + x[3];
    let t = x[1] + x[2];
    let v = x[0] - x[3];
    let w = x[1] - x[2];
    [
        u + t,
        v * cos(1, 8) + w * sin(1, 8),
        (u - t) * cos(1, 4),
        v * sin(1, 8) - w * cos(1, 8),
    ]
}

#[inline(always)]
fn cosine_split<const N: usize, const H: usize>(
    x: [Quad; N],
    even: impl Fn([Quad; H]) -> [Quad; H],
    odd: impl Fn([Quad; H]) -> [Quad; H],
) -> [Quad; N] {
    let e = even(std::array::from_fn(|i| x[i] + x[N - 1 - i]));
    let o = odd(std::array::from_fn(|i| x[i] - x[N - 1 - i]));
    std::array::from_fn(|i| if i % 2 == 0 { e[i / 2] } else { o[i / 2] })
}

static ROTATIONS: LazyLock<[[[f32; 2]; 8]; 3]> = LazyLock::new(|| {
    std::array::from_fn(|p| {
        std::array::from_fn(|i| [cos(2 * i + 1, 16 << p), sin(2 * i + 1, 16 << p)])
    })
});

#[inline(always)]
fn rotated_split<const N: usize, const H: usize>(
    x: [Quad; N],
    rotations: &[[[f32; 2]; 8]; 3],
    turn: impl Fn([Quad; H]) -> [Quad; H],
) -> [Quad; N] {
    let rot = &rotations[N.trailing_zeros() as usize - 2];
    let p = turn(std::array::from_fn(|i| {
        x[i] * rot[i][0] + x[N - 1 - i] * rot[i][1]
    }));
    let q = turn(std::array::from_fn(|i| {
        if N == 4 && i == 1 {
            x[i] * rot[i][1] - x[N - 1 - i] * rot[i][0]
        } else {
            (x[N - 1 - i] * rot[i][0] - x[i] * rot[i][1]) * if i % 2 == 0 { 1.0 } else { -1.0 }
        }
    }));
    let mut result = [Quad([0.0; 4]); N];
    result[0] = p[0];
    for i in 1..H {
        result[2 * i - 1] = p[i] - q[H - i];
        result[2 * i] = p[i] + q[H - i];
    }
    result[N - 1] = -q[0];
    result
}

#[inline(always)]
fn cosine_eight(x: [Quad; 8], rotations: &[[[f32; 2]; 8]; 3]) -> [Quad; 8] {
    cosine_split(x, cosine_four, |v| {
        rotated_split(v, rotations, |[a, b]| [a + b, (a - b) * cos(1, 4)])
    })
}
fn shape(kind: usize, i: usize) -> f32 {
    let long = (PI / 36.0 * (i as f64 + 0.5)).sin() as f32;
    match kind {
        1 => {
            if i < 18 {
                long
            } else if i < 24 {
                1.0
            } else if i < 30 {
                (PI / 12.0 * (i as f64 - 17.5)).sin() as f32
            } else {
                0.0
            }
        }
        2 => {
            if i < 12 {
                (PI / 12.0 * (i as f64 + 0.5)).sin() as f32
            } else {
                0.0
            }
        }
        3 => shape(1, 35 - i),
        _ => long,
    }
}
static SHAPES: LazyLock<[[f32; 36]; 4]> =
    LazyLock::new(|| std::array::from_fn(|k| std::array::from_fn(|i| shape(k, i))));
static WINDOW: LazyLock<[[f32; 16]; 32]> = LazyLock::new(|| {
    std::array::from_fn(|p| {
        std::array::from_fn(|i| {
            let n = p / 2 * 32 + 2 * i + p % 2;
            (if n <= 256 {
                HALF_WINDOW[n]
            } else if n % 64 == 0 {
                HALF_WINDOW[512 - n]
            } else {
                -HALF_WINDOW[512 - n]
            }) as f32
                / 65536.0
        })
    })
});
static LONG_ROT: LazyLock<[[f32; 2]; 6]> =
    LazyLock::new(|| std::array::from_fn(|i| [cos(2 * i + 1, 36), sin(2 * i + 1, 36)]));
pub(super) struct Synth {
    tail: [[f32; 32]; 18],
    history: [[f32; 16]; 64],
    newest: usize,
}
impl Default for Synth {
    fn default() -> Self {
        Self {
            tail: [[0.0; 32]; 18],
            history: [[0.0; 16]; 64],
            newest: 0,
        }
    }
}
impl Synth {
    pub fn render(&mut self, spec: &[f32; 576], kind: usize, mixed: bool, out: &mut Vec<f32>) {
        let shapes = &*SHAPES;
        let window = &*WINDOW;
        let long_rotation = &*LONG_ROT;
        let mut block = [[0.0; 32]; 36];
        for base in (0..32).step_by(8) {
            let lines: [Lanes; 18] = std::array::from_fn(|line| {
                Lanes(std::array::from_fn(|lane| spec[(base + lane) * 18 + line]))
            });
            if kind == 2 {
                for w in 0..3 {
                    let tmp = dct6(std::array::from_fn(|i| lines[w + 3 * i]));
                    for (p, sum) in tmp.iter().enumerate() {
                        for j in [if p < 3 { 9 + p } else { p - 3 }, 8 - p] {
                            let factor = shapes[2][j] * if j < 3 { 1.0 } else { -1.0 };
                            for lane in 0..8 {
                                let fold = if mixed && base + lane < 2 {
                                    0.0
                                } else {
                                    factor
                                };
                                block[6 + w * 6 + j][base + lane] += sum.0[lane] * fold;
                            }
                        }
                    }
                }
                if !mixed {
                    continue;
                }
            }
            let t = dct6(std::array::from_fn(|i| lines[3 * i + 1]));
            let a = dct6(std::array::from_fn(|i| lines[3 * i] + lines[3 * i + 2]));
            let b = dct6(std::array::from_fn(|i| {
                if i % 2 == 0 {
                    lines[3 * i] - lines[3 * i + 2]
                } else {
                    lines[3 * i + 2] - lines[3 * i]
                }
            }));
            for q in 0..6 {
                let [c, s] = long_rotation[q];
                let p = a[q] * c + b[5 - q] * s;
                let r = b[5 - q] * c - a[q] * s;
                let d = p * 0.5 - t[q];
                let e = r * RT;
                for (place, sum) in [(q, t[q] + p), (11 - q, d + e), (12 + q, d - e)] {
                    for j in [if place < 9 { 27 + place } else { place - 9 }, 26 - place] {
                        let sign = if j < 9 { 1.0 } else { -1.0 };
                        let fold = (if kind == 2 { 0.0 } else { shapes[kind][j] }) * sign;
                        if mixed && base == 0 {
                            for lane in 0..8 {
                                let gain = if lane < 2 { shapes[0][j] * sign } else { fold };
                                let sample = sum.0[lane] * gain;
                                if kind == 2 {
                                    block[j][lane] += sample;
                                } else {
                                    block[j][lane] = sample;
                                }
                            }
                        } else if kind == 2 {
                            for lane in 0..8 {
                                block[j][base + lane] += sum.0[lane] * fold;
                            }
                        } else {
                            block[j][base..base + 8].copy_from_slice(&(sum * fold).0);
                        }
                    }
                }
            }
        }
        let rotations = &*ROTATIONS;
        let fill_history = |history: &mut [[f32; 16]; 64], n: usize, e: &[Quad; 16], d: &[Quad; 16], lane: usize| {
            for i in 0..8 {
                history[n][i] = e[8 + i].0[lane];
                history[n + 1][i] = d[8 + i].0[lane];
                history[n + 2][i] = -e[8 - i].0[lane];
                history[n + 3][i] = -d[7 - i].0[lane];
            }
            history[n][8] = 0.0;
            history[n + 1][8] = -d[15].0[lane];
            history[n + 2][8] = -e[0].0[lane];
            history[n + 3][8] = -d[0].0[lane];
            for i in 9..16 {
                history[n][i] = -e[24 - i].0[lane];
                history[n + 1][i] = -d[23 - i].0[lane];
                history[n + 2][i] = -e[i - 8].0[lane];
                history[n + 3][i] = -d[i - 8].0[lane];
            }
        };
        let mut t = 0;
        while t < 18 {
            let count = (18 - t).min(4);
            let values: [Quad; 32] = if count == 4 {
                std::array::from_fn(|j| {
                    let sign = if j % 2 != 0 { -1.0 } else { 1.0 };
                    Quad([
                        block[t][j] + self.tail[t][j],
                        (block[t + 1][j] + self.tail[t + 1][j]) * sign,
                        block[t + 2][j] + self.tail[t + 2][j],
                        (block[t + 3][j] + self.tail[t + 3][j]) * sign,
                    ])
                })
            } else {
                std::array::from_fn(|j| {
                    let sign = if j % 2 != 0 { -1.0 } else { 1.0 };
                    Quad([
                        block[t][j] + self.tail[t][j],
                        (block[t + 1][j] + self.tail[t + 1][j]) * sign,
                        0.0,
                        0.0,
                    ])
                })
            };
            self.tail[t..t + count].copy_from_slice(&block[t + 18..t + 18 + count]);
            let even: [Quad; 16] = std::array::from_fn(|i| values[i] + values[31 - i]);
            let odd: [Quad; 16] = std::array::from_fn(|i| values[i] - values[31 - i]);
            let e = cosine_split(
                even,
                |v| cosine_eight(v, rotations),
                |v| rotated_split(v, rotations, cosine_four),
            );
            let d = rotated_split(odd, rotations, |v| cosine_eight(v, rotations));
            for lane in 0..count {
                self.newest = (self.newest + 60) & 63;
                let n = self.newest;
                fill_history(&mut self.history, n, &e, &d, lane);
                let mut even = [0.0f32; 16];
                let mut odd = [0.0f32; 16];
                for half in [0, 8] {
                    let mut s0 = [Quad([0.0; 4]); 2];
                    let mut s1 = [Quad([0.0; 4]); 2];
                    let mut s2 = [Quad([0.0; 4]); 2];
                    let mut s3 = [Quad([0.0; 4]); 2];
                    for p in (0..16).step_by(2) {
                        let a = (n + 4 * p) & 60;
                        let b = ((n + 4 * p + 4) & 60) + 2;
                        let w = &window[2 * p..2 * p + 4];
                        let h0 = self.history[a].as_chunks::<4>().0;
                        let h1 = self.history[a + 1].as_chunks::<4>().0;
                        let h2 = self.history[b].as_chunks::<4>().0;
                        let h3 = self.history[b + 1].as_chunks::<4>().0;
                        let c0 = w[0].as_chunks::<4>().0;
                        let c1 = w[1].as_chunks::<4>().0;
                        let c2 = w[2].as_chunks::<4>().0;
                        let c3 = w[3].as_chunks::<4>().0;
                        for q in 0..2 {
                            let qi = half / 4 + q;
                            for i in 0..4 {
                                s0[q].0[i] += h0[qi][i] * c0[qi][i];
                                s1[q].0[i] += h1[qi][i] * c1[qi][i];
                                s2[q].0[i] += h2[qi][i] * c2[qi][i];
                                s3[q].0[i] += h3[qi][i] * c3[qi][i];
                            }
                        }
                    }
                    for q in 0..2 {
                        let off = half + q * 4;
                        for i in 0..4 {
                            even[off + i] = s0[q].0[i] + s2[q].0[i];
                            odd[off + i] = s1[q].0[i] + s3[q].0[i];
                        }
                    }
                }
                let frame: [f32; 32] = std::array::from_fn(|i| {
                    if i % 2 == 0 {
                        even[i / 2]
                    } else {
                        odd[i / 2]
                    }
                });
                out.extend_from_slice(&frame);
            }
            t += 4;
        }
    }
}
