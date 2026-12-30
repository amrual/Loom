#[cfg(test)]
mod declarations;
#[cfg(test)]
mod tests;

use super::{browser::Browser, documentation::Output};
use crate::{LoomBridgeAnswer, find, keep};
use loom_compiler::{
    Trust,
    documentation::catalog,
    json,
    language::{
        Fields, Hints,
        completion::Data,
        cursor,
        entries::{Entry, Library, Parameter, Place},
        index::{Index, Search},
        symbols::Symbols,
        units::Units,
    },
    libraries::Libraries,
    service,
};
use loom_runtime::session::{
    Input::{self, Bool, Int, List, Null, Text},
    packet,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{Arc, LazyLock, Mutex, OnceLock},
};

type Ask<'a> = &'a dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>;

pub(super) fn bundled() -> &'static [Entry] {
    static BUNDLED: LazyLock<Vec<Entry>> = LazyLock::new(|| {
        let described = |value: &loom_compiler::Value| {
            let entry = Entry::bundled(value);
            let detail = if entry.detail.is_empty() {
                &entry.summary
            } else {
                &entry.detail
            };
            Entry {
                detail: detail.clone(),
                ..entry
            }
        };
        catalog::with(|entries| entries.iter().map(described).collect())
    });
    &BUNDLED
}

fn short_signatures() -> &'static HashMap<String, String> {
    static SHORT: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
        let short = |entry: &loom_compiler::Value| {
            Some((
                entry.string("name")?.to_owned(),
                entry.string("shortSignature")?.to_owned(),
            ))
        };
        catalog::with(|entries| entries.iter().filter_map(short).collect())
    });
    &SHORT
}

struct Host {
    name: String,
    docs: String,
    grants: Option<Vec<String>>,
}

pub(super) struct Editor {
    host: Host,
    pub(super) hints: Hints,
    pub(super) libraries: Vec<Arc<Library>>,
    pub(super) trust: Trust,
    known: Libraries,
    prelude: Option<String>,
    keys: Vec<Search>,
    index: OnceLock<Index>,
    browser: OnceLock<Browser>,
    document: Mutex<Option<Document>>,
}

struct Document {
    source: String,
    units: Units,
    symbols: Symbols,
    restarts: Option<Vec<(u64, u32)>>,
}

impl Document {
    fn new(source: &str, previous: Option<Self>) -> Self {
        let units = Units::new(source);
        let prior = previous.as_ref().and_then(|old| {
            Some((
                old.source.as_str(),
                old.symbols.tokens.as_slice(),
                old.restarts.as_deref()?,
            ))
        });
        let (tokens, restarts) = match loom_compiler::SyntaxScan::edited(source, prior) {
            Some((tokens, points)) => (tokens, Some(points)),
            None => (loom_compiler::language::units::partial(source), None),
        };
        Self {
            symbols: Symbols::from_tokens(tokens, &units),
            source: source.into(),
            units,
            restarts,
        }
    }
}

pub(crate) fn index(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    keep(|_| 0, || Editor::new(input))
}

impl Editor {
    fn new(input: &[u8]) -> Option<Self> {
        let config = json::read(input, 2_000_000, 48, true)?;
        let manifests = config.field("libraries");
        let texts = |name| {
            let words = config.field(name).as_list()?.iter();
            Some(
                words
                    .filter_map(|word| word.as_str().map(str::to_owned))
                    .collect::<Vec<_>>(),
            )
        };
        let text = |name| config.string(name).unwrap_or_default().to_owned();
        let declared = manifests.as_list()?.iter();
        Some(Self {
            host: Host {
                name: text("name"),
                docs: text("docs"),
                grants: texts("grants"),
            },
            hints: Hints::from(&config),
            libraries: declared
                .map(|library| Arc::new(Library::declared(library)))
                .collect(),
            trust: match config.integer("trust") {
                Some(2) => Trust::App,
                Some(1) => Trust::User,
                _ => Trust::Untrusted,
            },
            known: service::libraries(Some(manifests)).ok()?,
            prelude: config.string("prelude").map(str::to_owned),
            keys: texts("keys")?.iter().map(|key| Search::new(key)).collect(),
            index: OnceLock::new(),
            browser: OnceLock::new(),
            document: Mutex::new(None),
        })
    }

    fn index(&self) -> &Index {
        let build = || {
            let grants = self
                .host
                .grants
                .as_ref()
                .filter(|_| self.trust == Trust::User);
            let allowed = |mut library: Arc<Library>| {
                if let Some(grants) = grants {
                    Arc::make_mut(&mut library).functions.retain(|function| {
                        let word = function.permission.as_ref();
                        word.is_none_or(|word| word.is_empty() || grants.contains(word))
                    });
                }
                library
            };
            Index::new(
                &self.host.name,
                self.prelude.as_deref().unwrap_or_default(),
                &self.host.docs,
                self.libraries.iter().cloned().map(allowed),
                bundled().to_vec(),
            )
        };
        self.index.get_or_init(build)
    }

    fn browser(&self) -> &Browser {
        self.browser
            .get_or_init(|| Browser::new(self, self.index()))
    }

    fn answer(&self, question: &Question<'_>, ask: Ask<'_>) -> Vec<u8> {
        let mut out = Output::default();
        let marks = question.marks.iter().map(|mark| match mark {
            List([Int(line), Int(column)]) => (small(*line), small(*column)),
            _ => (0, 0),
        });
        let ranges = loom_compiler::diagnostic_ranges(question.source, marks);
        out.list(ranges, |out, range| out.range(&range));
        if let Some(indent) = question.indent {
            out.text(&loom_compiler::formatter::format(question.source, indent, 0).0);
        }
        if question.cursor().is_none() && question.search.is_none() {
            return out.0;
        }
        let held = || {
            self.document
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let previous = held().take();
        let document = match previous {
            Some(same) if same.source == question.source => same,
            previous => Document::new(question.source, previous),
        };
        self.look(question, &document, ask, &mut out);
        *held() = Some(document);
        out.0
    }

    fn look(&self, question: &Question<'_>, document: &Document, ask: Ask<'_>, out: &mut Output) {
        let prelude = self
            .prelude
            .as_deref()
            .and_then(|source| service::prelude(source).ok());
        let modules = RefCell::new(HashMap::new());
        let resolve = |path: &str, importer: Option<&str>| {
            if let Some(known) = modules.borrow().get(path) {
                return Clone::clone(known);
            }
            let module = service::module(ask, path, importer).map(|found| found.0);
            modules.borrow_mut().insert(path.to_owned(), module.clone());
            module
        };
        let data = Data {
            source: &document.source,
            units: &document.units,
            symbols: &document.symbols,
            index: self.index(),
            hints: &self.hints,
            localized_keys: &|| &self.keys,
            trust: self.trust,
            prelude: prelude.as_deref(),
            libraries: &self.known,
            modules: &BTreeMap::new(),
            resolver: &resolve,
            has_modules: question.has_modules,
            source_id: question.id,
            cursor: question
                .cursor()
                .unwrap_or_default()
                .min(document.units.len()),
        };
        if question.place.is_some() {
            self.place(&data, out);
        }
        if question.call.is_some() {
            out.optional(self.signature(&data).as_deref());
            let help = data.help(data.cursor);
            out.0.push(help.is_some().into());
            if let Some(help) = help {
                out.count(help.active as usize);
                self.entry(&data, &help.entry, out);
            }
        }
        if question.pointer.is_some() {
            let article = data.documentation();
            out.0.push(article.is_some().into());
            if let Some((range, found)) = article {
                out.range(&range);
                self.entry(&data, &found, out);
            }
        }
        if let Some((query, filter)) = question.search {
            let all = filter == "all";
            let own = document.symbols.document_entries().filter(|_| all);
            let modules = if all {
                data.imported_entries()
            } else {
                Vec::new()
            };
            let sections = self.browser().sections(
                self.trust,
                query,
                filter,
                &document.symbols.libraries,
                own.collect(),
                modules,
            );
            out.list(sections, |out, section| {
                out.text(&section.title);
                out.optional(section.library.as_deref());
                out.0.push(section.is_imported.into());
                out.list(section.entries, |out, entry| out.entry(&entry, &self.hints));
            });
        }
    }

    fn signature(&self, data: &Data<'_>) -> Option<String> {
        let name = cursor::signature_call(data.units, data.cursor)?.callee;
        let own = data.symbols.components.iter();
        let own = own.map(|component| (&component.name, &component.parameters));
        let hosted = data.index.components.iter();
        let hosted =
            hosted.map(|component| (&component.item.label, &component.item.doc.parameters));
        let mut components = own.chain(hosted);
        if let Some((_, parameters)) = components.find(|(own, _)| loom_strings::equal(own, &name)) {
            let labels: Vec<_> = parameters
                .iter()
                .map(|parameter| format!("{}:", parameter.name))
                .collect();
            return Some(format!("{name}({})", labels.join(" ")));
        }
        let short = short_signatures().get(&name).cloned();
        short.or_else(|| Some(data.help(data.cursor)?.entry.signature.clone()))
    }

    fn entry(&self, data: &Data<'_>, entry: &Entry, out: &mut Output) {
        let is_loose = entry.category == "This Document" && entry.declaration.is_none();
        let own = is_loose.then(|| {
            let mut own = data.symbols.document_entries();
            own.find(|own| own.name == entry.name && own.kind == entry.kind)
        });
        out.entry(own.flatten().as_ref().unwrap_or(entry), &self.hints);
    }

    fn place(&self, data: &Data<'_>, out: &mut Output) {
        let (range, items) = data.complete();
        let edits = data.edits(&range);
        out.range(&range);
        out.list(&items, |out, item| {
            for text in [&item.label, &item.insert, &item.detail] {
                out.text(text);
            }
            out.text(item.kind);
            out.0.push(item.retriggers.into());
            let (place, insert) = edits.of(item);
            let is_plain = place == range && insert == item.insert;
            out.0.push((!is_plain).into());
            if !is_plain {
                out.range(&place);
                out.text(&insert);
            }
            self.entry(data, &item.doc, out);
        });
        let is_text = matches!(
            cursor::context(data.units, data.cursor),
            cursor::Context::Text(_)
        );
        out.0.push(is_text.into());
    }
}

fn small(number: i64) -> u32 {
    number.clamp(0, u32::MAX.into()) as u32
}

struct Question<'a> {
    source: &'a str,
    id: Option<&'a str>,
    has_modules: bool,
    place: Option<usize>,
    call: Option<usize>,
    pointer: Option<usize>,
    search: Option<(&'a str, &'a str)>,
    marks: &'a [Input<'a>],
    indent: Option<&'a str>,
}

impl Question<'_> {
    fn cursor(&self) -> Option<usize> {
        self.place.or(self.call).or(self.pointer)
    }
}

pub(super) fn query(request: &[u8], ask: Ask<'_>) -> Option<Vec<u8>> {
    packet::host_text(request, |input| {
        let List(
            [
                Int(editor),
                Text(source),
                id,
                Bool(has_modules),
                place,
                call,
                pointer,
                search,
                List(marks),
                indent,
            ],
        ) = input
        else {
            return None;
        };
        let at = |place: &Input<'_>| match place {
            Null => Some(None),
            Int(place) => usize::try_from(*place).ok().map(Some),
            _ => None,
        };
        let question = Question {
            source,
            id: match id {
                Text(id) => Some(*id),
                _ => None,
            },
            has_modules: *has_modules,
            place: at(place)?,
            call: at(call)?,
            pointer: at(pointer)?,
            search: match search {
                Null => None,
                List([Text(query), Text(filter)]) => Some((*query, *filter)),
                _ => return None,
            },
            marks,
            indent: match indent {
                Null => None,
                Text(indent) => Some(*indent),
                _ => return None,
            },
        };
        Some(find::<Editor>(u64::try_from(*editor).ok()?)?.answer(&question, ask))
    })?
}

impl Output {
    fn range(&mut self, range: &Range<usize>) {
        self.count(range.start);
        self.count(range.len());
    }

    fn optional(&mut self, value: Option<&str>) {
        self.0.push(value.is_some().into());
        if let Some(value) = value {
            self.text(value);
        }
    }

    fn parameter(&mut self, parameter: &Parameter) {
        self.text(&parameter.name);
        self.optional(parameter.ty.as_deref());
        self.optional(parameter.default.as_deref());
        self.0.push(parameter.is_optional.into());
        self.optional(parameter.summary.as_deref());
    }

    fn entry(&mut self, entry: &Entry, hints: &Hints) {
        let returns = entry.returns.as_deref();
        let known = || match entry.place {
            Some(Place::Library(_, Some(_))) => hints.shape(returns?),
            _ => None,
        };
        for text in [
            &entry.name,
            entry.title(),
            entry.kind,
            &entry.signature,
            &entry.category,
        ] {
            self.text(text);
        }
        self.list(&entry.parameters, Self::parameter);
        self.optional(returns);
        self.optional(entry.shape.as_deref().or_else(known));
        self.0.push(entry.access.map_or(255, |access| match access {
            Trust::Untrusted => 0,
            Trust::User => 1,
            Trust::App => 2,
        }));
        self.optional(entry.permission.as_deref());
        self.text(&entry.summary);
        self.text(&entry.detail);
        self.optional(entry.example.as_deref());
        self.optional(entry.insert.as_deref());
        if let Some(range) = &entry.declaration {
            self.0.push(1);
            return self.range(range);
        }
        match &entry.place {
            None => self.0.push(0),
            Some(Place::Library(name, function)) => {
                self.0.push(2);
                self.text(name);
                self.optional(function.as_deref());
            }
            Some(Place::Module(path)) => {
                self.0.push(3);
                self.text(path);
            }
            Some(Place::Prelude(range, text)) => {
                self.0.push(4);
                self.range(range);
                self.text(text);
            }
            Some(Place::Page(topic, section)) => {
                self.0.push(5);
                self.text(topic);
                self.text(section);
            }
        }
    }
}
