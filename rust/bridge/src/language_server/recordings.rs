use super::recording::Recording;
use loom_compiler::{Record, Value, json, language::Fields};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

fn written(value: &Value) -> String {
    let mut out = String::new();
    json::write_value(value, &mut out);
    out
}

pub(super) fn open(request: &Value) -> crate::LoomBridgeAnswer {
    crate::keep(
        |_| 0,
        || {
            let seconds = request.integer("seconds")?;
            let sensitive = request.field("sensitive").is_truthy();
            let secret_slots = request.field("secretSlots").is_truthy();
            let live = request.field("live").is_truthy();
            let slot_names = request
                .field("slotNames")
                .as_list()?
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            Recording::new(seconds, sensitive, secret_slots, live, slot_names)
                .ok()
                .map(Mutex::new)
        },
    )
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let id = request
        .integer("handle")
        .and_then(|n| u64::try_from(n).ok())
        .ok_or("missing recording handle")?;
    let handle = crate::find::<Mutex<Recording>>(id).ok_or("missing recording")?;
    let mut guard = handle.lock().unwrap_or_else(PoisonError::into_inner);
    let rec = &mut *guard;
    match request.string("action").ok_or("missing action")? {
        "event" => {
            let kind = request.string("kind").unwrap_or("");
            let name = request.string("name").unwrap_or("");
            let arguments = request.field("arguments").as_list().unwrap_or(&[]);
            rec.record_event(kind, name, arguments);
            Ok("true".into())
        }
        "capture" => {
            let now = request.field("time").as_finite_double().unwrap_or(0.0);
            let size = request.field("size").as_list().unwrap_or(&[]);
            let width = size.first().and_then(Value::as_finite_double).unwrap_or(0.0);
            let height = size.get(1).and_then(Value::as_finite_double).unwrap_or(0.0);
            let slots = request.field("slots").as_list().unwrap_or(&[]);
            let scroll_key = request.field("scrollKey");
            let rows = request.field("rows").as_list().unwrap_or(&[]);
            let (evicted, stored) = rec.capture(now, width, height, slots, scroll_key, rows);
            let mut out = Record::empty();
            out.set("evicted", Value::Int(evicted as i64));
            out.set("stored", Value::Bool(stored));
            Ok(written(&Value::Record(out)))
        }
        "detach" => {
            rec.detach();
            Ok("true".into())
        }
        "reset" => {
            rec.reset();
            Ok("true".into())
        }
        "summary" => {
            let recording = request.field("recording").is_truthy();
            Ok(written(&Value::Record(rec.summary(recording))))
        }
        "frames" => Ok(written(&rec.frames_value())),
        "export" => {
            let directory = request.string("directory").ok_or("missing directory")?;
            let path = rec.export(Path::new(directory))?;
            Ok(written(&Value::string(&path)))
        }
        "replayBegin" => {
            let index = request.integer("index");
            let direction = request.string("direction");
            Ok(written(&rec.replay_begin(index, direction)?))
        }
        "replayFinish" => {
            let step = request
                .integer("step")
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("missing step")?;
            let anonymize = request.field("anonymize").is_truthy();
            let recording = request.field("recording").is_truthy();
            let snapshot_rows = request.field("snapshotRows").as_list().unwrap_or(&[]);
            let detail_tree = request.field("detailTree").as_list().unwrap_or(&[]);
            Ok(written(&rec.replay_finish(
                step,
                anonymize,
                recording,
                snapshot_rows,
                detail_tree,
            )?))
        }
        _ => Err("unknown recording action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_bridge_handles_open_capture_replay_anonymize_and_export() {
        let mut init = Record::empty();
        init.set("seconds", Value::Int(1));
        init.set("sensitive", Value::Bool(false));
        init.set("secretSlots", Value::Bool(false));
        init.set("live", Value::Bool(false));
        init.set("slotNames", Value::list(vec![Value::string("n"), Value::string("label")]));
        let opened = open(&Value::Record(init));
        assert!(opened.id > 0);
        let id = opened.id as i64;

        let ask = |action: &str, extra: Vec<(&str, Value)>| -> Result<Value, String> {
            let mut req = Record::empty();
            req.set("handle", Value::Int(id));
            req.set("action", Value::string(action));
            for (k, v) in extra {
                req.set(k, v);
            }
            call(&Value::Record(req)).map(|text| json::parse(&text).unwrap())
        };

        let mut row = Record::empty();
        row.set("kind", Value::string("text"));
        row.set("id", Value::string("name"));
        row.set("text", Value::string("Bob"));
        row.set("depth", Value::Int(0));
        row.set("frame", Value::list(vec![Value::Int(0), Value::Int(0), Value::Int(120), Value::Int(20)]));
        let rows = Value::list(vec![Value::Record(row)]);

        for step in 1..=3 {
            let _ = ask("event", vec![
                ("kind", Value::string("input")),
                ("name", Value::string("advance")),
                ("arguments", Value::list(vec![])),
            ])
            .unwrap();
            let cap = ask("capture", vec![
                ("time", Value::Double(step as f64)),
                ("size", Value::list(vec![Value::Double(320.0), Value::Double(240.0)])),
                ("slots", Value::list(vec![Value::Int(step + 1), Value::string("Bob")])),
                ("scrollKey", Value::Null),
                ("rows", rows.clone()),
            ])
            .unwrap();
            assert_eq!(cap.field("stored"), &Value::Bool(true));
        }

        let frames = ask("frames", vec![]).unwrap();
        assert_eq!(frames.as_list().unwrap().len(), 2);

        let begin = ask("replayBegin", vec![("index", Value::Int(-1))]).unwrap();
        assert_eq!(begin.integer("step"), Some(1));
        let last = ask("replayFinish", vec![
            ("step", Value::Int(1)),
            ("anonymize", Value::Bool(false)),
            ("recording", Value::Bool(false)),
            ("snapshotRows", rows.clone()),
            ("detailTree", rows.clone()),
        ])
        .unwrap();
        assert_eq!(last.field("matched"), &Value::Bool(true));
        assert_eq!(last.field("state").integer("n"), Some(4));

        let prior_begin = ask("replayBegin", vec![("direction", Value::string("back"))]).unwrap();
        assert_eq!(prior_begin.integer("step"), Some(0));
        let prior = ask("replayFinish", vec![
            ("step", Value::Int(0)),
            ("anonymize", Value::Bool(true)),
            ("recording", Value::Bool(false)),
            ("snapshotRows", rows.clone()),
            ("detailTree", rows),
        ])
        .unwrap();
        assert_eq!(prior.field("state").string("label"), Some("xxx"));

        let dir = std::env::temp_dir().join(format!("loom-rec-bridge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let exported = ask("export", vec![("directory", Value::string(&dir.to_string_lossy()))]).unwrap();
        let path = exported.as_str().unwrap();
        let written = json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(written.field("anonymized"), &Value::Bool(true));
        assert_eq!(written.field("steps").as_list().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(crate::free(opened.id));
    }
}
