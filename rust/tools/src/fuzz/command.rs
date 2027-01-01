
use super::{HostCorpus, Target, driver};
use crate::{arguments::Arguments, profile::Profile};
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, PartialEq, Eq)]
pub struct RunResult {
    pub exit_code: u8,
    pub stderr: String,
}

fn option<'a>(name: &str, args: &'a [String]) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

pub fn handles(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("fuzz") => true,
        Some("fuzz-run" | "fuzz-input") => true,
        _ => false,
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let corpus = match host(args) {
        Ok(corpus) => corpus,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let previous = super::HOST.replace(corpus);
    let result = run_code(args);
    super::HOST.set(previous);
    ExitCode::from(result)
}

pub(super) fn host(args: &[String]) -> Result<HostCorpus, String> {
    let Some((command, rest)) = args.split_first() else { return Ok(HostCorpus::default()) };
    let options = ["--targets", "--seconds", "--seed", "--out", "--repo", "--profile"];
    let parsed = Arguments::parse(command, rest, &options, &["--describe"])?;
    parsed.named_repository()?;
    let targets = if command == "fuzz" {
        parsed.values.get("--targets").and_then(|names| Target::list(names)).unwrap_or_else(|| Target::ALL.to_vec())
    } else {
        parsed.words.first().and_then(|name| Target::named(name)).into_iter().collect()
    };
    if !targets.iter().any(|target| matches!(target, Target::Decoder | Target::Compiler | Target::Runtime)) {
        return Ok(HostCorpus::default());
    }
    let root = parsed.values.get("--repo").map(Path::new);
    let Some(&folder) = parsed.values.get("--profile") else {
        return HostCorpus::load(&targets, root, None, None);
    };
    let profile = Profile::load(Path::new(folder)).map_err(|error| format!("{folder}: {error}"))?;
    let own = profile.fuzz_corpus_directory.as_deref();
    if own.is_some() && root.is_none() {
        return Err(format!("{folder}: fuzzCorpusDirectory needs --repo"));
    }
    HostCorpus::load(&targets, root, own, profile.prelude.as_deref())
}

fn run_code(args: &[String]) -> u8 {
    match args.first().map(String::as_str) {
        Some("fuzz") => {
            let executable = env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));
            let result = run_fuzz(args, &executable, &mut |line| println!("{line}"));
            eprint!("{}", result.stderr);
            result.exit_code
        }
        Some("fuzz-input") => print_inputs(args),
        _ => run_child(args),
    }
}

pub fn run_fuzz(args: &[String], executable: &Path, log: &mut dyn FnMut(&str)) -> RunResult {
    let targets = match option("--targets", args) {
        Some(names) => Target::list(names),
        None => Some(Target::ALL.to_vec()),
    };
    let Some(targets) = targets else {
        let names = Target::ALL.map(Target::name).join(", ");
        return RunResult { exit_code: 2, stderr: format!("--targets takes a comma-separated list of {names}\n") };
    };
    let seed = match option("--seed", args) {
        Some(raw) => match raw.parse::<u64>() {
            Ok(seed) => seed,
            Err(_) => return RunResult { exit_code: 2, stderr: "--seed takes an unsigned integer\n".into() },
        },
        None => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()),
    };
    let seconds = match option("--seconds", args) {
        Some(raw) => match raw.parse::<f64>() {
            Ok(seconds) if seconds.is_finite() && seconds > 0.0 => seconds,
            _ => return RunResult { exit_code: 2, stderr: "--seconds takes a positive finite number\n".into() },
        },
        None => 60.0,
    };
    let out = option("--out", args).map(PathBuf::from).unwrap_or_else(|| env::temp_dir().join("loom-fuzz"));
    let names = targets.iter().map(|target| target.name()).collect::<Vec<_>>().join(", ");
    log(&format!("fuzzing {names} with seed {seed}; failures go to {}", out.display()));
    let host = ["--repo", "--profile"].into_iter().filter_map(|name| Some([name, option(name, args)?]));
    let extra: Vec<_> = host.flatten().map(String::from).collect();
    let failures = driver::run(executable, &extra, &targets, seconds, seed, &out, 10.0, 400, log);
    RunResult { exit_code: u8::from(!failures.is_empty()), stderr: String::new() }
}

pub fn run_child(args: &[String]) -> u8 {
    let parsed = (|| {
        let target = Target::named(args.get(1)?)?;
        let seed = args.get(2)?.parse::<u64>().ok()?;
        let start = args.get(3)?.parse::<i64>().ok()?;
        let count = args.get(4)?.parse::<i64>().ok()?;
        Some((target, seed, start, count))
    })();
    let Some((target, seed, start, count)) = parsed else { return 2 };
    driver::child(target, seed, start, count);
    0
}

fn print_inputs(args: &[String]) -> u8 {
    let parsed = (|| {
        let target = Target::named(args.get(1)?)?;
        let seed = args.get(2)?.parse::<u64>().ok()?;
        let start = args.get(3)?.parse::<i64>().ok()?;
        let count = args.get(4)?.parse::<i64>().ok()?;
        Some((target, seed, start, count))
    })();
    let Some((target, seed, start, count)) = parsed else { return 2 };
    let describe = args.iter().any(|arg| arg == "--describe");
    for i in start..start.saturating_add(count) {
        let bytes = if describe { Some(super::vm::describe(seed, i).into_bytes()) } else { super::input(target, seed, i) };
        let Some(bytes) = bytes else { return 2 };
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        println!("{i}\t{hex}");
    }
    0
}
