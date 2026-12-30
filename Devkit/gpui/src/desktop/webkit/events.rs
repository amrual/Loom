use loom_wire_bytes::json::{Number, NumberMode, Scanner, ValueStart};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    ptr,
    sync::{Arc, Mutex, PoisonError},
};

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LoomWebkitEventKind {
    #[default]
    Waiting,
    Started,
    Redirected,
    Committed,
    Finished,
    Failed,
    Address,
    Title,
    Progress,
    History,
    Message,
    Window,
    Closed,
    Decide,
    Alert,
    Confirm,
    Files,
    Capture,
    Resource,
    Cursor,
    Field,
    Options,
    Paste,
    Copied,
    Answer,
    FullScreen,
    Picture,
    Key,
    Ended,
    Abandoned,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomWebkitArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomWebkitColor {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomWebkitField {
    pub size: f64,
    pub ink: LoomWebkitColor,
    pub paper: LoomWebkitColor,
    pub secret: bool,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomWebkitOption {
    title: char_p::Raw,
    command: Option<char_p::Raw>,
    enabled: bool,
    header: bool,
    checked: bool,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomWebkitOptions {
    data: *const LoomWebkitOption,
    length: usize,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomWebkitHistory {
    data: *const i64,
    back: usize,
    forward: usize,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomWebkitEvent {
    kind: LoomWebkitEventKind,
    page: u32,
    ticket: u32,
    code: u32,
    flag: bool,
    value: f64,
    text: Option<char_p::Raw>,
    detail: Option<char_p::Raw>,
    area: LoomWebkitArea,
    field: LoomWebkitField,
    options: LoomWebkitOptions,
    history: LoomWebkitHistory,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub title: String,
    pub command: Option<String>,
    pub enabled: bool,
    pub header: bool,
    pub checked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub kind: LoomWebkitEventKind,
    pub page: u32,
    pub ticket: u32,
    pub code: u32,
    pub flag: bool,
    pub value: f64,
    pub text: Option<String>,
    pub detail: Option<String>,
    pub area: LoomWebkitArea,
    pub field: LoomWebkitField,
    pub options: Vec<Choice>,
    pub back: Vec<i64>,
    pub forward: Vec<i64>,
}

impl Event {
    pub fn new(kind: LoomWebkitEventKind, page: u32) -> Self {
        Self { kind, page, ..Self::default() }
    }

    pub fn send(self, receive: extern "C" fn(LoomWebkitEvent)) {
        let string = |text: String| char_p::Box::try_from(text.replace('\0', "")).ok();
        let (text, detail) = (self.text.and_then(string), self.detail.and_then(string));
        let titles: Vec<_> = self.options.into_iter().filter_map(|choice| Some((string(choice.title)?, choice.command.and_then(string), [choice.enabled, choice.header, choice.checked]))).collect();
        let options: Vec<_> = titles
            .iter()
            .map(|(title, command, [enabled, header, checked])| LoomWebkitOption { title: title.as_ref().into(), command: raw(command), enabled: *enabled, header: *header, checked: *checked })
            .collect();
        let history = [self.back.as_slice(), &self.forward].concat();
        receive(LoomWebkitEvent {
            kind: self.kind,
            page: self.page,
            ticket: self.ticket,
            code: self.code,
            flag: self.flag,
            value: self.value,
            text: raw(&text),
            detail: raw(&detail),
            area: self.area,
            field: self.field,
            options: LoomWebkitOptions { data: if options.is_empty() { ptr::null() } else { options.as_ptr() }, length: options.len() },
            history: LoomWebkitHistory { data: if history.is_empty() { ptr::null() } else { history.as_ptr() }, back: self.back.len(), forward: self.forward.len() },
        });
    }
}

fn raw(text: &Option<char_p::Box>) -> Option<char_p::Raw> {
    text.as_ref().map(|text| text.as_ref().into())
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

pub fn listen(listener: Listener) {
    *LISTENER.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
}

pub fn tell(event: Event) {
    let listener = LISTENER.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

const DEPTH: usize = 512;

pub struct Json<'a> {
    source: &'a str,
    start: ValueStart<'a>,
}

pub struct Parts<'a>(Vec<(Cow<'a, str>, Json<'a>)>);

fn value<'a>(scanner: &mut Scanner<'a>, text: &'a str, depth: usize) -> Option<Json<'a>> {
    let from = scanner.cursor();
    let start = scanner.read_value_start(depth > 0, NumberMode::Exact, false)?;
    if matches!(start, ValueStart::Array | ValueStart::Object) {
        parts(scanner, text, &start, depth - 1, &mut |_, _| {})?;
    }
    Some(Json { source: &text[from..scanner.cursor()], start })
}

fn parts<'a>(scanner: &mut Scanner<'a>, text: &'a str, open: &ValueStart, depth: usize, each: &mut impl FnMut(Cow<'a, str>, Json<'a>)) -> Option<()> {
    let is_object = *open == ValueStart::Object;
    let close = if is_object { b'}' } else { b']' };
    if scanner.take(close) {
        return Some(());
    }
    loop {
        let name = if is_object { scanner.read_string(false)? } else { Cow::Borrowed("") };
        if is_object && !scanner.take_member_separator() {
            return None;
        }
        each(name, value(scanner, text, depth)?);
        if scanner.take_container_end(close, false)? {
            return Some(());
        }
    }
}

impl<'a> Parts<'a> {
    pub fn read(text: &'a str) -> Option<Self> {
        Self::inside(text, ValueStart::Object)
    }

    fn inside(text: &'a str, open: ValueStart) -> Option<Self> {
        let (mut scanner, mut found) = (Scanner::from_text(text, false), Vec::new());
        scanner.skip_whitespace();
        scanner.read_value_start(true, NumberMode::Exact, false).filter(|start| *start == open)?;
        parts(&mut scanner, text, &open, DEPTH - 1, &mut |name, value| found.push((name, value)))?;
        scanner.skip_whitespace();
        scanner.is_at_end().then_some(Self(found))
    }

    pub fn get(&self, wanted: &str) -> Option<&Json<'a>> {
        let (_, found) = self.0.iter().rev().find(|(name, _)| name == wanted)?;
        (found.start != ValueStart::Null).then_some(found)
    }

    pub fn list(&self, name: &str) -> Vec<Json<'a>> {
        let list = self.get(name).and_then(|list| Self::inside(list.source, ValueStart::Array));
        list.map_or_else(Vec::new, |list| list.0.into_iter().map(|(_, value)| value).collect())
    }

    pub fn text(&self, name: &str) -> Option<String> {
        match &self.get(name)?.start {
            ValueStart::String(text) => Some(text.to_string()),
            _ => None,
        }
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.get(name)?.start {
            ValueStart::Bool(flag) => Some(flag),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> f64 {
        self.get(name).and_then(Json::double).unwrap_or_default()
    }
}

impl<'a> Json<'a> {
    fn parts(&self) -> Option<Parts<'a>> {
        Parts::read(self.source)
    }

    pub fn double(&self) -> Option<f64> {
        match self.start {
            ValueStart::Number(Number::Int(number)) => Some(number as f64),
            ValueStart::Number(Number::Double(number)) => Some(number),
            _ => None,
        }
    }

    pub fn whole(&self) -> Option<i64> {
        match self.start {
            ValueStart::Number(Number::Int(number)) => Some(number),
            _ => None,
        }
    }

    pub fn source(&self) -> String {
        self.source.to_owned()
    }
}

fn color(text: Option<String>, fallback: [f64; 4]) -> LoomWebkitColor {
    let text = text.filter(|text| text.starts_with("rgb")).unwrap_or_default();
    let parts: Vec<f64> = text.split(|part: char| !part.is_ascii_digit() && part != '.').filter_map(|part| part.parse().ok()).collect();
    let [red, green, blue, alpha] = match parts.as_slice() {
        [red, green, blue, rest @ ..] => [red / 255., green / 255., blue / 255., rest.first().copied().unwrap_or(1.)],
        _ => fallback,
    };
    LoomWebkitColor { red, green, blue, alpha }
}

fn area(values: &Parts) -> LoomWebkitArea {
    LoomWebkitArea { x: values.number("x"), y: values.number("y"), width: values.number("width"), height: values.number("height") }
}

fn code(names: &[&str], text: Option<String>) -> u32 {
    names.iter().position(|name| Some(*name) == text.as_deref()).map_or(0, |place| place as u32 + 1)
}

fn choice(values: &Parts) -> Choice {
    Choice {
        title: values.text("title").unwrap_or_default(),
        command: values.text("command"),
        enabled: values.flag("enabled").unwrap_or(true),
        header: values.flag("header").unwrap_or(false),
        checked: values.flag("checked").unwrap_or(false),
    }
}

pub fn event(name: &str, page: u32, values: &Parts) -> Option<Event> {
    use LoomWebkitEventKind::*;
    let (text, url) = (values.text("text"), values.text("url"));
    let plain = |kind| Event::new(kind, page);
    let said = |kind| Event { text: Some(text.clone().unwrap_or_default()), ..plain(kind) };
    let leads = |kind| Event { text: Some(url.clone().unwrap_or_default()), ..plain(kind) };
    Some(match name {
        "started" => plain(Started),
        "redirected" => plain(Redirected),
        "committed" => plain(Committed),
        "finished" => plain(Finished),
        "failed" => Event { code: code(&["cancelled", "interrupted", "hostNotFound", "fileNotFound"], values.text("reason")), ..plain(Failed) },
        "address" => leads(Address),
        "title" => said(Title),
        "progress" => Event { value: values.get("value")?.double()?, ..plain(Progress) },
        "history" => {
            let side = |name| values.list(name).iter().map(Json::whole).collect::<Option<Vec<_>>>().unwrap_or_default();
            Event { back: side("back"), forward: side("forward"), ..plain(History) }
        }
        "message" => Event { text: values.get("body").map(Json::source), detail: values.text("origin"), flag: values.flag("main").unwrap_or(false), ..plain(Message) },
        "window" => leads(Window),
        "closed" => plain(Closed),
        "decide" => Event { flag: values.flag("link").unwrap_or(false), code: values.flag("window").unwrap_or(false).into(), ..leads(Decide) },
        "alert" => said(Alert),
        "confirm" => said(Confirm),
        "files" => Event { flag: values.flag("multiple").unwrap_or(false), ..plain(Files) },
        "capture" => Event { code: values.get("kind").and_then(Json::whole).and_then(|kind| kind.try_into().ok()).unwrap_or(u32::MAX), ..plain(Capture) },
        "resource" => leads(Resource),
        "cursor" => Event { code: code(&["link", "text"], values.text("shape")), ..plain(Cursor) },
        "field" => match values.get("field").and_then(Json::parts) {
            Some(field) => {
                let (ink, paper) = (color(field.text("color"), [0., 0., 0., 1.]), color(field.text("fill"), [1.; 4]));
                let look = LoomWebkitField { size: field.number("size"), ink, paper, secret: field.flag("secret").unwrap_or(false) };
                Event { flag: true, area: LoomWebkitArea { width: 1., ..area(&field) }, field: look, ..plain(Field) }
            }
            None => plain(Field),
        },
        "options" => Event { options: values.list("entries").iter().filter_map(Json::parts).map(|entry| choice(&entry)).collect(), flag: values.get("width").is_some(), area: area(values), ..plain(Options) },
        "paste" => plain(Paste),
        "copied" => Event { text: Some(text?), ..plain(Copied) },
        "answer" => Event {
            ticket: values.get("call")?.whole()?.try_into().ok()?,
            text: values.get("value").map(Json::source),
            detail: values.text("error"),
            ..plain(Answer)
        },
        "fullscreen" => Event { flag: values.flag("value").unwrap_or(false), ..plain(FullScreen) },
        "crashed" => plain(Ended),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, text: &str) -> Option<Event> {
        event(name, 3, &Parts::read(text).unwrap())
    }

    #[test]
    fn a_value_of_the_page_keeps_its_text() {
        let message = read("message", r#"{"body":{"a":[1,{"b":"]}"}],"c":null},"main":true,"origin":"site://pages"}"#).unwrap();
        assert_eq!(message.text.as_deref(), Some(r#"{"a":[1,{"b":"]}"}],"c":null}"#));
        assert_eq!((message.flag, message.detail.as_deref()), (true, Some("site://pages")));
        let answer = |text| read("answer", text).map(|answer| (answer.ticket, answer.text, answer.detail));
        assert_eq!(answer(r#"{"call":4,"value":"\u00e9 \"x\""}"#), Some((4, Some(r#""\u00e9 \"x\"""#.into()), None)));
        assert_eq!(answer(r#"{"call":5,"value":null}"#), Some((5, None, None)));
        assert_eq!(answer(r#"{"call":6,"error":"no"}"#), Some((6, None, Some("no".into()))));
        assert_eq!(answer(r#"{"value":1}"#), None);
    }

    #[test]
    fn a_field_has_the_colors_of_the_page() {
        let field = read("field", r#"{"field":{"x":1,"y":2.5,"height":16,"size":12,"color":"rgb(255, 0, 51)","fill":"rgba(0, 0, 0, 0.5)","secret":true}}"#).unwrap();
        assert_eq!((field.flag, field.area), (true, LoomWebkitArea { x: 1., y: 2.5, width: 1., height: 16. }));
        let ink = LoomWebkitColor { red: 1., green: 0., blue: 0.2, alpha: 1. };
        assert_eq!(field.field, LoomWebkitField { size: 12., ink, paper: LoomWebkitColor { alpha: 0.5, ..Default::default() }, secret: true });
        let plain = read("field", r#"{"field":{"color":"red"}}"#).unwrap().field;
        assert_eq!((plain.ink.red, plain.ink.alpha, plain.paper.red), (0., 1., 1.));
        assert_eq!(read("field", r#"{"field":null}"#), Some(Event::new(LoomWebkitEventKind::Field, 3)));
    }

    #[test]
    fn options_history_and_reasons_are_read() {
        let options = read("options", r#"{"entries":[{"title":"One","enabled":false},{"command":"paste","checked":true}],"x":2,"y":4,"width":6,"height":8}"#).unwrap();
        let first = Choice { title: "One".into(), ..Choice::default() };
        let second = Choice { command: Some("paste".into()), enabled: true, checked: true, ..Choice::default() };
        assert_eq!((options.options, options.flag), (vec![first, second], true));
        assert_eq!(options.area, LoomWebkitArea { x: 2., y: 4., width: 6., height: 8. });
        let history = read("history", r#"{"back":[1,2],"forward":[9]}"#).unwrap();
        assert_eq!((history.back, history.forward), (vec![1, 2], vec![9]));
        assert_eq!(["cancelled", "fileNotFound", "other"].map(|reason| read("failed", &format!(r#"{{"reason":"{reason}"}}"#)).unwrap().code), [1, 4, 0]);
        assert_eq!(["link", "text", "wait"].map(|shape| read("cursor", &format!(r#"{{"shape":"{shape}"}}"#)).unwrap().code), [1, 2, 0]);
        assert_eq!((read("progress", "{}"), read("copied", "{}"), read("ready", "{}")), (None, None, None));
    }

    #[test]
    fn broken_text_is_refused() {
        for text in ["", "{", "[]", r#"{"a"}"#, r#"{"a":1} 2"#, r#"{"a":[1,]}"#, r#"{"a":[}"#] {
            assert!(Parts::read(text).is_none(), "{text}");
        }
        assert!(Parts::read(" {} ").is_some());
    }

    #[test]
    fn a_text_as_deep_as_swift_reads_is_read_and_a_deeper_one_is_refused() {
        let nested = |depth: usize| format!("{{\"a\":{}{}}}", "[".repeat(depth - 1), "]".repeat(depth - 1));
        for depth in [2, 128, DEPTH] {
            assert!(Parts::read(&nested(depth)).is_some(), "{depth}");
        }
        for depth in [DEPTH + 1, 100_000] {
            assert!(Parts::read(&nested(depth)).is_none(), "{depth}");
        }
        assert!(Parts::read(&format!("{{\"a\":{}", "[".repeat(100_000))).is_none());
    }

    #[test]
    fn a_missing_part_is_null_and_a_text_with_a_zero_arrives() {
        type Parts = (u32, bool, bool, [usize; 3]);
        static PARTS: Mutex<Vec<Parts>> = Mutex::new(Vec::new());
        extern "C" fn record(event: LoomWebkitEvent) {
            PARTS.lock().unwrap().push((event.page, event.text.is_some(), event.options.data.is_null(), [event.options.length, event.history.back, event.history.forward]));
        }
        Event::new(LoomWebkitEventKind::Title, 1).send(record);
        let options = vec![Choice::default(), Choice::default()];
        Event { text: Some("a\0b".into()), options, back: vec![1, 2], forward: vec![3], ..Event::new(LoomWebkitEventKind::History, 2) }.send(record);
        assert_eq!(*PARTS.lock().unwrap(), [(1, false, true, [0, 0, 0]), (2, true, false, [2, 2, 1])]);
    }
}
