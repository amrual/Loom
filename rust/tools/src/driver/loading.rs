use super::options::{Options, Step};
use crate::{
    arguments::{Arguments, Configured},
    files, runner,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::{Document, Value, language::Fields};
use std::path::{Path, PathBuf};

pub(super) fn setup(parsed: &Arguments<'_>, file: &Path) -> Result<Configured, String> {
    let mut setup = super::prelude::desktop(parsed)?;
    match parsed.values.get("--strings") {
        Some(path) => setup.env.strings = runner::strings::load(path.as_ref())?,
        None => runner::strings::load_nearby(file, &mut setup.env)?,
    }
    Ok(setup)
}

pub struct Loaded {
    pub file: PathBuf,
    pub setup: Configured,
    pub scenario: Scenario,
    pub document: Document,
    pub(crate) sites: Vec<runner::Site>,
    pub title: String,
    pub size: [f64; 2],
    pub warnings: Vec<String>,
    pub missing: Option<fn(&str, &str)>,
}

impl Options {
    pub fn load(&mut self) -> Result<Loaded, String> {
        self.follow_folder()?;
        let screen = self.screen.as_ref().ok_or(super::options::USAGE)?;
        let file = screen.canonicalize().map_err(|error| format!("{}: {error}", screen.display()))?;
        let nearby = || ["prelude/prelude.loom", "prelude.loom"].iter().find_map(|name| runner::nearby(&file, name));
        let prelude = self.prelude.clone().or_else(nearby).map(|path| path.display().to_string());
        let strings = self.strings.as_ref().map(|path| path.display().to_string());
        let given = [("--prelude", &prelude), ("--strings", &strings)];
        let values = given.into_iter().filter_map(|(name, path)| Some((name, path.as_deref()?))).collect();
        let setup = setup(&Arguments { values, ..Arguments::default() }, &file)?;
        let scenario = self.scenario()?;
        let bytes = files::bytes(&file, 1 << 20, false).map_err(|error| format!("{}: {error}", file.display()))?;
        let source = files::module_text(bytes).map_err(|_| format!("{}: expected UTF-8", file.display()))?;
        let libraries = runner::registry(&file, &setup.env)?;
        let compiled = runner::compiled_with_observer(&file, &source, &setup.env, &libraries, self.tree.is_some(), &|_| {}).map_err(|error| {
            let own = file.to_string_lossy();
            let place = error.file.as_deref().unwrap_or(&own);
            format!("{place}:{}:{}: {}", error.line, error.column, error.message)
        })?;
        let sites = runner::sites(&compiled, |module| module.map_or_else(|| file.display().to_string(), str::to_owned));
        let document = compiled.document;
        let own_title = Some(&*document.title).filter(|title| !title.is_empty()).map(str::to_owned);
        let stem = || file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let title = self.title.clone().or(own_title).unwrap_or_else(stem);
        let size = self.size.unwrap_or_else(|| self.usual_size(&scenario, &document));
        let libraries = self.overrides.is_some().then(|| libraries.into_owned());
        let mut loaded = Loaded { file, setup, scenario, document, sites, title, size, warnings: Vec::new(), missing: None };
        if let Some((folder, libraries)) = self.overrides.as_ref().zip(libraries) {
            loaded.take_changes(folder, &source, &libraries);
        }
        Ok(loaded)
    }

    fn scenario(&self) -> Result<Scenario, String> {
        let Some(mock) = &self.mock else {
            return match &self.scenario {
                Some(name) => Err(format!("no mock file for scenario {name}")),
                None => Ok(Scenario::default()),
            };
        };
        let all = Scenarios::of_file(mock)?;
        let name = self.scenario.as_deref().unwrap_or("default");
        let unknown = |_| {
            let names = all.names().collect::<Vec<_>>().join(", ");
            format!("no scenario {name} in {}; available: {names}", mock.file_name().unwrap_or_default().to_string_lossy())
        };
        all.resolve(name).cloned().map_err(unknown)
    }

    fn usual_size(&self, scenario: &Scenario, document: &Document) -> [f64; 2] {
        let of_page = |name: &str| {
            let side = document.meta.get(name).filter(|_| self.is_fixture).and_then(Value::as_double);
            side.filter(|side| (1.0..=2048.).contains(side))
        };
        let width = if self.is_fixture { 400. } else { 420. };
        [("width", scenario.width, width), ("height", scenario.height, 700.)]
            .map(|(name, chosen, usual)| chosen.or_else(|| of_page(name)).unwrap_or(usual))
    }
}

pub fn fixture_steps(scenario: &Scenario) -> Result<Vec<Step>, String> {
    let step = |action: &Value| {
        let fields = action.as_record().filter(|fields| fields.len() == 1);
        let (name, value) = fields.and_then(|fields| fields.iter().next()).ok_or("each scenario action is one command")?;
        let parts = value.as_list().unwrap_or_default();
        let step = match (&**name, parts) {
            ("handle", _) => value.as_str().or_else(|| value.field("name").as_str()).map(|handler| {
                Step::Handle(handler.to_owned(), value.field("args").as_list().unwrap_or_default().to_vec())
            }),
            ("tap", _) => value.as_str().map(|id| Step::Tap(id.to_owned())),
            ("type", [id, text]) => Some(Step::Fill(id.text(), text.text())),
            ("advance", _) => value.as_double().map(|millis| Step::Wait(millis / 1000.)),
            ("scroll", _) => value.as_double().map(Step::ScrollFirst),
            _ => None,
        };
        step.ok_or_else(|| format!("scenario action {name} is not supported here"))
    };
    scenario.actions.iter().map(step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_screen_opens_with_its_mock_title_and_size() {
        let folder = std::env::temp_dir().join(format!("loom-loading-{}", std::process::id()));
        fs::create_dir_all(folder.join("prelude")).unwrap();
        let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        write("prelude/prelude.loom", "component Card(name) { Text(name) }\n");
        write("Localizable.strings", "\"Greeting\" = \"Hello\";");
        write("card.loom", "meta width = 120\nmeta height = 80\nstate name = \"\"\nCard(name)");
        write("card.mock.json", r#"{"state":{"name":"Ann"},"scenarios":{"tall":{"height":900}}}"#);
        write("alone.loom", "Text(\"Hi\")");
        let load = |args: &[&str]| {
            let screen = folder.join(args[0]).display().to_string();
            let args = [screen.as_str()].iter().chain(&args[1..]).map(|arg| arg.to_string()).collect::<Vec<_>>();
            Options::parse(&args)?.load()
        };
        let card = load(&["card.loom"]).unwrap();
        assert_eq!((card.title.as_str(), card.size), ("card", [420., 700.]));
        assert_eq!(card.scenario.state["name"], Value::string("Ann"));
        assert_eq!(load(&["card.loom", "--scenario", "default"]).unwrap().scenario.state, card.scenario.state);
        assert_eq!(card.setup.env.strings["Greeting"], "Hello");
        assert_eq!(load(&["card.loom", "--fixture"]).unwrap().size, [120., 80.]);
        assert_eq!(load(&["alone.loom", "--fixture"]).unwrap().size, [400., 700.]);
        assert_eq!(load(&["card.loom", "--fixture", "--scenario", "tall"]).unwrap().size, [120., 900.]);
        assert_eq!(load(&["card.loom", "--size", "30x40"]).unwrap().size, [30., 40.]);
        let refused = |args: &[&str]| load(args).err().unwrap();
        assert_eq!(refused(&["card.loom", "--scenario", "wide"]), "no scenario wide in card.mock.json; available: default, tall");
        assert_eq!(refused(&["alone.loom", "--scenario", "wide"]), "no mock file for scenario wide");
        write("broken.loom", "Text(\"Hi\")\nNobody()");
        let broken = folder.join("broken.loom").canonicalize().unwrap();
        assert_eq!(refused(&["broken.loom"]), format!("{}:2:1: unknown view Nobody", broken.display()));
        assert!(refused(&["absent.loom"]).contains("absent.loom: "));
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_screen_opens_with_the_changes_of_a_folder() {
        let folder = std::env::temp_dir().join(format!("loom-changes-{}", std::process::id()));
        let changes = folder.join("changes");
        fs::create_dir_all(&changes).unwrap();
        fs::write(folder.join("prelude.loom"), "let gap = 8\ncomponent Card(name) { Text(name).padding(gap) }\n").unwrap();
        fs::write(folder.join("card.loom"), "state n = 1\nCard(\"Ann\")").unwrap();
        fs::write(folder.join("secret.loom"), "meta sensitive = true\nCard(\"Ann\")").unwrap();
        let load = |name: &str| {
            let args = [folder.join(name), "--overrides".into(), changes.clone()].map(|arg| arg.display().to_string());
            let loaded = Options::parse(&args).unwrap().load().unwrap();
            (loaded.document.encoded().unwrap(), loaded.warnings)
        };
        let (bundled, warnings) = load("card.loom");
        let (secret, _) = load("secret.loom");
        assert_eq!(warnings, [""; 0]);
        let write = |name: &str, text: &str| fs::write(changes.join(name), text).unwrap();
        write("components.loom", "let gap = 40");
        let (wide, warnings) = load("card.loom");
        assert!(wide != bundled && warnings.is_empty());
        assert_eq!(load("secret.loom").0, secret);
        write("components.loom", "let gap = ");
        let (kept, warnings) = load("card.loom");
        assert_eq!(kept, bundled);
        assert!(warnings[0].starts_with("card: components.loom is not used: "), "{warnings:?}");
        fs::remove_file(changes.join("components.loom")).unwrap();
        write("card.loom", "state n = 1\nCard(\"Bob\")");
        let (own, warnings) = load("card.loom");
        assert!(own != bundled && warnings.is_empty());
        write("card.loom", "Card(\"Bob\")");
        assert_eq!(load("card.loom"), (bundled, vec!["card: card.loom is not used: missing state: n".into()]));
        write("secret.loom", "Card(\"Bob\")");
        assert_eq!(load("secret.loom"), (secret, vec!["secret is a sensitive screen and can't be changed".into()]));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_change_calls_the_app_but_nothing_sensitive() {
        let folder = std::env::temp_dir().join(format!("loom-sensitive-{}", std::process::id()));
        let write = |name: &str, text: &str| {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("app/prelude.loom", "let pageInset = 20\ncomponent Title(text) { Text(text).font(size: 14) }");
        write("app/TelegramLibraries.json", r#"[{"name":"card","summary":"","functions":[{"name":"open","summary":"","kind":"action","access":"app"},
            {"name":"send","summary":"","kind":"action","access":"app","sensitive":"money"}]},
            {"name":"auth","summary":"","sensitive":"signIn","functions":[{"name":"leave","summary":"","kind":"action","access":"app"}]}]"#);
        write("card.loom", "import card\nimport auth\nTitle(text: \"own\").onTap { card.open() }");
        write("mine/card.loom", "import card\nText(\"mine\").onTap { card.open() }");
        let load = || {
            let of = |name: &str| folder.join(name).display().to_string();
            let args = [of("card.loom"), "--prelude".into(), of("app/prelude.loom"), "--overrides".into(), of("mine")];
            let loaded = Options::parse(&args).unwrap().load().unwrap();
            (loaded.document.encoded().unwrap(), loaded.warnings)
        };
        let (mine, warnings) = load();
        assert_eq!(warnings, [""; 0]);
        fs::remove_file(folder.join("mine/card.loom")).unwrap();
        let (own, _) = load();
        assert_ne!(own, mine);
        let money = "card.send moves money (payments, Stars, TON or gifts), so a screen change can't use it";
        let leaves = "auth.leave signs in or out, so a screen change can't use it";
        for (library, call, reason) in [("card", "card.send()", money), ("auth", "auth.leave()", leaves)] {
            write("mine/card.loom", &format!("import {library}\nText(\"mine\").onTap {{ {call} }}"));
            assert_eq!(load(), (own.clone(), vec![format!("card: card.loom is not used: 2:22: {reason}")]));
            fs::remove_file(folder.join("mine/card.loom")).unwrap();
            write("mine/components.loom", &format!("import {library}\ncomponent Title(text) {{ Text(text).onTap {{ {call} }} }}"));
            let (kept, warnings) = load();
            assert_eq!(kept, own);
            assert!(matches!(&warnings[..], [one] if one.starts_with("card: components.loom is not used: ") && one.ends_with(reason)), "{warnings:?}");
            fs::remove_file(folder.join("mine/components.loom")).unwrap();
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_fixture_plays_the_actions_of_its_scenario() {
        let scenario = |actions: &str| Scenario {
            actions: crate::json::parse(actions).unwrap().as_list().unwrap().to_vec(),
            ..Scenario::default()
        };
        let all = r#"[{"handle":"open"},{"handle":{"name":"move","args":[2]}},{"tap":"row"},{"type":["name","Ann"]},{"advance":250},{"scroll":40}]"#;
        let known = [
            Step::Handle("open".into(), vec![]),
            Step::Handle("move".into(), vec![Value::Int(2)]),
            Step::Tap("row".into()),
            Step::Fill("name".into(), "Ann".into()),
            Step::Wait(0.25),
            Step::ScrollFirst(40.),
        ];
        assert_eq!(fixture_steps(&scenario(all)).unwrap(), known);
        assert_eq!(fixture_steps(&scenario(r#"[{"key":"down"}]"#)).unwrap_err(), "scenario action key is not supported here");
        assert_eq!(fixture_steps(&scenario(r#"[{"tap":"a","key":"b"}]"#)).unwrap_err(), "each scenario action is one command");
    }
}
