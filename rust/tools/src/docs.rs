use crate::{Value, profile::Profile};
use loom_compiler::documentation::guide::{Guide, Host};
use std::{borrow::Cow, sync::LazyLock};

pub use loom_compiler::documentation::{
    bounded, index_sources, pages, reference, search,
    topics::{page, topics},
};
pub mod catalog;
mod command;
pub(crate) use command::{document, run};
use reference::HostVocabulary;

static BUNDLED: LazyLock<Guide> = LazyLock::new(|| guide(None, false, &[]));

pub(crate) fn guide(profile: Option<&Profile>, has_prelude: bool, libraries: &[Value]) -> Guide {
    let mut all = catalog::with(|catalog| catalog.libraries.clone());
    for library in libraries {
        let name = index_sources::get(library, "name");
        match all.binary_search_by_key(&name, |known| index_sources::get(known, "name")) {
            Ok(at) => all[at] = library.clone(),
            Err(at) => all.insert(at, library.clone()),
        }
    }
    let host = profile.map(|profile| Host {
        is_loaded: true,
        prelude: profile.prelude_docs.clone(),
        pages: profile
            .docs
            .iter()
            .map(|(topic, text)| (topic.clone(), text.clone()))
            .collect(),
        files: None,
    });
    let host = host.unwrap_or(Host {
        is_loaded: has_prelude,
        ..Host::default()
    });
    Guide::new(host, &all, None)
}

pub(crate) fn reference(prelude: &str, components: &str, host: &HostVocabulary) -> String {
    reference::reference(prelude, components, host, loom_text_tools::is_word_scalar)
}

pub fn lookup(query: &str, desktop: bool) -> Option<Cow<'static, str>> {
    let vocabulary = || {
        if desktop {
            HostVocabulary::default()
        } else {
            HostVocabulary::EMPTY
        }
    };
    BUNDLED.lookup(query, false, || reference("", "", &vocabulary()))
}

pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_is_followed_by_its_lines_of_the_stdlib_page() {
        let line = |start: &str| {
            let page = page("stdlib").unwrap();
            page.lines().find(|line| line.starts_with(start)).unwrap()
        };
        assert_eq!(
            lookup("abs", false).unwrap(),
            format!(
                "`abs(value: number) -> number`\n\nReturns the absolute value of a number.\n\n\
                 Example: `abs(delta)`\n\nstdlib topic: {}\n\nstdlib topic: {}",
                line("- Numbers: "),
                line("| Work with numbers ")
            )
        );
    }

    #[test]
    fn handlers_and_signatures_with_spaces_resolve_as_symbols() {
        for name in [
            "on key",
            "on fieldKey",
            "on paste",
            "on swipe",
            "on liveScroll",
            "on windowInput",
        ] {
            assert!(
                lookup(name, false).is_some_and(|text| text.contains(&format!("`{name}("))),
                "{name}"
            );
        }
        let toggle = lookup("Toggle", false).unwrap();
        assert_eq!(lookup("Toggle(isOn: $flag)", false).unwrap(), toggle);
        let section = lookup("input on key", false).unwrap();
        assert!(section.starts_with("### on key"));
        assert!(lookup("state themeKey", false).is_none());
    }

    #[test]
    fn reference_default_host_vocabulary_matches_builtins() {
        let plain = lookup("reference", true).unwrap();
        assert_eq!(reference("", "", &HostVocabulary::default()), plain);
        assert!(plain.contains(
            "## Theme colour tokens\n\naccent, accentText, background, black, blue, card, clear, gray, green, groupedBackground, indigo, muted, orange, overlay, pink, purple, red, secondary, separator, surface, systemBlue, systemOrange, systemTeal, systemYellow, teal, text, track, white, yellow\n\n"
        ));
        assert!(plain.contains(
            "## Font styles\n\nbody, callout, caption, footnote, headline, largeTitle, subheadline, title, title2\n\n"
        ));
        assert!(!plain.contains("## Images"));
    }

    #[test]
    fn reference_formats_custom_host_vocabulary_sections() {
        let host = HostVocabulary {
            colors: vec!["zeta".into(), "alpha".into()],
            fonts: vec!["display".into(), "body".into()],
            images: vec!["logo".into(), "arrow".into()],
            capabilities: Vec::new(),
        };
        let text = reference("", "", &host);
        assert!(text.ends_with(
            "## Theme colour tokens\n\nalpha, zeta\n\n## Font styles\n\nbody, display\n\n## Images\n\narrow, logo\n\nAny other name is drawn as an SF Symbol.\n\n"
        ));

        let text = reference("", "", &HostVocabulary::EMPTY);
        assert!(!text.contains("## Theme colour tokens"));
        assert!(!text.contains("## Font styles"));
        assert!(!text.contains("## Images"));
    }

    #[test]
    fn names_of_swiftui_that_loom_lacks_print_what_to_do_instead() {
        let rows = |text: &str| text.split('\n').filter(|line| line.starts_with("| ")).count();
        for (heading, names) in [
            (
                "start topic, What a document cannot see or do",
                &[("task", "Appear and disappear"), ("sheet", "Sheets"), ("NSPasteboard", "Clipboard")][..],
            ),
            (
                "start topic, SwiftUI names with a Loom form",
                &[
                    ("onScrollGeometryChange", "ScrollView(offset: $y)"),
                    ("GeometryReader", ".geometry($size)"),
                    ("ScrollViewReader", "scroll.to("),
                    ("scrollTo", "scroll.to("),
                    ("TextEditor", ".lineLimit(5)"),
                    ("contextMenu", "rootX"),
                    ("onKeyPress", "on key(name, modifiers)"),
                ],
            ),
        ] {
            for &(name, row) in names {
                let text = lookup(name, false).unwrap();
                assert!(text.starts_with(heading), "{name}: {text}");
                assert!(text.contains(row), "{name}: {text}");
                assert_eq!(rows(&text), 2, "{name}: {text}");
            }
        }
        assert!(lookup("onMenu", false).unwrap().contains("### onMenu"));
        assert!(lookup("onScroll", false).unwrap().contains("### onScroll"));
    }
}
