use super::units::{Tokens, Units, is_blank, produced, trim};
use crate::{Value, language::Fields};
use crate::Trust;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub ty: Option<String>,
    pub default: Option<String>,
    pub is_optional: bool,
    pub summary: Option<String>,
}

impl Parameter {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn label(&self) -> String {
        let mut out = self.name.clone();
        if self.is_optional && self.default.is_none() {
            out.push('?')
        }
        for (mark, text) in [(": ", &self.ty), (" = ", &self.default)] {
            if let Some(text) = text.as_deref().filter(|s| !s.is_empty()) {
                out.push_str(mark);
                out.push_str(text)
            }
        }
        out
    }

    pub fn labels(parameters: &[Self]) -> String {
        let labels: Vec<_> = parameters.iter().map(Self::label).collect();
        labels.join(", ")
    }

    pub fn call(name: &str, parameters: &[Self]) -> String {
        let names: Vec<_> = parameters.iter().map(|p| format!("{}: ", p.name)).collect();
        format!("{name}({})", names.join(", "))
    }
}

impl From<&Value> for Parameter {
    fn from(value: &Value) -> Self {
        let some = |key| value.string(key).map(str::to_owned);
        Self {
            name: value.string("name").unwrap_or_default().into(),
            ty: some("type"),
            default: some("default"),
            is_optional: *value.field("optional") == Value::Bool(true),
            summary: some("summary"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Module(String),
    Prelude(std::ops::Range<usize>, String),
    Page(String, String),
    Library(String, Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub declaration: Option<std::ops::Range<usize>>,
    pub place: Option<Place>,
    pub qualified: Option<String>,
    pub shape: Option<String>,
    pub name: String,
    pub category: String,
    pub kind: &'static str,
    pub signature: String,
    pub parameters: Vec<Parameter>,
    pub returns: Option<String>,
    pub access: Option<Trust>,
    pub permission: Option<String>,
    pub summary: String,
    pub detail: String,
    pub example: Option<String>,
    pub insert: Option<String>,
}

fn access_name(access: Trust) -> &'static str {
    match access {
        Trust::Untrusted => "public",
        Trust::User => "user",
        Trust::App => "app",
    }
}

fn some(text: Option<&str>) -> Option<String> {
    text.filter(|s| !s.is_empty()).map(str::to_owned)
}

impl Entry {
    pub fn new(
        name: &str,
        kind: &'static str,
        category: impl Into<String>,
        signature: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        let summary = summary.into();
        Self {
            name: name.into(),
            kind,
            category: category.into(),
            signature: signature.into(),
            detail: summary.clone(),
            summary,
            ..Self::default()
        }
    }

    pub fn own(name: &str, kind: &'static str, signature: String, summary: String) -> Self {
        Self::new(name, kind, "This Document", signature, summary)
    }

    pub fn bundled(value: &Value) -> Self {
        const KINDS: [&str; 6] = ["view", "modifier", "stdlib", "timer", "keyword", "type"];
        let text = |key| value.string(key).unwrap_or_default().to_owned();
        let badge = value.string("badge").unwrap_or_default();
        let parameters = value.field("parameters").as_list().unwrap_or_default();
        Self {
            name: text("name"),
            category: text("category"),
            kind: KINDS.into_iter().find(|k| *k == badge).unwrap_or("value"),
            signature: text("signature"),
            parameters: parameters
                .iter()
                .map(|p| {
                    let name = p.string("name").unwrap_or_default();
                    let label = p.string("label").unwrap_or_default();
                    let default = p.string("default").map(str::to_owned);
                    Parameter {
                        name: name.into(),
                        ty: p.string("type").map(str::to_owned),
                        is_optional: default.is_some() || label[name.len().min(label.len())..].starts_with('?'),
                        default,
                        summary: p.string("summary").map(str::to_owned),
                    }
                })
                .collect(),
            returns: value.string("returnType").map(str::to_owned),
            access: value.string("trust").map(|_| Trust::Untrusted),
            permission: None,
            summary: text("summary"),
            detail: text("detail"),
            example: value.string("example").map(str::to_owned),
            insert: value.string("insert").map(str::to_owned),
            declaration: None,
            place: value
                .string("topic")
                .zip(value.string("section"))
                .map(|(topic, section)| Place::Page(topic.into(), section.into())),
            qualified: (badge == "modifier").then(|| format!(".{}", text("name"))),
            shape: None,
        }
    }

    pub fn title(&self) -> &str {
        self.qualified.as_deref().unwrap_or(&self.name)
    }

    fn trust(&self) -> Option<String> {
        let access = self.access.map(access_name);
        let Some(permission) = self.permission.as_deref().filter(|s| !s.is_empty()) else {
            return access.map(str::to_owned);
        };
        Some(match access.filter(|a| *a != "public") {
            Some(access) => format!("{permission} · {access}"),
            None => permission.into(),
        })
    }

    pub fn markdown(&self) -> String {
        let mut parts = vec![format!("```loom\n{}\n```", self.signature)];
        let trust = self.trust().unwrap_or_default();
        let badge = if self.kind == "enumCase" {
            "enum"
        } else {
            self.kind
        };
        let notes: Vec<_> = [badge, &trust, &self.category]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        parts.push(format!("*{}*", notes.join(" · ")));
        if !self.detail.is_empty() {
            parts.push(self.detail.clone())
        }
        if !self.parameters.is_empty() {
            let rows = self.parameters.iter().map(|p| {
                let summary = p.summary.as_deref().filter(|s| !s.is_empty());
                let summary = summary.map_or_else(String::new, |s| format!(" — {s}"));
                format!("- `{}`{summary}", p.label())
            });
            parts.push(rows.collect::<Vec<_>>().join("\n"))
        }
        if let Some(ty) = some(self.returns.as_deref()) {
            parts.push(format!("Returns `{ty}`"))
        }
        if let Some(example) = some(self.example.as_deref()) {
            parts.push(format!("```loom\n{example}\n```"))
        }
        parts.join("\n\n")
    }
}

pub fn one_line(text: &str) -> String {
    summary(text, 140)
}

pub fn summary(text: &str, limit: usize) -> String {
    let cleaned = text
        .replace('\n', " ")
        .replace("<br>", " ")
        .replace('`', "");
    let mut sentence = cleaned.trim();
    let mut dot = "";
    if let Some((first, _)) = sentence.split_once(". ")
        && loom_strings::characters(first).count() >= 16
    {
        sentence = first;
        dot = "."
    }
    if loom_strings::characters(sentence).count() + dot.len() <= limit {
        return format!("{sentence}{dot}");
    }
    let cut: String = loom_strings::characters(sentence).take(limit.saturating_sub(1)).collect();
    format!("{}…", trim(&cut))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Pure,
    Action,
    Source,
    Async,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pure => "pure",
            Self::Action => "action",
            Self::Source => "source",
            Self::Async => "async",
        }
    }
}

#[derive(Clone)]
pub struct Function {
    pub name: String,
    pub kind: Kind,
    pub access: Trust,
    pub permission: Option<String>,
    parameters: Vec<Parameter>,
    required: usize,
    returns: Option<String>,
    summary: String,
    example: Option<String>,
}

#[derive(Clone)]
pub struct Library {
    pub name: String,
    pub summary: String,
    pub functions: Vec<Function>,
}

pub fn permission(declared: Option<&str>, summary: &str) -> Option<String> {
    if let Some(name) = some(declared) {
        return Some(name);
    }
    let (_, rest) = summary.split_once("Permission ")?;
    let word = rest.split([' ', ',', ';', '\n']).next()?;
    some(Some(word.strip_suffix('.').unwrap_or(word)))
}

pub fn returns(declared: Option<&str>, summary: &str) -> Option<String> {
    if let Some(ty) = some(declared) {
        return Some(ty);
    }
    ["One result. ", "Live results. ", "One local result. "]
        .iter()
        .filter_map(|prefix| summary.strip_prefix(prefix))
        .find_map(|rest| {
            let parts = [". Permission ", "."].into_iter();
            parts
                .filter_map(|end| rest.split_once(end))
                .find_map(|(ty, _)| some(Some(trim(ty))))
        })
}

impl Library {
    pub fn read(manifest: &Value) -> Self {
        let name = manifest.string("name").unwrap_or_default();
        let functions = manifest.field("functions").as_list().unwrap_or_default();
        Self {
            name: name.into(),
            summary: manifest.string("summary").unwrap_or_default().into(),
            functions: functions.iter().map(|f| Function::read(f, name)).collect(),
        }
    }

    pub fn declared(manifest: &Value) -> Self {
        let mut library = Self::read(manifest);
        let raw = manifest.field("functions").as_list().unwrap_or_default();
        for (function, fields) in library.functions.iter_mut().zip(raw) {
            if let Some(name) = fields.string("name") {
                function.name = name.into();
            }
            let types = fields.field("parameterDetails").as_list().unwrap_or_default();
            if types.len() < function.parameters.len() {
                for (parameter, item) in function.parameters.iter_mut().zip(types) {
                    parameter.ty = item.string("type").map(str::to_owned);
                }
            }
        }
        library
    }

    pub fn access(&self) -> Trust {
        let lowest = self.functions.iter().map(|f| f.access).min();
        lowest.unwrap_or(Trust::Untrusted)
    }

    pub fn entry(&self) -> Entry {
        let count = |kind| self.functions.iter().filter(|f| f.kind == kind).count();
        let mut counts = Vec::new();
        for (kind, plural) in [
            (Kind::Source, "s"),
            (Kind::Action, "s"),
            (Kind::Pure, ""),
            (Kind::Async, ""),
        ] {
            match count(kind) {
                0 => {}
                1 => counts.push(format!("1 {}", kind.name())),
                n => counts.push(format!("{n} {}{plural}", kind.name())),
            }
        }
        let counts = counts.join(", ");
        let (mut summary, mut detail) = (one_line(&self.summary), self.summary.clone());
        if !counts.is_empty() {
            summary.push_str(&format!(" ({counts})"));
            detail.push_str(&format!("\n\nIncludes {counts}."))
        }
        let call = format!("import {}", self.name);
        Entry {
            access: Some(self.access()),
            detail,
            example: Some(call.clone()),
            insert: Some(self.name.clone()),
            place: Some(Place::Library(self.name.clone(), None)),
            ..Entry::new(&self.name, "library", "Libraries", call, summary)
        }
    }
}

impl Function {
    fn read(value: &Value, library: &str) -> Self {
        let texts = |key| {
            let list = value.field(key).as_list().unwrap_or_default().iter();
            list.filter_map(Value::as_str)
        };
        let names: Vec<_> = texts("parameters").collect();
        let details = value
            .field("parameterDetails")
            .as_list()
            .unwrap_or_default();
        let is_typed = details.len() == names.len()
            && details
                .iter()
                .zip(&names)
                .all(|(d, n)| d.string("name") == Some(n));
        let optional = value.integer("optional").unwrap_or(0).max(0) as usize;
        let required = names.len().saturating_sub(optional);
        let parameters = names.iter().enumerate().map(|(i, name)| {
            let ty = details.get(i).filter(|_| is_typed).map(|d| {
                let is_nullable = *d.field("nullable") == Value::Bool(true);
                let ty = d.string("type").unwrap_or_default();
                format!("{ty}{}", if is_nullable { "?" } else { "" })
            });
            Parameter {
                ty,
                is_optional: i >= required,
                ..Parameter::new(name)
            }
        });
        let name = value.string("name").unwrap_or_default();
        let prefix = format!("{library}.");
        let summary = value.string("summary").unwrap_or_default();
        Self {
            name: if name.starts_with(&prefix) {
                name.into()
            } else {
                prefix + name
            },
            kind: match value.string("kind") {
                Some("action") => Kind::Action,
                Some("source") => Kind::Source,
                Some("async") => Kind::Async,
                _ => Kind::Pure,
            },
            access: match value.string("access") {
                Some("user") => Trust::User,
                Some("app") => Trust::App,
                _ => Trust::Untrusted,
            },
            permission: permission(value.string("permission"), summary),
            parameters: parameters.collect(),
            required,
            returns: returns(value.string("returnType"), summary),
            summary: summary.into(),
            example: some(texts("examples").next()),
        }
    }

    pub fn parameter(&self, label: Option<&str>, position: usize) -> Option<&Parameter> {
        let at = label
            .and_then(|label| self.parameters.iter().position(|p| p.name == label))
            .unwrap_or(position);
        self.parameters.get(at)
    }

    pub fn entry(&self, library: &Library) -> Entry {
        let prefix = format!("{}.", library.name);
        let short = self.name.strip_prefix(&prefix).unwrap_or(&self.name);
        let parts: Vec<_> = short.split('.').filter(|s| !s.is_empty()).collect();
        let leaf = parts.last().copied().unwrap_or(short);
        let category = if parts.len() > 1 {
            format!("{} · {}", library.name, parts[..parts.len() - 1].join("."))
        } else {
            library.name.clone()
        };
        let name = &self.name;
        let mut signature = format!("{name}({})", Parameter::labels(&self.parameters));
        if let Some(ty) = &self.returns {
            signature.push_str(&format!(" -> {ty}"))
        }
        let needed = &self.parameters[..self.required];
        let example = self.example.clone().unwrap_or_else(|| {
            let names: Vec<_> = needed.iter().map(|p| p.name.as_str()).collect();
            let call = format!("{name}({})", names.join(", "));
            match self.kind {
                Kind::Source => format!("state {leaf} = nil from {call}"),
                Kind::Async => format!("let result = await {call}"),
                Kind::Action => call,
                Kind::Pure => format!("let value = {call}"),
            }
        });
        let detail = if self.summary.is_empty() {
            &library.summary
        } else {
            &self.summary
        };
        Entry {
            parameters: self.parameters.clone(),
            returns: self.returns.clone(),
            access: Some(self.access),
            permission: self.permission.clone(),
            detail: detail.clone(),
            example: Some(example),
            insert: Some(Parameter::call(name, needed)),
            qualified: Some(name.clone()),
            place: Some(Place::Library(library.name.clone(), Some(name.clone()))),
            ..Entry::new(
                leaf,
                self.kind.name(),
                category,
                signature,
                one_line(detail),
            )
        }
    }
}

pub fn prelude(source: &str, host: &str, docs: &str) -> Vec<Entry> {
    const LINES: usize = 12;
    let units = Units::new(source);
    let place = |(entry, range): (Entry, std::ops::Range<usize>)| {
        if entry.kind != "component" {
            return entry;
        }
        let text = units.text(range.clone());
        let lines: Vec<_> = crate::documentation::lines(&text).take(LINES + 1).collect();
        let shown = if lines.len() > LINES {
            format!("{}\n    …", lines[..LINES].join("\n"))
        } else {
            text
        };
        Entry {
            place: Some(Place::Prelude(range, shown)),
            ..entry
        }
    };
    prelude_locations(source, host, docs).into_iter().map(place).collect()
}

fn skip_block(tokens: &[crate::Token], from: usize, default_end: usize) -> (usize, usize) {
    use super::units::end;
    if !tokens.is_symbol(from, "{") {
        return (from, default_end);
    }
    let mut depth = 1usize;
    let mut j = from + 1;
    let mut to = end(&tokens[from]);
    while j < tokens.len() && depth > 0 {
        match tokens.symbol(j) {
            Some("{") => depth += 1,
            Some("}") => {
                depth -= 1;
                to = end(&tokens[j]);
            }
            _ => {}
        }
        j += 1;
    }
    (j, to)
}

fn starts_prelude_declaration(tokens: &[crate::Token], i: usize) -> bool {
    let i = i + usize::from(tokens.is_ident(i, "export"));
    match tokens.ident(i) {
        Some("component") => tokens.ident(i + 1).is_some(),
        Some("type" | "enum") => tokens.ident(i + 1).is_some() && tokens.is_symbol(i + 2, "{"),
        Some("func") => {
            tokens.ident(i + 1).is_some()
                && (tokens.is_symbol(i + 2, "(") || tokens.is_symbol(i + 2, "<"))
        }
        Some("let") => {
            tokens.ident(i + 1).is_some()
                && (tokens.is_symbol(i + 2, ":") || tokens.is_symbol(i + 2, "="))
        }
        _ => false,
    }
}

fn skip_initializer(tokens: &[crate::Token], from: usize, default_end: usize) -> (usize, usize) {
    use super::units::end;
    let mut j = from;
    let mut to = default_end;
    let (mut paren, mut bracket, mut brace) = (0usize, 0usize, 0usize);
    while j < tokens.len() {
        if paren == 0 && bracket == 0 && brace == 0 {
            if tokens.is_symbol(j, ";") {
                j += 1;
                break;
            }
            if !tokens.is_symbol(j.saturating_sub(1), ".") && starts_prelude_declaration(tokens, j) {
                break;
            }
        }
        match tokens.symbol(j) {
            Some("(") => paren += 1,
            Some(")") => paren = paren.saturating_sub(1),
            Some("[") => bracket += 1,
            Some("]") => bracket = bracket.saturating_sub(1),
            Some("{") => brace += 1,
            Some("}") => brace = brace.saturating_sub(1),
            _ => {}
        }
        to = end(&tokens[j]);
        j += 1;
    }
    (j, to)
}

fn prelude_locations(source: &str, host: &str, docs: &str) -> Vec<(Entry, std::ops::Range<usize>)> {
    use super::units::{start, end};
    let docs = table(docs);
    let tokens = &produced(source)[..];
    let source = Units::new(source);
    let mut out = Vec::new();
    let mut i = 0;
    let mut depth = 0usize;
    while i < tokens.len() {
        if depth > 0 {
            match tokens.symbol(i) {
                Some("{") => depth += 1,
                Some("}") => depth = depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
            continue;
        }
        if tokens.is_symbol(i, "{") {
            depth += 1;
            i += 1;
            continue;
        }
        let Some(keyword) = tokens.ident(i) else {
            i += 1;
            continue;
        };
        let Some(name) = tokens.ident(i + 1) else {
            i += 1;
            continue;
        };
        let from = start(&tokens[i]);
        match keyword {
            "component" => {
                let (found, j) = super::symbols::read_parameters(tokens, i + 2, &source, true);
                let (j, to) = skip_block(tokens, j, tokens.get(j).map(end).unwrap_or(from));
                let parameters: Vec<_> = found.into_iter().map(|(p, _)| p).collect();
                let body = docs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("{host} prelude component."));
                let signature = format!("{name}({})", Parameter::labels(&parameters));
                let needed: Vec<_> = parameters
                    .iter()
                    .filter(|p| !p.is_optional)
                    .map(|p| format!("{}: …", p.name))
                    .collect();
                out.push((Entry {
                    detail: body.clone(),
                    example: Some(format!("{name}({})", needed.join(", "))),
                    insert: Some(Parameter::call(name, &parameters)),
                    parameters,
                    ..Entry::new(name, "component", "Prelude", signature, one_line(&body))
                }, from..to.min(source.len()).max(from + 1)));
                i = j.max(i + 1);
            }
            "type" if tokens.is_symbol(i + 2, "{") => {
                let mut fields = Vec::new();
                let mut j = i + 3;
                let mut to = end(&tokens[i + 2]);
                let mut block = 1usize;
                while j < tokens.len() && block > 0 {
                    if tokens.is_symbol(j, "{") {
                        block += 1;
                        j += 1;
                        continue;
                    }
                    if tokens.is_symbol(j, "}") {
                        block -= 1;
                        to = end(&tokens[j]);
                        j += 1;
                        continue;
                    }
                    if block == 1
                        && let Some(field) = tokens.ident(j).filter(|_| tokens.is_symbol(j + 1, ":"))
                    {
                        let (ty, after) = super::symbols::read_type(tokens, j + 2, &source);
                        fields.push((field.to_owned(), ty.unwrap_or_else(|| "any".into())));
                        j = after;
                        if tokens.is_symbol(j, ",") {
                            j += 1;
                        }
                        continue;
                    }
                    j += 1;
                }
                let list = fields
                    .iter()
                    .map(|(field, ty)| format!("{field}: {ty}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let signature = format!("type {name} {{ {list} }}");
                let body = docs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("{host} prelude record type."));
                out.push((Entry {
                    detail: body.clone(),
                    insert: Some(name.into()),
                    ..Entry::new(name, "type", "Prelude", signature, one_line(&body))
                }, from..to.min(source.len()).max(from + 1)));
                i = j.max(i + 1);
            }
            "enum" if tokens.is_symbol(i + 2, "{") => {
                let mut cases = Vec::new();
                let mut j = i + 3;
                let mut to = end(&tokens[i + 2]);
                let mut block = 1usize;
                while j < tokens.len() && block > 0 {
                    if tokens.is_symbol(j, "{") {
                        block += 1;
                        j += 1;
                        continue;
                    }
                    if tokens.is_symbol(j, "}") {
                        block -= 1;
                        to = end(&tokens[j]);
                        j += 1;
                        continue;
                    }
                    if block == 1 && let Some(case) = tokens.ident(j) {
                        j += 1;
                        if tokens.is_symbol(j, "(") {
                            let (ty, after) = super::symbols::read_type(tokens, j + 1, &source);
                            j = after;
                            if tokens.is_symbol(j, ")") {
                                j += 1;
                            }
                            cases.push(match ty {
                                Some(ty) => format!("{case}({ty})"),
                                None => case.to_owned(),
                            });
                        } else {
                            cases.push(case.to_owned());
                        }
                        if tokens.is_symbol(j, ",") {
                            j += 1;
                        }
                        continue;
                    }
                    j += 1;
                }
                let signature = format!("enum {name} {{ {} }}", cases.join(", "));
                let body = docs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("{host} prelude enum."));
                out.push((Entry {
                    detail: body.clone(),
                    insert: Some(name.into()),
                    ..Entry::new(name, "type", "Prelude", signature, one_line(&body))
                }, from..to.min(source.len()).max(from + 1)));
                i = j.max(i + 1);
            }
            "func" => {
                let mut list = i + 2;
                if tokens.is_symbol(list, "<") {
                    let mut close = list + 1;
                    while tokens.ident(close).is_some() && tokens.is_symbol(close + 1, ",") {
                        close += 2;
                    }
                    if tokens.ident(close).is_some()
                        && tokens.is_symbol(close + 1, ">")
                        && close + 2 < tokens.len()
                    {
                        list = close + 2;
                    }
                }
                if !tokens.is_symbol(list, "(") {
                    i += 1;
                    continue;
                }
                let (found, mut j) = super::symbols::read_parameters(tokens, list, &source, false);
                let mut returns = None;
                if tokens.is_symbol(j, "->") {
                    (returns, j) = super::symbols::read_type(tokens, j + 1, &source);
                }
                let default_end = tokens.get(j.saturating_sub(1)).map(end).unwrap_or(from);
                let (j, to) = if tokens.is_symbol(j, "{") {
                    skip_block(tokens, j, default_end)
                } else if tokens.is_symbol(j, "=") {
                    skip_initializer(tokens, j + 1, end(&tokens[j]))
                } else {
                    (j, default_end)
                };
                let parameters: Vec<_> = found.into_iter().map(|(p, _)| p).collect();
                let mut signature = format!("func {name}({})", Parameter::labels(&parameters));
                if let Some(ty) = &returns {
                    signature.push_str(&format!(" -> {ty}"));
                }
                let body = docs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("{host} prelude function."));
                let names: Vec<_> = parameters.iter().map(|p| p.name.as_str()).collect();
                out.push((Entry {
                    detail: body.clone(),
                    example: Some(format!("{name}({})", names.join(", "))),
                    insert: Some(format!("{name}()")),
                    parameters,
                    returns,
                    ..Entry::new(name, "pure", "Prelude", signature, one_line(&body))
                }, from..to.min(source.len()).max(from + 1)));
                i = j.max(i + 1);
            }
            "let" => {
                let mut j = i + 2;
                let mut ty = None;
                if tokens.is_symbol(j, ":") {
                    (ty, j) = super::symbols::read_type(tokens, j + 1, &source);
                }
                let default_end = tokens.get(j.saturating_sub(1)).map(end).unwrap_or(from);
                let (j, to) = if tokens.is_symbol(j, "=") {
                    skip_initializer(tokens, j + 1, end(&tokens[j]))
                } else {
                    (j, default_end)
                };
                let signature = match &ty {
                    Some(ty) => format!("let {name}: {ty}"),
                    None => format!("let {name}"),
                };
                let body = docs
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("{host} prelude constant."));
                out.push((Entry {
                    detail: body.clone(),
                    returns: ty,
                    insert: Some(name.into()),
                    ..Entry::new(name, "value", "Prelude", signature, one_line(&body))
                }, from..to.min(source.len()).max(from + 1)));
                i = j.max(i + 1);
            }
            _ => i += 1,
        }
    }
    out
}

pub fn table(markdown: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in crate::documentation::lines(markdown).filter(|l| l.starts_with("| `")) {
        let cells = cells(line);
        if cells.len() < 3 {
            continue;
        }
        let text = cells[2].replace("<br>", "\n");
        for part in cells[1].split('`').skip(1).step_by(2) {
            let name: String = part
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                out.entry(name).or_insert_with(|| text.clone());
            }
        }
    }
    out
}

pub fn cells(line: &str) -> Vec<String> {
    let ticks = |at: usize| line[at..].bytes().take_while(|&b| b == b'`').count();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut open = 0;
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        if c == '`' {
            let count = ticks(at);
            if open == count {
                open = 0
            } else if open == 0 {
                let mut next = at + count;
                while let Some(step) = line[next..].find('`') {
                    next += step;
                    let other = ticks(next);
                    if other == count {
                        open = count;
                        break;
                    }
                    next += other
                }
            }
            current.push_str(&line[at..at + count]);
            at += count;
            continue;
        }
        at += c.len_utf8();
        if open == 0 && c == '\\' && line[at..].starts_with('|') {
            current.push('|');
            at += 1
        } else if open == 0 && c == '|' {
            out.push(current.trim_matches(is_blank).to_owned());
            current.clear()
        } else {
            current.push(c)
        }
    }
    out.push(current.trim_matches(is_blank).to_owned());
    out
}
