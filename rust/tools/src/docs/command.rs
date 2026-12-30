use super::{guide, quote, reference, reference::HostVocabulary};
use crate::{
    Value,
    arguments::Arguments,
    protocol::{Fields, object},
};
use loom_compiler::libraries::Library;

pub(crate) fn document(lib: &Library, manifest: &Value) -> Value {
    let functions = lib
        .functions
        .iter()
        .zip(manifest.field("functions").as_list().unwrap_or_default())
        .map(|(f, v)| {
            let kind = match v.string("kind") {
                Some("pure") => "value",
                k => k.unwrap_or_default(),
            };
            object([
                ("name", Value::string(&f.name)),
                ("kind", Value::string(kind)),
                ("access", v.field("access").clone()),
                ("signature", Value::string(&f.signature())),
                ("summary", v.field("summary").clone()),
                ("permission", v.field("permission").clone()),
                ("sensitive", Value::Bool(v.string("sensitive").is_some())),
            ])
        })
        .collect();
    object([
        ("name", Value::string(&lib.name)),
        ("summary", Value::string(&lib.summary)),
        ("functions", Value::list(functions)),
    ])
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let options = [
        "--repo",
        "--overrides",
        "--out",
        "--profile",
        "--prelude",
        "--library",
    ];
    let desktop = cfg!(target_os = "macos") && !args.iter().any(|a| a == "--json");
    let mut mac = Arguments::default();
    if desktop {
        for (i, arg) in args.iter().enumerate() {
            if options.contains(&arg.as_str())
                && let Some(value) = args.get(i + 1)
            {
                if arg == "--library" {
                    mac.libraries.push(value)
                } else {
                    mac.values.entry(arg).or_insert(value);
                }
            }
            if !arg.starts_with("--") && (i == 0 || !options.contains(&args[i - 1].as_str())) {
                mac.words.push(arg);
            }
        }
    }
    let args = if desktop && mac.words.first() != Some(&"cli") {
        mac
    } else {
        Arguments::parse("docs", args, &options, &["--host-prelude", "--help"])?
    };
    let mut libraries = Vec::new();
    let config = args.environment_with(|lib, v| libraries.push(document(lib, v)))?;
    let guide = guide(
        config.profile.as_ref(),
        config.prelude.is_some(),
        &libraries,
    );
    let mut names = guide.topics();
    let cli_guide_paths: &[&str] = if config
        .profile
        .as_ref()
        .is_some_and(|profile| profile.name == "Telegram")
    {
        &["docs/loom/tools/cli.md", "docs/tools/cli.md"]
    } else {
        &["docs/tools/cli.md"]
    };
    let cli = config.root.as_ref().and_then(|root| {
        cli_guide_paths
            .iter()
            .find_map(|path| std::fs::read_to_string(root.join(path)).ok())
    });
    if cli.is_some() {
        names.push("cli")
    }
    let topic = args.words.join(" ");
    if topic.is_empty() {
        return Ok(if args.json {
            format!(
                "{{\"ok\":true,\"topics\":[{}]}}",
                names
                    .iter()
                    .map(|id| quote(id))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        } else {
            format!("topics: {}", names.join(", "))
        });
    }
    let found = || {
        let prelude = config.prelude.as_ref().map_or("", |(_, source)| source);
        let vocabulary = if desktop {
            HostVocabulary::default()
        } else {
            HostVocabulary::EMPTY
        };
        Some(
            guide
                .lookup(&topic, false, || reference(prelude, "", &vocabulary))?
                .into_owned(),
        )
    };
    let text = cli.filter(|_| topic == "cli").or_else(found).ok_or_else(|| format!(
        "nothing named {topic} in the docs; \"search {topic}\" finds lines that mention it. Topics: {}; also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"",
        names.join(", ")
    ))?;
    Ok(if args.json {
        format!(
            "{{\"ok\":true,\"text\":{},\"topic\":{}}}",
            quote(&text),
            quote(&topic)
        )
    } else {
        text.strip_suffix('\n').unwrap_or(&text).to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docs::lookup;
    use loom_compiler::documentation::guide::{Guide, Host};
    use std::fs;

    fn asked(query: &str, topic: &str, article: &str) -> Option<String> {
        let host = Host {
            pages: vec![(topic.into(), article.into())],
            ..Host::default()
        };
        let guide = Guide::new(host, &[], None);
        guide
            .lookup(query, false, String::new)
            .map(|text| text.into_owned())
    }

    #[test]
    fn topic_continuations_open_by_the_id_returned_by_search() {
        let editor = crate::docs::page("hosting-editor").unwrap();
        for id in ["hosting-editor#2", "guide#2"] {
            let read =
                |query| asked(query, "guide", editor).unwrap_or_else(|| panic!("missing {query}"));
            let results = read("search TextKit editor pasteboard services");
            assert!(results.contains(&format!(". {id} · ")));
            let section = read(id);
            assert!(section.starts_with(&format!("{id} · ")));
            assert_eq!(read(&format!("{id} 1")), section);
        }
    }

    #[test]
    fn reference_lists_declared_parameters_and_keeps_unfinished_headers() {
        let source = r#"component Tile(name = "Doe, Jane", inset = [4, 8]) { Text(name) }
component Badge(label = "(new)", total = 3) { Text(label) }"#;
        let draft = "component Card(title, size = 2) {";
        let text = reference(source, draft, &HostVocabulary::EMPTY);
        assert!(text.contains("- `Tile(name, inset)`\n- `Badge(label, total)`"));
        assert!(text.contains("## User components\n\n- `Card(title, size)`"));
    }

    #[test]
    fn host_guides_symbols_library_pages_and_repository_cli() {
        let root = std::env::temp_dir().join(format!("loom-docs-{}", std::process::id()));
        fs::create_dir_all(root.join("docs/tools")).unwrap();
        let p = root.to_str().unwrap();
        fs::write(root.join("docs/tools/cli.md"), "# Shared CLI Guide\n").unwrap();
        fs::write(root.join("profile.json"),r#"{"name":"Shop","libraries":["shop.json"],"preludeDocs":"shop.md","docs":{"shopguide":"guide.md"}}"#).unwrap();
        fs::write(root.join("shop.json"),r#"{"name":"shop","summary":"Sample helpers.","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"public","summary":"Formats an item."}]}"#).unwrap();
        fs::write(root.join("shop.md"), "Use PriceBadge for prices.").unwrap();
        fs::write(
            root.join("guide.md"),
            "# Shopping\n\n## Checkout\n\nAlways show the currency.",
        )
        .unwrap();
        let docs =
            |words: &[&str]| run(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert!(docs(&["--profile", p]).contains("shopguide"));
        assert!(
            docs(&["shopguide", "checkout", "--profile", p]).contains("Always show the currency.")
        );
        assert!(docs(&["prelude", "--profile", p]).contains("PriceBadge"));
        assert!(docs(&["library/shop.price", "--profile", p]).contains("shop.price(item)"));
        assert!(docs(&["--repo", p, "--json"]).contains("\"cli\""));
        assert_eq!(docs(&["cli", "--repo", p]), "# Shared CLI Guide");
        assert!((1..=8).any(|i| {
            docs(&[
                "libraries",
                &i.to_string(),
                "--library",
                root.join("shop.json").to_str().unwrap(),
            ])
            .contains("shop.price")
        }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_grep_counts_the_words_it_misses_in_the_pages_of_a_host() {
        let page = "## Sample\nZzfixture zzfixture\nZZFIXTURE";
        let missed = asked("grep ZZfixture zzmissing zzfixture", "example", page).unwrap();
        assert_eq!(
            missed
                .lines()
                .filter(|line| line.starts_with("- "))
                .collect::<Vec<_>>(),
            [
                "- zzfixture: 2 lines; `loomc docs search zzfixture`",
                "- zzmissing: no lines",
                "- zzfixture: 2 lines; `loomc docs search zzfixture`",
            ]
        );
        let found = asked(
            "grep zzfixture zzmissing",
            "example",
            "## Sample\nzzfixture zzmissing",
        )
        .unwrap();
        assert!(
            found.contains("example › Sample: zzfixture zzmissing"),
            "{found}"
        );
    }

    #[test]
    fn a_grep_names_the_heading_without_its_line_ending() {
        let article = "## Sample\r\n\r\nFind zzlineprobe\r\n";
        assert_eq!(
            asked("grep zzlineprobe", "example", article).unwrap(),
            "example › Sample: Find zzlineprobe"
        );
        let missed = loom_compiler::documentation::lookup::Miss::Explain;
        let missed = loom_compiler::documentation::lookup::grep(
            "zzlineprobe\r zzabsent",
            &[],
            &[("example", article)],
            4000,
            40,
            missed,
        );
        assert!(missed.unwrap().contains("- zzlineprobe\r: no lines"));
        assert_eq!(asked("example", "example", article).unwrap(), article);
    }

    #[test]
    fn symbol_definitions_include_table_headers_and_follow_topic_order() {
        let found = lookup("unknown", false).unwrap();
        assert!(
            found.starts_with(
                "troubleshooting topic, Compiler messages\n\n| Message | Cause | Fix |"
            )
        );
        assert!(
            lookup("missing", false)
                .unwrap()
                .starts_with("screens topic, Bundled screens and overrides")
        );
    }
}
