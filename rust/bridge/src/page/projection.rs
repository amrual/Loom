use super::{InstanceId, Map, Session, Value, frame::Writer, host};
use std::ops::Range;

const BUDGET: usize = 1 << 20;

pub(super) fn shared_key(local: Value) -> Option<(bool, u32, u32)> {
    match local {
        Value::List(range) => Some((false, range.start, range.count)),
        Value::Record(id) => Some((true, id, 0)),
        _ => None,
    }
}

pub(super) struct Projection {
    pub revision: u64,
    items: Map<InstanceId, (u32, Range<u32>)>,
    fields: Vec<Range<u32>>,
    bytes: Writer,
}

impl Projection {
    pub(super) fn capture(
        session: &Session<'_>,
        prior: Option<&Self>,
        origins: Option<&[InstanceId]>,
        kept: &mut Vec<bool>,
    ) -> Option<Box<Self>> {
        let instances = session.instances();
        if !instances.iter().any(|item| item.locals.count != 0) {
            return None;
        }
        let mut next = Box::new(Self {
            revision: session.revision(),
            items: Map::default(),
            fields: Vec::new(),
            bytes: Writer(Vec::new()),
        });
        let mut shared = Map::default();
        let mut compared = Map::default();
        let mut remaining = 8 * BUDGET;
        for (at, item) in instances.iter().enumerate() {
            if item.locals.count == 0 {
                continue;
            }
            let origin = origins.map_or(item.identity, |ids| ids[at]);
            let locals = session.instance_locals(at as u32)?;
            let mut previous = prior.and_then(|old| {
                let (node, range) = old.items.get(&origin)?;
                (*node == item.node.0 && range.len() == locals.len() + 1).then_some((old, range))
            });
            let mut carried = if kept.get(at) == Some(&true) {
                previous.take().map(|(old, range)| old.values(range))
            } else {
                None
            };
            let first = next.fields.len() as u32;
            for &local in locals {
                let bytes = carried.as_mut().and_then(Iterator::next);
                let key = shared_key(local);
                if let Some(previous) = key.and_then(|key| shared.get(&key)).cloned() {
                    next.fields.push(previous);
                } else {
                    let start = next.bytes.0.len() as u32;
                    if let Some(bytes) = bytes {
                        next.bytes.put(bytes)?;
                    } else {
                        next.bytes.value(session.values(), local, 0)?;
                    }
                    let field = start..next.bytes.0.len() as u32;
                    if let Some(key) = key {
                        shared.insert(key, field.clone());
                    }
                    next.fields.push(field);
                }
            }
            let start = next.bytes.0.len() as u32;
            if let Some(mut carried) = carried {
                next.bytes.put(carried.next()?)?;
            } else {
                host::append_inspected(session, at as u32, &mut next.bytes.0)?;
            }
            next.fields.push(start..next.bytes.0.len() as u32);
            if next.bytes.0.len() + next.fields.len() * 8 + next.items.len() * 32 > BUDGET {
                return None;
            }
            let fields = first..next.fields.len() as u32;
            if let Some((old, range)) = previous
                && old.spans(range).iter().zip(next.spans(&fields)).enumerate().all(|(n, (a, b))| {
                    let mut same = || {
                        if a.len() != b.len() || a.len() > remaining {
                            return false;
                        }
                        remaining -= a.len();
                        old.span(a) == next.span(b)
                    };
                    if locals.get(n).is_some_and(|&local| shared_key(local).is_some()) {
                        *compared.entry((a.start, b.start)).or_insert_with(same)
                    } else {
                        same()
                    }
                })
            {
                if kept.is_empty() {
                    kept.resize(instances.len(), false);
                }
                kept[at] = true;
            }
            next.items.insert(item.identity, (item.node.0, fields));
        }
        Some(next)
    }

    pub(super) fn fields(&self, id: InstanceId) -> Option<impl DoubleEndedIterator<Item = &[u8]>> {
        Some(self.values(&self.items.get(&id)?.1))
    }

    fn values(&self, fields: &Range<u32>) -> impl DoubleEndedIterator<Item = &[u8]> {
        self.spans(fields).iter().map(|span| self.span(span))
    }

    fn spans(&self, fields: &Range<u32>) -> &[Range<u32>] {
        &self.fields[fields.start as usize..fields.end as usize]
    }

    fn span(&self, span: &Range<u32>) -> &[u8] {
        &self.bytes.0[span.start as usize..span.end as usize]
    }
}
