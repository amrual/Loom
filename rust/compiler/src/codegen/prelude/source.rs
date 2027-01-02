use super::{Prelude, WORD_PARTS, declaration_body, words};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const MARKER: &str = "//@family ";

fn name(line: &str) -> Option<&str> {
    let rest = declaration_body(line)?;
    let first = *rest.as_bytes().first()?;
    if first.is_ascii_digit() || !WORD_PARTS[usize::from(first)] {
        return None;
    }
    words(rest).next()
}

fn definitions(text: &str) -> BTreeMap<&str, &str> {
    let mut result = BTreeMap::new();
    let mut offset = 0;
    let mut current = None;
    for line in text.split_inclusive('\n') {
        if line.starts_with(MARKER) {
            current = None;
        } else if let Some(key) = name(line) {
            current = Some((key, offset));
        }
        offset += line.len();
        if let Some((key, start)) = current
            && !line.trim_matches([' ', '\t', '\n']).is_empty()
        {
            result.insert(key, &text[start..offset - usize::from(line.ends_with('\n'))]);
        }
    }
    result
}

impl Prelude {
    pub fn sources(text: &str) -> impl Iterator<Item = (&str, &str)> {
        let mut lines = text.split_inclusive('\n');
        let mut next = Some(("", 0));
        let mut offset = 0;
        std::iter::from_fn(move || {
            let (family, start) = next.take()?;
            for line in lines.by_ref() {
                let end = offset;
                offset += line.len();
                if let Some(header) = line.strip_prefix(MARKER) {
                    next = Some((header.strip_suffix('\n').unwrap_or(header), offset));
                    let body = &text[start..end];
                    return Some((family, body.strip_suffix('\n').unwrap_or(body)));
                }
            }
            Some((family, &text[start..]))
        })
    }

    pub fn declared(text: &str) -> impl Iterator<Item = &str> {
        text.split('\n').filter_map(name)
    }

    pub fn identifiers(text: &str) -> impl Iterator<Item = &str> {
        let mut seen = std::collections::HashSet::new();
        words(text).filter(move |word| !word.as_bytes()[0].is_ascii_digit() && seen.insert(*word))
    }

    pub fn changes<'a>(base: &'a str, source: &'a str) -> (BTreeSet<&'a str>, BTreeSet<&'a str>) {
        let before = definitions(base);
        let after = definitions(source);
        let mut changed = BTreeSet::new();
        for (&key, &value) in &after {
            if before.get(key).is_none_or(|old| !loom_strings::equal(old, value)) {
                changed.insert(key);
            }
        }
        changed.extend(before.keys().copied().filter(|key| !after.contains_key(key)));
        let mut callers = HashMap::<_, Vec<_>>::new();
        for (&caller, &body) in &before {
            for word in Self::identifiers(body) {
                if word != caller && (before.contains_key(word) || after.contains_key(word)) {
                    callers.entry(word).or_default().push(caller);
                }
            }
        }
        let mut reaching = changed.clone();
        let mut queue: Vec<_> = changed.iter().copied().collect();
        while let Some(key) = queue.pop() {
            if let Some(names) = callers.remove(key) {
                queue.extend(names.into_iter().filter(|name| reaching.insert(name)));
            }
        }
        (changed, reaching)
    }
}

pub(crate) struct Bundle {
    parts: Vec<(String, String)>,
    owners: HashMap<String, usize>,
}

impl Bundle {
    pub(crate) fn new(text: &str) -> Self {
        let mut owners = HashMap::new();
        let parts = Prelude::sources(text)
            .enumerate()
            .map(|(index, (name, body))| {
                if index != 0 {
                    owners.extend(Prelude::declared(body).map(|key| (key.to_owned(), index)));
                }
                (name.to_owned(), body.to_owned())
            })
            .collect();
        Self { parts, owners }
    }

    pub(crate) fn append(&mut self, key: &str, definition: &str) {
        let index = self.owners.get(key).copied().unwrap_or(0);
        let text = &mut self.parts[index].1;
        text.push('\n');
        text.push_str(definition);
        text.push('\n');
    }

    pub(crate) fn text(&self) -> String {
        let mut text = self.parts[0].1.clone();
        for (name, body) in &self.parts[1..] {
            text.push('\n');
            text.push_str(MARKER);
            text.push_str(name);
            text.push('\n');
            text.push_str(body);
        }
        text
    }

    pub(crate) fn appending(text: &str, definition: &str) -> String {
        let mut bundle = Self::new(text);
        if bundle.parts.len() == 1 {
            return format!("{text}\n{definition}");
        }
        bundle.append(Prelude::declared(definition).next().unwrap_or(""), definition);
        bundle.text()
    }
}
