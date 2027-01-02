use loom_runtime::number::parse_double;
use loom_strings::splits_between;

const MAX_LENGTH: usize = 2048;
const TOO_LONG: &str = "Selector too long";
const SIDES: [&str; 4] = ["x", "y", "width", "height"];

#[derive(Clone, Copy, PartialEq)]
pub enum Comparison {
    Unlike,
    AtMost,
    AtLeast,
    Equal,
    Holds,
    Below,
    Above,
}

impl Comparison {
    pub const ALL: [(&str, Self); 7] = [
        ("!=", Self::Unlike),
        ("<=", Self::AtMost),
        (">=", Self::AtLeast),
        ("=", Self::Equal),
        ("~", Self::Holds),
        ("<", Self::Below),
        (">", Self::Above),
    ];
    fn split(text: &str) -> Option<(&str, &'static str, Self, &str)> {
        text.char_indices().find_map(|(at, _)| {
            let (key, rest) = text.split_at(at);
            Self::ALL.iter().find_map(|&(sign, comparison)| {
                let value = rest.strip_prefix(sign)?;
                let next = value.chars().next();
                let whole = next.is_none_or(|next| splits_between('=', next));
                whole.then_some((key, sign, comparison, value))
            })
        })
    }
    pub fn of(self, a: f64, b: f64) -> bool {
        match self {
            Self::Unlike => a != b,
            Self::AtMost => a <= b,
            Self::AtLeast => a >= b,
            Self::Equal | Self::Holds => a == b,
            Self::Below => a < b,
            Self::Above => a > b,
        }
    }
}

pub enum Subject<'a> {
    Flag(&'a str),
    Clipped,
    Truncated,
    Style(&'a str),
    Field(&'a str),
    Component,
    Ancestor,
    Parent,
    Overlaps,
}

impl<'a> Subject<'a> {
    fn read(key: &'a str) -> Option<Self> {
        Some(match key.strip_prefix("state.").unwrap_or(key) {
            name @ ("visible" | "selected" | "focused" | "disabled" | "tappable" | "hoverable"
            | "hovered" | "pressed" | "offscreen" | "secure") => Self::Flag(name),
            "clipped" => Self::Clipped,
            "truncated" => Self::Truncated,
            _ => match key {
                name @ ("id" | "path" | "role" | "text" | "label" | "kind") => Self::Field(name),
                "component" => Self::Component,
                "ancestor" => Self::Ancestor,
                "parent" => Self::Parent,
                "overlaps" => Self::Overlaps,
                "color" => Self::Style("foreground"),
                _ => Self::Style(key.strip_prefix("style.")?),
            },
        })
    }
}

pub enum Filter<'a> {
    Side(usize, Comparison, f64),
    Row(Subject<'a>, Comparison, &'a str),
}

impl<'a> Filter<'a> {
    fn read(clause: &'a str) -> Result<Self, String> {
        let expression = trim(clause);
        let (key, comparison, target) = match Comparison::split(expression) {
            Some((key, sign, comparison, value)) => {
                let value = trim(value);
                if !value.starts_with('"') && value.contains(sign) {
                    return Err(format!("Invalid comparison {clause}"));
                }
                let target = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
                (trim(key), comparison, target)
            }
            None => (expression, Comparison::Equal, "true"),
        };
        if let Some(side) = SIDES.iter().position(|side| *side == key) {
            let number = parse_double(target).filter(|number| number.is_finite());
            return match (comparison, number) {
                (Comparison::Holds, _) | (_, None) => Err(format!("Expected a number after {key}")),
                (_, Some(number)) => Ok(Self::Side(side, comparison, number)),
            };
        }
        match comparison {
            Comparison::Equal | Comparison::Unlike | Comparison::Holds => {
                let subject = Subject::read(key);
                let subject = subject.ok_or_else(|| format!("Unknown selector {clause}"))?;
                Ok(Self::Row(subject, comparison, target))
            }
            _ => Err(format!("Unsupported comparison {clause}")),
        }
    }
}

fn clauses(selector: &str) -> Vec<&str> {
    const AND: &str = " and ";
    let mut found = Vec::<&str>::new();
    let mut start = 0;
    for piece in selector.split(AND) {
        let end = start + piece.len();
        let open = found.last().copied().filter(|last| {
            Comparison::split(last).is_some_and(|(_, _, _, value)| {
                let value = trim(value).strip_prefix('"');
                value.is_some_and(|value| !value.ends_with('"'))
            })
        });
        match (open, found.last_mut()) {
            (Some(open), Some(last)) => *last = &selector[start - AND.len() - open.len()..end],
            _ => found.push(piece),
        }
        start = end + AND.len()
    }
    found
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| {
        matches!(c, '\t' | '\u{200b}')
            || c.is_whitespace() && !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')
    })
}

pub fn parse(selector: &str) -> Result<Vec<Filter<'_>>, String> {
    if selector.len() > MAX_LENGTH {
        return Err(TOO_LONG.into());
    }
    let clauses = clauses(selector);
    if clauses.len() > 16 {
        return Err(TOO_LONG.into());
    }
    clauses.into_iter().map(Filter::read).collect()
}
