use crate::language::units::trim;
use std::collections::{BTreeMap, HashSet};

pub struct Symbol<'a> {
    pub topic: &'a str,
    pub heading: &'a str,
    pub body: String,
    pub view: bool,
}

pub fn bullet_names(body: &str) -> impl Iterator<Item = &str> {
    let end = loom_strings::characters(body)
        .take(120)
        .map(str::len)
        .sum::<usize>();
    let mut rest = &body[..end];
    let mut found = false;
    std::iter::from_fn(move || {
        loop {
            let (before, after) = rest.split_once('`')?;
            if found && before.contains(':') {
                return None;
            }
            let (mark, tail) = after.split_once('`')?;
            rest = tail;
            let name = mark
                .strip_prefix('.')
                .unwrap_or(mark)
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()?;
            if name.starts_with(char::is_lowercase) {
                found = true;
                return Some(name);
            }
        }
    })
    .take(4)
}

fn hover(lines: &[&str], view: bool) -> String {
    let mut paragraphs = Vec::new();
    let mut current = Vec::new();
    let mut fenced = false;
    for line in lines.iter().copied().chain([""]) {
        let marker = line.starts_with("```");
        if marker {
            fenced = !fenced;
        } else if fenced || line.starts_with("    ") {
            continue;
        }
        let blank = line.trim().is_empty();
        if (marker || blank || line.starts_with("- ") || line.starts_with('|'))
            && !current.is_empty()
        {
            paragraphs.push(current.join(" "));
            current.clear();
        }
        if !marker && !blank {
            current.push(line.trim());
        }
    }
    if view {
        if paragraphs.first().is_some_and(|p| p.starts_with('`')) {
            paragraphs.remove(0);
        }
        paragraphs.retain(|p| !p.starts_with("Also written "));
    }
    paragraphs.join("\n")
}

pub fn descriptions<'a>(
    views: &HashSet<&str>,
    pages: impl Iterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<&'a str, Symbol<'a>> {
    let mut output = BTreeMap::new();
    for (topic, markdown) in pages {
        for entry in super::sections(markdown)
            .into_iter()
            .filter(|s| s.level == 3)
        {
            for name in super::names(entry.heading) {
                let view = views.contains(name);
                if view || name.chars().next().is_some_and(char::is_lowercase) {
                    output.entry(name).or_insert_with(|| Symbol {
                        topic,
                        heading: entry.heading,
                        body: hover(&entry.body, view),
                        view,
                    });
                }
            }
        }
        let mut heading = "";
        for line in super::lines(markdown) {
            if line.starts_with('#') {
                heading = trim(line.trim_start_matches('#'));
            }
            if line.starts_with("- `") {
                let body = &line[2..];
                for name in bullet_names(body) {
                    output.entry(name).or_insert_with(|| Symbol {
                        topic,
                        heading,
                        body: body.into(),
                        view: false,
                    });
                }
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documentation::{
        lines,
        topics::{SYMBOL_PAGES, page},
    };

    fn bodies<'a>(pages: &[&'a str]) -> BTreeMap<&'a str, String> {
        let pages = pages.iter().map(|&text| ("", text));
        descriptions(&HashSet::from(["Text"]), pages).into_iter().map(|(name, symbol)| (name, symbol.body)).collect()
    }

    #[test]
    fn headings_win_within_a_page_and_the_first_page_wins_across_pages() {
        let first =
            "- `.glass`, `.glassGroup(spacing:)`: see `.other`\n\n### .glass\n\n`.glass()`\n\nFirst\nparagraph.";
        let later = "### .glassGroup\n\nLater.\n\n### .glass\n\nLast.";
        let docs = bodies(&[first, later]);
        assert_eq!(docs.len(), 2);
        assert_eq!(docs["glass"], "`.glass()`\nFirst paragraph.");
        assert_eq!(docs["glassGroup"], "`.glass`, `.glassGroup(spacing:)`: see `.other`");
    }

    #[test]
    fn view_hover_keeps_prose_and_lists_without_signatures_or_code() {
        let text = "### Text\n`Text(value)`\n\nAlso written `Text()`.\n\nBody.\n```loom\nText()\n```\n    code\n- first\n  continued\n- second\n| key | value |";
        let docs = bodies(&[text]);
        assert_eq!(docs["Text"], "Body.\n- first continued\n- second\n| key | value |");
    }

    #[test]
    fn bullet_scans_at_most_four_names_in_the_first_120_characters() {
        let body = format!("`Type` {}`.one` `two`", "🙂".repeat(107));
        assert_eq!(bullet_names(&body).collect::<Vec<_>>(), ["one"]);
        let list = "`a`, `b`, `c`, `d`, `e`";
        assert_eq!(bullet_names(list).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
    }

    #[test]
    fn every_name_is_described_the_same_with_other_line_endings() {
        let pages = || SYMBOL_PAGES.iter().filter_map(|topic| page(topic));
        let wide: Vec<_> = pages().map(|text| text.replace('\n', "\r\n")).collect();
        let narrow = bodies(&pages().collect::<Vec<_>>());
        assert!(narrow.len() > 300);
        assert_eq!(bodies(&wide.iter().map(String::as_str).collect::<Vec<_>>()), narrow);
    }

    #[test]
    fn a_page_has_the_same_lines_with_other_line_endings() {
        for topic in SYMBOL_PAGES.iter().chain(&["stdlib"]) {
            let narrow = page(topic).unwrap().replace("\r\n", "\n");
            let wide = narrow.replace('\n', "\r\n");
            assert!(lines(&narrow).count() > 20, "{topic}");
            assert!(lines(&wide).eq(narrow.split('\n')), "{topic}");
        }
        assert!(lines("a\r\n\rb\r").eq(["a", "\rb\r"]));
    }

    #[test]
    fn blanks_around_a_line_are_cut_and_line_ends_stay() {
        let blanks = ["", " ", "\t", "\u{a0}", "\u{2003}", " \t\u{3000}"];
        let ends = ["\n", "\r", "\r\n", "\u{b}", "\u{c}", "\u{85}", "\u{2028}"];
        let others = ["\0", "\u{1c}", "\u{301}", "\u{feff}", "é", "🙂", "x y"];
        for before in blanks {
            for after in blanks {
                assert_eq!(trim(&format!("{before}{after}")), "");
                for text in ends.iter().chain(&others) {
                    assert_eq!(trim(&format!("{before}{text}{after}")), *text, "{text:?}");
                    let between = format!("{text}{before}word{after}{text}");
                    assert_eq!(trim(&between), between);
                }
            }
        }
    }
}
