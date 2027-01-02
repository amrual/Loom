use std::ops::Range;

#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    #[default]
    Pass,
    Deny,
    Allow,
    Paste,
    Undo,
    Redo,
    Speaking,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Checking {
    #[default]
    Other,
    Check,
    Panel,
    Ignore,
    Learn,
    Change,
    Spelling,
    Grammar,
    Correction,
    Quotes,
    Dashes,
    Replacement,
    Smart,
    Links,
    Detectors,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Decision {
    pub permission: Permission,
    pub checking: Checking,
}

pub fn decide(selector: &str, editable: bool, length: usize, selected: bool) -> Decision {
    use Checking::*;
    use Permission::*;
    let allow = |yes| if yes { Allow } else { Deny };
    let checking = match selector {
        "checkSpelling:" => Check,
        "showGuessPanel:" => Panel,
        "ignoreSpelling:" => Ignore,
        "learnSpelling:" => Learn,
        "changeSpelling:" | "applySpellingGuess:" => Change,
        "toggleContinuousSpellChecking:" => Spelling,
        "toggleGrammarChecking:" => Grammar,
        "toggleAutomaticSpellingCorrection:" => Correction,
        "toggleAutomaticQuoteSubstitution:" => Quotes,
        "toggleAutomaticDashSubstitution:" => Dashes,
        "toggleAutomaticTextReplacement:" => Replacement,
        "toggleSmartInsertDelete:" => Smart,
        "toggleAutomaticLinkDetection:" => Links,
        "toggleAutomaticDataDetection:" => Detectors,
        _ => Other,
    };
    let permission = match checking {
        Check | Panel => allow(length > 0),
        Ignore | Learn | Change => allow(editable),
        Other => match selector {
            "copy:" => allow(selected),
            "cut:" | "delete:" => allow(editable && selected),
            "paste:" | "pasteAsPlainText:" => if editable { Paste } else { Deny },
            "undo:" => if editable { Undo } else { Deny },
            "redo:" => if editable { Redo } else { Deny },
            "selectAll:" | "startSpeaking:" => allow(length > 0),
            "stopSpeaking:" => Speaking,
            "toggleBoldface:" | "toggleItalics:" | "toggleUnderline:" => Deny,
            "uppercaseWord:" | "lowercaseWord:" | "capitalizeWord:" | "replaceQuotesInSelection:"
            | "replaceDashesInSelection:" | "replaceTextInSelection:" => allow(editable && length > 0),
            "orderFrontSubstitutionsPanel:" | "lookUpInDictionary:" => Allow,
            _ => Pass,
        },
        _ => Allow,
    };
    Decision { permission, checking }
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Command {
    #[default]
    Host,
    Consume,
    Move,
    SelectAll,
    Copy,
    Cut,
    Delete,
    Erase,
    Paste,
    PasteRich,
    Undo,
    Redo,
    Newline,
    Tab,
}

pub fn command(selector: &str, secure: bool, rich: bool) -> Command {
    use super::editing::{Motion, Unit};
    use Command::*;
    match selector {
        "copy:" | "cut:" | "startSpeaking:" | "lookUpInDictionary:" if secure => Consume,
        "selectAll:" => SelectAll,
        "copy:" => Copy,
        "cut:" => Cut,
        "delete:" => Delete,
        "paste:" if rich && !secure => PasteRich,
        "paste:" | "pasteAsPlainText:" => Paste,
        "undo:" => Undo,
        "redo:" => Redo,
        "insertNewline:" | "insertLineBreak:" | "insertParagraphSeparator:" | "insertNewlineIgnoringFieldEditor:" => Newline,
        "insertTab:" | "insertTabIgnoringFieldEditor:" => Tab,
        name if Unit::erased_by(name).is_some() => Erase,
        name if Motion::selector(name).is_some() => Move,
        _ => Host,
    }
}

pub const MAX_GUESSES: usize = 8;
pub fn guesses<T>(items: &[T]) -> &[T] {
    &items[..items.len().min(MAX_GUESSES)]
}
pub fn valid_lookup(word: &str) -> bool {
    word.chars().any(char::is_alphanumeric)
}
pub fn mapped_run(start: usize, prefix: usize) -> Range<usize> {
    start..start.max(prefix)
}
pub fn replacement_order(ranges: &[Range<usize>], scope: Range<usize>, out: &mut Vec<usize>) {
    out.clear();
    out.extend(ranges.iter().enumerate().filter_map(|(i, r)| {
        (r.is_empty() || scope.start <= r.start && r.end <= scope.end).then_some(i)
    }));
    out.sort_unstable_by_key(|&i| (std::cmp::Reverse(ranges[i].start), i));
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub range: Range<usize>,
    pub update_typing: bool,
}
pub fn adjusted(
    initial: Range<usize>,
    scope: Range<usize>,
    edits: impl IntoIterator<Item = (Range<usize>, usize)>,
) -> Selection {
    let update_typing = initial.is_empty();
    let mut end = scope.end as i128;
    let mut caret = initial.start;
    for (range, replacement) in edits {
        end += replacement as i128 - range.len() as i128;
        if range.end <= caret {
            caret = (caret - range.len()).saturating_add(replacement)
        } else if range.start < caret {
            caret = range.start.saturating_add(replacement)
        }
    }
    let range = if update_typing {
        caret..caret
    } else {
        scope.start..end.clamp(scope.start as i128, usize::MAX as i128) as usize
    };
    Selection {
        range,
        update_typing,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secure_editor_consumes_export_commands_and_only_imports_plain_text() {
        for name in ["copy:", "cut:", "lookUpInDictionary:", "startSpeaking:"] {
            assert_eq!(command(name, true, false), Command::Consume);
            assert_ne!(command(name, false, false), Command::Consume);
        }
        assert_eq!(command("paste:", true, true), Command::Paste);
        assert_eq!(command("paste:", false, true), Command::PasteRich);
        assert_eq!(command("pasteAsPlainText:", false, true), Command::Paste);
        assert_eq!(command("delete:", true, false), Command::Delete);
    }

    #[test]
    fn command_matrix() {
        for (name, edit, len, speak, allowed) in [
            ("uppercaseWord:", true, 5, false, true),
            ("uppercaseWord:", false, 5, false, false),
            ("replaceQuotesInSelection:", true, 0, false, false),
            ("startSpeaking:", false, 1, false, true),
            ("startSpeaking:", true, 0, false, false),
            ("stopSpeaking:", false, 0, true, true),
            ("stopSpeaking:", false, 10, false, false),
            ("lookUpInDictionary:", false, 0, false, true),
            ("orderFrontSubstitutionsPanel:", false, 0, false, true),
        ] {
            let access = decide(name, edit, len, false).permission;
            assert_eq!(access == Permission::Allow || (access == Permission::Speaking && speak), allowed);
        }
        use Permission::*;
        for (name, access) in [("paste:", Paste), ("pasteAsPlainText:", Paste), ("undo:", Undo), ("redo:", Redo)] {
            assert_eq!(decide(name, true, 0, false).permission, access);
            assert_eq!(decide(name, false, 3, true).permission, Deny);
        }
        for name in ["copy:", "cut:", "delete:"] {
            assert_eq!(decide(name, true, 5, false).permission, Deny);
            assert_eq!(decide(name, true, 5, true).permission, Allow);
            assert_eq!(decide(name, false, 5, true).permission, if name == "copy:" { Allow } else { Deny });
        }
        assert_eq!(decide("copy", true, 5, true).permission, Pass);
        assert_eq!(decide("selectAll:", false, 0, false).permission, Deny);
        assert_eq!(decide("selectAll:", false, 2, false).permission, Allow);
        assert_eq!(decide("toggleBoldface:", true, 5, true).permission, Deny);
    }
    #[test]
    fn guesses_and_lookup() {
        assert_eq!(
            guesses(&(1..=12).collect::<Vec<_>>()),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert!(valid_lookup("Swift6") && valid_lookup("hello!"));
        assert!(!valid_lookup("...---") && !valid_lookup(""));
    }
    #[test]
    fn mapped_range_growth_and_clamp() {
        assert_eq!(mapped_run(3, 7), 3..7);
        assert_eq!(mapped_run(5, 2), 5..5);
    }
    #[test]
    fn descending_indices_inside_scope() {
        let mut out = vec![];
        replacement_order(&[0..3, 2..4, 5..8, 9..13, 10..12], 2..10, &mut out);
        assert_eq!(out, [2, 1]);
    }
    #[test]
    fn adjusted_caret_and_expanded_ranges() {
        assert_eq!(
            adjusted(2..10, 2..10, [(6..8, 5), (2..3, 0)]),
            Selection {
                range: 2..12,
                update_typing: false
            }
        );
        assert_eq!(
            adjusted(10..10, 0..20, [(12..13, 4), (8..12, 1), (2..4, 5)]),
            Selection {
                range: 12..12,
                update_typing: true
            }
        );
        assert_eq!(
            adjusted(10..10, 0..10, [(6..8, 1)]),
            Selection {
                range: 9..9,
                update_typing: true
            }
        );
    }
    #[test]
    fn replacement_order_with_no_matches_and_tied_starts() {
        let mut out = vec![];
        replacement_order(&[], 2..6, &mut out);
        assert_eq!(out, [0usize; 0]);
        replacement_order(&[0..1], 2..6, &mut out);
        assert_eq!(out, [0usize; 0]);
        replacement_order(&[0..1, 3..5, 3..4], 2..6, &mut out);
        assert_eq!(out, [1, 2]);
    }
}
