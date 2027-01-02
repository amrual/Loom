#![forbid(unsafe_code)]

mod program;
#[path = "program/shop.rs"]
mod shop;

use loom_tools::driver::validate_bundled;
use program::{Folder, loomc, write};
use std::fs;

#[cfg(unix)]
#[test]
fn a_linked_source_is_not_replaced() {
    const PAGE: &str = r#"Text("Only copy")"#;
    let folder = Folder::new();
    write(&folder, "screen.loom", PAGE);
    std::os::unix::fs::symlink(folder.join("screen.loom"), folder.join("soft.loomb")).unwrap();
    fs::hard_link(folder.join("screen.loom"), folder.join("hard.loomb")).unwrap();
    for link in ["soft.loomb", "hard.loomb"] {
        let output = folder.join(link);
        let refused = loomc(&folder, &["screen.loom", "-o", output.to_str().unwrap()]);
        assert_eq!(refused.code, Some(2), "{link}");
        assert_eq!(
            fs::read_to_string(folder.join("screen.loom")).unwrap(),
            PAGE,
            "{link}"
        );
    }
}

#[test]
fn a_source_is_not_replaced_by_its_bytecode() {
    const PAGE: &str = r#"Text("Only copy")"#;
    let folder = Folder::new();
    for output in ["screen.loom", "./screen.loom"] {
        write(&folder, "screen.loom", PAGE);
        let refused = loomc(&folder, &["screen.loom", "-o", output]);
        assert_eq!(refused.code, Some(2), "{output}");
        assert!(refused.stderr.contains("overwrite"), "{}", refused.stderr);
        assert_eq!(
            fs::read_to_string(folder.join("screen.loom")).unwrap(),
            PAGE
        );
    }
    write(&folder, "screen.loomb", PAGE);
    let output = folder.join("screen.loomb");
    let compiled = loomc(&folder, &["screen.loom", "-o", output.to_str().unwrap()]);
    assert_eq!(compiled.code, Some(0), "{}", compiled.stderr);
    validate_bundled(&fs::read(output).unwrap()).unwrap();
    assert_eq!(
        fs::read_to_string(folder.join("screen.loom")).unwrap(),
        PAGE
    );
}

#[test]
fn a_page_is_compiled_dumped_and_read_back() {
    let folder = Folder::new();
    write(
        &folder,
        "hello.loom",
        "state count = 1\nVStack { Text(\"Hi\") }.id(\"root\")\n",
    );
    let compiled = loomc(&folder, &["hello.loom", "-o", "hello.loomb", "--dump"]);
    assert_eq!(compiled.code, Some(0), "{}", compiled.stderr);
    assert!(
        compiled.stdout.contains("state[0] count = 1"),
        "{}",
        compiled.stdout
    );
    assert!(!compiled.stdout.contains("state[1]"), "{}", compiled.stdout);
    assert!(
        compiled.stdout.contains("hello.loom:"),
        "{}",
        compiled.stdout
    );
    validate_bundled(&fs::read(folder.join("hello.loomb")).unwrap()).unwrap();

    let wrong = loomc(&folder, &["hello.loom", "-o", "-bad"]);
    assert_eq!(wrong.code, Some(2));
    assert!(
        wrong.stderr.contains("-o requires exactly one output path"),
        "{}",
        wrong.stderr
    );
    let twice = loomc(&folder, &["hello.loom", "-o", "a.loomb", "-o", "b.loomb"]);
    assert_eq!(twice.code, Some(2));

    write(
        &folder,
        "helpers.loom",
        "component Badge(label) { Text(label) }\n",
    );
    assert_eq!(loomc(&folder, &["helpers.loom"]).code, Some(1));
    let module = loomc(&folder, &["helpers.loom", "--skip-modules"]);
    assert_eq!(module.code, Some(0), "{}", module.stderr);
    assert_eq!(module.stdout, "helpers.loom: module\n");

    write(&folder, "broken.loom", "VStack { Text( }\n");
    let broken = loomc(&folder, &["broken.loom"]);
    assert_eq!(broken.code, Some(1));
    assert!(broken.stderr.contains("broken.loom:"), "{}", broken.stderr);
}

#[test]
fn a_page_is_compiled_with_an_exported_profile_or_with_its_parts() {
    let folder = Folder::new();
    shop::profile(&folder);
    let exported = loomc(
        &folder,
        &["export-profile", "host-profile", "--profile", "host"],
    );
    assert_eq!(exported.code, Some(0), "{}", exported.stderr);
    assert_eq!(exported.stdout, "host-profile: Shop profile\n");
    write(
        &folder,
        "cart.loom",
        "import shop\nVStack { PriceBadge(item: \"tea\")\nButton(\"Buy\") { shop.buy(\"tea\") } }\n",
    );
    let compile = |args: &[&str]| loomc(&folder, &[&["cart.loom"], args].concat());
    assert_ne!(compile(&[]).code, Some(0));
    let whole = compile(&["--profile", "host-profile", "-o", "cart.loomb"]);
    assert_eq!(whole.code, Some(0), "{}", whole.stderr);
    assert!(folder.join("cart.loomb").exists());
    let parts = compile(&[
        "--prelude",
        "host-profile/prelude.loom",
        "--library",
        "host-profile/libraries/shop.json",
    ]);
    assert_eq!(parts.code, Some(0), "{}", parts.stderr);
}

#[test]
fn prelude_parse_errors_report_and_excerpt_the_prelude() {
    let folder = Folder::new();
    write(&folder, "screen.loom", "Text(\"from screen\")\n");
    write(&folder, "broken.loom", "component {\n");
    let direct = loomc(&folder, &["screen.loom", "--prelude", "broken.loom"]);
    assert_eq!(direct.code, Some(1));
    assert!(direct.stderr.starts_with("broken.loom:1:"), "{}", direct.stderr);
    assert!(direct.stderr.contains("1 | component {"), "{}", direct.stderr);
    assert!(!direct.stderr.contains("screen.loom"), "{}", direct.stderr);
    assert!(!direct.stderr.contains("from screen"), "{}", direct.stderr);

    write(&folder, "host/profile.json", r#"{"name":"Bad","prelude":"bad_prelude.loom","libraries":[]}"#);
    write(&folder, "host/bad_prelude.loom", "component {\n");
    let profiled = loomc(&folder, &["screen.loom", "--profile", "host"]);
    assert_eq!(profiled.code, Some(1));
    assert!(profiled.stderr.contains("bad_prelude.loom:1:"), "{}", profiled.stderr);
    assert!(profiled.stderr.contains("1 | component {"), "{}", profiled.stderr);
    assert!(!profiled.stderr.contains("screen.loom"), "{}", profiled.stderr);
    assert!(!profiled.stderr.contains("from screen"), "{}", profiled.stderr);
}

#[test]
fn fmt_refuses_a_page_with_an_unclosed_string() {
    let folder = Folder::new();
    write(&folder, "open.loom", "VStack {\nText(\"\"\"\n  one\n      two\n}\n");
    let refused = loomc(&folder, &["fmt", "open.loom"]);
    assert_eq!(refused.code, Some(1));
    assert_eq!(refused.stdout, "");
    assert_eq!(refused.stderr, "open.loom: a string is not closed\n");

    write(&folder, "closed.loom", "VStack {\nText(\"\"\"\n  one\n      two\n\"\"\")\n}\n");
    let formatted = loomc(&folder, &["fmt", "closed.loom"]);
    assert_eq!(formatted.code, Some(0), "{}", formatted.stderr);
    assert_eq!(formatted.stdout, "VStack {\n    Text(\"\"\"\n  one\n      two\n\"\"\")\n}\n");
}

#[cfg(windows)]
#[test]
fn commands_read_and_write_on_a_share() {
    use loom_tools::{check::input_files, profile::Profile};
    use std::path::Path;

    let folder = Folder::new();
    let place = folder.to_str().unwrap();
    let share = format!(r"\\localhost\{}${}", &place[..1], &place[2..]);
    if !Path::new(r"\\localhost\C$").exists() {
        eprintln!("the drives of this computer are not shared");
        return;
    }
    let done = |directory: &Path, args: &[&str]| {
        let answer = loomc(directory, args);
        assert_eq!(
            answer.code,
            Some(0),
            "{args:?}: {}{}",
            answer.stdout,
            answer.stderr
        );
    };
    let elsewhere = std::env::temp_dir();
    done(
        &elsewhere,
        &["new", "component", &format!(r"{share}\Loom\badge")],
    );
    assert!(folder.join("Loom/badge.loom").exists());

    write(
        &folder,
        "Loom/parts.loom",
        "component Tile(text) { Text(text) }\n",
    );
    write(
        &folder,
        "Loom/home.loom",
        "import parts from \"./parts.loom\"\nparts.Tile(text: \"Ready\").id(\"tile\")\n",
    );
    let edit = r#"[{"op":"addModifier","element":"tile","value":"padding(8)"}]"#;
    let page = format!(r"{share}\Loom\home.loom");
    for (page, directory) in [
        (&*page, &*elsewhere),
        (r"Loom\home.loom", Path::new(&share)),
    ] {
        done(directory, &["check", page]);
        done(directory, &[page, "-o", &format!("{page}b")]);
        fs::remove_file(folder.join("Loom/home.loomb")).unwrap();
        done(directory, &["ast", page, edit, "--output", page]);
    }
    let edited = fs::read_to_string(folder.join("Loom/home.loom")).unwrap();
    assert!(edited.contains(".padding(8).padding(8)"), "{edited}");
    let names = |folder: &Path| {
        let files = input_files(folder).unwrap().into_iter();
        files
            .map(|file| file.file_name().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(Path::new(&share)), names(&folder));

    shop::profile(&folder);
    let host = folder.join("host");
    let profile = format!(r"{share}\profile");
    done(
        &elsewhere,
        &[
            "export-profile",
            &profile,
            "--profile",
            host.to_str().unwrap(),
        ],
    );
    assert_eq!(Profile::load(Path::new(&profile)).unwrap().name, "Shop");
}
