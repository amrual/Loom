#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Way {
    #[default]
    None,
    RustOnly,
    Refill,
    WholePage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageKind {
    Frame,
    Prepare,
    Update,
    Text,
    Images,
    Draw,
}

mod inner {
    use super::{StageKind, Way};
    use std::{
        cell::RefCell,
        collections::{BTreeMap, HashMap, HashSet},
        fmt::Write,
        time::Instant,
    };

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Ask {
        pub source: &'static str,
        pub page: u64,
        pub reason: u32,
        pub merged: bool,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct WorkCount {
        pub touched: u32,
        pub changed: u32,
    }

    impl WorkCount {
        pub fn waste(self) -> u32 {
            self.touched.saturating_sub(self.changed)
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct KindWork {
        pub touched: u32,
        pub changed: u32,
    }

    impl KindWork {
        pub fn waste(self) -> u32 {
            self.touched.saturating_sub(self.changed)
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct StagesUs {
        pub frame: u32,
        pub prepare: u32,
        pub update: u32,
        pub text: u32,
        pub images: u32,
        pub draw: u32,
        pub total: u32,
        pub gap: u32,
    }

    #[derive(Clone, Debug, Default)]
    pub struct FrameRecord {
        pub index: u32,
        pub time_s: f64,
        pub way: Way,
        pub asks: Vec<Ask>,
        pub placed: WorkCount,
        pub text_shaped: WorkCount,
        pub picture_resolved: WorkCount,
        pub picture_uploaded: WorkCount,
        pub clock_started: WorkCount,
        pub layer_painted: WorkCount,
        pub by_kind: BTreeMap<&'static str, KindWork>,
        pub stages: StagesUs,
        pub frame0_asks: u32,
        pub clock_drops: u32,
        pub clock_restarts_create: u32,
        pub clock_restarts_back: u32,
        pub last_back: Option<(String, usize, usize, usize)>,
        pub unknown_sources: u32,
    }

    impl FrameRecord {
        pub fn lost_refreshes(&self) -> u32 {
            let gap_ms = f64::from(self.stages.gap) / 1000.;
            if gap_ms > 16.7 && gap_ms < 200. {
                ((gap_ms / 11.1).round() as i64 - 1).max(0) as u32
            } else {
                0
            }
        }

        pub fn primary_source(&self) -> String {
            let mut tags = Vec::new();
            for ask in &self.asks {
                let tag = match (ask.page != 0, ask.reason != 0) {
                    (true, true) => format!("{}:p{}:r{}", ask.source, ask.page, ask.reason),
                    (false, true) => format!("{}:r{}", ask.source, ask.reason),
                    (true, false) => format!("{}:p{}", ask.source, ask.page),
                    (false, false) => ask.source.to_owned(),
                };
                if !tags.contains(&tag) {
                    tags.push(tag);
                    if tags.len() == 4 {
                        break;
                    }
                }
            }
            if tags.is_empty() {
                "none".to_owned()
            } else {
                tags.join("+")
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Limits {
        pub max_whole_without_new_rows: usize,
        pub max_clock_restarts: u32,
        pub max_text_waste: u32,
        pub max_picture_resolve_waste: u32,
        pub max_picture_upload_waste: u32,
        pub max_placed_waste: u32,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Totals {
        pub whole_without_new_rows: usize,
        pub clock_restarts: u32,
        pub text_waste: u32,
        pub picture_resolve_waste: u32,
        pub picture_upload_waste: u32,
        pub placed_waste: u32,
        pub unknown_sources: u32,
    }

    pub fn totals(records: &[FrameRecord]) -> Totals {
        let mut out = Totals::default();
        for rec in records {
            if rec.way == Way::WholePage && rec.placed.changed == 0 {
                out.whole_without_new_rows += 1;
            }
            out.clock_restarts += rec.clock_started.waste();
            out.text_waste += rec.text_shaped.waste();
            out.picture_resolve_waste += rec.picture_resolved.waste();
            out.picture_upload_waste += rec.picture_uploaded.waste();
            out.placed_waste += rec.placed.waste();
            out.unknown_sources += rec.unknown_sources;
        }
        out
    }

    pub fn check_limits(records: &[FrameRecord], limits: &Limits) -> Result<Totals, String> {
        let got = totals(records);
        let mut fails = Vec::new();
        if got.unknown_sources > 0 {
            fails.push(format!("unknown_sources {} > 0", got.unknown_sources));
        }
        if got.whole_without_new_rows > limits.max_whole_without_new_rows {
            fails.push(format!("whole_without_new_rows {} > {}", got.whole_without_new_rows, limits.max_whole_without_new_rows));
        }
        if got.clock_restarts > limits.max_clock_restarts {
            fails.push(format!("clock_restarts {} > {}", got.clock_restarts, limits.max_clock_restarts));
        }
        if got.text_waste > limits.max_text_waste {
            fails.push(format!("text_waste {} > {}", got.text_waste, limits.max_text_waste));
        }
        if got.picture_resolve_waste > limits.max_picture_resolve_waste {
            fails.push(format!("picture_resolve_waste {} > {}", got.picture_resolve_waste, limits.max_picture_resolve_waste));
        }
        if got.picture_upload_waste > limits.max_picture_upload_waste {
            fails.push(format!("picture_upload_waste {} > {}", got.picture_upload_waste, limits.max_picture_upload_waste));
        }
        if got.placed_waste > limits.max_placed_waste {
            fails.push(format!("placed_waste {} > {}", got.placed_waste, limits.max_placed_waste));
        }
        if fails.is_empty() { Ok(got) } else { Err(fails.join(", ")) }
    }

    #[derive(Default)]
    struct Tracker {
        active: bool,
        index: u32,
        prev_time_s: Option<f64>,
        pending_asks: Vec<Ask>,
        current: FrameRecord,
        in_frame: bool,
        frame_start: Option<Instant>,
        prev_items: HashMap<u64, u32>,
        seen_texts: HashSet<u64>,
        seen_pictures: HashMap<u64, u32>,
        seen_uploads: HashSet<u64>,
        records: Vec<FrameRecord>,
    }

    thread_local! {
        static TRACKER: RefCell<Tracker> = RefCell::default();
    }

    pub fn reason_name(reason: u32) -> &'static str {
        match reason {
            0 => "host",
            40..=44 => "redraw",
            46 => "wheel",
            47 => "child_motion",
            48 => "page_motion",
            49 => "private_text",
            50 => "swipe",
            51 => "scroll_report",
            52 => "page_flush",
            53 => "screen_flush",
            55 => "awaits_frame",
            56 => "layer_picture",
            57 => "stage_redraw",
            58 => "stage_window",
            59 => "async_picture",
            60 => "stage_commit",
            61 => "motion_running",
            62 => "handover",
            63 => "stage_end",
            64 => "registered_picture",
            66 => "blink",
            67 | 68 => "host_view_frame",
            69 => "host_view_alpha",
            70 => "host_view_layout",
            71 => "view_rendered",
            72 => "host_input",
            73 | 74 => "portable_layer",
            75 => "row_membership",
            76 => "row_motion",
            77 => "view_hosting",
            82 => "editor_host",
            100 => "wake",
            102 => "page_clock_wake",
            103 => "hosted_page_wake",
            105 => "access_wake",
            106 => "keys_wake",
            107 => "runtime_flush",
            108 => "portable_layers",
            109 => "portable_layer_clip",
            110 => "portable_layers_bounds",
            114 => "frame_answer",
            117 => "stage_global",
            118 | 119 => "host_view_access",
            120 => "view_inspection",
            121 | 122 => "text_editor",
            128 => "host_motion",
            129 => "host_view_mask",
            130 => "host_view_radius",
            131 => "host_view_viewport",
            132 => "rounded_clips",
            133..=141 => "host_view",
            144..=160 => "portable_view",
            196..=200 => "access_keys",
            209 => "scroll_edge",
            255 => "focus",
            261 => "occluded_timer",
            272 => "window_input",
            277..=281 => "internal_redraw",
            282..=319 => "portable_layer_tree",
            _ => "unknown",
        }
    }

    pub fn picture_kind(name: &str) -> &'static str {
        if name.starts_with("frames:status.") || name.contains("status.") {
            "status"
        } else if name.contains("avatar") || name.starts_with("peer:") {
            "avatar"
        } else if name.contains("ring") || name.contains("story") {
            "ring"
        } else if name.contains("Verified") || name.contains("Premium") || name.contains("Scam") || name.contains("Fake") {
            "verified"
        } else if name.contains("Sent") || name.contains("Read") || name.contains("Pending") || name.contains("Failed") {
            "delivery"
        } else if name.contains("Pin") || name.contains("pin") {
            "pin"
        } else if name.starts_with("emoji:") || name.starts_with("frames:") {
            "emoji"
        } else if name.starts_with("icon.") || name.starts_with("theme:") {
            "icon"
        } else {
            "other"
        }
    }

    fn is_live() -> bool {
        #[cfg(all(target_os = "android", not(test)))]
        {
            if gpui_platform::trace::is_trace_enabled() {
                return true;
            }
        }
        TRACKER.with_borrow(|t| t.active)
    }

    pub fn start() {
        loom_render::motion::redraw_events::reset();
        TRACKER.with_borrow_mut(|t| {
            *t = Tracker { active: true, ..Tracker::default() };
        });
    }

    pub fn reset() {
        loom_render::motion::redraw_events::reset();
        TRACKER.with_borrow_mut(|t| *t = Tracker::default());
    }

    pub fn records() -> Vec<FrameRecord> {
        TRACKER.with_borrow(|t| t.records.clone())
    }

    pub fn hash_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    pub fn ask(source: &'static str, page: u64, reason: u32) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            let merged = !t.pending_asks.is_empty();
            if t.pending_asks.len() < 32 {
                t.pending_asks.push(Ask { source, page, reason, merged });
            }
        });
    }

    pub fn ask_reason(reason: u32, page: u64) {
        ask(reason_name(reason), page, reason);
    }

    pub fn begin_frame(time_s: f64) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            if t.in_frame {
                return;
            }
            t.in_frame = true;
            t.frame_start = Some(Instant::now());
            t.index = t.index.saturating_add(1);
            let mut rec = FrameRecord { index: t.index, time_s, ..FrameRecord::default() };
            std::mem::swap(&mut rec.asks, &mut t.pending_asks);
            for a in &rec.asks {
                if a.source == "unknown" {
                    rec.unknown_sources = rec.unknown_sources.saturating_add(1);
                }
            }
            t.current = rec;
        });
    }

    pub fn set_way(way: Way) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            if way > t.current.way {
                t.current.way = way;
            }
        });
    }

    pub fn seed_placed(fingerprints: Option<Vec<u64>>) {
        let Some(fps) = fingerprints else { return };
        TRACKER.with_borrow_mut(|t| {
            t.prev_items.clear();
            for fp in fps {
                *t.prev_items.entry(fp).or_default() += 1;
            }
        });
    }

    pub fn set_placed(touched: u32, fingerprints: Option<Vec<u64>>) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            t.current.placed.touched = t.current.placed.touched.saturating_add(touched);
            let changed = if let Some(fps) = fingerprints {
                let mut counts: HashMap<u64, u32> = HashMap::with_capacity(fps.len());
                for fp in fps {
                    *counts.entry(fp).or_default() += 1;
                }
                let mut diff = 0u32;
                if t.prev_items.is_empty() {
                    diff = touched;
                } else {
                    for (&fp, &cnt) in &counts {
                        let prev = t.prev_items.get(&fp).copied().unwrap_or(0);
                        diff = diff.saturating_add(cnt.saturating_sub(prev));
                    }
                }
                t.prev_items = counts;
                diff.min(touched)
            } else {
                0
            };
            t.current.placed.changed = t.current.placed.changed.saturating_add(changed);
            let entry = t.current.by_kind.entry("placed").or_default();
            entry.touched = entry.touched.saturating_add(touched);
            entry.changed = entry.changed.saturating_add(changed);
        });
    }

    pub fn text_shaped(key_hash: u64, inline: bool) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            t.current.text_shaped.touched = t.current.text_shaped.touched.saturating_add(1);
            let is_new = t.seen_texts.insert(key_hash);
            if is_new {
                t.current.text_shaped.changed = t.current.text_shaped.changed.saturating_add(1);
            }
            let kind = if inline { "text_inline" } else { "text" };
            let entry = t.current.by_kind.entry(kind).or_default();
            entry.touched = entry.touched.saturating_add(1);
            if is_new {
                entry.changed = entry.changed.saturating_add(1);
            }
        });
    }

    pub fn picture_resolved(name: &str, key_hash: u64, id: u32) {
        if !is_live() {
            return;
        }
        let kind = picture_kind(name);
        TRACKER.with_borrow_mut(|t| {
            t.current.picture_resolved.touched = t.current.picture_resolved.touched.saturating_add(1);
            let changed = match t.seen_pictures.get(&key_hash).copied() {
                Some(prev) if prev != 0 && prev == id => false,
                _ => {
                    t.seen_pictures.insert(key_hash, id);
                    true
                }
            };
            if changed {
                t.current.picture_resolved.changed = t.current.picture_resolved.changed.saturating_add(1);
            }
            let entry = t.current.by_kind.entry(kind).or_default();
            entry.touched = entry.touched.saturating_add(1);
            if changed {
                entry.changed = entry.changed.saturating_add(1);
            }
        });
    }

    pub fn picture_uploaded(key_hash: u64) {
        if !is_live() {
            return;
        }
        TRACKER.with_borrow_mut(|t| {
            t.current.picture_uploaded.touched = t.current.picture_uploaded.touched.saturating_add(1);
            let is_new = t.seen_uploads.insert(key_hash);
            if is_new {
                t.current.picture_uploaded.changed = t.current.picture_uploaded.changed.saturating_add(1);
            }
            let entry = t.current.by_kind.entry("upload").or_default();
            entry.touched = entry.touched.saturating_add(1);
            if is_new {
                entry.changed = entry.changed.saturating_add(1);
            }
        });
    }

    pub struct SpanGuard {
        kind: StageKind,
        start: Option<Instant>,
    }

    pub fn span(kind: StageKind) -> SpanGuard {
        let start = is_live().then(Instant::now);
        SpanGuard { kind, start }
    }

    impl Drop for SpanGuard {
        fn drop(&mut self) {
            let Some(start) = self.start else { return };
            let us = start.elapsed().as_micros().min(u32::MAX as u128) as u32;
            TRACKER.with_borrow_mut(|t| {
                let s = &mut t.current.stages;
                match self.kind {
                    StageKind::Frame => s.frame = s.frame.saturating_add(us),
                    StageKind::Prepare => s.prepare = s.prepare.saturating_add(us),
                    StageKind::Update => s.update = s.update.saturating_add(us),
                    StageKind::Text => s.text = s.text.saturating_add(us),
                    StageKind::Images => s.images = s.images.saturating_add(us),
                    StageKind::Draw => s.draw = s.draw.saturating_add(us),
                }
            });
        }
    }

    pub fn finish_frame(time_s: f64, painted_layers: u32, visual_change: bool) {
        if !is_live() {
            return;
        }
        let clock = loom_render::motion::redraw_events::take();
        let rec = TRACKER.with_borrow_mut(|t| {
            if !t.in_frame {
                t.index = t.index.saturating_add(1);
                t.current = FrameRecord { index: t.index, time_s, ..FrameRecord::default() };
                std::mem::swap(&mut t.current.asks, &mut t.pending_asks);
                for a in &t.current.asks {
                    if a.source == "unknown" {
                        t.current.unknown_sources = t.current.unknown_sources.saturating_add(1);
                    }
                }
            }
            t.in_frame = false;
            let mut rec = std::mem::take(&mut t.current);
            rec.time_s = time_s;
            if let Some(start) = t.frame_start.take() {
                rec.stages.total = start.elapsed().as_micros().min(u32::MAX as u128) as u32;
            }
            if let Some(prev) = t.prev_time_s {
                let dt = (time_s - prev).max(0.);
                if dt < 1. {
                    rec.stages.gap = (dt * 1_000_000.).round() as u32;
                }
            }
            t.prev_time_s = Some(time_s);
            rec.clock_started.touched = clock.starts.max(clock.restarts);
            rec.clock_started.changed = rec.clock_started.touched.saturating_sub(clock.restarts);
            rec.clock_drops = clock.drops;
            rec.clock_restarts_create = clock.restarts_create;
            rec.clock_restarts_back = clock.restarts_back;
            rec.last_back = clock.last_back;
            rec.frame0_asks = clock.frame0_asks;
            rec.picture_uploaded.touched = rec.picture_uploaded.touched.saturating_add(clock.uploads);
            rec.picture_uploaded.changed = rec.picture_uploaded.changed.saturating_add(clock.uploads_new);
            if clock.starts > 0 || clock.restarts > 0 {
                let entry = rec.by_kind.entry("status_clock").or_default();
                entry.touched = entry.touched.saturating_add(rec.clock_started.touched);
                entry.changed = entry.changed.saturating_add(rec.clock_started.changed);
            }
            if clock.uploads > 0 {
                let entry = rec.by_kind.entry("status_upload").or_default();
                entry.touched = entry.touched.saturating_add(clock.uploads);
                entry.changed = entry.changed.saturating_add(clock.uploads_new);
            }
            rec.layer_painted.touched = painted_layers;
            rec.layer_painted.changed = match rec.way {
                Way::None => 0,
                Way::RustOnly => if visual_change { painted_layers } else { 0 },
                Way::Refill | Way::WholePage => if visual_change && rec.placed.changed > 0 { painted_layers } else { 0 },
            };
            if t.active {
                t.records.push(rec.clone());
            }
            rec
        });
        emit_trace(&rec);
    }

    pub fn format_trace_line(rec: &FrameRecord) -> String {
        let way = match rec.way {
            Way::None => 'N',
            Way::RustOnly => 'R',
            Way::Refill => 'F',
            Way::WholePage => 'W',
        };
        let mut who = String::new();
        for ask in &rec.asks {
            let tag = if ask.reason != 0 { format!("{}:{}", ask.source, ask.reason) } else { ask.source.to_owned() };
            if !who.is_empty() {
                if who.len() + 1 + tag.len() > 36 { break; }
                who.push(',');
            } else if tag.len() > 36 {
                who.push_str(&tag[..36]);
                break;
            }
            who.push_str(&tag);
        }
        if who.is_empty() { who.push('-'); }
        format!(
            "Loom w=0 why=RD way={way} who={who} pl={}/{} tx={}/{} pr={}/{} pu={}/{} ck={}/{} lp={}/{} us={} gap={}",
            rec.placed.touched, rec.placed.changed,
            rec.text_shaped.touched, rec.text_shaped.changed,
            rec.picture_resolved.touched, rec.picture_resolved.changed,
            rec.picture_uploaded.touched, rec.picture_uploaded.changed,
            rec.clock_started.touched, rec.clock_started.changed,
            rec.layer_painted.touched, rec.layer_painted.changed,
            rec.stages.total, rec.stages.gap,
        )
    }

    #[cfg(all(target_os = "android", not(test)))]
    fn emit_trace(rec: &FrameRecord) {
        if gpui_platform::trace::is_trace_enabled() {
            let line = format_trace_line(rec);
            drop(gpui_platform::trace::Section::new(&line));
        }
    }

    #[cfg(not(all(target_os = "android", not(test))))]
    fn emit_trace(_rec: &FrameRecord) {}

    fn pct(sorted: &[u32], q: f64) -> f64 {
        if sorted.is_empty() { return 0.; }
        let idx = ((sorted.len() as f64 * q) as usize).min(sorted.len() - 1);
        f64::from(sorted[idx]) / 1000.
    }

    pub fn summary_table(records: &[FrameRecord]) -> String {
        #[derive(Default)]
        struct Group {
            frames: usize,
            pl_w: u32,
            tx_w: u32,
            pr_w: u32,
            pu_w: u32,
            ck_w: u32,
            lp_w: u32,
            us: Vec<u32>,
            total_us: u64,
            lost: u32,
        }
        let mut groups: BTreeMap<(String, Way), Group> = BTreeMap::new();
        let mut kinds: BTreeMap<&'static str, KindWork> = BTreeMap::new();
        for rec in records {
            let g = groups.entry((rec.primary_source(), rec.way)).or_default();
            g.frames += 1;
            g.pl_w += rec.placed.waste();
            g.tx_w += rec.text_shaped.waste();
            g.pr_w += rec.picture_resolved.waste();
            g.pu_w += rec.picture_uploaded.waste();
            g.ck_w += rec.clock_started.waste();
            g.lp_w += rec.layer_painted.waste();
            g.us.push(rec.stages.total);
            g.total_us += u64::from(rec.stages.total);
            g.lost += rec.lost_refreshes();
            for (&kind, work) in &rec.by_kind {
                let k = kinds.entry(kind).or_default();
                k.touched += work.touched;
                k.changed += work.changed;
            }
        }
        let mut rows: Vec<_> = groups.into_iter().collect();
        rows.sort_by(|a, b| {
            let aw = a.1.pl_w + a.1.tx_w + a.1.pr_w + a.1.pu_w + a.1.ck_w + a.1.lp_w;
            let bw = b.1.pl_w + b.1.tx_w + b.1.pr_w + b.1.pu_w + b.1.ck_w + b.1.lp_w;
            b.1.lost.cmp(&a.1.lost)
                .then_with(|| bw.cmp(&aw))
                .then_with(|| b.1.total_us.cmp(&a.1.total_us))
                .then_with(|| b.1.frames.cmp(&a.1.frames))
        });
        let mut out = String::new();
        let _ = writeln!(out, "| Who asked | Way | Frames | Waste total (pl/tx/pr/pu/ck/lp) | ms p50 / p90 | Lost refreshes |");
        let _ = writeln!(out, "|---|---|---:|---|---:|---:|");
        for ((who, way), mut g) in rows {
            g.us.sort_unstable();
            let waste = g.pl_w + g.tx_w + g.pr_w + g.pu_w + g.ck_w + g.lp_w;
            let _ = writeln!(
                out,
                "| `{who}` | `{way:?}` | {} | {} ({}/{}/{}/{}/{}/{}) | {:.2} / {:.2} | {} |",
                g.frames, waste, g.pl_w, g.tx_w, g.pr_w, g.pu_w, g.ck_w, g.lp_w,
                pct(&g.us, 0.5), pct(&g.us, 0.9), g.lost,
            );
        }
        if !kinds.is_empty() {
            let _ = writeln!(out, "\n| Element kind | Touched | Changed | Waste |");
            let _ = writeln!(out, "|---|---:|---:|---:|");
            let mut krows: Vec<_> = kinds.into_iter().collect();
            krows.sort_by(|a, b| b.1.waste().cmp(&a.1.waste()).then_with(|| b.1.touched.cmp(&a.1.touched)));
            for (kind, work) in krows {
                let _ = writeln!(out, "| `{kind}` | {} | {} | {} |", work.touched, work.changed, work.waste());
            }
        }
        out
    }
}

pub use inner::*;
