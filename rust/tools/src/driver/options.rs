use crate::{Value, files, json, protocol::Fields, scenario::Scenarios};
use loom_runtime::number::parse_double;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage: LoomDesktop [screen.loom] [--mock file.json] [--prelude prelude.loom] [--scenario name] [--theme file.json[:name]]
                   [--icons folder|set.lvt] [--strings file.strings] [--media file.json] [--models file.json] [--sounds file.json|folder] [--overrides folder] [--size WxH] [--min-size WxH] [--place file.json] [--scale n] [--verbose] [--fixture]
                   [--shot out.png] [--element id] [--tree out.json] [--click x,y] [--tap id] [--menu x,y] [--hover x,y] [--scroll x,y,dx,dy] [--type text] [--key name]
                   [--key-down name] [--key-up name]
                   [--preedit text[@start,end]] [--commit text] [--drag x,y,path[,path]] [--drop x,y,path[,path]]
                   [--select x,y,x,y,clicks] [--swipe x,y,dx] [--pinch x,y,scale] [--wait seconds] [--glass gpui|flat]
                   [--mouse-down x,y] [--mouse-drag x,y] [--mouse-up x,y]
       LoomDesktop --spell text
";

const LARGEST_OFFSET: f64 = 1_048_576.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Down,
    Drag,
    Up,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Click([f64; 2]),
    Tap(String),
    Select { from: [f64; 2], to: [f64; 2], clicks: u32 },
    Menu([f64; 2]),
    Hover([f64; 2]),
    Scroll([f64; 4]),
    Swipe([f64; 3]),
    Pinch([f64; 3]),
    Type(String),
    Key(String),
    KeyDown(String),
    KeyUp(String),
    Preedit(String, Option<[u32; 2]>),
    Commit(String),
    Files { at: [f64; 2], paths: Vec<String>, is_released: bool },
    Mouse(Button, [f64; 2]),
    Wait(f64),
    Handle(String, Vec<Value>),
    Fill(String, String),
    ScrollFirst(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glass {
    Gpui,
    Flat,
}

#[derive(Debug, Default)]
pub struct Options {
    pub screen: Option<PathBuf>,
    pub mock: Option<PathBuf>,
    pub prelude: Option<PathBuf>,
    pub scenario: Option<String>,
    pub theme: Option<PathBuf>,
    theme_name: Option<String>,
    own_theme_name: Option<String>,
    pub icons: Option<PathBuf>,
    pub strings: Option<PathBuf>,
    pub media: Option<PathBuf>,
    pub models: Option<PathBuf>,
    pub sounds: Option<PathBuf>,
    pub overrides: Option<PathBuf>,
    pub size: Option<[f64; 2]>,
    pub has_own_size: bool,
    pub least_size: Option<[f64; 2]>,
    pub place: Option<PathBuf>,
    pub scale: f64,
    pub shot: Option<PathBuf>,
    pub element: Option<String>,
    pub tree: Option<PathBuf>,
    pub spell: Option<String>,
    pub steps: Vec<Step>,
    pub glass: Option<Glass>,
    pub background: Option<String>,
    pub title: Option<String>,
    pub is_verbose: bool,
    pub is_fixture: bool,
    pub is_dark: bool,
    pub asks_help: bool,
}

fn numbers<const N: usize>(text: &str, option: &str) -> Result<[f64; N], String> {
    let parts = text.split([',', 'x']).map(|part| parse_double(part).filter(|n| n.is_finite()));
    let found = parts.collect::<Option<Vec<_>>>().and_then(|all| all.try_into().ok());
    found.ok_or_else(|| format!("{option} needs {N} numbers"))
}

fn preedit(text: &str) -> Step {
    let marked = text.rsplit_once('@').and_then(|(text, offsets)| {
        let (start, end) = offsets.split_once(',')?;
        let offset = |part| parse_double(part).filter(|n| n.is_finite()).map(|n| n.clamp(0., LARGEST_OFFSET) as u32);
        Some(Step::Preedit(text.to_owned(), Some([offset(start)?, offset(end)?])))
    });
    marked.unwrap_or_else(|| Step::Preedit(text.to_owned(), None))
}

fn dropped(text: &str, option: &str) -> Result<Step, String> {
    let mut parts = text.splitn(3, ',');
    let (x, y) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let paths = parts.next().unwrap_or_default().split(',').map(str::to_owned).collect::<Vec<_>>();
    if paths.iter().any(String::is_empty) {
        return Err(format!("{option} needs x,y,path"));
    }
    if paths.iter().any(|path| path.contains('\n')) {
        return Err(format!("{option} paths cannot contain newlines"));
    }
    Ok(Step::Files { at: numbers(&format!("{x},{y}"), option)?, paths, is_released: option == "--drop" })
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self { scale: 2., ..Self::default() };
        let mut rest = args.iter().map(String::as_str);
        let mut verbose_flags = 0;
        while let Some(option) = rest.next() {
            if !option.starts_with("--") {
                if options.screen.replace(option.into()).is_some() {
                    return Err(format!("one screen only\n{USAGE}"));
                }
                continue;
            }
            match option {
                "--help" => {
                    options.asks_help = true;
                    return Ok(options);
                }
                "--verbose" => {
                    options.is_verbose = true;
                    verbose_flags += 1;
                }
                "--fixture" => options.is_fixture = true,
                _ => {
                    let value = rest.next().ok_or_else(|| format!("{option} needs a value\n{USAGE}"))?;
                    options.take(option, value)?;
                }
            }
        }
        if options.spell.is_some() && args.len() - verbose_flags != 2 {
            return Err("--spell takes one text and no other option".into());
        }
        if options.element.is_some() && options.shot.is_none() {
            return Err("--element needs --shot".into());
        }
        if options.tree.is_some() && options.shot.is_none() {
            return Err("--tree needs --shot".into());
        }
        Ok(options)
    }

    fn take(&mut self, option: &str, value: &str) -> Result<(), String> {
        let path = || Some(PathBuf::from(value));
        let text = || value.to_owned();
        match option {
            "--mock" => self.mock = path(),
            "--prelude" => self.prelude = path(),
            "--scenario" => self.scenario = Some(text()),
            "--theme" => self.choose_theme(value),
            "--icons" => self.icons = path(),
            "--strings" => self.strings = path(),
            "--media" => self.media = path(),
            "--models" => self.models = path(),
            "--sounds" => self.sounds = path(),
            "--overrides" if !Path::new(value).is_dir() => return Err("--overrides needs a folder".into()),
            "--overrides" => self.overrides = path(),
            "--size" => (self.size, self.has_own_size) = (Some(numbers(value, option)?), true),
            "--min-size" => self.least_size = Some(numbers(value, option)?),
            "--place" => self.place = path(),
            "--scale" => self.scale = numbers::<1>(value, option)?[0].clamp(1., 4.),
            "--shot" => self.shot = path(),
            "--element" => self.element = Some(text()),
            "--tree" => self.tree = path(),
            "--spell" => self.spell = Some(text()),
            "--glass" => {
                self.glass = Some(match value {
                    "gpui" => Glass::Gpui,
                    "flat" => Glass::Flat,
                    _ => return Err("--glass needs gpui or flat".into()),
                })
            }
            _ => {
                let step = Self::step(option, value)?.ok_or_else(|| format!("unknown option {option}\n{USAGE}"))?;
                self.steps.push(step);
            }
        }
        Ok(())
    }

    fn step(option: &str, value: &str) -> Result<Option<Step>, String> {
        let text = || value.to_owned();
        Ok(Some(match option {
            "--click" => Step::Click(numbers(value, option)?),
            "--tap" => Step::Tap(text()),
            "--select" => {
                let [x, y, to_x, to_y, clicks] = numbers(value, option)?;
                Step::Select { from: [x, y], to: [to_x, to_y], clicks: clicks.clamp(1., 3.) as u32 }
            }
            "--menu" => Step::Menu(numbers(value, option)?),
            "--hover" => Step::Hover(numbers(value, option)?),
            "--scroll" => Step::Scroll(numbers(value, option)?),
            "--swipe" => Step::Swipe(numbers(value, option)?),
            "--pinch" => Step::Pinch(numbers(value, option)?),
            "--type" => Step::Type(text()),
            "--key" => Step::Key(text()),
            "--key-down" => Step::KeyDown(text()),
            "--key-up" => Step::KeyUp(text()),
            "--preedit" => preedit(value),
            "--commit" => Step::Commit(text()),
            "--drag" | "--drop" => dropped(value, option)?,
            "--mouse-down" => Step::Mouse(Button::Down, numbers(value, option)?),
            "--mouse-drag" => Step::Mouse(Button::Drag, numbers(value, option)?),
            "--mouse-up" => Step::Mouse(Button::Up, numbers(value, option)?),
            "--wait" => {
                let [seconds] = numbers(value, option)?;
                Step::Wait(seconds)
            }
            _ => return Ok(None),
        }))
    }

    fn choose_theme(&mut self, value: &str) {
        let lower = value.to_ascii_lowercase();
        if let Some(mark) = lower.find(".json:") {
            let end = mark + ".json".len();
            self.theme = Some(value[..end].into());
            self.theme_name = Some(value[end + 1..].to_owned());
        } else if lower.ends_with(".json") {
            self.theme = Some(value.into());
        } else {
            self.theme_name = Some(value.to_owned());
        }
    }

    pub fn theme_name(&self, mock: Option<&str>) -> &str {
        let of_mock = match mock {
            Some("dark") => Some("Night"),
            Some("light") => Some("Day"),
            _ => self.own_theme_name.as_deref(),
        };
        self.theme_name.as_deref().or(of_mock).unwrap_or("Day")
    }

    pub fn follows_system(&self, mock: Option<&str>) -> bool {
        self.shot.is_none() && self.theme_name.is_none() && self.own_theme_name.is_none() && !matches!(mock, Some("dark" | "light"))
    }

    pub fn follow_folder(&mut self) -> Result<(), String> {
        let Some(screen) = self.screen.clone() else { return Ok(()) };
        self.follow_defaults(&screen)?;
        if self.mock.is_none() {
            self.mock = Scenarios::sidecars(&screen).next();
        }
        Ok(())
    }

    fn follow_defaults(&mut self, screen: &Path) -> Result<(), String> {
        let shared = screen.with_file_name("desktop.json");
        if !shared.exists() {
            return Ok(());
        }
        let wrong = |reason: &str| format!("{}: {reason}", shared.display());
        let bytes = files::bytes(&shared, 2 << 20, false).map_err(|error| wrong(&error))?;
        let all = json::read(&bytes, 65_536, 24, true).ok_or_else(|| wrong("expected JSON"))?;
        let name = screen.file_stem().and_then(|name| name.to_str()).unwrap_or_default();
        let own = all.as_record().ok_or_else(|| wrong("expected a JSON object"))?.get(name);
        let Some(own) = own else { return Ok(()) };
        if own.as_record().is_none() {
            return Err(wrong(&format!("{name} needs a JSON object")));
        }
        let text = |key: &str| match own.field(key) {
            Value::Null => Ok(None),
            value => value.as_str().map(|text| Some(text.to_owned())).ok_or_else(|| wrong(&format!("{key} of {name} needs a text"))),
        };
        let side = |key: &str| match own.field(key) {
            Value::Null => Ok(None),
            value => value.as_double().map(Some).ok_or_else(|| wrong(&format!("{key} of {name} needs a number"))),
        };
        let (mock, scenario, theme) = (text("mock")?, text("scenario")?, text("theme")?);
        (self.title, self.background) = (text("title")?, text("background")?);
        if self.mock.is_none() {
            if self.scenario.is_none() {
                self.mock = mock.map(|file| screen.with_file_name(file));
            }
            self.scenario = self.scenario.take().or(scenario);
        }
        if self.theme.is_none() && self.theme_name.is_none() {
            self.own_theme_name = theme;
        }
        if let (None, Some(width), Some(height)) = (self.size, side("width")?, side("height")?) {
            self.size = Some([width, height]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn parse(args: &[&str]) -> Result<Options, String> {
        let args = ["screen.loom"].iter().chain(args).map(|arg| arg.to_string()).collect::<Vec<_>>();
        Options::parse(&args)
    }

    #[test]
    fn a_wrong_number_or_count_is_refused_and_not_dropped() {
        for (option, value, count) in [
            ("--size", "420xbadx400", 2),
            ("--min-size", "420", 2),
            ("--scroll", "200,500,oops,0,-200", 4),
            ("--pinch", "10,20,oops,1.25", 3),
            ("--size", "420xx400", 2),
            ("--click", ",12,34", 2),
            ("--hover", "12,34,", 2),
            ("--scale", "2x", 1),
            ("--drag", ",12,34,file.txt", 2),
            ("--drop", "12,,34,file.txt", 2),
            ("--select", "1,2,,3,4,2", 5),
            ("--menu", "1", 2),
            ("--click", "1,2,3", 2),
            ("--scale", "NaN", 1),
            ("--wait", "-inf", 1),
        ] {
            assert_eq!(parse(&[option, value]).unwrap_err(), format!("{option} needs {count} numbers"), "{option} {value}");
        }
    }

    #[test]
    fn only_a_window_without_a_chosen_theme_follows_the_system() {
        let follows = |args: &[&str], mock| parse(args).unwrap().follows_system(mock);
        assert!(follows(&[], None));
        assert!(follows(&["--theme", "themes.json"], None));
        assert!(!follows(&["--theme", "themes.json:Day"], None));
        assert!(!follows(&["--theme", "Day"], None));
        assert!(!follows(&["--shot", "page.png"], None));
        assert!(!follows(&[], Some("dark")) && !follows(&[], Some("light")));
        let folder = std::env::temp_dir().join(format!("loom-follows-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("desktop.json"), r#"{"screen":{"theme":"Day"}}"#).unwrap();
        let mut options = Options { screen: Some(folder.join("screen.loom")), ..Options::default() };
        assert!(options.follows_system(None));
        options.follow_folder().unwrap();
        assert!(!options.follows_system(None));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_window_opened_in_the_dark_wears_the_night_of_its_theme_when_it_has_one() {
        use loom_runtime::layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}};
        struct Host;
        impl loom_runtime::access::AccessHost for Host {}
        impl TextHost for Host {
            fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
                TextAnswer { size: Size::default(), reusable: true }
            }
            fn image(&mut self, _: &str) -> Size {
                Size::default()
            }
        }
        const DAY: &str = r##""Day":{"colors":{"background":"#112233"},"fonts":{},"isDark":false}"##;
        const NIGHT: &str = r##""Night":{"colors":{"background":"#445566"},"fonts":{},"isDark":true}"##;
        let folder = std::env::temp_dir().join(format!("loom-night-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("page.loom"), "Rect().fill(.background)").unwrap();
        fs::write(folder.join("light.json"), r#"{"theme":"light"}"#).unwrap();
        fs::write(folder.join("dark.json"), r#"{"theme":"dark"}"#).unwrap();
        fs::write(folder.join("one.json"), format!("{{{DAY}}}")).unwrap();
        fs::write(folder.join("both.json"), format!("{{{DAY},{NIGHT}}}")).unwrap();
        let path = |name: &str| folder.join(name).display().to_string();
        let open = |args: &[String], is_dark: bool| {
            let args = [path("page.loom")].into_iter().chain(args.iter().cloned()).collect::<Vec<_>>();
            let mut options = Options::parse(&args).unwrap();
            options.follow_folder().unwrap();
            options.is_dark = is_dark;
            let live = options.load().unwrap().open(&options, &mut Host).unwrap();
            let background = |at: usize, palette: &[(String, [f64; 4])]| {
                let worn = loom_runtime::display::Theme::standard(at == 1).with_palette(&palette.iter().cloned().collect());
                let [red, green, blue, _] = worn.token("background").map(|part| (part * 255.).round() as u32);
                red << 16 | green << 8 | blue
            };
            (live.is_dark, live.palettes.map(|palettes| [0, 1].map(|at| background(at, &palettes[at]))))
        };
        let system = Some([0xefeff3, 0x1c1c1e]);
        for (args, is_dark, worn, backgrounds) in [
            (vec![], false, false, system),
            (vec![], true, true, system),
            (vec!["--theme".into(), "Day".into()], true, false, None),
            (vec!["--mock".into(), path("light.json")], true, false, None),
            (vec!["--mock".into(), path("dark.json")], false, true, None),
            (vec!["--theme".into(), path("one.json")], true, false, None),
            (vec!["--theme".into(), path("both.json")], false, false, Some([0x112233, 0x445566])),
            (vec!["--theme".into(), path("both.json")], true, true, Some([0x112233, 0x445566])),
        ] {
            assert_eq!(open(&args, is_dark), (worn, backgrounds), "{args:?} {is_dark}");
        }
        fs::write(folder.join("desktop.json"), r#"{"page":{"theme":"Day"}}"#).unwrap();
        assert_eq!(open(&[], true), (false, None));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn numbers_keep_their_separators_and_formats() {
        let options = parse(&["--size", "420x400", "--min-size", "300x200", "--place", "/tmp/place.json", "--scale", "1.5", "--scroll", "200,500x0,-2e2"]).unwrap();
        assert_eq!((options.size, options.least_size), (Some([420., 400.]), Some([300., 200.])));
        assert_eq!(options.place.as_deref(), Some(Path::new("/tmp/place.json")));
        assert_eq!(options.scale, 1.5);
        assert_eq!(["0", "9"].map(|scale| parse(&["--scale", scale]).unwrap().scale), [1., 4.]);
        assert_eq!(options.steps, [Step::Scroll([200., 500., 0., -200.])]);
        let options = parse(&["--select", "-20,3x40,50,2", "--pinch", "15x20,1.25"]).unwrap();
        let select = Step::Select { from: [-20., 3.], to: [40., 50.], clicks: 2 };
        assert_eq!(options.steps, [select, Step::Pinch([15., 20., 1.25])]);
    }

    #[test]
    fn dropped_files_keep_their_paths_and_release() {
        for option in ["--drag", "--drop"] {
            for separator in ["\n", "\r\n"] {
                let error = parse(&[option, &format!("12,34,first{separator}second.txt")]).unwrap_err();
                assert_eq!(error, format!("{option} paths cannot contain newlines"));
            }
            let options = parse(&[option, "-12.5,+34,first x file.txt,second.txt"]).unwrap();
            let paths = ["first x file.txt", "second.txt"].map(str::to_owned).to_vec();
            assert_eq!(options.steps, [Step::Files { at: [-12.5, 34.], paths, is_released: option == "--drop" }]);
            for value in ["12,34", "12,34,", "12,34,,", "12,34,,b", "12,34,a,", "12,34,a,,b"] {
                assert_eq!(parse(&[option, value]).unwrap_err(), format!("{option} needs x,y,path"), "{value}");
            }
        }
    }

    #[test]
    fn marked_text_keeps_its_at_signs() {
        for (value, text, selected) in [
            ("@", "@", None),
            ("name@example.com", "name@example.com", None),
            ("name@1,missing,2", "name@1,missing,2", None),
            ("name@example.com@5,8", "name@example.com", Some([5, 8])),
            ("@0,0", "", Some([0, 0])),
        ] {
            assert_eq!(parse(&["--preedit", value]).unwrap().steps, [Step::Preedit(text.into(), selected)], "{value}");
        }
    }

    #[test]
    fn a_dark_mock_does_not_replace_a_chosen_theme() {
        for (theme, mock, name) in [
            (None, Some("dark"), "Night"),
            (None, None, "Day"),
            (Some("Day"), Some("dark"), "Day"),
            (Some("themes.json:Custom"), Some("dark"), "Custom"),
            (Some("themes.json"), Some("dark"), "Night"),
            (Some("Palette.JSON"), Some("dark"), "Night"),
            (Some("My Palette.JsOn:Custom"), Some("dark"), "Custom"),
        ] {
            let options = parse(&theme.map_or(vec![], |theme| vec!["--theme", theme])).unwrap();
            assert_eq!(options.theme_name(mock), name, "{theme:?}");
        }
        assert_eq!(parse(&["--theme", "Palette.JSON"]).unwrap().theme, Some("Palette.JSON".into()));
        assert_eq!(parse(&["--theme", "My Palette.JsOn:Custom"]).unwrap().theme, Some("My Palette.JsOn".into()));
    }

    #[test]
    fn options_that_cannot_stand_alone_are_refused() {
        assert_eq!(parse(&["--element", "card"]).unwrap_err(), "--element needs --shot");
        assert_eq!(parse(&["--tree", "tree.json"]).unwrap_err(), "--tree needs --shot");
        assert_eq!(parse(&["--tree", "tree.json", "--shot", "shot.png"]).unwrap().tree, Some("tree.json".into()));
        let spell = |args: &[&str]| Options::parse(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        assert_eq!(spell(&["--spell", "beleive", "--verbose"]).unwrap().spell.as_deref(), Some("beleive"));
        let literal = spell(&["--spell", "--verbose"]).unwrap();
        assert_eq!(literal.spell.as_deref(), Some("--verbose"));
        assert!(!literal.is_verbose);
        assert_eq!(spell(&["--spell", "--verbose", "--fixture"]).unwrap_err(), "--spell takes one text and no other option");
        assert_eq!(spell(&["--spell", "--verbose", "screen.loom"]).unwrap_err(), "--spell takes one text and no other option");
        for more in [&["--fixture"][..], &["--scale", "2"], &["screen.loom"], &["--spell", "again"]] {
            assert_eq!(spell(&[&["--spell", "beleive"], more].concat()).unwrap_err(), "--spell takes one text and no other option");
        }
        assert_eq!(spell(&["--spell"]).unwrap_err(), format!("--spell needs a value\n{USAGE}"));
        assert_eq!(parse(&["--glass", "metal"]).unwrap_err(), "--glass needs gpui or flat");
        assert_eq!(parse(&["--overrides", "/absent/folder"]).unwrap_err(), "--overrides needs a folder");
        assert_eq!(parse(&["other.loom"]).unwrap_err(), format!("one screen only\n{USAGE}"));
        assert_eq!(parse(&["--size"]).unwrap_err(), format!("--size needs a value\n{USAGE}"));
        assert_eq!(parse(&["--colour", "red"]).unwrap_err(), format!("unknown option --colour\n{USAGE}"));
    }

    #[test]
    fn headless_commands_belong_to_the_compiler() {
        let commands = [
            &["--test", "sample.loom"][..], &["sample.loom", "--inspect"], &["sample.loom", "--validate"], &["sample.loom", "--budget"],
            &["sample.loom", "--record"], &["sample.loom", "--journal", "log.json"], &["sample.loom", "--profile"],
            &["--contract-test", "sample.loom"], &["sample.loom", "--drive"], &["sample.loom", "--query", "kind=text"],
            &["sample.loom", "--previews", "[]"], &["sample.loom", "--data", "none"],
        ];
        for args in commands {
            let command = args.iter().find(|arg| arg.starts_with("--")).unwrap();
            let args = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
            assert!(Options::parse(&args).is_err(), "{command}");
            assert!(!USAGE.contains(command), "{command}");
        }
    }

    #[test]
    fn the_folder_of_a_screen_gives_what_was_not_chosen() {
        let folder = std::env::temp_dir().join(format!("loom-options-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = |name: &str| folder.join(name);
        fs::write(path("desktop.json"), r#"{"fixture":{"title":"Card","mock":"bundled.json","scenario":"user","theme":"Night","background":"card","width":300,"height":200}}"#).unwrap();
        fs::write(path("fixture.mock.json"), "{}").unwrap();
        let screen = path("fixture.loom").display().to_string();
        let custom = path("custom.json").display().to_string();
        let open = |args: &[&str]| {
            let args = [screen.as_str()].iter().chain(args).map(|arg| arg.to_string()).collect::<Vec<_>>();
            let mut options = Options::parse(&args).unwrap();
            options.follow_folder().unwrap();
            options
        };
        for (args, mock, scenario) in [
            (&[][..], "bundled.json", Some("user")),
            (&["--scenario", "member"], "fixture.mock.json", Some("member")),
            (&["--mock", &custom], "custom.json", None),
            (&["--mock", &custom, "--scenario", "preview"], "custom.json", Some("preview")),
        ] {
            let options = open(args);
            assert_eq!((options.mock, options.scenario.as_deref()), (Some(path(mock)), scenario), "{args:?}");
        }
        let own = open(&[]);
        assert_eq!((own.title.as_deref(), own.background.as_deref(), own.size), (Some("Card"), Some("card"), Some([300., 200.])));
        assert_eq!(open(&["--size", "10x20"]).size, Some([10., 20.]));
        for option in ["--type", "--commit", "--preedit"] {
            assert_eq!(open(&[option, "--theme"]).theme_name(None), "Night", "{option}");
        }
        assert_eq!(open(&["--type", "--theme", "--theme", "Day"]).theme_name(None), "Day");
        assert_eq!(open(&["--theme", "themes.json"]).theme_name(None), "Day");
        fs::write(path("desktop.json"), r#"{"fixture":{"width":"wide"}}"#).unwrap();
        let mut options = Options::parse(std::slice::from_ref(&screen)).unwrap();
        assert!(options.follow_folder().unwrap_err().ends_with("width of fixture needs a number"));
        for entry in ["null", "[]", "\"Night\""] {
            fs::write(path("desktop.json"), format!(r#"{{"fixture":{entry}}}"#)).unwrap();
            assert!(options.follow_folder().unwrap_err().ends_with("fixture needs a JSON object"));
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
