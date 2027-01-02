use std::{cell::OnceCell, collections::BTreeSet};

#[derive(Clone, Debug, Default)]
pub(in crate::codegen) struct Info {
    pub kind: &'static str,
    pub count: usize,
    pub colors: BTreeSet<i64>,
    pub computed_color: bool,
}

const KINDS: &[(&[u8], &str)] = &[
    (b"COLOR_EFFECT", "color"),
    (b"DISTORTION_EFFECT", "distortion"),
    (b"LAYER_EFFECT", "layer"),
    (b"FILL", "fill"),
    (b"INSTANCE", "instance"),
    (b"PLACE", "place"),
    (b"MATERIAL", "material"),
];

fn trim(mut bytes: &[u8]) -> &[u8] {
    while matches!(bytes.first(), Some(9..=13 | 32)) {
        bytes = &bytes[1..];
    }
    bytes
}

fn after<'a>(bytes: &'a [u8], tokens: &[&[u8]]) -> Option<&'a [u8]> {
    let mut tail = bytes;
    for token in tokens {
        tail = trim(tail.strip_prefix(*token)?);
    }
    Some(tail)
}

fn digits(bytes: &[u8]) -> Option<(i64, &[u8])> {
    let count = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if count == 0 {
        return None;
    }
    let value = std::str::from_utf8(&bytes[..count]).ok()?.parse().unwrap_or(0);
    Some((value, trim(&bytes[count..])))
}

fn declaration(bytes: &[u8], name: &str) -> Option<&'static str> {
    let rest = bytes.strip_prefix(b"LOOM_")?;
    let (keyword, kind) = KINDS.iter().find(|(keyword, _)| rest.starts_with(keyword))?;
    let start = after(rest, &[keyword, b"("])?;
    if !matches!(start.first(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_')) {
        return None;
    }
    let len = start.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
    (trim(&start[len..]).starts_with(b")") && &start[..len] == name.as_bytes()).then_some(*kind)
}

fn argument(bytes: &[u8]) -> Option<i64> {
    let index = after(bytes, &[b"loom_arg", b"(", b"u", b","])?;
    match index.first() {
        None | Some(b')' | b',') => None,
        _ => Some(digits(index).map_or(7, |(n, _)| n)),
    }
}

struct Scanner<'a> {
    text: &'a [u8],
    closes: OnceCell<Vec<usize>>,
}

impl Scanner<'_> {
    fn bracket_ends(&self) -> Vec<usize> {
        let mut ends = vec![0; self.text.len()];
        let mut stack = Vec::new();
        for (i, byte) in self.text.iter().enumerate() {
            match byte {
                b'[' => stack.push(i),
                b']' => {
                    if let Some(open) = stack.pop() {
                        ends[open] = i + 1;
                    }
                }
                b';' | b'{' | b'}' => stack.clear(),
                _ => {}
            }
        }
        ends
    }

    fn subscript<'a>(&self, bytes: &'a [u8]) -> Option<(Option<i64>, &'a [u8])> {
        let bracket = after(bytes, &[b"u", b".", b"args"])?;
        let start = after(bracket, &[b"["])?;
        if let Some((n, rest)) = digits(start)
            && let Some(end) = rest.strip_prefix(b"]")
        {
            return Some((Some(n), end));
        }
        if matches!(start.first(), None | Some(b']')) {
            return None;
        }
        let ends = self.closes.get_or_init(|| self.bracket_ends());
        let open = self.text.len() - bracket.len();
        let end = ends[open].checked_sub(open)?;
        (end != 0).then(|| (None, &bracket[end..]))
    }

    fn color(&self, bytes: &[u8]) -> Option<Option<i64>> {
        let start = after(bytes, &[b"loom_color", b"("])?;
        let (n, rest) = self.subscript(start)?;
        trim(rest).starts_with(b")").then_some(n)
    }
}

pub(super) fn analyze(name: &str, source: &str) -> Option<Info> {
    let scanner = Scanner { text: source.as_bytes(), closes: OnceCell::new() };
    let mut info = Info::default();
    let mut bytes = scanner.text;
    let mut prev = 0u8;
    let boundary = |b: u8| !b.is_ascii_alphanumeric() && b != b'_' && b != b'.';
    while let Some(&first) = bytes.first() {
        let index = match first {
            b'/' if bytes.starts_with(b"//") => {
                let Some(next) = bytes.iter().position(|&b| b == b'\n') else { break };
                prev = b'\n';
                bytes = &bytes[next + 1..];
                continue;
            }
            b'/' if bytes.starts_with(b"/*") => {
                let Some(next) = bytes[2..].windows(2).position(|s| s == b"*/") else { break };
                prev = b' ';
                bytes = &bytes[next + 4..];
                continue;
            }
            b'L' if boundary(prev) => {
                if let Some(kind) = declaration(bytes, name) {
                    info.kind = kind;
                }
                None
            }
            b'u' if boundary(prev) => scanner.subscript(bytes).map(|(n, _)| n.unwrap_or(7)),
            b'l' if boundary(prev) => {
                if let Some(color) = scanner.color(bytes) {
                    if let Some(n) = color {
                        info.colors.insert(n);
                    } else {
                        info.computed_color = true;
                    }
                    None
                } else {
                    argument(bytes)
                }
            }
            _ => None,
        };
        if let Some(n) = index {
            info.count = info.count.max(n.min(7) as usize + 1);
        }
        prev = first;
        bytes = &bytes[1..];
    }
    (!info.kind.is_empty()).then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_and_reads() {
        let source =
            "/* LOOM_FILL(x) */ LOOM_PLACE ( x ) // u.args[6]\n loom_color( u . args [ 2 ] ) + loom_arg(u, 4, 0)";
        let info = analyze("x", source).unwrap();
        assert_eq!(info.kind, "place");
        assert_eq!(info.count, 5);
        assert_eq!(info.colors, BTreeSet::from([2]));
        assert!(!info.computed_color);
        assert!(analyze("other", source).is_none());
        assert!(analyze("x", "// LOOM_FILL(x)\n LOOM_INSTANCE(xx) /* LOOM_PLACE(x)").is_none());
    }

    #[test]
    fn computed_and_overflowing_indices() {
        let info = analyze("x", "LOOM_INSTANCE(x) loom_color(u.args[i[j]])").unwrap();
        assert_eq!(info.count, 8);
        assert!(info.computed_color);
        assert_eq!(analyze("x", "LOOM_LAYER_EFFECT(x) u.args[9223372036854775808]").unwrap().count, 1);
        assert_eq!(analyze("x", "LOOM_FILL(x) u.args[i;] u.args[]").unwrap().count, 0);
    }

    #[test]
    fn ignores_matches_inside_longer_identifiers_and_members() {
        let source = "LOOM_FILL(x) float a = menu.args[5]; float b = foo.u.args[4]; float c = my_loom_arg(u, 6, 0); float4 d = my_loom_color(u.args[1]); float4 e = helper.loom_color(u.args[0]); float f = helper_LOOM_PLACE(x); float g = /*c*/u.args[2];";
        let info = analyze("x", source).unwrap();
        assert_eq!(info.kind, "fill");
        assert_eq!(info.count, 3);
        assert!(info.colors.is_empty());
        assert!(!info.computed_color);
        let at_start = analyze("x", "LOOM_COLOR_EFFECT(x) loom_color(u.args[0])").unwrap();
        assert_eq!(at_start.kind, "color");
        assert_eq!(at_start.count, 1);
        assert_eq!(at_start.colors, BTreeSet::from([0]));
        let after_angle = analyze("x", "LOOM_FILL(x) float a = b>u.args[3].x;").unwrap();
        assert_eq!(after_angle.count, 4);
    }
}
