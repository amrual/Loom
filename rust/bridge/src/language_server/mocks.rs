use super::deliveries::{self, MockBank, MockClock};
use loom_compiler::{Record, Value, json, language::Fields};
use std::sync::Mutex;

#[derive(Default)]
struct MockState {
    clock: MockClock,
    bank: MockBank,
}

fn encode(value: &Value) -> String {
    let mut out = String::new();
    json::write_value(value, &mut out);
    out
}

pub(super) fn open() -> crate::LoomBridgeAnswer {
    crate::keep(|_| 0, || Some(Mutex::new(MockState::default())))
}

fn state(request: &Value) -> Result<std::sync::Arc<Mutex<MockState>>, String> {
    let id = request
        .integer("handle")
        .and_then(|n| u64::try_from(n).ok())
        .ok_or("missing mock handle")?;
    crate::find::<Mutex<MockState>>(id).ok_or_else(|| "unknown mock handle".into())
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let action = request.string("action").ok_or("missing mock action")?;
    if action == "sleep" {
        let raw = request.field("ms").as_finite_double().unwrap_or(0.);
        return Ok(encode(&Value::Double(deliveries::sleep(raw))));
    }
    let handle = state(request)?;
    let mut guard = handle.lock().map_err(|_| "mock session unavailable")?;
    match action {
        "bind" => {
            let live = request.field("live").is_truthy();
            let scripts = request
                .field("scripts")
                .as_record()
                .ok_or("missing scripts")?;
            guard.bank.bind(scripts, live);
            Ok("true".into())
        }
        "reply" => {
            let name = request.string("name").ok_or("missing name")?;
            let key = request.string("key").unwrap_or(name);
            let arguments = request.field("arguments").as_list().unwrap_or(&[]);
            let repeat_last = request.field("repeatLast").is_truthy();
            let advance = !request.contains("advance") || request.field("advance").is_truthy();
            let outcome = guard
                .bank
                .reply(name, key, arguments, repeat_last, advance);
            Ok(outcome.to_json())
        }
        "schedule" => {
            let delay = request.field("delay").as_finite_double().unwrap_or(0.);
            let token = guard.clock.schedule(delay, None);
            Ok(encode(&Value::Int(token as i64)))
        }
        "scheduleTimer" => {
            let every = request.field("every").is_truthy();
            let seconds = request.field("seconds").as_finite_double().unwrap_or(0.);
            let token = guard.clock.schedule_timer(every, seconds);
            Ok(encode(&Value::Int(token as i64)))
        }
        "cancel" => {
            let token = request
                .integer("token")
                .and_then(|n| u64::try_from(n).ok())
                .ok_or("missing token")?;
            guard.clock.cancel(token);
            Ok(String::new())
        }
        "advanceStart" => {
            let ms = request
                .field("ms")
                .as_finite_double()
                .unwrap_or(f64::NAN);
            guard.clock.begin_advance(ms).map_err(str::to_owned)?;
            Ok(String::new())
        }
        "advanceNext" => {
            let next = guard.clock.next_due().map_err(str::to_owned)?;
            let mut reply = Record::empty();
            reply.set("time", Value::Double(guard.clock.time()));
            if let Some((token, repeating)) = next {
                reply.set("done", Value::Bool(false));
                reply.set("token", Value::Int(token as i64));
                reply.set("repeating", Value::Bool(repeating));
            } else {
                reply.set("done", Value::Bool(true));
            }
            Ok(encode(&Value::Record(reply)))
        }
        _ => Err("unknown mock action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(pairs: &[(&str, Value)]) -> Result<Value, String> {
        let mut record = Record::empty();
        for (k, v) in pairs {
            record.set(k, v.clone());
        }
        let text = call(&Value::Record(record))?;
        if text.is_empty() {
            return Ok(Value::Null);
        }
        Ok(json::read(text.as_bytes(), 65_536, 52, true).unwrap())
    }

    #[test]
    fn mock_bridge_runs_bind_reply_sleep_and_clock_lifecycle() {
        let opened = open();
        assert_eq!(opened.state, 0);
        let handle = opened.id as i64;

        let sleep_ok = req(&[("action", Value::string("sleep")), ("ms", Value::Double(5_000_000.))]).unwrap();
        assert_eq!(sleep_ok.as_double(), Some(3_600_000.));
        let sleep_nan = req(&[("action", Value::string("sleep")), ("ms", Value::string("nan"))]).unwrap();
        assert_eq!(sleep_nan.as_double(), Some(0.));

        let mut scripts = Record::empty();
        let mut seq = Record::empty();
        seq.set("sequence", Value::list(vec![Value::Int(1), Value::Int(2)]));
        scripts.set("api.get", Value::Record(seq));
        assert_eq!(
            req(&[
                ("handle", Value::Int(handle)),
                ("action", Value::string("bind")),
                ("live", Value::Bool(false)),
                ("scripts", Value::Record(scripts)),
            ])
            .unwrap(),
            Value::Bool(true)
        );

        let r1 = req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("reply")),
            ("name", Value::string("api.get")),
            ("key", Value::string("api.get")),
            ("arguments", Value::list(vec![])),
            ("repeatLast", Value::Bool(false)),
        ])
        .unwrap();
        assert_eq!(r1.field("value"), &Value::Int(1));

        let t1 = req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("scheduleTimer")),
            ("every", Value::Bool(true)),
            ("seconds", Value::Double(0.001)),
        ])
        .unwrap()
        .as_int()
        .unwrap();
        req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("advanceStart")),
            ("ms", Value::Double(2.)),
        ])
        .unwrap();
        let step1 = req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("advanceNext")),
        ])
        .unwrap();
        assert_eq!(step1.field("done"), &Value::Bool(false));
        assert_eq!(step1.field("token"), &Value::Int(t1));
        assert_eq!(step1.field("repeating"), &Value::Bool(true));
        assert_eq!(step1.field("time").as_double(), Some(1.));

        req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("cancel")),
            ("token", Value::Int(t1)),
        ])
        .unwrap();
        let step2 = req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("advanceNext")),
        ])
        .unwrap();
        assert_eq!(step2.field("done"), &Value::Bool(true));
        assert_eq!(step2.field("time").as_double(), Some(2.));

        assert!(req(&[
            ("handle", Value::Int(handle)),
            ("action", Value::string("advanceStart")),
            ("ms", Value::string("infinity")),
        ])
        .is_err());

        crate::loom_bridge_free(opened.id);
    }
}
