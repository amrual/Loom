use super::editor::{Editor, bundled};
use loom_compiler::{
    Trust,
    language::{
        entries::Entry,
        index::{Index, cancel},
    },
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

struct Row {
    entry: Arc<Entry>,
    fields: [String; 5],
}

fn folded(text: &str) -> String {
    loom_strings::canonical(text).to_lowercase()
}

impl Row {
    fn new(entry: Arc<Entry>) -> Self {
        let permission = entry.permission.as_deref().unwrap_or_default();
        let fields = [
            &entry.name,
            entry.title(),
            &entry.category,
            &entry.summary,
            permission,
        ]
        .map(folded);
        Self { entry, fields }
    }

    fn matches(&self, search: &str, trust: Trust) -> bool {
        self.entry.access.is_none_or(|access| access <= trust)
            && (search.is_empty() || self.fields.iter().any(|field| field.contains(search)))
    }
}

struct Group {
    filter: &'static str,
    title: Cow<'static, str>,
    library: Option<String>,
    rank: usize,
    rows: Vec<Row>,
}

impl Group {
    fn new(
        filter: &'static str,
        title: &'static str,
        entries: impl IntoIterator<Item = Arc<Entry>>,
    ) -> Self {
        Self {
            filter,
            title: title.into(),
            library: None,
            rank: 0,
            rows: entries.into_iter().map(Row::new).collect(),
        }
    }
}

pub(super) struct Section {
    pub(super) title: String,
    pub(super) library: Option<String>,
    pub(super) is_imported: bool,
    pub(super) entries: Vec<Arc<Entry>>,
}

pub(super) struct Browser {
    groups: Vec<Group>,
}

impl Browser {
    pub(super) fn new(editor: &Editor, index: &Index) -> Self {
        let of = |kind| {
            bundled()
                .iter()
                .filter(move |entry| entry.kind == kind)
                .cloned()
                .map(Arc::new)
        };
        let points = editor.hints.points.iter().cloned().map(Arc::new);
        let components = index
            .components
            .iter()
            .map(|component| component.item.doc.clone());
        let mut groups = vec![
            Group::new("all", "Language", of("keyword").chain(of("type"))),
            Group::new("libraries", "Plugin Extension Points", points),
        ];
        for library in &editor.libraries {
            let mut sections = BTreeMap::new();
            for function in &library.functions {
                let entry = function.entry(library);
                let key = (entry.category == library.name, entry.category.clone());
                let group = sections.entry(key).or_insert_with(|| Group {
                    title: entry.category.clone().into(),
                    library: Some(library.name.clone()),
                    rank: editor.hints.rank(&library.name),
                    ..Group::new("libraries", "", [])
                });
                group.rows.push(Row::new(entry.into()));
            }
            groups.extend(sections.into_values());
        }
        groups.extend([
            Group::new("prelude", "Prelude Components", components),
            Group::new("stdlib", "Standard Library", of("stdlib")),
            Group::new("timers", "Timers", of("timer").chain([cancel().into()])),
            Group::new("views", "Views", of("view")),
            Group::new("modifiers", "Modifiers", of("modifier")),
        ]);
        Self { groups }
    }

    pub(super) fn sections(
        &self,
        trust: Trust,
        query: &str,
        filter: &str,
        imports: &BTreeSet<String>,
        document: Vec<Entry>,
        modules: Vec<Entry>,
    ) -> Vec<Section> {
        let query = folded(query.trim());
        let imports: HashSet<_> = imports
            .iter()
            .map(|name| loom_strings::canonical(name))
            .collect();
        let is_imported = |group: &Group| {
            let library = group.library.as_deref();
            library.is_some_and(|name| imports.contains(&loom_strings::canonical(name)))
        };
        let section = |group: &Group| {
            let limit = if group.filter == "libraries" {
                trust
            } else {
                Trust::App
            };
            let rows = group.rows.iter().filter(|row| row.matches(&query, limit));
            let entries: Vec<_> = rows.map(|row| row.entry.clone()).collect();
            (!entries.is_empty()).then(|| Section {
                title: group.title.to_string(),
                library: group.library.clone(),
                is_imported: is_imported(group),
                entries,
            })
        };
        let own = Group::new("all", "This Document", document.into_iter().map(Arc::new));
        let imported = Group::new("all", "Imported Modules", modules.into_iter().map(Arc::new));
        let mut libraries: Vec<_> = self
            .groups
            .iter()
            .filter(|group| group.library.is_some())
            .collect();
        libraries.sort_by_key(|group| (!is_imported(group), group.rank, group.library.as_deref()));
        let mut libraries = libraries.into_iter();
        let ordered = self.groups.iter().filter_map(|group| {
            if group.library.is_some() {
                libraries.next()
            } else {
                Some(group)
            }
        });
        let groups = [&own, &imported].into_iter().chain(ordered);
        groups
            .filter(|group| filter == "all" || filter == group.filter)
            .filter_map(section)
            .collect()
    }
}
