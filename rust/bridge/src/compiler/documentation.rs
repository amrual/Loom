use super::{Ask, fixture_value};
use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_compiler::{
    Record as Config, Value,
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
use std::sync::Arc;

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
        let mut libraries = Vec::new();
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
                ("libraries", List(items)) => libraries = values(List(items)).unwrap_or_default(),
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
        for library in &libraries {
            sections.extend(index_sources::library(library, "library"));
        }
        Some(Self::Sections(Index::new(sections)))
    }

    fn host(host: &[Input<'_>], previous: Option<&Self>) -> Option<Self> {
        let [
            Bool(is_loaded),
            docs,
            List(pages),
            libraries,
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
        let host = Host {
            is_loaded: *is_loaded,
            prelude: text(*docs),
            pages: pages.iter().map(page).collect::<Option<_>>()?,
            files: None,
        };
        let names: [_; 3] = names
            .iter()
            .copied()
            .map(texts)
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let [colors, fonts, images] = names;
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
                capabilities: Vec::new(),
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

fn write_section(out: &mut Output, section: &Section) {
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
}

fn answer(documents: Option<&Documents>, question: Input<'_>) -> Option<Vec<u8>> {
    let List([query, text, words, Int(raw_part), limit, count, List(links)]) = question else {
        return None;
    };
    let size = |n: i64| usize::try_from(n).unwrap_or(0);
    let some = |n: &Input<'_>| if let Int(n) = n { Some(size(*n)) } else { None };
    let (part, limit, count) = (size(*raw_part), some(limit), some(count));
    let words = texts(*words);
    let query = if let Text(query) = query {
        Some(*query)
    } else {
        None
    };
    let mut out = Output::default();
    let kinds = words.as_deref();
    if let Text(text) = text {
        match (query, limit, kinds) {
            (Some(title), limit, _) => {
                let (body, next) = search::contents(text, title, part, limit.unwrap_or(0));
                out.text(&body);
                out.count(next);
            }
            (None, Some(limit), _) => out.text(&index_sources::clipped(text, limit)),
            (None, None, Some(terms)) => {
                let matched = terms.iter().map(String::as_str).collect();
                out.text(&search::excerpt(text, &matched, 180));
            }
            (None, None, None) => {
                let mut stems = Vec::new();
                search::scan(text, |word| stems.push(search::stem(word)));
                out.list(stems, |out, word| out.text(&word));
            }
        }
    } else if let Some(query) = query {
        match (documents, limit, count) {
            (_, None, Some(0)) => {
                out.text(&Documents::missed(
                    documents,
                    query,
                    kinds.unwrap_or_default(),
                ));
            }
            (Some(documents), None, None) if *raw_part < 0 => {
                if let Some(section) = documents.index().section(query) {
                    write_section(&mut out, section);
                }
            }
            (Some(documents), None, None) if query.is_empty() && part == 0 => {
                out.list(documents.topics(), Output::text);
            }
            (Some(documents), _, None) => {
                if let Some((text, next)) = documents.answer(query, part, limit) {
                    out.text(&text);
                    out.count(next);
                }
            }
            (Some(documents), None, Some(count)) => {
                let hits = documents.index().ranked(query, kinds, count);
                out.list(hits, |out, hit| {
                    write_section(out, hit.section);
                    out.number(hit.score);
                    out.list(hit.parts, Output::number);
                    out.list(hit.matched, Output::text);
                });
            }
            (Some(documents), Some(budget), Some(count)) => {
                let mut links = texts(List(links))?.into_iter();
                let index = documents.index();
                if let Some((text, wanted)) =
                    index.shown(query, kinds, count, budget, |_| links.next())
                {
                    out.0.push(wanted.is_some().into());
                    out.text(wanted.as_deref().unwrap_or(&text));
                }
            }
            (None, None, None) => out.list(search::terms(query), |out, term| {
                out.text(&term.text);
                out.0.push(term.phrase.into());
            }),
            _ => return None,
        }
    } else if let Some(documents) = documents {
        out.list(&documents.index().sections, write_section);
    }
    Some(out.0)
}

fn known(config: &Config) -> Option<Arc<Documents>> {
    match config.get("documents")? {
        Value::Int(id) => find(u64::try_from(*id).ok()?),
        _ => None,
    }
}

pub(super) fn index(config: &Config, ask: Ask<'_>) -> LoomBridgeAnswer {
    keep(
        |_: &Documents| 1,
        || {
            packet::host_text(&ask(3, Vec::new())?, |input| {
                Documents::read(input, known(config).as_deref())
            })?
        },
    )
}

pub(super) fn query(config: &Config, ask: Ask<'_>) -> LoomBridgeAnswer {
    bytes(|| packet::host_text(&ask(3, Vec::new())?, |input| answer(known(config).as_deref(), input))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Reader<'a>(&'a [u8]);

    impl<'a> Reader<'a> {
        fn byte(&mut self) -> Option<u8> {
            let (&first, rest) = self.0.split_first()?;
            self.0 = rest;
            Some(first)
        }

        fn count(&mut self) -> Option<usize> {
            let (head, rest) = self.0.split_at_checked(4)?;
            self.0 = rest;
            Some(u32::from_le_bytes(head.try_into().ok()?) as usize)
        }

        fn double(&mut self) -> Option<f64> {
            let (head, rest) = self.0.split_at_checked(8)?;
            self.0 = rest;
            Some(f64::from_le_bytes(head.try_into().ok()?))
        }

        fn text(&mut self) -> Option<String> {
            let n = self.count()?;
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            String::from_utf8(head.to_vec()).ok()
        }

        fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
            let n = self.count()?;
            (0..n).map(|_| read(self)).collect()
        }

        fn section(&mut self) -> Option<Section> {
            Some(Section {
                id: self.text()?,
                title: self.text()?,
                kind: self.text()?,
                names: self.text()?,
                keywords: self.text()?,
                text: self.text()?,
                prior: self.double()?,
            })
        }
    }

    fn ask_doc(
        documents: Option<&Documents>,
        query: Input<'_>,
        text: Input<'_>,
        words: Input<'_>,
        part: i64,
        limit: Input<'_>,
        count: Input<'_>,
        links: &[Input<'_>],
    ) -> Vec<u8> {
        let fields = [query, text, words, Int(part), limit, count, List(links)];
        answer(documents, List(&fields)).unwrap()
    }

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
            Text(&prelude),
            Text(""),
            List(&[empty; 3]),
        ];
        let documents = Documents::read(Record(&[("host", List(&host))]), None).unwrap();
        let (text, _) = documents.answer("reference", 0, None).unwrap();
        assert!(text.len() > prelude.len() && text.contains("- `Plain()`"));
    }

    #[test]
    fn an_oversized_library_keeps_the_catalog_and_pages() {
        let empty = List(&[]);
        let page_names: Vec<_> = topics::written().map(|(topic, _)| Text(topic)).collect();
        let builtins = Documents::read(
            Record(&[("catalog", Bool(true)), ("pages", List(&page_names)), ("libraries", empty)]),
            None,
        )
        .unwrap();
        let huge = "a".repeat(json::BYTE_LIMIT);
        let oversized_lib = Record(&[
            ("name", Text("demo")),
            ("summary", Text(&huge)),
            ("functions", empty),
        ]);
        let oversized_only =
            Documents::read(Record(&[("libraries", List(&[oversized_lib]))]), None).unwrap();
        assert!(oversized_only.index().sections.is_empty());
        let with_oversized = Documents::read(
            Record(&[
                ("catalog", Bool(true)),
                ("pages", List(&page_names)),
                ("libraries", List(&[oversized_lib])),
            ]),
            None,
        )
        .unwrap();
        assert!(!builtins.index().sections.is_empty());
        assert_eq!(with_oversized.index().sections, builtins.index().sections);

        let small_lib = Record(&[
            ("name", Text("demo")),
            ("summary", Text("0123456789")),
            ("functions", empty),
        ]);
        let with_small = Documents::read(
            Record(&[
                ("catalog", Bool(true)),
                ("pages", List(&page_names)),
                ("libraries", List(&[small_lib])),
            ]),
            None,
        )
        .unwrap();
        assert_eq!(
            with_small.index().sections.len(),
            builtins.index().sections.len() + 1
        );
    }

    #[test]
    fn section_lookup_and_ranked_hits_decode_through_the_bridge() {
        let body = "Scroll to bottom\n".repeat(100);
        let row = [
            Text("guide"),
            Text("Scroll"),
            Text("guide"),
            Text(""),
            Text(""),
            Text(&body),
            Double(1.),
        ];
        let documents = Documents::read(
            Record(&[("sections", List(&[List(&row), List(&row)]))]),
            None,
        )
        .unwrap();

        let bytes = ask_doc(
            None,
            Input::Null,
            Text("TextField buttons"),
            Input::Null,
            0,
            Input::Null,
            Input::Null,
            &[],
        );
        assert_eq!(
            Reader(&bytes).list(Reader::text).unwrap(),
            ["text", "field", "button"]
        );

        let bytes = ask_doc(
            None,
            Text("scroll to bottom"),
            Input::Null,
            Input::Null,
            0,
            Input::Null,
            Input::Null,
            &[],
        );
        let terms = Reader(&bytes)
            .list(|r| Some((r.text()?, r.byte()? != 0)))
            .unwrap();
        assert_eq!(
            terms,
            [
                ("scroll".into(), true),
                ("to".into(), false),
                ("bottom".into(), true),
            ]
        );

        let bytes = ask_doc(
            Some(&documents),
            Text("GUIDE"),
            Input::Null,
            Input::Null,
            -1,
            Input::Null,
            Input::Null,
            &[],
        );
        let found = Reader(&bytes).section().unwrap();
        assert_eq!(found.id, "guide");
        assert_eq!(found.text, body);

        let missing = ask_doc(
            Some(&documents),
            Text("missing"),
            Input::Null,
            Input::Null,
            -1,
            Input::Null,
            Input::Null,
            &[],
        );
        assert!(Reader(&missing).section().is_none());

        let kinds = [Text("guide")];
        let bytes = ask_doc(
            Some(&documents),
            Text("scroll to bottom"),
            Input::Null,
            List(&kinds),
            0,
            Input::Null,
            Int(10),
            &[],
        );
        let hits = Reader(&bytes)
            .list(|r| {
                Some((
                    r.section()?,
                    r.double()?,
                    r.list(Reader::double)?,
                    r.list(Reader::text)?,
                ))
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, found);
        assert!(hits[0].1 > 0.);
        assert_eq!(hits[0].2.len(), terms.len());
        assert!(hits[0].3.iter().any(|word| word == "scroll"));

        let bytes = ask_doc(
            Some(&documents),
            Text("guide"),
            Input::Null,
            Input::Null,
            1,
            Int(1300),
            Input::Null,
            &[],
        );
        let mut reader = Reader(&bytes);
        let paged = reader.text().unwrap();
        assert_eq!(reader.count(), Some(2));
        assert!(paged.ends_with("… next: "));

        let bytes = ask_doc(
            None,
            Text("Scroll"),
            Text(&body),
            Input::Null,
            1,
            Int(1300),
            Input::Null,
            &[],
        );
        let mut reader = Reader(&bytes);
        let contents = reader.text().unwrap();
        assert_eq!(reader.count(), Some(2));
        assert!(contents.starts_with("Scroll: part 1 of 2"));
        assert!(contents.ends_with("… next part: "));
    }

    #[test]
    fn host_pages_missed_and_prelude_status_flow_through_the_bridge() {
        let empty = List(&[]);
        let make_host = |is_loaded: bool,
                         prelude_docs: Input<'_>,
                         pages: &[Input<'_>],
                         prelude: &str| {
            let host = [
                Bool(is_loaded),
                prelude_docs,
                List(pages),
                empty,
                Text(prelude),
                Text(""),
                List(&[empty; 3]),
            ];
            Documents::read(Record(&[("host", List(&host))]), None).unwrap()
        };

        let first_page = [Text("example"), Text("## Sample\nZzfixture zzfixture\nZZFIXTURE")];
        let first = make_host(true, Input::Null, &[List(&first_page)], "");
        let (missed, _) = first.answer("grep ZZfixture zzmissing zzfixture", 0, Some(4000)).unwrap();
        let bullets: Vec<_> = missed.lines().filter(|line| line.starts_with("- ")).collect();
        assert_eq!(
            bullets,
            [
                "- zzfixture: 2 lines; `loomc docs search zzfixture`",
                "- zzmissing: no lines",
                "- zzfixture: 2 lines; `loomc docs search zzfixture`",
            ]
        );

        let second_page = [Text("example"), Text("## Sample\nzzfixture zzmissing")];
        let second = make_host(true, Input::Null, &[List(&second_page)], "");
        let (found, _) = second.answer("grep zzfixture zzmissing", 0, Some(4000)).unwrap();
        assert!(found.contains("example › Sample: zzfixture zzmissing"));
        assert_eq!(
            second.answer("example", 0, None).unwrap().0,
            "## Sample\nzzfixture zzmissing"
        );

        let topics: Vec<_> = second.topics().into_iter().map(str::to_owned).collect();
        assert!(Documents::missed(None, "zzabsent", &topics).ends_with(", example."));
        assert!(Documents::missed(None, "zzabsent zzfixture", &topics).is_empty());
        assert!(
            Documents::missed(Some(&second), "zzabsent zzfixture", &topics)
                .contains("\n- zzfixture: 1 lines;")
        );

        let engine = make_host(false, Input::Null, &[], "");
        assert!(
            engine
                .answer("prelude", 0, None)
                .unwrap()
                .0
                .starts_with("No host profile is loaded")
        );
        let shop = make_host(
            true,
            Input::Null,
            &[],
            "component PriceBadge(price: string) { Text(price) }",
        );
        assert!(shop.answer("reference", 0, None).unwrap().0.contains("PriceBadge"));
        assert!(
            shop.answer("prelude", 0, None)
                .unwrap()
                .0
                .starts_with("The loaded host has no guide to its prelude.")
        );
        let documented = make_host(true, Text("# Shop"), &[], "");
        assert_eq!(documented.answer("prelude", 0, None).unwrap().0, "# Shop");
    }
}
