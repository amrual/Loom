use std::ops::RangeInclusive;

const HEBREW: RangeInclusive<u16> = 0x5D0..=0x5EA;
const HIGH_EMOJI: RangeInclusive<u16> = 0xD83C..=0xD83E;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Letter,
    Digit,
    Separator,
    Closer,
    Opener,
    Quote,
    Apostrophe,
    Hyphen,
    Dash,
    Symbol,
    Surrogate,
    Blank,
    LineFeed,
    Other,
}

impl Kind {
    fn is_plain(self) -> bool {
        self != Kind::Surrogate && self != Kind::Other
    }
}

#[derive(Clone, Copy)]
enum Joint {
    Joined,
    Open,
    Unknown,
}

struct Text<U> {
    unit: U,
    length: isize,
}

impl<U: FnMut(isize) -> u16> Text<U> {
    fn unit(&mut self, at: isize) -> u16 {
        (self.unit)(at)
    }

    fn kind(&mut self, at: isize) -> Kind {
        use Kind::*;
        match self.unit(at) {
            0x61..=0x7A | 0x41..=0x5A | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x24F => Letter,
            0x386 | 0x388..=0x481 | 0x48A..=0x52F | 0x1E00..=0x1EFF => Letter,
            0x5D0..=0x5EA | 0x620..=0x64A | 0x671..=0x6D3 => Letter,
            0x20 => Blank,
            0x30..=0x39 => Digit,
            0x2C | 0x2E | 0x3A | 0x3B | 0x60C => Separator,
            0x21 | 0x29 | 0x3F | 0x5D | 0x7D | 0xBB | 0x61B | 0x61F | 0x201D => Closer,
            0x28 | 0x5B | 0x7B | 0xA1 | 0xAB | 0xBF | 0x2018 | 0x201A | 0x201C | 0x201E => Opener,
            0x22 | 0x27 => Quote,
            0x2019 => Apostrophe,
            0x2D => Hyphen,
            0x2013 | 0x2014 => Dash,
            0x0A => LineFeed,
            0x23..=0x26 | 0x2A | 0x2B | 0x3C..=0x3E | 0x40 | 0x5C | 0x5E..=0x60 => Symbol,
            0x7C | 0x7E | 0xA2..=0xA9 | 0xAE..=0xBA | 0xD7 | 0xF7 => Symbol,
            0x2022 | 0x2026 | 0x20AC | 0x2116 | 0x2122 => Symbol,
            0xD83C..=0xD83E => Surrogate,
            0xDC00..=0xDFFF if at > 0 && HIGH_EMOJI.contains(&self.unit(at - 1)) => Surrogate,
            _ => Other,
        }
    }

    fn kind_before(&mut self, at: isize) -> Kind {
        if at > 0 { self.kind(at - 1) } else { Kind::Other }
    }

    fn is_prose(&mut self, start: isize) -> bool {
        let last = self.kind(start - 1);
        if !(matches!(last, Kind::Blank | Kind::Hyphen) && self.kind_before(start - 1).is_plain()) {
            return false;
        }
        let first = self.kind(start);
        let second = if start + 1 < self.length { self.kind(start + 1) } else { Kind::Blank };
        use Kind::*;
        matches!(second, Letter | Digit | Blank | Quote | Apostrophe)
            && first.is_plain()
            && first != LineFeed
    }

    fn line_end(&mut self, start: isize, end: isize) -> Option<isize> {
        let mut left = self.kind(end - 1);
        if !left.is_plain() {
            return None;
        }
        if end >= self.length {
            return Some(end);
        }
        let mut right = self.kind(end);
        if left == Kind::LineFeed {
            return self.paragraph_end(end);
        }
        if right == Kind::Blank {
            return if left == Kind::Blank { None } else { self.blanks_end(end) };
        }
        if end + 1 < self.length && !self.kind(end + 1).is_plain() {
            return None;
        }
        let mut place = end;
        while place > start {
            match self.joint(left, right, place) {
                Joint::Joined => (left, right) = (self.kind_before(place - 1), left),
                Joint::Open => return Some(place),
                Joint::Unknown => return None,
            }
            place -= 1;
        }
        None
    }

    fn blanks_end(&mut self, start: isize) -> Option<isize> {
        for place in start + 1..self.length {
            match self.kind(place) {
                Kind::Blank => continue,
                Kind::LineFeed => return self.paragraph_end(place + 1),
                Kind::Surrogate | Kind::Other => return None,
                _ => return Some(place),
            }
        }
        Some(self.length)
    }

    fn paragraph_end(&mut self, end: isize) -> Option<isize> {
        if end >= self.length {
            return Some(end);
        }
        match self.kind(end) {
            Kind::Blank | Kind::LineFeed | Kind::Other => None,
            _ => Some(end),
        }
    }

    fn joint(&mut self, left: Kind, right: Kind, place: isize) -> Joint {
        use Kind::*;
        match (left, right) {
            (Other, _) | (_, Other) | (LineFeed, _) | (_, LineFeed) | (Surrogate, _) => {
                Joint::Unknown
            }
            (Blank, _) => self.joint_after_blanks(right, place),
            (_, Surrogate) => Joint::Unknown,
            (_, Separator | Closer | Quote | Apostrophe | Hyphen)
            | (Opener | Quote, _)
            | (Separator, Letter)
            | (Letter | Digit, Letter | Digit | Opener) => Joint::Joined,
            (Apostrophe, Letter) => {
                if self.kind_before(place - 1) == Letter {
                    Joint::Joined
                } else {
                    Joint::Unknown
                }
            }
            (Hyphen, Letter) => {
                if matches!(self.kind_before(place - 1), Letter | Digit)
                    && !HEBREW.contains(&self.unit(place - 2))
                {
                    Joint::Open
                } else {
                    Joint::Unknown
                }
            }
            _ => Joint::Unknown,
        }
    }

    fn joint_after_blanks(&mut self, right: Kind, place: isize) -> Joint {
        use Kind::*;
        let mut first = place - 1;
        while first > 0 && self.kind(first - 1) == Blank {
            first -= 1;
        }
        let before = if first > 0 { self.kind(first - 1) } else { Letter };
        match (before, right) {
            (Opener | Other, _) | (_, Separator | Closer | Apostrophe) | (Dash, Dash) => {
                Joint::Unknown
            }
            (Closer | Quote | Apostrophe, Opener) => Joint::Unknown,
            _ => Joint::Open,
        }
    }
}

pub fn reads(first: u16) -> bool {
    matches!(first, 0..0x700 | 0x1E00..0x2E80 | 0xD800..0xE000)
}

pub fn length_of_line(
    unit: impl FnMut(isize) -> u16,
    length: isize,
    start: isize,
    width: f64,
    fitting: impl FnOnce() -> isize,
) -> Option<isize> {
    if width.is_nan() || width <= 1. || start <= 0 || start >= length {
        return None;
    }
    let mut text = Text { unit, length };
    if !text.is_prose(start) {
        return None;
    }
    let count = fitting();
    if count <= 0 || count > length - start {
        return None;
    }
    text.line_end(start, start + count).map(|end| end - start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(text: &str, start: isize, fitting: isize) -> Option<isize> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let unit = |at: isize| units[at as usize];
        length_of_line(unit, units.len() as isize, start, 100., || fitting)
    }

    #[test]
    fn a_text_in_a_script_without_word_spaces_is_not_read() {
        let first = |text: &str| reads(text.encode_utf16().next().unwrap());
        for text in ["one two", "\u{5E9}\u{5DC}\u{5D5}\u{5DD}", "Vi\u{1EC7}t", "\u{2014} one", "\u{1F600} one"] {
            assert!(first(text), "{text}");
        }
        for text in ["\u{8FD9}\u{662F}", "\u{E19}\u{E35}\u{E48}", "\u{304B}\u{306A}", "\u{D55C}\u{AD6D}"] {
            assert!(!first(text), "{text}");
        }
    }

    #[test]
    fn a_line_of_prose_ends_at_the_last_place_the_letters_leave_open() {
        assert_eq!(count("one two three four", 4, 7), Some(4));
        assert_eq!(count("one two three four", 4, 3), Some(4));
        assert_eq!(count("one two three four", 4, 9), Some(10));
        assert_eq!(count("one two three four", 4, 14), Some(14));
        assert_eq!(count("one an e-mail done", 4, 6), Some(5));
        assert_eq!(count("one two\nthree four", 4, 4), Some(4));
    }

    #[test]
    fn signs_stay_with_their_words() {
        assert_eq!(count("as he said \u{201C}no\u{201D} to us", 3, 9), Some(8));
        assert_eq!(count("as he said \u{201C}no\u{201D} to us", 3, 12), Some(13));
        assert_eq!(count("it is don\u{2019}t and l\u{2019}avion", 3, 7), Some(3));
        assert_eq!(count("at 12:30, 3.14 or 1,000 more", 3, 11), Some(12));
        assert_eq!(count("see one (two) three", 4, 6), Some(4));
        assert_eq!(count("a one, two three", 2, 4), Some(5));
    }

    #[test]
    fn a_paragraph_ends_only_before_a_letter_or_a_sign() {
        assert_eq!(count("one two\nthree", 4, 4), Some(4));
        assert_eq!(count("one two  \nthree", 4, 3), Some(6));
        assert_eq!(count("one two\n\nthree", 4, 4), None);
        assert_eq!(count("one two\n three", 4, 4), None);
        assert_eq!(count("one two\n", 4, 4), Some(4));
    }

    #[test]
    fn an_unclear_joint_is_left_to_the_system() {
        assert_eq!(count("one an \u{5D0}-mail done", 4, 6), None);
        assert_eq!(count("one two \u{2014} \u{2014} three", 4, 6), None);
        assert_eq!(count("one two ( three", 4, 7), None);
        assert_eq!(count("one 24/7 three", 4, 3), None);
        assert_eq!(count("one two\u{A0}three", 4, 6), None);
        assert_eq!(count("one two \u{1F600} three", 4, 5), None);
    }

    #[test]
    fn anything_else_is_left_to_the_system() {
        assert_eq!(count("one two three", 0, 5), None);
        assert_eq!(count("one two three", 13, 5), None);
        assert_eq!(count("one two three", 5, 5), None);
        assert_eq!(count("one two three", 4, 0), None);
        assert_eq!(count("one two 中文字 x", 4, 6), None);
        let units: Vec<u16> = "one two".encode_utf16().collect();
        let unit = |at: isize| units[at as usize];
        assert_eq!(length_of_line(unit, 7, 4, 1., || 3), None);
        assert_eq!(length_of_line(unit, 7, 4, f64::NAN, || 3), None);
    }

    #[test]
    fn a_count_past_the_end_is_left_to_the_system() {
        assert_eq!(count("one two three", 4, 9), Some(9));
        assert_eq!(count("one two three", 4, 10), None);
        assert_eq!(count("one two three", 4, isize::MAX), None);
        let units: Vec<u16> = "one two three".encode_utf16().collect();
        let unit = |at: isize| units.get(at as usize).copied().unwrap_or(u16::from(b'a'));
        assert_eq!(length_of_line(unit, units.len() as isize, 4, 100., || 10), None);
    }
}
