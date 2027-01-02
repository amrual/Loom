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
    Upper,
    Lower,
    Capitalize,
    ReplaceQuotes,
    ReplaceDashes,
    ReplaceText,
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
        "uppercaseWord:" => Upper,
        "lowercaseWord:" => Lower,
        "capitalizeWord:" => Capitalize,
        "replaceQuotesInSelection:" => ReplaceQuotes,
        "replaceDashesInSelection:" => ReplaceDashes,
        "replaceTextInSelection:" => ReplaceText,
        name if Unit::erased_by(name).is_some() => Erase,
        name if Motion::selector(name).is_some() => Move,
        _ => Host,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Separator,
    Command(&'static str, &'static str),
    Submenu(&'static str, &'static [Item]),
    Share,
    LookUp,
    NoGuesses,
    Guess(usize),
    Ignore,
    Learn,
}

pub const WRITING: &[Item] = {
    use Item::*;
    &[
        Submenu("Spelling and Grammar", &[
            Command("Show Spelling and Grammar", "showGuessPanel:"),
            Command("Check Document Now", "checkSpelling:"),
            Separator,
            Command("Check Spelling While Typing", "toggleContinuousSpellChecking:"),
            Command("Check Grammar With Spelling", "toggleGrammarChecking:"),
            Command("Correct Spelling Automatically", "toggleAutomaticSpellingCorrection:"),
        ]),
        Submenu("Substitutions", &[
            Command("Replace Quotes", "replaceQuotesInSelection:"),
            Command("Replace Dashes", "replaceDashesInSelection:"),
            Command("Replace Text", "replaceTextInSelection:"),
            Separator,
            Command("Show Substitutions", "orderFrontSubstitutionsPanel:"),
            Separator,
            Command("Smart Copy/Paste", "toggleSmartInsertDelete:"),
            Command("Smart Quotes", "toggleAutomaticQuoteSubstitution:"),
            Command("Smart Dashes", "toggleAutomaticDashSubstitution:"),
            Command("Smart Links", "toggleAutomaticLinkDetection:"),
            Command("Data Detectors", "toggleAutomaticDataDetection:"),
            Command("Text Replacement", "toggleAutomaticTextReplacement:"),
        ]),
        Submenu("Transformations", &[
            Command("Make Upper Case", "uppercaseWord:"),
            Command("Make Lower Case", "lowercaseWord:"),
            Command("Capitalize", "capitalizeWord:"),
        ]),
        Submenu("Speech", &[
            Command("Start Speaking", "startSpeaking:"),
            Command("Stop Speaking", "stopSpeaking:"),
        ]),
    ]
};

impl Item {
    pub fn action(&self) -> &'static str {
        match self {
            Self::Command(_, action) => action,
            Self::Submenu(_, items) => items[0].action(),
            Self::LookUp => "lookUpInDictionary:",
            Self::Guess(_) => "applySpellingGuess:",
            Self::Ignore => "ignoreSpelling:",
            Self::Learn => "learnSpelling:",
            _ => "",
        }
    }
}

pub fn menu(guesses: Option<usize>, lookup: bool, share: bool, spelling_only: bool, mut emit: impl FnMut(Item)) {
    use Item::*;
    if let Some(count) = guesses {
        if count == 0 {
            emit(NoGuesses);
        }
        for index in 0..count.min(MAX_GUESSES) {
            emit(Guess(index));
        }
        [Separator, Ignore, Learn, Separator].into_iter().for_each(&mut emit);
    }
    if spelling_only {
        return;
    }
    if lookup {
        emit(LookUp);
        emit(Separator);
    }
    emit(Command("Cut", "cut:"));
    emit(Command("Copy", "copy:"));
    emit(Command("Paste", "paste:"));
    emit(Command("Paste and Match Style", "pasteAsPlainText:"));
    emit(Separator);
    if share {
        emit(Share);
        emit(Separator);
    }
    WRITING.iter().copied().for_each(emit);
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
    fn plain_editing_menu_and_writing_submenus() {
        use Item::*;
        let mut rows = Vec::new();
        menu(None, false, false, false, |item| rows.push(item));
        assert_eq!(&rows[..5], &[
            Command("Cut", "cut:"), Command("Copy", "copy:"), Command("Paste", "paste:"),
            Command("Paste and Match Style", "pasteAsPlainText:"), Separator,
        ]);
        assert_eq!(&rows[5..], WRITING);
        let headings = ["Spelling and Grammar", "Substitutions", "Transformations", "Speech"];
        assert_eq!(WRITING.len(), headings.len());
        for (item, heading) in WRITING.iter().zip(headings) {
            let Submenu(title, items) = item else { panic!() };
            assert_eq!(*title, heading);
            let Command(_, first) = items[0] else { panic!() };
            assert_eq!(item.action(), first);
            assert_ne!(items.last(), Some(&Separator));
        }
    }

    #[test]
    fn lookup_precedes_editing_and_share_precedes_writing() {
        use Item::*;
        let mut rows = Vec::new();
        menu(None, true, true, false, |item| rows.push(item));
        assert_eq!(rows[..2], [LookUp, Separator]);
        assert_eq!(rows[0].action(), "lookUpInDictionary:");
        assert_eq!(rows[2..7], [Command("Cut", "cut:"), Command("Copy", "copy:"), Command("Paste", "paste:"),
            Command("Paste and Match Style", "pasteAsPlainText:"), Separator]);
        assert_eq!(rows[7..9], [Share, Separator]);
        assert_eq!(&rows[9..], WRITING);
    }

    #[test]
    fn guesses_keep_their_order_and_offer_every_checking_action() {
        use Item::*;
        let mut rows = Vec::new();
        menu(Some(2), false, false, false, |item| rows.push(item));
        assert_eq!(rows[..6], [Guess(0), Guess(1), Separator, Ignore, Learn, Separator]);
        assert_eq!(rows[1].action(), "applySpellingGuess:");
        let mut plain = Vec::new();
        menu(None, false, false, false, |item| plain.push(item));
        assert_eq!(rows[6..], plain);
        let mut actions = Vec::new();
        for item in rows.drain(..) {
            if let Submenu(_, items) = item {
                actions.extend(items.iter().map(Item::action));
            } else {
                actions.push(item.action());
            }
        }
        for action in [
            "toggleContinuousSpellChecking:", "toggleGrammarChecking:", "toggleAutomaticSpellingCorrection:",
            "toggleAutomaticQuoteSubstitution:", "toggleAutomaticDashSubstitution:", "toggleAutomaticTextReplacement:",
            "toggleSmartInsertDelete:", "toggleAutomaticLinkDetection:", "toggleAutomaticDataDetection:",
            "checkSpelling:", "showGuessPanel:", "ignoreSpelling:", "learnSpelling:",
        ] {
            assert!(actions.contains(&action), "{action}");
        }
        menu(Some(0), false, false, true, |item| rows.push(item));
        assert_eq!(rows, [NoGuesses, Separator, Ignore, Learn, Separator]);
        rows.clear();
        menu(Some(20), false, false, true, |item| rows.push(item));
        assert_eq!(rows.iter().position(|item| *item == Separator), Some(8));
    }

    #[test]
    fn command_matrix() {
        for (selector, expected) in [
            ("uppercaseWord:", Command::Upper),
            ("lowercaseWord:", Command::Lower),
            ("capitalizeWord:", Command::Capitalize),
            ("cut:", Command::Cut),
            ("replaceQuotesInSelection:", Command::ReplaceQuotes),
            ("replaceDashesInSelection:", Command::ReplaceDashes),
            ("replaceTextInSelection:", Command::ReplaceText),
        ] {
            assert_eq!(command(selector, false, false), expected);
        }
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
        use crate::controls::text_checking::{Span, plan};
        let mut out = [0; 5];
        let rows = [0, 0, 3, 0, 2, 2, 0, 5, 3, 0, 9, 4, 0, 10, 2];
        let count = plan(&rows, 0, 0, Some(Span::new(2, 8)), &mut out);
        assert_eq!(out[..count], [2, 1]);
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
        use crate::controls::text_checking::{Span, plan};
        let mut out = [0; 3];
        let scope = Some(Span::new(2, 4));
        assert_eq!(plan(&[], 0, 0, scope, &mut out), 0);
        assert_eq!(plan(&[0, 0, 1], 0, 0, scope, &mut out), 0);
        let count = plan(&[0, 0, 1, 0, 3, 2, 0, 3, 1], 0, 0, scope, &mut out);
        assert_eq!(out[..count], [1, 2]);
    }
}
