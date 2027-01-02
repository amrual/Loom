use super::*;

const RECENT: usize = 8;
const PLACES: usize = 64;
const WIDTH: usize = 32;
const PARTS: usize = 8;
const _: () = assert!(PARTS * WIDTH <= u8::MAX as usize + 1);

#[derive(Default)]
pub(super) struct Shapes {
    recent: [TableRange; RECENT],
    next: usize,
    literals: Option<Box<ShapeCache<Literal>>>,
    merges: Option<Box<ShapeCache<Merge>>>,
}

struct ShapeCache<T> {
    indices: [u8; PLACES],
    entries: Vec<T>,
}

const _: () = assert!(PLACES <= u8::MAX as usize);

impl<T> Default for ShapeCache<T> {
    fn default() -> Self {
        Self { indices: [u8::MAX; PLACES], entries: Vec::new() }
    }
}

impl<T> ShapeCache<T> {
    fn get(&self, place: usize) -> Option<&T> {
        self.entries.get(self.indices[place] as usize)
    }

    fn insert(&mut self, place: usize, value: T) {
        let index = &mut self.indices[place];
        if *index == u8::MAX {
            *index = self.entries.len() as u8;
            self.entries.push(value);
        } else {
            self.entries[*index as usize] = value;
        }
    }
}

struct Literal {
    source: TableRange,
    shape: TableRange,
    order: [u8; WIDTH],
}

struct Merge {
    counts: [u8; PARTS],
    inputs: Vec<StringId>,
    keys: Vec<StringId>,
    from: Vec<u8>,
}

impl Shapes {
    pub(super) fn learn(&mut self, shape: TableRange) {
        self.recent[self.next] = shape;
        self.next = (self.next + 1) % RECENT;
    }
}

impl Arena {
    pub(super) fn recent_shape(&self, keys: &[StringId]) -> Option<TableRange> {
        if keys.is_empty() {
            return None;
        }
        let last = self.records.last().map(|record| record.shape);
        last.into_iter()
            .chain(self.shapes.recent)
            .find(|shape| shape.count as usize == keys.len() && shape.slice(&self.keys) == Some(keys))
    }

    pub(crate) fn literal_record(
        &mut self,
        constants: &Constants<'_>,
        source: TableRange,
        keys: &[StringId],
        values: &[Value],
    ) -> Result<Value> {
        let place = source.start as usize % PLACES;
        if let Some(known) = self.shapes.literals.as_ref().and_then(|cache| cache.get(place))
            && known.source == source
            && values.len() == keys.len()
            && known.shape.count as usize == keys.len()
            && let Some(shape) = known.shape.slice(&self.keys)
            && shape.iter().zip(&known.order).all(|(&key, &at)| key == keys[at as usize])
        {
            let (shape, order) = (known.shape, known.order);
            return self.arranged(shape, order[..keys.len()].iter().map(|&at| values[at as usize]));
        }
        let record = self.record(constants, keys, values)?;
        if (1..=WIDTH).contains(&keys.len())
            && let Some(shape) = self.records.last().map(|record| record.shape)
            && shape.count as usize == keys.len()
            && let Some(names) = shape.slice(&self.keys)
        {
            let mut order = [0; WIDTH];
            for (to, name) in order.iter_mut().zip(names) {
                let Some(at) = keys.iter().position(|key| key == name) else {
                    return Ok(record);
                };
                *to = at as u8;
            }
            self.shapes.literals.get_or_insert_default().insert(place, Literal { source, shape, order });
        }
        Ok(record)
    }

    fn arranged(
        &mut self,
        shape: TableRange,
        items: impl ExactSizeIterator<Item = Value>,
    ) -> Result<Value> {
        self.charge(size_of::<(TableRange, TableRange)>() + items.len() * size_of::<Value>())?;
        let values = TableRange {
            start: self.items.len() as u32,
            count: shape.count,
        };
        room(&mut self.items, items.len());
        self.items.extend(items);
        let id = DYNAMIC | self.records.len() as u32;
        room(&mut self.records, 1);
        self.records.push(super::RecordRange::new(shape, values));
        Ok(Value::Record(id))
    }

    pub(crate) fn merged(&mut self, constants: &Constants<'_>, records: &[Value]) -> Result<Option<Value>> {
        let Some(cache) = &self.shapes.merges else { return Ok(None) };
        let view = Values {
            constants,
            arena: self,
        };
        let Some(parts) = view.parts(records)? else { return Ok(None) };
        let parts = &parts[..records.len()];
        let Some(known) = cache.get(Self::merge_place(parts)) else { return Ok(None) };
        let mut inputs = known.inputs.as_slice();
        for (&(keys, _), &count) in parts.iter().zip(&known.counts) {
            if keys.len() != count as usize {
                return Ok(None);
            }
            let Some((names, rest)) = inputs.split_at_checked(keys.len()) else { return Ok(None) };
            if names != keys {
                return Ok(None);
            }
            inputs = rest;
        }
        if !inputs.is_empty() {
            return Ok(None);
        }
        let mut items = [Value::Null; WIDTH];
        for (item, &from) in items.iter_mut().zip(&known.from) {
            let from = from as usize;
            *item = parts[from / WIDTH].1[from % WIDTH];
        }
        let items = &items[..known.from.len()];
        if let Some(shape) = self.recent_shape(&known.keys) {
            return self.shaped(shape, items).map(Some);
        }
        let keys = known.keys.clone();
        self.record_ordered(constants, &keys, items).map(Some)
    }

    fn merge_place(parts: &[(&[StringId], &[Value])]) -> usize {
        let place = parts.iter().fold(parts.len(), |place, (keys, _)| {
            let first = keys.first().map_or(0, |key| key.0 as usize);
            place.wrapping_mul(31).wrapping_add(keys.len() * 7 + first)
        });
        place % PLACES
    }

    pub(crate) fn learn_merge(&mut self, constants: &Constants<'_>, records: &[Value], result: Value) -> Result<()> {
        let Value::Record(result) = result else {
            return Ok(());
        };
        let view = Values {
            constants,
            arena: self,
        };
        let Some(parts) = view.parts(records)? else { return Ok(()) };
        let parts = &parts[..records.len()];
        let keys = view.record(result)?.0;
        if keys.len() > WIDTH
            || keys.iter().any(|key| key.0 >= DYNAMIC)
            || parts.iter().flat_map(|part| part.0).any(|key| key.0 >= DYNAMIC || !keys.contains(key))
        {
            return Ok(());
        }
        let mut from = Vec::with_capacity(keys.len());
        for key in keys {
            let found = parts.iter().enumerate().rev().find_map(|(part, (names, _))| {
                names.iter().position(|name| name == key).map(|at| part * WIDTH + at)
            });
            let Some(at) = found else {
                return Ok(());
            };
            from.push(at as u8);
        }
        let mut counts = [0; PARTS];
        for (count, part) in counts.iter_mut().zip(parts) {
            *count = part.0.len() as u8;
        }
        let place = Self::merge_place(parts);
        let merge = Merge {
            counts,
            inputs: parts.iter().flat_map(|part| part.0).copied().collect(),
            keys: keys.to_vec(),
            from,
        };
        self.shapes.merges.get_or_insert_default().insert(place, merge);
        Ok(())
    }
}

type Part<'a> = (&'a [StringId], &'a [Value]);

impl<'a> Values<'a> {
    fn parts(self, records: &[Value]) -> Result<Option<[Part<'a>; PARTS]>> {
        if !(2..=PARTS).contains(&records.len()) {
            return Ok(None);
        }
        let mut parts: [Part<'a>; PARTS] = [(&[], &[]); PARTS];
        for (part, &record) in parts.iter_mut().zip(records) {
            let Value::Record(id) = record else { return Ok(None) };
            *part = self.record(id)?;
            if part.0.is_empty() || part.0.len() > WIDTH {
                return Ok(None);
            }
        }
        Ok(Some(parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(arena: &mut Arena, constants: &Constants<'_>, keys: &[u32], from: i64) -> Value {
        let keys: Vec<_> = keys.iter().map(|&key| StringId(key)).collect();
        let values: Vec<_> = (0..keys.len() as i64).map(|i| Value::Int(from + i)).collect();
        arena.record(constants, &keys, &values).unwrap()
    }

    fn fields(arena: &Arena, constants: &Constants<'_>, record: Value) -> Vec<(String, Value)> {
        let Value::Record(id) = record else { panic!() };
        let view = Values { constants, arena };
        let (keys, values) = view.record(id).unwrap();
        let names = keys.iter().map(|&key| view.string(key).unwrap().to_owned());
        names.zip(values.iter().copied()).collect()
    }

    #[test]
    fn colliding_literals_replace_one_entry_even_after_every_place_is_used() {
        let constants = Constants::of_texts(&["a", "b"]);
        let mut arena = Arena::default();
        for round in 0..2 {
            for i in (0..PLACES).rev() {
                let source = TableRange { start: (i + round * PLACES) as u32, count: 2 };
                let keys = if round == 0 { [0, 1] } else { [1, 0] }.map(StringId);
                let values = [Value::Int(i as i64), Value::Int(99)];
                for _ in 0..2 {
                    let record = arena.literal_record(&constants, source, &keys, &values).unwrap();
                    assert_eq!(fields(&arena, &constants, record)[0].1, values[round]);
                }
                let cache = arena.shapes.literals.as_ref().unwrap();
                assert_eq!(cache.entries.len(), if round == 0 { PLACES - i } else { PLACES });
                assert_eq!(cache.get(i).unwrap().source, source);
            }
        }
        assert!(arena.shapes.merges.is_none());
    }

    #[test]
    fn records_made_in_turn_share_their_two_shapes() {
        let constants = Constants::of_texts(&["a", "b", "c"]);
        let mut arena = Arena::default();
        for i in 0..20 {
            numbered(&mut arena, &constants, &[0, 1], i);
            numbered(&mut arena, &constants, &[1, 2], i);
        }
        assert_eq!(arena.keys.len(), 4);
    }

    #[test]
    fn a_literal_keeps_its_order_across_rewinds() {
        let constants = Constants::of_texts(&["a", "b", "c"]);
        let mut arena = Arena::default();
        let source = TableRange { start: 5, count: 3 };
        let keys = [2, 0, 1].map(StringId);
        let mark = arena.mark();
        for i in 0..6 {
            if i % 2 == 0 {
                arena.rewind(mark);
                numbered(&mut arena, &constants, &[1, 2, 0], 50);
            }
            let values = [Value::Int(i), Value::Int(i + 10), Value::Int(i + 20)];
            let record = arena.literal_record(&constants, source, &keys, &values).unwrap();
            let expected = [("a", i + 10), ("b", i + 20), ("c", i)];
            let expected = expected.map(|(name, n)| (name.to_owned(), Value::Int(n)));
            assert_eq!(fields(&arena, &constants, record), expected);
        }
    }

    #[test]
    fn a_literal_with_a_name_twice_keeps_the_last_value() {
        let constants = Constants::of_texts(&["a", "b"]);
        let mut arena = Arena::default();
        let source = TableRange { start: 0, count: 3 };
        for i in 0..4 {
            let values = [Value::Int(i), Value::Int(i + 1), Value::Int(i + 2)];
            let keys = [0, 1, 0].map(StringId);
            let record = arena.literal_record(&constants, source, &keys, &values).unwrap();
            let expected = [("a", i + 2), ("b", i + 1)].map(|(name, n)| (name.to_owned(), Value::Int(n)));
            assert_eq!(fields(&arena, &constants, record), expected);
        }
    }

    #[test]
    fn a_known_merge_gives_what_the_first_one_gave() {
        let constants = Constants::of_texts(&["a", "b", "c", "d", "b"]);
        let mut arena = Arena::default();
        for right in [&[1u32, 3][..], &[3, 0], &[4, 3]] {
            for i in 0..4 {
                let left = numbered(&mut arena, &constants, &[0, 1, 2], i);
                let other = numbered(&mut arena, &constants, right, i + 100);
                let known = arena.merged(&constants, &[left, other]).unwrap();
                assert_eq!(known.is_some(), i > 0 && !right.contains(&4));
                let call = |arena: &mut Arena| {
                    crate::builtins::call(&constants, arena, 68, &[left, other])
                };
                let slow = call(&mut arena).unwrap();
                if let Some(known) = known {
                    let known = fields(&arena, &constants, known);
                    assert_eq!(known, fields(&arena, &constants, slow));
                }
                arena.learn_merge(&constants, &[left, other], slow).unwrap();
            }
        }
    }

    #[test]
    fn a_known_merge_of_several_records_gives_what_the_first_one_gave() {
        let constants = Constants::of_texts(&["a", "b", "c", "d", "e"]);
        let mut arena = Arena::default();
        let shapes: [&[&[u32]]; 4] = [
            &[&[0, 1], &[2], &[1, 3]],
            &[&[0], &[1], &[2], &[3], &[4], &[0], &[1], &[2]],
            &[&[0, 1], &[2, 3], &[1, 3]],
            &[&[0, 1], &[2], &[1, 3]],
        ];
        for keys in shapes {
            for i in 0..4 {
                let records: Vec<_> = keys
                    .iter()
                    .enumerate()
                    .map(|(part, keys)| numbered(&mut arena, &constants, keys, i * 100 + part as i64 * 10))
                    .collect();
                let known = arena.merged(&constants, &records).unwrap();
                assert!(i == 0 || known.is_some());
                let forms = Default::default();
                let slow = crate::builtins::collection::with_forms(&constants, &mut arena, 68, &records, &forms).unwrap();
                if let Some(known) = known {
                    let known = fields(&arena, &constants, known);
                    assert_eq!(known, fields(&arena, &constants, slow));
                }
                arena.learn_merge(&constants, &records, slow).unwrap();
            }
        }
    }
}
