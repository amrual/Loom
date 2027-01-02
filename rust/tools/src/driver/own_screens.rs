use super::loading::Loaded;
use crate::overrides::{Compiler, LoomCompiler, Origin, ScreenResolver};
use loom_compiler::{Trust, libraries::Libraries};
use loom_runtime::binary::DecodeProfile;
use std::{path::Path, rc::Rc};

impl Loaded {
    pub(super) fn take_changes(&mut self, folder: &Path, source: &str, libraries: &Libraries) {
        let id = self.file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let prelude = self.setup.prelude.as_ref().map(|(_, text)| text.as_str());
        let compiler = LoomCompiler::refusing_sensitive(libraries.clone());
        let mut resolver = ScreenResolver::new(Some(folder.to_owned()), prelude, None, false, compiler);
        resolver.grants_app_access = true;
        let is_changed = resolver.folder.override_path(&id).is_some();
        let mut folders = [folder.to_owned(), self.file.parent().unwrap_or(folder).to_owned()];
        if !is_changed {
            folders.reverse();
        }
        resolver.compiler.pictures = folders.into();
        resolver.compiler.limits = Some(if is_changed { DecodeProfile::Standard } else { DecodeProfile::Bundled });
        let (own, file) = (id.clone(), self.file.clone());
        resolver.baseline_source = Some(Rc::new(move |asked| (asked == own).then(|| file.clone())));
        if let Some(reason) = resolver.components_problem() {
            self.warnings.push(format!("components.loom is not used: {reason}"));
        }
        let (document, origin) = if is_changed {
            self.warnings.extend(resolver.change_refusal(&id, Some(&self.document)));
            resolver.resolve(&id, &self.document)
        } else if let Some(components) = resolver.user_components().filter(|_| resolver.change_refusal(&id, Some(&self.document)).is_none()) {
            let modules = resolver.baseline_modules(&id, Some(&self.file));
            resolver.checked(&folder.join("components.loom"), &self.document, || {
                let compiled = resolver.compiler.compile(source, Some(&components), Trust::App, true, modules.as_deref().map(|modules| modules as _), self.file.to_str());
                compiled.map_err(|failure| failure.message)
            })
        } else {
            return;
        };
        if let Origin::RejectedOverride(path, reason) = origin {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.warnings.push(format!("{id}: {name} is not used: {reason}"));
        }
        self.document = document;
        self.sites.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::options::Options;
    use std::{fs, path::PathBuf};

    struct Room(PathBuf);

    impl Room {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("loom-{name}-{}", std::process::id()));
            fs::create_dir_all(folder.join("mine")).unwrap();
            let room = Self(folder);
            room.write("screens/prelude.loom", "let pageInset = 20\ncomponent Title(text) { Text(text).font(size: 14) }");
            room.write("screens/page.loom", "state count = 1\nVStack { Title(text: \"Page\").id(\"title\")\nText(\"\\(pageInset)\").id(\"inset\") }");
            room
        }

        fn write(&self, name: &str, text: impl AsRef<[u8]>) {
            let file = self.0.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn load(&self, screen: &str) -> Loaded {
            let args = [self.0.join(screen), "--overrides".into(), self.0.join("mine")].map(|arg| arg.display().to_string());
            Options::parse(&args).unwrap().load().unwrap()
        }

        fn shown(&self, screen: &str) -> (Vec<u8>, Vec<String>) {
            let loaded = self.load(screen);
            (loaded.document.encoded().unwrap(), loaded.warnings)
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn components_that_cannot_be_read_say_why() {
        let room = Room::new("unreadable");
        let own = room.shown("screens/page.loom");
        let file = room.0.join("mine/components.loom");
        let refused = |reason: &str| {
            let (document, warnings) = room.shown("screens/page.loom");
            assert_eq!(document, own.0, "{reason}");
            assert_eq!(warnings, [format!("components.loom is not used: {reason}")]);
        };
        let regular = "expected a regular Loom source file of at most 1 MiB";
        fs::write(&file, [0x6c, 0x65, 0x74, 0xff, 0xfe]).unwrap();
        refused("expected UTF-8 Loom source of at most 1 MiB");
        fs::write(&file, vec![b'\n'; (1 << 20) + 1]).unwrap();
        refused(regular);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        refused(regular);
        #[cfg(unix)]
        {
            fs::remove_dir(&file).unwrap();
            std::os::unix::fs::symlink(room.0.join("gone.loom"), &file).unwrap();
            refused(regular);
        }
    }

    fn on_the_stack_of_the_program(check: fn()) {
        std::thread::Builder::new().stack_size(8 << 20).spawn(check).unwrap().join().unwrap();
    }

    #[test]
    fn a_screen_deeper_than_the_limit_is_not_used() {
        on_the_stack_of_the_program(|| {
            let room = Room::new("deep");
            let (own, _) = room.shown("screens/page.loom");
            let nested = |depth: usize| format!("state count = 1\n{}Text(\"mine\").id(\"inset\"){}", "VStack { ".repeat(depth), " }".repeat(depth));
            room.write("mine/page.loom", nested(20));
            let (document, warnings) = room.shown("screens/page.loom");
            assert!(document != own && warnings.is_empty(), "{warnings:?}");
            room.write("mine/page.loom", nested(66));
            assert_eq!(room.shown("screens/page.loom"), (own, vec!["page: page.loom is not used: tree too deep".into()]));
        });
    }

    #[test]
    fn components_that_take_too_many_steps_leave_the_screen() {
        on_the_stack_of_the_program(|| {
            let room = Room::new("steps");
            let (own, _) = room.shown("screens/page.loom");
            let doubled = (1..40).map(|n| format!("component Part{n}() {{ VStack {{ Part{}() Part{0}() }} }}\n", n - 1)).collect::<String>();
            room.write("mine/components.loom", format!("component Part0() {{ Text(\"\") }}\n{doubled}component Title(text) {{ Part39() }}"));
            let (document, warnings) = room.shown("screens/page.loom");
            assert_eq!(document, own);
            assert!(matches!(&warnings[..], [one] if one.starts_with("page: components.loom is not used: ")), "{warnings:?}");
        });
    }

    #[test]
    fn a_screen_with_a_sprite_sheet_follows_changed_components() {
        let room = Room::new("sprites");
        let sheet = |name: &str| {
            let sheets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Tests/Fixtures/aseprite");
            room.write("screens/hero.aseprite", fs::read(sheets.join(name)).unwrap());
            room.shown("screens/level.loom")
        };
        room.write("screens/level.loom", "spritesheet hero(aseprite: \"hero.aseprite\")\nSprite(\"hero\").padding(pageInset)");
        let (own, warnings) = sheet("abcd.aseprite");
        assert_eq!(warnings, [""; 0]);
        room.write("mine/components.loom", "let pageInset = 31");
        let (changed, warnings) = sheet("abcd.aseprite");
        assert_eq!(warnings, [""; 0]);
        assert_ne!(changed, own);
        let (other, warnings) = sheet("tags3.aseprite");
        assert_eq!(warnings, [""; 0]);
        assert_ne!(other, changed);
    }

    #[test]
    fn pictures_come_from_both_folders() {
        let room = Room::new("pictures");
        let picture = |width: usize| format!("<svg viewBox=\"0 0 {width} 10\"><path d=\"M0 0h{width}v10H0z\"/></svg>");
        let same = |width: usize| {
            let source = format!("Svg(\"\"\"{}\"\"\").id(\"art\")", picture(width));
            let compiler = LoomCompiler::default();
            compiler.compile(&source, None, Trust::App, false, None, None).unwrap().vectors().to_vec()
        };
        let drawn = || {
            let loaded = room.load("screens/card.loom");
            assert_eq!(loaded.warnings, [""; 0]);
            loaded.document.vectors().to_vec()
        };
        room.write("screens/card.loom", "Svg(\"logo.svg\").id(\"art\")");
        room.write("screens/logo.svg", picture(10));
        room.write("mine/components.loom", "let pageInset = 31");
        assert_eq!(drawn(), same(10));
        room.write("mine/logo.svg", picture(20));
        assert_eq!(drawn(), same(10));
        fs::remove_file(room.0.join("mine/logo.svg")).unwrap();
        room.write("mine/card.loom", "Svg(\"logo.svg\").id(\"art\")");
        assert_eq!(drawn(), same(10));
        room.write("mine/logo.svg", picture(20));
        assert_eq!(drawn(), same(20));
        assert_ne!(same(10), same(20));
    }

    #[test]
    fn a_changed_screen_imports_the_modules_of_its_own() {
        let room = Room::new("modules");
        room.write("screens/parts.loom", "component Part() { Text(\"part \\(pageInset)\").id(\"inset\") }");
        room.write("screens/page.loom", "import \"./parts.loom\"\nPart()");
        let own = room.shown("screens/page.loom");
        room.write("mine/page.loom", "import \"./parts.loom\"\nVStack { Part() }");
        let nested = room.shown("screens/page.loom");
        room.write("mine/parts.loom", "component Part() { Text(\"my part\").id(\"inset\") }");
        let changed = room.shown("screens/page.loom");
        assert!(own.0 != nested.0 && nested.0 != changed.0);
        assert_eq!([own.1, nested.1, changed.1], [vec![], vec![], Vec::<String>::new()]);
        #[cfg(unix)]
        {
            fs::remove_dir_all(room.0.join("mine")).unwrap();
            room.write("mine/components.loom", "let pageInset = 31");
            std::os::unix::fs::symlink(room.0.join("screens"), room.0.join("linked")).unwrap();
            let linked = room.shown("linked/page.loom");
            assert_eq!(linked, room.shown("screens/page.loom"));
            assert_eq!(linked.1, [""; 0]);
        }
    }
}
