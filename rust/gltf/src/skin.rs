use super::{
    math::*,
    scene::{Skin, sanitize},
    *,
};
use std::{cmp::Reverse, collections::BTreeSet};
pub(super) struct Joint {
    pub node: usize,
    pub parent: Option<usize>,
    pub name: String,
    pub inverse: Matrix,
}
pub(super) struct Skeleton {
    pub joints: Vec<Joint>,
    pub by_node: Vec<Vec<usize>>,
    pub rigid: Vec<Option<usize>>,
    pub maps: Vec<Vec<u16>>,
    pub rests: Vec<Option<Rest>>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Rest {
    pub place: Matrix,
    back: Matrix,
}
fn pairs(p: V4, q: V4) -> [f32; 6] {
    [
        p[0] * q[1] - q[0] * p[1],
        p[0] * q[2] - q[0] * p[2],
        p[0] * q[3] - q[0] * p[3],
        p[1] * q[2] - q[1] * p[2],
        p[1] * q[3] - q[1] * p[3],
        p[2] * q[3] - q[2] * p[3],
    ]
}
fn inverse(m: &Matrix) -> Option<Matrix> {
    let [a, b, c, d] = *m;
    let [va, vb, vc] = [a, b, c].map(xyz);
    let det = dot(va, cross(vb, vc));
    let [x, y, z] = [va, vb, vc].map(|v| dot(v, v).sqrt());
    if !(det.abs() > 1e-7 * (x * y * z)) {
        return None;
    }
    let (l, u) = (pairs(a, b), pairs(c, d));
    let first = l[0] * u[5] - l[1] * u[4] + l[2] * u[3];
    let scale = 1.0 / (first + l[3] * u[2] - l[4] * u[1] + l[5] * u[0]);
    let inv = [
        [
            b[1] * u[5] - b[2] * u[4] + b[3] * u[3],
            a[2] * u[4] - a[1] * u[5] - a[3] * u[3],
            d[1] * l[5] - d[2] * l[4] + d[3] * l[3],
            c[2] * l[4] - c[1] * l[5] - c[3] * l[3],
        ],
        [
            b[2] * u[2] - b[0] * u[5] - b[3] * u[1],
            a[0] * u[5] - a[2] * u[2] + a[3] * u[1],
            d[2] * l[2] - d[0] * l[5] - d[3] * l[1],
            c[0] * l[5] - c[2] * l[2] + c[3] * l[1],
        ],
        [
            b[0] * u[4] - b[1] * u[2] + b[3] * u[0],
            a[1] * u[2] - a[0] * u[4] - a[3] * u[0],
            d[0] * l[4] - d[1] * l[2] + d[3] * l[0],
            c[1] * l[2] - c[0] * l[4] - c[3] * l[0],
        ],
        [
            b[1] * u[1] - b[0] * u[3] - b[2] * u[0],
            a[0] * u[3] - a[1] * u[1] + a[2] * u[0],
            d[1] * l[1] - d[0] * l[3] - d[2] * l[0],
            c[0] * l[3] - c[1] * l[1] + c[2] * l[0],
        ],
    ]
    .map(|column| column.map(|v| v * scale));
    finite(&inv).then_some(inv)
}
fn translation(m: &Matrix, sign: f32) -> Matrix {
    let mut result = IDENTITY;
    for i in 0..3 {
        result[3][i] = m[3][i] * sign
    }
    result
}
fn close(a: &Matrix, b: &Matrix) -> bool {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .all(|(x, y)| (x - y).abs() <= 1e-4 * (1. + x.abs().max(y.abs())))
}
fn agree(skin: &Skin, leader: &Skin) -> bool {
    let binds = skin.joints.iter().zip(&skin.inverse_bind);
    let mut shared = binds.filter_map(|(node, bind)| {
        let i = leader.joints.iter().position(|j| j == node)?;
        Some(close(bind, &leader.inverse_bind[i]))
    });
    shared
        .next()
        .is_none_or(|is_same| is_same || shared.any(|v| v))
}
fn rests(used: &BTreeSet<usize>, scene: &Scene) -> Vec<Option<Rest>> {
    let mut skins: Vec<_> = used.iter().copied().collect();
    skins.sort_by_key(|&s| Reverse(scene.skins[s].joints.len()));
    let mut tops: Vec<_> = (0..scene.nodes.len()).collect();
    let mut sizes = vec![0; tops.len()];
    for &i in skins.iter().flat_map(|&s| &scene.skins[s].joints) {
        sizes[i] += 1
    }
    for &i in &scene.order {
        if let Some(top) = scene.nodes[i].parent.map(|p| tops[p])
            && sizes[top] > 0
        {
            tops[i] = top;
            sizes[top] += sizes[i]
        }
    }
    let mut leaders = vec![None; tops.len()];
    let mut rests = vec![None; scene.skins.len()];
    for s in skins {
        let skin = &scene.skins[s];
        let trees = skin.joints.iter().map(|&i| tops[i]);
        let leader = trees.clone().find_map(|top| leaders[top]);
        rests[s] = if let Some(l) = leader.filter(|&l| agree(skin, &scene.skins[l])) {
            rests[l]
        } else {
            let binds = skin.joints.iter().zip(&skin.inverse_bind);
            let top = binds.max_by_key(|(i, _)| (sizes[tops[**i]], Reverse(scene.ranks[**i])));
            top.and_then(|(&i, bind)| Rest::new(product(&scene.nodes[i].global, bind), skin, scene))
        };
        for top in trees {
            leaders[top].get_or_insert(s);
        }
    }
    rests
}
impl Rest {
    fn new(place: Matrix, skin: &Skin, scene: &Scene) -> Option<Self> {
        let miss = |place: &Matrix| {
            let binds = skin.joints.iter().zip(&skin.inverse_bind);
            let joints = binds.filter_map(|(&i, bind)| {
                let found = product(place, &inverse(bind)?);
                let pairs = found
                    .iter()
                    .flatten()
                    .zip(scene.nodes[i].global.iter().flatten());
                Some(pairs.map(|(a, b)| (a - b).abs()).sum::<f32>())
            });
            joints.sum::<f32>()
        };
        let is_point = place[..3].iter().all(|v| dot(xyz(*v), xyz(*v)) < 1e-8);
        let is_better = !is_point && !close(&place, &IDENTITY) && miss(&place) < miss(&IDENTITY);
        let back = inverse(&place).filter(|_| is_better)?;
        Some(Self { place, back })
    }
}
impl Skeleton {
    pub fn new(
        scene: &Scene,
        meshes: &[&Object<'_>],
        animated: &[bool],
        limits: Limits,
    ) -> Result<Self> {
        let n = scene.nodes.len();
        let mut used = BTreeSet::new();
        let mut below = vec![false; n];
        let mut needed = vec![false; n];
        for &i in scene.order.iter().rev() {
            let node = &scene.nodes[i];
            if node.active && node.mesh.is_some() {
                used.extend(node.skin);
                below[i] = true
            }
            if below[i] {
                if let Some(p) = node.parent {
                    below[p] = true
                }
                if animated[i] {
                    needed[i] = true
                }
            }
        }
        for &s in &used {
            for &j in &scene.skins[s].joints {
                needed[j] = true
            }
        }
        for &i in scene.order.iter().rev() {
            if needed[i]
                && let Some(p) = scene.nodes[i].parent
            {
                needed[p] = true
            }
        }
        let mut joints = Vec::new();
        let mut rigid = vec![None; n];
        let mut by_node = vec![Vec::new(); n];
        let limit = || LimitExceeded(format!("more than {} joints", limits.joints));
        for &i in &scene.order {
            let node = &scene.nodes[i];
            let parent = node.parent.and_then(|p| rigid[p]);
            rigid[i] = parent;
            if !needed[i] {
                continue;
            }
            if joints.len() >= limits.joints {
                return Err(limit());
            }
            rigid[i] = Some(joints.len());
            by_node[i].push(joints.len());
            joints.push(Joint {
                node: i,
                parent,
                name: node.name.clone(),
                inverse: inverse(&node.global).unwrap_or_else(|| translation(&node.global, -1.)),
            })
        }
        let mut claimed = vec![false; joints.len()];
        for &i in &scene.order {
            let node = &scene.nodes[i];
            if !node.active {
                continue;
            }
            let Some(mi) = node.mesh else { continue };
            let primitives = meshes[mi].list("primitives", limits.meshes)?;
            let skinned = node.skin.is_some()
                && primitives.iter().all(|p| {
                    p.object("attributes")
                        .is_some_and(|a| a.contains_key("JOINTS_0") && a.contains_key("WEIGHTS_0"))
                });
            if !skinned && let Some(j) = rigid[i] {
                claimed[j] = true
            }
        }
        let rests = rests(&used, scene);
        let mut moves = vec![None; joints.len()];
        let mut maps = vec![Vec::new(); scene.skins.len()];
        for s in used {
            let skin = &scene.skins[s];
            let mut map = Vec::with_capacity(skin.joints.len());
            for (&node, &matrix) in skin.joints.iter().zip(&skin.inverse_bind) {
                if !finite(&matrix) {
                    return Err(Malformed(format!(
                        "skin {s} inverse bind matrix is not finite"
                    )));
                }
                let base = rigid[node].ok_or_else(limit)?;
                if !claimed[base] {
                    claimed[base] = true;
                    joints[base].inverse = matrix;
                    moves[base] = rests[s]
                }
                let index = if let Some(&j) = by_node[node]
                    .iter()
                    .find(|&&j| moves[j] == rests[s] && close(&joints[j].inverse, &matrix))
                {
                    j
                } else {
                    if joints.len() >= limits.joints {
                        return Err(limit());
                    }
                    let name = sanitize(
                        Some(&joints[base].name),
                        &format!("joint{}", joints.len()),
                        (limits.name_bytes / 2).max(1),
                    ) + &format!("~{s}");
                    let id = joints.len();
                    by_node[node].push(id);
                    moves.push(rests[s]);
                    joints.push(Joint {
                        node,
                        parent: joints[base].parent,
                        name,
                        inverse: matrix,
                    });
                    id
                };
                map.push(u16::try_from(index).map_err(|_| limit())?)
            }
            maps[s] = map;
        }
        for (joint, rest) in joints.iter_mut().zip(moves) {
            if let Some(rest) = rest {
                joint.inverse = product(&joint.inverse, &rest.back)
            }
        }
        Ok(Self {
            joints,
            by_node,
            rigid,
            maps,
            rests,
        })
    }
    pub fn bind(&self, i: usize, scene: &Scene) -> Matrix {
        let global = scene.nodes[i].global;
        let Some(j) = self.rigid[i] else {
            return global;
        };
        let root = self.joints[j].node;
        let m = &scene.nodes[root].global;
        if inverse(m).is_some() {
            return global;
        }
        let mut transform = IDENTITY;
        let mut current = i;
        while current != root {
            let node = &scene.nodes[current];
            transform = product(
                &tqs(node.translation, node.rotation, node.scale),
                &transform,
            );
            let Some(p) = node.parent else { break };
            current = p;
        }
        product(&translation(m, 1.), &transform)
    }
    pub fn weights(
        &self,
        i: usize,
        scene: &Scene,
        attrs: &Object<'_>,
        vc: usize,
        store: &mut Store<'_>,
        what: &str,
    ) -> Result<Weights> {
        let count = store.accessors().len();
        let pair = |j: &str, w: &str| -> Result<Option<(usize, usize)>> {
            let Some(ji) = attrs.optional(j, count, what)? else {
                return Ok(None);
            };
            Ok(attrs.optional(w, count, what)?.map(|wi| (ji, wi)))
        };
        let mut result = Weights::default();
        if let Some(map) = scene.nodes[i]
            .skin
            .map(|k| &self.maps[k])
            .filter(|m| !m.is_empty())
            && let Some(first) = pair("JOINTS_0", "WEIGHTS_0")?
        {
            result.skinned = true;
            let mut sets = Vec::with_capacity(2);
            for (ji, wi) in std::iter::once(first).chain(pair("JOINTS_1", "WEIGHTS_1")?) {
                if store.accessors()[ji].count() != vc || store.accessors()[wi].count() != vc {
                    return Err(Malformed(format!(
                        "{what} skin attribute count differs from POSITION"
                    )));
                }
                sets.push((
                    store.uints(ji, &["VEC4"], &format!("{what} JOINTS"))?,
                    store.floats(wi, &["VEC4"], &format!("{what} WEIGHTS"))?,
                ));
            }
            result.joints.resize(vc * 4, 0);
            result.values.resize(vc * 4, 0.);
            for base in (0..vc * 4).step_by(4) {
                let mut candidates = [(0u16, 0f32); 8];
                let mut n = 0;
                for (js, ws) in &sets {
                    for k in base..base + 4 {
                        if ws[k] <= 0. {
                            continue;
                        }
                        let j = *map.get(js[k] as usize).ok_or_else(|| {
                            Malformed(format!("{what} joint index is out of range"))
                        })?;
                        candidates[n] = (j, ws[k]);
                        n += 1;
                    }
                }
                let mut sum = 0.;
                for offset in 0..n.min(4) {
                    let mut best = offset;
                    for k in offset + 1..n {
                        if candidates[k].1 > candidates[best].1 {
                            best = k
                        }
                    }
                    candidates.swap(best, offset);
                    sum += candidates[offset].1
                }
                if sum <= 1e-6 {
                    result.joints[base] = map[0];
                    result.values[base] = 1.
                } else if sum.is_finite() {
                    for (k, &(j, w)) in candidates[..n.min(4)].iter().enumerate() {
                        result.joints[base + k] = j;
                        result.values[base + k] = w / sum
                    }
                } else {
                    let sum: f64 = candidates[..n.min(4)].iter().map(|&(_, w)| f64::from(w)).sum();
                    for (k, &(j, w)) in candidates[..n.min(4)].iter().enumerate() {
                        result.joints[base + k] = j;
                        result.values[base + k] = (f64::from(w) / sum) as f32
                    }
                }
            }
        } else if let Some(id) = self.rigid[i] {
            let joint = u16::try_from(id).map_err(|_| LimitExceeded("too many joints".into()))?;
            result.joints.resize(vc * 4, 0);
            result.values.resize(vc * 4, 0.);
            for k in (0..vc * 4).step_by(4) {
                result.joints[k] = joint;
                result.values[k] = 1.
            }
        }
        Ok(result)
    }
}
#[derive(Default, Clone)]
pub(super) struct Weights {
    pub joints: Vec<u16>,
    pub values: Vec<f32>,
    pub skinned: bool,
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_joint_translation_does_not_hide_a_different_bind_scale() {
        use crate::checks::{CORNERS, model};
        use crate::testing::{Writer, payload};

        let mut w = Writer::default();
        w.bounded(&CORNERS, "VEC3");
        w.typed(&[0; 12], 5121, 12, "VEC4", "");
        w.floats(&[1., 0., 0., 0.].repeat(3), "VEC4");
        w.meshes.push(
            r#"{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}"#.into(),
        );
        w.nodes.push(r#"{"translation":[0,10000,0]}"#.into());
        let mut skins = Vec::new();
        for (i, scale) in [1., 2., 2.].into_iter().enumerate() {
            let mut bind = IDENTITY;
            bind[0][0] = scale;
            bind[3][1] = -10000.;
            let accessor = w.floats(bind.as_flattened(), "MAT4");
            skins.push(format!(
                r#"{{"joints":[0],"inverseBindMatrices":{accessor}}}"#
            ));
            w.nodes.push(format!(r#"{{"mesh":0,"skin":{i}}}"#));
        }
        w.extra.push(format!(r#""skins":[{}]"#, skins.join(",")));
        w.scene_nodes = vec![0, 1, 2, 3];
        let bytes = payload(&w.glb()).unwrap();
        let model = model(&bytes);
        assert_eq!(model.joints().len(), 2);
        let indices: Vec<_> = model
            .meshes()
            .iter()
            .map(|m| m.joint_indices[0][0])
            .collect();
        assert_eq!(indices, [0, 1, 1]);
    }

    #[test]
    fn a_flat_node_without_translation_binds_to_identity() {
        let flat = matrix(&[
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1.,
        ]);
        assert!(inverse(&flat).is_none());
        assert_eq!(translation(&flat, -1.), IDENTITY);
    }

    #[test]
    fn large_finite_skin_weights_normalize_without_overflowing_f32() {
        use crate::checks::{CORNERS, model};
        use crate::testing::{Writer, payload};

        let mut w = Writer::default();
        w.bounded(&CORNERS, "VEC3");
        w.typed(&[0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 2, 3], 5121, 12, "VEC4", "");
        w.floats(
            &[
                f32::MAX, f32::MAX, 0., 0.,
                3e38, 1e38, 0., 0.,
                1e38, 1e38, 1e38, 1e38,
            ],
            "VEC4",
        );
        w.meshes.push(
            r#"{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}"#.into(),
        );
        for _ in 0..4 {
            w.nodes.push("{}".into());
        }
        w.extra.push(r#""skins":[{"joints":[0,1,2,3]}]"#.into());
        w.nodes.push(r#"{"mesh":0,"skin":0}"#.into());
        w.scene_nodes = vec![0, 1, 2, 3, 4];
        let bytes = payload(&w.glb()).expect("valid glTF with large finite skin weights");
        let model = model(&bytes);
        let weights: Vec<f32> = model.meshes()[0].joint_weights.floats().collect();
        let expected = [
            0.5, 0.5, 0.0, 0.0,
            0.75, 0.25, 0.0, 0.0,
            0.25, 0.25, 0.25, 0.25,
        ];
        assert_eq!(weights.len(), expected.len());
        for (actual, target) in weights.iter().zip(expected) {
            assert!((actual - target).abs() < 1e-6, "{weights:?} != {expected:?}");
        }
    }
}
