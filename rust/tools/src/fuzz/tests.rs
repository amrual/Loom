
use super::command::{host, run_child, run_fuzz};
use super::driver::{self, Failure};
use super::{Target, input, run_case};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn directory(prefix: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("{prefix}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn words(text: &str) -> Vec<String> {
    text.split(' ').map(String::from).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn target_list_parsing_and_validation() {
    assert_eq!(Target::list(""), None);
    assert_eq!(Target::list("typo"), None);
    assert_eq!(Target::list("json,typo"), None);
    assert_eq!(Target::list("json,regex,gltf"), Some(vec![Target::Json, Target::Regex, Target::Gltf]));
    assert_eq!(Target::ALL.len(), 15);
    for target in Target::ALL {
        assert_eq!(Target::named(target.name()), Some(target));
    }
}

#[test]
fn ported_targets_produce_deterministic_inputs_and_execute_cleanly() {
    let counts = [
        (Target::Decoder, 1500),
        (Target::Compiler, 1500),
        (Target::Vm, 3000),
        (Target::Runtime, 120),
        (Target::Json, 500),
        (Target::Regex, 500),
        (Target::Date, 500),
        (Target::AudioPayload, 40),
        (Target::Shader, 400),
        (Target::Spelling, 200),
        (Target::Zstandard, 2000),
        (Target::SoundFile, 400),
        (Target::Aseprite, 200),
        (Target::ModelPayload, 40),
        (Target::Gltf, 20),
    ];
    for (target, count) in counts {
        assert!(target.ported());
        assert_eq!(input(target, 7, 3), input(target, 7, 3), "{}", target.name());
        let start = Instant::now();
        for i in 0..count {
            run_case(target, 0x10AD, i);
        }
        assert!(start.elapsed() < Duration::from_secs(120), "{}", target.name());
    }
    for target in Target::ALL.into_iter().filter(|target| !target.ported()) {
        assert_eq!(input(target, 7, 3), None, "{}", target.name());
    }
}

#[test]
fn inputs_match_the_ones_swift_makes() {
    let json = |i| hex(&input(Target::Json, 7, i).unwrap());
    assert_eq!(json(0), "7b2261223a7b2262223a5b225c75443833445c7544453030222c6e756c6c5d7d7d");
    assert_eq!(json(1), "5b5b5b3e");
    assert_eq!(json(2), "61223a7b2262803a5b225c757b2261223a7b2262803a5b225c754438330400754445383304007544453030");
    assert_eq!(input(Target::Vm, 7, 3).unwrap(), b"vm seed 7 iteration 3\n");
    assert_eq!(super::corpus().len(), 3);
    assert_eq!(hex(&input(Target::AudioPayload, 7, 1).unwrap()), "5447413101000200401f00000c0000000000806f3e0000");
    assert!(hex(&input(Target::Spelling, 7, 0).unwrap()).starts_with("53455420f354462d380a434f4d504f554e444d494e20310a"));
    assert!(hex(&input(Target::Shader, 7, 1).unwrap()).starts_with("4c4f4f4d5f4c415945525f45464645434354287329207b0a"));
}

#[test]
fn historical_regression_cases_stay_fast_and_clean() {
    let cases = [
        (Target::Vm, 1, 16720),
        (Target::Vm, 1, 17233),
        (Target::Vm, 4269, 496),
        (Target::Vm, 99, 47794),
        (Target::Runtime, 2, 75),
        (Target::Runtime, 2, 437),
        (Target::Runtime, 2, 978),
        (Target::Runtime, 7, 989),
    ];
    for (target, seed, iteration) in cases {
        let start = Instant::now();
        run_case(target, seed, iteration);
        assert!(start.elapsed() < Duration::from_secs(30), "{} {seed} {iteration}", target.name());
    }
}

#[test]
fn driver_stops_when_child_cannot_start() {
    let folder = directory("loom-fuzz-missing");
    let executable = folder.join("missing-executable");
    let mut lines = Vec::new();
    let failures: Vec<Failure> =
        driver::run(&executable, &[], &[Target::Json, Target::Date], 2.0, 7, &folder, 10.0, 400, &mut |line| {
            lines.push(line.to_string())
        });
    assert_eq!(failures.iter().map(|failure| failure.kind.as_str()).collect::<Vec<_>>(), ["spawn"]);
    assert_eq!(failures.iter().map(|failure| failure.target).collect::<Vec<_>>(), [Target::Json]);
    assert!(failures.iter().all(|failure| failure.input.is_none()));
    assert_eq!(lines, [format!("SPAWN json: could not start {}", executable.display())]);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
fn script(folder: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = folder.join(name);
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn driver_detects_child_crash_and_saves_reproducer() {
    let folder = directory("loom-fuzz-crash");
    let out = folder.join("out");
    let executable = script(&folder, "child", "#!/bin/sh\necho \"$4\"\necho done\nexit 3\n");
    let failures = driver::run(&executable, &[], &[Target::Json], 0.5, 7, &out, 10.0, 400, &mut |_| {});
    assert_eq!(failures.first().map(|failure| failure.kind.as_str()), Some("crash"));
    assert_eq!(failures.first().map(|failure| failure.iteration), Some(0));
    let saved = failures.first().and_then(|failure| failure.input.clone()).expect("a saved input");
    assert_eq!(fs::read(&saved).unwrap(), input(Target::Json, 7, 0).unwrap());
    assert_eq!(saved.file_name().unwrap(), "crash-json-7-0.txt");
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_child_gets_the_profile_and_the_saved_input_comes_from_its_corpus() {
    let folder = directory("loom-fuzz-profile");
    let at = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let saved = || {
        let mut inputs: Vec<_> = fs::read_dir(folder.join("out"))
            .unwrap()
            .map(|file| fs::read_to_string(file.unwrap().path()).unwrap_or_default())
            .filter(|text| text.contains("From the"))
            .collect();
        inputs.sort();
        inputs.dedup();
        fs::remove_dir_all(folder.join("out")).unwrap();
        inputs
    };
    fs::create_dir_all(folder.join("repo/profile")).unwrap();
    fs::write(folder.join("repo/profile/page.loom"), "Text(\"From the profile\")").unwrap();
    fs::create_dir(folder.join("shop")).unwrap();
    let child = script(&folder, "child", "#!/bin/sh\nshift 5\necho \"$@\" > \"$0.arguments\"\nexit 3\n");
    let args = [words("fuzz --targets runtime --seed 7 --seconds 1 --out"), vec![at("out"), "--repo".into(), at("repo"), "--profile".into(), at("shop")]].concat();
    for (tooling, expected) in [
        (r#","tooling":{"fuzzCorpusDirectory":"profile"}"#, &["Text(\"From the profile\")"][..]),
        ("", &[]),
    ] {
        fs::write(folder.join("shop/profile.json"), format!(r#"{{"name":"Shop","libraries":[]{tooling}}}"#)).unwrap();
        super::HOST.set(host(&args).unwrap());
        assert_eq!(run_fuzz(&args, &child, &mut |_| {}).exit_code, 1);
        assert_eq!(saved(), expected);
        assert_eq!(
            fs::read_to_string(at("child.arguments")).unwrap(),
            format!("--repo {} --profile {}\n", at("repo"), at("shop"))
        );
    }
    let profile = r#"{"name":"Shop","libraries":[],"prelude":"prelude.loom","tooling":{"fuzzCorpusDirectory":"profile"}}"#;
    fs::write(folder.join("shop/profile.json"), profile).unwrap();
    fs::write(folder.join("shop/prelude.loom"), "component {").unwrap();
    assert!(host(&args).is_err());
    fs::write(folder.join("shop/prelude.loom"), "component Badge() { Text(\"Shop\") }").unwrap();
    let own = host(&args).unwrap();
    assert!(own.prelude.is_some());
    assert_eq!(own.regressions, ["Text(\"From the profile\")"]);
    let bare = host(&args[..args.len() - 2]).unwrap();
    assert!(bare.prelude.is_none() && bare.regressions.is_empty());
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn driver_stops_when_a_child_refuses_its_arguments() {
    let folder = directory("loom-fuzz-refused");
    let executable = script(&folder, "child", "#!/bin/sh\nexit 2\n");
    let mut lines = Vec::new();
    let failures =
        driver::run(&executable, &["--repo".into(), "app".into()], &[Target::Json], 5.0, 7, &folder, 10.0, 400, &mut |line| {
            lines.push(line.to_string())
        });
    assert_eq!(failures.iter().map(|failure| failure.kind.as_str()).collect::<Vec<_>>(), ["refused"]);
    assert_eq!(lines, [format!("REFUSED json: exit code 2 from {} fuzz-run json 7 0 400 --repo app", executable.display())]);
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn driver_detects_child_hang() {
    let folder = directory("loom-fuzz-hang");
    let executable = script(&folder, "hang", "#!/bin/sh\nsleep 5\n");
    let arguments = ["fuzz-run", "json", "7", "0", "10"].map(String::from);
    let outcome = driver::spawn(&executable, &arguments, 0.25, Instant::now() + Duration::from_secs(5));
    assert_eq!(outcome.failure.as_deref(), Some("hang"));
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn driver_accepts_a_child_that_finishes() {
    let folder = directory("loom-fuzz-finish");
    let executable = script(&folder, "child", "#!/bin/sh\necho 0\necho 1\necho done\n");
    let arguments = ["fuzz-run", "json", "7", "0", "2"].map(String::from);
    let outcome = driver::spawn(&executable, &arguments, 5.0, Instant::now() + Duration::from_secs(5));
    assert_eq!(outcome, driver::Outcome { last: 1, finished: true, failure: None });
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn fuzz_command_rejects_invalid_targets_and_invalid_child_arguments() {
    let missing = Path::new("missing");
    let result = |text: &str| run_fuzz(&words(text), missing, &mut |_| {});
    let bad = result("fuzz --targets nope");
    assert_eq!(bad.exit_code, 2);
    assert!(bad.stderr.contains("--targets takes a comma-separated list"));
    let bad = result("fuzz --seed abc");
    assert_eq!(bad.exit_code, 2);
    assert!(bad.stderr.contains("--seed takes an unsigned integer"));
    for value in ["0", "-1", "nan", "inf", "abc"] {
        let bad = result(&format!("fuzz --seconds {value}"));
        assert_eq!(bad.exit_code, 2, "{value}");
        assert!(bad.stderr.contains("--seconds takes a positive finite number"), "{value}");
    }
    assert_eq!(run_child(&words("fuzz-run")), 2);
    assert_eq!(run_child(&words("fuzz-run bogus 1 0 5")), 2);
}
