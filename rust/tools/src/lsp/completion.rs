use super::{
    entries::{Entry, Kind, Parameter, Place},
    index::{
        Index, Indexed, IndexedLibrary, Item, LIMIT, Pool, Search, cancel, pool, rank, ranked,
    },
    physics,
    Hints,
    symbols::{Scope, Symbols, is_comparison, named, named_entry},
    units::{Tokens, Units, end, is_name, length, produced, start, trim},
};
use crate::{
    Builtin, EachOp, Options, Prelude, Token, TokenKind, Trust, TypeCompletion,
    codegen::{BLEND_MODES, CURSORS, FONT_DESIGNS, TEXT_ALIGNMENTS, TRUNCATIONS, WEIGHTS},
    libraries::Libraries,
};
use loom_strings::{canonical, equal};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::Arc,
};

const COLOR_CALLS: &[&str] = &[
    "color",
    "fill",
    "background",
    "foreground",
    "tint",
    "pressColor",
    "hoverColor",
    "ripple",
    "hoverTint",
    "pressTint",
    "border",
    "borderColor",
    "offTint",
    "disabledTint",
    "caretColor",
];
const LOCALIZATION_CALLS: &[&str] = &["l10n", "tr", "l10nPlural"];
const IMAGE_CALLS: &[&str] = &[
    "Image",
    "RowIcon",
    "ImageButton",
    "BarBack",
    "BarImageButton",
    "GlassButton",
    "hoverImage",
    "pressImage",
    "cancelIcon",
    "checkmark",
];
const ALIGNMENTS: &[&str] = &["leading", "center", "trailing", "top", "bottom", "stretch"];
const ENTRANCES: &[&str] = &[
    "fade",
    "pop",
    "slide",
    "bounce",
    "slideLeading",
    "grow",
    "springGrow",
    "softGrow",
];
const EXITS: &[&str] = &["fade", "shrink", "springShrink", "softShrink"];
const EDGE_SLIDES: &[&str] = &[
    "slideRight",
    "slideLeft",
    "slideBottom",
    "slideTop",
    "slideRightFade",
    "slideLeftFade",
    "slideBottomFade",
    "slideTopFade",
];
const TRANSITION_PAIRS: &[&str] = &[
    "grow|shrink",
    "springGrow|springShrink",
    "softGrow|softShrink",
];
const ANCHORS: &[&str] = &[
    "center",
    "leading",
    "trailing",
    "top",
    "bottom",
    "topLeading",
    "topTrailing",
    "bottomLeading",
    "bottomTrailing",
];
const NODES_3D: &[&str] = &[
    "Mesh",
    "Light",
    "Voxels",
    "Terrain",
    "Model",
    "GlyphGrass",
    "NavGrid",
    "Particles3D",
    "Emitter3D",
    "Sprites3D",
    "Panel3D",
];

const SPRINGS: &[&str] = &["spring", "bouncy", "smooth", "snappy", "interactive"];
const TIMINGS: &[&str] = &["easeIn", "easeOut", "easeInOut", "linear"];
const CONTENT_TRANSITIONS: &[&str] = &[
    "push",
    "pushUp",
    "pushNumeric",
    "fade",
    "textMorph",
    "stream",
    "pushFromLeft",
    "pushFromRight",
    "moveInFromTop",
    "flip",
];

use crate::language::cursor::{
    Call, Context, context, enclosing_call, receiver_call, signature_call, string_start,
};

pub struct Help {
    pub entry: Arc<Entry>,
    pub active: i64,
}

pub type Resolve<'a> =
    &'a dyn Fn(&str, Option<&str>) -> Result<crate::ModuleSource, String>;

pub struct Data<'a> {
    pub source: &'a str,
    pub units: &'a Units,
    pub symbols: &'a Symbols,
    pub index: &'a Index,
    pub hints: &'a Hints,
    pub localized_keys: &'a dyn Fn() -> &'a [Search],
    pub trust: Trust,
    pub prelude: Option<&'a Prelude>,
    pub libraries: &'a Libraries,
    pub modules: &'a BTreeMap<String, String>,
    pub resolver: Resolve<'a>,
    pub has_modules: bool,
    pub source_id: Option<&'a str>,
    pub cursor: usize,
}

fn plain(name: &str, category: &str, detail: &str, signature: String, summary: String) -> Item {
    let entry = Entry::new(name, "value", category, signature, summary);
    Item::new(entry, "value", name).detailed(detail)
}

fn values<T: AsRef<str>>(values: &[T], detail: &str, partial: &str) -> Vec<Item> {
    let title = loom_strings::capitalized(detail);
    let items = values.iter().map(|v| {
        let name = v.as_ref();
        let summary = format!("{title} option {name}.");
        plain(name, &title, detail, format!(".{name}"), summary)
    });
    rank(&pool(items), partial)
}

fn modifier_values(name: &str, label: Option<&str>) -> Option<(Vec<&'static str>, &'static str)> {
    Some(match (name, label) {
        ("weight" | "fontWeight", _) | ("font" | "symbol", Some("weight")) => {
            let (lighter, regular) = WEIGHTS.split_at(3);
            ([regular, lighter].concat(), "font weight")
        }
        ("fontDesign", _) | ("font", Some("design")) => (FONT_DESIGNS.to_vec(), "font design"),
        ("animation" | "colorAnimation", None | Some("curve" | "value")) => {
            ([SPRINGS, TIMINGS].concat(), "animation curve")
        }
        ("keyframes", Some("curve")) => (TIMINGS.to_vec(), "animation curve"),
        ("font", Some(_)) | ("animation" | "colorAnimation", _) => (vec![], ""),
        ("contentTransition", _) => (CONTENT_TRANSITIONS.to_vec(), "content transition"),
        ("cursor", _) => (CURSORS.to_vec(), "cursor"),
        ("markdown", _) => (vec!["rich", "links", "medium"], "markdown mode"),
        ("truncation" | "lineBreak", _) => (TRUNCATIONS.to_vec(), "truncation"),
        ("blend", None) => (BLEND_MODES.to_vec(), "blend mode"),
        ("mask", None | Some("shape")) => (
            vec!["circle", "capsule", "shimmer", "thinking", "pending"],
            "mask",
        ),
        ("hitShape", None) => (vec!["circle", "rect"], "hit shape"),
        ("renderingMode", None) => (vec!["original", "template"], "rendering mode"),
        ("elastic", None) => (
            vec!["both", "top", "bottom", "leading", "trailing", "none"],
            "elastic edge",
        ),
        ("contentType", None) => (vec!["username", "password", "oneTimeCode"], "content type"),
        _ => return None,
    })
}

fn entry_item(entry: Entry, kind: &'static str) -> Item {
    let insert = entry.insert.clone().unwrap_or_else(|| entry.name.clone());
    Item::new(entry, kind, insert)
}

fn is_builtin(name: &str) -> bool {
    Builtin::named(name).is_some() || EachOp::named(name).is_some()
}

pub fn relative_module_path(path: &str) -> bool {
    path.ends_with(".loom") && (path.starts_with("./") || path.starts_with("../"))
}

fn unique_items(pool: &mut Pool, partial: &str, locals: usize) -> Vec<Item> {
    let mut positions = std::collections::HashMap::with_capacity(pool.len());
    for i in 0..pool.len() {
        let candidate = &mut pool[i];
        let name = canonical(&candidate.item.label).into_owned();
        if name != candidate.item.label {
            *candidate = Arc::new(Indexed {
                item: candidate.item.clone(),
                search: Search::new(&name),
            });
        }
        let next = positions.len();
        let position = *positions.entry(name).or_insert(next);
        if i != position && (position == next || i < locals) {
            pool.swap(i, position);
        }
    }
    pool.truncate(positions.len());
    rank(pool, &canonical(partial))
}

fn rank_items(items: impl IntoIterator<Item = Item>, partial: &str) -> Vec<Item> {
    let items: Pool = items
        .into_iter()
        .map(|item| {
            let search = Search::new(&canonical(&item.label));
            Arc::new(Indexed { item, search })
        })
        .collect();
    rank(&items, &canonical(partial))
}

fn theme(name: &str, font: bool) -> Item {
    let (category, detail, description, call) = if font {
        ("Font Styles", "font style", "Theme font style", "font")
    } else {
        ("Theme Colours", "theme color", "Theme colour token", "color")
    };
    let doc = Entry {
        insert: Some(name.into()),
        qualified: Some(format!(".{name}")),
        example: Some(format!(".{call}(.{name})")),
        ..Entry::new(name, "token", category, format!(".{name}"), format!("{description} .{name}."))
    };
    Item::new(doc, "token", name).detailed(detail)
}

impl Data<'_> {
    pub fn complete(&self) -> (Range<usize>, Vec<Item>) {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let context = context(units, self.cursor);
        let is_text = matches!(context, Context::Text(_));
        let mut from = units.name_start(self.cursor);
        while is_text && from > 0 && units.is(from - 1, '.') {
            from = units.name_start(from - 1)
        }
        let partial = units.text(from..self.cursor);
        let range = from..self.cursor;
        let items = match context {
            Context::Comment => vec![],
            Context::Text(_) => self.text_completions(&partial),
            Context::Code if self.is_test() => self.test_completions(from, &partial),
            Context::Code => {
                let is_after = |c| from > 0 && units.is(from - 1, c);
                let line = units.line_before(from);
                if is_after('$') {
                    let items = symbols.states.iter().map(Symbols::state_entry);
                    rank_items(items.map(|e| entry_item(e, "state")), &partial)
                } else if trim(&line) == "import" {
                    self.import_completions(&partial)
                } else if units.word_before(from - usize::from(is_after(' '))) == "slot" {
                    rank(&pool(self.slots()), &partial)
                } else {
                    let scope = symbols.scope(from, units);
                    let has_dot = is_after('.');
                    let after_await = symbols.is_after_await(from, has_dot, units);
                    if has_dot {
                        self.dot_completions(&range, &partial, scope, after_await)
                    } else if after_await {
                        self.await_completions(&partial, scope)
                    } else if scope == Scope::TypeAnnotation {
                        let types = symbols.types.keys().filter_map(|n| symbols.type_entry(n));
                        let enums = symbols.enums.keys().filter_map(|n| symbols.enum_entry(n));
                        let modules = self.module_items().into_iter().filter(|i| i.kind == "type");
                        let aliases = symbols.aliases.iter().map(|(alias, path)| {
                            let signature = format!("import {alias} from \"{path}\"");
                            let summary = format!("Imported module {alias}.");
                            let entry = Entry::new(alias, "library", "Module", signature, summary);
                            Item {
                                retriggers: true,
                                ..Item::new(entry, "library", format!("{alias}."))
                            }
                        });
                        let mut found = index.types.clone();
                        found.extend(pool(
                            types
                                .chain(enums)
                                .map(|e| entry_item(e, "type"))
                                .chain(modules)
                                .chain(aliases),
                        ));
                        found.extend(index.prelude_types.iter().cloned());
                        unique_items(&mut found, &partial, 0)
                    } else if scope == Scope::Source {
                        let found = self.imported(|kind| kind == Kind::Source);
                        rank(&found.map(|l| l.bare.clone()).collect::<Vec<_>>(), &partial)
                    } else {
                        self.label_completions(from, &partial)
                            .unwrap_or_else(|| self.bare_completions(from, &partial, scope))
                    }
                }
            }
        };
        (range, items)
    }

    fn imported(&self, kinds: impl Fn(Kind) -> bool) -> impl Iterator<Item = &IndexedLibrary> {
        let names = self.symbols.libraries.iter();
        names
            .filter_map(|name| self.index.libraries.get(name))
            .filter(move |l| l.offers(self.trust, &kinds))
    }

    fn import_completions(&self, partial: &str) -> Vec<Item> {
        let rank = |name: &String| {
            let at = self.hints.libraries.iter().position(|l| l == name);
            at.unwrap_or(100)
        };
        let mut found: Vec<_> = self
            .index
            .libraries
            .values()
            .filter(|l| l.offers(self.trust, |_| true))
            .collect();
        found.sort_by_key(|l| (self.symbols.libraries.contains(&l.name), rank(&l.name)));
        let found = ranked(&found, partial, LIMIT, |l| &l.import.search);
        found.into_iter().map(|l| l.import.item.clone()).collect()
    }

    fn label_completions(&self, from: usize, partial: &str) -> Option<Vec<Item>> {
        let call = enclosing_call(self.units, from, false).filter(|c| c.label.is_none())?;
        let labels = physics::labels(&call.callee);
        if labels.is_empty() || !matches!(self.units.previous(from), Some('(' | ',')) {
            return None;
        }
        let items = labels.iter().filter_map(|label| {
            let entry = physics::label(&call.callee, label)?;
            Some(Item::new(entry, "field", format!("{label}: ")))
        });
        Some(rank(&pool(items), partial))
    }

    fn text_completions(&self, partial: &str) -> Vec<Item> {
        let start = string_start(self.units, self.cursor);
        let line = self.units.line_before(start);
        let head = line.trim_end();
        if let Some(head) = head.strip_suffix("==").or_else(|| head.strip_suffix("!=")) {
            let head = head.trim_end();
            let owner = ["context.point", "input.point"]
                .iter()
                .find_map(|word| head.strip_suffix(word));
            if owner.is_some_and(|s| !s.ends_with(is_name)) {
                let points = self.hints.points.iter().filter(|e| e.access.is_none_or(|a| a <= self.trust));
                return rank(&pool(points.map(|e| Item::new(e.clone(), "string", &e.name))), partial);
            }
        }
        let Some(call) = enclosing_call(self.units, start, false) else {
            return vec![];
        };
        let callee = call.callee.as_str();
        let library = self.index.libraries.values().rev();
        let mut library = library.filter(|l| {
            callee
                .strip_prefix(l.name.as_str())
                .is_some_and(|s| s.starts_with('.'))
        });
        if let Some(library) = library.next()
            && let Some(found) = library
                .functions
                .iter()
                .find(|f| f.function.name == callee && f.function.access <= self.trust)
            && let Some(parameter) = found
                .function
                .parameter(call.label.as_deref(), call.argument)
        {
            let options = parameter.ty.as_deref().unwrap_or_default().split(" | ");
            let options: Vec<_> = options
                .filter_map(|s| s.strip_prefix('"')?.strip_suffix('"'))
                .collect();
            if !options.is_empty() {
                return values(&options, &parameter.name, partial);
            }
        }
        if matches!(
            callee,
            "transition" | "accessibility" | "accessibilityRole" | "formatDate"
        ) && is_comparison(start, self.units)
        {
            return vec![];
        }
        let known = || {
            let label = call.label.as_deref();
            let (names, detail) = match callee {
                _ if !call.is_modifier || is_comparison(start, self.units) => return vec![],
                "textAlign" => (TEXT_ALIGNMENTS.to_vec(), "alignment"),
                _ => modifier_values(callee, label).unwrap_or_default(),
            };
            values(&names, detail, partial)
        };
        match callee {
            _ if call.argument == 0 && LOCALIZATION_CALLS.contains(&callee) => {
                let found = ranked((self.localized_keys)(), partial, LIMIT, |s| s);
                let items = found.into_iter().map(|search| {
                    let name = &search.name;
                    let call = format!("l10n(\"{name}\")");
                    let entry = Entry {
                        example: Some(call.clone()),
                        ..Entry::new(
                            name,
                            "string",
                            "Localization",
                            call,
                            "Localized string key.",
                        )
                    };
                    Item::new(entry, "string", name.clone()).detailed("l10n key")
                });
                items.collect()
            }
            "formatDate" if call.argument + usize::from(call.is_modifier) != 1 => vec![],
            "formatDate" => values(
                &[
                    "short",
                    "medium",
                    "long",
                    "full",
                    "time",
                    "dateTime",
                    "shortDateTime",
                    "longDateTime",
                    "mediumDateTime",
                    "dateTimeSeconds",
                    "d MMM yyyy",
                    "MMMM d",
                ],
                "date style or template",
                partial,
            ),
            "cursor" | "contentTransition" => known(),
            "accessibility" if call.label.as_deref() != Some("role") => vec![],
            "accessibility" | "accessibilityRole" => values(
                &[
                    "button",
                    "buttonWithChildren",
                    "checkBox",
                    "radioButton",
                    "radioGroup",
                    "switch",
                    "staticText",
                    "staticTextValue",
                    "link",
                    "image",
                    "slider",
                    "levelIndicator",
                    "progressIndicator",
                    "group",
                    "groupWithChildren",
                    "menu",
                    "menuItem",
                    "row",
                    "tabGroup",
                    "sensitive",
                    "none",
                ],
                "accessibility role",
                partial,
            ),
            "transition" => {
                let from = self.cursor - length(partial);
                if from == start + 1 {
                    let mut names = [ENTRANCES, EDGE_SLIDES].concat();
                    if self.units.is(self.units.name_end(self.cursor), '"') {
                        names.extend(TRANSITION_PAIRS)
                    }
                    values(&names, "transition", partial)
                } else if self.units.is(from - 1, '|') {
                    values(&[EXITS, EDGE_SLIDES].concat(), "transition", partial)
                } else {
                    vec![]
                }
            }
            _ if IMAGE_CALLS.contains(&callee) => {
                ranked(&self.hints.images, partial, LIMIT, |s| s).into_iter().map(|s| {
                    let name = &s.name;
                    let entry = Entry {
                        example: Some(format!("Image(\"{name}\")")),
                        insert: Some(name.clone()),
                        ..Entry::new(name, "string", "Images", format!("\"{name}\""), "Registered theme or app image.")
                    };
                    Item::new(entry, "string", name).detailed("image")
                }).collect()
            }
            _ => match self.hints.choices.get(callee) {
                Some((choices, detail)) => values(choices, detail, partial),
                None => known(),
            },
        }
    }

    fn dot_completions(
        &self,
        range: &Range<usize>,
        partial: &str,
        scope: Scope,
        after_await: bool,
    ) -> Vec<Item> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let dot = range.start - 1;
        let is_optional = dot >= 2
            && units.is(dot - 1, '?')
            && (units.is_name(dot - 2) || units.is(dot - 2, ')') || units.is(dot - 2, ']'));
        let receiver = if is_optional { dot - 1 } else { dot };
        let chain = units.chain_before(receiver);
        let single = chain.first().filter(|_| chain.len() == 1);
        if let Some(root) = chain.first()
            && let Some(library) = index.libraries.get(root)
        {
            let imported = symbols.libraries.contains(root);
            let value = single.is_some() && symbols.has_value(root, dot);
            let target = if value && imported && !is_optional {
                symbols.library_target(
                    receiver - length(root),
                    units,
                    after_await && scope == Scope::Action,
                )
            } else {
                None
            };
            let is_shadowed = value && target.is_none()
                || single.is_some()
                    && (named(&symbols.enums, root).is_some()
                        || named(&symbols.aliases, root).is_some());
            if !is_shadowed {
                if !imported {
                    return vec![];
                }
                let scope = target.unwrap_or(scope);
                return self.library_completions(library, &chain, partial, scope, after_await);
            }
        }
        if let Some(root) = single {
            if let Some(items) = self.module_members(root) {
                if after_await && scope != Scope::Action {
                    return vec![];
                }
                let items = items.into_iter().filter(|item| match (after_await, scope) {
                    (true, _) => item.kind == "async",
                    (_, Scope::TypeAnnotation) => item.kind == "type",
                    (_, Scope::Source) => false,
                    (_, Scope::Action) => !matches!(item.kind, "component" | "async"),
                    _ => !matches!(item.kind, "action" | "async"),
                });
                return rank_items(items, partial);
            }
            if let Some((enum_name, cases)) = named_entry(&symbols.enums, root)
                && !symbols.has_value(root, dot)
            {
                let declaration = symbols.enum_ranges.get(enum_name).cloned();
                let items = cases
                    .iter()
                    .filter(|case| *case != "allCases")
                    .map(|case| enum_case(enum_name, case, declaration.clone()))
                    .chain(std::iter::once(enum_all_cases(enum_name, declaration.clone())));
                return rank_items(items, partial);
            }
            if let Some(ty) = symbols.variable_type(root, dot)
                && let Some(fields) = symbols.record_fields(ty)
            {
                let declaration = named(&symbols.type_ranges, ty).cloned();
                let items = fields.iter().map(|(name, field)| {
                    let summary = format!("Field {name} of {ty}.");
                    Item::new(
                        record_field(ty, name, field, summary, declaration.clone()),
                        "field",
                        name.clone(),
                    )
                    .detailed(field)
                });
                return rank_items(items, partial);
            }
        }
        let previous = units.previous(receiver);
        if matches!(previous, Some('(' | ':' | ',' | '=' | '?' | '[' | '{')) {
            return self.leading_dot(range, partial);
        }
        if let Some(items) = self.typed_members(range) {
            return rank_items(items, partial);
        }
        let modifiers = if scope == Scope::Scene3D {
            &index.modifiers_3d
        } else {
            &index.modifiers
        };
        if let Some(root) = single {
            if !symbols.has_value(root, dot) && root.starts_with(char::is_uppercase) {
                return rank(modifiers, partial);
            }
            return self.value_completions(partial, scope);
        }
        if self.reads_value(receiver, &chain) {
            return self.value_completions(partial, scope);
        }
        if !matches!(previous, Some('}' | ')')) {
            return rank(&index.modifiers, partial);
        }
        match receiver_call(units, receiver - 1).as_deref() {
            Some("for" | "ForEach") => {
                let mut found = index.modifiers.clone();
                found.retain(|i| matches!(i.item.label.as_str(), "onMove" | "rowHeight"));
                rank(&found, partial)
            }
            Some("Span") => rank(&index.span_modifiers, partial),
            Some(name) if NODES_3D.contains(&name) || scope == Scope::Scene3D => {
                rank(&index.modifiers_3d, partial)
            }
            Some(name)
                if name.starts_with(char::is_lowercase)
                    && !index.modifier_docs.contains_key(name)
                    && is_builtin(name) =>
            {
                self.value_completions(partial, scope)
            }
            _ => rank(modifiers, partial),
        }
    }

    fn library_completions(
        &self,
        library: &IndexedLibrary,
        chain: &[String],
        partial: &str,
        scope: Scope,
        after_await: bool,
    ) -> Vec<Item> {
        if after_await && scope != Scope::Action {
            return vec![];
        }
        let allows = |kind: Kind| match (after_await, scope) {
            (true, _) => kind == Kind::Async,
            (_, Scope::Source) => kind == Kind::Source,
            (_, Scope::Action) => kind != Kind::Source,
            (_, Scope::TopLevel) => matches!(kind, Kind::Pure | Kind::Source),
            _ => kind == Kind::Pure,
        };
        let is_offered = |f: &super::index::IndexedFunction| {
            allows(f.function.kind) && f.function.access <= self.trust
        };
        if chain.len() > 1 {
            let Some(group) = library.groups.get(&chain[1..].join(".")) else {
                return vec![];
            };
            let functions = group.functions.iter().filter(|f| is_offered(f));
            let functions: Vec<_> = functions.collect();
            let found = ranked(&functions, partial, LIMIT, |f| &f.leaf);
            return found.into_iter().map(|f| f.item(&f.leaf.name)).collect();
        }
        enum Candidate<'a> {
            Group(&'a super::index::Group),
            Function(&'a super::index::IndexedFunction, &'a Search),
        }
        let mut found: Vec<_> = library
            .groups
            .values()
            .filter(|g| g.functions.iter().any(|f| is_offered(f)))
            .map(Candidate::Group)
            .collect();
        for function in library.functions.iter().filter(|f| is_offered(f)) {
            if function.group.is_none() || !partial.is_empty() {
                let search = if library.groups.is_empty() {
                    &function.leaf
                } else {
                    &function.short
                };
                found.push(Candidate::Function(function, search))
            }
        }
        let found = ranked(&found, partial, LIMIT, |c| match c {
            Candidate::Group(group) => &group.item.search,
            Candidate::Function(_, search) => search,
        });
        let items = found.into_iter().map(|c| match c {
            Candidate::Group(group) => group.item.item.clone(),
            Candidate::Function(function, search) => function.item(&search.name),
        });
        items.collect()
    }

    fn await_completions(&self, partial: &str, scope: Scope) -> Vec<Item> {
        if scope != Scope::Action {
            return vec![];
        }
        let functions = self.symbols.functions.iter().filter(|f| f.is_async);
        let mut items: Vec<_> = functions
            .map(|f| entry_item(Symbols::function_entry(f), "async"))
            .collect();
        items.extend(self.module_items().into_iter().filter(|i| i.kind == "async"));
        for alias in self.symbols.aliases.keys() {
            if let Some(members) = self.module_members(alias) {
                items.extend(
                    members
                        .into_iter()
                        .filter(|i| i.kind == "async")
                        .map(|item| {
                            let label = format!("{alias}.{}", item.label);
                            let insert = format!("{alias}.{}", item.insert);
                            Item {
                                label,
                                insert,
                                ..item
                            }
                        }),
                );
            }
        }
        for library in self.imported(|kind| kind == Kind::Async) {
            let functions = library
                .functions
                .iter()
                .filter(|f| f.function.kind == Kind::Async && f.function.access <= self.trust);
            items.extend(functions.map(|f| f.item(&f.function.name)))
        }
        let mut found = pool(items);
        unique_items(&mut found, partial, 0)
    }

    fn leading_dot(&self, range: &Range<usize>, partial: &str) -> Vec<Item> {
        let (units, symbols) = (self.units, self.symbols);
        let dot = range.start - 1;
        let argument_type = enclosing_call(units, dot, false)
            .filter(|c| !c.is_modifier && units.previous(dot) == Some(':'))
            .and_then(|c| {
                let label = c.label.as_deref()?;
                let components = symbols.components.iter().map(|d| (&d.name, &d.parameters));
                let functions = symbols.functions.iter().map(|d| (&d.name, &d.parameters));
                let (_, parameters) = components
                    .chain(functions)
                    .find(|(name, _)| equal(name, &c.callee))?;
                let parameter = parameters.iter().find(|p| equal(&p.name, label))?;
                Some(parameter.ty.as_deref()?.trim_end_matches('?').to_owned())
            });
        if argument_type.as_deref() == Some("color") {
            return rank(&pool(self.hints.colors.iter().map(|name| theme(name, false))), partial);
        }
        let expected = argument_type
            .and_then(|ty| named_entry(&symbols.enums, &ty).map(|(name, _)| name));
        if let Some(name) = expected.or_else(|| symbols.expected_enum(dot, units)) {
            let typed = self.typed_members(range);
            let cases = symbols.enums[name].iter().filter(|case| {
                typed
                    .as_ref()
                    .is_none_or(|items| items.iter().any(|i| equal(&i.label, case)))
            });
            let items = cases.map(|case| {
                let entry = Entry::new(
                    case,
                    "enumCase",
                    format!("Enum · {name}"),
                    format!(".{case}"),
                    format!("Case .{case} of enum {name}."),
                );
                Item::new(entry, "enumCase", case.clone()).detailed(name)
            });
            return rank_items(items, partial);
        }
        let is_comparison = is_comparison(dot, units);
        if is_comparison && let Some(items) = self.typed_members(range) {
            return rank_items(items, partial);
        }
        let context = enclosing_call(units, dot, false);
        let field = match context {
            None => enclosing_call(units, dot, true).map(|c| c.callee),
            Some(_) => None,
        };
        let call = context.as_ref().map_or("", |c| c.callee.as_str());
        let label = context.as_ref().and_then(|c| c.label.as_deref());
        if call == "joint" && label == Some("color") {
            return rank(&pool(self.hints.colors.iter().map(|name| theme(name, false))), partial);
        }
        if matches!(call, "body" | "body3d" | "joint" | "joint3d") {
            let kind = if label == Some("material") {
                "material"
            } else {
                call
            };
            return self.physics_kinds(kind, call, label, partial);
        }
        if matches!(field.as_deref(), Some("Physics" | "Scene3D")) {
            return self.physics_kinds("fields", "fields", None, partial);
        }
        if COLOR_CALLS.contains(&call) || label == Some("color") {
            return rank(&pool(self.hints.colors.iter().map(|name| theme(name, false))), partial);
        }
        let named = |names: &[&str], category: &str, detail: &str, noun: &str| {
            let items = names.iter().map(|name| {
                let summary = format!("3D {noun} .{name}.");
                let item = plain(name, category, detail, format!(".{name}(...)"), summary);
                Item {
                    insert: format!("{name}("),
                    ..item
                }
            });
            rank(&pool(items), partial)
        };
        let list = |names: &[&str], detail| values(names, detail, partial);
        match (call, label) {
            ("font", None) => {
                let items = self.hints.fonts.iter().map(|name| theme(name, true));
                return rank(&pool(items), partial);
            }
            ("frame", Some("maxWidth" | "maxHeight")) => return list(&["infinity"], "size"),
            ("layoutDirection", _) => {
                return list(&["leftToRight", "rightToLeft"], "layout direction");
            }
            ("ZStack", _) => return list(ANCHORS, "alignment"),
            ("ScrollView", Some("anchor")) => return list(&["bottom"], "scroll anchor"),
            ("justify", _) => {
                return list(&["start", "center", "end", "spaceBetween"], "justify");
            }
            ("transition", _) => {
                return list(&[ENTRANCES, EDGE_SLIDES].concat(), "transition");
            }
            ("anchor", _) => return list(ANCHORS, "anchor point"),
            ("Terrain", Some("style")) => return list(&["smooth", "blocks"], "terrain style"),
            ("Terrain", Some("height")) => {
                let sources = [
                    ("noise", "seed:, amplitude:, scale:, octaves:"),
                    ("flat", "height"),
                    ("grid", "rows"),
                ];
                let detail = "terrain height source";
                let items = sources.map(|(name, arguments)| Item {
                    insert: format!("{name}("),
                    is_plain: true,
                    ..plain(
                        name,
                        "",
                        detail,
                        format!(".{name}({arguments})"),
                        detail.into(),
                    )
                });
                return rank(&pool(items), partial);
            }
            ("Mesh", _) => return list(&["box", "sphere", "plane", "cylinder"], "mesh shape"),
            ("Light", _) => return list(&["directional", "ambient", "point"], "light kind"),
            ("material", _) => {
                let names = &["lambert", "unlit", "pbr", "gloss", "shader", "glyphs", "water"];
                return named(names, "3D Material", "material", "shading material");
            }
            ("Panel3D", _) => {
                let names = &["layers", "texture", "auto", "front", "back"];
                return list(names, "panel option");
            }
            ("Scene3D", _) => {
                let names = &["perspective", "ortho", "follow"];
                return named(names, "3D Camera", "camera", "camera projection");
            }
            ("ScrollView" | "Scroll" | "List", _) => {
                return list(&["horizontal", "vertical"], "axis");
            }
            ("Chart" | "ChartPreview" | "ChartLegend", _) => {
                let names = &[
                    "line",
                    "area",
                    "stackedArea",
                    "bars",
                    "stackedBars",
                    "percent",
                    "step",
                    "pie",
                    "glass",
                    "classic",
                    "glassFill",
                    "auto",
                    "day",
                    "hour",
                    "minutes5",
                    "timeOfDay",
                ];
                return list(names, "chart");
            }
            ("align" | "alignment" | "alignSelf" | "textAlign" | "VStack" | "HStack", _) => {
                let mut names = ALIGNMENTS.to_vec();
                if call == "textAlign" {
                    names.push("natural")
                }
                if matches!(call, "HStack" | "align" | "alignment") {
                    names.push("firstBaseline")
                }
                return list(&names, "alignment");
            }
            _ => {
                if context.as_ref().is_some_and(|c| c.is_modifier)
                    && let Some((names, detail)) = modifier_values(call, label)
                {
                    return list(&names, detail);
                }
            }
        }
        if !is_comparison && let Some(items) = self.typed_members(range) {
            return rank_items(items, partial);
        }
        let colors = self.hints.colors.iter().map(|name| theme(name, false));
        let items = ALIGNMENTS.iter().map(|name| {
            let summary = format!("Alignment value .{name}.");
            plain(name, "Alignment", "value", format!(".{name}"), summary)
        });
        rank(&pool(colors.chain(items)), partial)
    }

    fn physics_kinds(
        &self,
        kind: &str,
        call: &str,
        label: Option<&str>,
        partial: &str,
    ) -> Vec<Item> {
        let names = physics::kinds(kind, None).iter();
        let items = names.filter_map(|name| {
            let entry = physics::kind(call, label, name)?;
            let open = if call == "fields" { "(" } else { "" };
            Some(Item::new(entry, "enumCase", format!("{name}{open}")))
        });
        rank(&pool(items), partial)
    }

    fn value_completions(&self, partial: &str, scope: Scope) -> Vec<Item> {
        let mut items = Vec::new();
        if scope == Scope::Action {
            items.push(Item::new(cancel(), "timer", "cancel()"));
            for (name, insert, summary) in [
                (
                    "toggle",
                    "toggle()",
                    "Flips a boolean state slot or mutable variable.",
                ),
                (
                    "append",
                    "append()",
                    "Appends an item to a list state slot or variable.",
                ),
                (
                    "remove",
                    "remove(at: )",
                    "Removes the element at index from a list.",
                ),
            ] {
                let entry = Entry::new(name, "action", "Actions", format!(".{insert}"), summary);
                items.push(Item::new(entry, "action", insert))
            }
        }
        for (name, ty, summary) in [
            (
                "count",
                "int",
                "Number of items in a list or characters in a string.",
            ),
            ("isEmpty", "bool", "True when the list or string is empty."),
            ("first", "any?", "First element of a list, or nil."),
            ("last", "any?", "Last element of a list, or nil."),
            ("upper", "string", "Uppercase copy of a string."),
            ("lower", "string", "Lowercase copy of a string."),
        ] {
            let entry = Entry {
                returns: Some(ty.into()),
                ..Entry::new(
                    name,
                    "field",
                    "Properties",
                    format!(".{name} -> {ty}"),
                    summary,
                )
            };
            items.push(Item::new(entry, "field", name).detailed(ty))
        }
        let mut found = pool(items);
        found.extend(self.index.methods.iter().cloned());
        unique_items(&mut found, partial, 0)
    }

    fn bare_completions(&self, from: usize, partial: &str, scope: Scope) -> Vec<Item> {
        let (symbols, index) = (self.symbols, self.index);
        let is_action = scope == Scope::Action;
        let locals = symbols.completion_locals(from).into_iter();
        let local_count = locals.len();
        let mut items: Vec<_> = locals
            .map(Symbols::local_entry)
            .chain(symbols.states.iter().map(Symbols::state_entry))
            .map(|e| entry_item(e, "state"))
            .collect();
        for function in symbols.functions.iter().filter(|f| !f.is_async) {
            let insert = format!("{}()", function.name);
            items.push(Item::new(Symbols::function_entry(function), "pure", insert))
        }
        let modules = self.module_items();
        let mut found;
        if is_action {
            found = pool(items);
            found.extend(index.timers.iter().cloned())
        } else {
            let components = symbols.components.iter().map(Symbols::component_entry);
            items.extend(components.map(|e| entry_item(e, "component")));
            items.extend(
                modules
                    .iter()
                    .filter(|i| !matches!(i.kind, "action" | "async"))
                    .cloned(),
            );
            found = pool(items);
            found.extend(index.components.iter().cloned());
            let views = if scope == Scope::Scene3D {
                &index.views_3d
            } else {
                &index.views
            };
            found.extend(views.iter().cloned())
        }
        let libraries = self.imported(|kind| match scope {
            Scope::Action => kind != Kind::Source,
            Scope::TopLevel => true,
            _ => kind == Kind::Pure,
        });
        found.extend(libraries.map(|l| l.bare.clone()));
        let aliases = symbols.aliases.iter().map(|(alias, path)| {
            let signature = format!("import {alias} from \"{path}\"");
            let summary = format!("Imported module {alias}.");
            let entry = Entry::new(alias, "library", "Module", signature, summary);
            Item {
                retriggers: true,
                ..Item::new(entry, "library", format!("{alias}."))
            }
        });
        let enums = symbols.enums.keys().filter_map(|n| symbols.enum_entry(n));
        found.extend(pool(aliases.chain(enums.map(|e| entry_item(e, "type")))));
        let keywords = if is_action {
            &index.action_keywords
        } else {
            &index.keywords
        };
        found.extend(keywords.iter().cloned());
        if is_action {
            let values = modules
                .into_iter()
                .filter(|i| !matches!(i.kind, "component" | "async"));
            found.extend(pool(values))
        }
        found.extend(index.prelude_functions.iter().cloned());
        found.extend(index.prelude_constants.iter().cloned());
        found.extend(index.prelude_types.iter().cloned());
        found.extend(index.functions.iter().cloned());
        unique_items(&mut found, partial, local_count)
    }

    fn slots(&self) -> Vec<Item> {
        let tokens = &produced(self.source)[..];
        let mut names = std::collections::BTreeSet::from(["content"]);
        names.extend(
            (1..tokens.len())
                .filter(|&i| tokens.is_ident(i - 1, "slot"))
                .filter_map(|i| tokens.ident(i)),
        );
        let items = names.into_iter().map(|name| {
            let summary = "Named component content slot.";
            let entry = Entry::new(name, "keyword", "Slots", format!("slot {name}"), summary);
            Item::new(entry, "keyword", name).detailed("content slot")
        });
        items.collect()
    }

    fn import_tokens(&self) -> std::borrow::Cow<'_, [Token]> {
        let tokens = &self.symbols.tokens;
        if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            tokens.into()
        } else if self.source.contains("import") {
            produced(self.source).into()
        } else {
            vec![].into()
        }
    }

    fn module_path<'p>(&self, path: &'p str) -> Option<&'p str> {
        let is_known = path.starts_with("loom:") || self.modules.contains_key(path);
        (path.len() <= 512 && (relative_module_path(path) || is_known)).then_some(path)
    }

    pub fn browser_modules(&self) -> Vec<Item> {
        let mut entries = self.module_items();
        for alias in self.symbols.aliases.keys() {
            if let Some(items) = self.module_members(alias) {
                entries.extend(items);
            }
        }
        entries
    }

    pub fn imported_entries(&self) -> Vec<Entry> {
        let entry = |item: Item| {
            let owner = item.doc.title().strip_suffix(&item.doc.name).unwrap_or_default();
            Entry {
                insert: Some(format!("{owner}{}", item.insert)),
                ..(*item.doc).clone()
            }
        };
        self.browser_modules().into_iter().map(entry).collect()
    }

    pub fn typed_at_cursor(&self) -> Option<(Range<usize>, Vec<Item>)> {
        let range = self.units.name_start(self.cursor)..self.cursor;
        let items = self.typed_members(&range)?;
        Some((range, items))
    }

    fn module_members(&self, alias: &str) -> Option<Vec<Item>> {
        let tokens = &self.import_tokens()[..];
        let found = (0..tokens.len().saturating_sub(3)).find_map(|i| {
            let is_import = tokens.is_ident(i, "import")
                && tokens.ident(i + 1).is_some_and(|name| equal(name, alias))
                && tokens.is_ident(i + 2, "from");
            self.module_path(tokens.string(i + 3).filter(|_| is_import)?)
        });
        Some(self.load(found?, Some(alias)))
    }

    fn module_items(&self) -> Vec<Item> {
        let tokens = &self.import_tokens()[..];
        let paths = (1..tokens.len())
            .filter(|&i| tokens.is_ident(i - 1, "import"))
            .filter_map(|i| self.module_path(tokens.string(i)?));
        paths.flat_map(|path| self.load(path, None)).collect()
    }

    fn load(&self, path: &str, alias: Option<&str>) -> Vec<Item> {
        const MODULE_LIMIT: usize = 1 << 20;
        let text = crate::builtin_module(path)
            .map(str::to_owned)
            .or_else(|| {
                if !self.has_modules && !self.modules.contains_key(path) {
                    return None;
                }
                let module = (self.resolver)(path, self.source_id).ok()?;
                (module.text.len() <= MODULE_LIMIT).then_some(module.text)
            });
        let Some(file) = text.and_then(|text| super::parse_module(&text)) else {
            return vec![];
        };
        let prefix = alias.map_or_else(String::new, |alias| format!("{alias}."));
        let category = format!("Module · {path}");
        let entry = |name: &str, kind, signature: String, summary: String| Entry {
            qualified: Some(format!("{prefix}{name}")),
            place: Some(Place::Module(path.into())),
            ..Entry::new(name, kind, &category, signature, summary)
        };
        let mut items = Vec::new();
        for component in file.components.values() {
            let name = &component.name;
            let parameters: Vec<_> = component
                .params
                .iter()
                .map(|(parameter, default)| Parameter {
                    ty: component.param_types.get(parameter).map(|t| t.to_string()),
                    is_optional: default.is_some(),
                    ..Parameter::new(parameter)
                })
                .collect();
            let signature = format!("{prefix}{name}({})", Parameter::labels(&parameters));
            let insert = Parameter::call(name, &parameters);
            let summary = format!("Component exported from {path}.");
            let entry = Entry {
                parameters,
                ..entry(name, "component", signature, summary)
            };
            items.push(Item::new(entry, "component", insert).detailed("component"))
        }
        for function in &file.functions {
            let name = &function.name;
            let types = file.function_types.get(name);
            let parameters: Vec<_> = function
                .params
                .iter()
                .map(|parameter| Parameter {
                    ty: types
                        .and_then(|t| t.parameters.get(parameter))
                        .map(|t| t.to_string()),
                    ..Parameter::new(parameter)
                })
                .collect();
            let returns = types.and_then(|t| t.result.as_ref()).map(|t| t.to_string());
            let mut signature = format!("{prefix}{name}({})", Parameter::labels(&parameters));
            if let Some(ty) = &returns {
                signature.push_str(&format!(" -> {ty}"))
            }
            let insert = Parameter::call(name, &parameters);
            let summary = format!("Function exported from {path}.");
            let entry = Entry {
                parameters,
                returns,
                ..entry(name, "pure", signature.clone(), summary)
            };
            items.push(Item::new(entry, "pure", insert).detailed(&signature))
        }
        for function in file.action_functions.values() {
            let name = &function.name;
            let types = file.function_types.get(name);
            let parameters: Vec<_> = function
                .params
                .iter()
                .map(|parameter| Parameter {
                    ty: types
                        .and_then(|t| t.parameters.get(parameter))
                        .map(|t| t.to_string()),
                    ..Parameter::new(parameter)
                })
                .collect();
            let returns = types.and_then(|t| t.result.as_ref()).map(|t| t.to_string());
            let mut signature = format!("{prefix}{name}({})", Parameter::labels(&parameters));
            if let Some(ty) = &returns {
                signature.push_str(&format!(" -> {ty}"))
            }
            let kind = if function.is_async { "async" } else { "action" };
            let insert = Parameter::call(name, &parameters);
            let summary = if function.is_async {
                format!("Async action function exported from {path}.")
            } else {
                format!("Action function exported from {path}.")
            };
            let entry = Entry {
                parameters,
                returns,
                ..entry(name, kind, signature.clone(), summary)
            };
            items.push(Item::new(entry, kind, insert).detailed(&signature))
        }
        for (name, declaration) in &file.types {
            match &declaration.shape {
                crate::syntax::TypeShape::Record(fields) => {
                    let list = fields
                        .iter()
                        .map(|(field, ty)| format!("{field}: {ty}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let signature = format!("type {prefix}{name} {{ {list} }}");
                    let summary = format!("Record type exported from {path}.");
                    let entry = Entry {
                        insert: Some(name.clone()),
                        ..entry(name, "type", signature, summary)
                    };
                    items.push(Item::new(entry, "type", name.clone()).detailed("type"))
                }
                crate::syntax::TypeShape::Enumeration(_) => {
                    let cases = declaration
                        .ordered_cases
                        .iter()
                        .map(|case| match declaration.payloads.get(case) {
                            Some(ty) => format!("{case}({ty})"),
                            None => case.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let signature = format!("enum {prefix}{name} {{ {cases} }}");
                    let summary = format!("Enum exported from {path}.");
                    let entry = Entry {
                        insert: Some(name.clone()),
                        ..entry(name, "type", signature, summary)
                    };
                    items.push(Item::new(entry, "type", name.clone()).detailed("enum"))
                }
            }
        }
        for name in &file.constant_names {
            let summary = format!("Constant exported from {path}.");
            let ty = file.state_types.get(name).map(|t| t.to_string());
            let signature = match &ty {
                Some(ty) => format!("let {prefix}{name}: {ty}"),
                None => format!("let {prefix}{name}"),
            };
            let entry = Entry {
                returns: ty,
                ..entry(name, "value", signature, summary)
            };
            items.push(Item::new(entry, "value", name.clone()).detailed("constant"))
        }
        items.sort_by(|a, b| loom_strings::order(&a.label, &b.label));
        items
    }

    fn typed_members(&self, range: &Range<usize>) -> Option<Vec<Item>> {
        if !self.has_modules && self.prelude.is_none() && !has_types(&self.symbols.tokens) {
            return None;
        }
        let name_end = self.units.name_end(range.end);
        let marker = TypeCompletion::MARKER;
        let mut probe = self.units.text(0..range.start) + marker;
        let prefix_len = probe.len();
        probe.push_str(&self.units.text(name_end..self.units.len()));
        let found = self
            .members(&probe)
            .or_else(|| self.members_of_prefix(probe, prefix_len))?;
        let items = found.fields.into_iter().map(|(name, detail)| {
            let entry = if found.is_enum {
                let summary = format!("Case {name} of {detail}.");
                Entry::new(&name, "enumCase", "Enum", format!(".{name}"), summary)
            } else {
                let signature = format!("{name}: {detail}");
                let summary = format!("Field {signature}.");
                Entry {
                    returns: Some(detail.clone()),
                    ..Entry::new(&name, "field", "Record Field", signature, summary)
                }
            };
            Item::new(
                entry,
                if found.is_enum { "enumCase" } else { "field" },
                name,
            )
            .detailed(&detail)
        });
        Some(items.collect())
    }

    fn members(&self, probe: &str) -> Option<TypeCompletion> {
        let host_only = |path: &str, from: Option<&str>| {
            if self.modules.contains_key(path) {
                (self.resolver)(path, from)
            } else {
                Err("module imports require a resolver".into())
            }
        };
        let resolver = if self.has_modules {
            Some(self.resolver)
        } else if !self.modules.is_empty() {
            Some(&host_only as Resolve<'_>)
        } else {
            None
        };
        let options = Options {
            trust: self.trust,
            prelude: self.prelude,
            libraries: self.libraries,
            resolver,
            source_id: self.source_id,
            lints: false,
            pixels: false,
        };
        let error = crate::compile(probe, &options).err()?;
        error.completion.map(|m| *m)
    }

    fn members_of_prefix(&self, mut probe: String, prefix_len: usize) -> Option<TypeCompletion> {
        let tokens = crate::Lexer::new(&probe[..prefix_len], 0, 1)
            .tokens()
            .ok()?;
        let mut closers = Vec::new();
        let mut conditionals = vec![0usize];
        for (i, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::Symbol(open @ ("(" | "[" | "{")) => {
                    closers.push(match open {
                        "(" => ')',
                        "[" => ']',
                        _ => '}',
                    });
                    conditionals.push(0)
                }
                TokenKind::Symbol(")" | "]" | "}") => {
                    if closers.pop().is_some() {
                        conditionals.pop();
                    }
                }
                TokenKind::Symbol("?")
                    if tokens
                        .get(i + 1)
                        .is_some_and(|next| starts_value(next, token)) =>
                {
                    *conditionals.last_mut()? += 1
                }
                TokenKind::Symbol(":") => {
                    let open = conditionals.last_mut()?;
                    *open = open.saturating_sub(1)
                }
                _ => {}
            }
        }
        let end: String = closers.iter().rev().collect();
        if probe[prefix_len..] != end {
            probe.replace_range(prefix_len.., &end);
            if let Some(fields) = self.members(&probe) {
                return Some(fields);
            }
        }
        let open = *conditionals.last()?;
        if open == 0 {
            return None;
        }
        probe.insert_str(prefix_len, &" : nil".repeat(open));
        self.members(&probe)
    }

    pub fn edits(&self, prefix: &Range<usize>) -> Edits<'_> {
        Edits::new(self.source, self.units, self.symbols, prefix)
    }

    pub fn help(&self, cursor: usize) -> Option<Help> {
        let call = signature_call(self.units, cursor)?;
        let entry = self.signature_entry(&call, cursor)?;
        let count = entry.parameters.len();
        let labelled = call
            .label
            .as_ref()
            .and_then(|label| entry.parameters.iter().position(|p| equal(&p.name, label)));
        let receiver = entry.kind == "stdlib" && (call.is_modifier || call.callee.contains('.'));
        let active = match (labelled, count) {
            (_, 0) => -1,
            (Some(at), _) => at as i64,
            (None, _) => (call.argument + usize::from(receiver)).min(count - 1) as i64,
        };
        Some(Help { entry, active })
    }

    fn signature_entry(&self, call: &Call, cursor: usize) -> Option<Arc<Entry>> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let name = call.callee.as_str();
        let owner = name.split_once('.').map(|(owner, _)| owner);
        let method = || {
            let root = owner?;
            let (_, member) = name.rsplit_once('.')?;
            if !is_builtin(member)
                || named(&symbols.aliases, root).is_some()
                || !symbols.has_value(root, call.start)
            {
                return None;
            }
            index.doc(member).filter(|e| e.kind == "stdlib")
        };
        let is_field = || {
            call.is_modifier
                && physics::kinds("fields", None).contains(&name)
                && enclosing_call(units, call.start - 1, true)
                    .is_some_and(|c| matches!(&*c.callee, "Physics" | "Scene3D"))
        };
        let case = || {
            let outer = enclosing_call(units, call.start.checked_sub(1)?, false)?;
            let is_case = outer.callee == "material" || outer.label.as_deref() == Some("camera");
            physics::case(&outer.callee, name).filter(|_| call.is_modifier && is_case)
        };
        let local = owner.is_none().then(|| {
            let components = &mut symbols.components.iter();
            let component = components.find(|c| equal(&c.name, name));
            component.map(Symbols::component_entry).or_else(|| {
                let function = symbols.functions.iter().find(|f| equal(&f.name, name));
                function.map(Symbols::function_entry)
            })
        });
        let modifier = index.modifier_docs.get(name);
        let entry: Arc<Entry> = if self.is_test() {
            self.test_form(call, cursor)?
        } else if let Some(entry) = local.flatten() {
            entry.into()
        } else if is_field() {
            let parameters = physics::parameters(name);
            let summary =
                physics::kind("fields", None, name).map_or_else(String::new, |e| e.summary);
            let signature = format!(".{name}({})", Parameter::labels(&parameters));
            Arc::new(Entry {
                parameters,
                ..Entry::new(name, "enumCase", "Physics", signature, summary)
            })
        } else if let Some(entry) = case() {
            entry.into()
        } else if let Some(entry) = modifier.filter(|_| call.is_modifier) {
            entry.clone()
        } else if let Some(library) = owner
            .filter(|owner| named(&symbols.aliases, owner).is_none())
            .and_then(|owner| index.libraries.get(owner))
        {
            let after_await = symbols.is_after_await(call.start, false, units);
            self.library_entry(library, name, after_await)?.into()
        } else if let Some(entry) = index
            .doc(name)
            .or_else(method)
            .filter(|e| !matches!(e.kind, "type" | "value" | "keyword"))
        {
            if entry.access.is_some_and(|a| a > self.trust) {
                return None;
            }
            if entry.category == "Prelude" && owner.is_none() {
                match self.module_items().into_iter().find(|i| equal(&i.label, name)) {
                    Some(i) if matches!(i.kind, "type" | "value") => return None,
                    Some(i) => i.doc,
                    None => entry,
                }
            } else {
                entry
            }
        } else if let Some(entry) = modifier {
            entry.clone()
        } else if let Some((owner, member)) = name.split_once('.') {
            let mut members = self.module_members(owner)?.into_iter();
            members
                .find(|i| {
                    matches!(i.kind, "component" | "pure" | "action" | "async")
                        && equal(&i.label, member)
                })?
                .doc
        } else {
            let mut items = self.module_items().into_iter();
            items
                .find(|i| {
                    matches!(i.kind, "component" | "pure" | "action" | "async")
                        && equal(&i.label, name)
                })?
                .doc
        };
        Some(entry)
    }

    fn library_entry(
        &self,
        library: &IndexedLibrary,
        name: &str,
        after_await: bool,
    ) -> Option<Entry> {
        let mut matches = library
            .functions
            .iter()
            .filter(|f| f.function.name == name && f.function.access <= self.trust);
        let first = matches.clone().next();
        let exact = matches.find(|f| (f.function.kind == Kind::Async) == after_await);
        Some(exact.or(first.filter(|_| !after_await))?.entry())
    }

    pub fn documentation(&self) -> Option<(Range<usize>, Arc<Entry>)> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let position = self.cursor.min(units.len().checked_sub(1)?);
        match context(units, position) {
            Context::Comment => return None,
            Context::Text(_) => return self.text_documentation(position),
            Context::Code => {}
        }
        let range = units.name_start(position)..units.name_end(position);
        if range.is_empty() {
            return None;
        }
        let word = units.text(range.clone());
        let found = |entry: Entry| Some((range.clone(), Arc::new(entry)));
        let has_dot = range.start > 0 && units.is(range.start - 1, '.');
        let rest = (range.end..units.len())
            .map(|i| units.text(i..i + 1))
            .find(|s| trim(s) != "");
        if self.is_test() {
            return self.test_documentation(range, rest.as_deref());
        }
        if !has_dot
            && rest.as_deref() == Some(":")
            && let Some(call) = enclosing_call(units, range.start, false)
            && let Some(entry) = physics::label(&call.callee, &word)
        {
            return found(entry);
        }
        if has_dot {
            return self.member_documentation(range, &word);
        }
        if let Some(local) = symbols.local_named_at(&range) {
            return found(Symbols::local_entry(local));
        }
        if self.is_label(&range) {
            let call = signature_call(units, range.start)?;
            let entry = self.signature_entry(&call, range.start)?;
            let Some(parameter) = entry.parameters.iter().find(|p| equal(&p.name, &word)) else {
                return index.doc(&word).map(|e| (range, e));
            };
            let callee = call.callee;
            let is_modifier = entry.kind == "modifier";
            let owner = format!("{}{callee}", if is_modifier { "." } else { "" });
            let summary = parameter
                .summary
                .clone()
                .unwrap_or_else(|| format!("Parameter {word} of {owner}."));
            return found(Entry {
                returns: parameter.ty.clone(),
                declaration: entry.declaration.clone(),
                ..Entry::new(&word, "field", owner, parameter.label(), summary)
            });
        }
        let is_type = symbols.scope(range.start, units) == Scope::TypeAnnotation;
        if !is_type
            && let Some(component) = symbols.components.iter().find(|c| equal(&c.name, &word))
        {
            return found(Symbols::component_entry(component));
        }
        let ty = symbols
            .type_entry(&word)
            .or_else(|| symbols.enum_entry(&word));
        if !is_type && let Some(local) = symbols.documented_local(&word, range.start) {
            return found(Symbols::local_entry(local));
        }
        if !is_type
            && let Some(function) = symbols.functions.iter().find(|f| equal(&f.name, &word))
        {
            return found(Symbols::function_entry(function));
        }
        if !is_type && let Some(state) = symbols.states.iter().find(|s| equal(&s.name, &word)) {
            return found(Symbols::state_entry(state));
        }
        if let Some(entry) = ty {
            return found(entry);
        }
        if !is_type && let Some(handler) = symbols.handlers.iter().find(|h| equal(&h.name, &word)) {
            return found(Symbols::handler_entry(handler));
        }
        if !is_type
            && let Some(library) = index.libraries.get(&word)
            && library.access <= self.trust
        {
            return Some((range, library.entry.clone()));
        }
        let mut modules = self.module_items().into_iter();
        if let Some(item) = modules.find(|i| (!is_type || i.kind == "type") && equal(&i.label, &word))
        {
            return Some((range, item.doc));
        }
        let entry = index.doc(&word)?;
        if is_type && entry.kind != "type" {
            return None;
        }
        let is_allowed = entry.access.is_none_or(|a| a <= self.trust);
        is_allowed.then_some((range, entry))
    }

    fn text_documentation(&self, position: usize) -> Option<(Range<usize>, Arc<Entry>)> {
        let units = self.units;
        let start = string_start(units, position);
        let end = (position..units.len())
            .find(|&i| units.is(i, '"') || units.is(i, '\n'))
            .unwrap_or(units.len());
        let range = start + 1..end.max(start + 1);
        let key = units.text(range.clone());
        let call = enclosing_call(units, start, false)?;
        let callee = call.callee.as_str();
        let entry = if call.argument == 0 && LOCALIZATION_CALLS.contains(&callee) {
            Entry {
                returns: Some("string".into()),
                ..Entry::new(
                    &key,
                    "string",
                    "Localization",
                    format!("l10n(\"{key}\") -> string"),
                    format!("Localized string key \"{key}\"."),
                )
            }
        } else if IMAGE_CALLS.contains(&callee) {
            Entry::new(
                &key,
                "string",
                "Images",
                format!("Image(\"{key}\")"),
                format!("Theme image, SF Symbol, or host image source \"{key}\"."),
            )
        } else {
            return None;
        };
        Some((range, entry.into()))
    }

    fn member_documentation(
        &self,
        range: Range<usize>,
        word: &str,
    ) -> Option<(Range<usize>, Arc<Entry>)> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let dot = range.start - 1;
        let found = |entry: Entry| Some((range.clone(), Arc::new(entry)));
        if let Some(call) = enclosing_call(units, dot, false)
            && let Some(entry) = physics::kind(&call.callee, call.label.as_deref(), word)
        {
            return found(entry);
        }
        if let Some(call) = enclosing_call(units, dot, true)
            && matches!(&*call.callee, "Physics" | "Scene3D")
            && let Some(entry) = physics::kind("fields", None, word)
        {
            return found(entry);
        }
        let chain = units.chain_before(dot);
        if let Some(root) = chain.first() {
            let name = format!("{}.{word}", chain.join("."));
            let whole = range.end.saturating_sub(length(&name))..range.end;
            if named(&symbols.aliases, root).is_none()
                && let Some(library) = index.libraries.get(root)
            {
                let after_await = symbols.is_after_await(whole.start, false, units);
                if let Some(entry) = self.library_entry(library, &name, after_await) {
                    return Some((whole, entry.into()));
                }
                if let Some(group) = library.groups.get(&name[root.len() + 1..])
                    && group.access <= self.trust
                {
                    return Some((whole, group.entry.clone()));
                }
            }
            if chain.len() == 1 {
                if let Some(items) = self.module_members(root)
                    && let Some(item) = items.into_iter().find(|i| equal(&i.label, word))
                {
                    return Some((range, item.doc));
                }
                if let Some((enum_name, cases)) = named_entry(&symbols.enums, root)
                    && !symbols.has_value(root, dot)
                {
                    let declaration = symbols.enum_ranges.get(enum_name).cloned();
                    if word == "allCases" {
                        return Some((range, enum_all_cases(enum_name, declaration).doc));
                    }
                    if let Some(case) = cases.iter().find(|c| equal(c, word)) {
                        return Some((range, enum_case(enum_name, case, declaration).doc));
                    }
                }
                if let Some(ty) = symbols.variable_type(root, range.start)
                    && let Some(fields) = symbols.record_fields(ty)
                    && let Some((field_name, field)) =
                        fields.iter().find(|(name, _)| equal(name, word))
                {
                    let summary = format!("Field {field_name} of record type {ty}.");
                    let declaration = named(&symbols.type_ranges, ty).cloned();
                    return found(record_field(ty, field_name, field, summary, declaration));
                }
            }
        }
        let typed = || {
            let mut items = self.typed_members(&range)?.into_iter();
            items.find(|i| equal(&i.label, word)).map(|i| i.doc)
        };
        let function = || index.doc(word).filter(|e| e.kind == "stdlib");
        let theme_token = || {
            if !chain.is_empty() || matches!(units.previous(dot), Some(')' | '}')) {
                return None;
            }
            let call = enclosing_call(units, dot, false)?;
            let callee = call.callee.as_str();
            if COLOR_CALLS.contains(&callee)
                || callee == "joint" && call.label.as_deref() == Some("color")
            {
                let name = self.hints.colors.iter().find(|name| equal(name, word))?;
                return Some(theme(name, false).doc);
            }
            if callee == "font" && matches!(call.label.as_deref(), None | Some("style")) {
                let name = self.hints.fonts.iter().find(|name| equal(name, word))?;
                return Some(theme(name, true).doc);
            }
            None
        };
        let entry = if self.reads_value(dot, &chain) {
            typed().or_else(|| {
                if word == "cancel" {
                    Some(cancel().into())
                } else {
                    function()
                }
            })
        } else if let Some(entry) = theme_token() {
            Some(entry)
        } else if word == "cancel" {
            Some(cancel().into())
        } else {
            let modifier = index.modifier_docs.get(word).cloned();
            modifier.or_else(function).or_else(typed)
        };
        Some((range.clone(), entry?))
    }

    fn reads_value(&self, dot: usize, chain: &[String]) -> bool {
        if let Some(root) = chain.first() {
            return !root.starts_with(char::is_uppercase)
                || self.symbols.has_value(root, dot)
                || chain.len() > 1
                    && named(&self.symbols.aliases, root).is_some()
                    && chain
                        .last()
                        .is_some_and(|last| !last.starts_with(char::is_uppercase));
        }
        let Some(last) = dot.checked_sub(1) else {
            return false;
        };
        if self.units.is(last, '?') || self.units.is(last, ']') {
            return true;
        }
        self.units.is(last, ')')
            && receiver_call(self.units, last).is_some_and(|call| {
                !self.index.modifier_docs.contains_key(&call)
                    && (is_builtin(&call)
                        || self.symbols.functions.iter().any(|f| equal(&f.name, &call))
                        || self.index.doc(&call).is_some_and(|e| e.kind == "pure"))
            })
    }

    fn is_label(&self, word: &Range<usize>) -> bool {
        let mut tokens = std::borrow::Cow::Borrowed(self.symbols.tokens.as_slice());
        let Some(at) = Symbols::token_at(&mut tokens, word.start) else {
            return false;
        };
        at > 0
            && matches!(tokens.symbol(at - 1), Some("(" | "," | "[" | "{"))
            && tokens.is_symbol(at + 1, ":")
    }
}

fn enum_case(name: &str, case: &str, declaration: Option<Range<usize>>) -> Item {
    let entry = Entry {
        declaration,
        ..Entry::new(
            case,
            "enumCase",
            format!("Enum · {name}"),
            format!("{name}.{case}"),
            format!("Case {case} of enum {name}."),
        )
    };
    Item::new(entry, "enumCase", case).detailed(name)
}

fn enum_all_cases(name: &str, declaration: Option<Range<usize>>) -> Item {
    let ty = format!("[{name}]");
    let entry = Entry {
        declaration,
        returns: Some(ty.clone()),
        ..Entry::new(
            "allCases",
            "field",
            format!("Enum · {name}"),
            format!("{name}.allCases: {ty}"),
            format!("Cases of enum {name} without payloads, in declaration order."),
        )
    };
    Item::new(entry, "field", "allCases").detailed(&ty)
}

fn record_field(
    ty: &str,
    name: &str,
    field: &str,
    summary: String,
    declaration: Option<Range<usize>>,
) -> Entry {
    let category = format!("Type · {ty}");
    Entry {
        declaration,
        returns: Some(field.into()),
        ..Entry::new(name, "field", category, format!("{name}: {field}"), summary)
    }
}

fn starts_value(token: &Token, question: &Token) -> bool {
    match token.kind {
        TokenKind::Ident(_) => token.loc.line == question.loc.line,
        TokenKind::Number(..) | TokenKind::Pixels(_) | TokenKind::String(_) => true,
        TokenKind::Symbol(symbol) => matches!(symbol, "." | "(" | "[" | "-" | "!"),
        TokenKind::Eof => false,
    }
}

fn has_types(tokens: &[Token]) -> bool {
    if tokens.last().is_none_or(|t| t.kind != TokenKind::Eof) {
        return true;
    }
    let mut in_header = false;
    for i in 0..tokens.len() - 1 {
        match &tokens[i].kind {
            TokenKind::Ident(word) => match word.as_str() {
                "type" | "enum" if tokens.ident(i + 1).is_some() => return true,
                "import" | "from" if tokens.string(i + 1).is_some() => return true,
                "state" | "var" | "let" if tokens.is_symbol(i + 2, ":") => return true,
                "func" | "component" => in_header = true,
                _ => {}
            },
            TokenKind::Symbol(")") => in_header = false,
            TokenKind::Symbol(":" | "<") if in_header => return true,
            TokenKind::Symbol("->") => return true,
            _ => {}
        }
    }
    false
}

pub struct Edits<'a> {
    prefix: Range<usize>,
    word: Option<Word<'a>>,
}

struct Word<'a> {
    name: Range<usize>,
    identifier: String,
    next: Option<String>,
    next_start: usize,
    names_block: bool,
    units: &'a Units,
}

impl<'a> Edits<'a> {
    fn new(source: &str, units: &'a Units, symbols: &Symbols, prefix: &Range<usize>) -> Self {
        if prefix.end < units.len()
            && (units.is_name(prefix.end) || units.is(prefix.end, '.'))
            && matches!(context(units, prefix.end), Context::Text(_))
        {
            let mut end = units.name_end(prefix.end);
            while units.is(end, '.') {
                end = units.name_end(end + 1);
            }
            return Self {
                prefix: prefix.start..end,
                word: None,
            };
        }
        let word = || {
            let cursor = prefix.end;
            let opens = |c: &char| units.is(cursor - 1, *c);
            if cursor >= units.len()
                || prefix.is_empty() && !(cursor > 0 && ['$', '.', '('].iter().any(opens))
            {
                return None;
            }
            let mut tokens = if symbols.tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
                std::borrow::Cow::from(&symbols.tokens)
            } else {
                produced(source).into()
            };
            let at = Symbols::token_at(&mut tokens, prefix.start)?;
            let identifier = tokens.ident(at)?.to_owned();
            let name = start(&tokens[at])..end(&tokens[at]);
            (name.start == prefix.start && name.end >= cursor).then_some(())?;
            Some(Word {
                identifier,
                next: tokens.symbol(at + 1).map(str::to_owned),
                names_block: tokens.ident(at + 1).is_some()
                    && tokens[at + 1].loc.line == tokens[at].loc.line
                    && tokens.is_symbol(at + 2, "{"),
                next_start: tokens.get(at + 1).map_or(name.end, start),
                name,
                units,
            })
        };
        Self {
            word: word(),
            prefix: prefix.clone(),
        }
    }

    pub fn of(&self, item: &Item) -> (Range<usize>, String) {
        self.word
            .as_ref()
            .and_then(|word| word.replacement(item, self.prefix.end))
            .unwrap_or_else(|| (self.prefix.clone(), item.insert.clone()))
    }
}

impl Word<'_> {
    fn replacement(&self, item: &Item, cursor: usize) -> Option<(Range<usize>, String)> {
        let (label, insert) = (item.label.as_str(), item.insert.as_str());
        let next = self.next.as_deref();
        let short = || Some((self.name.clone(), label.to_owned()));
        let whole = || Some((self.name.clone(), insert.to_owned()));
        if insert == label {
            return whole();
        }
        let block = " {  }";
        let has_block = (next == Some("{") || label == "catch" && self.names_block)
            && matches!(
                item.kind,
                "view" | "component" | "modifier" | "timer" | "keyword"
            );
        if has_block && equal(&self.identifier, label) {
            return short();
        }
        let rest = insert.strip_prefix(label);
        if rest.is_some_and(|s| s.starts_with('(') || s.starts_with(block)) {
            if next == Some("(") {
                return short();
            }
            let bare = insert.strip_suffix(block).filter(|_| has_block);
            let text = if has_block && rest.is_some_and(|s| s.starts_with(block)) {
                label
            } else {
                bare.unwrap_or(insert)
            };
            return Some((self.name.clone(), text.into()));
        }
        if rest == Some(" ") {
            return if self.units.is(self.name.end, ' ') {
                short()
            } else {
                whole()
            };
        }
        if rest == Some(": ") && next == Some(":") {
            return short();
        }
        let is_member = next == Some(".") && self.next_start == self.name.end;
        (item.retriggers
            && rest == Some(".")
            && is_member
            && (cursor == self.name.end || equal(&self.identifier, label)))
        .then(|| (self.name.start..self.name.end + 1, insert.to_owned()))
    }
}
