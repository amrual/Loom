use loom_compiler::{
    Record, Value, double_description,
    json::printed,
    language::Fields,
};
use loom_runtime::number::parse_double;
use loom_strings::{canonical, equal, splits_between};
use std::{borrow::Cow, collections::HashMap};

pub mod diff;
pub mod selector;
use selector::{Comparison, Filter, Subject};

pub const DEFAULT_SPACING: [i64; 10] = [0, 4, 6, 8, 10, 12, 14, 16, 20, 30];

pub(crate) fn rgba(text: &str) -> Option<[u8; 4]> {
    let s = text.strip_prefix('#')?;
    let n = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some(((n << 8) | 255).to_be_bytes()),
        8 => Some(n.to_be_bytes()),
        _ => None,
    }
}

pub fn numbers(v: &Value) -> Option<[f64; 4]> {
    let f = v.as_list()?;
    if f.len() != 4 {
        return None;
    }
    let mut values = [0.; 4];
    for (n, v) in values.iter_mut().zip(f) {
        *n = match v {
            Value::Bool(v) => {
                if *v {
                    1.
                } else {
                    0.
                }
            }
            _ => v.as_double()?,
        }
    }
    Some(values)
}

fn numeric(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Double(n) => Some(*n),
        Value::Bool(b) => Some(if *b { 1. } else { 0. }),
        _ => None,
    }
}

const SHOWN: [&str; 11] = [
    "id",
    "kind",
    "role",
    "path",
    "frame",
    "text",
    "source",
    "components",
    "skin",
    "clippedBy",
    "measurement",
];

fn joins(letter: char) -> bool {
    let joins = matches!(letter, '\u{1160}'..='\u{11ff}') || !splits_between('x', letter);
    joins && letter != '\u{200d}'
}

fn fold(letter: char, letters: &mut String) {
    match letter {
        'ı' | '\u{10000}'.. => letters.push(letter),
        _ => letters.extend(
            letter
                .to_lowercase()
                .flat_map(char::to_uppercase)
                .flat_map(char::to_lowercase),
        ),
    }
}

fn folded(text: &str) -> (String, Vec<usize>) {
    let mut all = String::with_capacity(text.len());
    let mut edges = vec![0];
    let mut group = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        fold(letter, &mut group);
        if letters.peek().is_none_or(|&next| !joins(next)) {
            all.push_str(&canonical(&group));
            edges.push(all.len());
            group.clear()
        }
    }
    (all, edges)
}

pub(crate) fn contains_case_insensitive(text: &str, part: &str) -> bool {
    if part.is_empty() {
        return false;
    }
    if text.is_ascii() && part.is_ascii() {
        return text
            .as_bytes()
            .windows(part.len())
            .any(|s| s.eq_ignore_ascii_case(part.as_bytes()));
    }
    let ((text, edges), (part, _)) = (folded(text), folded(part));
    let ends = |end: usize| edges.binary_search(&end).is_ok();
    let mut starts = edges.iter();
    starts.any(|&start| text[start..].starts_with(&part) && ends(start + part.len()))
}

fn printable(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(text) => Cow::Borrowed(text),
        Value::Double(number) => double_description(*number).into(),
        value => value.text().into(),
    }
}

fn is_component(row: &Value, name: &str) -> bool {
    let Some(components) = row.field("components").as_list() else {
        return false;
    };
    let name = canonical(name);
    components.iter().filter_map(Value::as_str).any(|call| {
        canonical(call)
            .strip_prefix(name.as_ref())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
    })
}

fn is_named(row: &Value, name: &str) -> bool {
    let mut names = ["id", "path", "kind"].iter();
    names.any(|key| row.string(key).is_some_and(|own| equal(own, name))) || is_component(row, name)
}

struct Index<'a> {
    rows: &'a [Value],
    frames: Vec<[f64; 4]>,
    parents: Vec<Option<usize>>,
    children: HashMap<Option<usize>, Vec<usize>>,
}

impl<'a> Index<'a> {
    fn new(rows: &'a [Value]) -> Self {
        let frame = |row: &Value| numbers(row.field("frame")).unwrap_or_default();
        let mut open = Vec::<usize>::new();
        let mut parents = Vec::with_capacity(rows.len());
        let mut children = HashMap::<_, Vec<usize>>::new();
        for (i, row) in rows.iter().enumerate() {
            open.truncate(row.integer("depth").unwrap_or_default().max(0) as usize);
            let parent = open.last().copied();
            parents.push(parent);
            children.entry(parent).or_default().push(i);
            open.push(i)
        }
        Self {
            rows,
            frames: rows.iter().map(frame).collect(),
            parents,
            children,
        }
    }
    fn ancestors(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.parents[i], |&i| self.parents[i])
    }
    fn overlaps(&self, i: usize, j: usize) -> bool {
        let shown = |i: usize| self.rows[i].field("visible") == &Value::Bool(true);
        let (a, b) = (self.frames[i], self.frames[j]);
        let meets = |side: usize| {
            let end = (a[side] + a[side + 2]).min(b[side] + b[side + 2]);
            end > a[side].max(b[side])
        };
        i != j && shown(i) && shown(j) && meets(0) && meets(1)
    }
    fn matches(&self, filter: &Filter<'_>, i: usize) -> bool {
        let (subject, comparison, target) = match filter {
            Filter::Side(side, comparison, number) => {
                return comparison.of(self.frames[i][*side], *number);
            }
            Filter::Row(subject, comparison, target) => (subject, *comparison, *target),
        };
        let row = &self.rows[i];
        let invert = comparison == Comparison::Unlike;
        let truth = |value: bool| Cow::Borrowed(if value { "true" } else { "false" });
        let actual = match *subject {
            Subject::Component => return is_component(row, target) != invert,
            Subject::Ancestor => {
                let mut above = std::iter::successors(self.parents[i], |&i| self.parents[i]);
                return above.any(|i| is_named(&self.rows[i], target)) != invert;
            }
            Subject::Parent => {
                let parent = self.parents[i];
                return parent.is_some_and(|i| is_named(&self.rows[i], target)) != invert;
            }
            Subject::Overlaps => {
                let mut beside = self.children[&self.parents[i]].iter();
                let named = |j: usize| target == "true" || is_named(&self.rows[j], target);
                return beside.any(|&j| named(j) && self.overlaps(i, j)) != invert;
            }
            Subject::Flag(name) => truth(row.field(name) == &Value::Bool(true)),
            Subject::Clipped => truth(row.contains("clippedBy")),
            Subject::Truncated => {
                let measured = row.field("measurement").field("truncated");
                truth(measured == &Value::Bool(true))
            }
            Subject::Style(name) => printable(row.field("style").field(name)),
            Subject::Field(name) => printable(row.field(name)),
        };
        if comparison == Comparison::Holds {
            return contains_case_insensitive(&actual, target);
        }
        if matches!(subject, Subject::Style(_)) && target.starts_with('#') {
            let color = rgba(target);
            return (color.is_some() && rgba(&actual) == color) != invert;
        }
        equal(&actual, target) != invert
    }
}

pub fn find(rows: &[Value], selector: &str, tokens: i64) -> Result<Record, String> {
    let filters = selector::parse(selector)?;
    let index = Index::new(rows);
    let mut budget = tokens.clamp(256, 64000) * 3 - 80;
    let mut matches = vec![];
    let mut count = 0;
    for (i, row) in rows.iter().enumerate() {
        if !filters.iter().all(|filter| index.matches(filter, i)) {
            continue;
        }
        count += 1;
        if budget <= 0 {
            continue;
        }
        let shown = SHOWN.iter().filter(|name| row.contains(name));
        let entry = Value::Record(Record::from_pairs(
            shown.map(|&name| (name.into(), row.field(name).clone())),
        ));
        budget -= printed(&entry).len() as i64 + 1;
        if budget >= 0 {
            matches.push(entry)
        }
    }
    let cut = rows.last().map(|row| row.field("more")) == Some(&Value::Bool(true));
    let more = count > matches.len() || cut;
    Ok(Record::from_pairs([
        ("count".into(), Value::Int(count as i64)),
        ("matches".into(), Value::list(matches)),
        ("more".into(), Value::Bool(more)),
    ]))
}

pub fn luminance(rgb: [u8; 4]) -> f64 {
    rgb[..3]
        .iter()
        .copied()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(byte, weight)| {
            let c = f64::from(byte) / 255.;
            weight
                * if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
        })
        .sum()
}

pub fn composite(ink: [u8; 4], paper: [u8; 4]) -> [u8; 4] {
    let alpha = u32::from(ink[3]);
    let inv = 255 - alpha;
    let channel = |i: usize| ((u32::from(ink[i]) * alpha + u32::from(paper[i]) * inv + 127) / 255) as u8;
    [channel(0), channel(1), channel(2), 255]
}

fn row_color(row: &Value, key: &str) -> Option<[u8; 4]> {
    row.field("style").string(key).and_then(rgba)
}

impl Index<'_> {
    fn contrast(&self, i: usize, canvas: [u8; 4]) -> Option<f64> {
        let foreground = row_color(&self.rows[i], "foreground")?;
        let mut chain: Vec<usize> = self.ancestors(i).collect();
        chain.reverse();
        chain.push(i);
        let mut background = canvas;
        for layer in chain {
            if let Some(paint) = row_color(&self.rows[layer], "background") {
                background = composite(paint, background);
            }
        }
        let a = luminance(composite(foreground, background));
        let b = luminance(background);
        Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
    }
}

pub fn contrast(rows: &[Value], index: usize, canvas: [u8; 4]) -> Option<f64> {
    (index < rows.len()).then(|| Index::new(rows).contrast(index, canvas)).flatten()
}

fn rect_contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

pub fn validate(rows: &[Value], safe_area: [f64; 4], dark: bool, spacing: &[i64]) -> Vec<Value> {
    let index = Index::new(rows);
    let mut issues = Vec::new();
    let canvas = if dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] };
    let name = |i: usize| -> Cow<'_, str> {
        rows[i]
            .string("id")
            .or_else(|| rows[i].string("path"))
            .map(Cow::Borrowed)
            .unwrap_or_else(|| Cow::Owned(format!("@{i}")))
    };
    let mut flag = |rule: &str, i: usize, detail: String| {
        let mut issue = Record::empty();
        issue.set("rule", Value::string(rule));
        issue.set("element", Value::string(&name(i)));
        issue.set("detail", Value::string(&detail));
        if let Some(source) = rows[i].as_record().and_then(|r| r.get("source")) {
            issue.set("source", source.clone());
        }
        issues.push(Value::Record(issue));
    };
    let visible = |i: usize| rows[i].field("visible") == &Value::Bool(true);
    let mut inputs = (0..rows.len()).filter(|&i| rows[i].string("kind") == Some("textField") && visible(i));
    if let Some(i) = inputs.next()
        && inputs.next().is_none()
        && index.frames[i][2] > safe_area[2] * 0.7
        && !rows
            .iter()
            .any(|row| row.field("tappable") == &Value::Bool(true) && row.string("kind") != Some("textField"))
    {
        let f = index.frames[i];
        let left = f[0] - safe_area[0];
        let right = (safe_area[0] + safe_area[2]) - (f[0] + f[2]);
        if (left - right).abs() > 1. {
            flag(
                "fieldInsets",
                i,
                format!("Single field has {left:?} pt left and {right:?} pt right"),
            );
        }
    }
    for (i, row) in rows.iter().enumerate() {
        let f = index.frames[i];
        let kind = row.string("kind").unwrap_or_default();
        if !visible(i) && row.field("offscreen") != &Value::Bool(true) {
            continue;
        }
        let clips = row
            .field("clippedBy")
            .as_list()
            .and_then(|list| list.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
        if let Some(clips) = clips {
            let scrolling = index
                .ancestors(i)
                .any(|a| matches!(rows[a].string("kind"), Some("scroll" | "list")));
            if !scrolling && !rect_contains(safe_area, f) {
                flag(
                    "overflow",
                    i,
                    format!(
                        "Outside safe area ({:?}, {:?}, {:?}, {:?})",
                        safe_area[0], safe_area[1], safe_area[2], safe_area[3]
                    ),
                );
            }
            let names: Vec<_> = clips
                .into_iter()
                .filter(|s| *s != "viewport" && !s.starts_with("scroll@") && !s.starts_with("list@"))
                .collect();
            if !names.is_empty() {
                flag("clipping", i, names.join(", "));
            }
        } else if !rect_contains(safe_area, f) {
            flag(
                "overflow",
                i,
                format!(
                    "Outside safe area ({:?}, {:?}, {:?}, {:?})",
                    safe_area[0], safe_area[1], safe_area[2], safe_area[3]
                ),
            );
        }
        if !visible(i) || f[2] <= 0. || f[3] <= 0. {
            continue;
        }
        if let Some(m) = row.field("measurement").as_record()
            && m.get("truncated") == Some(&Value::Bool(true))
        {
            let full = m
                .get("fullWidth")
                .filter(|v| !matches!(v, Value::Null))
                .map(printable)
                .unwrap_or(Cow::Borrowed("?"));
            let available = m
                .get("availableWidth")
                .filter(|v| !matches!(v, Value::Null))
                .map(printable)
                .unwrap_or(Cow::Borrowed("?"));
            flag("truncation", i, format!("{full} pt in {available} pt"));
        }
        if kind == "text"
            && let Some(ratio) = index.contrast(i, canvas)
        {
            let font = row.field("style").string("font").unwrap_or_default();
            let size = font
                .split(' ')
                .filter(|part| !part.is_empty())
                .next_back()
                .and_then(parse_double)
                .unwrap_or(0.);
            let minimum = if size >= 24. || (size >= 18.67 && font.to_lowercase().contains("bold")) {
                3.0
            } else {
                4.5
            };
            if ratio < minimum {
                flag("contrast", i, format!("{ratio:.2} below {minimum:.1}"));
            }
        }
        if row.field("tappable") == &Value::Bool(true) && !row.contains("disabled") && f[2].min(f[3]) < 24. {
            flag("target", i, format!("{:?} × {:?} pt", f[2], f[3]));
        }
        let layout = row.field("layout");
        if let Some(gap) = numeric(layout.field("spacing"))
            && !spacing.iter().any(|&s| s as f64 == gap)
        {
            flag("spacing", i, format!("{gap:?} pt"));
        }
        if matches!(kind, "vstack" | "hstack")
            && let Some(group) = index.children.get(&Some(i))
        {
            let visible_children: Vec<usize> = group
                .iter()
                .copied()
                .filter(|&c| {
                    visible(c)
                        && index.frames[c][2] > 0.
                        && index.frames[c][3] > 0.
                        && rows[c].string("kind") != Some("spacer")
                })
                .collect();
            let leading = kind == "vstack" && layout.string("align") == Some("leading");
            for pair in visible_children.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if index.overlaps(a, b) {
                    flag("overlap", b, format!("Intersects {}", name(a)));
                }
                if leading && (index.frames[a][0] - index.frames[b][0]).abs() > 1. {
                    flag(
                        "alignment",
                        b,
                        format!(
                            "Left edge {:?} vs {:?} of {}",
                            index.frames[b][0], index.frames[a][0], name(a)
                        ),
                    );
                }
            }
        }
    }
    if let Some(last) = rows.len().checked_sub(1)
        && rows[last].field("more") == &Value::Bool(true)
    {
        flag("incomplete", last, "Inspection limit reached".into());
    }
    issues
}
