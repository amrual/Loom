use crate::model::{ExprId, PropertyValue, SlotId};
use std::borrow::Cow;

pub(crate) enum Reads {
    Inline([SlotId; 2]),
    Other(Box<[SlotId]>),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Reads>() <= 16);

impl Reads {
    fn new(slots: &[SlotId]) -> Self {
        match slots {
            &[slot] => Self::Inline([slot, slot]),
            &[a, b] if a != b => Self::Inline([a, b]),
            slots => Self::Other(slots.into()),
        }
    }

    fn slots(&self) -> &[SlotId] {
        match self {
            Self::Inline(pair) if pair[0] == pair[1] => &pair[..1],
            Self::Inline(pair) => pair,
            Self::Other(slots) => slots,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Source {
    Expression(ExprId),
    Binding(SlotId),
    Fixed,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Consumer>() <= 40);

pub(crate) struct Consumer {
    pub instance: u32,
    pub property: usize,
    pub source: Source,
    reads: Reads,
}

impl Clone for Reads {
    fn clone(&self) -> Self {
        Self::new(self.slots())
    }
}

impl Consumer {
    pub(crate) fn slots(&self) -> &[SlotId] {
        self.reads.slots()
    }

    pub(crate) fn reads_any(&self, slots: &[SlotId]) -> bool {
        let own = self.reads.slots();
        if own.len() > 8 {
            slots.iter().any(|slot| own.binary_search_by_key(&slot.0, |known| known.0).is_ok())
        } else {
            own.iter().any(|slot| slots.contains(slot))
        }
    }

    pub(crate) fn updated_reads(&self, reads: &mut Vec<SlotId>) -> Option<Reads> {
        reads.sort_unstable_by_key(|s| s.0);
        reads.dedup();
        (self.reads.slots() != reads.as_slice()).then(|| Reads::new(reads))
    }
}

enum Readers {
    Empty,
    One(usize),
    Two([usize; 2]),
    Many(Vec<usize>),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Readers>() <= size_of::<Vec<usize>>());

impl Readers {
    fn as_slice(&self) -> &[usize] {
        match self {
            Self::Empty => &[],
            Self::One(id) => std::slice::from_ref(id),
            Self::Two(ids) => ids,
            Self::Many(ids) => ids,
        }
    }

    fn capacity(&self) -> usize {
        match self {
            Self::Many(ids) => ids.capacity(),
            _ => 0,
        }
    }

    fn clear(&mut self) {
        match self {
            Self::Many(ids) => ids.clear(),
            _ => *self = Self::Empty,
        }
    }

    fn push(&mut self, id: usize) {
        match self {
            Self::Empty => *self = Self::One(id),
            Self::One(first) => *self = Self::Two([*first, id]),
            Self::Two(pair) => {
                let mut ids = Vec::with_capacity(4);
                ids.extend_from_slice(pair);
                ids.push(id);
                *self = Self::Many(ids);
            }
            Self::Many(ids) => ids.push(id),
        }
    }

    fn insert(&mut self, id: usize) {
        if let Self::Many(ids) = self {
            let pos = ids.partition_point(|&c| c < id);
            ids.insert(pos, id);
        } else {
            self.push(id);
            match self {
                Self::Two(pair) => pair.sort_unstable(),
                Self::Many(ids) => ids.sort_unstable(),
                _ => (),
            }
        }
    }

    fn retain(&mut self, keep: impl FnMut(&usize) -> bool) {
        if let Self::Many(ids) = self {
            ids.retain(keep);
        } else {
            let mut ids = self.as_slice().iter().copied().filter(keep);
            *self = match (ids.next(), ids.next()) {
                (Some(a), Some(b)) => Self::Two([a, b]),
                (Some(a), None) => Self::One(a),
                _ => Self::Empty,
            };
        }
    }
}

#[derive(Default)]
pub(crate) struct Dependencies {
    consumers: Vec<Consumer>,
    rebuild: Vec<bool>,
    by_slot: Vec<Readers>,
}

fn sort_window(consumers: &mut [Consumer], split: usize) {
    let (left, right) = consumers.split_at(split);
    if let (Some(high), Some(low)) = (left.last(), right.first())
        && high.property > low.property && right.is_sorted_by_key(|c| c.property)
    {
        let first = left.partition_point(|c| c.property <= low.property);
        let count = right.partition_point(|c| c.property < high.property);
        if right[count - 1].property < left[first].property {
            consumers[first..split + count].rotate_right(count);
            return;
        }
    }
    consumers.sort_by_key(|c| c.property);
}

impl Dependencies {
    pub(crate) fn len(&self) -> usize {
        self.consumers.len()
    }

    pub(crate) fn clear(&mut self) {
        self.consumers.clear();
        self.rebuild.clear();
        self.by_slot.iter_mut().for_each(Readers::clear);
    }

    pub(crate) fn capacity_bytes(&self) -> usize {
        self.consumers.capacity() * size_of::<Consumer>()
            + self.by_slot.capacity() * size_of::<Readers>()
            + self
                .by_slot
                .iter()
                .map(|c| c.capacity() * size_of::<usize>())
                .sum::<usize>()
    }

    pub(crate) fn within(&self, properties: std::ops::Range<usize>) -> &[Consumer] {
        let start = self.consumers.partition_point(|c| c.property < properties.start);
        let rest = &self.consumers[start..];
        &rest[..rest.partition_point(|c| c.property < properties.end)]
    }

    pub(crate) fn find(&self, property: usize) -> Option<usize> {
        let at = self.consumers.partition_point(|consumer| consumer.property < property);
        self.consumers.get(at).is_some_and(|consumer| consumer.property == property).then_some(at)
    }

    pub(crate) fn copy(&mut self, consumer: &Consumer, instance: u32, property: usize) {
        self.insert(instance, property, consumer.source, consumer.reads.clone());
    }

    pub(crate) fn copy_within(
        &mut self,
        properties: std::ops::Range<usize>,
        instance_shift: i64,
        property_shift: i64,
    ) {
        if properties.is_empty() || self.consumers.is_empty() {
            return;
        }
        let start = self.consumers.partition_point(|c| c.property < properties.start);
        let count = self.consumers[start..].partition_point(|c| c.property < properties.end);
        for index in start..start + count {
            let instance = (i64::from(self.consumers[index].instance) + instance_shift) as u32;
            let property = (self.consumers[index].property as i64 + property_shift) as usize;
            let source = self.consumers[index].source;
            let reads = self.consumers[index].reads.clone();
            self.insert(instance, property, source, reads);
        }
    }

    pub(crate) fn truncate(&mut self, count: usize) {
        self.consumers.truncate(count);
        for consumers in &mut self.by_slot {
            consumers.retain(|&consumer| consumer < count);
        }
    }

    pub(crate) fn follow(
        &mut self,
        untouched_prop: usize,
        mut to: impl FnMut(u32, usize) -> Option<(u32, usize)>,
    ) {
        if self.consumers.is_empty() {
            return;
        }
        let start = if untouched_prop > 0 {
            self.consumers.partition_point(|c| c.property < untouched_prop)
        } else {
            0
        };
        debug_assert!(self.consumers[..start].iter().all(|c| {
            to(c.instance, c.property) == Some((c.instance, c.property))
        }));
        let old_len = self.consumers.len();
        let mut prev = if start > 0 {
            self.consumers[start - 1].property
        } else {
            0
        };
        let mut first_drop = None;
        let mut write = start;
        for read in start..old_len {
            let consumer = &self.consumers[read];
            if let Some((instance, property)) = to(consumer.instance, consumer.property) {
                if property < prev {
                    first_drop.get_or_insert(write);
                }
                prev = property;
                if write != read {
                    self.consumers.swap(write, read);
                }
                self.consumers[write].instance = instance;
                self.consumers[write].property = property;
                write += 1;
            }
        }
        self.consumers.truncate(write);
        if write == old_len && first_drop.is_none() {
            return;
        }
        if let Some(split) = first_drop {
            sort_window(&mut self.consumers[start..], split - start);
            if start > 0
                && self
                    .consumers
                    .get(start)
                    .is_some_and(|c| c.property < self.consumers[start - 1].property)
            {
                self.consumers.sort_by_key(|consumer| consumer.property);
            }
        }
        self.index();
    }

    pub(crate) fn sort(&mut self) {
        self.consumers.sort_by_key(|consumer| consumer.property);
        self.index();
    }

    fn index(&mut self) {
        self.by_slot.iter_mut().for_each(Readers::clear);
        for (index, consumer) in self.consumers.iter().enumerate() {
            for slot in consumer.reads.slots() {
                let slot = slot.0 as usize;
                if self.by_slot.len() <= slot {
                    self.by_slot.resize_with(slot + 1, || Readers::Empty);
                }
                self.by_slot[slot].push(index);
            }
        }
    }

    pub(crate) fn remap(&mut self, to: impl Fn(usize, u32, usize) -> Option<(u32, usize)>) {
        if self.consumers.is_empty() {
            return;
        }
        let mut prev = 0;
        let mut sorted = true;
        let mut at = 0usize;
        self.consumers.retain_mut(|consumer| {
            let index = at;
            at += 1;
            if let Some((instance, property)) = to(index, consumer.instance, consumer.property) {
                if property < prev {
                    sorted = false;
                }
                prev = property;
                consumer.instance = instance;
                consumer.property = property;
                true
            } else {
                false
            }
        });
        if !sorted {
            self.consumers.sort_by_key(|consumer| consumer.property);
        }
        self.by_slot.iter_mut().for_each(Readers::clear);
        for (index, consumer) in self.consumers.iter().enumerate() {
            for slot in consumer.reads.slots() {
                let slot = slot.0 as usize;
                if self.by_slot.len() <= slot {
                    self.by_slot.resize_with(slot + 1, || Readers::Empty);
                }
                self.by_slot[slot].push(index);
            }
        }
    }

    pub(crate) fn append(&mut self, other: &mut Self, instance_shift: i64, property_shift: usize) {
        for consumer in other.consumers.drain(..) {
            let instance = (i64::from(consumer.instance) + instance_shift) as u32;
            self.insert(instance, consumer.property + property_shift, consumer.source, consumer.reads);
        }
        if self.rebuild.len() < other.rebuild.len() {
            self.rebuild.resize(other.rebuild.len(), false);
        }
        for (known, &new) in self.rebuild.iter_mut().zip(&other.rebuild) {
            *known |= new;
        }
        other.clear();
    }

    pub(crate) fn require_rebuild(&mut self, reads: &[SlotId]) {
        for &slot in reads {
            let index = slot.0 as usize;
            if index >= self.rebuild.len() {
                self.rebuild.resize(index + 1, false);
            }
            self.rebuild[index] = true;
        }
    }

    pub(crate) fn rebuilds(&self, slot: SlotId) -> bool {
        self.rebuild.get(slot.0 as usize).copied().unwrap_or(false)
    }

    pub(crate) fn add(
        &mut self,
        instance: u32,
        property: usize,
        source: PropertyValue,
        reads: &mut Vec<SlotId>,
    ) {
        if reads.is_empty() {
            return;
        }
        reads.sort_unstable_by_key(|s| s.0);
        reads.dedup();
        let source = match source {
            PropertyValue::Expression(expr) => Source::Expression(expr),
            PropertyValue::Binding(slot) => Source::Binding(slot),
            PropertyValue::Constant(_) | PropertyValue::Action(_) => Source::Fixed,
        };
        self.insert(instance, property, source, Reads::new(reads));
    }

    fn insert(&mut self, instance: u32, property: usize, source: Source, reads: Reads) {
        let index = self.consumers.len();
        for &slot in reads.slots() {
            let slot = slot.0 as usize;
            if self.by_slot.len() <= slot {
                self.by_slot.resize_with(slot + 1, || Readers::Empty);
            }
            self.by_slot[slot].push(index);
        }
        self.consumers.push(Consumer {
            instance,
            property,
            source,
            reads,
        });
    }
    pub(crate) fn affected_by(&self, slots: &[SlotId]) -> Cow<'_, [usize]> {
        let affected = |slot: &SlotId| {
            self.by_slot
                .get(slot.0 as usize)
                .map(Readers::as_slice)
                .unwrap_or_default()
        };
        if let [slot] = slots {
            return affected(slot).into();
        }
        let mut single: Option<&[usize]> = None;
        let mut total = 0usize;
        let mut non_empty = 0usize;
        for slot in slots {
            let slice = affected(slot);
            if !slice.is_empty() {
                single = Some(slice);
                total += slice.len();
                non_empty += 1;
            }
        }
        if non_empty == 0 {
            return Cow::Borrowed(&[]);
        }
        if non_empty == 1 {
            return Cow::Borrowed(single.unwrap());
        }
        let mut consumers = Vec::with_capacity(total);
        for slot in slots {
            consumers.extend_from_slice(affected(slot));
        }
        consumers.sort_unstable();
        consumers.dedup();
        consumers.into()
    }
    pub(crate) fn consumer(&self, id: usize) -> &Consumer {
        &self.consumers[id]
    }
    pub(crate) fn replace(&mut self, id: usize, updated: Reads) {
        let old = self.consumers[id].reads.slots();
        let reads = updated.slots();
        for s in old.iter().filter(|s| !reads.contains(s)) {
            self.by_slot[s.0 as usize].retain(|&c| c != id);
        }
        for s in reads.iter().filter(|s| !old.contains(s)) {
            let s = s.0 as usize;
            if self.by_slot.len() <= s {
                self.by_slot.resize_with(s + 1, || Readers::Empty);
            }
            self.by_slot[s].insert(id);
        }
        self.consumers[id].reads = updated;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;
    use std::collections::BTreeSet;

    fn slots(values: &[u32]) -> Vec<SlotId> {
        values.iter().copied().map(SlotId).collect()
    }

    #[test]
    fn following_a_window_keeps_equal_properties_stable_and_reindexes_reads() {
        let check = |prefix, properties: &[usize]| {
            let mut deps = Dependencies::default();
            let mut expected = Vec::new();
            for (id, &property) in properties.iter().enumerate() {
                deps.add(id as u32, id, PropertyValue::Binding(SlotId(0)), &mut slots(&[id as u32]));
                if property != usize::MAX {
                    expected.push((property, id as u32));
                }
            }
            expected.sort_by_key(|&(property, _)| property);
            deps.follow(prefix, |id, old| {
                let property = properties[old];
                (property != usize::MAX).then_some((id, property))
            });
            assert_eq!(deps.len(), expected.len());
            for (index, &(property, id)) in expected.iter().enumerate() {
                let item = deps.consumer(index);
                assert_eq!((item.property, item.instance), (property, id));
                assert_eq!(deps.affected_by(&[SlotId(id)]).as_ref(), &[index]);
            }
        };
        check(2, &[0, 1, 2, 5, 5, 6, usize::MAX, 2, 3, 5, 8]);
        check(3, &[0, 1, 2, 0, 3, 4]);
        for code in 0usize..4096 {
            check(0, &std::array::from_fn::<_, 6, _>(|i| (code >> (2 * i)) & 3));
        }
    }

    #[test]
    fn moving_consumers_keeps_the_source_independent_of_their_slot_reads() {
        let mut rows = Dependencies::default();
        let expr = ExprId(u32::MAX);
        let binding = SlotId(7);
        for (index, value) in [
            PropertyValue::Expression(expr),
            PropertyValue::Binding(binding),
            PropertyValue::Constant(Value::Int(42)),
            PropertyValue::Action(crate::model::ActionId(1)),
        ].into_iter().enumerate() {
            rows.add(0, index, value, &mut slots(&[7]));
        }
        rows.copy_within(0..4, 1, 4);
        let mut page = Dependencies::default();
        page.append(&mut rows, 2, 10);
        assert_eq!(rows.len(), 0);
        assert_eq!(page.len(), 8);
        let sources = [Source::Expression(expr), Source::Binding(binding), Source::Fixed, Source::Fixed];
        for (i, source) in sources.into_iter().cycle().take(8).enumerate() {
            let c = page.consumer(i);
            assert_eq!(c.source, source);
            assert_eq!(c.instance, 2 + i as u32 / 4);
            assert_eq!(c.property, 10 + i);
            assert_eq!(c.slots(), &[binding]);
        }
    }

    fn reading(values: &[u32]) -> Dependencies {
        let mut dependencies = Dependencies::default();
        dependencies.add(
            0,
            0,
            PropertyValue::Constant(Value::Null),
            &mut slots(values),
        );
        dependencies
    }

    fn assert_pair(left: &[u32], right: &[u32]) {
        let expected = left.iter().any(|slot| right.contains(slot));
        for (reads, changed) in [(left, right), (right, left)] {
            let dependencies = reading(reads);
            let changed = slots(changed);
            assert_eq!(
                !dependencies.affected_by(&changed).is_empty(),
                expected,
                "{left:?} {right:?}"
            );
            let consumers = &dependencies.consumers;
            assert_eq!(
                consumers.iter().any(|c| c.reads_any(&changed)),
                expected,
                "{left:?} {right:?}"
            );
        }
        let union: BTreeSet<u32> = left.iter().chain(right).copied().collect();
        let both = reading(&[left, right].concat());
        assert_eq!(both.len(), usize::from(!union.is_empty()));
        for consumer in &both.consumers {
            assert!(
                consumer
                    .slots()
                    .iter()
                    .map(|slot| slot.0)
                    .eq(union.iter().copied())
            );
            let mut backwards: Vec<_> = union.iter().rev().copied().map(SlotId).collect();
            assert!(consumer.updated_reads(&mut backwards).is_none());
        }
        for slot in union
            .iter()
            .copied()
            .chain([0, 63, 64, 65, 127, 128, 4095, 4096])
        {
            assert_eq!(
                !both.affected_by(&[SlotId(slot)]).is_empty(),
                union.contains(&slot)
            );
        }
    }

    #[test]
    fn sparse_slots_of_a_large_state_meet_only_themselves() {
        let groups: [&[u32]; 8] = [
            &[],
            &[0],
            &[63, 64],
            &[127],
            &[64, 190, 4095],
            &[2047, 3002],
            &[2048, 4094],
            &[63, 127, 4095],
        ];
        for left in groups {
            for right in groups {
                assert_pair(left, right);
            }
        }
        for (left, right) in [
            (&[64, 127][..], &[128, 191][..]),
            (&[128], &[64, 192]),
            (&[64, 192], &[192]),
            (&[192], &[64, 192, 4095]),
            (&[4095], &[4094]),
            (&[4095], &[64, 4095]),
            (&[], &[4095]),
            (&[64, 4095], &[2048]),
            (&[4095], &[64, 2048]),
            (&[64, 4095], &[3]),
            (&[300, 900], &[100]),
            (&[4095, 64, 130, 2048, 7, 2111], &[4095]),
            (&[4095], &[4031]),
            (&[64], &[128]),
        ] {
            assert_pair(left, right);
        }
    }

    #[test]
    fn random_slots_of_a_large_state_match_a_reference_set() {
        let mut state = 0x0510_75e7_u64;
        let mut next = || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        let shapes = [
            (0, 64),
            (0, 201),
            (64, 64),
            (3000, 1096),
            (4032, 64),
            (0, 4096),
        ];
        let mut met = 0;
        for _ in 0..2000 {
            let mut random = || {
                let (start, count) = shapes[(next() % shapes.len() as u64) as usize];
                (0..next() % 5)
                    .map(|_| start + (next() % count) as u32)
                    .collect::<Vec<_>>()
            };
            let left = [random(), random()].concat();
            let right = random();
            assert_pair(&left, &right);
            met += usize::from(left.iter().any(|slot| right.contains(slot)));
            for _ in 0..left.len() + right.len() + redraws(&left, &right) {
                next();
            }
        }
        assert!(met > 0);
    }

    fn redraws(left: &[u32], right: &[u32]) -> usize {
        let union: BTreeSet<_> = left.iter().chain(right).collect();
        3 * union.len() - usize::from(!union.is_empty())
    }

    #[test]
    fn slot_pairs_stay_inline_across_copy_and_replacement() {
        let mut deps = reading(&[7, 2, 7]);
        assert!(matches!(deps.consumer(0).reads, Reads::Inline(_)));
        assert_eq!(deps.consumer(0).slots(), slots(&[2, 7]));
        deps.copy_within(0..1, 1, 1);
        assert!(matches!(deps.consumer(1).reads, Reads::Inline(_)));
        assert_eq!(&*deps.affected_by(&slots(&[2, 7])), &[0, 1]);

        for next in [&[7][..], &[], &[2, 7], &[1, 2, 7], &[1, 2]] {
            let updated = deps.consumer(0).updated_reads(&mut slots(next)).unwrap();
            deps.replace(0, updated);
            assert_eq!(deps.consumer(0).slots(), slots(next));
            for slot in [1, 2, 7] {
                let found = deps.affected_by(&[SlotId(slot)]).into_owned();
                assert_eq!(found.contains(&0), next.contains(&slot));
                assert_eq!(found.contains(&1), slot != 1);
            }
        }
        let high = Reads::new(&[SlotId(0), SlotId(u32::MAX)]);
        assert_eq!(high.slots(), slots(&[0, u32::MAX]));
    }

    #[test]
    fn a_slot_keeps_two_readers_inline_and_reuses_a_larger_buffer() {
        let mut deps = Dependencies::default();
        for i in 0..4 {
            deps.add(i, i as usize, PropertyValue::Constant(Value::Null), &mut slots(&[i % 2]));
        }
        assert_eq!(deps.by_slot[0].capacity(), 0);
        assert_eq!(deps.by_slot[1].capacity(), 0);
        deps.replace(1, Reads::new(&[SlotId(0)]));
        assert_eq!(deps.by_slot[0].as_slice(), [0, 1, 2]);
        assert_eq!(deps.by_slot[1].as_slice(), [3]);
        let capacity = deps.by_slot[0].capacity();
        assert!(capacity >= 3);
        deps.replace(0, Reads::new(&[SlotId(1)]));
        assert_eq!(deps.by_slot[1].as_slice(), [0, 3]);
        deps.truncate(2);
        assert_eq!(deps.affected_by(&slots(&[0, 1])).as_ref(), [0, 1]);
        deps.clear();
        assert!(deps.affected_by(&slots(&[0, 1])).is_empty());
        deps.add(0, 0, PropertyValue::Constant(Value::Null), &mut slots(&[0, 1]));
        assert_eq!(deps.by_slot[0].capacity(), capacity);
        assert_eq!(deps.by_slot[1].capacity(), 0);
        assert_eq!(deps.affected_by(&slots(&[0, 1])).as_ref(), [0]);
    }

    #[test]
    fn replace_keeps_affected_by_sorted() {
        let mut dependencies = Dependencies::default();
        let mut first = slots(&[0]);
        let mut second = slots(&[1]);
        dependencies.add(0, 0, PropertyValue::Constant(Value::Null), &mut first);
        dependencies.add(1, 0, PropertyValue::Constant(Value::Null), &mut second);
        let updated = dependencies
            .consumer(0)
            .updated_reads(&mut slots(&[1]))
            .unwrap();
        dependencies.replace(0, updated);
        assert_eq!(dependencies.affected_by(&[SlotId(1)]).as_ref(), &[0, 1]);
        assert_eq!(
            dependencies.affected_by(&[SlotId(1), SlotId(99)]).as_ref(),
            &[0, 1]
        );
    }
}
