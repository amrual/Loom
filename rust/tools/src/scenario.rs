use loom_compiler::{Document, Lexer, Parser, TokenKind, libraries::Libraries, syntax::Expr};
use loom_compiler::{Record, Value, fixture, json, language::Fields};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Scenario {
    pub state: BTreeMap<String, Value>,
    pub update: BTreeMap<String, Value>,
    pub libraries: BTreeMap<String, Value>,
    pub strings: BTreeMap<String, Value>,
    pub actions: Vec<Value>,
    pub theme: Option<String>,
    pub direction: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

pub fn profile_change<'a>(mut slots: impl Iterator<Item = (&'a str, &'a Value)>) -> Option<(String, Value)> {
    slots.find_map(|(name, value)| {
        let changed = match value {
            Value::Bool(value) => Value::Bool(!value),
            Value::String(text) => Value::string(&format!("{text} …")),
            Value::Int(value) => Value::Int(value.checked_add(1)?),
            Value::Double(value) if value.is_finite() => {
                let next = value + 1.0;
                let next = if next.is_finite() && next != *value {
                    next
                } else {
                    value / 2.0
                };
                Value::Double(next)
            }
            _ => return None,
        };
        Some((name.to_owned(), changed))
    })
}

#[cfg(test)]
mod profile_change_tests {
    use super::*;

    #[test]
    fn profiling_changes_finite_double_state() {
        for value in [0.0, 0.5, -1.0, f64::MAX, -f64::MAX] {
            let original = Value::Double(value);
            let (name, changed) = profile_change([("amount", &original)].into_iter()).unwrap();
            let Value::Double(changed) = changed else { panic!("expected double") };
            assert_eq!(name, "amount");
            assert!(changed.is_finite() && changed != value);
        }
        let invalid = Value::Double(f64::NAN);
        assert!(profile_change([("invalid", &invalid)].into_iter()).is_none());
    }
}

pub fn profile_scroll(at_end: bool) -> [f64; 8] {
    [if at_end { -37. } else { 37. }; 8]
}

fn merge(old: &mut Value, new: &Value) {
    if let (Value::Record(a), Value::Record(b)) = (&mut *old, new) {
        for (key, value) in b.iter() {
            let mut target = a.get(key).cloned().unwrap_or_default();
            merge(&mut target, value);
            a.set(key, target)
        }
    } else {
        *old = new.clone()
    }
}

fn merge_slots(fields: &mut BTreeMap<String, Value>, additions: &Record) {
    let mut inherited = BTreeMap::new();
    if !fields.is_empty()
        && (fields.keys().any(|name| !name.is_ascii())
            || additions.iter().any(|(name, _)| !name.is_ascii()))
    {
        for name in fields.keys() {
            inherited.insert(loom_strings::canonical(name).into_owned(), name.clone());
        }
    }
    for (name, value) in additions.iter() {
        let key = inherited
            .remove(loom_strings::canonical(name).as_ref())
            .unwrap_or_else(|| name.to_string());
        merge(fields.entry(key).or_default(), value)
    }
}

fn validate_slots<'a>(
    names: impl Iterator<Item = &'a str>,
    has_slot: &impl Fn(&str) -> bool,
) -> Result<(), String> {
    if let Some(slot) = names.filter(|name| !has_slot(name)).min() {
        return Err(format!("unknown scenario state slot {slot}"));
    }
    Ok(())
}

fn action(v: &Value, has_slot: &impl Fn(&str) -> bool) -> Result<(), String> {
    let options = || {
        let mut names = fixture::COMMANDS[1..].to_vec();
        names.sort();
        names.join(", ")
    };
    let Some((key, value)) = v
        .as_record()
        .filter(|r| r.len() == 1)
        .and_then(|r| r.iter().next())
    else {
        return Err(format!(
            r#"each scenario action is one command, such as {{"tap": "id"}}, {{"key": "down"}} or {{"handle": {{"name": "move", "args": [2, 5]}}}}; actions: {}"#,
            options()
        ));
    };
    let key = key.as_ref();
    if !fixture::COMMANDS[1..].contains(&key) {
        return Err(format!(
            "unknown scenario action {key}; actions: {}",
            options()
        ));
    }
    let single = || match value.as_list() {
        Some([argument]) => Some(argument),
        Some(_) => None,
        None => Some(value),
    };
    let valid = match key {
        "set" => match value.as_record() {
            Some(fields) => {
                if fields.is_empty() {
                    return Err("set needs at least one state slot".into());
                }
                let names = fields.iter().map(|(name, _)| name.as_ref());
                return validate_slots(names, has_slot);
            }
            None => false,
        },
        "handle" => {
            value.as_str().is_some()
                || value.string("name").is_some()
                    && value.as_record().is_some_and(|r| {
                        r.iter().all(|(k, _)| matches!(k.as_ref(), "name" | "args"))
                    })
                    && (!value.contains("args") || value.field("args").as_list().is_some())
        }
        "tap" | "focus" | "key" | "menu" => value.as_str().is_some(),
        "type" | "swipe" => value.as_list().is_some_and(|a| {
            a.len() == 2 && a[0].as_str().is_some() && a[1].as_str().is_some()
        }),
        "select" => value.as_list().is_some_and(|a| {
            a.len() == 2 && a[0].as_str().is_some() && a[1].as_finite_double().is_some()
        }),
        "move" => value.as_list().is_some_and(|a| {
            a.len() == 2
                && a[0].as_str().is_some()
                && a[1]
                    .as_finite_double()
                    .is_some_and(|index| index.fract() == 0. && index.abs() < 1e9)
        }),
        "scroll" | "advance" => single().and_then(Value::as_finite_double).is_some(),
        "expectCall" | "expectEvent" => single().and_then(Value::as_str).is_some(),
        "expect" => {
            if let Some(source) = value.as_str() {
                expression(source)?;
            }
            single().is_some()
        }
        _ => true,
    };
    if valid {
        return Ok(());
    }
    let form = match key {
        "set" => r#"{"set": {"slot": value}}"#.into(),
        "handle" => r#"{"handle": "name"} or {"handle": {"name": "name", "args": […]}}"#.into(),
        "type" => r#"{"type": ["id", "text"]}"#.into(),
        "swipe" => r#"{"swipe": ["row-id", "option-id"]}"#.into(),
        "select" => r#"{"select": ["id", 1]}"#.into(),
        "move" => r#"{"move": ["row-id", 2]}"#.into(),
        "scroll" => r#"{"scroll": 180}"#.into(),
        "advance" => r#"{"advance": 25}"#.into(),
        "expect" => r#"{"expect": true}"#.into(),
        "expectCall" => r#"{"expectCall": "lib.fn"}"#.into(),
        "expectEvent" => r#"{"expectEvent": "name"}"#.into(),
        _ => format!(r#"{{"{key}": "id"}}"#),
    };
    Err(format!(
        "scenario action {key} has the wrong form; write {form}"
    ))
}

pub fn expression(source: &str) -> Result<Expr, String> {
    let tokens = Lexer::new(source, 0, 1)
        .tokens()
        .map_err(|e| e.to_string())?;
    let places: Vec<_> = tokens
        .iter()
        .take_while(|token| token.kind != TokenKind::Eof)
        .map(|token| token.loc)
        .collect();
    let mut parser = Parser::new(tokens, false);
    let expr = parser.expr().map_err(|e| e.to_string())?;
    if let Some(at) = places.get(parser.place()) {
        return Err(format!(
            "{}:{}: unexpected token after test expression",
            at.line, at.column
        ));
    }
    Ok(expr)
}

fn response(name: &str, v: &Value, sequence: bool) -> Result<(), String> {
    let Some(fields) = v.as_record() else {
        return Ok(());
    };
    if let Some(items) = fields.get("sequence") {
        let replies = items
            .as_list()
            .filter(|_| sequence && fields.len() == 1)
            .ok_or_else(|| format!("{name}: sequence must be a list of responses"))?;
        for reply in replies {
            response(name, reply, false)?
        }
        return Ok(());
    }
    let delay = |item: &Value| {
        if item.contains("delayMs")
            && !item
                .field("delayMs")
                .as_double()
                .is_some_and(|d| (0.0..=3600000.).contains(&d))
        {
            return Err(format!("{name}: delayMs is out of range"));
        }
        Ok(())
    };
    delay(v)?;
    for key in ["reply", "replies", "publish"] {
        let Some(items) = fields.get(key) else {
            continue;
        };
        let items = if key == "reply" {
            std::slice::from_ref(items)
        } else {
            items
                .as_list()
                .ok_or_else(|| format!("{name}: {key} must be a list of records"))?
        };
        if items.iter().any(|v| v.as_record().is_none()) {
            return Err(format!("{name}: {key} must be records"));
        }
        for item in items {
            if key == "publish" {
                if !item.contains("value") {
                    return Err(format!("{name}: publication requires a value"));
                }
            } else {
                if item.string("handler").is_none_or(str::is_empty) {
                    return Err(format!("{name}: reply requires a handler"));
                }
                if item.contains("args") && item.field("args").as_list().is_none() {
                    return Err(format!("{name}: reply args must be a list"));
                }
            }
            delay(item)?
        }
    }
    Ok(())
}

pub(crate) fn state_slot(doc: &Document, name: &str) -> Option<usize> {
    doc.state
        .iter()
        .position(|slot| loom_strings::equal(&slot.name, name))
}

const SETTINGS: [&str; 5] = ["actions", "theme", "direction", "width", "height"];

fn check_field(name: &str) -> Result<(), String> {
    if matches!(name, "state" | "update" | "libraries" | "strings") || SETTINGS.contains(&name) {
        Ok(())
    } else {
        Err(format!("unknown scenario field {name}"))
    }
}

enum Arguments {
    Named,
    Record,
    Library,
    Single,
}

fn arguments(step: &fixture::Step, first: Option<&Value>) -> Result<Arguments, &'static str> {
    let args = &step.arguments;
    let (can_be_record, can_be_string) = match (first, args.first()) {
        (Some(v), _) | (_, Some((_, Expr::Literal(v)))) => {
            (v.as_record().is_some(), v.as_str().is_some())
        }
        (_, Some((_, Expr::Record(_)))) => (true, false),
        (_, Some((_, Expr::EnumCase(_) | Expr::Interpolation(_)))) => (false, true),
        (_, Some((_, Expr::List(_) | Expr::Unary(..)))) => (false, false),
        _ => (true, true),
    };
    match step.name.as_str() {
        "state" | "update" | "strings" => {
            if matches!(args.as_slice(), [(None, _)]) && can_be_record {
                Ok(Arguments::Record)
            } else if !args.is_empty() && args.iter().all(|(key, _)| key.is_some()) {
                Ok(Arguments::Named)
            } else {
                Err("expected named arguments or a record")
            }
        }
        "library" => {
            if args.len() == 2 && can_be_string {
                Ok(Arguments::Library)
            } else {
                Err("expected a library name and response")
            }
        }
        _ if args.len() == 1 => Ok(Arguments::Single),
        _ => Err("expected one argument"),
    }
}

fn check_step(step: &fixture::Step, seen: &mut [bool; SETTINGS.len()]) -> Result<(), String> {
    use fixture::expression::{Constant, compute, evaluate};

    if !matches!(arguments(step, None)?, Arguments::Single) {
        return Ok(());
    }
    let Some(i) = SETTINGS.iter().position(|&name| name == step.name) else {
        return check_field(&step.name);
    };
    // The last call wins, even when its value is still being typed.
    if std::mem::replace(&mut seen[i], true) {
        return Ok(());
    }
    let expr = &step.arguments[0].1;
    let literal = |e: &Expr| matches!(e, Expr::Literal(_) | Expr::EnumCase(_));
    match expr {
        Expr::Literal(_) | Expr::EnumCase(_) => {}
        Expr::Unary(_, v) if literal(v) => {}
        Expr::Binary(_, a, b) if literal(a) && literal(b) => {}
        _ => return Ok(()),
    }
    Scenario::default().apply_setting(&step.name, &evaluate(expr, &Constant, compute)?)
}

pub(crate) fn check_steps(block: &fixture::Block) -> Vec<(u32, String)> {
    let mut seen = [false; SETTINGS.len()];
    let mut errors = Vec::new();
    for step in block.steps.iter().rev() {
        if let Err(message) = check_step(step, &mut seen) {
            errors.push((step.line, message));
        }
    }
    errors.reverse();
    errors
}

impl Scenario {
    pub fn validate(&self, doc: &Document, registry: &Libraries) -> Result<(), String> {
        self.validate_names(
            |name| state_slot(doc, name).is_some(),
            |name| registry.function(name).is_some(),
        )
    }
    pub fn validate_names(
        &self,
        has_slot: impl Fn(&str) -> bool,
        has_function: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let names = self.state.keys().chain(self.update.keys());
        validate_slots(names.map(String::as_str), &has_slot)?;
        for item in &self.actions {
            action(item, &has_slot)?
        }
        for (name, v) in &self.libraries {
            if !has_function(name) {
                return Err(format!("unknown mocked library function {name}"));
            }
            response(name, v, true)?
        }
        Ok(())
    }
    pub fn apply(&mut self, input: &Record) -> Result<(), String> {
        for (k, _) in input.iter() {
            check_field(k)?;
        }
        for (key, fields) in [
            ("state", &mut self.state),
            ("update", &mut self.update),
            ("libraries", &mut self.libraries),
            ("strings", &mut self.strings),
        ] {
            let Some(value) = input.get(key) else {
                continue;
            };
            let additions = value
                .as_record()
                .ok_or_else(|| format!("{key} must be a record"))?;
            if matches!(key, "state" | "update") {
                merge_slots(fields, additions)
            } else {
                for (name, v) in additions.iter() {
                    fields.insert(name.to_string(), v.clone());
                }
            }
        }
        if self.strings.values().any(|v| v.as_str().is_none()) {
            return Err("strings must contain strings".into());
        }
        for key in SETTINGS {
            if let Some(v) = input.get(key) {
                self.apply_setting(key, v)?;
            }
        }
        Ok(())
    }

    fn apply_setting(&mut self, key: &str, v: &Value) -> Result<(), String> {
        let choice = |a: &str, b: &str| {
            v.as_str()
                .filter(|&s| s == a || s == b)
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} must be {a} or {b}"))
        };
        let size = || {
            v.as_double()
                .filter(|x| (1.0..=2048.).contains(x))
                .ok_or_else(|| format!("{key} must be between 1 and 2048"))
        };
        match key {
            "actions" => self.actions = v.as_list().ok_or("actions must be a list")?.to_vec(),
            "theme" => self.theme = Some(choice("light", "dark")?),
            "direction" => self.direction = Some(choice("ltr", "rtl")?),
            "width" => self.width = Some(size()?),
            "height" => self.height = Some(size()?),
            _ => return Err(format!("unknown scenario field {key}")),
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Scenarios(BTreeMap<String, Scenario>);

#[cfg(test)]
mod loading_tests {
    use super::*;

    #[test]
    fn loom_sidecars_use_the_supplied_reader() {
        let dir = std::env::temp_dir().join(format!("loom-mock-reader-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let screen = dir.join("screen.loom");
        std::fs::write(screen.with_extension("mock.loom"), "").unwrap();
        let result = Scenarios::load_if_present(
            &screen,
            |_| Err("reader refused".into()),
            |_| panic!("parser must not run"),
        );
        std::fs::remove_dir_all(dir).unwrap();
        assert!(result.unwrap_err().contains("reader refused"));
    }
}

impl Scenarios {
    pub(crate) fn build(
        input: &Record,
        mut variants: BTreeMap<String, Record>,
    ) -> Result<Self, String> {
        let mut base = Scenario::default();
        base.apply(input)?;
        if let Some(v) = variants.remove("default") {
            base.apply(&v)?
        }
        let mut out = BTreeMap::new();
        for (name, v) in variants {
            let mut s = base.clone();
            s.apply(&v)?;
            out.insert(name, s);
        }
        out.insert("default".into(), base);
        Ok(Self(out))
    }
    pub fn sidecars(screen: &Path) -> impl Iterator<Item = PathBuf> {
        ["mock.json", "mock.loom"].into_iter()
            .map(|extension| screen.with_extension(extension))
            .filter(|file| file.is_file())
    }

    pub fn load_if_present(
        screen: &Path,
        read: impl FnOnce(&Path) -> Result<Vec<u8>, String>,
        parse: impl FnOnce(&str) -> Result<Self, String>,
    ) -> Result<Option<Self>, String> {
        let mut files = Self::sidecars(screen);
        let Some(file) = files.next() else { return Ok(None) };
        if files.next().is_some() {
            return Err(format!(
                "use one mock file for {}",
                screen.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        Self::read(&file, read, parse).map(Some)
    }

    pub(crate) fn read(
        file: &Path,
        read: impl FnOnce(&Path) -> Result<Vec<u8>, String>,
        parse: impl FnOnce(&str) -> Result<Self, String>,
    ) -> Result<Self, String> {
        let loaded = read(file).and_then(|bytes| {
            if file.extension().is_some_and(|ext| ext == "json") {
                Self::json(&bytes)
            } else {
                let source = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                parse(source.trim_start_matches('\u{feff}'))
            }
        });
        loaded.map_err(|message| format!("{}: {message}", super::files::readable(&file.to_string_lossy())))
    }

    pub(crate) fn error_position<'a>(file: &Path, error: &'a str) -> Option<(u32, Option<u32>, &'a str)> {
        let named = format!("{}: ", super::files::readable(&file.to_string_lossy()));
        let message = error.strip_prefix(&named).unwrap_or(error);
        let (position, message) = message.strip_prefix("line ")?.split_once(": ")?;
        let (line, column) = match position.split_once(" column ") {
            Some((line, column)) => (line, Some(column.parse().ok()?)),
            None => (position, None),
        };
        Some((line.parse().ok()?, column, message))
    }

    pub fn json(bytes: &[u8]) -> Result<Self, String> {
        let Some(value) = json::read(bytes, 65536, 24, false) else {
            let (line, column) = loom_compiler::json::error_position(bytes, 65536, 24);
            return Err(format!("line {line} column {column}: Invalid JSON"));
        };
        Self::from_value(value)
    }
    pub fn from_value(input: Value) -> Result<Self, String> {
        let Value::Record(mut base) = input else {
            return Err("expected a scenario object".into());
        };
        let mut variants = BTreeMap::new();
        if let Some(v) = base.get("scenarios") {
            let error = "scenarios must be named objects";
            for (name, fields) in v.as_record().ok_or(error)?.iter() {
                variants.insert(name.to_string(), fields.as_record().ok_or(error)?.clone());
            }
            base.remove("scenarios")
        }
        Self::build(&base, variants)
    }
    pub fn parse(
        source: &str,
        constant: impl Fn(&Expr) -> Result<Value, String>,
    ) -> Result<Self, String> {
        let mut variants = BTreeMap::new();
        for block in fixture::parse(source, "scenario").map_err(|e| e.to_string())? {
            let mut fields = Record::empty();
            let mut libraries = Record::empty();
            for step in block.steps {
                let line = step.line;
                let mut args = step
                    .arguments
                    .iter()
                    .map(|(k, v)| Ok((k, constant(v)?)))
                    .collect::<Result<Vec<_>, String>>()?;
                let form = arguments(&step, args.first().map(|(_, v)| v))
                    .map_err(|message| format!("line {line}: {message}"))?;
                let additions = match form {
                    Arguments::Record => args[0].1.as_record().unwrap().clone(),
                    Arguments::Named => Record::from_pairs(
                        args.into_iter()
                            .map(|(k, v)| (k.as_deref().unwrap().into(), v)),
                    ),
                    Arguments::Library => {
                        let value = args.pop().unwrap().1;
                        libraries.set(args[0].1.as_str().unwrap(), value);
                        continue;
                    }
                    Arguments::Single => {
                        fields.set(&step.name, args.pop().unwrap().1);
                        continue;
                    }
                };
                let previous = fields.get(&step.name).and_then(Value::as_record);
                let added =
                    previous.map_or_else(|| additions.clone(), |old| old.merging(&additions));
                fields.set(&step.name, Value::Record(added))
            }
            if !libraries.is_empty() {
                fields.set("libraries", Value::Record(libraries))
            }
            variants.insert(block.name, fields);
        }
        Self::build(&Record::empty(), variants)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once("default").chain(
            self.0
                .keys()
                .map(String::as_str)
                .filter(|&s| s != "default"),
        )
    }
    pub fn resolve(&self, name: &str) -> Result<&Scenario, String> {
        let scenario = self.0.get(name).or_else(|| {
            self.0
                .iter()
                .find_map(|(key, value)| loom_strings::equal(key, name).then_some(value))
        });
        scenario.ok_or_else(|| {
            format!(
                "unknown scenario {name}. Available: {}",
                self.names().collect::<Vec<_>>().join(", ")
            )
        })
    }
    pub fn validate(&self, doc: &Document, libraries: &Libraries) -> Result<(), String> {
        for name in self.names() {
            self.0[name]
                .validate(doc, libraries)
                .map_err(|e| format!("{name}: {e}"))?
        }
        Ok(())
    }
}
