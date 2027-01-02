use loom_compiler::{Record, Value, json, language::Fields};
use loom_strings::characters;
use std::collections::VecDeque;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_PENDING_EVENTS: usize = 256;
const MAX_PENDING_BYTES: usize = 524_288;
const MAX_FRAME_BYTES: usize = 2 << 20;
const MAX_FRAMES: usize = 600;
const MAX_STORAGE_BYTES: usize = 8 << 20;
const SNAPSHOT_ROWS: usize = 512;
const VALUE_DEPTH: isize = 32;
const STRING_BYTES: usize = 1 << 20;
const COLLECTION_LIMIT: usize = 100_000;

static EXPORT_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq)]
pub enum StoredValue {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
    List(Vec<StoredValue>),
    Record(Vec<(String, StoredValue)>),
}

impl StoredValue {
    pub fn from_value(value: &Value) -> Self {
        match value {
            Value::Null | Value::LongList(_) => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Int(i) => Self::Int(*i),
            Value::Double(d) => Self::Double(*d),
            Value::String(s) => Self::String(s.to_string()),
            Value::List(items) => Self::List(items.iter().map(Self::from_value).collect()),
            Value::Record(fields) => Self::Record(
                fields
                    .iter()
                    .map(|(k, v)| (k.to_string(), Self::from_value(v)))
                    .collect(),
            ),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => Value::Int(*i),
            Self::Double(d) => Value::Double(*d),
            Self::String(s) => Value::string(s),
            Self::List(items) => Value::list(items.iter().map(Self::to_value).collect()),
            Self::Record(fields) => Value::Record(Record::from_pairs(
                fields.iter().map(|(k, v)| (k.as_str().into(), v.to_value())),
            )),
        }
    }

    fn record_get(&self, key: &str) -> Option<&StoredValue> {
        let Self::Record(fields) = self else {
            return None;
        };
        fields.iter().rev().find_map(|(k, v)| (k == key).then_some(v))
    }

    fn as_str(&self) -> Option<&str> {
        if let Self::String(s) = self {
            Some(s.as_str())
        } else {
            None
        }
    }

    pub fn trace_size(&self, limit: usize) -> Option<usize> {
        let mut remaining = isize::try_from(limit).ok()?;
        charge(self, &mut remaining, VALUE_DEPTH)
            .then(|| (isize::try_from(limit).unwrap_or(0) - remaining) as usize)
    }

    pub fn masked(&self) -> Value {
        match self {
            Self::String(text) => Value::string(&"x".repeat(characters(text).count())),
            Self::List(items) => Value::list(items.iter().map(Self::masked).collect()),
            Self::Record(fields) => {
                let mut pairs: Vec<(&str, &StoredValue)> =
                    fields.iter().map(|(k, v)| (k.as_str(), v)).collect();
                pairs.sort_by(|a, b| a.0.cmp(b.0));
                Value::list(
                    pairs
                        .into_iter()
                        .map(|(k, v)| {
                            Value::list(vec![
                                Value::string(&"x".repeat(characters(k).count())),
                                v.masked(),
                            ])
                        })
                        .collect(),
                )
            }
            _ => self.to_value(),
        }
    }
}

fn charge(value: &StoredValue, remaining: &mut isize, depth: isize) -> bool {
    *remaining -= 16;
    if *remaining < 0 || depth < 0 {
        return false;
    }
    match value {
        StoredValue::String(text) => {
            if text.len() > STRING_BYTES {
                return false;
            }
            *remaining -= text.len() as isize;
        }
        StoredValue::List(items) => {
            if items.len() > COLLECTION_LIMIT {
                return false;
            }
            for item in items {
                if !charge(item, remaining, depth - 1) {
                    return false;
                }
            }
        }
        StoredValue::Record(fields) => {
            if fields.len() > COLLECTION_LIMIT {
                return false;
            }
            for (key, item) in fields {
                if key.len() > STRING_BYTES {
                    return false;
                }
                *remaining -= key.len() as isize;
                if !charge(item, remaining, depth - 1) {
                    return false;
                }
            }
        }
        _ => {}
    }
    *remaining >= 0
}

#[derive(Clone, Debug)]
struct Frame {
    time: f64,
    width: f64,
    height: f64,
    slots: Vec<StoredValue>,
    events: Vec<StoredValue>,
    geometry: Vec<Vec<i64>>,
    content: Option<u64>,
    bytes: usize,
}

pub struct Recording {
    seconds: i64,
    live: bool,
    slot_names: Vec<String>,
    pending: Vec<StoredValue>,
    pending_bytes: usize,
    storage: usize,
    frames: VecDeque<Frame>,
    dropped: usize,
    cursor: usize,
}

fn fnv_write(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

pub fn snapshot(rows: &[Value]) -> (Vec<Vec<i64>>, Option<u64>) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut geometry = Vec::new();
    for row in rows.iter().take(SNAPSHOT_ROWS) {
        for key in ["kind", "id", "text"] {
            if let Some(text) = row.string(key) {
                fnv_write(&mut hash, &[1]);
                fnv_write(&mut hash, &(text.len() as u64).to_le_bytes());
                fnv_write(&mut hash, text.as_bytes());
            } else {
                fnv_write(&mut hash, &[0]);
            }
        }
        if let Some(depth) = row.field("depth").as_int() {
            fnv_write(&mut hash, &[1]);
            fnv_write(&mut hash, &depth.to_le_bytes());
        } else {
            fnv_write(&mut hash, &[0]);
        }
        if let Some(value) = row.field("value").as_double() {
            let normalized = if value == 0.0 { 0.0 } else { value };
            fnv_write(&mut hash, &[1]);
            fnv_write(&mut hash, &normalized.to_bits().to_le_bytes());
        } else {
            fnv_write(&mut hash, &[0]);
        }
        if let Value::Bool(tappable) = row.field("tappable") {
            fnv_write(&mut hash, &[1, u8::from(*tappable)]);
        } else {
            fnv_write(&mut hash, &[0]);
        }
        if let Some(list) = row.field("frame").as_list() {
            let coords: Option<Vec<i64>> = list.iter().map(Value::as_int).collect();
            if let Some(coords) = coords {
                geometry.push(coords);
            }
        }
    }
    let content = (rows.len() <= SNAPSHOT_ROWS).then_some(hash);
    (geometry, content)
}

pub fn masked_events(events: &[StoredValue]) -> Value {
    let items = events
        .iter()
        .filter_map(|event| {
            let StoredValue::Record(_) = event else {
                return None;
            };
            let kind = event.record_get("kind").and_then(StoredValue::as_str).unwrap_or("");
            let arguments = event
                .record_get("arguments")
                .map(StoredValue::masked)
                .unwrap_or(Value::Null);
            let mut rec = Record::empty();
            rec.set("arguments", arguments);
            rec.set("kind", Value::string(kind));
            Some(Value::Record(rec))
        })
        .collect();
    Value::list(items)
}

impl Recording {
    pub fn new(
        seconds: i64,
        sensitive: bool,
        secret_slots: bool,
        live: bool,
        slot_names: Vec<String>,
    ) -> Result<Self, String> {
        if !(1..=60).contains(&seconds) || sensitive || secret_slots {
            return Err(
                "Recording requires a non-sensitive screen and a duration of 1 to 60 seconds"
                    .into(),
            );
        }
        Ok(Self {
            seconds,
            live,
            slot_names,
            pending: Vec::new(),
            pending_bytes: 0,
            storage: 0,
            frames: VecDeque::new(),
            dropped: 0,
            cursor: 0,
        })
    }

    pub fn record_event(&mut self, kind: &str, name: &str, arguments: &[Value]) {
        let event = StoredValue::Record(vec![
            ("kind".into(), StoredValue::String(kind.into())),
            ("name".into(), StoredValue::String(name.into())),
            (
                "arguments".into(),
                StoredValue::List(arguments.iter().map(StoredValue::from_value).collect()),
            ),
        ]);
        let Some(room) = MAX_PENDING_BYTES.checked_sub(self.pending_bytes) else {
            self.dropped += 1;
            return;
        };
        if self.pending.len() >= MAX_PENDING_EVENTS {
            self.dropped += 1;
            return;
        }
        let Some(bytes) = event.trace_size(room) else {
            self.dropped += 1;
            return;
        };
        self.pending_bytes += bytes;
        self.pending.push(event);
    }

    pub fn capture(
        &mut self,
        now: f64,
        width: f64,
        height: f64,
        slots: &[Value],
        scroll_key: &Value,
        rows: &[Value],
    ) -> (usize, bool) {
        let pending = std::mem::take(&mut self.pending);
        let pending_bytes = std::mem::take(&mut self.pending_bytes);
        let stored_slots: Vec<StoredValue> = slots.iter().map(StoredValue::from_value).collect();
        let envelope = StoredValue::List(vec![
            StoredValue::List(stored_slots.clone()),
            StoredValue::from_value(scroll_key),
        ]);
        let Some(bytes) = envelope.trace_size(MAX_FRAME_BYTES) else {
            self.dropped += 1;
            return (0, false);
        };
        let (geometry, content) = snapshot(rows);
        let size_bytes = bytes + pending_bytes + 256 + geometry.len() * 80;
        let mut evicted = 0;
        while let Some(first) = self.frames.front() {
            if now - first.time > self.seconds as f64
                || self.frames.len() >= MAX_FRAMES
                || self.storage + size_bytes > MAX_STORAGE_BYTES
            {
                let removed = self.frames.pop_front().unwrap();
                self.storage = self.storage.saturating_sub(removed.bytes);
                self.cursor = self.cursor.saturating_sub(1);
                evicted += 1;
            } else {
                break;
            }
        }
        self.frames.push_back(Frame {
            time: now,
            width,
            height,
            slots: stored_slots,
            events: pending,
            geometry,
            content,
            bytes: size_bytes,
        });
        self.storage += size_bytes;
        (evicted, true)
    }

    pub fn detach(&mut self) {
        self.pending.clear();
        self.pending_bytes = 0;
    }

    pub fn reset(&mut self) {
        self.detach();
        self.frames.clear();
        self.storage = 0;
        self.cursor = 0;
    }

    pub fn summary(&self, recording: bool) -> Record {
        let mut out = Record::empty();
        out.set("dropped", Value::Int(self.dropped as i64));
        out.set("frames", Value::Int(self.frames.len() as i64));
        out.set("mode", Value::string(if self.live { "local" } else { "mock" }));
        out.set("recording", Value::Bool(recording));
        out.set("seconds", Value::Int(self.seconds));
        out
    }

    pub fn frames_value(&self) -> Value {
        Value::list(
            self.frames
                .iter()
                .map(|frame| {
                    let mut item = Record::empty();
                    item.set("width", Value::Double(frame.width));
                    item.set("height", Value::Double(frame.height));
                    item.set(
                        "slots",
                        Value::list(frame.slots.iter().map(StoredValue::to_value).collect()),
                    );
                    item.set(
                        "events",
                        Value::list(frame.events.iter().map(StoredValue::to_value).collect()),
                    );
                    Value::Record(item)
                })
                .collect(),
        )
    }

    fn state_record(&self, slots: &[StoredValue], mask: bool) -> Value {
        let mut map = Record::empty();
        for (name, slot) in self.slot_names.iter().zip(slots.iter()) {
            map.set(name, if mask { slot.masked() } else { slot.to_value() });
        }
        Value::Record(map)
    }

    pub fn export(&self, directory: &Path) -> Result<String, String> {
        let Some(first) = self.frames.front() else {
            return Err("No recorded frames".into());
        };
        let t0 = first.time;
        let rows: Vec<Value> = self
            .frames
            .iter()
            .map(|frame| {
                let mut row = Record::empty();
                row.set("events", masked_events(&frame.events));
                row.set(
                    "frames",
                    Value::list(
                        frame
                            .geometry
                            .iter()
                            .map(|rect| Value::list(rect.iter().map(|&n| Value::Int(n)).collect()))
                            .collect(),
                    ),
                );
                row.set("ms", Value::Int(((frame.time - t0) * 1000.0) as i64));
                row.set(
                    "size",
                    Value::list(vec![Value::Double(frame.width), Value::Double(frame.height)]),
                );
                row.set(
                    "state",
                    Value::list(frame.slots.iter().map(StoredValue::masked).collect()),
                );
                Value::Record(row)
            })
            .collect();
        let mut payload = Record::empty();
        payload.set("anonymized", Value::Bool(true));
        payload.set("steps", Value::list(rows));
        let mut text = String::new();
        json::write_value(&Value::Record(payload), &mut text);
        create_private_dir(directory)?;
        let file = unique_export_file(directory, text.as_bytes())?;
        Ok(file.to_string_lossy().into_owned())
    }

    pub fn replay_begin(
        &self,
        index: Option<i64>,
        direction: Option<&str>,
    ) -> Result<Value, String> {
        let mut next = index.unwrap_or(0);
        if let Some(dir) = direction {
            if dir != "back" && dir != "forward" {
                return Err("Expected back or forward".into());
            }
            next = self.cursor as i64 + if dir == "back" { -1 } else { 1 };
        }
        if next == -1 && direction.is_none() {
            next = self.frames.len() as i64 - 1;
        }
        let Ok(idx) = usize::try_from(next) else {
            return Err(format!("No frame at step {next}, retained {}", self.frames.len()));
        };
        let Some(frame) = self.frames.get(idx) else {
            return Err(format!("No frame at step {next}, retained {}", self.frames.len()));
        };
        let mut out = Record::empty();
        out.set("step", Value::Int(idx as i64));
        out.set("width", Value::Double(frame.width));
        out.set("height", Value::Double(frame.height));
        out.set("state", self.state_record(&frame.slots, false));
        out.set(
            "slots",
            Value::list(frame.slots.iter().map(StoredValue::to_value).collect()),
        );
        out.set(
            "events",
            Value::list(frame.events.iter().map(StoredValue::to_value).collect()),
        );
        Ok(Value::Record(out))
    }

    pub fn replay_finish(
        &mut self,
        step: usize,
        anonymize: bool,
        recording: bool,
        snapshot_rows: &[Value],
        detail_tree: &[Value],
    ) -> Result<Value, String> {
        let Some(first_time) = self.frames.front().map(|f| f.time) else {
            return Err(format!("No frame at step {step}, retained 0"));
        };
        let Some(frame) = self.frames.get(step).cloned() else {
            return Err(format!("No frame at step {step}, retained {}", self.frames.len()));
        };
        self.cursor = step;
        let (layout_geometry, layout_content) = snapshot(snapshot_rows);
        let complete = frame.content.is_some() && layout_content.is_some();
        let geometry_matched = frame.geometry == layout_geometry;
        let matched = frame.content.is_some()
            && frame.content == layout_content
            && geometry_matched;
        let mask = anonymize || self.live;
        let mut reply = self.summary(recording);
        reply.set("step", Value::Int(step as i64));
        reply.set("ms", Value::Int(((frame.time - first_time) * 1000.0) as i64));
        reply.set(
            "size",
            Value::list(vec![Value::Double(frame.width), Value::Double(frame.height)]),
        );
        reply.set("complete", Value::Bool(complete));
        reply.set("geometryMatched", Value::Bool(geometry_matched));
        reply.set("matched", Value::Bool(matched));
        reply.set("anonymized", Value::Bool(mask));
        reply.set("state", self.state_record(&frame.slots, mask));
        reply.set(
            "events",
            if mask {
                masked_events(&frame.events)
            } else {
                Value::list(frame.events.iter().map(StoredValue::to_value).collect())
            },
        );
        let tree = if mask {
            Value::list(
                detail_tree
                    .iter()
                    .map(|row| {
                        let mut kept = Record::empty();
                        if let Some(fields) = row.as_record() {
                            for key in ["depth", "frame", "kind"] {
                                if let Some(value) = fields.get(key) {
                                    kept.set(key, value.clone());
                                }
                            }
                        }
                        Value::Record(kept)
                    })
                    .collect(),
            )
        } else {
            Value::list(detail_tree.to_vec())
        };
        reply.set("tree", tree);
        Ok(Value::Record(reply))
    }
}

fn create_private_dir(directory: &Path) -> Result<(), String> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory).map_err(|e| e.to_string())
}

fn unique_export_file(directory: &Path, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    for _ in 0..16 {
        let seq = EXPORT_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!("{pid}-{nanos}-{seq}.json"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(bytes).map_err(|e| e.to_string())?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("Could not save recording".into()),
        }
    }
    let _ = fs::metadata(directory);
    Err("Could not save recording".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str) -> Value {
        let mut rec = Record::empty();
        rec.set("kind", Value::string("text"));
        rec.set("id", Value::string("name"));
        rec.set("text", Value::string(label));
        rec.set("depth", Value::Int(0));
        rec.set(
            "frame",
            Value::list(vec![Value::Int(0), Value::Int(0), Value::Int(120), Value::Int(20)]),
        );
        Value::Record(rec)
    }

    #[test]
    fn recording_rejects_sensitive_secret_and_out_of_range_durations() {
        assert!(Recording::new(10, true, false, false, vec![]).is_err());
        assert!(Recording::new(10, false, true, false, vec![]).is_err());
        assert!(Recording::new(0, false, false, false, vec![]).is_err());
        assert!(Recording::new(61, false, false, false, vec![]).is_err());
        assert!(Recording::new(1, false, false, false, vec![]).is_ok());
        assert!(Recording::new(60, false, false, false, vec![]).is_ok());
    }

    #[test]
    fn recording_evicts_frames_outside_window_and_caps_pending_events() {
        let mut rec =
            Recording::new(1, false, false, false, vec!["n".into(), "label".into()]).unwrap();
        for i in 0..260 {
            rec.record_event("input", "advance", &[Value::Int(i)]);
        }
        assert_eq!(rec.dropped, 4);
        assert_eq!(rec.pending.len(), MAX_PENDING_EVENTS);

        let mut total_evicted = 0;
        for step in 1..=3 {
            let (evicted, stored) = rec.capture(
                step as f64,
                320.0,
                240.0,
                &[Value::Int(step + 1), Value::string("Bob")],
                &Value::Null,
                &[row("Bob")],
            );
            assert!(stored);
            total_evicted += evicted;
        }
        assert_eq!(total_evicted, 1);
        assert_eq!(rec.frames.len(), 2);
        rec.detach();
        assert!(rec.pending.is_empty());
    }

    #[test]
    fn recording_replays_last_backward_and_forward_with_snapshot_matching() {
        let mut rec =
            Recording::new(1, false, false, false, vec!["n".into(), "label".into()]).unwrap();
        for step in 1..=3 {
            rec.record_event("input", "advance", &[Value::string("secret")]);
            rec.capture(
                step as f64,
                320.0,
                240.0,
                &[Value::Int(step + 1), Value::string("Bob")],
                &Value::Null,
                &[row("Bob")],
            );
        }
        let begin = rec.replay_begin(Some(-1), None).unwrap();
        assert_eq!(begin.integer("step"), Some(1));
        assert_eq!(begin.field("state").integer("n"), Some(4));
        assert_eq!(begin.field("state").string("label"), Some("Bob"));

        let last = rec
            .replay_finish(1, false, false, &[row("Bob")], &[row("Bob")])
            .unwrap();
        assert_eq!(last.integer("step"), Some(1));
        assert_eq!(last.field("matched"), &Value::Bool(true));
        assert_eq!(last.field("geometryMatched"), &Value::Bool(true));
        assert_eq!(last.field("complete"), &Value::Bool(true));
        assert_eq!(last.field("state").integer("n"), Some(4));
        assert_eq!(last.field("state").string("label"), Some("Bob"));

        let prior_begin = rec.replay_begin(None, Some("back")).unwrap();
        assert_eq!(prior_begin.integer("step"), Some(0));
        let prior = rec
            .replay_finish(0, true, false, &[row("Bob")], &[row("Bob")])
            .unwrap();
        assert_eq!(prior.integer("step"), Some(0));
        assert_eq!(prior.field("anonymized"), &Value::Bool(true));
        assert_eq!(prior.field("state").string("label"), Some("xxx"));
        let tree_row = prior.field("tree").as_list().unwrap()[0].as_record().unwrap();
        let mut keys: Vec<&str> = tree_row.iter().map(|(k, _)| &**k).collect();
        keys.sort();
        assert_eq!(keys, ["depth", "frame", "kind"]);

        assert!(rec.replay_begin(None, Some("back")).is_err());
        assert!(rec.replay_begin(None, Some("sideways")).is_err());
        let forward_begin = rec.replay_begin(None, Some("forward")).unwrap();
        assert_eq!(forward_begin.integer("step"), Some(1));
    }

    #[test]
    fn recording_masks_unicode_records_and_exports_anonymized_private_file() {
        let mut rec = Recording::new(10, false, false, false, vec!["title".into(), "meta".into()])
            .unwrap();
        let mut meta = Record::empty();
        meta.set("b", Value::string("Amélie"));
        meta.set("a", Value::Int(7));
        rec.record_event("input", "tap", &[Value::string("Amélie")]);
        rec.capture(
            1.0,
            200.0,
            100.0,
            &[Value::string("Amélie"), Value::Record(meta)],
            &Value::Null,
            &[row("Amélie")],
        );
        let dir = std::env::temp_dir().join(format!("loom-rec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = rec.export(&dir).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(!content.contains("Amélie"));
        let parsed = json::parse(&content).unwrap();
        assert_eq!(parsed.field("anonymized"), &Value::Bool(true));
        let steps = parsed.field("steps").as_list().unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].field("state").as_list().unwrap()[0], Value::string("xxxxxx"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recording_snapshot_omits_content_hash_beyond_512_rows() {
        let rows: Vec<Value> = (0..513).map(|_| row("x")).collect();
        let (geometry, content) = snapshot(&rows);
        assert_eq!(geometry.len(), 512);
        assert!(content.is_none());
        let (small_geom, small_content) = snapshot(&rows[..512]);
        assert_eq!(small_geom.len(), 512);
        assert!(small_content.is_some());
    }
}
