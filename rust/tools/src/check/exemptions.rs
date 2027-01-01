use super::Issue;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) const NAMES: &[&str] = &[
    "fixed-text",
    "frame-work",
    "animated-layout",
    "eager-loop",
    "unscrolled-list",
    "row-height",
    "row-effect",
    "unsized-picture",
    "frame-padding",
    "dropped-modifiers",
    "invisible-button",
    "hidden-button",
    "text-transition",
    "idle-clock",
    "timeline-end",
    "repeated-search",
    "string-escape",
    "bad-constant",
    "terrain-static",
    "svg",
    "loop-names",
];

pub(crate) const FORM: &str = "// loom check: allow <check>: <reason>";
const MARKER: &str = "loom check:";

pub(crate) struct Exemption {
    line: u32,
    column: u32,
    name: String,
    reason: String,
    own_line: bool,
}

impl Exemption {
    fn is_valid(&self) -> bool {
        !self.reason.is_empty() && NAMES.contains(&self.name.as_str())
    }
}

pub(crate) fn scan(text: &str) -> Vec<Exemption> {
    if !text.contains(MARKER) {
        return Vec::new();
    }
    let comments = loom_compiler::SyntaxScan::new(text, false).comments;
    let mut found = Vec::new();
    let mut previous = 0;
    let mut offset = 0;
    let mut line = 1;
    for (mark, _) in text.match_indices(MARKER) {
        let Some(prefix) = text[..mark].trim_end_matches([' ', '\t']).strip_suffix("//") else {
            continue;
        };
        let gap = &prefix[previous..];
        previous = prefix.len();
        offset += gap.encode_utf16().count() as u64;
        line += gap.matches('\n').count() as u32;
        if comments.binary_search_by_key(&offset, |&(start, _)| start).is_err() {
            continue;
        }
        let before = prefix.rsplit('\n').next().unwrap_or_default();
        let column = loom_strings::characters(before).count() as u32 + 1;
        let rest = text[mark + MARKER.len()..].lines().next().unwrap_or_default().trim();
        let mut name = String::new();
        let mut reason = String::new();
        if let Some(after) = rest.strip_prefix("allow")
            && matches!(after.as_bytes().first(), Some(b' ' | b'\t'))
        {
            let after = after.trim();
            if let Some((left, right)) = after.split_once(':') {
                name = left.trim().to_owned();
                reason = right.trim().to_owned();
            } else {
                name = after.to_owned();
            }
        }
        found.push(Exemption {
            line,
            column,
            name,
            reason,
            own_line: before.bytes().all(|b| b == b' ' || b == b'\t'),
        });
    }
    found
}

pub(super) fn apply(
    issues: Vec<Issue>,
    file: &Path,
    text: &str,
    others: &HashMap<PathBuf, Vec<Exemption>>,
) -> Vec<Issue> {
    let own = scan(text);
    if own.is_empty() && others.is_empty() {
        return issues;
    }
    let mut used = HashSet::new();
    let mut kept = Vec::new();
    for issue in issues {
        if issue.severity != "warning" {
            kept.push(issue);
            continue;
        }
        let (Some(name), Some(line)) = (issue.check, issue.line) else {
            kept.push(issue);
            continue;
        };
        let same_file = issue.file == file;
        let list: &[Exemption] = if same_file {
            &own
        } else {
            others.get(&issue.file).map(Vec::as_slice).unwrap_or_default()
        };
        let first = list.partition_point(|e| e.line < line.saturating_sub(1));
        let hit = list[first..]
            .iter()
            .take_while(|e| e.line <= line)
            .position(|e| (e.line == line || e.own_line) && e.name == name && e.is_valid());
        if let Some(hit) = hit {
            if same_file {
                used.insert(first + hit);
            }
        } else {
            kept.push(issue);
        }
    }
    for (index, exemption) in own.into_iter().enumerate() {
        if used.contains(&index) {
            continue;
        }
        let message = if !exemption.name.is_empty() && exemption.reason.is_empty() {
            format!(
                "This exemption has no reason. Say why the place is right on purpose: {FORM} (loom docs troubleshooting)"
            )
        } else if exemption.name.is_empty() {
            format!("This exemption is not written as {FORM} (loom docs troubleshooting)")
        } else if !NAMES.contains(&exemption.name.as_str()) {
            format!(
                "This exemption names {}, which is not a check that has a place. The checks are {} (loom docs troubleshooting)",
                exemption.name,
                NAMES.join(", ")
            )
        } else {
            format!(
                "This exemption matches no {} warning on its line{}, so it can go (loom docs troubleshooting)",
                exemption.name,
                if exemption.own_line { " or the next" } else { "" }
            )
        };
        kept.push(Issue {
            file: file.to_path_buf(),
            severity: "warning",
            message,
            line: Some(exemption.line),
            column: Some(exemption.column),
            fix: None,
            check: None,
        });
    }
    kept
}
