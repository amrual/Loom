use super::{LAB, SCENES, frame, install, window};
use std::sync::atomic::{AtomicBool, Ordering};
include!("meter.rs");

thread_local! {
    static RUN: RefCell<Run> = RefCell::default();
}

static MID_CLOCK: std::sync::Mutex<Vec<Option<u64>>> = std::sync::Mutex::new(Vec::new());
static ALARM: AtomicBool = AtomicBool::new(false);

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Loading,
    Warm,
    Ready,
    Measuring,
    Done,
}

#[derive(Default)]
struct Run {
    phase: Phase,
    files: PathBuf,
    queue: Vec<&'static str>,
    result: Value,
    rate: f64,
    thermal: Option<(Instant, f64)>,
    seconds: f64,
}

impl Run {
    fn after(&mut self, phase: Phase, seconds: f64) {
        let sample = (phase == Phase::Measuring).then_some(self.seconds * 0.5);
        self.phase = phase;
        std::thread::spawn(move || {
            let start = Instant::now();
            if let Some(midpoint) = sample {
                std::thread::sleep(Duration::from_secs_f64(midpoint));
                *MID_CLOCK.lock().unwrap() = cpu();
            }
            std::thread::sleep(Duration::from_secs_f64(seconds).saturating_sub(start.elapsed()));
            ALARM.store(true, Ordering::Release);
            window::loom_host_signal();
        });
    }

    fn advance(&mut self) -> io::Result<()> {
        let Some(&name) = self.queue.last() else { return Ok(()) };
        match self.phase {
            Phase::Warm => {
                LAB.with_borrow_mut(|lab| lab.prime(window::now()));
                self.after(Phase::Ready, if self.result["trial"].is_string() || cfg!(feature = "portable") { 0.08 } else { 0.18 });
            }
            Phase::Ready => {
                let info = gpui_platform::lab_environment().unwrap_or_default();
                let mut values = info.split_whitespace().filter_map(|s| s.parse::<f64>().ok());
                self.rate = values
                    .next()
                    .filter(|v| *v > 0.)
                    .unwrap_or_else(|| 1. / window::loom_host_refresh().max(0.001));
                if let Some(value) = values.next().filter(|v| v.is_finite()) {
                    self.thermal = Some((Instant::now(), value));
                }
                METER.with_borrow_mut(Meter::begin);
                self.seconds = LAB.with_borrow_mut(|lab| lab.begin(window::now()));
                self.after(Phase::Measuring, self.seconds + if name == "idle" { 0. } else { 0.12 });
            }
            Phase::Measuring => {
                let mut stats = METER.with_borrow_mut(|meter| meter.finish(self.rate, name == "idle"));
                stats["memory"] = memory();
                stats["motion_ms"] = json!(self.seconds * 1000.);
                stats["thermal_headroom"] = json!(self.thermal.map(|(_, value)| value));
                stats["thermal_age_ms"] = json!(self.thermal.map(|(time, _)| milliseconds(time.elapsed())));
                stats["cpu_khz"] = json!(cpu());
                stats["mid_cpu_khz"] = json!(*MID_CLOCK.lock().unwrap());
                LAB.with_borrow(|lab| {
                    if let Some(layer) = lab.layers.first() {
                        stats["viewport"] = json!([
                            layer.env.viewport.width,
                            layer.env.viewport.height,
                            layer.env.grid.backing
                        ]);
                    }
                    stats["counts"]["placements"] = json!(lab.placements);
                    stats["scroll_points"] = json!(lab.distance);
                    if lab.flings() {
                        stats["scroll_mode"] = json!(if lab.driven.is_some() { "swift-per-frame" } else { "retained" });
                    }
                    stats["error"] = json!(lab.failure);
                    if lab.flings() && lab.distance < 2500. && lab.failure.is_none() {
                        stats["error"] = json!("fling stopped early");
                    }
                });
                if name != "idle" && stats["presented"] == 0 && stats["error"].is_null() {
                    stats["error"] = json!("no frames presented");
                }
                log::info!("{name} {stats}");
                let scenes = &mut self.result["scenes"];
                if scenes[name].is_null() {
                    scenes[name] = json!([]);
                }
                scenes[name].as_array_mut().unwrap().push(stats);
                self.queue.pop();
                if let Some(&next) = self.queue.last() {
                    self.phase = Phase::Loading;
                    super::flight::stop_lab();
                    LAB.with_borrow_mut(|lab| lab.reset(next, gpui_platform::lab_dark()));
                    window::loom_host_redraw();
                } else {
                    self.phase = Phase::Done;
                    self.result["done"] = json!(true);
                    let temp = self.files.join("result.tmp");
                    fs::write(&temp, self.result.to_string())?;
                    fs::rename(&temp, self.files.join("result.json"))?;
                    log::info!("Loom lab done");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub fn ready() {
    RUN.with_borrow_mut(|run| {
        if run.phase == Phase::Loading {
            run.after(Phase::Warm, if run.result["trial"].is_string() { 0.12 } else { 0.35 });
        }
    });
}

extern "C" fn wake() {
    if ALARM.swap(false, Ordering::AcqRel)
        && let Err(e) = RUN.with_borrow_mut(Run::advance)
    {
        log::error!("lab {e}");
    }
}

extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}

pub fn run_lab() -> anyhow::Result<()> {
    let files = gpui_platform::app()
        .internal_data_path()
        .ok_or_else(|| anyhow::anyhow!("missing files directory"))?;
    let input = fs::read_to_string(files.join("scene"))?;
    let mut queue = Vec::new();
    for word in input
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
    {
        for name in SCENES {
            if (word == "all" || name == word) && !queue.contains(&name) {
                queue.extend(std::iter::repeat_n(name, if trial(&input).is_some() { 1 } else { 3 }));
            }
        }
    }
    queue.reverse();
    let name = *queue.last().ok_or_else(|| anyhow::anyhow!("unknown scene"))?;
    RUN.set(Run {
        files,
        queue,
        result: json!({"trial": trial(&input), "variant": option_env!("LAB_VARIANT").unwrap_or(if cfg!(feature = "portable") { "swift" } else { "rust" }), "scenes": {}}),
        ..Default::default()
    });
    LAB.with_borrow_mut(|lab| lab.reset(name, gpui_platform::lab_dark()));
    install();
    gpui::observe_frame_stages(Some(observe));
    window::loom_host_attend(wake);
    window::install_hooks(frame, mouse, scroll, key);
    anyhow::ensure!(
        window::loom_host_run(c"Loom Lab".into(), 360., 800., c"".into()),
        "window refused"
    );
    Ok(())
}
