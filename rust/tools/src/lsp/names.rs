use loom_compiler::{Lexer, Token, TokenKind, features};
use loom_strings::{canonical, equal};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Component,
    Function,
    State,
    Constant,
    Type,
    TypeParameter,
    Enum,
    Resource,
    Handler,
    Parameter,
    Local,
    Import,
}

impl Kind {
    pub fn symbol(self) -> i64 {
        match self {
            Self::Component => 5,
            Self::Function => 12,
            Self::State | Self::Parameter | Self::Local => 13,
            Self::Constant => 14,
            Self::Type => 23,
            Self::TypeParameter => 26,
            Self::Enum => 10,
            Self::Resource => 19,
            Self::Handler => 24,
            Self::Import => 2,
        }
    }
    pub(super) fn is_value(self) -> bool {
        matches!(self, Self::State | Self::Constant | Self::Parameter | Self::Local)
    }
    fn keyword(word: &str) -> Option<Self> {
        Some(match word {
            "component" => Self::Component,
            "func" => Self::Function,
            "state" | "var" => Self::State,
            "let" => Self::Constant,
            "type" => Self::Type,
            "enum" => Self::Enum,
            "shader" | "voxels" | "pixels" | "tilemap" | "spritesheet" => Self::Resource,
            "on" => Self::Handler,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub kind: Kind,
    pub range: Range<usize>,
    pub extent: Range<usize>,
    pub depth: usize,
    scope: Range<usize>,
    is_closure: bool,
}
pub struct Import {
    pub path: String,
    pub alias: Option<String>,
    pub range: Range<usize>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Qualification {
    Bare,
    Event,
    EventTarget,
    Field,
    Call,
    ViewOrType,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Annotation {
    Declared,
    Decode,
    DecodeOwner,
    DecodeInput,
}
pub struct Reference {
    pub name: String,
    pub range: Range<usize>,
    pub owner: Option<String>,
    pub(super) qualification: Qualification,
    next: Option<&'static str>,
    pub(super) annotation: Option<Annotation>,
}
impl Reference {
    fn accepts(&self, kind: Kind) -> bool {
        !matches!(
            (self.next, kind),
            (Some("." | "?."), Kind::Function) | (Some("("), Kind::Enum)
        )
    }
}
#[derive(Default)]
pub struct Names {
    pub declarations: Vec<Declaration>,
    pub imports: Vec<Import>,
    pub references: Vec<Reference>,
    pub(super) labels: Vec<(usize, Reference)>,
    pub(super) parameters: HashMap<usize, usize>,
    indices: HashMap<String, Bindings>,
    excluded_moves: HashMap<usize, Range<usize>>,
}
#[derive(Default)]
struct Bindings {
    globals: Vec<usize>,
    // Declaration index and the furthest end seen so far among scoped names.
    scoped: Vec<(usize, usize)>,
}
impl Bindings {
    fn push(&mut self, i: usize, d: &Declaration) {
        if d.depth == 0 {
            self.globals.push(i);
        } else {
            // A declaration can precede its scope, and outer scopes can outlive inner ones.
            let end = d.range.end.max(d.scope.end);
            let previous = self.scoped.last().map_or(0, |&(_, end)| end);
            self.scoped.push((i, end.max(previous)));
        }
    }

    fn candidates(
        &self,
        declarations: &[Declaration],
        offset: usize,
    ) -> impl Iterator<Item = usize> {
        let to = self
            .scoped
            .partition_point(|&(i, _)| declarations[i].range.start <= offset);
        let from = self.scoped[..to].partition_point(|&(_, end)| end <= offset);
        self.ordered(&self.scoped[from..to])
    }

    // Globals can be referenced before their declaration. Keep source order for ties.
    fn ordered<'a>(&'a self, scoped: &'a [(usize, usize)]) -> impl Iterator<Item = usize> + 'a {
        let mut globals = self.globals.iter().copied().peekable();
        let mut locals = scoped.iter().map(|&(i, _)| i).peekable();
        std::iter::from_fn(move || match (globals.peek(), locals.peek()) {
            (Some(g), Some(l)) if l < g => locals.next(),
            (Some(_), _) => globals.next(),
            _ => locals.next(),
        })
    }
}
struct Piece {
    kind: TokenKind,
    range: Range<usize>,
    line: u32,
    raw: bool,
}
impl Piece {
    fn bracket(symbol: &'static str, offset: usize, line: u32) -> Self {
        Self {
            kind: TokenKind::Symbol(symbol),
            range: offset..offset,
            line,
            raw: false,
        }
    }
}

fn append(pieces: &mut Vec<Piece>, tokens: Vec<Token>, depth: usize) {
    for token in tokens {
        if matches!(token.kind, TokenKind::Eof) {
            continue;
        }
        let range = token.loc.offset as usize..token.end.max(token.loc.offset) as usize;
        if let TokenKind::String(s) = &token.kind
            && !token.interpolations.is_empty()
            && depth < 8
        {
            for (part, start) in s.split('\u{1}').skip(1).zip(token.interpolations) {
                let part = part.split('\u{2}').next().unwrap_or("");
                let tokens = Lexer::new(part, start.offset, start.line).tokens_before_error();
                pieces.push(Piece::bracket("(", start.offset as usize, start.line));
                append(pieces, tokens, depth + 1);
                pieces.push(Piece::bracket(")", range.end, start.line));
            }
        } else {
            pieces.push(Piece {
                kind: token.kind,
                range,
                line: token.loc.line,
                raw: token.content_line != 0,
            })
        }
    }
}
struct Scan {
    pieces: Vec<Piece>,
    partners: Vec<Option<usize>>,
    depth: Vec<usize>,
    ends: Vec<usize>,
    items: Vec<usize>,
    cuts: HashMap<usize, usize>,
    blocks: Vec<(usize, usize)>,
    declared: HashSet<usize>,
    grammar: HashSet<usize>,
    type_annotations: HashMap<usize, Annotation>,
    components: HashSet<String>,
    libraries: HashSet<String>,
    fields: Vec<Range<usize>>,
    names: Names,
}

impl Scan {
    fn new(source: &str) -> Self {
        let mut pieces = Vec::new();
        let tokens = super::units::valid(source);
        let items = super::units::items_after_open_bracket(&tokens);
        append(&mut pieces, tokens, 0);
        let end = source.encode_utf16().count();
        pieces.push(Piece {
            kind: TokenKind::Eof,
            range: end..end,
            line: u32::MAX,
            raw: false,
        });
        let n = pieces.len();
        Self {
            pieces,
            partners: vec![None; n],
            depth: vec![0; n],
            ends: vec![n - 1; n],
            items,
            cuts: HashMap::new(),
            blocks: vec![],
            declared: HashSet::new(),
            grammar: HashSet::new(),
            type_annotations: HashMap::new(),
            components: HashSet::new(),
            libraries: HashSet::new(),
            fields: vec![],
            names: Names::default(),
        }
    }
    fn word(&self, i: usize) -> Option<&str> {
        match &self.pieces.get(i)?.kind {
            TokenKind::Ident(w) => Some(w),
            _ => None,
        }
    }
    fn symbol(&self, i: usize) -> Option<&'static str> {
        match self.pieces.get(i)?.kind {
            TokenKind::Symbol(s) => Some(s),
            _ => None,
        }
    }
    fn string(&self, i: usize) -> Option<&str> {
        match &self.pieces.get(i)?.kind {
            TokenKind::String(s) => Some(s),
            _ => None,
        }
    }
    fn pair(&mut self) {
        let mut stack = Vec::new();
        for i in 0..self.pieces.len() {
            if self.is_item(i) {
                self.cuts.extend(stack.drain(..).map(|open| (open, i - 1)))
            }
            let sym = self.symbol(i);
            let opener = match sym {
                Some(")") => Some("("),
                Some("]") => Some("["),
                Some("}") => Some("{"),
                _ => None,
            };
            while opener.is_some()
                && let Some(&j) = stack.last()
            {
                let is_opener = self.symbol(j) == opener;
                if !is_opener && self.symbol(j) == Some("{") {
                    break;
                }
                stack.pop();
                if is_opener {
                    self.partners[j] = Some(i);
                    self.partners[i] = Some(j);
                    break;
                }
            }
            self.depth[i] = stack.len();
            if matches!(sym, Some("(" | "[" | "{")) {
                stack.push(i)
            }
        }
        let last = self.pieces.len() - 1;
        let mut stops = vec![(last, last)];
        for i in (0..=last).rev() {
            let d = self.depth[i];
            let close = (i + 1).min(last);
            stops.resize(d + 1, (close, close));
            let (statement, expression) = &mut stops[d];
            let symbol = self.symbol(i);
            self.ends[i] = match symbol {
                Some("=>" | "=") => *expression,
                _ => *statement,
            };
            let next_word = i > 0
                && self.word(i).is_some()
                && matches!(self.symbol(i - 1), None | Some(")" | "]" | "}"));
            if matches!(symbol, Some("," | ";"))
                || next_word && self.pieces[i].line > self.pieces[i - 1].line
                || self.is_item(i)
            {
                *statement = i;
                *expression = i
            } else if next_word && !self.is_awaited(i) {
                *expression = i
            }
        }
    }
    fn is_item(&self, i: usize) -> bool {
        self.word(i).is_some() && self.items.binary_search(&self.pieces[i].range.start).is_ok()
    }
    fn close(&self, i: usize) -> usize {
        let cut = || self.cuts.get(&i).copied();
        self.partners[i]
            .or_else(cut)
            .unwrap_or(self.pieces.len() - 1)
    }
    fn scope(&self, first: usize, last: usize) -> Range<usize> {
        let start = self.pieces[first].range.start;
        start
            ..start.max(
                self.pieces[last.max(first).min(self.pieces.len() - 1)]
                    .range
                    .end,
            )
    }
    fn declaration_start(&self, mut i: usize, kind: Kind) -> usize {
        if self.depth[i] != 0 {
            return i;
        }
        let follows = |at: usize, prefix: &str| {
            at > 0
                && self.word(at - 1) == Some(prefix)
                && matches!(
                    self.symbol(at.wrapping_sub(2)),
                    None | Some(")" | "]" | "}" | ";")
                )
        };
        if kind == Kind::Handler && follows(i, "exclusive") {
            return i - 1;
        }
        if kind == Kind::Function && follows(i, "async") {
            i -= 1;
        }
        if matches!(
            kind,
            Kind::Type | Kind::Enum | Kind::Function | Kind::Component | Kind::Constant
        ) && follows(i, "export")
        {
            i -= 1;
        }
        i
    }
    fn declare(&mut self, i: usize, kind: Kind, extent: Range<usize>, scope: Option<Range<usize>>) {
        let Some(word) = self.word(i) else { return };
        let name = word.to_owned();
        let range = self.pieces[i].range.clone();
        if self.names.declarations.len() >= 20000 || !self.declared.insert(range.start) {
            return;
        }
        let depth = if scope.is_some() {
            self.depth[i].max(1)
        } else {
            self.depth[i]
        };
        let scope = scope.unwrap_or_else(|| {
            if depth > 0
                && let Some(&(a, b)) = self.blocks.last()
            {
                self.scope(a, b)
            } else {
                0..self.pieces.last().unwrap().range.end + 1
            }
        });
        let is_closure = matches!(kind, Kind::Local | Kind::Parameter) && self.is_closure(i);
        self.names.declarations.push(Declaration {
            name,
            kind,
            range,
            extent,
            depth,
            scope,
            is_closure,
        });
    }
    fn is_closure(&self, i: usize) -> bool {
        match self.symbol(i + 1) {
            Some(":") => self.word(i + 2) == Some("fn"),
            Some("=") => {
                let last = match self.symbol(i + 2) {
                    Some("(") => self.close(i + 2),
                    _ => i + 2,
                };
                self.symbol(last + 1) == Some("=>")
            }
            _ => false,
        }
    }
    fn after(&self, first: usize, limit: usize) -> usize {
        (first..limit)
            .find(|&i| {
                let is_behind = i > first
                    && matches!(self.symbol(i - 1), None | Some(")" | "]" | "}"))
                    && !self.is_awaited(i);
                self.depth[i] == self.depth[first]
                    && match self.symbol(i) {
                        Some("{") => is_behind || self.symbol(i + 1) != Some("..."),
                        Some("(") => is_behind && !self.goes_on(i),
                        None | Some("!") => is_behind,
                        _ => false,
                    }
            })
            .unwrap_or(limit)
    }
    fn goes_on(&self, open: usize) -> bool {
        let (last, open) = (&self.pieces[open - 1], &self.pieces[open]);
        if open.range.is_empty() {
            matches!(last.kind, TokenKind::Symbol(")")) && open.range.start < last.range.end
        } else {
            matches!(last.kind, TokenKind::Ident(_))
        }
    }
    fn is_awaited(&self, i: usize) -> bool {
        self.word(self.partners[i - 1].unwrap_or(i).wrapping_sub(1)) == Some("await")
    }
    fn loop_end(&mut self, item: usize, close: usize) -> usize {
        let Some((open, end)) = super::units::row_height(
            close + 1,
            |i| self.pieces.get(i).map(|p| &p.kind),
            |i| self.close(i),
        ) else {
            return close;
        };
        if self.word(close + 2) == Some("onMove") {
            self.names.excluded_moves.insert(
                self.pieces[item].range.start,
                self.pieces[close].range.end..self.pieces[open].range.start,
            );
        }
        end
    }
    fn block_head(&self, open: usize) -> Option<usize> {
        let head = open.checked_sub(1)?;
        match self.symbol(head) {
            Some(")") => self.partners[head]?.checked_sub(1),
            _ => Some(head),
        }
    }
    fn fills_slot(&self) -> bool {
        let head = self
            .blocks
            .last()
            .and_then(|&(open, _)| self.block_head(open));
        head.is_some_and(|i| {
            self.word(i).is_some_and(|name| {
                super::symbols::accepts_slots(
                    name,
                    self.word(i.wrapping_sub(1)),
                    self.components.contains(name),
                )
            })
        })
    }
    fn calls_library(&self, i: usize, word: &str) -> bool {
        if !self.libraries.contains(word) {
            return false;
        }
        let mut last = i;
        while self.symbol(last + 1) == Some(".") && self.word(last + 2).is_some() {
            last += 2
        }
        last > i && self.symbol(last + 1) == Some("(")
    }
    fn action_block(&self, open: usize, aliases: &HashSet<String>) -> bool {
        let Some(head) = self.block_head(open) else {
            return false;
        };
        if matches!(self.symbol(head), Some("(" | "," | ":")) {
            return self.symbol(open + 1) != Some("...");
        }
        if self.symbol(head.wrapping_sub(1)) == Some(".") {
            return self.word(head) != Some("mask")
                && self
                    .word(head.wrapping_sub(2))
                    .is_none_or(|owner| !aliases.contains(canonical(owner).as_ref()));
        }
        if self.word(head) != Some("Button") || self.symbol(head + 1) != Some("(") {
            return false;
        }
        let mut arg = head + 2;
        while arg < open - 1 {
            if self.word(arg).is_none() || self.symbol(arg + 1) != Some(":") {
                return true;
            }
            arg += 2;
            while arg < open - 1 && self.symbol(arg) != Some(",") {
                arg = arg.max(self.partners[arg].unwrap_or(arg)) + 1;
            }
            arg += 1;
        }
        false
    }
    fn event_inputs(&self, open: usize) -> Option<(&'static [&'static str], bool)> {
        use loom_compiler::language::event_names;
        let head = self.block_head(open)?;
        let name = if matches!(self.symbol(head), Some("(" | "," | ":")) {
            if self.symbol(head) == Some(":") {
                let label = self.word(head.checked_sub(1)?)?;
                let key = if label == "onSwipeDrag" {
                    "reveal"
                } else {
                    label
                };
                let inputs = event_names(key, false);
                if !inputs.is_empty() {
                    return Some((inputs, false));
                }
            }
            let call = self.callee(open)?;
            if self.symbol(call.wrapping_sub(1)) != Some(".") {
                return None;
            }
            call
        } else if self.symbol(head.wrapping_sub(1)) == Some(".") {
            head
        } else {
            return None;
        };
        let event = self.word(name)?;
        let of = event == "onChange"
            && self.symbol(name + 1) == Some("(")
            && (name + 2..self.close(name + 1)).any(|i| {
                self.depth[i] == self.depth[name] + 1
                    && self.word(i) == Some("of")
                    && self.symbol(i + 1) == Some(":")
            });
        let inputs = event_names(event, of);
        (!inputs.is_empty()).then_some((inputs, event == "onSwipeDrag"))
    }
    fn writes(&self, i: usize) -> bool {
        let mut next = i + 1;
        if self.symbol(next) == Some("[") {
            next = self.close(next) + 1;
        }
        if self.symbol(next) == Some(".") && self.symbol(next + 2) != Some("(") {
            next += 2;
        }
        matches!(self.symbol(next), Some("=" | "+=" | "-=" | "*="))
            || self.symbol(next) == Some(".")
                && matches!(self.word(next + 1), Some("toggle" | "append" | "remove"))
                && self.symbol(next + 2) == Some("(")
    }
    fn event_statement(&self, i: usize) -> bool {
        let Some(&(open, _)) = self.blocks.last() else {
            return false;
        };
        self.depth[i] == self.depth[open] + 1
            && self.symbol(i + 1) == Some("(")
            && matches!(self.symbol(i + 3), Some("," | ")"))
            && matches!(self.symbol(i - 1), None | Some("{" | "}" | ")" | "]"))
            && !matches!(self.word(i - 1), Some("if" | "in" | "await"))
            && (self.word(i - 1) != Some("return")
                || self.pieces[i - 1].line != self.pieces[i].line)
    }
    fn event(&self, i: usize) -> Option<Reference> {
        let name = self.string(i).filter(|name| !name.is_empty())?;
        let literal = &self.pieces[i];
        let range = if literal.raw {
            let end = literal.range.end - 3;
            end - name.encode_utf16().count()..end
        } else {
            literal.range.start + 1..literal.range.end - 1
        };
        Some(Reference {
            name: name.into(),
            range,
            owner: None,
            qualification: Qualification::Event,
            annotation: None,
            next: None,
        })
    }
    fn row(&self, mut i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        while self.word(i).is_some_and(|w| w != "in") && out.len() < 64 {
            out.push(i);
            if self.symbol(i + 1) != Some(",") {
                break;
            }
            i += 2;
        }
        out
    }
    fn arguments(&self, open: usize) -> Vec<usize> {
        let end = self.close(open);
        let mut out = Vec::new();
        let mut i = open + 1;
        while i < end && out.len() < 64 {
            if self.word(i).is_some() && (i == open + 1 || self.symbol(i - 1) == Some(",")) {
                out.push(i)
            }
            i = i.max(self.partners[i].unwrap_or(i)) + 1;
        }
        out
    }
    fn callee(&self, label: usize) -> Option<usize> {
        let mut i = label;
        while i > 0 && label - i < 4096 {
            i -= 1;
            match self.symbol(i) {
                Some("(") => {
                    let name = i.checked_sub(1)?;
                    return self.word(name).map(|_| name);
                }
                Some("[" | "{") => return None,
                Some(")" | "]" | "}") => i = self.partners[i]?.min(i),
                _ => {}
            }
        }
        None
    }
    fn type_annotation(&mut self, first: usize) -> usize {
        let last = if self.symbol(first) == Some("[") {
            let Some(close) = self.partners[first] else {
                return first;
            };
            close
        } else if self.word(first).is_some() {
            if self.symbol(first + 1) == Some(".") && self.word(first + 2).is_some() {
                first + 2
            } else {
                first
            }
        } else {
            return first;
        };
        if self.symbol(last + 1) == Some("(") {
            return first;
        }
        for i in first..=last {
            if self.word(i).is_some() {
                self.type_annotations.insert(i, Annotation::Declared);
            }
        }
        last + 1 + usize::from(self.symbol(last + 1) == Some("?"))
    }
    fn decode_method(&self, i: usize, aliases: &HashSet<String>) -> bool {
        let Some(mut at) = i.checked_sub(2) else {
            return false;
        };
        if self.word(at).is_some_and(|w| aliases.contains(canonical(w).as_ref())) {
            return false;
        }
        loop {
            if self.symbol(at) == Some(")") {
                let Some(open) = self.partners[at] else {
                    return false;
                };
                if self.word(open.wrapping_sub(1)).is_some() && !self.starts_expression(open) {
                    return true;
                }
                at -= 1;
            } else if at >= 2 && self.symbol(at - 1) == Some(".") {
                at -= 2;
            } else {
                break;
            }
        }
        match self.pieces[at].kind {
            TokenKind::Ident(_) => self
                .names
                .call_at(self.pieces[at].range.start)
                .and_then(|r| self.names.resolve(r))
                .is_some_and(|d| d.kind.is_value()),
            TokenKind::String(_) | TokenKind::Symbol("]") => true,
            _ => false,
        }
    }
    fn decode_type(&mut self, open: usize, method: bool) {
        let close = self.close(open);
        let mut start = open + 1;
        if !method {
            let comma = self.ends[start];
            if comma >= close || self.symbol(comma) != Some(",") {
                return;
            }
            start = comma + 1;
        }
        if self.word(start).is_some() && self.symbol(start + 1) == Some(":") {
            start += 2;
        }
        let mut end = close - usize::from(self.symbol(close - 1) == Some(","));
        let mut member = None;
        while start < end {
            if self.symbol(start) == Some("(") && self.partners[start] == Some(end - 1) {
                start += 1;
                end -= 1;
            } else if member.is_none()
                && end >= start + 3
                && self.symbol(end - 2) == Some(".")
                && self.word(end - 1).is_some()
            {
                member = Some(end - 1);
                end -= 2;
            } else {
                break;
            }
        }
        if start + 1 == end && self.word(start).is_some() {
            if let Some(field) = member {
                self.type_annotations.insert(field, Annotation::Declared);
                self.type_annotations.insert(start, Annotation::DecodeOwner);
            } else {
                self.type_annotations.insert(start, Annotation::Decode);
            }
        }
    }
    fn scoped(&mut self, indices: Vec<usize>, kind: Kind, start: usize, last: usize) {
        let scope = self.scope(start, last);
        for i in indices {
            self.declare(i, kind, self.pieces[i].range.clone(), Some(scope.clone()))
        }
    }
    fn starts_expression(&self, i: usize) -> bool {
        matches!(
            self.word(i.wrapping_sub(1)),
            Some("return" | "if" | "in" | "key" | "id" | "await")
        ) && self.symbol(i.wrapping_sub(2)) != Some(".")
    }
    fn after_name(&self, i: usize, qualified: bool) -> Option<&'static str> {
        let next = self.symbol(i + 1);
        if next != Some(")") {
            return next;
        }
        let mut start = if qualified { i.saturating_sub(2) } else { i };
        let mut end = i + 1;
        while let Some(open) = start.checked_sub(1)
            && self.symbol(open) == Some("(")
            && self.partners[open] == Some(end)
            && (self.word(open.wrapping_sub(1)).is_none() || self.starts_expression(open))
        {
            start = open;
            end += 1;
        }
        self.symbol(end)
            .filter(|s| matches!(*s, "." | "?."))
            .or(next)
    }
    fn qualification(&self, i: usize, type_annotation: bool) -> Qualification {
        match self.symbol(i + 1) {
            Some(".") if self.word(i + 2).is_some() => {}
            Some("?.") if self.word(i + 2).is_some() => return Qualification::Field,
            _ => return Qualification::Bare,
        }
        if self.symbol(i + 3) == Some("(") {
            return Qualification::Call;
        }
        let view = match self.symbol(i.wrapping_sub(1)) {
            Some("{" | "}" | ")" | "]") => true,
            None if i > 0 => !self.starts_expression(i),
            _ => false,
        };
        if type_annotation || view {
            Qualification::ViewOrType
        } else {
            Qualification::Field
        }
    }
    fn pure_calls(&self, source: &str) -> HashSet<usize> {
        let mut calls = HashSet::new();
        if (1..self.pieces.len()).any(|i| {
            matches!(self.word(i), Some("emit" | "send")) && self.word(i - 1) == Some("func")
        }) && let Ok(file) = loom_compiler::parse(source)
        {
            let functions: HashSet<_> = file.functions.iter().map(|f| &f.name).collect();
            for f in &file.functions {
                if let loom_compiler::syntax::Expr::Call(name, _, loc) = f.body.as_ref()
                    && functions.contains(name)
                {
                    calls.insert(loc.offset as usize);
                }
            }
        }
        calls
    }
    fn run(mut self, source: &str) -> Names {
        self.pair();
        let pure_calls = self.pure_calls(source);
        let mut bodies = HashSet::new();
        let mut aliases = HashSet::new();
        let mut view_body = None;
        let mut action_end = 0;
        enum Inputs {
            Modifier(&'static [&'static str], bool),
            Handler(Vec<usize>),
        }
        let mut events = Vec::new();
        self.components = (1..self.pieces.len())
            .filter(|&i| self.word(i - 1) == Some("component"))
            .filter_map(|i| self.word(i).map(str::to_owned))
            .collect();
        for i in 0..self.pieces.len() {
            while self.blocks.last().is_some_and(|b| b.1 < i) {
                self.blocks.pop();
            }
            if self.symbol(i) == Some("{") {
                let close = self.close(i);
                if i >= action_end
                    && Some(i) != view_body
                    && (bodies.contains(&i) || self.action_block(i, &aliases))
                {
                    action_end = close;
                    if let Some((inputs, drag)) = self.event_inputs(i) {
                        events.push((i..close + 1, Inputs::Modifier(inputs, drag)));
                    }
                }
                self.blocks.push((i, close));
                let found = self.row(i + 1);
                let at = found.last().unwrap_or(&i) + 1;
                if self.word(at) == Some("in") && self.depth[at] == self.depth[i] + 1 {
                    self.scoped(found, Kind::Parameter, i, close)
                }
                continue;
            }
            if i > 0 && self.symbol(i) == Some("=>") {
                let open = self.partners[i - 1].filter(|_| self.symbol(i - 1) == Some(")"));
                let found = open.map_or_else(|| vec![i - 1], |j| self.arguments(j));
                self.scoped(
                    found,
                    Kind::Parameter,
                    open.unwrap_or(i - 1),
                    self.ends[i].saturating_sub(1),
                );
                continue;
            }
            if let Some(s) = self.symbol(i.wrapping_sub(1))
                && !matches!(s, "{" | "}" | ")" | "]")
                && (matches!(s, "." | "?.") || self.pieces[i - 1].line == self.pieces[i].line)
            {
                continue;
            }
            if self.word(i.wrapping_sub(1)) == Some("in") && self.grammar.contains(&(i - 1)) {
                continue;
            }
            match self.word(i) {
                Some("import") if self.symbol(i.wrapping_sub(1)) != Some("(") => {
                    let j = if self.string(i + 1).is_some() {
                        i + 1
                    } else if self.word(i + 1).is_some()
                        && self.word(i + 2) == Some("from")
                        && self.string(i + 3).is_some()
                    {
                        i + 3
                    } else {
                        self.grammar.insert(i + 1);
                        self.libraries.extend(self.word(i + 1).map(str::to_owned));
                        continue;
                    };
                    self.grammar.extend(i..j);
                    self.names.imports.push(Import {
                        path: self.string(j).unwrap().into(),
                        alias: (j != i + 1).then(|| self.word(i + 1).unwrap().into()),
                        range: self.pieces[j].range.clone(),
                    });
                    if j != i + 1 {
                        aliases.insert(canonical(self.word(i + 1).unwrap()).into_owned());
                        self.declare(
                            i + 1,
                            Kind::Import,
                            self.pieces[i].range.start..self.pieces[j].range.end,
                            None,
                        )
                    }
                }
                Some("emit" | "send")
                    if i < action_end
                        && self.event_statement(i)
                        && !pure_calls.contains(&self.pieces[i].range.start) =>
                {
                    self.grammar.insert(i);
                }
                Some("title") if self.depth[i] == 0 && self.string(i + 1).is_some() => {
                    self.grammar.insert(i);
                }
                Some("meta" | "from") if self.depth[i] == 0 && self.word(i + 1).is_some() => {
                    self.grammar.extend([i, i + 1]);
                }
                Some("if") if i >= action_end => {
                    view_body = Some(self.after(i + 1, self.pieces.len() - 1));
                }
                Some("for" | "ForEach") => {
                    let found = self.row(i + 1);
                    let at = found.last().unwrap_or(&i) + 1;
                    if self.word(at) == Some("in")
                        && let [item, index @ ..] = found.as_slice()
                    {
                        self.grammar.extend([i, at]);
                        let last = self.pieces.len() - 1;
                        let start = self.after(at + 1, last);
                        let mut open = start;
                        if matches!(self.word(start), Some("key" | "id")) {
                            open = self.after(start + 1, last)
                        }
                        if self.symbol(open) != Some("{") {
                            continue;
                        }
                        self.grammar.insert(start);
                        view_body = Some(open);
                        let close = self.close(open);
                        let end = self.loop_end(*item, close);
                        self.scoped(vec![*item], Kind::Local, start, end);
                        self.scoped(index.to_vec(), Kind::Local, start, close)
                    }
                }
                Some("catch") if self.word(i + 1).is_some() && self.symbol(i + 2) == Some("{") => {
                    self.scoped(vec![i + 1], Kind::Local, i, self.close(i + 2))
                }
                Some("slot") if self.word(i + 1).is_some() => {
                    self.grammar.extend([i, i + 1]);
                    if self.symbol(i + 2) != Some("(") || !self.fills_slot() {
                        continue;
                    }
                    let next = self.close(i + 2) + 1;
                    if self.symbol(next) == Some("{") {
                        self.scoped(self.arguments(i + 2), Kind::Parameter, i, self.close(next))
                    }
                }
                Some(w) if self.word(i + 1).is_some() => {
                    let Some(kind) = Kind::keyword(w) else {
                        continue;
                    };
                    let nests = matches!(
                        kind,
                        Kind::State | Kind::Constant | Kind::Component | Kind::Function
                    );
                    if self.depth[i] > 0 && !nests {
                        continue;
                    }
                    let parameters_name = i + 1;
                    let mut parameters = Vec::new();
                    let mut handler_body = None;
                    let mut generics = Vec::new();
                    let last = match kind {
                        Kind::Component | Kind::Function | Kind::Handler => {
                            let mut at = i + 2;
                            let limit = (self.pieces.len() - 1).min(i + 1024);
                            if self.symbol(at) == Some("<") {
                                if kind == Kind::Function {
                                    let found = self.row(at + 1);
                                    if let Some(&end) = found.last()
                                        && self.symbol(end + 1) == Some(">")
                                        && self.symbol(end + 2) == Some("(")
                                    {
                                        generics = found;
                                    }
                                }
                                while at < limit && self.symbol(at) != Some("(") {
                                    at += 1
                                }
                            }
                            if self.symbol(at) == Some("(") {
                                parameters = self.arguments(at);
                                at = self.close(at) + 1
                            }
                            if kind == Kind::Function && self.symbol(at) == Some("->") {
                                at = self.type_annotation(at + 1);
                            }
                            if kind == Kind::Handler && self.symbol(at) != Some("{") {
                                continue;
                            }
                            while at < limit
                                && !matches!(self.symbol(at), Some("{" | "="))
                                && self.pieces[at].line == self.pieces[at - 1].line
                            {
                                at += 1
                            }
                            match self.symbol(at) {
                                Some("{") => {
                                    if kind != Kind::Component {
                                        bodies.insert(at);
                                    }
                                    if kind == Kind::Handler {
                                        handler_body = Some(at);
                                    }
                                    self.close(at)
                                }
                                Some("=") => self.ends[at].saturating_sub(1),
                                _ => at.saturating_sub(1).max(i + 1),
                            }
                        }
                        Kind::Type | Kind::Enum => {
                            if self.symbol(i + 2) != Some("{") {
                                continue;
                            }
                            let last = self.close(i + 2);
                            self.fields.push(i + 2..last + 1);
                            last
                        }
                        _ => self.ends[i + 1].saturating_sub(1).max(i + 1),
                    };
                    let first = self.declaration_start(i, kind);
                    self.grammar.extend(first..=i);
                    let start = self.pieces[first].range.start;
                    let nested =
                        self.depth[i] > 0 && !matches!(kind, Kind::Component | Kind::Function);
                    let scope = nested.then(|| {
                        let end = self.blocks.last().map_or(self.pieces.len() - 1, |b| b.1);
                        let next = self.after(i + 3, last + 1);
                        let is_unfinished = (i + 3..next).any(|j| {
                            self.partners[j].is_none()
                                && matches!(self.symbol(j), Some("(" | "[" | "{"))
                        });
                        self.scope(if is_unfinished { i } else { next }, end)
                    });
                    self.declare(
                        i + 1,
                        if nested { Kind::Local } else { kind },
                        start..start.max(self.pieces[last].range.end),
                        scope,
                    );
                    if !generics.is_empty() {
                        self.scoped(generics, Kind::TypeParameter, i + 2, last);
                    }
                    if matches!(kind, Kind::State | Kind::Constant)
                        && self.symbol(i + 2) == Some(":")
                    {
                        self.type_annotation(i + 3);
                    }
                    for &i in &parameters {
                        if matches!(kind, Kind::Component | Kind::Function) {
                            let name = self.pieces[parameters_name].range.start;
                            self.names
                                .parameters
                                .insert(self.pieces[i].range.start, name);
                        }
                        if self.symbol(i + 1) == Some(":") {
                            self.type_annotation(i + 2);
                        }
                        self.scoped(vec![i], Kind::Parameter, self.ends[i], last)
                    }
                    if let Some(open) = handler_body
                        && !parameters.is_empty()
                    {
                        events.push((open..last + 1, Inputs::Handler(parameters)));
                    }
                }
                _ => {}
            }
        }
        self.names.declarations.sort_by_key(|d| d.range.start);
        for (i, d) in self.names.declarations.iter().enumerate() {
            self.names
                .indices
                .entry(canonical(&d.name).into_owned())
                .or_default()
                .push(i, d)
        }
        let mut events = events.into_iter().peekable();
        let mut field = 0;
        for i in 0..self.pieces.len() {
            while self.fields.get(field).is_some_and(|f| f.end <= i) {
                field += 1
            }
            if events.peek().is_some_and(|(span, ..)| i >= span.end) {
                events.next();
            }
            let Some(word) = self.word(i) else { continue };
            let range = self.pieces[i].range.clone();
            let prev = self.symbol(i.wrapping_sub(1));
            let in_fields = self.fields.get(field).is_some_and(|r| r.contains(&i));
            let mut annotation = if in_fields {
                Some(Annotation::Declared)
            } else {
                self.type_annotations.get(&i).copied()
            };
            let type_annotation = annotation.is_some();
            let decode = word == "jsonDecode" && self.symbol(i + 1) == Some("(");
            let method = decode && prev == Some(".") && self.decode_method(i, &aliases);
            let mut owner = None;
            if !self.declared.contains(&range.start) {
                if self.grammar.contains(&i) {
                    if matches!(word, "emit" | "send")
                        && let Some(event) = self.event(i + 2)
                    {
                        self.names.references.push(event);
                    }
                    continue;
                }
                if self.calls_library(i, word) {
                    continue;
                }
                if in_fields && !matches!(prev, Some(":" | "[" | "(" | ".")) {
                    continue;
                }
                if !type_annotation
                    && self.symbol(i + 1) == Some(":")
                    && matches!(prev, Some("(" | "," | "{" | "["))
                {
                    if matches!(prev, Some("(" | ","))
                        && let Some(callee) = self.callee(i)
                    {
                        self.names.labels.push((
                            self.pieces[callee].range.start,
                            Reference {
                                name: word.into(),
                                range,
                                owner: None,
                                qualification: Qualification::Bare,
                                next: Some(":"),
                                annotation: None,
                            },
                        ));
                    }
                    continue;
                }
                if !method && matches!(prev, Some("." | "?.")) {
                    if prev != Some(".")
                        || matches!(self.symbol(i.wrapping_sub(3)), Some("." | "?."))
                    {
                        continue;
                    }
                    let Some(base) = self.names.references.last() else {
                        continue;
                    };
                    if (i < 2 || base.range != self.pieces[i - 2].range)
                        && !(annotation == Some(Annotation::Declared)
                            && base.qualification == Qualification::ViewOrType
                            && base.annotation.is_some())
                    {
                        continue;
                    }
                    owner = Some(base.name.clone())
                }
            }
            let (mut qualification, next) = if annotation == Some(Annotation::DecodeOwner) {
                (Qualification::ViewOrType, Some("."))
            } else {
                (
                    self.qualification(i, type_annotation),
                    self.after_name(i, owner.is_some()),
                )
            };
            if let Some((span, inputs)) = events.peek()
                && span.contains(&i)
                && match inputs {
                    Inputs::Modifier(names, drag) => {
                        names.contains(&word) || *drag && word == "action"
                    }
                    Inputs::Handler(args) => {
                        !type_annotation
                            && self.writes(i)
                            && args
                                .iter()
                                .any(|&p| self.word(p).is_some_and(|s| equal(s, word)))
                    }
                }
                && owner.is_none()
                && annotation != Some(Annotation::Declared)
                && next != Some("(")
                && !(qualification == Qualification::Call
                    && aliases.contains(canonical(word).as_ref()))
                && !self
                    .names
                    .local_in(word, self.pieces[span.start].range.start, range.start)
            {
                if type_annotation {
                    annotation = Some(Annotation::DecodeInput);
                } else if matches!(inputs, Inputs::Handler(_))
                    || self.writes(i)
                    || prev == Some("$")
                {
                    qualification = Qualification::EventTarget;
                } else {
                    continue;
                }
            }
            let reference = Reference {
                name: word.into(),
                range,
                owner,
                qualification,
                next,
                annotation,
            };
            if decode && reference.owner.is_none() && self.names.resolve(&reference).is_none() {
                self.decode_type(i + 1, method);
            }
            self.names.references.push(reference);
        }
        self.names
    }
}

// The scanner emits disjoint token ranges in source order. The cursor
// immediately after a token still belongs to it.
fn at_offset<T>(items: &[T], offset: usize, range: impl Fn(&T) -> &Range<usize>) -> Option<&T> {
    let at = items.partition_point(|item| range(item).end < offset);
    items.get(at).filter(|item| range(item).start <= offset)
}

impl Names {
    pub fn new(source: &str) -> Self {
        Scan::new(source).run(source)
    }
    pub fn at(&self, offset: usize) -> Option<&Reference> {
        at_offset(&self.references, offset, |r| &r.range)
    }
    pub(super) fn label_at(&self, offset: usize) -> Option<&(usize, Reference)> {
        at_offset(&self.labels, offset, |(_, label)| &label.range)
    }
    pub(super) fn import_at(&self, offset: usize) -> Option<&Import> {
        at_offset(&self.imports, offset, |i| &i.range)
    }
    pub(super) fn call_at(&self, start: usize) -> Option<&Reference> {
        let at = self.references.partition_point(|r| r.range.start < start);
        self.references.get(at).filter(|r| r.range.start == start)
    }
    pub(super) fn parameter(&self, owner: &Declaration, name: &str) -> Option<&Declaration> {
        let indices = &self.indices.get(canonical(name).as_ref())?.scoped;
        let at = indices
            .partition_point(|&(i, _)| self.declarations[i].range.start <= owner.range.start);
        indices[at..]
            .iter()
            .map(|&(i, _)| &self.declarations[i])
            .find(|d| self.parameters.get(&d.range.start) == Some(&owner.range.start))
    }
    pub(super) fn references_in_scope(&self, binding: &Declaration) -> &[Reference] {
        let end = binding.scope.end.max(binding.range.end);
        // The declaration can come before its scope, as in "let x = x".
        let start = self
            .references
            .partition_point(|r| r.range.start < binding.range.start);
        let rest = &self.references[start..];
        &rest[..rest.partition_point(|r| r.range.start < end)]
    }
    pub(super) fn named(&self, name: &str) -> impl Iterator<Item = &Declaration> {
        self.indices
            .get(canonical(name).as_ref())
            .into_iter()
            .flat_map(|b| b.ordered(&b.scoped))
            .map(|i| &self.declarations[i])
    }
    pub(super) fn exported(&self, r: &Reference) -> Option<&Declaration> {
        self.named(&r.name).find(|d| {
            d.depth == 0 && !matches!(d.kind, Kind::Handler | Kind::Import) && r.accepts(d.kind)
        })
    }
    pub(super) fn exported_for(
        &self,
        r: &Reference,
        type_annotation: bool,
    ) -> Option<&Declaration> {
        let mut declarations = self.named(&r.name).filter(|d| d.depth == 0);
        if type_annotation {
            return declarations.find(|d| matches!(d.kind, Kind::Type | Kind::Enum));
        }
        let is_call = r.next == Some("(");
        declarations
            .find(|d| {
                if is_call {
                    matches!(d.kind, Kind::Function | Kind::Component)
                } else {
                    matches!(d.kind, Kind::State | Kind::Constant)
                }
            })
            .or_else(|| self.exported(r))
    }
    fn local_in(&self, word: &str, start: usize, at: usize) -> bool {
        let Some(bindings) = self.indices.get(canonical(word).as_ref()) else {
            return false;
        };
        let to = bindings
            .scoped
            .partition_point(|&(i, _)| self.declarations[i].range.start <= at);
        bindings.scoped[..to]
            .iter()
            .rev()
            .map(|&(i, _)| &self.declarations[i])
            .take_while(|d| d.range.start > start)
            .any(|d| d.range.start == at || d.scope.contains(&at))
    }
    pub fn resolve(&self, r: &Reference) -> Option<&Declaration> {
        self.binding(r, r.annotation.is_some())
    }
    pub(super) fn binding(&self, r: &Reference, type_annotation: bool) -> Option<&Declaration> {
        if r.qualification == Qualification::Event {
            return self.named(&r.name).find(|d| d.kind == Kind::Handler);
        }
        if r.qualification == Qualification::EventTarget {
            return self.named(&r.name).find(|d| d.kind == Kind::State);
        }
        if r.owner.is_some() {
            return None;
        }
        let is_call = r.next == Some("(");
        let is_built_in = || features::find(features::Kind::Function, &r.name).is_some();
        let fits = |d: &Declaration| match d.kind {
            Kind::Handler => false,
            Kind::TypeParameter => type_annotation,
            Kind::Import => r.next == Some("."),
            Kind::Type | Kind::Enum => true,
            _ if type_annotation => false,
            Kind::State | Kind::Constant => !is_call,
            Kind::Parameter | Kind::Local => !is_call || d.is_closure || !is_built_in(),
            _ => true,
        };
        let rank = |d: &Declaration| {
            let is_function = matches!(d.kind, Kind::Function | Kind::Component);
            let is_behind = if is_call {
                !is_function && !d.is_closure
            } else {
                is_function || !type_annotation && matches!(d.kind, Kind::Type | Kind::Enum)
            };
            (
                type_annotation && d.kind != Kind::TypeParameter,
                is_behind,
                d.scope.len(),
            )
        };
        let mut best: Option<&Declaration> = None;
        for d in self
            .indices
            .get(canonical(&r.name).as_ref())?
            .candidates(&self.declarations, r.range.start)
            .map(|i| &self.declarations[i])
        {
            if d.range == r.range {
                return Some(d);
            }
            if !fits(d)
                || !r.accepts(d.kind)
                || !d.scope.contains(&r.range.start)
                || d.depth != 0 && d.range.start > r.range.start
                || d.kind == Kind::Local
                    && self
                        .excluded_moves
                        .get(&d.range.start)
                        .is_some_and(|s| s.contains(&r.range.start))
            {
                continue;
            }
            if best.is_none_or(|b| {
                rank(d) < rank(b)
                    || rank(d) == rank(b) && d.depth > 0 && d.range.start > b.range.start
            }) {
                best = Some(d)
            }
        }
        best
    }
}

#[test]
fn scoped_candidates_preserve_the_full_scan_for_shadowed_names() {
    let source = r#"func before() { let title = title; return title }
state title = "🙂"
func show(title) {
    if true { let title = title; return title }
    return title
}
func after() { let title = title; return title }
Text(title)"#;
    let mut names = Names::new(source);
    let bindings = &names.indices["title"];
    let last = names.references.last().unwrap().range.start;
    assert_eq!(bindings.candidates(&names.declarations, last).count(), 1);
    assert!(bindings.scoped.len() >= 4);
    let resolve = |names: &Names| {
        names
            .references
            .iter()
            .map(|r| names.resolve(r).map(|d| d.range.clone()))
            .collect::<Vec<_>>()
    };
    let indexed = resolve(&names);
    // Disable pruning without changing the declarations or the resolver's ranking.
    names.indices.clear();
    for (i, d) in names.declarations.iter().enumerate() {
        let key = canonical(&d.name).into_owned();
        names.indices.entry(key).or_default().globals.push(i);
    }
    assert_eq!(indexed, resolve(&names));
}

#[test]
fn cursor_lookups_match_the_first_containing_token_including_its_end() {
    let source = r#"import cards from "./cards.loom"
import "./parts.loom"
state title = "🙂"
cards.Card(title: echo(title: title), note: "\(title) \(echo(title: title))")
Button("Go") { emit("open", title) }
cards.Card(title: "#;
    let names = Names::new(source);
    assert_eq!(names.imports.len(), 2);
    assert!(!names.labels.is_empty());
    for offset in 0..=source.encode_utf16().count() + 1 {
        let contains = |r: &Range<usize>| r.start <= offset && offset <= r.end;
        assert_eq!(
            names.at(offset).map(|r| &r.range),
            names
                .references
                .iter()
                .map(|r| &r.range)
                .find(|r| contains(r))
        );
        assert_eq!(
            names.label_at(offset).map(|(_, r)| &r.range),
            names
                .labels
                .iter()
                .map(|(_, r)| &r.range)
                .find(|r| contains(r))
        );
        assert_eq!(
            names.import_at(offset).map(|i| &i.range),
            names.imports.iter().map(|i| &i.range).find(|r| contains(r))
        );
    }
}
