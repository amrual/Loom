use super::*;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, LazyLock, Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Whole,
    Rules,
    Still,
}

#[derive(Clone, Copy, PartialEq)]
struct Mark {
    size: usize,
    trust: Trust,
    part: Part,
    root_without: &'static [u16],
    hashes: [u64; 2],
}

const RECENT_LIMIT: usize = 8;
const RECENT_BYTES: usize = 2 << 20;
const RECENT_MAX_ITEM: usize = 1 << 20;

struct Recent {
    entries: Vec<(Mark, usize, Arc<Document<'static>>)>,
    bytes: usize,
}

struct Known {
    keys: [RandomState; 2],
    documents: Mutex<Vec<(Mark, Weak<Document<'static>>)>>,
    recent: Mutex<Recent>,
}

static KNOWN: LazyLock<Known> = LazyLock::new(|| Known {
    keys: std::array::from_fn(|_| RandomState::new()),
    documents: Mutex::default(),
    recent: Mutex::new(Recent {
        entries: Vec::new(),
        bytes: 0,
    }),
});

fn mark_of(bytes: &[u8], trust: Trust, part: Part, root_without: &'static [u16]) -> Mark {
    Mark {
        size: bytes.len(),
        trust,
        part,
        root_without,
        hashes: KNOWN.keys.each_ref().map(|key| key.hash_one(bytes)),
    }
}

pub(crate) fn cached(bytes: &[u8], trust: Trust, part: Part, root_without: &'static [u16]) -> Result<Arc<Document<'static>>> {
    let mark = mark_of(bytes, trust, part, root_without);
    if trust != Trust::App || bytes.len() > RECENT_MAX_ITEM {
        return shared_marked(bytes, mark);
    }
    {
        let mut recent = KNOWN.recent.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = recent.entries.iter().position(|(known, _, _)| *known == mark) {
            let entry = recent.entries.remove(at);
            let doc = Arc::clone(&entry.2);
            recent.entries.push(entry);
            return Ok(doc);
        }
    }
    let document = shared_marked(bytes, mark)?;
    let mut recent = KNOWN.recent.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = recent.entries.iter().position(|(known, _, _)| *known == mark) {
        let entry = recent.entries.remove(at);
        let doc = Arc::clone(&entry.2);
        recent.entries.push(entry);
        return Ok(doc);
    }
    recent.bytes += bytes.len();
    recent.entries.push((mark, bytes.len(), Arc::clone(&document)));
    while recent.entries.len() > RECENT_LIMIT || recent.bytes > RECENT_BYTES {
        let (_, size, _) = recent.entries.remove(0);
        recent.bytes -= size;
    }
    Ok(document)
}

fn shared_marked(bytes: &[u8], mark: Mark) -> Result<Arc<Document<'static>>> {
    let documents = || KNOWN.documents.lock().unwrap_or_else(|e| e.into_inner());
    let known = documents()
        .iter()
        .find(|(known, _)| *known == mark)
        .and_then(|(_, document)| document.upgrade());
    if let Some(document) = known {
        return Ok(document);
    }
    let mut document = decode_with_trust(bytes, mark.trust)?;
    match mark.part {
        Part::Whole => (),
        Part::Rules => document.keep_only_rules(),
        Part::Still => document.drop_behaviour(),
    }
    document.clear_root(mark.root_without);
    let document = Arc::new(document.into_owned());
    let mut documents = documents();
    documents.retain(|(known, document)| *known != mark && document.strong_count() > 0);
    documents.push((mark, Arc::downgrade(&document)));
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(bytes: &[u8], trust: Trust) -> Result<Arc<Document<'static>>> {
        shared_marked(bytes, mark_of(bytes, trust, Part::Whole, &[]))
    }

    fn bytes(fixture: &str) -> Vec<u8> {
        let hex = fixture.trim().as_bytes();
        let digit = |c: u8| (c as char).to_digit(16).unwrap() as u8;
        hex.chunks(2).map(|c| digit(c[0]) << 4 | digit(c[1])).collect()
    }

    #[test]
    fn a_document_is_shared_while_a_page_holds_it() {
        let one = bytes(include_str!("../../tests/fixtures/kept-rows.txt"));
        let two = bytes(include_str!("../../tests/fixtures/row-facts.txt"));
        let first = shared(&one, Trust::App).unwrap();
        let again = shared(&one.clone(), Trust::App).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        let other = shared(&two, Trust::App).unwrap();
        let limited = shared(&one, Trust::User).unwrap();
        assert!(!Arc::ptr_eq(&first, &other));
        assert!(!Arc::ptr_eq(&first, &limited));
        assert_eq!(format!("{:?}", first.program.expressions), format!("{:?}", limited.program.expressions));
        assert_ne!(format!("{:?}", first.program.expressions), format!("{:?}", other.program.expressions));
        let gone = Arc::downgrade(&first);
        drop((first, again));
        assert!(gone.upgrade().is_none());
        let new = shared(&one, Trust::App).unwrap();
        assert_eq!(Arc::strong_count(&new), 1);
        assert!(shared(&one[..one.len() - 1], Trust::App).is_err());
    }

    #[test]
    fn cached_reuses_bundled_document_across_reopens_and_keeps_facts() {
        let one = bytes(include_str!("../../tests/fixtures/nested-lists.txt"));
        let first = cached(&one, Trust::App, Part::Whole, &[]).unwrap();
        let ptr = Arc::as_ptr(&first);
        let facts_ptr = first.facts() as *const _;
        assert!(first.facts().blend_paths.is_empty() || first.facts().blend_paths.len() == first.tree.nodes.len());
        drop(first);
        let again = cached(&one, Trust::App, Part::Whole, &[]).unwrap();
        assert_eq!(Arc::as_ptr(&again), ptr);
        assert_eq!(again.facts() as *const _, facts_ptr);
        let limited = cached(&one, Trust::User, Part::Whole, &[]).unwrap();
        assert_ne!(Arc::as_ptr(&limited), ptr);
    }

    #[test]
    fn rules_leave_the_view_and_the_sources_of_a_page_behind() {
        let one = bytes(include_str!("../../tests/fixtures/nested-lists.txt"));
        let page = cached(&one, Trust::App, Part::Whole, &[]).unwrap();
        let rules = cached(&one, Trust::App, Part::Rules, &[]).unwrap();
        assert!(page.tree.nodes.len() > 1);
        assert_eq!((rules.tree.nodes.len(), rules.root), (1, crate::model::NodeId(0)));
        assert!(rules.tree.properties.is_empty() && rules.sources.is_empty() && rules.meta.is_none());
        assert_eq!(format!("{:?}", rules.program.instructions), format!("{:?}", page.program.instructions));
        assert_eq!(format!("{:?}", rules.program.operations), format!("{:?}", page.program.operations));
        assert_eq!((rules.slots.len(), rules.handlers.len()), (page.slots.len(), page.handlers.len()));
        assert!(Arc::ptr_eq(&rules, &cached(&one, Trust::App, Part::Rules, &[]).unwrap()));
    }

    #[test]
    fn a_still_page_keeps_its_view_and_loses_what_it_does() {
        let one = bytes(include_str!("../../tests/fixtures/nested-lists.txt"));
        let page = cached(&one, Trust::App, Part::Whole, &[]).unwrap();
        let still = cached(&one, Trust::App, Part::Still, &[]).unwrap();
        assert!(page.program.actions.iter().any(|action| action.ops.count > 0));
        assert!(still.program.actions.iter().all(|action| action.ops.count == 0 && !action.exclusive));
        assert!(!page.program.operations.is_empty() && still.program.operations.is_empty());
        assert_eq!(still.program.actions.len(), page.program.actions.len());
        assert!(still.handlers.is_empty() && still.sources.is_empty());
        assert_eq!(format!("{:?}", still.tree), format!("{:?}", page.tree));
        assert_eq!(format!("{:?}", still.program.expressions), format!("{:?}", page.program.expressions));
        assert!(!Arc::ptr_eq(&still, &page));
    }
}
