use crate::CompileError;
use crate::lexer::{Lexer, Token, TokenKind};

struct Page<'a> {
    source: &'a str,
    previous: &'a str,
    tokens: Vec<Token>,
    at: usize,
}

fn byte_at(text: &str, utf16: u64) -> usize {
    let mut seen = 0;
    for (index, c) in text.char_indices() {
        if seen >= utf16 {
            return index;
        }
        seen += c.len_utf16() as u64;
    }
    text.len()
}

impl Page<'_> {
    fn word(&self, index: usize) -> Option<&str> {
        match &self.tokens.get(index)?.kind {
            TokenKind::Ident(word) => Some(word),
            _ => None,
        }
    }

    fn sign(&self, index: usize) -> Option<&'static str> {
        match self.tokens.get(index)?.kind {
            TokenKind::Symbol(sign) => Some(sign),
            _ => None,
        }
    }

    fn on_line(&self, index: usize) -> bool {
        self.tokens.get(index).is_some_and(|token| token.loc.line == self.tokens[self.at].loc.line)
    }

    fn touches(&self, index: usize) -> bool {
        self.tokens.get(index + 1).is_some_and(|next| next.loc.offset == self.tokens[index].end)
    }

    fn text(&self, first: usize, last: usize) -> String {
        let start = byte_at(self.source, self.tokens[first].loc.offset);
        let end = byte_at(self.source, self.tokens[last].end).max(start);
        self.source[start..end].to_owned()
    }

    fn assigned(&self, sign: usize) -> Option<String> {
        let last = sign.checked_sub(1)?;
        let mut first = last;
        loop {
            while self.sign(first) == Some("]") {
                let mut depth = 0usize;
                first = (0..=first).rev().find(|&i| {
                    match self.sign(i) {
                        Some("]") => depth += 1,
                        Some("[") => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })?;
                first = first.checked_sub(1)?;
            }
            self.word(first)?;
            if first < 2 || self.sign(first - 1) != Some(".") {
                break;
            }
            first -= 2;
        }
        let follows = first.checked_sub(1).filter(|&before| self.on_line(before));
        let starts = follows.is_none_or(|before| match &self.tokens[before].kind {
            TokenKind::Symbol(sign) => matches!(*sign, "{" | "}" | ")" | ";"),
            TokenKind::Ident(word) => word == "in",
            _ => false,
        });
        (starts && self.on_line(first)).then(|| self.text(first, last))
    }

    fn assignment(&self) -> Option<String> {
        let at = self.at;
        if let Some(sign @ ("/" | "%" | "??")) = self.sign(at)
            && self.sign(at + 1) == Some("=")
            && self.touches(at)
        {
            let target = self.assigned(at)?;
            let mut last = at + 2;
            while self.sign(last + 1) == Some(".") && self.word(last + 2).is_some() {
                last += 2;
            }
            let single = matches!(self.tokens.get(at + 2)?.kind, TokenKind::Ident(_) | TokenKind::Number(..))
                && self.on_line(last)
                && (!self.on_line(last + 1) || self.sign(last + 1) == Some("}"));
            let value = if single { self.text(at + 2, last) } else { "(...)".into() };
            return Some(format!("there is no {sign}=: write {target} = {target} {sign} {value}"));
        }
        let sign = self.sign(at).filter(|sign| matches!(*sign, "+" | "*"))?;
        let equals = at.checked_sub(1).filter(|&equals| self.sign(equals) == Some("=") && self.touches(equals))?;
        self.assigned(equals)?;
        Some(format!("write {sign}= instead of ={sign}"))
    }

    fn comma(&self) -> Option<String> {
        let last = self.at.checked_sub(1)?;
        let unfinished = matches!(self.sign(last), Some("," | "." | ":")) || matches!(self.word(last), Some("let" | "var" | "for"));
        if self.sign(self.at) != Some(",") || unfinished {
            return None;
        }
        let open = self.opening()?;
        let declared = open.checked_sub(2).and_then(|i| self.word(i)).is_some_and(|word| matches!(word, "type" | "enum"));
        (self.sign(open) == Some("{") && open < last && !declared)
            .then(|| "a block takes no comma between its lines: remove this comma".into())
    }

    fn named(&self, name: &str) -> String {
        let declared = (1..self.tokens.len())
            .any(|i| self.word(i) == Some(name) && matches!(self.word(i - 1), Some("type" | "enum")));
        let known = crate::codegen::foreign_type(&name.to_lowercase()).filter(|_| !declared);
        known.unwrap_or(name).to_owned()
    }

    fn loom_type(&self, first: usize, depth: usize) -> Option<(String, usize)> {
        if depth > 8 {
            return None;
        }
        let mut next = first + 1;
        let mut written = if self.sign(first) == Some("[") {
            let (mut inner, mut end) = self.loom_type(next, depth + 1)?;
            if self.sign(end) == Some(":") {
                let (value, after) = self.loom_type(end + 1, depth + 1)?;
                inner = format!("{inner}: {value}");
                end = after;
            }
            next = end + 1;
            (self.sign(end) == Some("]")).then(|| format!("[{inner}]"))?
        } else if self.sign(next) == Some("<") {
            let mut inner = Vec::new();
            while matches!(self.sign(next), Some("<" | ",")) {
                let (argument, end) = self.loom_type(next + 1, depth + 1)?;
                inner.push(argument);
                next = end;
            }
            if !matches!(self.sign(next), Some(">" | ">=")) {
                return None;
            }
            next += 1;
            match (self.word(first)?.to_lowercase().as_str(), inner.as_slice()) {
                ("array" | "list", [item]) => format!("[{item}]"),
                ("dictionary" | "map" | "record", [key, value]) => format!("[{key}: {value}]"),
                ("optional", [value]) => format!("{}?", value.trim_end_matches('?')),
                _ => return None,
            }
        } else {
            self.named(self.word(first)?)
        };
        loop {
            match self.sign(next) {
                Some("[") if self.sign(next + 1) == Some("]") => {
                    written = format!("[{written}]");
                    next += 2;
                }
                Some("?") => {
                    written.push('?');
                    next += 1;
                }
                _ => return Some((written, next)),
            }
        }
    }

    fn declared_type(&self) -> Option<String> {
        let at = self.at;
        if !matches!(self.sign(at), Some("[" | "<")) {
            return None;
        }
        let colons = (0..at).rev().take_while(|&i| self.on_line(i)).filter(|&i| matches!(self.sign(i), Some(":" | "->")));
        let (first, written, end) = colons
            .filter_map(|colon| self.loom_type(colon + 1, 0).map(|(written, end)| (colon + 1, written, end)))
            .find(|(.., end)| *end > at)?;
        if !self.on_line(end - 1) {
            return None;
        }
        let foreign = self.text(first, end - 1);
        let foreign = foreign.trim_end_matches('=');
        Some(if self.sign(at) == Some("[") {
            format!("a list type has its brackets outside: write {written} instead of {foreign}")
        } else {
            format!("write {written} instead of {foreign}")
        })
    }

    fn opening(&self) -> Option<usize> {
        let mut depth = 0usize;
        (0..self.at).rev().find(|&i| {
            match self.sign(i) {
                Some(")" | "]" | "}") => depth += 1,
                Some("(" | "[" | "{") if depth > 0 => depth -= 1,
                Some("(" | "[" | "{") => return true,
                _ => {}
            }
            false
        })
    }

    fn comment(&self) -> Option<String> {
        let at = self.at;
        let starts = at.checked_sub(1).is_none_or(|before| !self.on_line(before));
        let dashes = self.sign(at) == Some("-") && self.sign(at + 1) == Some("-") && self.touches(at);
        let trailing = at.checked_sub(1).is_some_and(|i| matches!(self.sign(i), Some(")" | "}")) && !self.touches(i));
        ((starts || trailing) && dashes && !self.touches(at + 1)).then(|| "a comment starts with //, not --".into())
    }

    fn looped(&self, message: &str) -> Option<String> {
        let at = self.at;
        let body = (at..self.tokens.len()).find(|&i| match self.word(i) {
            Some("key" | "id") => self.sign(i - 1) != Some("."),
            _ => self.sign(i) == Some("{"),
        })?;
        let last = body.checked_sub(1).filter(|&last| last > at && self.on_line(last))?;
        let before = |name: &str| (0..at).rev().take_while(|&i| self.on_line(i)).find(|&i| self.word(i) == Some(name));
        if message == "expected 'in'" && self.word(at) == Some("of") {
            let (item, rows) = (self.text(before("for")?, at - 1), self.text(at + 1, last));
            return Some(format!("write {item} in {rows} instead of {item} of {rows}"));
        }
        if message != "expected '{'" {
            return None;
        }
        let first = before("in").filter(|&i| i + 1 < at)? + 1;
        before("for").filter(|&i| i < first)?;
        let (end, closed) = match (self.sign(at)?, self.sign(at + 1), self.sign(at + 2)) {
            ("...", ..) => (at + 1, true),
            (".", Some("."), Some("<")) => (at + 3, false),
            (".", Some("."), Some("=")) => (at + 3, true),
            (".", Some("."), _) => (at + 2, false),
            _ => return None,
        };
        if end > last {
            return None;
        }
        let (low, mut high) = (self.text(first, at - 1), self.text(end, last));
        if closed {
            high = match high.parse::<u32>().ok().and_then(|high| high.checked_add(1)) {
                Some(next) => next.to_string(),
                None => format!("{high} + 1"),
            };
        }
        let range = if low == "0" { format!("range({high})") } else { format!("range({low}, {high})") };
        Some(format!("write {range} instead of {}", self.text(first, last)))
    }

    fn result_type(&self) -> Option<String> {
        let at = self.at;
        if self.sign(at) != Some(":") || self.sign(at.checked_sub(1)?) != Some(")") {
            return None;
        }
        let (written, end) = self.loom_type(at + 1, 0)?;
        let named = self.on_line(end - 1) && !written.eq_ignore_ascii_case("void");
        named.then(|| format!("write -> {written} instead of {}", self.text(at, end - 1)))
    }

    fn type_field(&self, message: &str) -> Option<String> {
        let at = self.at;
        let before = at.checked_sub(1)?;
        if message == "expected '{'" {
            let named = self.sign(at) == Some("=") && self.sign(at + 1) == Some("{");
            let name = self.word(before).filter(|_| named && before > 0 && self.word(before - 1) == Some("type"))?;
            return Some(format!("a type takes no =: write type {name} {{ ... }}"));
        }
        let open = self.opening().filter(|&open| self.sign(open) == Some("{"))?;
        if open.checked_sub(2).and_then(|i| self.word(i)) != Some("type") {
            return None;
        }
        if message == "expected ',' or '}'" {
            let name = self.word(at)?;
            let before = &self.source[..byte_at(self.source, self.tokens[at].loc.offset)];
            let gap = before.rsplit('\n').next().unwrap_or(before);
            let gap = if gap.trim().is_empty() { self.previous } else { gap };
            let change = if gap.trim_end().ends_with(';') { "instead of ;".into() } else { format!("before {name}") };
            return Some(format!("a type has a comma between its fields: write , {change}"));
        }
        let optional = self.sign(at) == Some("?") && self.sign(at + 1) == Some(":");
        let name = self.word(before).filter(|_| message == "expected ':'" && optional)?;
        let (written, end) = self.loom_type(at + 2, 0)?;
        let written = written.trim_end_matches('?');
        let field = self.on_line(end - 1).then(|| self.text(before, end - 1))?;
        Some(format!("write {name}: {written}? instead of {field}"))
    }

    fn record(&self) -> Option<String> {
        let key = self.at + 1;
        let named = matches!(self.tokens.get(key)?.kind, TokenKind::Ident(_) | TokenKind::String(_));
        if self.sign(self.at) != Some("{") || !named || self.sign(key + 1) != Some(":") || !self.on_line(key + 1) {
            return None;
        }
        let key = self.text(key, key);
        Some(format!("a record has square brackets: write [{key}: ...] instead of {{ {key}: ... }}"))
    }

    fn label(&self) -> Option<String> {
        let at = self.at;
        let before = at.checked_sub(1)?;
        let name = self.word(before).filter(|_| self.sign(at) == Some("=") && self.on_line(before))?;
        let open = self.opening().filter(|&open| self.sign(open) == Some("("))?;
        let callee = open.checked_sub(1).filter(|&callee| self.touches(callee))?;
        let owner = callee.checked_sub(1);
        let modifier = owner.is_some_and(|i| self.sign(i) == Some("."));
        let declared = owner.is_some_and(|i| matches!(self.word(i), Some("component" | "func" | "action")));
        let view = self.word(callee)?.starts_with(char::is_uppercase);
        let value = (1..self.tokens.len())
            .any(|i| self.word(i) == Some(name) && matches!(self.word(i - 1), Some("state" | "let" | "var" | "for")));
        if !matches!(self.sign(before.checked_sub(1)?), Some("(" | ",")) || !(modifier || view) || declared || value {
            return None;
        }
        Some(format!("an argument has a colon after its name: write {name}: instead of {name} ="))
    }

    fn first_value(&self) -> Option<String> {
        let at = self.at;
        let literal = matches!(self.tokens.get(at)?.kind, TokenKind::Number(..) | TokenKind::String(_));
        let keyword = at.checked_sub(3).filter(|&i| literal && self.on_line(i) && self.sign(at - 1) == Some(":"))?;
        let word = self.word(keyword).filter(|word| matches!(*word, "state" | "let"))?;
        let (name, value) = (self.word(at - 2)?, self.text(at, at));
        Some(format!("a type follows : and a value follows =: write {word} {name} = {value}"))
    }
}

pub(super) fn foreign(source: &str, error: &CompileError) -> Option<String> {
    if !error.message.starts_with("expected ") {
        return None;
    }
    let tokens = Lexer::new(source, 0, 1).read_tokens(true).ok()?;
    let at = tokens.iter().position(|t| (t.loc.line, t.loc.column) == (error.line, error.column))?;
    let previous = if error.line > 1 {
        source.lines().nth((error.line as usize).checked_sub(2).unwrap_or_default())?
    } else {
        ""
    };
    let page = Page { source, previous, tokens, at };
    let message = error.message.as_str();
    let named = match message {
        "expected identifier" => page.comma().or_else(|| page.first_value()),
        "expected an expression" => page.record(),
        "expected '='" => page.result_type(),
        "expected ',' or ')'" => page.label(),
        _ => page.looped(message).or_else(|| page.type_field(message)),
    };
    page.comment().or_else(|| page.assignment()).or(named).or_else(|| page.declared_type())
}
