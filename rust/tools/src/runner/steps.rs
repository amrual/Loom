use loom_compiler::{Value, fixture::COMMANDS};
use loom_runtime::controls::Point;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Plan<'a> {
    pub id: &'a str,
    pub number: f64,
    pub issue: Option<String>,
    pub point: Option<Point>,
    pub text: &'a str,
    pub absolute: bool,
    pub first: bool,
}

impl Plan<'_> {
    pub fn check_target(&self) -> Result<(), String> {
        self.issue.clone().map_or(Ok(()), Err)
    }
}

pub struct Args<'a> {
    pub name: &'a str,
    pub pos: Vec<Value>,
    pub named: BTreeMap<String, Value>,
}
impl<'a> Args<'a> {
    pub fn new(name: &'a str) -> Self {
        Self {
            name,
            pos: vec![],
            named: BTreeMap::new(),
        }
    }
    pub fn validate(&self, unary: bool) -> Result<(), String> {
        let keys = self.named.keys().map(String::as_str).collect::<Vec<_>>();
        validate(self.name, self.pos.len(), &keys, unary)
    }
    pub fn string(&self, i: usize) -> Result<&str, String> {
        self.pos
            .get(i)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{} argument {} must be a string", self.name, i + 1))
    }
    fn number(&self, i: usize) -> Result<f64, String> {
        self.pos
            .get(i)
            .and_then(Value::as_finite_double)
            .ok_or_else(|| format!("{} argument {} must be a finite number", self.name, i + 1))
    }

    pub fn arguments(&self) -> Result<Option<&[Value]>, String> {
        self.named
            .get("args")
            .map(|v| v.as_list().ok_or_else(|| "args must be a list".to_owned()))
            .transpose()
    }
    pub fn plan(&self) -> Result<Plan<'_>, String> {
        self.validate(false)?;
        let mut plan = Plan::default();
        match self.name {
            "set" => {
                if self.named.is_empty() {
                    return Err("set needs at least one state slot".into());
                }
            }
            "expect" => {}
            "advance" => plan.number = self.number(0)?,
            "scroll" => {
                match self.named.get("id") {
                    None => plan.first = true,
                    Some(v) => plan.id = v.as_str().ok_or("no matching scroll element")?,
                }
                plan.absolute = self.named.contains_key("to");
                match self.distance() {
                    Ok(by) => plan.number = by,
                    Err(message) => plan.issue = Some(message),
                }
            }
            "move" => {
                plan.number = self.move_index()? as f64;
                plan.id = self.string(0)?;
            }
            name => {
                plan.id = self.string(0)?;
                match name {
                    "type" => match self.string(1) {
                        Ok(value) => plan.text = value,
                        Err(message) => plan.issue = Some(message),
                    },
                    "swipe" => plan.text = self.string(1)?,
                    "tap" | "menu" => match self.coordinates() {
                        Ok(p) => plan.point = p,
                        Err(message) => plan.issue = Some(message),
                    },
                    "select" => match self.number(1) {
                        Ok(value) => plan.number = value,
                        Err(message) => plan.issue = Some(message),
                    },
                    "handle" | "expectCall" | "expectEvent" => {
                        self.arguments()?;
                    }
                    _ => {}
                }
            }
        }
        Ok(plan)
    }

    fn coordinates(&self) -> Result<Option<Point>, String> {
        if self.named.is_empty() {
            return Ok(None);
        }
        let coordinate = |key| self.named.get(key).and_then(Value::as_finite_double);
        match (coordinate("x"), coordinate("y")) {
            (Some(x), Some(y)) => Ok(Some(Point { x, y })),
            _ => Err(format!(
                "{} takes x and y together, as numbers: {}(\"id\", x: 30, y: 10)",
                self.name, self.name
            )),
        }
    }

    fn move_index(&self) -> Result<i64, String> {
        self.named
            .get("to")
            .or_else(|| self.pos.get(1))
            .and_then(Value::as_finite_double)
            .filter(|v| v.fract() == 0. && v.abs() < 1e9)
            .map(|v| v as i64)
            .ok_or_else(|| BAD_MOVE.into())
    }

    fn distance(&self) -> Result<f64, String> {
        match self.named.get("to") {
            Some(v) => v
                .as_finite_double()
                .ok_or_else(|| "scroll to must be a finite number".into()),
            None => self.number(0),
        }
    }
}

pub fn validate(name: &str, count: usize, keys: &[&str], unary: bool) -> Result<(), String> {
    let (size, labels): (usize, &[&str]) = if unary {
        (1, &[])
    } else {
        match name {
            "set" => (0, keys),
            "tap" | "menu" => (1, &["x", "y"]),
            "type" | "select" | "swipe" => (2, &[]),
            "advance" | "expect" | "focus" | "key" => (1, &[]),
            "scroll" => (usize::from(!keys.contains(&"to")), &["id", "to"]),
            "handle" => (1, &["args"]),
            "expectCall" | "expectEvent" => (1, &["args", "count"]),
            "move" => {
                return if count == if keys.contains(&"to") { 1 } else { 2 }
                    && keys.iter().all(|&key| key == "to")
                {
                    Ok(())
                } else {
                    Err(BAD_MOVE.into())
                };
            }
            other => {
                return Err(format!(
                    "unknown test command {other}; commands: {}",
                    COMMANDS.join(", ")
                ));
            }
        }
    };
    if count == size && (name == "set" && !unary || keys.iter().all(|key| labels.contains(key))) {
        return Ok(());
    }
    let extra = if labels.is_empty() {
        String::new()
    } else {
        let mut names = labels.to_vec();
        names.sort();
        format!(" and optional {}", names.join(", "))
    };
    Err(format!("{name} expects {size} positional arguments{extra}"))
}

pub const BAD_MOVE: &str = "move takes a row id and its new index: move(\"row-id\", to: 2)";

pub fn identifier<'a>(
    name: &str,
    args: &'a [Value],
    keys: &[&str],
    setup: bool,
) -> Result<&'a str, String> {
    let first = args.first().and_then(Value::as_str);
    if !setup && name == "call" {
        let Some(function) = first.filter(|_| args.len() <= 2) else {
            return Err(r#"call takes a function name and a list of arguments: call("statusText", [["count": 3]])"#.into());
        };
        if args.get(1).is_some_and(|value| value.as_list().is_none()) {
            return Err(format!(
                r#"the arguments of call("{function}", …) must be a list: call("{function}", [first, second])"#
            ));
        }
        return Ok(function);
    }
    if !setup && name == "imageSize" {
        loom_compiler::Builtin::ImageSize.check_count(name, args.len())?;
        return Ok(first.unwrap_or_default());
    }
    if !setup {
        validate(name, args.len(), keys, true)?;
    }
    let id = first.ok_or_else(|| format!("{name} argument 1 must be a string"))?;
    if setup {
        validate(name, args.len(), keys, true)?;
    }
    Ok(id)
}

pub fn invocation(
    name: &str,
    count: usize,
    function: Option<loom_compiler::DocumentFunction>,
    handler: impl FnOnce() -> bool,
) -> Result<i32, String> {
    use loom_compiler::{DocumentFunction as Function, fixture::expression::ALLOWED};
    match function {
        Some(Function::Pure { index, arity }) => {
            if count != arity {
                let plural = if arity == 1 { "" } else { "s" };
                return Err(format!(
                    "{name} takes {arity} argument{plural}, the test passes {}",
                    count
                ));
            }
            Ok(index)
        }
        Some(Function::Action { asynchronous: true }) => Err(format!(
            "{name} is an async func, and a test expression calls only pure functions; mock its library calls in the mock file, run the on handler that awaits it with handle(…), advance(ms), then expect the state it sets"
        )),
        Some(Function::Action {
            asynchronous: false,
        }) => Err(format!(
            "{name} is an action function (it assigns state, emits or calls actions), and a test expression calls only pure functions; run it through its on handler with handle(…) and expect the state it sets, or move the value it computes into a pure func"
        )),
        Some(Function::HigherOrder) => Err(format!(
            "{name} takes a function argument, which a test expression cannot hold; test the pure function that calls it"
        )),
        None => match name {
            _ if handler() => Err(format!(
                "{name} is an on handler, and a test expression calls only pure functions; run it with handle(\"{name}\", args: […]) and expect the state it sets"
            )),
            _ if name.contains('.') => Err(format!(
                "{name} is a library function, and a test expression calls only the document's pure functions; mock it under \"libraries\" in the mock file and call the document function that uses it"
            )),
            _ => Err(format!(
                "unknown function {name} in a test: the document has no func {name}. {ALLOWED}"
            )),
        },
    }
}

pub fn expect_count(
    command: &str,
    name: &str,
    expected: &loom_compiler::Value,
    actual: usize,
) -> Result<(), String> {
    match expected {
        loom_compiler::Value::Int(n) if *n >= 0 => {
            if actual as i64 != *n {
                return Err(format!("{command} {name}: expected {n}, got {actual}"));
            }
            Ok(())
        }
        _ => Err("count must be a non-negative integer".into()),
    }
}

pub fn verb(command: &str) -> &str {
    match command {
        "menu" => "open the menu of",
        "type" => "type into",
        "select" => "select in",
        _ => command,
    }
}

pub fn missing(command: &str, id: &str) -> String {
    let verb = verb(command);
    format!(
        "cannot {verb} #{id}: no element has this id. Rows of a lazy List exist only near the viewport; scroll(…) first"
    )
}

pub fn duplicates(id: &str, count: usize) -> String {
    if count > 1 {
        format!(
            "; {count} elements have id {id} and the first one with a size is used, so give each one its own id"
        )
    } else {
        String::new()
    }
}

pub fn check_kind(command: &str, id: &str, kind: u8) -> Result<(), String> {
    use loom_compiler::NodeKind;
    match command {
        "tap" if kind == NodeKind::Segments as u8 => Err(format!(
            "cannot tap #{id}: it is a Segments control, and a tap does not say which segment; use select(\"{id}\", index)"
        )),
        "select" if kind != NodeKind::Segments as u8 => Err(format!(
            "cannot select in #{id}: it is not a Segments control"
        )),
        _ => Ok(()),
    }
}

pub fn is_text_input(kind: u8) -> bool {
    use loom_compiler::NodeKind;
    [
        NodeKind::TextField as u8,
        NodeKind::SearchField as u8,
        NodeKind::TokenField as u8,
        NodeKind::CodeField as u8,
        NodeKind::KeyEntry as u8,
    ]
    .contains(&kind)
}

pub fn typing(id: &str, kind: u8, _secret: bool, disabled: bool) -> Result<(), String> {
    if !is_text_input(kind) {
        return Err(format!(
            "cannot type into #{id}: it is not a TextField or SearchField"
        ));
    }
    if disabled {
        return Err(format!("cannot type into #{id}: it is disabled"));
    }
    Ok(())
}

pub fn no_reveal(id: &str) -> String {
    format!("cannot swipe #{id}: neither it nor a view around it has .reveal(…) {{ … }}")
}

fn swipe(id: &str, option: &str, options: Vec<&str>, disabled: bool) -> Result<(), String> {
    if !options.iter().any(|id| loom_strings::equal(id, option)) {
        return Err(format!(
            "#{id} has no swipe action \"{option}\"; its actions: {}",
            options.join(", ")
        ));
    }
    if disabled {
        return Err(format!("cannot swipe #{id}: the row is disabled"));
    }
    Ok(())
}

pub fn select_index(
    id: &str,
    index: f64,
    count: usize,
    text: impl FnOnce() -> String,
) -> Result<(), String> {
    if index.fract() != 0.
        || index < 0.
        || index >= i64::MAX as f64
        || count > 0 && index >= count as f64
    {
        let suffix = if count > 0 {
            format!("; it has {count} segments, from 0")
        } else {
            String::new()
        };
        return Err(format!(
            "cannot select in #{id}: index {} is out of range{suffix}",
            text()
        ));
    }
    Ok(())
}

use loom_compiler::PropKey;
use loom_runtime::{
    controls::reorder,
    layout::{page::PageLayout, tree::{Kind, NIL}},
    model::Value as Runtime,
    session::{EvaluatedProperty, Session},
};

pub fn reveal(runtime: &Session<'_>, at: usize, id: &str, option: &str) -> Result<usize, String> {
    let instances = runtime.instances();
    let row = std::iter::successors(Some(at), |&i| instances[i].parent.map(|parent| parent as usize))
        .find(|&i| property(runtime, i, PropKey::OnReveal).is_some_and(|p| p.action.is_some()))
        .ok_or_else(|| no_reveal(id))?;
    let values = runtime.values();
    let field = |value, name: &str| {
        let Runtime::Record(id) = value else { return None };
        let (keys, items) = values.record(id).ok()?;
        let at = keys.iter().position(|&key| values.string(key) == Ok(name))?;
        items.get(at).copied()
    };
    let reveal = property(runtime, row, PropKey::Reveal).map_or(Runtime::Null, |p| p.value);
    let options = ["leading", "trailing"]
        .iter()
        .filter_map(|side| match field(reveal, side)? {
            Runtime::List(range) => values.list(range).ok(),
            _ => None,
        })
        .flatten()
        .filter_map(|&item| match field(item, "id")? {
            Runtime::String(id) => values.string(id).ok(),
            _ => None,
        })
        .collect();
    let disabled = property(runtime, row, PropKey::Disabled)
        .is_some_and(|p| runtime.values().truth(p.value).unwrap_or(false));
    swipe(id, option, options, disabled)?;
    Ok(row)
}

pub fn active(page: &PageLayout, i: usize) -> bool {
    let Some(mut element) = page.element(i) else {
        return false;
    };
    let tree = &page.layout.tree;
    while let Some(parent) = tree.host(element) {
        if tree.n(parent).kind == Kind::Fits {
            let mut chosen = tree.chosen(parent);
            while chosen != element && chosen != NIL && chosen != parent {
                chosen = tree.n(chosen).parent;
            }
            if chosen != element {
                return false;
            }
        }
        element = parent;
    }
    true
}

pub struct Rows<'a, 'doc> {
    pub runtime: &'a Session<'doc>,
    pub page: &'a PageLayout,
}

pub fn property<'a>(
    runtime: &'a Session<'_>,
    index: usize,
    key: PropKey,
) -> Option<&'a EvaluatedProperty> {
    runtime
        .instances()
        .get(index)?
        .properties
        .slice(runtime.properties())?
        .iter()
        .rev()
        .find(|p| p.key == key as u16)
}
impl Rows<'_, '_> {
    fn flag(&self, index: usize, key: PropKey) -> bool {
        property(self.runtime, index, key)
            .is_some_and(|p| self.runtime.values().truth(p.value).unwrap_or(false))
    }
    pub fn listed(&self, id: Option<&str>) -> Vec<u64> {
        use loom_compiler::NodeKind;
        let instances = self.runtime.instances();
        let named = |i: usize, id: &str| {
            property(self.runtime, i, PropKey::Id).map_or_else(
                || id.is_empty(),
                |p| loom_strings::equal(&self.runtime.values().text(p.value).unwrap_or_default(), id),
            )
        };
        let shown = |i: usize| {
            !std::iter::successors(Some(i), |&i| instances[i].parent.map(|p| p as usize))
                .any(|i| self.flag(i, PropKey::Hidden))
        };
        (0..instances.len())
            .filter(|&i| match id {
                Some(id) => named(i, id),
                None => {
                    let kind = instances[i].kind;
                    (kind == NodeKind::Scroll as u8 || kind == NodeKind::Hscroll as u8) && shown(i)
                }
            })
            .filter(|&i| self.page.element(i).is_none() || active(self.page, i))
            .map(|i| instances[i].identity.0)
            .collect()
    }
    pub fn reorderable_row(&self, i: usize) -> Option<(usize, usize)> {
        let instances = self.runtime.instances();
        let mut row = i;
        while let Some(parent) = instances[row].parent {
            let parent = parent as usize;
            if reorder::row_group(instances[row].kind, instances[parent].kind)
                && property(self.runtime, parent, PropKey::OnMove)
                    .is_some_and(|p| p.action.is_some())
            {
                return Some((parent, row));
            }
            row = parent;
        }
        None
    }
    fn is_movable_element(&self, e: u32) -> bool {
        let page = self.page;
        let tree = &page.layout.tree;
        if page
            .instance(e)
            .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
        {
            return false;
        }
        tree.children(e).iter().all(|&child| {
            if reorder::descends(tree.n(child).kind) {
                self.is_movable_element(child)
            } else {
                !page
                    .instance(child)
                    .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
            }
        })
    }
    fn movable_range(&self, owner: usize, from: usize) -> Option<std::ops::RangeInclusive<usize>> {
        let e = self.page.element(owner)?;
        let tree = &self.page.layout.tree;
        let lazy = tree.is_lazy(e).then(|| tree.rows(e));
        let rows = lazy.map_or(tree.children(e), |rows| &rows.elements);
        let headers = lazy.map(|rows| rows.headers.as_slice());
        reorder::movable_range(from, rows.len(), usize::MAX, headers, |index| {
            let row = rows.get(index).copied().filter(|&row| row != NIL)?;
            Some(self.is_movable_element(row))
        })
    }
    pub fn plan(&self, i: usize, index: i64) -> Result<Option<(u32, u32)>, String> {
        let instances = self.runtime.instances();
        let ancestors =
            std::iter::successors(Some(i), |i| instances.get(*i)?.parent.map(|p| p as usize));
        if ancestors.into_iter().any(|p| self.flag(p, PropKey::Busy)) {
            return Err("it is busy".into());
        }
        let Some((owner, row)) = self.reorderable_row(i) else {
            return Err("neither it nor a row around it is in a loop with .onMove { … }".into());
        };
        let Some(from) = self.runtime.instances()[row].row_index else {
            return Err("its row is not realised; scroll(…) to it first".into());
        };
        let Some(range) = self.movable_range(owner, from as usize) else {
            return Err("its row cannot move (.moveDisabled)".into());
        };
        if !usize::try_from(index).is_ok_and(|target| range.contains(&target)) {
            return Err(format!(
                "index {index} is outside {}…{}, where its row can move",
                range.start(),
                range.end()
            ));
        }
        if index == from as i64 {
            return Ok(None);
        }
        Ok(Some((owner as u32, from)))
    }
}

#[derive(Default)]
pub struct ActionPlan {
    pub command: String,
    pub id: String,
    pub text: String,
    pub first: bool,
    pub absolute: bool,
    pub number: f64,
    pub point: Option<Point>,
    pub issue: Option<String>,
    pub expression: Option<String>,
    pub select_text: String,
    pub set_values: Option<Value>,
    pub handle_args: Vec<Value>,
    pub expect_args: Option<Vec<Value>>,
    pub expected_count: Option<i64>,
}

impl ActionPlan {
    pub fn to_value(&self) -> Value {
        use loom_compiler::Record;
        let mut result = Record::empty();
        result.set("command", Value::string(&self.command));
        result.set("id", Value::string(&self.id));
        result.set("text", Value::string(&self.text));
        result.set("first", Value::Bool(self.first));
        result.set("absolute", Value::Bool(self.absolute));
        result.set("number", Value::Double(self.number));
        if let Some(point) = self.point {
            result.set(
                "point",
                Value::list(vec![Value::Double(point.x), Value::Double(point.y)]),
            );
        }
        if let Some(issue) = &self.issue {
            result.set("issue", Value::string(issue));
        }
        if let Some(expression) = &self.expression {
            result.set("expression", Value::string(expression));
        }
        if !self.select_text.is_empty() {
            result.set("selectText", Value::string(&self.select_text));
        }
        if let Some(set_values) = &self.set_values {
            result.set("set", set_values.clone());
        }
        if !self.handle_args.is_empty() {
            result.set("args", Value::list(self.handle_args.clone()));
        }
        if let Some(expect_args) = &self.expect_args {
            result.set("expectArgs", Value::list(expect_args.clone()));
        }
        if let Some(expected) = self.expected_count {
            result.set("expected", Value::Int(expected));
        }
        Value::Record(result)
    }
}

pub fn plan_action(action: &Value) -> Result<ActionPlan, String> {
    let Some(record) = action.as_record() else {
        return Err("each scenario action must contain one command".into());
    };
    let mut entries = record.iter();
    let (Some((name, value)), None) = (entries.next(), entries.next()) else {
        return Err("each scenario action must contain one command".into());
    };
    let command = name.as_ref();
    if command == "expect"
        && let Some(source) = value.as_str()
    {
        return Ok(ActionPlan {
            command: command.to_owned(),
            expression: Some(source.to_owned()),
            ..Default::default()
        });
    }
    let mut args = Args::new(command);
    if command == "set"
        && let Some(fields) = value.as_record()
    {
        args.named = fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
    } else if command == "handle"
        && let Some(fields) = value.as_record()
    {
        let Some(handler) = fields.get("name") else {
            return Err(
                "a handle action is {\"handle\": \"name\"} or {\"handle\": {\"name\": \"name\", \"args\": […]}}".into(),
            );
        };
        if !fields
            .iter()
            .all(|(k, _)| matches!(k.as_ref(), "name" | "args"))
        {
            return Err(
                "a handle action is {\"handle\": \"name\"} or {\"handle\": {\"name\": \"name\", \"args\": […]}}".into(),
            );
        }
        args.pos.push(handler.clone());
        if let Some(handle_args) = fields.get("args") {
            args.named.insert("args".into(), handle_args.clone());
        }
    } else {
        args.pos = value
            .as_list()
            .map(<[Value]>::to_vec)
            .unwrap_or_else(|| vec![value.clone()]);
    }
    let plan = args.plan()?;
    if command == "expect" && !args.pos[0].is_truthy() {
        return Err(format!("expectation failed (got {})", args.pos[0].text()));
    }
    let select_text = if command == "select" {
        args.pos.get(1).map(Value::text).unwrap_or_default()
    } else {
        String::new()
    };
    let handle_args = if command == "handle" {
        args.named
            .get("args")
            .and_then(Value::as_list)
            .map(<[Value]>::to_vec)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let expect_args = if matches!(command, "expectEvent" | "expectCall") {
        args.named
            .get("args")
            .and_then(Value::as_list)
            .map(<[Value]>::to_vec)
    } else {
        None
    };
    let expected_count = if matches!(command, "expectEvent" | "expectCall") {
        match args.named.get("count") {
            Some(Value::Int(n)) => Some(*n),
            None => Some(1),
            _ => None,
        }
    } else {
        None
    };
    Ok(ActionPlan {
        command: command.to_owned(),
        id: plan.id.to_owned(),
        text: plan.text.to_owned(),
        first: plan.first,
        absolute: plan.absolute,
        number: plan.number,
        point: plan.point,
        issue: plan.issue,
        expression: None,
        select_text,
        set_values: (command == "set").then(|| value.clone()),
        handle_args,
        expect_args,
        expected_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_preserves_target_error_order_and_numeric_forms() {
        let mut args = Args::new("tap");
        args.pos.push(Value::string("target"));
        args.named.insert("x".into(), Value::string("2.5"));
        let plan = args.plan().unwrap();
        assert_eq!(plan.id, "target");
        assert_eq!(
            plan.check_target(),
            Err("tap takes x and y together, as numbers: tap(\"id\", x: 30, y: 10)".into())
        );
        args.named.insert("y".into(), Value::Bool(true));
        let point = args.plan().unwrap().point.unwrap();
        assert_eq!((point.x, point.y), (2.5, 1.));
        let mut args = Args::new("scroll");
        args.named.insert("to".into(), Value::Double(17.5));
        let plan = args.plan().unwrap();
        assert!(plan.absolute && plan.first);
        assert_eq!(plan.number, 17.5);
        args.named.insert("id".into(), Value::Int(0));
        assert_eq!(
            args.plan().err().as_deref(),
            Some("no matching scroll element")
        );
        let mut args = Args::new("move");
        args.pos = vec![Value::Int(0), Value::Double(1.5)];
        assert_eq!(args.plan().err().as_deref(), Some(BAD_MOVE));
        args.pos[1] = Value::Double(1.);
        assert_eq!(
            args.plan().err().as_deref(),
            Some("move argument 1 must be a string")
        );
    }

    #[test]
    fn command_shapes_and_errors() {
        assert_eq!(validate("scroll", 0, &["to", "id"], false), Ok(()));
        assert_eq!(validate("scroll", 1, &["id"], false), Ok(()));
        assert_eq!(validate("move", 1, &["to"], false), Ok(()));
        assert_eq!(validate("move", 2, &["to"], false), Err(BAD_MOVE.into()));
        assert_eq!(
            validate("tap", 2, &[], false),
            Err("tap expects 1 positional arguments and optional x, y".into())
        );
        assert_eq!(
            validate("set", 1, &["z", "a"], false),
            Err("set expects 0 positional arguments and optional a, z".into())
        );
        assert!(validate("scenario", 1, &[], true).is_ok());
        assert!(validate("fixture", 0, &[], true).is_err());
        assert!(validate("scenario", 1, &[], false).is_err());
    }
}

#[cfg(test)]
mod identifier_tests {
    use super::*;

    #[test]
    fn setup_reads_the_name_first_but_state_checks_arity_first() {
        let invalid = [Value::Null, Value::Null];
        assert_eq!(identifier("fixture", &invalid, &[], true).unwrap_err(), "fixture argument 1 must be a string");
        assert_eq!(identifier("state", &invalid, &[], false).unwrap_err(), "state expects 1 positional arguments");
        assert!(identifier("scenario", &[Value::string("x")], &["extra"], true).is_err());
    }

    #[test]
    fn call_accepts_a_name_and_an_optional_list_only() {
        let name = Value::string("test");
        assert_eq!(identifier("call", std::slice::from_ref(&name), &[], false), Ok("test"));
        assert!(identifier("call", &[name.clone(), Value::Null], &[], false).unwrap_err().contains("must be a list"));
        assert_eq!(identifier("call", &[name, Value::list(vec![])], &[], false), Ok("test"));
        assert_eq!(identifier("imageSize", &[], &[], false).unwrap_err(), "imageSize takes one image name");
        assert_eq!(identifier("imageSize", &[Value::Null], &[], false), Ok(""));
    }

    #[test]
    fn typing_accepts_all_text_inputs_and_rejects_disabled_or_other_kinds() {
        use loom_compiler::NodeKind;
        for kind in [
            NodeKind::TextField,
            NodeKind::SearchField,
            NodeKind::TokenField,
            NodeKind::CodeField,
            NodeKind::KeyEntry,
        ] {
            assert_eq!(typing("f", kind as u8, false, false), Ok(()));
            assert_eq!(typing("f", kind as u8, true, false), Ok(()));
            assert_eq!(
                typing("f", kind as u8, false, true),
                Err("cannot type into #f: it is disabled".into())
            );
        }
        assert_eq!(
            typing("label", NodeKind::Text as u8, false, false),
            Err("cannot type into #label: it is not a TextField or SearchField".into())
        );
    }
}

#[cfg(test)]
mod action_plan_tests {
    use super::*;
    use loom_compiler::{Record, language::Fields};

    fn record<const N: usize>(pairs: [(&str, Value); N]) -> Value {
        Value::Record(Record::from_pairs(
            pairs.into_iter().map(|(k, v)| (k.into(), v)),
        ))
    }

    #[test]
    fn plan_action_parses_single_command_records_and_rejects_malformed_shapes() {
        assert_eq!(
            plan_action(&Value::Int(1)).err().as_deref(),
            Some("each scenario action must contain one command")
        );
        assert_eq!(
            plan_action(&record([])).err().as_deref(),
            Some("each scenario action must contain one command")
        );
        assert_eq!(
            plan_action(&record([("tap", Value::string("a")), ("key", Value::string("return"))]))
                .err()
                .as_deref(),
            Some("each scenario action must contain one command")
        );

        let expect_expr = plan_action(&record([("expect", Value::string("state(\"n\") == 1"))])).unwrap();
        assert_eq!(expect_expr.command, "expect");
        assert_eq!(expect_expr.expression.as_deref(), Some("state(\"n\") == 1"));
        assert!(plan_action(&record([("expect", Value::Bool(true))])).is_ok());
        assert_eq!(
            plan_action(&record([("expect", Value::Bool(false))])).err().as_deref(),
            Some("expectation failed (got false)")
        );

        let set_ok = plan_action(&record([("set", record([("count", Value::Int(3))]))])).unwrap();
        assert_eq!(set_ok.command, "set");
        assert_eq!(set_ok.to_value().field("set").field("count"), &Value::Int(3));
        assert!(plan_action(&record([("set", record([]))])).is_err());

        let handle_short = plan_action(&record([("handle", Value::string("refresh"))])).unwrap();
        assert_eq!(handle_short.id, "refresh");
        assert!(handle_short.handle_args.is_empty());
        let handle_full = plan_action(&record([(
            "handle",
            record([
                ("name", Value::string("open")),
                ("args", Value::list(vec![Value::Int(9)])),
            ]),
        )]))
        .unwrap();
        assert_eq!(handle_full.id, "open");
        assert_eq!(handle_full.handle_args, vec![Value::Int(9)]);
        assert!(plan_action(&record([("handle", record([("extra", Value::Int(1))]))])).is_err());
        assert!(
            plan_action(&record([(
                "handle",
                record([("name", Value::string("x")), ("extra", Value::Int(1))]),
            )]))
            .is_err()
        );

        let moved = plan_action(&record([(
            "move",
            Value::list(vec![Value::string("row"), Value::Int(1)]),
        )]))
        .unwrap();
        assert_eq!(moved.command, "move");
        assert_eq!(moved.id, "row");
        assert_eq!(moved.number, 1.);

        let selected = plan_action(&record([(
            "select",
            Value::list(vec![Value::string("tabs"), Value::Int(2)]),
        )]))
        .unwrap();
        assert_eq!(selected.select_text, "2");
        assert_eq!(selected.number, 2.);

        let scrolled = plan_action(&record([("scroll", Value::Int(1500))])).unwrap();
        assert!(scrolled.first);
        assert_eq!(scrolled.number, 1500.);
    }
}

