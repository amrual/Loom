use std::collections::BTreeMap;

pub const LIMIT: usize = 10_000;
pub const EXCEEDED: &str = "mock delivery limit exceeded: more than 10000 replies and timer firings in one advance; advance in smaller steps or slow the every(…) timer";

pub fn select(cursor: &mut usize, count: usize, repeat: bool) -> Option<usize> {
    if *cursor >= count {
        return repeat.then(|| count.checked_sub(1)).flatten();
    }
    let selected = *cursor;
    *cursor += 1;
    Some(selected)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub whole: bool,
    pub immediate: bool,
    pub delayed: bool,
}

pub fn envelope(value: bool, reply: bool, replies: bool, publish: bool, error: bool) -> Envelope {
    let whole = !(value || reply || replies || publish);
    Envelope {
        whole,
        immediate: whole || value,
        delayed: !whole || error,
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Message {
    pub millis: f64,
    pub valid: bool,
    pub event: bool,
    pub bad_delay: bool,
}

pub fn message(handler: &str, publication: bool, value: bool, millis: f64) -> Message {
    let complete = if publication {
        value
    } else {
        !handler.is_empty()
    };
    let bad_delay = (publication || complete) && delay(millis).is_none();
    Message {
        millis,
        valid: complete && !bad_delay,
        event: !publication && handler == "$event",
        bad_delay,
    }
}

pub trait Script<'a>: Sized + Copy {
    fn get(self, key: &str) -> Option<Self>;
    fn number(self) -> Option<f64>;
    fn handler_name(self) -> Option<&'a str>;

    fn envelope(self) -> Envelope {
        envelope(
            self.get("value").is_some(),
            self.get("reply").is_some(),
            self.get("replies").is_some(),
            self.get("publish").is_some(),
            self.get("error").is_some(),
        )
    }

    fn millis(self, tolerant: bool) -> f64 {
        self.get("delayMs").map_or(0., |value| {
            value
                .number()
                .unwrap_or(if tolerant { 0. } else { f64::NAN })
        })
    }

    fn reply(self, publication: bool, tolerant: bool) -> Delivery<'a> {
        let handler = self
            .get("handler")
            .and_then(Self::handler_name)
            .unwrap_or_default();
        let value = self.get("value").is_some();
        let plan = message(handler, publication, value, self.millis(tolerant));
        Delivery {
            handler: if plan.event { None } else { Some(handler) },
            delay: plan.millis,
            bad_delay: plan.bad_delay,
            error: if plan.valid {
                None
            } else if publication {
                Some("publication requires a value and a valid delay")
            } else {
                Some("reply requires a handler and a valid delay")
            },
        }
    }
}

pub struct Delivery<'a> {
    pub handler: Option<&'a str>,
    pub delay: f64,
    pub error: Option<&'static str>,
    pub bad_delay: bool,
}

impl Delivery<'_> {
    pub fn first_error(&self) -> Option<&'static str> {
        if self.bad_delay {
            Some("delayMs is out of range")
        } else {
            self.error
        }
    }
}

impl<'a> Script<'a> for &'a loom_compiler::Value {
    fn get(self, key: &str) -> Option<Self> {
        self.as_record()?.get(key)
    }
    fn number(self) -> Option<f64> {
        self.as_double()
    }
    fn handler_name(self) -> Option<&'a str> {
        self.as_str()
    }
}

use loom_compiler::{Record, Value};
use loom_runtime::session::Input;

impl<'a> Script<'a> for Input<'a> {
    fn get(self, key: &str) -> Option<Self> {
        let Input::Record(items) = self else {
            return None;
        };
        items.iter().find_map(|(k, v)| (*k == key).then_some(*v))
    }
    fn number(self) -> Option<f64> {
        match self {
            Input::Bool(b) => Some(if b { 1. } else { 0. }),
            Input::Double(d) => Some(d),
            Input::Int(i) => Some(i as f64),
            Input::Text(s) => loom_runtime::number::parse_double(s),
            _ => None,
        }
    }
    fn handler_name(self) -> Option<&'a str> {
        if let Input::Text(s) = self {
            Some(s)
        } else {
            None
        }
    }
}

fn records(input: Option<&Value>) -> &[Value] {
    input.and_then(Value::as_list).unwrap_or(&[])
}

fn response(script: &Value, live: bool) -> Value {
    let form = script.envelope();
    let mut result = Record::empty();
    result.set("whole", Value::Bool(form.whole));
    let wait = if form.delayed {
        script.millis(live)
    } else {
        0.
    };
    if let Some(millis) = delay(wait) {
        result.set("delay", Value::Double(millis));
    }
    for key in ["replies", "publish"] {
        let publication = key == "publish";
        let one = script
            .get("reply")
            .filter(|_| !publication)
            .map(|entry| (-1, entry));
        let many = records(script.get(key))
            .iter()
            .enumerate()
            .map(|(i, entry)| (i as i64, entry));
        let mut messages = Vec::new();
        for (index, item) in one.into_iter().chain(many) {
            if item.as_record().is_none() {
                continue;
            }
            let plan = item.reply(publication, live);
            let mut message = Record::empty();
            if let Some(issue) = plan.error {
                if live {
                    continue;
                }
                if plan.bad_delay && (!publication || item.get("value").is_some()) {
                    message.set("badDelay", Value::Bool(true));
                }
                message.set("issue", Value::string(issue));
            } else {
                message.set("delay", Value::Double(plan.delay));
                if let Some(handler) = plan.handler {
                    message.set("handler", Value::string(handler));
                }
            }
            message.set("index", Value::Int(index));
            messages.push(Value::Record(message));
        }
        result.set(key, Value::list(messages));
    }
    Value::Record(result)
}

pub fn bind_script(script: &Value, live: bool) -> Value {
    let mut result = Record::empty();
    if let Some(sequence) = script.get("sequence") {
        result.set(
            "sequence",
            Value::list(
                records(Some(sequence))
                    .iter()
                    .map(|v| response(v, live))
                    .collect(),
            ),
        );
    } else if !live
        && let Some(table) = script.get("byArgument").and_then(Value::as_record)
    {
        result.set(
            "table",
            Value::Record(Record::from_pairs(
                table
                    .iter()
                    .map(|(key, v)| (key.clone(), response(v, live))),
            )),
        );
    } else {
        result.set("single", response(script, live));
    }
    Value::Record(result)
}

pub fn sleep(millis: f64) -> f64 {
    if millis.is_finite() && millis > 0. {
        millis.min(3_600_000.)
    } else {
        0.
    }
}

pub fn delay(millis: f64) -> Option<f64> {
    (0.0..=3_600_000.).contains(&millis).then_some(millis)
}

pub fn end(time: f64, millis: f64) -> Result<f64, &'static str> {
    if delay(millis).is_none() {
        return Err("advance requires milliseconds between 0 and 3600000");
    }
    Ok(time + millis)
}

pub struct Queue<T> {
    entries: BTreeMap<(u64, u64, u64), T>,
    sequence: u64,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            sequence: 0,
        }
    }
}

impl<T> Queue<T> {
    pub fn push(&mut self, due: f64, order: u64, value: T) -> u64 {
        self.sequence += 1;
        self.entries
            .insert((due.max(0.).to_bits(), order, self.sequence), value);
        self.sequence
    }
    pub fn due(&self, end: f64) -> Option<(f64, u64)> {
        let (&(due, order, _), _) = self.entries.first_key_value()?;
        let time = f64::from_bits(due);
        (time <= end).then_some((time, order))
    }
    pub fn pop(&mut self) -> Option<(u64, T)> {
        self.entries
            .pop_first()
            .map(|((_, _, id), value)| (id, value))
    }
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.entries.retain(|_, value| keep(value))
    }
    pub fn drain(&mut self) -> Vec<(u64, f64)> {
        let mut times = std::mem::take(&mut self.entries)
            .into_keys()
            .map(|(time, _, id)| (id, f64::from_bits(time)))
            .collect::<Vec<_>>();
        times.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));
        times
    }
    pub fn cancel(&mut self, id: u64) {
        self.entries.retain(|key, _| key.2 != id)
    }
    pub fn count(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Clone, Copy)]
struct ClockEntry {
    token: u64,
    interval: Option<f64>,
}

#[derive(Default)]
pub struct MockClock {
    time: f64,
    queue: Queue<ClockEntry>,
    next_token: u64,
    advance_end: f64,
    advance_delivered: usize,
}

impl MockClock {
    pub fn time(&self) -> f64 {
        self.time
    }

    pub fn schedule(&mut self, delay: f64, interval: Option<f64>) -> u64 {
        self.next_token += 1;
        let token = self.next_token;
        self.queue.push(self.time + delay, 0, ClockEntry { token, interval });
        token
    }

    pub fn schedule_timer(&mut self, every: bool, seconds: f64) -> u64 {
        let delay = if seconds.is_finite() {
            (seconds * 1e9).round() / 1e6
        } else {
            0.
        };
        self.schedule(delay, every.then_some(delay))
    }

    pub fn cancel(&mut self, token: u64) {
        self.queue.retain(|entry| entry.token != token);
    }

    pub fn begin_advance(&mut self, milliseconds: f64) -> Result<(), &'static str> {
        let target = end(self.time, milliseconds)?;
        if !target.is_finite() {
            return Err("advance requires milliseconds between 0 and 3600000");
        }
        self.advance_end = target;
        self.advance_delivered = 0;
        Ok(())
    }

    pub fn next_due(&mut self) -> Result<Option<(u64, bool)>, &'static str> {
        let Some((due, _)) = self.queue.due(self.advance_end) else {
            self.time = self.advance_end;
            return Ok(None);
        };
        if self.advance_delivered >= LIMIT {
            return Err(EXCEEDED);
        }
        let Some((_, entry)) = self.queue.pop() else {
            self.time = self.advance_end;
            return Ok(None);
        };
        if let Some(interval) = entry.interval {
            self.queue.push(due + interval, 0, entry);
        }
        self.time = due;
        self.advance_delivered += 1;
        Ok(Some((entry.token, entry.interval.is_some())))
    }
}

fn write_json(value: &Value) -> String {
    let mut out = String::new();
    loom_compiler::json::write_value(value, &mut out);
    out
}

#[derive(Clone)]
pub struct BoundResponse {
    pub raw_json: String,
    pub value_json: Option<String>,
    pub failure_json: Option<String>,
    pub delay: Option<f64>,
    pub replies_json: String,
    pub publish_json: String,
}

#[derive(Clone)]
pub enum BoundScript {
    Single(BoundResponse),
    Sequence {
        raw_json: String,
        items: Vec<BoundResponse>,
    },
    Table(BTreeMap<String, BoundResponse>),
}

pub struct ReplyOutcome {
    pub matched: bool,
    pub exhausted: Option<String>,
    pub answer_json: Option<String>,
    pub response: Option<BoundResponse>,
}

impl ReplyOutcome {
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"matched\":");
        out.push_str(if self.matched { "true" } else { "false" });
        if let Some(exhausted) = &self.exhausted {
            out.push_str(",\"exhausted\":");
            loom_compiler::json::write_value(&Value::string(exhausted), &mut out);
        }
        if let Some(answer) = &self.answer_json {
            out.push_str(",\"answer\":");
            out.push_str(answer);
        }
        if let Some(response) = &self.response {
            if let Some(value) = &response.value_json {
                out.push_str(",\"value\":");
                out.push_str(value);
            }
            if let Some(failure) = &response.failure_json {
                out.push_str(",\"failure\":");
                out.push_str(failure);
            }
            if let Some(delay) = response.delay {
                out.push_str(",\"delay\":");
                loom_compiler::json::write_value(&Value::Double(delay), &mut out);
            }
            out.push_str(",\"replies\":");
            out.push_str(&response.replies_json);
            out.push_str(",\"publish\":");
            out.push_str(&response.publish_json);
        }
        out.push('}');
        out
    }
}

fn bound_messages_json(script: &Value, key: &str, live: bool) -> String {
    let publication = key == "publish";
    let one = script
        .get("reply")
        .filter(|_| !publication)
        .into_iter();
    let many = records(script.get(key)).iter();
    let mut messages = Vec::new();
    for item in one.chain(many) {
        if item.as_record().is_none() {
            continue;
        }
        let plan = item.reply(publication, live);
        let mut record = Record::empty();
        if let Some(message) = plan.error {
            if live {
                continue;
            }
            let mut issues = Vec::new();
            if plan.bad_delay && (!publication || item.get("value").is_some()) {
                issues.push(Value::string("delayMs is out of range"));
            }
            issues.push(Value::string(message));
            record.set("issues", Value::list(issues));
        } else {
            let payload_key = if publication { "value" } else { "args" };
            let payload = item.get(payload_key).cloned().unwrap_or(Value::Null);
            record.set("delay", Value::Double(plan.delay));
            if let Some(handler) = plan.handler {
                record.set("handler", Value::string(handler));
            }
            record.set("payload", payload);
        }
        messages.push(Value::Record(record));
    }
    write_json(&Value::list(messages))
}

fn bound_response(script: &Value, live: bool) -> BoundResponse {
    let form = script.envelope();
    let wait = if form.delayed {
        script.millis(live)
    } else {
        0.
    };
    let value_json = if form.whole {
        Some(write_json(script))
    } else {
        script.get("value").map(write_json)
    };
    let failure_json = script.get("error").map(write_json);
    BoundResponse {
        raw_json: write_json(script),
        value_json,
        failure_json,
        delay: delay(wait),
        replies_json: bound_messages_json(script, "replies", live),
        publish_json: bound_messages_json(script, "publish", live),
    }
}

#[derive(Default)]
pub struct MockBank {
    scripts: BTreeMap<String, BoundScript>,
    cursors: BTreeMap<String, usize>,
}

impl MockBank {
    pub fn bind(&mut self, scripts: &Record, live: bool) {
        self.scripts.clear();
        self.cursors.clear();
        for (name, script) in scripts.iter() {
            let bound = if let Some(sequence) = script.get("sequence") {
                BoundScript::Sequence {
                    raw_json: write_json(script),
                    items: records(Some(sequence))
                        .iter()
                        .map(|v| bound_response(v, live))
                        .collect(),
                }
            } else if !live
                && let Some(table) = script.get("byArgument").and_then(Value::as_record)
            {
                BoundScript::Table(
                    table
                        .iter()
                        .map(|(key, v)| (key.to_string(), bound_response(v, live)))
                        .collect(),
                )
            } else {
                BoundScript::Single(bound_response(script, live))
            };
            self.scripts.insert(name.to_string(), bound);
        }
    }

    pub fn reply(
        &mut self,
        name: &str,
        key: &str,
        arguments: &[Value],
        repeat_last: bool,
        advance: bool,
    ) -> ReplyOutcome {
        let Some(script) = self.scripts.get(name) else {
            return ReplyOutcome {
                matched: false,
                exhausted: None,
                answer_json: None,
                response: None,
            };
        };
        match script {
            BoundScript::Single(response) => ReplyOutcome {
                matched: true,
                exhausted: None,
                answer_json: Some(response.raw_json.clone()),
                response: Some(response.clone()),
            },
            BoundScript::Sequence { raw_json, items } => {
                let index = if advance {
                    let cursor = self.cursors.entry(key.to_owned()).or_insert(0);
                    select(cursor, items.len(), repeat_last)
                } else {
                    (!items.is_empty()).then_some(0)
                };
                if let Some(response) = index.and_then(|i| items.get(i)) {
                    ReplyOutcome {
                        matched: true,
                        exhausted: None,
                        answer_json: Some(response.raw_json.clone()),
                        response: Some(response.clone()),
                    }
                } else {
                    ReplyOutcome {
                        matched: false,
                        exhausted: (!repeat_last).then(|| {
                            format!("{name}: mock responses exhausted at call {}", items.len() + 1)
                        }),
                        answer_json: Some(raw_json.clone()),
                        response: None,
                    }
                }
            }
            BoundScript::Table(table) => {
                let argument = arguments.first().map(Value::text).unwrap_or_default();
                if let Some(response) = table.get(&argument) {
                    ReplyOutcome {
                        matched: true,
                        exhausted: None,
                        answer_json: Some(response.raw_json.clone()),
                        response: Some(response.clone()),
                    }
                } else {
                    ReplyOutcome {
                        matched: false,
                        exhausted: None,
                        answer_json: None,
                        response: None,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_distinguish_missing_values_from_explicit_nulls() {
        let plain = envelope(false, false, false, false, false);
        assert!(plain.whole && plain.immediate && !plain.delayed);
        let failure = envelope(false, false, false, false, true);
        assert!(failure.whole && failure.immediate && failure.delayed);
        let published = envelope(false, false, false, true, false);
        assert!(!published.whole && !published.immediate && published.delayed);
        assert_eq!(published, envelope(false, true, false, false, false));
        assert_eq!(published, envelope(false, false, true, false, false));
        let explicit = envelope(true, false, false, true, false);
        assert!(!explicit.whole && explicit.immediate && explicit.delayed);
        for millis in [f64::NAN, f64::INFINITY, -1., 0.] {
            assert_eq!(sleep(millis), 0.);
        }
        assert_eq!(sleep(3.25), 3.25);
        assert_eq!(sleep(4e6), 3.6e6);
    }

    #[test]
    fn strict_and_live_sequences() {
        let mut at = 0;
        assert_eq!(select(&mut at, 0, true), None);
        assert_eq!(select(&mut at, 2, false), Some(0));
        assert_eq!(select(&mut at, 2, false), Some(1));
        assert_eq!(select(&mut at, 2, false), None);
        assert_eq!(select(&mut at, 2, true), Some(1));
        assert_eq!(select(&mut at, 2, true), Some(1));
        assert_eq!(at, 2);
    }

    #[test]
    fn equal_deadlines_follow_clock_order_then_insertion() {
        let mut queue = Queue::default();
        queue.push(40., 3, "d");
        queue.push(40., 1, "b");
        let cancel = queue.push(10., 3, "never");
        queue.push(30., 7, "a");
        queue.push(40., 1, "c");
        queue.cancel(cancel);
        assert_eq!(queue.due(29.), None);
        assert_eq!(queue.due(30.), Some((30., 7)));
        for expected in ["a", "b", "c", "d"] {
            assert_eq!(queue.pop().unwrap().1, expected);
        }
        assert_eq!(queue.due(40.), None);
        let a = queue.push(20., 0, "a");
        let b = queue.push(5., 0, "b");
        let mut live = queue.drain();
        assert_eq!(live.pop(), Some((a, 20.)));
        assert_eq!(live.pop(), Some((b, 5.)));
        assert_eq!(queue.count(), 0);
        assert!(end(1., f64::NAN).is_err());
        assert!(end(1., 3_600_001.).is_err());
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;

    #[test]
    fn invalid_payload_precedes_delay_and_only_replies_expand_events() {
        let absent = message("", false, false, f64::NAN);
        assert!(!absent.valid && !absent.bad_delay);
        assert!(message("reply", false, false, -1.).bad_delay);
        assert!(!message("unused", true, false, 0.).valid);
        assert!(message("", true, false, -1.).bad_delay);
        let source = message("$event", true, true, 3_600_000.);
        assert!(source.valid && !source.event);
        let reply = message("$event", false, false, 50.);
        assert!(reply.valid && reply.event);
        assert_eq!(reply.millis, 50.);
    }
}

#[cfg(test)]
mod binding_tests {
    use loom_compiler::language::Fields;
    use super::*;

    fn record<const N: usize>(pairs: [(&str, Value); N]) -> Value {
        Value::Record(Record::from_pairs(
            pairs.into_iter().map(|(k, v)| (k.into(), v)),
        ))
    }

    #[test]
    fn sequence_and_argument_tables_select_the_script_before_planning() {
        let script = record([("value", Value::Int(9)), ("delayMs", Value::Int(40))]);
        let arguments = record([("byArgument", record([("x", script.clone())]))]);
        let strict = bind_script(&arguments, false);
        assert_eq!(strict.field("table").field("x").field("delay").as_double(), Some(40.));
        let live = bind_script(&arguments, true);
        assert_eq!(live.field("single").field("whole"), &Value::Bool(true));
        let sequence = record([
            ("byArgument", record([("x", script.clone())])),
            ("sequence", Value::list(vec![script, Value::Int(2)])),
        ]);
        let compiled = bind_script(&sequence, false);
        assert_eq!(compiled.field("sequence").as_list().unwrap().len(), 2);
        assert!(!compiled.contains("table"));
    }

    #[test]
    fn preserve_invalid_publication_precedence_and_live_delay_fallback() {
        let incomplete = record([("delayMs", Value::string("later"))]);
        let complete = record([
            ("delayMs", Value::string("later")),
            ("value", Value::Int(4)),
        ]);
        assert_eq!(incomplete.reply(true, false).first_error(), Some("delayMs is out of range"));
        let script = record([("publish", Value::list(vec![incomplete, complete]))]);
        let strict = response(&script, false);
        let messages = strict.field("publish").as_list().unwrap();
        assert!(!messages[0].contains("badDelay"));
        assert!(messages[1].contains("badDelay"));
        assert!(messages.iter().all(|m| m.contains("issue")));
        let live = response(&script, true);
        let messages = live.field("publish").as_list().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].field("index"), &Value::Int(1));
        assert_eq!(messages[0].field("delay").as_double(), Some(0.));
    }
}

#[cfg(test)]
mod mock_session_tests {
    use super::*;
    use loom_compiler::language::Fields;

    fn record<const N: usize>(pairs: [(&str, Value); N]) -> Value {
        Value::Record(Record::from_pairs(
            pairs.into_iter().map(|(k, v)| (k.into(), v)),
        ))
    }

    #[test]
    fn mock_clock_delivers_in_order_and_cancels_rearmed_timers() {
        let mut clock = MockClock::default();
        let repeat = clock.schedule_timer(true, 0.001);
        let once = clock.schedule_timer(false, 0.002);
        let mut log = Vec::new();
        clock.begin_advance(2.).unwrap();
        while let Some((token, _)) = clock.next_due().unwrap() {
            log.push(if token == repeat { "repeat" } else if token == once { "once" } else { "other" });
        }
        clock.cancel(repeat);
        clock.begin_advance(5.).unwrap();
        assert_eq!(clock.next_due().unwrap(), None);
        assert_eq!(log, vec!["repeat", "once", "repeat"]);
        assert_eq!(clock.time(), 7.);
        assert!(clock.begin_advance(f64::INFINITY).is_err());
        assert!(clock.begin_advance(-1.).is_err());
    }

    #[test]
    fn mock_clock_cancelling_inside_repeat_keeps_nested_timers_in_order() {
        let mut clock = MockClock::default();
        let repeat = clock.schedule_timer(true, 0.001);
        let once = clock.schedule_timer(false, 0.002);
        let mut nested = 0;
        let mut log = Vec::new();
        clock.begin_advance(2.).unwrap();
        while let Some((token, _)) = clock.next_due().unwrap() {
            if token == repeat {
                log.push("repeat");
                if clock.time() == 1. {
                    nested = clock.schedule_timer(false, 0.001);
                } else {
                    clock.cancel(repeat);
                }
            } else if token == once {
                log.push("once");
            } else if token == nested {
                log.push("nested");
            }
            log.push("settled");
        }
        assert_eq!(
            log,
            vec!["repeat", "settled", "once", "settled", "repeat", "settled", "nested", "settled"]
        );
        clock.begin_advance(10.).unwrap();
        assert_eq!(clock.next_due().unwrap(), None);
        assert_eq!(clock.time(), 12.);
    }

    #[test]
    fn mock_clock_virtual_deliveries_keep_deadline_and_insertion_order() {
        let mut clock = MockClock::default();
        let first = clock.schedule_timer(false, 0.020);
        let repeat = clock.schedule_timer(true, 0.010);
        let second = clock.schedule_timer(false, 0.020);
        let cancelled = clock.schedule_timer(false, 0.015);
        let early = clock.schedule_timer(false, 0.005);
        clock.cancel(cancelled);
        let mut nested = 0;
        let mut delivered = Vec::new();
        let mut drain = |clock: &mut MockClock, delivered: &mut Vec<&'static str>, ms: f64| {
            clock.begin_advance(ms).unwrap();
            while let Some((token, _)) = clock.next_due().unwrap() {
                if token == first {
                    delivered.push("first");
                    nested = clock.schedule_timer(false, 0.);
                } else if token == repeat {
                    delivered.push("repeat");
                } else if token == second {
                    delivered.push("second");
                } else if token == early {
                    delivered.push("early");
                } else if token == nested {
                    delivered.push("nested");
                } else {
                    delivered.push("cancelled");
                }
            }
        };
        drain(&mut clock, &mut delivered, 19.);
        assert_eq!(delivered, vec!["early", "repeat"]);
        drain(&mut clock, &mut delivered, 1.);
        assert_eq!(
            delivered,
            vec!["early", "repeat", "first", "second", "repeat", "nested"]
        );
        clock.cancel(repeat);
        drain(&mut clock, &mut delivered, 100.);
        assert_eq!(
            delivered,
            vec!["early", "repeat", "first", "second", "repeat", "nested"]
        );
    }

    #[test]
    fn mock_clock_enforces_delivery_limit() {
        let mut clock = MockClock::default();
        clock.schedule(0., Some(0.));
        clock.begin_advance(1.).unwrap();
        for _ in 0..LIMIT {
            assert!(clock.next_due().unwrap().is_some());
        }
        assert_eq!(clock.next_due().unwrap_err(), EXCEEDED);
    }

    #[test]
    fn mock_bank_resolves_single_sequence_table_exhaustion_and_messages() {
        let seq = record([(
            "sequence",
            Value::list(vec![
                record([("value", Value::Null)]),
                record([("error", Value::string("boom")), ("delayMs", Value::Int(15))]),
            ]),
        )]);
        let table = record([(
            "byArgument",
            record([("hit", record([("value", Value::Int(7))]))]),
        )]);
        let action = record([
            ("reply", record([("handler", Value::string("$event")), ("args", Value::list(vec![Value::Int(1)])), ("delayMs", Value::Int(5))])),
            ("replies", Value::list(vec![record([("handler", Value::string("done")), ("delayMs", Value::Int(-1))])])),
            ("publish", Value::list(vec![record([("value", Value::string("v")), ("delayMs", Value::Int(2))])])),
        ]);
        let scripts = Record::from_pairs([
            ("seq".into(), seq.clone()),
            ("tab".into(), table),
            ("act".into(), action),
        ]);
        let mut bank = MockBank::default();
        bank.bind(&scripts, false);

        let parse = |outcome: ReplyOutcome| {
            let text = outcome.to_json();
            loom_compiler::json::read(text.as_bytes(), 65_536, 52, true).unwrap()
        };

        let first = parse(bank.reply("seq", "seq", &[], false, true));
        assert_eq!(first.field("matched"), &Value::Bool(true));
        assert!(first.contains("value"));
        assert_eq!(first.field("value"), &Value::Null);

        let second = parse(bank.reply("seq", "seq", &[], false, true));
        assert_eq!(second.field("failure").as_str(), Some("boom"));
        assert_eq!(second.field("delay").as_double(), Some(15.));

        let third = parse(bank.reply("seq", "seq", &[], false, true));
        assert_eq!(third.field("matched"), &Value::Bool(false));
        assert_eq!(
            third.field("exhausted").as_str(),
            Some("seq: mock responses exhausted at call 3")
        );
        assert_eq!(third.field("answer"), &seq);

        let repeated = parse(bank.reply("seq", "seq", &[], true, true));
        assert_eq!(repeated.field("matched"), &Value::Bool(true));
        assert_eq!(repeated.field("failure").as_str(), Some("boom"));

        let peek = parse(bank.reply("seq", "seq", &[], false, false));
        assert_eq!(peek.field("matched"), &Value::Bool(true));
        assert_eq!(peek.field("value"), &Value::Null);

        let hit = parse(bank.reply("tab", "tab", &[Value::string("hit")], false, true));
        assert_eq!(hit.field("value"), &Value::Int(7));
        let miss = parse(bank.reply("tab", "tab", &[Value::string("miss")], false, true));
        assert_eq!(miss.field("matched"), &Value::Bool(false));
        assert!(!miss.contains("exhausted"));
        assert!(!miss.contains("answer"));

        let act = parse(bank.reply("act", "act", &[], false, true));
        assert!(!act.contains("value"));
        let replies = act.field("replies").as_list().unwrap();
        assert_eq!(replies.len(), 2);
        assert!(!replies[0].contains("handler"));
        assert_eq!(replies[0].field("delay").as_double(), Some(5.));
        assert_eq!(
            replies[1].field("issues").as_list().unwrap(),
            &[
                Value::string("delayMs is out of range"),
                Value::string("reply requires a handler and a valid delay")
            ]
        );
        let publish = act.field("publish").as_list().unwrap();
        assert_eq!(publish.len(), 1);
        assert_eq!(publish[0].field("payload").as_str(), Some("v"));
        assert_eq!(publish[0].field("delay").as_double(), Some(2.));
    }
}

