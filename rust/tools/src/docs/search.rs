use super::vocabulary::{STOP, related};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub names: String,
    pub keywords: String,
    pub text: String,
    pub prior: f64,
}

pub fn stem(w: &str) -> String {
    if w.len() <= 3 || !w.is_ascii() {
        return w.into();
    }
    let mut s = if w.len() > 4 && w.ends_with("ies") {
        format!("{}y", &w[..w.len() - 3])
    } else if w.len() > 5 && w.ends_with("ing") {
        w[..w.len() - 3].into()
    } else if w.len() > 5 && w.ends_with("ed")
        || w.len() > 4
            && ["ches", "shes", "sses", "xes"]
                .iter()
                .any(|x| w.ends_with(x))
    {
        w[..w.len() - 2].into()
    } else if w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
        w[..w.len() - 1].into()
    } else {
        w.into()
    };
    let bytes = s.as_bytes();
    if bytes.len() > 3
        && bytes[bytes.len() - 2] == bytes[bytes.len() - 1]
        && !b"aeiouls".contains(&bytes[bytes.len() - 1])
    {
        s.pop();
    }
    s
}

pub fn scan(text: &str, mut found: impl FnMut(&str)) {
    let mut word = String::new();
    let mut chain = String::new();
    let mut prev_lower = false;
    for c in text.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_alphanumeric() || !c.is_ascii() {
            if c.is_ascii_uppercase() && prev_lower {
                if word.len() >= 2 {
                    found(&word)
                }
                word.clear();
                chain.clear();
            }
            word.push(c.to_ascii_lowercase());
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        } else {
            if word.is_empty() {
                chain.clear()
            } else {
                if word.len() >= 2 {
                    found(&word)
                }
                if !chain.is_empty() {
                    chain.push_str(&word);
                    if chain.len() >= 2 {
                        found(&chain)
                    }
                } else if c == '-' {
                    chain.push_str(&word)
                }
                if c != '-' {
                    chain.clear()
                }
                word.clear();
            }
            prev_lower = false;
        }
    }
}

pub fn symbols(query: &str) -> Vec<String> {
    fn trim(s: &str) -> &str {
        s.trim_matches(|c| "`'\"()[]{}:;?!".contains(c))
    }
    query
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|piece| {
            let mut name = trim(piece);
            while let Some(rest) = name.strip_suffix('.') {
                name = trim(rest)
            }
            name = name.strip_prefix('.').unwrap_or(name);
            if let Some((rest, _)) = name.split_once('(') {
                name = rest
            }
            (name.chars().count() >= 2).then(|| name.to_lowercase())
        })
        .collect()
}

pub struct Term {
    pub text: String,
    pub weight: f64,
    pub phrase: bool,
}
pub fn terms(query: &str) -> Vec<Term> {
    let mut terms: Vec<Term> = Vec::new();
    let mut add = |word: String, weight: f64, phrase: bool| {
        if let Some(old) = terms.iter_mut().find(|t| t.text == word) {
            if old.weight < weight {
                old.weight = weight;
                old.phrase = phrase
            }
        } else {
            terms.push(Term {
                text: word,
                weight,
                phrase,
            })
        }
    };
    let mut synonyms = Vec::new();
    for token in query.split(|c: char| !c.is_alphanumeric()) {
        let lower = token.to_lowercase();
        if lower.chars().count() < 2 || lower.chars().next().is_some_and(char::is_numeric) {
            continue;
        }
        scan(token, |raw| {
            let word = stem(raw);
            if STOP.contains(&word.as_str()) || STOP.contains(&lower.as_str()) {
                add(word, 0.2, false)
            } else {
                let forms = related(raw);
                synonyms.extend(if forms.is_empty() {
                    related(&word)
                } else {
                    forms
                });
                add(word, 1., true)
            }
        })
    }
    for word in synonyms {
        add(stem(word), 0.6, false)
    }
    terms
}

fn typo(a: &[u8], b: &[u8], left: usize) -> bool {
    if a.len().abs_diff(b.len()) > left {
        return false;
    }
    let first = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    if first == a.len().min(b.len()) {
        return true;
    }
    left > 0
        && (typo(&a[first + 1..], &b[first + 1..], left - 1)
            || typo(&a[first + 1..], &b[first..], left - 1)
            || typo(&a[first..], &b[first + 1..], left - 1))
}

#[derive(Default)]
struct Word {
    text: String,
    postings: Vec<(usize, f32)>,
    rarity: f64,
}

pub struct Index {
    pub sections: Vec<Section>,
    tables: OnceLock<Tables>,
    last: Mutex<Option<(Wanted, Option<Arc<Summary>>)>>,
}

type Wanted = (String, Option<Vec<String>>, usize);

struct Tables {
    words: Vec<Word>,
    lookup: HashMap<String, usize>,
    vocabulary: HashMap<char, Vec<usize>>,
    forms: HashMap<char, Vec<(String, usize)>>,
    heads: Vec<Vec<usize>>,
    symbols: Vec<HashSet<String>>,
}

pub struct Hit<'a> {
    pub position: usize,
    pub section: &'a Section,
    pub score: f64,
    pub parts: Vec<f64>,
    pub matched: HashSet<&'a str>,
}

impl Index {
    pub fn new(input: Vec<Section>) -> Self {
        let mut seen = HashSet::new();
        let sections = input
            .into_iter()
            .filter(|s| seen.insert(s.id.clone()))
            .collect();
        Self { sections, tables: OnceLock::new(), last: Mutex::new(None) }
    }

    fn tables(&self) -> &Tables {
        self.tables.get_or_init(|| Tables::new(&self.sections))
    }
}

impl Tables {
    fn new(sections: &[Section]) -> Self {
        let mut words: Vec<Word> = Vec::new();
        let mut lookup = HashMap::new();
        let mut spellings: HashMap<String, (usize, bool)> = HashMap::new();
        let mut forms: HashMap<char, Vec<(String, usize)>> = HashMap::new();
        let mut lengths = Vec::new();
        let mut entries = Vec::new();
        let mut heads = Vec::new();
        let mut exact = Vec::new();
        for (i, s) in sections.iter().enumerate() {
            let mut counts: BTreeMap<usize, (usize, u8)> = BTreeMap::new();
            let mut length = 0;
            let mut head = Vec::new();
            for (field, text) in [
                (0, s.text.as_str()),
                (1, &format!("{} {}", s.names, s.id)),
                (2, &s.title),
                (4, &s.keywords),
            ] {
                if field == 2 {
                    head.push(usize::MAX)
                }
                scan(text, |raw| {
                    let raw = loom_strings::canonical(raw);
                    let raw = raw.as_ref();
                    let (word, in_body) = spellings.entry(raw.into()).or_insert_with(|| {
                        let stem = stem(raw);
                        let word = *lookup.entry(stem.clone()).or_insert_with(|| {
                            let i = words.len();
                            words.push(Word {
                                text: stem,
                                ..Default::default()
                            });
                            i
                        });
                        (word, false)
                    });
                    let value = counts.entry(*word).or_default();
                    if field == 0 {
                        if !*in_body && raw.len() >= 5 && raw != words[*word].text {
                            forms
                                .entry(raw.chars().next().unwrap())
                                .or_default()
                                .push((raw.into(), *word))
                        }
                        *in_body = true;
                        length += 1;
                        value.0 += 1;
                    } else {
                        value.1 |= field;
                        if field != 4 {
                            head.push(*word)
                        }
                    }
                })
            }
            heads.push(head);
            lengths.push(length.max(8));
            entries.extend(counts.into_iter().map(|(w, (n, f))| (i, w, n, f)));
            let mut names: HashSet<_> = symbols(&s.names).into_iter().collect();
            names.insert(s.id.to_lowercase());
            names.insert(s.id.rsplit('/').next().unwrap_or("").to_lowercase());
            exact.push(names);
        }
        let average = lengths.iter().sum::<usize>() as f64 / sections.len().max(1) as f64;
        for (section, word, count, field) in entries {
            let norm = 1.2 * (0.25 + 0.75 * lengths[section] as f64 / average.max(1.));
            let count = count as f64;
            let mut weight = count * 2.2 / (count + norm);
            if field & 1 != 0 {
                weight += 2.4
            }
            if field & 2 != 0 {
                weight += 1.6
            }
            if field & 4 != 0 {
                weight += 1.3
            }
            words[word].postings.push((section, weight as f32));
        }
        let mut vocabulary: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, w) in words.iter_mut().enumerate() {
            let count = w.postings.len() as f64;
            w.rarity = (1. + (sections.len() as f64 - count + 0.5) / (count + 0.5)).ln();
            vocabulary
                .entry(w.text.chars().next().unwrap())
                .or_default()
                .push(i);
        }
        Self {
            words,
            lookup,
            vocabulary,
            forms,
            heads,
            symbols: exact,
        }
    }

    fn expand(&self, term: &str) -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        let mut typos = Vec::new();
        if let Some(i) = self.lookup.get(term) {
            out.push((*i, 1.))
        }
        let limit = if term.len() >= 8 { 2 } else { 1 };
        let Some(first) = term.chars().next() else {
            return out;
        };
        for &i in self.vocabulary.get(&first).into_iter().flatten() {
            let candidate = &self.words[i].text;
            if candidate == term {
                continue;
            }
            if term.len() >= 4 && candidate.starts_with(term) {
                out.push((
                    i,
                    if candidate.len() - term.len() <= 3 {
                        0.85
                    } else {
                        0.55
                    },
                ))
            } else if candidate.len() >= 4
                && term.starts_with(candidate)
                && term.len() - candidate.len() <= 3
            {
                out.push((i, 0.7))
            } else if out.len() < 3
                && term.len() >= 5
                && typo(candidate.as_bytes(), term.as_bytes(), limit)
            {
                typos.push(i)
            }
        }
        typos.sort_by_key(|&i| &self.words[i].text);
        out.extend(
            typos
                .into_iter()
                .take(3usize.saturating_sub(out.len()))
                .map(|i| (i, 0.6)),
        );
        if !self.lookup.contains_key(term) && term.len() >= 5 {
            let mut seen: HashSet<_> = out.iter().map(|p| p.0).collect();
            for (raw, w) in self.forms.get(&first).into_iter().flatten() {
                if !seen.contains(w) && typo(raw.as_bytes(), term.as_bytes(), limit) {
                    seen.insert(*w);
                    out.push((*w, 0.6));
                }
            }
        }
        if out.len() > 24 {
            out.sort_by(|(a, x), (b, y)| {
                f64::total_cmp(y, x).then_with(|| self.words[*a].text.cmp(&self.words[*b].text))
            });
            out.truncate(24)
        }
        out
    }

}

impl Index {
    pub fn rank(&self, query: &str, kind: Option<&str>, limit: usize) -> Vec<Hit<'_>> {
        let tables = self.tables();
        let query = loom_strings::canonical(query);
        let query = query.as_ref();
        let terms = terms(query);
        let wanted: HashSet<_> = symbols(query).into_iter().collect();
        let mut rows: HashMap<usize, Vec<f64>> = HashMap::new();
        let mut expanded = HashSet::new();
        for (t, term) in terms.iter().enumerate() {
            let exact = tables.lookup.get(&term.text).map(|&i| tables.words[i].rarity);
            for (w, closeness) in tables.expand(&term.text) {
                expanded.insert(w);
                let word = &tables.words[w];
                let inflection = word.text.strip_prefix(&term.text).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "" | "s" | "es" | "ing" | "ings" | "ed" | "er" | "ers" | "ion" | "ions"
                    )
                });
                let factor = closeness
                    * term.weight
                    * if inflection {
                        word.rarity
                    } else {
                        word.rarity.min(exact.unwrap_or(word.rarity))
                    };
                for &(s, weight) in &word.postings {
                    if kind.is_some_and(|kind| kind != self.sections[s].kind) {
                        continue;
                    }
                    let row = rows.entry(s).or_insert_with(|| vec![0.; terms.len()]);
                    row[t] = row[t].max(factor * f64::from(weight));
                }
            }
        }
        let phrase_count = terms.iter().filter(|t| t.phrase).count().max(1);
        let mut scores: Vec<_> = rows
            .into_iter()
            .map(|(i, row)| {
                let used: Vec<_> = terms
                    .iter()
                    .enumerate()
                    .filter_map(|(j, t)| (t.phrase && row[j] > 0.).then_some(j))
                    .collect();
                let mut score = row.iter().sum::<f64>()
                    * (0.35 + 0.65 * used.len() as f64 / phrase_count as f64);
                for pair in used.windows(2) {
                    let a = &terms[pair[0]].text;
                    let b = &terms[pair[1]].text;
                    if tables.heads[i].windows(2).any(|pair| {
                        let (Some(x), Some(y)) = (tables.words.get(pair[0]), tables.words.get(pair[1]))
                        else {
                            return false;
                        };
                        x.text.starts_with(a) && y.text.starts_with(b)
                            || x.text.starts_with(b) && y.text.starts_with(a)
                    }) {
                        score += 0.5 * (row[pair[0]] + row[pair[1]])
                    }
                }
                if !wanted.is_disjoint(&tables.symbols[i]) {
                    score = score * 1.6 + 4.
                }
                (i, score * self.sections[i].prior, row)
            })
            .collect();
        scores.sort_by(|(a, x, _), (b, y, _)| {
            y.total_cmp(x)
                .then_with(|| self.sections[*a].id.cmp(&self.sections[*b].id))
        });
        scores
            .into_iter()
            .take(limit)
            .map(|(i, score, parts)| {
                let matched = expanded
                    .iter()
                    .filter_map(|&w| {
                        let word = &tables.words[w];
                        word.postings
                            .binary_search_by_key(&i, |p| p.0)
                            .ok()
                            .map(|_| word.text.as_str())
                    })
                    .collect();
                Hit {
                    position: i,
                    section: &self.sections[i],
                    score,
                    parts,
                    matched,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn section(s: &str) -> Section {
        Section {
            id: s.into(),
            title: s.into(),
            kind: "topic".into(),
            names: String::new(),
            keywords: String::new(),
            text: s.into(),
            prior: 1.,
        }
    }

    #[test]
    fn pasted_whitespace_preserves_exact_symbol_scores() {
        let index = Index::new(vec![section("lineLimit"), section("frame")]);
        let scores = |query: &str| {
            index
                .rank(query, None, 2)
                .into_iter()
                .map(|hit| (hit.position, hit.score))
                .collect::<Vec<_>>()
        };
        let expected = scores("lineLimit frame");
        assert_eq!(expected.len(), 2);
        for separator in ["\t", "\r\n", "\u{a0}", ","] {
            assert_eq!(scores(&format!("lineLimit{separator}frame")), expected);
        }
    }

    #[test]
    fn exact_and_prefix_matches_fill_the_budget_before_typos() {
        let list = ["store", "storefront", "storehouse", "story", "stork"];
        for reverse in [false, true] {
            let mut sections: Vec<_> = list.iter().map(|s| section(s)).collect();
            if reverse {
                sections.reverse()
            }
            let index = Index::new(sections);
            assert_eq!(
                index
                    .rank("store", None, 10)
                    .iter()
                    .map(|h| h.section.id.as_str())
                    .collect::<Vec<_>>(),
                ["store", "storefront", "storehouse"]
            );
        }
    }

    #[test]
    fn expansion_limits_break_ties_consistently() {
        let prefixes: Vec<_> = (10..40).map(|i| format!("widget{i}q")).collect();
        let list: Vec<_> = prefixes
            .iter()
            .map(String::as_str)
            .chain(["stone", "store", "stole", "stove", "stoke"])
            .collect();
        for reverse in [false, true] {
            let mut sections: Vec<_> = list.iter().map(|s| section(s)).collect();
            if reverse {
                sections.reverse()
            }
            let index = Index::new(sections);
            let expanded = |term| {
                let tables = index.tables();
                let found = tables.expand(term).into_iter();
                found.map(|(i, _)| tables.words[i].text.as_str()).collect::<Vec<_>>()
            };
            assert_eq!(expanded("widget"), prefixes[..24]);
            assert_eq!(expanded("stoxe"), ["stoke", "stole", "stone"]);
        }
    }

    #[test]
    fn a_search_asks_for_its_links_in_their_order_and_ranks_once() {
        let long = Section { text: "zzquokka line\n".repeat(700), ..section("long") };
        let index = Index::new(vec![long, section("short")]);
        let shown = |query: &str, links: &[&str]| {
            let mut links = links.iter();
            index.shown(query, None, 8, 6000, |_| links.next().map(|&link| link.to_owned()))
        };
        assert_eq!(shown("zzmissing", &[]), None);
        assert_eq!(shown("short", &[]).unwrap().1.as_deref(), Some("<id>"));
        let (text, wanted) = shown("short", &["one"]).unwrap();
        assert!(text.contains("Read one with one;") && text.ends_with("--- short\nshort") && wanted.is_none());
        assert_eq!(shown("zzquokka", &[]).unwrap().1.as_deref(), Some("<id>"));
        let ranked = index.summary("zzquokka", None, 8).unwrap();
        assert_eq!(shown("zzquokka", &["one"]).unwrap().1.as_deref(), Some("long"));
        let (text, wanted) = shown("zzquokka", &["one", "two"]).unwrap();
        assert!(text.contains("Read one with one;") && text.ends_with("… continues: two") && wanted.is_none());
        assert!(Arc::ptr_eq(&ranked, &index.summary("zzquokka", None, 8).unwrap()));
        assert!(index.summary("zzquokka", Some(&[]), 8).is_none());
        assert!(index.summary("zzquokka", None, 0).is_none());
    }

    #[test]
    fn a_word_weighs_by_its_count_and_its_places_in_every_section() {
        let pieces = [
            "animate", "animated", "Animating", "list", "lists", "TextField", "on-tap", "é", "e\u{301}", "crème",
            "Жизнь", "x", "a1", "status", "cities", "🙂", "chat.open", "`Row`", "boxes", "\n", "|",
        ];
        let mut state = 1747u64;
        let mut text = |most: u64| {
            let mut next = |limit: u64| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) % limit
            };
            let words: Vec<_> = (0..next(most)).map(|_| pieces[next(pieces.len() as u64) as usize]).collect();
            words.join([" ", "", "-", ", "][next(4) as usize])
        };
        let random = (0..300).map(|n| Section {
            id: format!("page{}/{}", n % 280, text(3)),
            title: text(5),
            kind: "test".into(),
            names: text(4),
            keywords: text(4),
            text: text(60),
            prior: 1.,
        });
        let random: Vec<_> = random.collect();
        let engine = crate::documentation::guide::Guide::new(Default::default(), &[], None);
        let mut engine = engine.index().sections.clone();
        let again = Section { text: "said once more".into(), ..engine[3].clone() };
        engine.push(again);
        for input in [engine, random, Vec::new()] {
            assert_tables(input);
        }
    }

    fn assert_tables(input: Vec<Section>) {
        let mut unique: Vec<Section> = Vec::new();
        for section in &input {
            if unique.iter().all(|known| known.id != section.id) {
                unique.push(section.clone());
            }
        }
        let index = Index::new(input);
        assert_eq!(index.sections, unique);
        let raw = |text: &str| {
            let mut words = Vec::new();
            scan(text, |word| words.push(loom_strings::canonical(word).into_owned()));
            words
        };
        let words = |text: &str| raw(text).iter().map(|word| stem(word)).collect::<Vec<_>>();
        let bodies: Vec<_> = unique.iter().map(|section| words(&section.text)).collect();
        let lengths = bodies.iter().map(|body| body.len().max(8) as f64);
        let average = (lengths.sum::<f64>() / bodies.len().max(1) as f64).max(1.);
        let tables = index.tables();
        let mut expected: BTreeMap<String, Vec<(usize, f32)>> = BTreeMap::new();
        let mut spellings = BTreeSet::new();
        for (at, (section, body)) in unique.iter().zip(&bodies).enumerate() {
            let names = words(&format!("{} {}", section.names, section.id));
            let title = words(&section.title);
            let head = tables.heads[at].iter();
            let head = head.map(|&word| tables.words.get(word).map_or("", |word| word.text.as_str()));
            let named = names.iter().map(String::as_str);
            assert!(head.eq(named.chain([""]).chain(title.iter().map(String::as_str))), "{}", section.id);
            let places = [(names, 2.4), (title, 1.6), (words(&section.keywords), 1.3)];
            let mut counts: BTreeMap<&str, f64> = BTreeMap::new();
            for word in body {
                *counts.entry(word).or_default() += 1.;
            }
            for word in places.iter().flat_map(|(words, _)| words) {
                counts.entry(word).or_default();
            }
            let norm = 1.2 * (0.25 + 0.75 * body.len().max(8) as f64 / average);
            for (word, count) in counts {
                let placed = places.iter().filter(|(words, _)| words.iter().any(|other| other == word));
                let weight = placed.fold(count * 2.2 / (count + norm), |sum, (_, weight)| sum + weight);
                expected.entry(word.into()).or_default().push((at, weight as f32));
            }
            let changed = raw(&section.text).into_iter().map(|word| (stem(&word), word));
            spellings.extend(changed.filter(|(stem, word)| word.len() >= 5 && word != stem));
        }
        assert_eq!(tables.heads.len(), unique.len());
        assert_eq!(tables.words.len(), expected.len());
        for word in &tables.words {
            assert!(word.postings.windows(2).all(|pair| pair[0].0 < pair[1].0), "{}", word.text);
            assert_eq!(Some(&word.postings), expected.get(&word.text), "{}", word.text);
            let count = word.postings.len() as f64;
            assert_eq!(word.rarity, (1. + (unique.len() as f64 - count + 0.5) / (count + 0.5)).ln());
        }
        let by_letter = tables.vocabulary.iter().flat_map(|(first, words)| words.iter().map(move |&word| (first, word)));
        let mut vocabulary: Vec<_> = by_letter.collect();
        assert!(vocabulary.iter().all(|&(first, word)| tables.words[word].text.starts_with(*first)));
        vocabulary.sort_by_key(|&(_, word)| word);
        assert!(vocabulary.into_iter().map(|(_, word)| word).eq(0..tables.words.len()));
        let forms = tables.forms.iter().flat_map(|(first, forms)| forms.iter().map(move |form| (first, form)));
        let forms: Vec<_> = forms
            .map(|(first, (raw, word))| {
                assert!(raw.starts_with(*first));
                (tables.words[*word].text.clone(), raw.clone())
            })
            .collect();
        assert_eq!(forms.len(), spellings.len());
        assert_eq!(BTreeSet::from_iter(forms), spellings);
    }

    #[test]
    fn top_ranked_docs_keep_scores_and_matches_from_long_results() {
        let index = Index::new(
            (0..800)
                .map(|n| Section {
                    id: format!("reference/{n}"),
                    title: "Preview motion timing".into(),
                    kind: if n % 3 == 0 { "property" } else { "function" }.into(),
                    names: "motion.preview".into(),
                    keywords: if n % 17 == 0 {
                        "velocity"
                    } else {
                        "interpolation"
                    }
                    .into(),
                    text: "Preview motion between points using timing and interpolation.".into(),
                    prior: if n % 7 == 0 { 1.2 } else { 1. },
                })
                .collect(),
        );
        for kind in [None, Some("property")] {
            let all = index.rank("preview motion velocity", kind, 900);
            let top = index.rank("preview motion velocity", kind, 10);
            assert_eq!(top.len(), 10);
            assert_eq!(all.iter().take(10).count(), top.len());
            for (a, b) in top.iter().zip(&all) {
                assert_eq!(a.section.id, b.section.id);
                assert_eq!(a.score, b.score);
                assert_eq!(a.parts, b.parts);
                assert_eq!(a.matched, b.matched);
                assert!(a.matched.contains("preview") && a.matched.contains("motion"));
            }
        }
    }

    #[test]
    fn studio_reads_ranked_sections_case_insensitive_ids_and_continued_pages() {
        let mut words = Vec::new();
        scan("TextField buttons", |word| words.push(stem(word)));
        assert_eq!(words, ["text", "field", "button"]);
        let found = terms("scroll to bottom");
        assert_eq!(
            found.iter().map(|term| term.text.as_str()).collect::<Vec<_>>(),
            ["scroll", "to", "bottom"]
        );
        assert_eq!(
            found.iter().map(|term| term.phrase).collect::<Vec<_>>(),
            [true, false, true]
        );

        let page_section = Section {
            id: "guide".into(),
            title: "Scroll".into(),
            kind: "guide".into(),
            names: String::new(),
            keywords: String::new(),
            text: "Scroll to bottom\n".repeat(100),
            prior: 1.,
        };
        let unicode = Section {
            id: "café".into(),
            title: "Café".into(),
            kind: "guide".into(),
            names: String::new(),
            keywords: String::new(),
            text: "Coffee".into(),
            prior: 1.,
        };
        let index = Index::new(vec![page_section.clone(), page_section.clone(), unicode.clone()]);
        assert_eq!(index.sections.len(), 2);
        let kinds = vec!["guide".to_owned()];
        let hits = index.ranked("scroll to bottom", Some(&kinds), 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].section, &page_section);
        assert_eq!(hits[0].parts.len(), found.len());
        assert!(hits[0].matched.contains("scroll"));
        assert!(hits[0].score > 0.);
        assert!(index.ranked("scroll", None, 0).is_empty());
        assert_eq!(index.section("guide"), Some(&page_section));
        assert_eq!(index.section("GUIDE"), Some(&page_section));
        assert_eq!(index.section("CAFÉ"), Some(&unicode));
        assert_eq!(index.section("missing"), None);

        let (text, next) = index.page("guide", 1, 1300).unwrap();
        assert_eq!(next, 2);
        assert!(text.ends_with("… next: "));
        let (paged, next_part) = contents(&page_section.text, &page_section.title, 1, 1300);
        assert_eq!(next_part, 2);
        assert!(paged.starts_with("Scroll: part 1 of 2"));
        assert!(paged.ends_with("… next part: "));
    }

    #[test]
    fn shown_search_respects_budget_kinds_limits_and_link_order() {
        let long = Section {
            id: "example/long".into(),
            title: "Zzquokka".into(),
            kind: "example".into(),
            names: "zzquokka".into(),
            keywords: String::new(),
            text: "zzquokka é🙂\n".repeat(600),
            prior: 1.,
        };
        let short = Section {
            id: "quokka".into(),
            title: "Quokka".into(),
            kind: "example".into(),
            names: "quokka".into(),
            keywords: String::new(),
            text: "A short quokka.".into(),
            prior: 1.,
        };
        let index = Index::new(vec![long, short]);
        let (found, wanted) = index
            .shown("zzquokka", None, 8, 6000, |id| Some(format!("widget_docs(\"{id}\")")))
            .unwrap();
        assert_eq!(wanted, None);
        assert!(found.starts_with(
            "1 section for \"zzquokka\", best first. Read one with widget_docs(\"<id>\"); a long one continues with part 2, 3, …\n"
        ));
        assert!(found.ends_with("\n… continues: widget_docs(\"example/long\")"));
        assert!(found.len() < 6100);
        let views = vec!["view".to_owned()];
        assert!(index.shown("zzquokka", Some(&views), 8, 6000, |id| Some(id.to_owned())).is_none());
        assert!(index.shown("zzquokka", None, 0, 6000, |id| Some(id.to_owned())).is_none());

        let mut asked = Vec::new();
        let record = |asked: &mut Vec<String>, id: &str| {
            asked.push(id.to_owned());
            Some(format!("link{}({id})", asked.len()))
        };
        assert!(index.shown("zzmissing", None, 8, 6000, |id| record(&mut asked, id)).is_none());
        assert!(asked.is_empty());
        let (short_found, _) =
            index.shown("quokka", None, 8, 6000, |id| record(&mut asked, id)).unwrap();
        assert!(short_found.contains("Read one with link1(<id>);"));
        assert_eq!(asked, ["<id>"]);
        let (long_found, _) =
            index.shown("zzquokka", None, 8, 6000, |id| record(&mut asked, id)).unwrap();
        assert!(long_found.ends_with("\n… continues: link3(example/long)"));
        assert_eq!(asked, ["<id>", "<id>", "example/long"]);
    }
}

pub fn excerpt(text: &str, matched: &HashSet<&str>, width: usize) -> String {
    let mut best = "";
    let mut best_score = -1;
    let mut fence = false;
    for line in super::lines(text) {
        if line.starts_with("```") {
            fence = !fence;
            continue;
        }
        let line = line.trim_matches(|c| matches!(c, '\t' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}'));
        if line.is_empty() || line.starts_with('#') || line.starts_with("|---") {
            continue;
        }
        let mut hits = HashSet::new();
        scan(line, |word| {
            let word = stem(word);
            if matched.contains(word.as_str()) {
                hits.insert(word);
            }
        });
        let score = (hits.len() * 2) as i32 - i32::from(fence);
        if score > best_score {
            best = line;
            best_score = score
        }
    }
    let count = loom_strings::characters(best).count();
    if count <= width {
        return best.into();
    }
    let lower = best.to_lowercase();
    let mut terms: Vec<_> = matched.iter().collect();
    terms.sort_unstable();
    let anchor = terms
        .into_iter()
        .find_map(|s| lower.find(*s))
        .map_or(0, |at| loom_strings::characters(&lower[..at]).count());
    let start = anchor.saturating_sub(width / 3).min(count - width);
    format!(
        "{}{}…",
        if start > 0 { "…" } else { "" },
        loom_strings::characters(best).skip(start).take(width).collect::<String>()
    )
}

pub fn size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.)
    }
}

pub struct Summary {
    pub prefix: String,
    pub suffix: String,
    pub previews: Vec<usize>,
}

pub fn summary(query: &str, hits: &[Hit<'_>]) -> Option<Summary> {
    let best = hits.first()?.score;
    let strong: Vec<_> = hits.iter().filter(|h| h.score >= best * 0.2).collect();
    let n = strong.len();
    let prefix = format!(
        "{n} section{} for \"{query}\", best first. Read one with ",
        if n == 1 { "" } else { "s" }
    );
    let mut suffix = String::from("; a long one continues with part 2, 3, …\n");
    for (i, hit) in strong.iter().enumerate() {
        let section = hit.section;
        suffix.push_str(&format!(
            "\n{}. {} · {} · {}", i + 1, section.id, section.title, size(section.text.len() as i64)
        ));
        let excerpt = excerpt(&section.text, &hit.matched, 180);
        if !excerpt.is_empty() {
            suffix.push_str("\n   ");
            suffix.push_str(&excerpt)
        }
    }
    let previews = strong.iter().take(2).map(|hit| hit.position).collect();
    Some(Summary { prefix, suffix, previews })
}

pub fn preview(section: &Section, used: usize, budget: usize, shown: bool) -> Option<(String, bool)> {
    let remaining = budget.checked_sub(used + 80)?;
    if section.text.len() <= remaining {
        Some((format!("\n\n--- {}\n{}", section.id, section.text), false))
    } else if !shown && remaining > 1200 {
        Some((format!(
            "\n\n--- {} (first part)\n{}\n… continues: ",
            section.id, super::index_sources::clipped(&section.text, remaining)
        ), true))
    } else {
        None
    }
}

pub fn page(text: &str, id: &str, title: &str, part: usize, limit: usize) -> (String, usize) {
    let pages = super::pages(text, limit.saturating_sub(300).max(1000));
    let part = part.clamp(1, pages.len());
    let mut header = format!("{id} · {title}");
    if pages.len() > 1 {
        header.push_str(&format!(" · part {part} of {}", pages.len()))
    }
    header.push_str("\n\n");
    header.push_str(&pages[part - 1]);
    if part < pages.len() {
        header.push_str("\n\n… next: ");
        (header, part + 1)
    } else {
        (header, 0)
    }
}

pub fn contents(text: &str, title: &str, part: usize, limit: usize) -> (String, usize) {
    if text.len() <= limit {
        return (text.into(), 0);
    }
    let mut headings = Vec::new();
    let mut fence = false;
    for line in super::lines(text) {
        if line.starts_with("```") {
            fence = !fence;
        } else if !fence && let Some((level @ 2..=3, heading)) = super::heading(line) {
            headings.push(format!("{}- {heading}", if level == 3 { "  " } else { "" }));
        }
    }
    let mut toc = headings.join("\n");
    if toc.len() > limit / 4 {
        toc = super::index_sources::clipped(&toc, limit / 4);
        toc.push_str("\n  …");
    }
    let pages = super::pages(text, limit.saturating_sub(toc.len() + 400).max(1000));
    let part = part.clamp(1, pages.len());
    let mut out = format!("{title}: part {part} of {} ({} in all)", pages.len(), size(text.len() as i64));
    if !toc.is_empty() {
        out.push_str("\n\nContents:\n");
        out.push_str(&toc);
    }
    out.push_str("\n\n");
    out.push_str(&pages[part - 1]);
    if part < pages.len() {
        out.push_str("\n\n… next part: ");
        (out, part + 1)
    } else {
        (out, 0)
    }
}

impl Index {
    pub fn search(&self, query: &str, budget: usize) -> Option<String> {
        self.shown(query, None, 8, budget, |id| Some(format!("`loom docs {id}`"))).map(|(text, _)| text)
    }

    pub fn ranked(&self, query: &str, kinds: Option<&[String]>, count: usize) -> Vec<Hit<'_>> {
        let mut hits = self.rank(query, None, if kinds.is_some() { usize::MAX } else { count });
        hits.retain(|hit| kinds.is_none_or(|kinds| kinds.contains(&hit.section.kind)));
        hits.truncate(count);
        hits
    }

    fn summary(&self, query: &str, kinds: Option<&[String]>, count: usize) -> Option<Arc<Summary>> {
        let wanted = (query.to_owned(), kinds.map(<[_]>::to_vec), count);
        let last = || self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let known = last().as_ref().filter(|(known, _)| *known == wanted).map(|(_, summary)| summary.clone());
        known.unwrap_or_else(|| {
            let summary = summary(query, &self.ranked(query, kinds, count)).map(Arc::new);
            *last() = Some((wanted, summary.clone()));
            summary
        })
    }

    pub fn shown(
        &self,
        query: &str,
        kinds: Option<&[String]>,
        count: usize,
        budget: usize,
        mut link: impl FnMut(&str) -> Option<String>,
    ) -> Option<(String, Option<String>)> {
        let result = self.summary(query, kinds, count)?;
        let mut out = result.prefix.clone();
        let Some(first) = link("<id>") else {
            return Some((out, Some("<id>".into())));
        };
        out.push_str(&first);
        out.push_str(&result.suffix);
        let mut shown = false;
        for &position in &result.previews {
            let section = &self.sections[position];
            if let Some((text, continued)) = preview(section, out.len(), budget, shown) {
                out.push_str(&text);
                if continued {
                    let Some(more) = link(&section.id) else {
                        return Some((out, Some(section.id.clone())));
                    };
                    out.push_str(&more);
                }
                shown = true;
            }
        }
        Some((out, None))
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.id == id).or_else(|| {
            if id.is_ascii() {
                self.sections.iter().find(|s| s.id.eq_ignore_ascii_case(id))
            } else {
                let lower = id.to_lowercase();
                self.sections.iter().find(|s| s.id.to_lowercase() == lower)
            }
        })
    }

    pub fn page(&self, id: &str, part: usize, limit: usize) -> Option<(String, usize)> {
        let section = self.section(id)?;
        Some(page(&section.text, &section.id, &section.title, part, limit))
    }

    pub fn read(&self, id: &str, part: usize) -> Option<String> {
        let (mut out, next) = self.page(id, part, 8000)?;
        if next != 0 {
            out.push_str(&format!("`loom docs {id} {next}`"));
        }
        Some(out)
    }
}
