use super::{
    bounded, catalog, clip,
    index_sources::{self, get},
    lines,
    lookup::{self, Miss},
    names,
    search::{Index, Section},
    section_with_limit, sections,
    topics::{self, SYMBOL_PAGES, page, written},
};
use crate::{PropKey, Value, language::Fields};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

const NO_PRELUDE: &str = "No host profile is loaded, so there are no prelude components. The built-in views are listed in `loomc docs reference`. A host's prelude comes with its profile: pass `--profile <dir>`, a folder written by `loomc export-profile`, or use the host's own loomc.\n";

const NO_GUIDE: &str = "The loaded host has no guide to its prelude. Its components, if it has any, are listed in `loomc docs reference`.\n";

#[derive(Clone, Default, PartialEq)]
pub struct Host {
    pub is_loaded: bool,
    pub prelude: Option<String>,
    pub pages: Vec<(String, String)>,
    pub files: Option<(PathBuf, Vec<String>)>,
}

pub struct Guide {
    host: Host,
    libraries: (String, Vec<Section>),
    index: Arc<OnceLock<Index>>,
}

impl Guide {
    pub fn new(mut host: Host, libraries: &[Value], previous: Option<&Guide>) -> Self {
        let topics = topics::topics();
        host.pages.retain(|(topic, _)| !topics.contains(&topic.as_str()));
        let sections = libraries.iter().flat_map(|library| index_sources::library(library, "library")).collect();
        let libraries = (index_sources::libraries_reference(libraries), sections);
        let same = previous.filter(|guide| guide.host == host && guide.libraries == libraries);
        let index = same.map(|guide| guide.index.clone()).unwrap_or_default();
        Self { host, libraries, index }
    }

    pub fn topics(&self) -> Vec<&str> {
        let own = self.host.pages.iter().map(|(topic, _)| topic.as_str());
        topics::topics().into_iter().chain(own).collect()
    }

    fn page(&self, topic: &str) -> Option<&str> {
        page(topic).or_else(|| self.host.pages.iter().find(|(id, _)| id == topic).map(|(_, text)| text.as_str()))
    }

    pub fn index(&self) -> &Index {
        self.index.get_or_init(|| {
            let mut sections = catalog::sections();
            sections.extend(catalog::page_sections(written()));
            sections.extend_from_slice(&self.libraries.1);
            let mut read = |id: &str, text: &str, kind: &str, prior| {
                sections.extend(index_sources::markdown(text, id, id, kind, 4000, prior));
            };
            if let Some(text) = &self.host.prelude {
                read("prelude", text, "prelude", 1.);
            }
            for (topic, text) in &self.host.pages {
                read(topic, text, topic, 1.);
            }
            if let Some((root, paths)) = &self.host.files {
                for (id, text) in files(root, paths) {
                    read(&id, &text, "repository", 0.7);
                }
            }
            Index::new(sections)
        })
    }

    pub fn lookup(&self, query: &str, whole: bool, reference: impl FnOnce() -> String) -> Option<Cow<'_, str>> {
        self.limited(query, whole, None, reference)
    }

    pub fn missed(&self, query: &str, topics: &[&str]) -> String {
        lookup::grep(query, topics, &self.texts(), 0, 0, Miss::Only).unwrap_or_default()
    }

    pub fn limited(
        &self,
        query: &str,
        whole: bool,
        limit: Option<usize>,
        reference: impl FnOnce() -> String,
    ) -> Option<Cow<'_, str>> {
        let query = query.replace("\r\n", "\n");
        let words: Vec<_> = lookup::query_words(&query).collect();
        let (&first, rest) = words.split_first()?;
        let part = match rest {
            [] => Some(1),
            [number] => number.parse::<i64>().ok().map(|number| number.max(1) as usize),
            _ => None,
        };
        if let Some(part) = part {
            let text = match first {
                "prelude" | "reference" | "libraries" if limit.is_some() && rest.is_empty() => None,
                "prelude" if limit.is_some() => self.host.prelude.as_deref().map(Cow::Borrowed),
                "prelude" => {
                    let missing = if self.host.is_loaded { NO_GUIDE } else { NO_PRELUDE };
                    Some(self.host.prelude.as_deref().unwrap_or(missing).into())
                }
                "reference" => Some(reference().into()),
                "libraries" => Some(self.libraries.0.as_str().into()),
                _ => self.page(first).map(Cow::Borrowed),
            };
            if let Some(text) = text {
                return Some(if whole && rest.is_empty() { text } else { bounded(first, text, part) });
            }
            if first.contains(['/', '.', '#'])
                && let Some(text) = self.index().read(first, part)
            {
                return Some(text.into());
            }
        }
        let size = limit.unwrap_or(4000);
        let rest = rest.join(" ");
        if !rest.is_empty() {
            match first {
                "search" => {
                    return self
                        .index()
                        .search(&rest, 6000)
                        .or_else(|| self.grep(&rest, size, if limit.is_some() { Miss::Only } else { Miss::Explain }))
                        .map(Cow::Owned);
                }
                "grep" => return self.grep(&rest, size, Miss::Explain).map(Cow::Owned),
                _ => {}
            }
            if let Some(text) = self.page(first) {
                return section_with_limit(text, &rest, size).map(Cow::Owned);
            }
        }
        let function = called(&query).and_then(|name| self.libraries.1.iter().find(|entry| entry.title == name));
        let texts: Vec<_> =
            function.map(|entry| entry.text.clone()).into_iter().chain(limited_symbol(&query, size)).collect();
        (!texts.is_empty()).then(|| clip(&texts.join("\n\n"), size).into())
    }

    fn texts(&self) -> Vec<(&str, &str)> {
        let mut search: Vec<(&str, &str)> = written().collect();
        search.push(("libraries", &self.libraries.0));
        search.extend(self.host.pages.iter().map(|(topic, text)| (topic.as_str(), text.as_str())));
        search
    }

    fn grep(&self, query: &str, limit: usize, miss: Miss) -> Option<String> {
        lookup::grep(query, &self.topics(), &self.texts(), limit, 40, miss)
    }
}

fn files(root: &Path, paths: &[String]) -> Vec<(String, String)> {
    let (mut folders, named): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|path| root.join(path).is_dir());
    let mut found = BTreeSet::from_iter(named);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
            let path = format!("{folder}/{}", entry.file_name().display());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if path.ends_with(".md") {
                found.insert(path);
            }
        }
    }
    let read = |path: String| {
        let text = fs::read_to_string(root.join(&path)).ok()?;
        Some((path.strip_suffix(".md").unwrap_or(&path).to_owned(), text))
    };
    found.into_iter().filter_map(read).collect()
}

pub fn symbol(raw: &str) -> Option<String> {
    limited_symbol(raw, 4000)
}

fn called(raw: &str) -> Option<&str> {
    let name = raw.trim();
    let name = name.strip_prefix('.').unwrap_or(name);
    name.split('(').next().filter(|name| !name.is_empty())
}

fn limited_symbol(raw: &str, limit: usize) -> Option<String> {
    let name = called(raw)?;
    let all: Vec<_> = written()
        .filter(|(topic, _)| SYMBOL_PAGES.contains(topic))
        .flat_map(|(topic, text)| sections(text).into_iter().map(move |section| (topic, section)))
        .filter(|(_, section)| section.level == 3)
        .collect();
    let named = |wanted: &dyn Fn(&str) -> bool| -> Vec<_> {
        all.iter().filter(|(_, section)| names(section.heading).any(wanted)).collect()
    };
    let mut found = named(&|other| other == name);
    if found.is_empty() {
        found = named(&|other| other.eq_ignore_ascii_case(name));
    }
    if found.is_empty()
        && let Some((_, key)) = PropKey::aliases().iter().find(|(alias, _)| *alias == name)
    {
        found = named(&|other| other == key.name());
    }
    if found.is_empty()
        && let Some(row) = swiftui(name)
    {
        return Some(row);
    }
    let mut texts: Vec<_> = catalog::with(|entries| {
        let entries = entries.iter().filter(|entry| {
            matches!(get(entry, "kind"), "function" | "keyword" | "timer") && get(entry, "name") == name
        });
        entries
            .map(|entry| {
                let example = entry.string("example").map(|text| format!("\n\nExample: `{text}`"));
                format!("`{}`\n\n{}{}", get(entry, "signature"), get(entry, "summary"), example.unwrap_or_default())
            })
            .collect()
    });
    if found.is_empty() && texts.is_empty() {
        let defined = lookup::definitions(name, written(), 4);
        if !defined.is_empty() {
            return Some(clip(&defined.join("\n\n"), limit));
        }
    }
    let quoted = [format!("`{name}`"), format!("`{name}("), format!("`.{name}(")];
    if found.is_empty() {
        let mentions = |body: &[&str]| {
            let head: String = body.join(" ").chars().take(400).collect();
            quoted.iter().any(|form| head.contains(form))
        };
        found = all.iter().filter(|(_, section)| mentions(&section.body)).collect();
    }
    if found.is_empty() {
        let lines = page("stdlib").into_iter().flat_map(lines);
        let lines = lines.filter(|line| quoted[..2].iter().any(|form| line.contains(form)));
        texts.extend(lines.map(|line| format!("stdlib topic: {}", line.trim())));
    } else {
        texts = found.iter().map(|(topic, section)| format!("{topic} topic\n\n{}", section.text())).collect();
    }
    (!texts.is_empty()).then(|| clip(&texts.join("\n\n"), limit))
}

fn swiftui(name: &str) -> Option<String> {
    let start = sections(page("start")?);
    let forms = [format!("`{name}`"), format!("`{name}(")];
    [
        ("SwiftUI names with a Loom form", format!("`{name}` in Loom")),
        ("What a document cannot see or do", format!("Loom has no `{name}`")),
    ]
    .into_iter()
    .find_map(|(heading, title)| {
        let section = start.iter().find(|section| section.heading == heading)?;
        let mut rows = section.body.iter().filter(|line| line.starts_with("| "));
        let header = rows.next()?;
        let named =
            |row: &str| row.split('|').nth(1).is_some_and(|names| forms.iter().any(|form| names.contains(form)));
        let found: Vec<_> = rows.copied().filter(|row| named(row)).collect();
        (!found.is_empty())
            .then(|| format!("start topic, {heading}: {title}\n\n{header}\n|---|---|\n{}", found.join("\n")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documentation::reference::{HostVocabulary, reference};

    fn asked(guide: &Guide, query: &str) -> String {
        guide.lookup(query, false, String::new).unwrap_or_else(|| panic!("nothing for {query:?}")).into_owned()
    }

    #[test]
    fn hosting_topics_require_exact_names_and_the_state_clock_uses_seconds() {
        let guide = Guide::new(Host::default(), &[], None);
        let topics = guide.topics();
        for name in ["hosting", "hosting-windows", "state"] {
            assert!(topics.contains(&name));
        }
        assert_ne!(guide.page("hosting").unwrap(), guide.page("hosting-windows").unwrap());
        assert!(!topics.contains(&"../Docs/hosting"));
        assert_eq!(guide.page("../Docs/hosting"), None);
        let state = guide.page("state").unwrap();
        assert!(state.contains(r#"Text(formatDate(now, "time"))"#));
        assert!(!state.contains("formatDate(now / 1000"));
    }

    #[test]
    fn tabs_and_line_endings_part_the_words_of_a_question() {
        let guide = Guide::new(Host::default(), &[], None);
        for command in ["search", "grep"] {
            let answer = asked(&guide, &format!("{command} scroll bottom"));
            for between in ["\t", "\r\n"] {
                assert_eq!(asked(&guide, &format!("{command}{between}scroll{between}bottom")), answer);
            }
        }
        let long = asked(&guide, "grep to");
        assert!(long.len() <= 4000 && long.contains("cut at 4000 bytes") && long.lines().count() > 20);
    }

    #[test]
    fn the_index_clips_only_at_whole_lines() {
        assert_eq!(index_sources::clipped("short", 8000), "short");
        assert_eq!(index_sources::clipped("é🙂\nшар\nend", 9), "é🙂");
        assert_eq!(index_sources::clipped("é🙂", 3), "");
    }

    #[test]
    fn a_limit_cuts_an_answer_and_leaves_the_written_topics_out() {
        let guide = Guide::new(Host::default(), &[], None);
        let limited = |query: &str, limit| guide.limited(query, true, Some(limit), String::new).map(Cow::into_owned);
        for query in ["grep to", "padding", "views Text"] {
            assert_eq!(limited(query, 4000), Some(asked(&guide, query)));
            let cut = limited(query, 200).unwrap();
            assert!(cut.len() <= 200 && cut.contains("… cut at 200 bytes"), "{cut}");
        }
        let padding = limited("padding", 4000).unwrap();
        assert!(padding.contains("padding") && padding.len() <= 4000);
        let cut = limited("padding", 200).unwrap();
        assert!(cut.len() <= 200 && cut.ends_with("… cut at 200 bytes; read the whole topic with `loomc docs <topic>`"));
        assert_eq!(limited("NoSuchSymbol", 4000), None);
        assert_eq!(limited("layout", 200).as_deref(), page("layout"));
        assert!(guide.missed("zzqxv", &guide.topics()).starts_with("No line or section of the docs mentions zzqxv.\n"));
        assert_eq!(limited("search zzqxv", 4000), Some(guide.missed("zzqxv", &guide.topics())));
        assert!(guide.missed("zzqxv button", &guide.topics()).contains("\n- zzqxv: no lines\n- button: "));
        assert_ne!(limited("libraries", 4000), Some(asked(&guide, "libraries")));
        assert_eq!(limited("prelude 1", 4000), None);
    }

    #[test]
    fn a_long_list_of_images_is_whole_in_its_parts_and_can_be_found() {
        let images: Vec<_> = (0..1200).map(|n| format!("menu.icon.{n}")).chain(["zzlastglyph".into()]).collect();
        let host = HostVocabulary { images: images.clone(), ..HostVocabulary::EMPTY };
        let text = reference("", "", &host, char::is_alphanumeric);
        let parts: Vec<_> = (1..=8).map(|part| bounded("reference", text.as_str(), part)).collect();
        assert!(parts.iter().all(|part| part.len() <= 12_000));
        let shown: BTreeSet<_> = parts.iter().flat_map(|part| part.split([',', ' ', '\n'])).collect();
        assert!(images.iter().all(|name| shown.contains(name.as_str())));
        let index = Index::new(index_sources::markdown(&text, "guide", "guide", "repository", 4000, 1.));
        let section = index.rank("zzlastglyph", None, 1)[0].section;
        assert!(section.id.starts_with("guide/images") && section.text.contains("zzlastglyph"));
    }

    #[test]
    fn a_guide_holds_the_pages_of_its_host_and_the_files_of_its_repository() {
        let root = std::env::temp_dir().join(format!("loom-guide-{}", std::process::id()));
        fs::create_dir_all(root.join("notes/deep")).unwrap();
        for (path, text) in [
            ("notes/one.md", "# Notes\n\n## Quokka\n\nA zzquokka lives here."),
            ("notes/deep/two.md", "# Deep\n\nDeep zzquokka text."),
            ("notes/three.txt", "zzquokka, but not a page"),
        ] {
            fs::write(root.join(path), text).unwrap();
        }
        let page = |topic: &str, text: &str| (topic.to_owned(), text.to_owned());
        let host = Host {
            is_loaded: true,
            prelude: Some("# Prelude\n\nUse PriceBadge.".into()),
            pages: vec![page("shop", "# Shop\n\n## Colours\n\nUse zzaccent."), page("start", "shadowed")],
            files: Some((root.clone(), ["notes", "missing", "notes/one.md"].map(str::to_owned).into())),
        };
        let guide = Guide::new(host.clone(), &[], None);
        let ids: Vec<_> = guide.index().rank("zzquokka", None, 9).iter().map(|hit| hit.section.id.clone()).collect();
        assert_eq!(BTreeSet::from_iter(ids), ["notes/deep/two", "notes/one/quokka"].map(str::to_owned).into());
        fs::remove_dir_all(root).unwrap();
        assert_eq!(guide.topics().last(), Some(&"shop"));
        assert_ne!(asked(&guide, "start"), "shadowed");
        assert_eq!(asked(&guide, "shop colours"), "## Colours\n\n\nUse zzaccent.");
        assert_eq!(asked(&guide, "grep zzaccent"), "shop › Colours: Use zzaccent.");
        assert_eq!(asked(&guide, "prelude"), "# Prelude\n\nUse PriceBadge.");
        let bare = |is_loaded| asked(&Guide::new(Host { is_loaded, ..Host::default() }, &[], None), "prelude");
        assert!(bare(false).starts_with("No host profile is loaded"));
        assert!(bare(true).starts_with("The loaded host has no guide to its prelude."));
        assert!(Arc::ptr_eq(&Guide::new(host, &[], Some(&guide)).index, &guide.index));
        assert!(!Arc::ptr_eq(&Guide::new(Host::default(), &[], Some(&guide)).index, &guide.index));
    }
}
