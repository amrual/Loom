use std::collections::{BTreeMap, HashMap, HashSet};

use loom_physics::coloring::{ColoringContact, ContactColoring};
use loom_physics::contact_ends::ContactEnds;
use loom_physics::islands::{
    BodyFlags, BodyIslands, CONTACT_TOUCHING, IslandContact, IslandJoint, IslandSim, IslandState,
};
use loom_physics::math::{Aabb, SWIFT_FLOAT_PI, V3};
use loom_physics::pair_map::{PairMap, pair_key};
use loom_physics::softness::ContactSoftness;
use loom_physics::tree::{BoxTree, TreePath};

struct Random {
    state: u64,
}

impl Random {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> f32 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.state >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn vector(&mut self, reach: f32) -> V3 {
        V3::new(
            self.range(-reach, reach),
            self.range(-reach, reach),
            self.range(-reach, reach),
        )
    }

    fn aabb(&mut self) -> Aabb {
        let center = self.vector(12.0);
        let half = V3::new(
            self.range(0.1, 2.0),
            self.range(0.1, 2.0),
            self.range(0.1, 2.0),
        );
        Aabb::new(center - half, center + half)
    }
}

fn verify_tree_invariants(tree: &BoxTree, expected_count: usize) {
    assert_eq!(tree.leaf_count, expected_count);
    if expected_count == 0 {
        assert_eq!(tree.root, -1);
        return;
    }
    assert_ne!(tree.root, -1);
    assert_eq!(tree.nodes[tree.root as usize].parent, -1);
    let mut stack = vec![tree.root];
    let mut seen_leaves = 0usize;
    while let Some(id) = stack.pop() {
        let node = tree.nodes[id as usize];
        if node.is_leaf() {
            assert_eq!(node.child1, -1);
            assert_eq!(node.child2, -1);
            assert_eq!(node.height, 0);
            seen_leaves += 1;
        } else {
            let c1 = tree.nodes[node.child1 as usize];
            let c2 = tree.nodes[node.child2 as usize];
            assert_eq!(c1.parent, id);
            assert_eq!(c2.parent, id);
            assert!(node.bounds.contains(c1.bounds));
            assert!(node.bounds.contains(c2.bounds));
            assert_eq!(node.height, 1 + c1.height.max(c2.height));
            stack.push(node.child1);
            stack.push(node.child2);
        }
    }
    assert_eq!(seen_leaves, expected_count);
}

fn changing_tree<F>(r: &mut Random, mut check: F)
where
    F: FnMut(&BoxTree, &BTreeMap<i32, Aabb>, &mut Random),
{
    let mut tree = BoxTree::new();
    let mut leaves: BTreeMap<i32, i32> = BTreeMap::new();
    let mut boxes: BTreeMap<i32, Aabb> = BTreeMap::new();
    check(&tree, &boxes, r);
    for round in 0..240 {
        let item = r.range(0.0, 60.0) as i32;
        if let Some(&leaf) = leaves.get(&item) {
            match round % 3 {
                0 => {
                    tree.remove(leaf);
                    leaves.remove(&item);
                    boxes.remove(&item);
                }
                1 => {
                    let b = r.aabb();
                    boxes.insert(item, b);
                    tree.move_leaf(leaf, b);
                }
                _ => {
                    let b = boxes[&item].union(r.aabb());
                    boxes.insert(item, b);
                    tree.enlarge(leaf, b);
                    if round % 2 == 0 {
                        tree.rebuild();
                    }
                }
            }
        } else {
            let b = r.aabb();
            boxes.insert(item, b);
            let leaf = tree.insert(b, item);
            leaves.insert(item, leaf);
        }
        verify_tree_invariants(&tree, boxes.len());
        check(&tree, &boxes, r);
    }
    let ordered: Vec<(i32, i32)> = leaves.into_iter().collect();
    for (item, leaf) in ordered {
        tree.remove(leaf);
        boxes.remove(&item);
        verify_tree_invariants(&tree, boxes.len());
        check(&tree, &boxes, r);
    }
    assert_eq!(tree.root, -1);
}

#[test]
fn box_visits_every_overlapping_leaf_once_while_the_tree_changes() {
    let mut random = Random::new(11);
    changing_tree(&mut random, |tree, boxes, r| {
        let area = r.aabb().inflated(2.0);
        let mut visited: Vec<i32> = Vec::new();
        tree.visit(area, |id| visited.push(id));
        visited.sort_unstable();
        let mut expected: Vec<i32> = boxes
            .iter()
            .filter(|(_, b)| b.overlaps(area))
            .map(|(&k, _)| k)
            .collect();
        expected.sort_unstable();
        assert_eq!(visited, expected);
    });
}

#[test]
fn path_visits_the_leaves_it_crosses() {
    let mut random = Random::new(12);
    let mut turn = 0usize;
    changing_tree(&mut random, |tree, boxes, r| {
        turn += 1;
        let mut path = r.vector(20.0);
        if !turn.is_multiple_of(4) {
            path.set_axis(turn % 3, 0.0);
        }
        if turn % 8 == 1 {
            path.set_axis((turn + 1) % 3, 0.0);
        }
        let from = r.vector(12.0);
        let extents = if turn.is_multiple_of(2) {
            V3::ZERO
        } else {
            V3::new(0.5, 0.25, 0.75)
        };
        let limit = r.range(0.2, 1.0);
        let mut visited: Vec<i32> = Vec::new();
        let mut i = tree.root;
        let line = TreePath::new(from, from + path, extents);
        while let Some(item) = tree.next_crossing(&mut i, &line, limit) {
            visited.push(item);
        }
        let unique: HashSet<i32> = visited.iter().copied().collect();
        assert_eq!(unique.len(), visited.len());
        for (&item, &b) in boxes {
            let mut enter = 0.0f64;
            let mut exit = limit as f64;
            let mut gap = 0.0f64;
            for axis in 0..3 {
                let low = (b.lower.axis(axis) - extents.axis(axis) - from.axis(axis)) as f64;
                let high = (b.upper.axis(axis) + extents.axis(axis) - from.axis(axis)) as f64;
                if path.axis(axis) == 0.0 {
                    gap = gap.max(low).max(-high);
                    continue;
                }
                let a = low / (path.axis(axis) as f64);
                let c = high / (path.axis(axis) as f64);
                enter = enter.max(a.min(c));
                exit = exit.min(a.max(c));
            }
            if gap == 0.0 && enter + 1e-4 < exit {
                assert!(unique.contains(&item), "missing {item} on turn {turn}");
            }
            if gap > 1e-4 || enter > exit + 1e-4 {
                assert!(!unique.contains(&item), "unexpected {item} on turn {turn}");
            }
        }
    });
    assert!(turn > 240);
}

#[test]
fn path_follows_a_shrinking_limit() {
    let mut tree = BoxTree::new();
    for i in 0..64 {
        let x = ((i * 37) % 64) as f32;
        tree.insert(
            Aabb::new(V3::new(x, -1.0, -1.0), V3::new(x + 0.5, 1.0, 1.0)),
            x as i32,
        );
    }
    let mut nearest = i32::MAX;
    let mut visits = 0usize;
    let mut i = tree.root;
    let line = TreePath::ray(V3::new(-1.0, 0.0, 0.0), V3::new(63.0, 0.0, 0.0));
    loop {
        let limit = if nearest == i32::MAX {
            1.0
        } else {
            (nearest + 1) as f32 / 64.0
        };
        let Some(item) = tree.next_crossing(&mut i, &line, limit) else {
            break;
        };
        visits += 1;
        nearest = nearest.min(item);
    }
    assert_eq!(nearest, 0);
    assert!(visits < 64);
}

#[test]
fn path_along_a_face_survives_a_vanishing_slope() {
    let slopes = [
        0.0f32,
        f32::from_bits(1),
        f32::MIN_POSITIVE / 8.0,
        f32::MIN_POSITIVE,
    ];
    for axis in 0..3 {
        let mut tree = BoxTree::new();
        let mut split = V3::splat(1.0);
        split.set_axis(axis, 0.0);
        tree.insert(Aabb::new(-split, V3::splat(1.0)), 1);
        tree.insert(Aabb::new(V3::splat(-1.0), split), 2);
        for &slope in &slopes {
            for &side in &[1.0f32, -1.0f32] {
                for step in 1..=2 {
                    let mut from = V3::ZERO;
                    let mut to = V3::ZERO;
                    from.set_axis((axis + step) % 3, 2.0 * side);
                    to.set_axis((axis + step) % 3, -2.0 * side);
                    to.set_axis(axis, slope * side);
                    let mut visited = Vec::new();
                    let mut i = tree.root;
                    let line = TreePath::ray(from, to);
                    while let Some(item) = tree.next_crossing(&mut i, &line, 1.0) {
                        visited.push(item);
                    }
                    let expected = if side > 0.0 { 1 } else { 2 };
                    assert!(
                        visited.contains(&expected),
                        "slope {} on axis {}",
                        to.axis(axis),
                        axis
                    );
                    if slope == 0.0 {
                        assert_eq!(visited.len(), 2);
                    }
                }
            }
        }
    }
}

#[test]
fn tree_enlarge_rebuild_degenerate_and_avl_balance() {
    let mut tree = BoxTree::new();
    let mut leaves = Vec::new();
    for i in 0..32 {
        let b = Aabb::new(V3::new(0.0, 0.0, 0.0), V3::new(1.0, 1.0, 1.0));
        leaves.push(tree.insert(b, i));
    }
    for (idx, &leaf) in leaves.iter().enumerate() {
        let f = idx as f32 * 0.01;
        tree.enlarge(leaf, Aabb::new(V3::new(-f, -f, -f), V3::new(1.0 + f, 1.0 + f, 1.0 + f)));
    }
    tree.rebuild();
    verify_tree_invariants(&tree, 32);
    assert!(tree.bytes() >= tree.nodes.capacity() * core::mem::size_of::<loom_physics::tree::BoxTreeNode>());
    let mut visited = Vec::new();
    tree.visit(Aabb::new(V3::ZERO, V3::splat(0.5)), |id| visited.push(id));
    visited.sort_unstable();
    assert_eq!(visited, (0..32).collect::<Vec<i32>>());

    let mut chain = BoxTree::new();
    for i in 0..64 {
        let x = i as f32 * 2.0;
        chain.insert(Aabb::new(V3::new(x, 0.0, 0.0), V3::new(x + 1.0, 1.0, 1.0)), i);
    }
    verify_tree_invariants(&chain, 64);
    assert!(chain.nodes[chain.root as usize].height <= 9);
}

#[test]
fn softness_values_and_rigid_behavior() {
    assert_eq!(ContactSoftness::default(), ContactSoftness::RIGID);
    assert_eq!(ContactSoftness::RIGID.bias_rate, 0.0);
    assert_eq!(ContactSoftness::RIGID.mass_scale, 1.0);
    assert_eq!(ContactSoftness::RIGID.impulse_scale, 0.0);
    assert_eq!(
        ContactSoftness::from_frequency(0.0, 10.0, 1.0 / 60.0),
        ContactSoftness::RIGID
    );

    let hertz = 30.0f32;
    let zeta = 10.0f32;
    let h = 1.0f32 / 60.0;
    let s = ContactSoftness::from_frequency(hertz, zeta, h);
    let omega = 2.0 * SWIFT_FLOAT_PI * hertz;
    let a1 = 2.0 * zeta + h * omega;
    let a2 = h * omega * a1;
    let a3 = 1.0 / (1.0 + a2);
    assert_eq!(s.bias_rate, omega / a1);
    assert_eq!(s.mass_scale, a2 * a3);
    assert_eq!(s.impulse_scale, a3);
    assert!((s.mass_scale + s.impulse_scale - 1.0).abs() < 1e-6);
}

#[test]
fn pair_map_operations_rehash_and_backward_shift() {
    assert_eq!(pair_key(3, 7), pair_key(7, 3));
    assert_eq!(pair_key(3, 7), (3u64 << 32) | 7u64);
    assert_eq!(pair_key(0, 0), 0);

    let default_map = PairMap::new();
    assert!(default_map.is_empty());
    assert_eq!(default_map.len(), 0);
    assert_eq!(default_map.bytes(), 512 * 12);

    let mut map = PairMap::with_capacity(4);
    assert_eq!(map.bytes(), 16 * 12);
    assert_eq!(map.find(pair_key(1, 2)), -1);
    map.update(pair_key(1, 2), 99);
    assert_eq!(map.find(pair_key(1, 2)), -1);
    map.remove(pair_key(1, 2));
    assert_eq!(map.len(), 0);

    let mut reference: HashMap<u64, i32> = HashMap::new();
    let mut r = Random::new(42);
    for step in 0..2000 {
        let a = (r.range(0.0, 40.0) as i32).max(0);
        let b = (r.range(0.0, 40.0) as i32).max(0);
        let k = pair_key(a, b);
        match step % 5 {
            0 | 1 => {
                let v = step;
                map.insert(k, v);
                reference.insert(k, v);
            }
            2 => {
                let v = step + 10_000;
                map.update(k, v);
                if let Some(entry) = reference.get_mut(&k) {
                    *entry = v;
                }
            }
            3 => {
                map.remove(k);
                reference.remove(&k);
            }
            _ => {
                let expected = reference.get(&k).copied().unwrap_or(-1);
                assert_eq!(map.find(k), expected);
            }
        }
        assert_eq!(map.len(), reference.len());
    }
    for (&k, &v) in &reference {
        assert_eq!(map.find(k), v);
    }
    assert_eq!(map.bytes() % 12, 0);
    assert!((map.bytes() / 12).is_power_of_two());

    let keys: Vec<u64> = reference.keys().copied().collect();
    for k in keys {
        map.remove(k);
        assert_eq!(map.find(k), -1);
    }
    assert!(map.is_empty());

    map.insert(pair_key(10, 20), 5);
    map.clear();
    assert!(map.is_empty());
    assert_eq!(map.find(pair_key(10, 20)), -1);
}

#[test]
fn pair_map_ignores_empty_sentinel() {
    let mut map = PairMap::with_capacity(4);
    let initial_bytes = map.bytes();
    assert_eq!(map.find(PairMap::EMPTY), -1);
    map.update(PairMap::EMPTY, 99);
    assert_eq!(map.find(PairMap::EMPTY), -1);
    map.remove(PairMap::EMPTY);
    assert!(map.is_empty());
    assert_eq!(map.len(), 0);

    for value in 0..32 {
        map.insert(PairMap::EMPTY, value);
    }
    assert!(map.is_empty());
    assert_eq!(map.len(), 0);
    assert_eq!(map.bytes(), initial_bytes);
    assert_eq!(map.find(PairMap::EMPTY), -1);

    map.insert(pair_key(1, 2), 7);
    map.remove(PairMap::EMPTY);
    assert_eq!(map.len(), 1);
    assert_eq!(map.find(pair_key(1, 2)), 7);
}

#[derive(Clone, Debug)]
struct MockState {
    flags: u32,
    moving: bool,
    stopped: bool,
}

impl IslandState for MockState {
    fn flags(&self) -> u32 {
        self.flags
    }

    fn set_flags(&mut self, flags: u32) {
        self.flags = flags;
    }

    fn is_moving(&self) -> bool {
        self.moving
    }

    fn stop(&mut self) {
        self.flags &= !BodyFlags::AWAKE;
        self.moving = false;
        self.stopped = true;
    }
}

#[derive(Clone, Debug)]
struct MockSim {
    sleep_time: f32,
}

impl IslandSim for MockSim {
    fn sleep_time(&self) -> f32 {
        self.sleep_time
    }

    fn set_sleep_time(&mut self, time: f32) {
        self.sleep_time = time;
    }
}

#[derive(Clone, Debug)]
struct MockContact {
    body_a: i32,
    body_b: i32,
    flags: u8,
    color: u8,
    points: usize,
}

impl IslandContact for MockContact {
    fn body_a(&self) -> i32 {
        self.body_a
    }

    fn body_b(&self) -> i32 {
        self.body_b
    }

    fn flags(&self) -> u8 {
        self.flags
    }
}

impl ColoringContact for MockContact {
    fn body_a(&self) -> i32 {
        self.body_a
    }

    fn body_b(&self) -> i32 {
        self.body_b
    }

    fn flags(&self) -> u8 {
        self.flags
    }

    fn color(&self) -> u8 {
        self.color
    }

    fn set_color(&mut self, color: u8) {
        self.color = color;
    }
}

#[derive(Clone, Debug)]
struct MockJoint {
    body_a: i32,
    body_b: i32,
    alive: bool,
    motor: bool,
}

impl IslandJoint for MockJoint {
    fn alive(&self) -> bool {
        self.alive
    }
}

#[test]
fn body_flags_and_union_find_semantics() {
    assert_eq!(BodyFlags::ALIVE, 1);
    assert_eq!(BodyFlags::AWAKE, 2);
    assert_eq!(BodyFlags::BULLET, 4);
    assert_eq!(BodyFlags::FIXED_ROTATION, 8);
    assert_eq!(BodyFlags::SLEEP_ENABLED, 32);
    assert_eq!(BodyFlags::DYNAMIC, 64);
    assert_eq!(BodyFlags::KINEMATIC, 128);

    let mut islands = BodyIslands::new();
    islands.resize(6);
    for i in 0..6 {
        islands.set_parent(i, i);
    }
    islands.join(4, 2);
    islands.join(5, 4);
    islands.join(3, 5);
    assert_eq!(islands.root(5), 2);
    assert_eq!(islands.parent(5), 2);
    assert_eq!(islands.root(3), 2);
    assert_eq!(islands.root(1), 1);
    assert!(islands.bytes() >= 6 * 8);
}

#[test]
fn islands_sleep_world_wakes_connected_sleeping_chain_and_handles_kinematics() {
    let dyn_awake = BodyFlags::ALIVE | BodyFlags::DYNAMIC | BodyFlags::AWAKE;
    let dyn_sleep = BodyFlags::ALIVE | BodyFlags::DYNAMIC;
    let kin_awake = BodyFlags::ALIVE | BodyFlags::KINEMATIC | BodyFlags::AWAKE;

    let mut states = vec![
        MockState {
            flags: dyn_awake,
            moving: true,
            stopped: false,
        },
        MockState {
            flags: dyn_sleep,
            moving: false,
            stopped: false,
        },
        MockState {
            flags: dyn_sleep,
            moving: false,
            stopped: false,
        },
        MockState {
            flags: kin_awake,
            moving: true,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: false,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: false,
            stopped: false,
        },
    ];
    let mut sims = vec![
        MockSim { sleep_time: 0.1 },
        MockSim { sleep_time: 1.0 },
        MockSim { sleep_time: 1.0 },
        MockSim { sleep_time: 0.6 },
        MockSim { sleep_time: 0.8 },
        MockSim { sleep_time: 0.9 },
    ];
    let contacts = vec![
        MockContact {
            body_a: 0,
            body_b: 1,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 1,
        },
        MockContact {
            body_a: 3,
            body_b: 4,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 1,
        },
    ];
    let joints = vec![MockJoint {
        body_a: 1,
        body_b: 2,
        alive: true,
        motor: false,
    }];

    let mut islands = BodyIslands::new();
    let mut awake = vec![0, 3, 4, 5];
    let mut solved_contacts = vec![0, 1];
    let mut active_joints = vec![0];
    let mut platform_slept = Vec::new();

    let awake_count = islands.sleep_world(
        &mut awake,
        &mut states,
        &mut sims,
        &contacts,
        &mut solved_contacts,
        CONTACT_TOUCHING,
        &joints,
        &mut active_joints,
        0.5,
        |body, st, _| {
            platform_slept.push(body);
            st[body as usize].stop();
        },
        |j, st, sm| {
            let joint = &joints[j as usize];
            if joint.motor {
                if (st[joint.body_a as usize].flags() & BodyFlags::DYNAMIC) != 0 {
                    sm[joint.body_a as usize].set_sleep_time(0.0);
                }
                if (st[joint.body_b as usize].flags() & BodyFlags::DYNAMIC) != 0 {
                    sm[joint.body_b as usize].set_sleep_time(0.0);
                }
            }
            (joint.body_a, joint.body_b)
        },
    );

    assert_eq!(awake_count, 4);
    assert_ne!(states[0].flags & BodyFlags::AWAKE, 0);
    assert_ne!(states[1].flags & BodyFlags::AWAKE, 0);
    assert_eq!(sims[1].sleep_time, 0.0);
    assert_ne!(states[2].flags & BodyFlags::AWAKE, 0);
    assert_eq!(sims[2].sleep_time, 0.0);
    assert_eq!(platform_slept, vec![3]);
    assert_eq!(states[3].flags & BodyFlags::AWAKE, 0);
    assert_ne!(states[4].flags & BodyFlags::AWAKE, 0);
    assert_eq!(sims[4].sleep_time, 0.0);
    assert_eq!(states[5].flags & BodyFlags::AWAKE, 0);
    assert!(states[5].stopped);
}

#[test]
fn contact_coloring_rules_layout_and_overflow() {
    assert_eq!(ContactColoring::OVERFLOW, 24);
    assert_eq!(ContactColoring::SHARED, 20);
    assert_eq!(ContactColoring::LANES, 4);

    let mut coloring = ContactColoring::new(4);
    coloring.begin(10);

    assert_eq!(coloring.pick(0, 1, false, false), ContactColoring::OVERFLOW);
    assert_eq!(coloring.pick(0, 1, true, false), 1);
    assert_eq!(coloring.pick(0, 1, true, true), 0);
    assert_eq!(coloring.pick(0, 1, true, true), 2);

    let mut full = ContactColoring::new(4);
    full.begin(30);
    for i in 0..20 {
        assert_eq!(full.pick(0, i + 1, true, true), i);
    }
    assert_eq!(full.pick(0, 21, true, true), ContactColoring::OVERFLOW);
    for expected in 20..24 {
        assert_eq!(full.pick(0, 25, true, false), expected);
    }
    assert_eq!(full.pick(0, 25, true, false), ContactColoring::OVERFLOW);

    let dyn_awake = BodyFlags::ALIVE | BodyFlags::DYNAMIC | BodyFlags::AWAKE;
    let stat = BodyFlags::ALIVE;
    let states = vec![
        MockState {
            flags: stat,
            moving: false,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: true,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: true,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: true,
            stopped: false,
        },
        MockState {
            flags: dyn_awake,
            moving: true,
            stopped: false,
        },
    ];
    let mut contacts = vec![
        MockContact {
            body_a: 1,
            body_b: 2,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 2,
        },
        MockContact {
            body_a: 3,
            body_b: 4,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 2,
        },
        MockContact {
            body_a: 1,
            body_b: 0,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 3,
        },
        MockContact {
            body_a: 0,
            body_b: 0,
            flags: CONTACT_TOUCHING,
            color: 0,
            points: 1,
        },
        MockContact {
            body_a: 2,
            body_b: 3,
            flags: 0,
            color: 0,
            points: 4,
        },
    ];
    let mut solved = Vec::new();
    let (bundles, total_points) =
        coloring.color_contacts(&mut contacts, &states, &mut solved, states.len(), 3, |c, _| {
            c.points
        });

    assert_eq!(solved, vec![0, 1, 2]);
    assert_eq!(bundles, 2);
    assert_eq!(total_points, 5);

    let c0_range = coloring.bundles_of(0);
    assert_eq!(c0_range.len(), 1);
    let b0 = c0_range.start;
    assert_eq!(coloring.span(b0), (0, 2));
    assert_eq!(coloring.slots[b0 * 4], 0);
    assert_eq!(coloring.slots[b0 * 4 + 1], 1);
    assert_eq!(coloring.slots[b0 * 4 + 2], -1);
    assert_eq!(coloring.slots[b0 * 4 + 3], -1);

    let c1_range = coloring.bundles_of(1);
    assert_eq!(c1_range.len(), 1);
    let b1 = c1_range.start;
    assert_eq!(coloring.span(b1), (2, 3));
    assert_eq!(coloring.slots[b1 * 4], 2);
    assert_eq!(coloring.slots[b1 * 4 + 1], -1);

    assert!(coloring.bundles_of(ContactColoring::OVERFLOW).is_empty());
    assert!(coloring.bytes() > 0);

    let mut overflow_coloring = ContactColoring::new(4);
    overflow_coloring.begin(2);
    let k0 = overflow_coloring.count(ContactColoring::OVERFLOW, 2);
    let k1 = overflow_coloring.count(ContactColoring::OVERFLOW, 2);
    let (ob, op) = overflow_coloring.lay_out();
    assert_eq!(ob, 2);
    assert_eq!(op, 4);
    overflow_coloring.place(10, k0);
    overflow_coloring.place(11, k1);
    assert_eq!(overflow_coloring.bundles_of(ContactColoring::OVERFLOW), 0..2);
    assert_eq!(overflow_coloring.span(0), (0, 2));
    assert_eq!(overflow_coloring.span(1), (2, 2));
    assert_eq!(overflow_coloring.slots, vec![10, -1, -1, -1, 11, -1, -1, -1]);
}

#[test]
fn contact_ends_linked_lists_swap_remove_and_limits() {
    assert_eq!(ContactEnds::FEWEST, 256);
    assert_eq!(ContactEnds::ENOUGH, 512);

    let mut ends = ContactEnds::new();
    let mut pairs: Vec<(i32, i32)> = Vec::new();
    let bodies = 12usize;
    ends.fill(bodies, pairs.iter().copied());
    assert_eq!(ends.body_count(), bodies);
    assert!(ends.is_empty());

    let mut r = Random::new(99);
    for step in 0..800 {
        if pairs.is_empty() || (pairs.len() < 80 && r.next() < 0.6) {
            let a = (r.range(0.0, bodies as f32) as i32).clamp(0, bodies as i32 - 1);
            let mut b = (r.range(0.0, bodies as f32) as i32).clamp(0, bodies as i32 - 1);
            if a == b {
                b = (b + 1) % bodies as i32;
            }
            pairs.push((a, b));
            ends.add(a, b);
        } else {
            let idx = (r.range(0.0, pairs.len() as f32) as usize).min(pairs.len() - 1);
            let (a, b) = pairs[idx];
            let (last_a, last_b) = *pairs.last().unwrap();
            pairs.swap_remove(idx);
            ends.remove(idx, a, b, last_a, last_b);
        }
        assert_eq!(ends.len(), pairs.len());
        if step % 20 == 0 {
            for body in 0..bodies as i32 {
                let expected: Vec<i32> = pairs
                    .iter()
                    .enumerate()
                    .filter(|&(_, &(a, b))| a == body || b == body)
                    .map(|(i, _)| i as i32)
                    .collect();
                assert_eq!(ends.contacts_of(body, expected.len()), Some(expected.clone()));
                if !expected.is_empty() {
                    assert_eq!(ends.contacts_of(body, expected.len() - 1), None);
                } else {
                    assert_eq!(ends.contacts_of(body, 0), Some(Vec::new()));
                }
            }
        }
    }

    ends.add_body();
    assert_eq!(ends.body_count(), bodies + 1);
    assert_eq!(ends.contacts_of(bodies as i32, 10), Some(Vec::new()));
    assert!(ends.bytes() > 0);

    ends.clear();
    assert!(ends.is_empty());
    assert_eq!(ends.body_count(), 0);
}
