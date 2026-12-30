use super::fixture_value;
use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_compiler::{
    Value,
    documentation::{
        catalog,
        guide::{Guide, Host},
        index_sources, lookup,
        reference::{HostVocabulary, reference},
        search::{self, Index, Section},
        topics,
    },
    json,
};
use loom_runtime::session::{
    Input::{self, Bool, Double, Int, List, Record, Text},
    packet,
};

#[derive(Default)]
pub(super) struct Output(pub(super) Vec<u8>);

impl Output {
    pub(super) fn count(&mut self, n: usize) {
        self.0.extend((n as u32).to_le_bytes());
    }

    pub(super) fn text(&mut self, text: &str) {
        self.count(text.len());
        self.0.extend(text.as_bytes());
    }

    pub(super) fn list<T>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        mut put: impl FnMut(&mut Self, T),
    ) {
        let start = self.0.len();
        self.count(0);
        let mut n = 0u32;
        for item in items {
            put(self, item);
            n += 1;
        }
        self.0[start..start + 4].copy_from_slice(&n.to_le_bytes());
    }

    fn number(&mut self, n: f64) {
        self.0.extend(n.to_le_bytes());
    }
}

enum Documents {
    Sections(Index),
    Host {
        guide: Guide,
        prelude: String,
        components: String,
        vocabulary: HostVocabulary,
    },
}

fn text(input: Input<'_>) -> Option<String> {
    if let Text(text) = input {
        Some(text.to_owned())
    } else {
        None
    }
}

fn texts(input: Input<'_>) -> Option<Vec<String>> {
    if let List(items) = input {
        items.iter().copied().map(text).collect()
    } else {
        None
    }
}

fn values(input: Input<'_>) -> Option<Vec<Value>> {
    let List(items) = input else { return None };
    items
        .iter()
        .map(|&item| fixture_value(item, 8, &mut { json::BYTE_LIMIT }))
        .collect()
}

fn section(input: Input<'_>) -> Option<Section> {
    let List([id, title, kind, names, keywords, body, Double(prior)]) = input else {
        return None;
    };
    let [id, title, kind, names, keywords, text] =
        [id, title, kind, names, keywords, body].map(|&field| text(field));
    Some(Section {
        id: id?,
        title: title?,
        kind: kind?,
        names: names?,
        keywords: keywords?,
        text: text?,
        prior: *prior,
    })
}

impl Documents {
    fn read(input: Input<'_>, previous: Option<&Self>) -> Option<Self> {
        let Record(fields) = input else { return None };
        let mut sections = Vec::new();
        for &(name, source) in fields {
            match (name, source) {
                ("host", List(host)) => return Self::host(host, previous),
                ("catalog", Bool(true)) => sections.extend(catalog::sections()),
                ("pages", names) => {
                    let names = texts(names)?;
                    let pages = names
                        .iter()
                        .filter_map(|name| Some((name.as_str(), topics::page(name)?)));
                    sections.extend(catalog::page_sections(pages));
                }
                ("libraries", libraries) => {
                    let libraries = values(libraries)?;
                    sections.extend(
                        libraries
                            .iter()
                            .flat_map(|library| index_sources::library(library, "library")),
                    );
                }
                (
                    "markdown",
                    List(
                        [
                            Text(text),
                            Text(id),
                            Text(topic),
                            Text(kind),
                            Int(limit),
                            Double(prior),
                        ],
                    ),
                ) => {
                    let limit = usize::try_from(*limit).ok()?;
                    sections.extend(index_sources::markdown(
                        text, id, topic, kind, limit, *prior,
                    ));
                }
                ("sections", List(rows)) => {
                    let rows = rows.iter().copied().map(section);
                    sections.extend(rows.collect::<Option<Vec<_>>>()?);
                }
                _ => return None,
            }
        }
        Some(Self::Sections(Index::new(sections)))
    }

    fn host(host: &[Input<'_>], previous: Option<&Self>) -> Option<Self> {
        let [
            Bool(is_loaded),
            docs,
            List(pages),
            libraries,
            root,
            paths,
            prelude,
            components,
            List(names),
        ] = host
        else {
            return None;
        };
        let page = |&page| {
            texts(page)?
                .try_into()
                .ok()
                .map(|[topic, text]: [String; 2]| (topic, text))
        };
        let paths = texts(*paths)?;
        let host = Host {
            is_loaded: *is_loaded,
            prelude: text(*docs),
            pages: pages.iter().map(page).collect::<Option<_>>()?,
            files: text(*root).map(|root| (root.into(), paths)),
        };
        let names: [_; 4] = names
            .iter()
            .copied()
            .map(texts)
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let [colors, fonts, images, capabilities] = names;
        let previous = previous.and_then(|known| {
            if let Self::Host { guide, .. } = known {
                Some(guide)
            } else {
                None
            }
        });
        Some(Self::Host {
            guide: Guide::new(host, &values(*libraries)?, previous),
            prelude: text(*prelude)?,
            components: text(*components)?,
            vocabulary: HostVocabulary {
                colors,
                fonts,
                images,
                capabilities,
            },
        })
    }

    fn index(&self) -> &Index {
        match self {
            Self::Sections(index) => index,
            Self::Host { guide, .. } => guide.index(),
        }
    }

    fn topics(&self) -> Vec<&str> {
        match self {
            Self::Sections(_) => Vec::new(),
            Self::Host { guide, .. } => guide.topics(),
        }
    }

    fn missed(documents: Option<&Self>, query: &str, topics: &[String]) -> String {
        let topics: Vec<_> = topics.iter().map(String::as_str).collect();
        let is_long = || {
            let query = query.replace("\r\n", "\n");
            lookup::query_words(&query).nth(1).is_some()
        };
        match documents {
            Some(Self::Host { guide, .. }) => guide.missed(query, &topics),
            None if !is_long() => {
                lookup::grep(query, &topics, &[], 0, 0, lookup::Miss::Only).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    fn answer(&self, query: &str, part: usize, limit: Option<usize>) -> Option<(String, usize)> {
        match self {
            Self::Host {
                guide,
                prelude,
                components,
                vocabulary,
            } if part == 0 || limit.is_none() => {
                let reference = || {
                    reference(
                        prelude,
                        components,
                        vocabulary,
                        loom_text_tools::is_word_scalar,
                    )
                };
                guide
                    .limited(query, part == 0, limit, reference)
                    .map(|text| (text.into_owned(), 0))
            }
            _ => self.index().page(query, part, limit.unwrap_or(0)),
        }
    }
}

fn answer(documents: Option<&Documents>, question: Input<'_>) -> Option<Vec<u8>> {
    let List([query, text, words, Int(part), limit, count, List(links)]) = question else {
        return None;
    };
    let size = |n: i64| usize::try_from(n).unwrap_or(0);
    let some = |n: &Input<'_>| if let Int(n) = n { Some(size(*n)) } else { None };
    let (part, limit, count) = (size(*part), some(limit), some(count));
    let words = texts(*words);
    let query = if let Text(query) = query {
        Some(*query)
    } else {
        None
    };
    let mut out = Output::default();
    let kinds = words.as_deref();
    let mut hits = Vec::new();
    let (mut found, mut line) = (None, String::new());
    if let Text(text) = text {
        found = match (query, limit) {
            (Some(title), limit) => Some(search::contents(text, title, part, limit.unwrap_or(0))),
            (None, Some(limit)) => Some((index_sources::clipped(text, limit), 0)),
            (None, None) => None,
        };
        let matched = words.iter().flatten().map(String::as_str).collect();
        line = search::excerpt(text, &matched, 180);
    } else if let Some(query) = query {
        match (documents, limit, count) {
            (_, None, Some(0)) => {
                line = Documents::missed(documents, query, kinds.unwrap_or_default());
            }
            (Some(documents), _, None) => found = documents.answer(query, part, limit),
            (Some(documents), None, Some(count)) => {
                hits = documents.index().ranked(query, kinds, count);
            }
            (Some(documents), Some(budget), Some(count)) => {
                let mut links = texts(List(links))?.into_iter();
                let index = documents.index();
                let shown = index.shown(query, kinds, count, budget, |_| links.next());
                if let Some((text, wanted)) = shown {
                    found = Some((text, wanted.is_some().into()));
                    line = wanted.unwrap_or_default();
                }
            }
            _ => {}
        }
    }
    out.list(&found, |out, (text, next)| {
        out.text(text);
        out.count(*next);
    });
    out.text(&line);
    let mut words = Vec::new();
    search::scan(query.unwrap_or_default(), |word| {
        words.push(search::stem(word))
    });
    out.list(&words, |out, word| out.text(word));
    out.list(search::terms(query.unwrap_or_default()), |out, term| {
        out.text(&term.text);
        out.number(term.weight);
        out.0.push(term.phrase.into());
    });
    out.list(hits, |out, hit| {
        out.count(hit.position);
        out.number(hit.score);
        out.list(hit.parts, Output::number);
        out.list(hit.matched, Output::text);
    });
    out.list(
        documents.map(Documents::topics).into_iter().flatten(),
        Output::text,
    );
    let sections = documents
        .filter(|_| query.is_none())
        .map(|documents| &documents.index().sections);
    out.list(sections.into_iter().flatten(), |out, section| {
        let Section {
            id,
            title,
            kind,
            names,
            keywords,
            text,
            prior,
        } = section;
        for field in [id, title, kind, names, keywords, text] {
            out.text(field);
        }
        out.number(*prior);
    });
    Some(out.0)
}

pub(crate) fn index(previous: u64, documents: &[u8]) -> LoomBridgeAnswer {
    keep(
        |_: &Documents| 1,
        || {
            packet::host_text(documents, |input| {
                Documents::read(input, find(previous).as_deref())
            })?
        },
    )
}

pub(crate) fn query(documents: u64, question: &[u8]) -> LoomBridgeAnswer {
    bytes(|| packet::host_text(question, |input| answer(find(documents).as_deref(), input))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prelude_longer_than_a_megabyte_is_documented() {
        let prelude = format!(
            "component Plain() {{ Text(\"a\") }}\n{}",
            "//\n".repeat(400_000)
        );
        let empty = List(&[]);
        let host = [
            Bool(false),
            Input::Null,
            empty,
            empty,
            Input::Null,
            empty,
            Text(&prelude),
            Text(""),
            List(&[empty; 4]),
        ];
        let documents = Documents::read(Record(&[("host", List(&host))]), None).unwrap();
        let (text, _) = documents.answer("reference", 0, None).unwrap();
        assert!(text.len() > prelude.len() && text.contains("- `Plain()`"));
    }
}
