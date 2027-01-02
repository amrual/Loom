use super::BucketQueue;

const PER_UNIT: f32 = 4.0;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, limit: u64) -> f32 {
        (self.next() % limit) as f32
    }
}

fn comes_later(one: (f32, f32, u32), other: (f32, f32, u32)) -> bool {
    (one.0, other.1, one.2) > (other.0, one.1, other.2)
}

#[test]
fn pops_by_score_then_higher_cost_then_node_between_pushes() {
    let mut random = Random(11);
    let mut queue = BucketQueue::default();
    for round in 1..=60 {
        queue.start(0.0, PER_UNIT);
        let mut waiting: Vec<(f32, f32, u32)> = Vec::new();
        for _ in 0..round * 12 {
            if waiting.is_empty() || random.next() % 5 < 3 {
                let (score, cost) = (random.below(9) * 0.5, random.below(7) * 0.25);
                let item = (score, cost, (random.next() % 40) as u32);
                queue.push(item.2, score, cost, PER_UNIT);
                let place = waiting.iter().position(|&other| comes_later(other, item)).unwrap_or(waiting.len());
                waiting.insert(place, item);
            } else {
                let (_, cost, node) = waiting.remove(0);
                assert_eq!(queue.pop(), Some((node, cost)));
            }
        }
        queue.start(0.0, PER_UNIT);
        assert_eq!(queue.pop(), None);
    }
}

#[test]
fn pops_everything_by_score_then_higher_cost_then_node() {
    let mut random = Random(31);
    let mut queue = BucketQueue::default();
    queue.start(0.0, PER_UNIT);
    let mut expected = Vec::new();
    for _ in 0..400 {
        let score = random.below(12);
        let node = (random.next() % 50) as u32;
        let cost = score.min(random.below(6));
        expected.push((score, -cost, node));
        queue.push(node, score, cost, PER_UNIT);
    }
    expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for (_, cost, node) in expected {
        assert_eq!(queue.pop(), Some((node, -cost)));
    }
    assert_eq!(queue.pop(), None);
}

#[test]
fn a_start_with_another_scale_leaves_nothing_of_the_last_search() {
    let mut random = Random(5);
    let mut queue = BucketQueue::default();
    for (round, per_unit) in [16.0, 0.5, 4.0, 40.0].into_iter().cycle().take(200).enumerate() {
        let mut new = BucketQueue::default();
        queue.start(0.0, per_unit);
        new.start(0.0, per_unit);
        let count = [1, 8, 63, 64, 200][round % 5];
        for node in 0..count {
            let score = random.below(20);
            queue.push(node, score, 0.0, per_unit);
            new.push(node, score, 0.0, per_unit);
        }
        for _ in 0..count / 2 {
            assert_eq!(queue.pop(), new.pop());
        }
    }
}

#[test]
fn pops_scores_beyond_the_ring_span_in_order() {
    let mut queue = BucketQueue::default();
    let per_unit = 16.0;
    queue.start(0.0, per_unit);
    let items = [
        (1u32, 64.25f32, 1.0f32),
        (2, 1.0, 0.5),
        (3, 128.5, 2.0),
        (4, 64.25, 3.0),
        (5, 1000.0, 4.0),
        (6, 0.25, 0.0),
        (7, 64.0, 1.5),
        (8, 63.9375, 0.25),
    ];
    for &(node, score, cost) in &items {
        queue.push(node, score, cost, per_unit);
    }
    let mut expected = items.to_vec();
    expected.sort_by(|&a, &b| (a.1, -a.2, a.0).partial_cmp(&(b.1, -b.2, b.0)).unwrap());
    for (node, _, cost) in expected {
        assert_eq!(queue.pop(), Some((node, cost)));
    }
    assert_eq!(queue.pop(), None);
}

#[test]
fn pops_far_and_near_scores_interleaved_after_advancing() {
    let mut queue = BucketQueue::default();
    let per_unit = 4.0;
    queue.start(10.0, per_unit);
    queue.push(1, 266.25, 1.0, per_unit);
    queue.push(2, 11.0, 0.5, per_unit);
    assert_eq!(queue.pop(), Some((2, 0.5)));
    queue.push(3, 266.25, 2.0, per_unit);
    queue.push(4, 522.25, 3.0, per_unit);
    queue.push(5, 266.0, 0.25, per_unit);
    assert_eq!(queue.pop(), Some((5, 0.25)));
    assert_eq!(queue.pop(), Some((3, 2.0)));
    assert_eq!(queue.pop(), Some((1, 1.0)));
    assert_eq!(queue.pop(), Some((4, 3.0)));
    assert_eq!(queue.pop(), None);
    queue.start(0.0, per_unit);
    assert_eq!(queue.pop(), None);
}
