use super::elements::Elements;
use super::{Fonts, Prepared, Runner, Screen, compiled, preview::resident_kilobytes};
use crate::{
    Record, Value,
    arguments::{Arguments, OPTIONS},
    files, json,
    process_clock::process_instructions,
    protocol::object,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::NodeKind;
use loom_runtime::display::Display;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

const FRAME: f64 = 1000. / 120.;

struct Report {
    runs: i64,
    process_samples: Option<(i64, i64)>,
    screens: BTreeMap<String, Vec<Value>>,
    failed: BTreeMap<String, String>,
}

pub fn command(args: &[String]) -> Result<String, String> {
    command_with_fonts(args, Fonts::Fixed, &crate::runner::shot::command)
}

type Shot<'a> = dyn Fn(&[String]) -> Result<String, String> + 'a;

pub(crate) fn command_with_fonts(
    args: &[String],
    fonts: Fonts,
    shot: &Shot<'_>,
) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--runs", "--fixture", "--snapshots", "--output"]);
    let parsed = Arguments::parse("bench", args, &options, &[])?;
    let configured = parsed.runtime_environment()?.measured_with(fonts);
    let before = process_instructions();
    let (runs, targets) = targets(
        &parsed.words,
        parsed.values.get("--runs").copied(),
        |name| {
            files::screen(configured.root.as_deref(), name).or_else(|| {
                Path::new(name)
                    .canonicalize()
                    .ok()
                    .filter(|path| path.is_dir())
            })
        },
    )?;
    let folder = parsed.values.get("--snapshots");
    if folder.is_some() && matches!(fonts, Fonts::Fixed) {
        return Err("bench draws no pictures here, so --snapshots is not available".into());
    }
    if folder.is_some() && parsed.values.contains_key("--fixture") {
        return Err("--snapshots does not take --fixture".into());
    }
    let fixture = parsed
        .values
        .get("--fixture")
        .map(|name| fixture_file(name));
    let fixture = fixture.transpose()?;
    let runner = Runner::new(&configured.env)?;
    let mut report = measure(&targets, fixture.as_deref(), &runner, runs);
    report.process_samples = before.zip(process_instructions());
    if let Some(folder) = folder {
        snapshots(args, Path::new(folder), &targets, &report, shot)?;
    }
    if let Some(output) = parsed.values.get("--output") {
        save(Path::new(output), &crate::export::pretty(&report.value()))?;
    }
    if !parsed.json {
        return Ok(report.summary());
    }
    let mut fields = if parsed.values.contains_key("--output") {
        Record::from_pairs([
            ("screens".into(), Value::Int(report.screens.len() as i64)),
            ("failed".into(), report.failures()),
        ])
    } else {
        report.fields()
    };
    fields.set("ok", Value::Bool(true));
    let mut text = String::new();
    json::write_value(&Value::Record(fields), &mut text);
    Ok(text)
}

fn snapshots(
    args: &[String],
    folder: &Path,
    targets: &[(PathBuf, Option<&str>)],
    report: &Report,
    shot: &Shot<'_>,
) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let environment = args
        .windows(2)
        .filter(|pair| OPTIONS.contains(&pair[0].as_str()))
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    for (file, scenario) in targets {
        let id = screen_id(file, *scenario);
        if !report.screens.contains_key(&id) {
            continue;
        }
        for (suffix, theme) in [("day", "--light"), ("night", "--dark")] {
            let picture = folder.join(format!("{id}-{suffix}.png"));
            let mut words = vec![
                file.to_string_lossy().into_owned(),
                picture.to_string_lossy().into_owned(),
                theme.into(),
            ];
            if let Some(name) = scenario {
                words.extend(["--scenario".into(), (*name).into()]);
            }
            words.extend_from_slice(&environment);
            shot(&words).map_err(|error| format!("{id}: {error}"))?;
        }
    }
    Ok(())
}

fn fixture_file(name: &str) -> Result<PathBuf, String> {
    let file = std::path::absolute(name).map_err(|error| error.to_string())?;
    let screen = file.with_extension("").with_extension("loom");
    if Scenarios::sidecars(&screen).any(|sidecar| sidecar == file) {
        Ok(file)
    } else {
        Err(format!(
            "mock file not found: {name}. --fixture takes a .mock.json or .mock.loom file"
        ))
    }
}

fn target<'a>(
    word: &'a str,
    resolve: &mut impl FnMut(&str) -> Option<PathBuf>,
) -> Option<(PathBuf, &'a str)> {
    if let Some(path) = resolve(word) {
        return Some((path, ""));
    }
    word.rmatch_indices('@')
        .find_map(|(at, _)| Some((resolve(&word[..at])?, &word[at + 1..])))
}

pub fn targets<'a>(
    words: &[&'a str],
    runs: Option<&str>,
    mut resolve: impl FnMut(&str) -> Option<PathBuf>,
) -> Result<(i64, Vec<(PathBuf, Option<&'a str>)>), String> {
    let runs = runs.unwrap_or("5");
    let runs = runs
        .parse::<i64>()
        .ok()
        .filter(|&runs| runs > 0 && !words.is_empty())
        .ok_or("bench takes screens or folders and a positive --runs")?;
    let mut targets = Vec::new();
    for word in words {
        let (path, scenario) = target(word, &mut resolve)
            .or_else(|| target(word.trim_start_matches('@'), &mut resolve))
            .ok_or_else(|| format!("screen or path not found: {word}"))?;
        if path.is_dir() {
            let mut found = Vec::new();
            mocked(&path, &mut found);
            if found.is_empty() {
                return Err(format!("no screens with a mock file in {word}"));
            }
            found.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
            targets.extend(found.into_iter().map(|file| (file, None)));
        } else {
            targets.push((path, (!scenario.is_empty()).then_some(scenario)));
        }
    }
    validate_keys(&targets)?;
    Ok((runs, targets))
}

fn validate_keys(targets: &[(PathBuf, Option<&str>)]) -> Result<(), String> {
    let mut keys = std::collections::BTreeSet::new();
    for (file, scenario) in targets {
        let key = screen_id(file, *scenario);
        if !keys.insert(key.clone()) {
            return Err(format!(
                "duplicate bench report key {key}; choose distinct screen names"
            ));
        }
    }
    Ok(())
}

fn mocked(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            mocked(&path, found);
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".loom")
            && !name.ends_with(".test.loom")
            && !name.ends_with(".mock.loom")
            && Scenarios::sidecars(&path).next().is_some()
            && path.is_file()
        {
            found.push(path)
        }
    }
}

pub(super) fn save(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let name = path.file_name().ok_or("Invalid path")?;
    let mut created = None;
    for attempt in 0..128 {
        let mut candidate = name.to_owned();
        candidate.push(format!(".{}.{attempt}", std::process::id()));
        let temporary = path.with_file_name(candidate);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => {
                created = Some((temporary, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    let (temporary, mut file) = created.ok_or("Cannot create a temporary report file")?;
    let written = file.write_all(text.as_bytes());
    drop(file);
    written
        .and_then(|_| fs::rename(&temporary, path))
        .map_err(|e| {
            let _ = fs::remove_file(&temporary);
            format!("{}: {e}", path.display())
        })
}

#[cfg(test)]
mod save_tests {
    use super::*;

    #[test]
    fn save_preserves_existing_temporary_siblings() {
        let dir = std::env::temp_dir().join(format!("loom-report-save-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let output = dir.join("report.json");
        let existing = dir.join(format!("report.json.{}", std::process::id()));
        let collision = dir.join(format!("report.json.{}.0", std::process::id()));
        fs::write(&existing, "unrelated").unwrap();
        fs::write(&collision, "also unrelated").unwrap();
        save(&output, "report").unwrap();
        assert_eq!(fs::read_to_string(&output).unwrap(), "report");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "unrelated");
        assert_eq!(fs::read_to_string(&collision).unwrap(), "also unrelated");
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_report_has_both_process_readings_or_none() {
    let mut report = Report {
        runs: 1,
        process_samples: Some((14, 56)),
        screens: BTreeMap::new(),
        failed: BTreeMap::new(),
    };
    let samples = r#""processSamples":[{"instructions":14},{"instructions":56}]"#;
    assert!(crate::protocol::encode(&report.value()).contains(samples));
    report.process_samples = None;
    assert!(!crate::protocol::encode(&report.value()).contains("processSamples"));
}

impl Report {
    fn failures(&self) -> Value {
        Value::Record(Record::from_pairs(
            self.failed
                .iter()
                .map(|(id, error)| (id.as_str().into(), Value::string(error))),
        ))
    }

    fn summary(&self) -> String {
        let mut text = format!(
            "{} screens, {} failed",
            self.screens.len(),
            self.failed.len()
        );
        for (id, error) in &self.failed {
            text += &format!("\n{id}: {error}");
        }
        text
    }

    fn fields(&self) -> Record {
        let (model, system) = machine();
        let known = |text: Option<String>| text.map_or(Value::Null, |text| Value::string(&text));
        let screens = self
            .screens
            .iter()
            .map(|(id, runs)| (id.as_str().into(), Value::list(runs.clone())));
        let mut fields = Record::from_pairs([
            ("schema".into(), Value::Int(1)),
            ("backend".into(), Value::string("rust")),
            ("model".into(), known(model)),
            ("system".into(), known(system)),
            ("runs".into(), Value::Int(self.runs)),
            ("screens".into(), Value::Record(Record::from_pairs(screens))),
            ("failed".into(), self.failures()),
            ("leakedBlocksPerOpen".into(), Value::Null),
            ("maxCommitsInFrame".into(), Value::Null),
        ]);
        if let Some((before, after)) = self.process_samples {
            let sample = |n| object([("instructions", Value::Int(n))]);
            fields.set(
                "processSamples",
                Value::list(vec![sample(before), sample(after)]),
            );
        }
        fields
    }

    fn value(&self) -> Value {
        Value::Record(self.fields())
    }
}

fn screen_id(file: &Path, name: Option<&str>) -> String {
    let mut id = file
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if let Some(name) = name {
        id.push('@');
        id.push_str(name);
    }
    id
}

fn screen_runner<'a>(runner: &Runner<'a>, file: &Path) -> Result<Runner<'a>, String> {
    match super::strings::nearby(file, runner.env) {
        Some(path) => Runner::with_catalog(runner.env, &path),
        None => Ok(runner.clone()),
    }
}

fn measure(
    targets: &[(PathBuf, Option<&str>)],
    fixture: Option<&Path>,
    runner: &Runner<'_>,
    runs: i64,
) -> Report {
    let mut report = Report {
        runs,
        process_samples: None,
        screens: BTreeMap::new(),
        failed: BTreeMap::new(),
    };
    let mut sources = Vec::new();
    let mut documents = Vec::new();
    for (file, name) in targets {
        let id = screen_id(file, *name);
        let source = fs::read_to_string(file).map_err(|e| e.to_string());
        let loaded = source.and_then(|source| {
            let (compiled, libraries) = compiled(file, &source, runner.env, false)?;
            let document = compiled.document;
            let scenarios = match fixture {
                Some(path) => Scenarios::of_file(path)?,
                None => Scenarios::load(file)?,
            };
            let scenario = scenarios.resolve(name.unwrap_or("default"))?.clone();
            scenario.validate(&document, &libraries)?;
            let screen_runner = screen_runner(runner, file)?;
            Ok((document, libraries, scenario, screen_runner))
        });
        match loaded {
            Ok((document, libraries, scenario, screen_runner)) => {
                sources.push((id, libraries, scenario, screen_runner));
                documents.push(document);
            }
            Err(error) => {
                report.failed.insert(id, error);
            }
        }
    }
    let mut ready = Vec::new();
    for ((id, libraries, scenario, screen_runner), document) in sources.iter().zip(documents) {
        let opened = screen_runner
            .prepare(document, libraries, Default::default())
            .and_then(|page| time(&page, scenario).map(|_| page));
        match opened {
            Ok(page) => ready.push((id, page, scenario)),
            Err(error) => {
                report.failed.insert(id.clone(), error);
            }
        }
    }
    for _ in 0..runs {
        for (id, page, scenario) in &ready {
            if report.failed.contains_key(*id) {
                continue;
            }
            match time(page, scenario) {
                Ok(run) => report.screens.entry(id.to_string()).or_default().push(run),
                Err(error) => {
                    report.failed.insert(id.to_string(), error);
                    report.screens.remove(*id);
                }
            }
        }
    }
    report
}

fn time(page: &Prepared<'_>, scenario: &Scenario) -> Result<Value, String> {
    let millis = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
    let memory = resident_kilobytes();
    let began = Instant::now();
    Screen::run(page, scenario, |screen| {
        let open = millis(began);
        let mut display = Display::default();
        screen.draw(&mut display);
        let first = millis(began);
        let mut longest = first;
        for action in &scenario.actions {
            screen.action(action)?
        }
        let mut frames = |screen: &mut Screen<'_>,
                          count: usize,
                          action: &mut dyn FnMut(&mut Screen<'_>, usize) -> Result<(), String>|
         -> Result<f64, String> {
            let mut total = 0.;
            for index in 0..count {
                let start = Instant::now();
                action(screen, index)?;
                screen.frame(FRAME)?;
                screen.draw(&mut display);
                let spent = millis(start);
                total += spent;
                longest = longest.max(spent);
            }
            Ok(total)
        };
        let settle = frames(screen, 45, &mut |_, _| Ok(()))?;
        let mut update = 0.;
        if !scenario.update.is_empty() {
            update = frames(screen, 30, &mut |screen, index| match index {
                0 => screen.set(&scenario.update),
                _ => Ok(()),
            })?;
        }
        let mut scroll = 0.;
        if let Some(mut at) = largest_scroll(screen) {
            let id = screen.runtime.instances()[at].identity;
            let mut step = if screen.viewport.position(at) >= screen.viewport.furthest(at) {
                -70.
            } else {
                70.
            };
            scroll = frames(screen, 60, &mut |screen, _| {
                let Some(now) = screen.follow(at, id) else {
                    return Ok(());
                };
                at = now;
                let next = screen.viewport.position(at) + step;
                if next < 0. || next > screen.viewport.furthest(at) {
                    step = -step
                }
                screen.viewport.scroll(at, step);
                Ok(())
            })?;
        }
        let grown = memory
            .zip(resident_kilobytes())
            .map_or(Value::Null, |(before, after)| {
                Value::Double((after - before).max(0.) / 1024.)
            });
        Ok(object([
            ("openMs", Value::Double(open)),
            ("firstFrameMs", Value::Double(first)),
            ("settleMs", Value::Double(settle)),
            ("updateMs", Value::Double(update)),
            ("scrollMs", Value::Double(scroll)),
            ("longestFrameMs", Value::Double(longest)),
            ("megaInstructions", Value::Null),
            ("megaCycles", Value::Null),
            ("millijoules", Value::Null),
            ("megabytes", grown),
            ("heapBlocks", Value::Null),
            ("layers", Value::Int(display.layers.len() as i64)),
        ]))
    })
}

pub(super) fn can_scroll(screen: &Screen<'_>, i: usize) -> bool {
    screen.viewport.scrollable(i)
        && screen.viewport.furthest(i) > 0.
        && screen.viewport.bounds(i).1
        && screen.viewport.active(i)
        && !screen.ancestors(i).any(|n| screen.hidden(n))
}

fn largest_scroll(screen: &Screen<'_>) -> Option<usize> {
    let area = |i: usize| {
        let (frame, _) = screen.viewport.bounds(i);
        frame.width * frame.height
    };
    (0..screen.runtime.instances().len())
        .filter(|&i| {
            screen.runtime.instances()[i].kind == NodeKind::Scroll as u8 && can_scroll(screen, i)
        })
        .take(32)
        .reduce(|best, i| if area(i) > area(best) { i } else { best })
}

fn said(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn field(file: &str, name: &str, separator: char) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let (_, value) = text
        .lines()
        .filter_map(|line| line.split_once(separator))
        .find(|(key, _)| key.trim() == name)?;
    Some(value.trim().trim_matches('"').to_owned())
}

fn machine() -> (Option<String>, Option<String>) {
    if cfg!(target_os = "macos") {
        let version = |key| said("/usr/bin/sw_vers", &[key]);
        let system = version("-productVersion")
            .zip(version("-buildVersion"))
            .map(|(version, build)| format!("Version {version} (Build {build})"));
        let model = said("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]);
        return (model, system);
    }
    if cfg!(windows) {
        let model = std::env::var("PROCESSOR_IDENTIFIER").ok();
        return (model, said("cmd", &["/c", "ver"]));
    }
    (
        field("/proc/cpuinfo", "model name", ':'),
        field("/etc/os-release", "PRETTY_NAME", '='),
    )
}

#[cfg(test)]
mod target_tests {
    use super::*;

    #[test]
    fn nearby_catalog_errors_are_not_silently_ignored() {
        let dir = std::env::temp_dir().join(format!("loom-bench-catalog-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let catalog = dir.join("Localizable.strings");
        fs::write(&catalog, "\"key\" = ").unwrap();
        let env = crate::check::Environment::default();
        let runner = Runner::new(&env).unwrap();
        assert!(screen_runner(&runner, &dir.join("page.loom")).is_err());
        fs::write(&catalog, "\"key\" = \"translated\";").unwrap();
        assert!(screen_runner(&runner, &dir.join("page.loom")).is_ok());
        fs::remove_file(catalog).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn rejects_colliding_report_keys() {
        let result = targets(&["a", "b"], None, |name| {
            Some(PathBuf::from(format!("{name}/card.loom")))
        });
        assert!(result.is_err());
    }

    #[test]
    fn accepts_distinct_scenarios() {
        let result = targets(&["a@first", "b@second"], None, |name| {
            (!name.contains('@')).then(|| PathBuf::from(format!("{name}/card.loom")))
        });
        assert!(result.is_ok());
    }
}
