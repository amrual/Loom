use std::{borrow::Cow, ops::Range};

pub use loom_compiler::{Edit, Fix};

pub fn apply<'a>(source: &'a str, fixes: &[&Fix]) -> (Cow<'a, str>, Vec<usize>) {
    let mut applied: Vec<usize> = Vec::new();
    let mut chosen: Vec<(Range<usize>, &str)> = Vec::new();
    let mut offsets: Vec<_> = fixes
        .iter()
        .flat_map(|fix| fix.0.iter().map(|edit| edit.offset))
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut units = 0;
    let mut byte = 0;
    let positions: Vec<_> = offsets
        .iter()
        .map(|&offset| {
            while units < offset && byte < source.len() {
                let c = source[byte..].chars().next().unwrap();
                units += c.len_utf16();
                byte += c.len_utf8();
            }
            (units == offset).then_some(byte)
        })
        .collect();
    for (i, &fix) in fixes.iter().enumerate() {
        if fix.0.is_empty() || applied.iter().any(|&n| fixes[n] == fix) {
            continue;
        }
        let batch: Option<Vec<_>> = fix
            .0
            .iter()
            .map(|edit| {
                let start = positions[offsets.binary_search(&edit.offset).ok()?]?;
                (!edit.old.is_empty() && source[start..].starts_with(&edit.old))
                    .then(|| (start..start + edit.old.len(), edit.new.as_str()))
            })
            .collect();
        let Some(mut batch) = batch else { continue };
        batch.sort_by_key(|(r, _)| r.start);
        if batch.windows(2).any(|p| p[0].0.end > p[1].0.start)
            || batch.iter().any(|(r, _)| {
                chosen
                    .iter()
                    .any(|(other, _)| r.start < other.end && other.start < r.end)
            })
        {
            continue;
        }
        chosen.extend(batch);
        applied.push(i);
    }
    if chosen.is_empty() {
        return (Cow::Borrowed(source), applied);
    }
    chosen.sort_by_key(|(r, _)| r.start);
    let mut text = String::with_capacity(source.len());
    let mut last = 0;
    for (r, new) in chosen {
        text.push_str(&source[last..r.start]);
        text.push_str(new);
        last = r.end
    }
    text.push_str(&source[last..]);
    (Cow::Owned(text), applied)
}

pub trait Findings {
    fn total(&self) -> usize;
    fn has_error(&self) -> bool;
    fn fixes(&self) -> Vec<&Fix>;
}

pub fn repair<'a, R: Findings>(
    source: &'a str,
    report: R,
    check: impl FnMut(&str) -> R,
) -> (Cow<'a, str>, R, Vec<Fix>) {
    let mut repaired = Vec::new();
    let (text, report) = repair_with(source, report, check, |_, fixes| {
        repaired.extend(fixes.iter().copied().cloned());
    });
    (text, report, repaired)
}

pub fn repair_with<'a, R: Findings>(
    source: &'a str,
    mut report: R,
    mut check: impl FnMut(&str) -> R,
    mut on_repair: impl FnMut(&R, &[&Fix]),
) -> (Cow<'a, str>, R) {
    let mut text = Cow::Borrowed(source);
    for _ in 0..20 {
        let fixes = report.fixes();
        if fixes.is_empty() || report.has_error() {
            break;
        }
        let total = report.total();
        let mut accepted = None;
        let singles = if fixes.len() > 1 { fixes.len() } else { 0 };
        for attempt in 0..=singles {
            let batch = if attempt == 0 {
                fixes.as_slice()
            } else {
                &fixes[attempt - 1..attempt]
            };
            let (next, applied) = apply(text.as_ref(), batch);
            if next == text {
                continue;
            }
            let checked = check(&next);
            if checked.has_error() || checked.total() >= total {
                continue;
            }
            let repaired: Vec<_> = batch
                .iter()
                .copied()
                .filter(|fix| applied.iter().any(|&index| batch[index] == *fix))
                .collect();
            on_repair(&report, &repaired);
            accepted = Some((next.into_owned(), checked));
            break;
        }
        let Some((next, checked)) = accepted else {
            break;
        };
        text = Cow::Owned(next);
        report = checked;
    }
    (text, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(offset: usize, old: &str, new: &str) -> Edit {
        Edit {
            offset,
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn only_matching_edits_that_do_not_overlap_are_applied() {
        let one = Fix(vec![edit(3, "keyframes", "X.keyframes")]);
        let overlapping = Fix(vec![edit(0, "a", "X"), edit(5, "yfram", "Y")]);
        let stale = Fix(vec![edit(0, "zz", "X")]);
        let outside = Fix(vec![edit(40, "a", "X")]);
        let empty = Fix(vec![edit(0, "", "X")]);
        let (text, indices) = apply(
            "ab keyframes cd",
            &[&one, &one, &overlapping, &stale, &outside, &empty],
        );
        assert_eq!(text, "ab X.keyframes cd");
        assert_eq!(indices, [0]);
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Found {
        fix: Option<Fix>,
        error: bool,
    }

    impl Findings for Vec<Found> {
        fn total(&self) -> usize {
            self.len()
        }
        fn has_error(&self) -> bool {
            self.iter().any(|found| found.error)
        }
        fn fixes(&self) -> Vec<&Fix> {
            self.iter().filter_map(|found| found.fix.as_ref()).collect()
        }
    }

    #[test]
    fn a_repair_that_brings_an_error_or_changes_nothing_is_not_taken() {
        let warning = |offset, old, new| Found {
            fix: Some(Fix(vec![edit(offset, old, new)])),
            error: false,
        };
        let good = warning(0, "a", "x");
        let bad = warning(1, "b", "y");
        let (text, report, repaired) = repair("ab", vec![good.clone(), bad.clone()], |text| {
            let mut found = Vec::new();
            if text.contains('a') {
                found.push(good.clone());
            }
            found.push(if text.contains('y') {
                Found {
                    fix: None,
                    error: true,
                }
            } else {
                bad.clone()
            });
            found
        });
        assert_eq!(text, "xb");
        assert_eq!(repaired, [good.fix.unwrap()]);
        assert_eq!(report, [bad]);
    }

    #[test]
    fn invalid_utf16_offsets_reject_the_whole_fix() {
        let valid = Fix(vec![edit(4, "z", "k")]);
        let invalid = Fix(vec![edit(0, "é", "e"), edit(2, "😀", "x")]);
        assert_eq!(
            apply("é😀 z", &[&invalid, &valid]),
            (Cow::Owned("é😀 k".into()), vec![1])
        );
    }
}
