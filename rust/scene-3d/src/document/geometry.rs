use super::*;
use loom_terrain_particles::Vertex;

const VERTICES: usize = 65_536;
const INDICES: usize = 196_608;
const VALUES: usize = INDICES * 4;

struct Geometry {
    positions: Vec<f32>,
    normals: Option<Vec<f32>>,
    colors: Option<Vec<f32>>,
    indices: Option<Vec<u32>>,
}

impl Geometry {
    fn packed(text: &str) -> Option<Self> {
        let encoded = text.strip_prefix("loom.mesh1:")?;
        if encoded.len() > (16 + 4 * (VERTICES * 10 + INDICES)).div_ceil(3) * 4 {
            return None;
        }
        let bytes = loom_wire_bytes::decode_base64(encoded.as_bytes())?;
        if bytes.len() % 4 != 0 {
            return None;
        }
        let mut words = bytes
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        let mut sizes = [None; 4];
        let mut total = 0;
        for (size, limit) in
            sizes
                .iter_mut()
                .zip([VERTICES * 3, VERTICES * 3, VERTICES * 4, INDICES])
        {
            let word = words.next()?;
            if word != u32::MAX {
                let n = word as usize;
                if n > limit {
                    return None;
                }
                total += n;
                *size = Some(n);
            }
        }
        if total != words.len() {
            return None;
        }
        let mut floats = |n| {
            words
                .by_ref()
                .take(n)
                .map(f32::from_bits)
                .collect::<Vec<_>>()
        };
        let positions = floats(sizes[0]?);
        let normals = sizes[1].map(&mut floats);
        let colors = sizes[2].map(floats);
        if !positions
            .iter()
            .chain(normals.iter().flatten())
            .chain(colors.iter().flatten())
            .all(|x| x.abs() <= 1e6)
        {
            return None;
        }
        Some(Self {
            positions,
            normals,
            colors,
            indices: sizes[3].map(|_| words.collect()),
        })
    }

    fn record(r: Record<'_>) -> Option<Self> {
        let floats = |name| -> Option<Vec<f32>> {
            let list = r.list(name)?;
            if list.len() > VALUES {
                return None;
            }
            list.iter()
                .map(|v| {
                    r.values
                        .double(*v)
                        .filter(|d| d.abs() <= 1e6)
                        .map(|d| d as f32)
                })
                .collect()
        };
        let indices = if let Some(list) = r.list("indices") {
            if list.len() > INDICES {
                return None;
            }
            Some(
                list.iter()
                    .map(|v| u32::try_from(r.values.integer(*v)?).ok())
                    .collect::<Option<_>>()?,
            )
        } else {
            None
        };
        Some(Self {
            positions: floats("positions")?,
            normals: floats("normals"),
            colors: floats("colors"),
            indices,
        })
    }

    fn mesh(self) -> Option<Mesh> {
        let count = self.positions.len() / 3;
        if count == 0
            || count > VERTICES
            || self.positions.len() != count * 3
            || self.normals.as_ref().is_some_and(|n| n.len() != count * 3)
            || self.colors.as_ref().is_some_and(|c| c.len() != count * 4)
        {
            return None;
        }
        let indices = self.indices.unwrap_or_else(|| (0..count as u32).collect());
        if indices.is_empty()
            || indices.len() > INDICES
            || indices.len() % 3 != 0
            || indices.iter().any(|&i| i as usize >= count)
        {
            return None;
        }
        let xyz = |a: &[f32], i: usize| [a[3 * i], a[3 * i + 1], a[3 * i + 2]];
        let point = |i| xyz(&self.positions, i);
        let normals = self.normals.unwrap_or_else(|| {
            let mut smooth = vec![0.; count * 3];
            for tri in indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                let n = cross(sub(point(b), point(a)), sub(point(c), point(a)));
                for i in [a, b, c] {
                    for j in 0..3 {
                        smooth[i * 3 + j] += n[j];
                    }
                }
            }
            smooth
        });
        let vertices = normals
            .chunks_exact(3)
            .enumerate()
            .map(|(i, n)| {
                let squared = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
                let normal = if squared.is_normal() {
                    let len = squared.sqrt();
                    [n[0] / len, n[1] / len, n[2] / len]
                } else {
                    let (nx, ny, nz) = (f64::from(n[0]), f64::from(n[1]), f64::from(n[2]));
                    let len = (nx * nx + ny * ny + nz * nz).sqrt();
                    if len > 0. && len.is_finite() {
                        [(nx / len) as f32, (ny / len) as f32, (nz / len) as f32]
                    } else {
                        [0., 1., 0.]
                    }
                };
                let color = self.colors.as_ref().map_or(u32::MAX, |c| {
                    u32::from_le_bytes(std::array::from_fn(|j| {
                        (c[i * 4 + j].clamp(0., 1.) * 255.).round() as u8
                    }))
                });
                Vertex::new(point(i), normal, color)
            })
            .collect();
        let mut mesh = Mesh {
            vertices,
            indices,
            ..Default::default()
        };
        mesh.compute_bounds();
        mesh.is_valid_for_upload().then_some(mesh)
    }
}

pub(super) fn custom(r: Record<'_>) -> Option<Mesh> {
    match r.get("geometry")? {
        Value::String(id) => Geometry::packed(r.values.string(id).ok()?)?,
        v @ Value::Record(_) => Geometry::record(Record::new(r.values, v))?,
        _ => return None,
    }
    .mesh()
}

#[cfg(test)]
mod tests {
    use super::{Geometry, Vertex};

    fn encode_base64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
            out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
        }
        out
    }

    fn pack_mesh(positions: &[f32], normals: Option<&[f32]>) -> String {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(positions.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&normals.map_or(u32::MAX, |n| n.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        for &v in positions {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if let Some(normals) = normals {
            for &v in normals {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        format!("loom.mesh1:{}", encode_base64(&bytes))
    }

    #[test]
    fn packed_mesh_normalizes_tiny_and_subnormal_normals() {
        let positions = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
        let tiny = f32::from_bits(1);
        let normals = [
            1e-25, 0., 0.,
            0., -1e-25, 0.,
            tiny, tiny, 0.,
        ];
        let mesh = Geometry::packed(&pack_mesh(&positions, Some(&normals)))
            .unwrap()
            .mesh()
            .unwrap();
        let half_diag = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(mesh.vertices[0].normal, Vertex::pack_normal([1., 0., 0.]));
        assert_eq!(mesh.vertices[1].normal, Vertex::pack_normal([0., -1., 0.]));
        assert_eq!(mesh.vertices[2].normal, Vertex::pack_normal([half_diag, half_diag, 0.]));

        let small_tri = [0., 0., 0., 1e-12, 0., 0., 0., 1e-12, 0.];
        let mesh = Geometry::packed(&pack_mesh(&small_tri, None))
            .unwrap()
            .mesh()
            .unwrap();
        for vertex in &mesh.vertices {
            assert_eq!(vertex.normal, Vertex::pack_normal([0., 0., 1.]));
        }

        let subnormal_sq = [1.5e-21, 1.5e-21, 0., 3., 4., 0., 0., 0., 0.];
        let mesh = Geometry::packed(&pack_mesh(&positions, Some(&subnormal_sq)))
            .unwrap()
            .mesh()
            .unwrap();
        assert_eq!(mesh.vertices[0].normal, Vertex::pack_normal([half_diag, half_diag, 0.]));
        assert_eq!(mesh.vertices[1].normal, Vertex::pack_normal([0.6, 0.8, 0.]));
        assert_eq!(mesh.vertices[2].normal, Vertex::pack_normal([0., 1., 0.]));
    }

    #[test]
    fn mesh_normalizes_overflowing_and_non_finite_normals() {
        let mesh = Geometry {
            positions: vec![0., 0., 0., 1., 0., 0., 0., 1., 0.],
            normals: Some(vec![
                1e20, 0., 0.,
                f32::INFINITY, 0., 0.,
                f32::NAN, 0., 0.,
            ]),
            colors: None,
            indices: None,
        }
        .mesh()
        .unwrap();
        assert_eq!(mesh.vertices[0].normal, Vertex::pack_normal([1., 0., 0.]));
        assert_eq!(mesh.vertices[1].normal, Vertex::pack_normal([0., 1., 0.]));
        assert_eq!(mesh.vertices[2].normal, Vertex::pack_normal([0., 1., 0.]));
    }
}
