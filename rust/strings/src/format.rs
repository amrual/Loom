const STRING_BYTES: usize = 1 << 20;

pub fn fill(format: &str, values: &[String]) -> Option<String> {
    if format.len() > STRING_BYTES {
        return None;
    }
    let bytes = format.as_bytes();
    let number = |from: usize| -> Option<(usize, usize)> {
        let mut j = from;
        let mut n = 0;
        while j < bytes.len() && j - from < 3 && bytes[j].is_ascii_digit() {
            n = n * 10 + (bytes[j] - b'0') as usize;
            j += 1;
        }
        if j > from { Some((n, j)) } else { None }
    };
    let conversion = |j: usize| -> Option<usize> {
        let mut end = j;
        while end - j < 2 && bytes.get(end) == Some(&b'l') {
            end += 1;
        }
        match bytes.get(end) {
            Some(b'd') => Some(end + 1),
            Some(b'@') if end == j => Some(end + 1),
            _ => None,
        }
    };
    let mut out = String::new();
    let mut next = 0;
    let mut literal_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut replacement: Option<(&str, usize)> = None;
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'%' {
                replacement = Some(("%", i + 2));
            } else if let Some(end) = conversion(i + 1)
                && next < values.len()
            {
                replacement = Some((&values[next], end));
                next += 1;
            } else if let Some((n, end)) = number(i + 1)
                && end < bytes.len()
                && bytes[end] == b'$'
                && let Some(after) = conversion(end + 1)
                && n >= 1
                && n <= values.len()
            {
                replacement = Some((&values[n - 1], after));
            }
        } else if bytes[i] == b'{'
            && let Some((n, end)) = number(i + 1)
            && end < bytes.len()
            && bytes[end] == b'}'
            && n < values.len()
        {
            replacement = Some((&values[n], end + 1));
        }
        let Some((text, end)) = replacement else {
            if i.is_multiple_of(16)
                && (literal_start == 0 || i - literal_start >= 16)
                && let Some(chunk) = bytes[i..].first_chunk::<16>()
                && !chunk.iter().fold(false, |found, &b| found | matches!(b, b'%' | b'{'))
            {
                i += 16;
            } else {
                i += 1;
            }
            continue;
        };
        let literal = &format[literal_start..i];
        let added = literal.len() + text.len();
        if out.len() + added > STRING_BYTES {
            return None;
        }
        if out.capacity() == 0 && added > 0 {
            let remaining = (bytes.len() - end).min(4096);
            out.reserve((added + remaining).min(STRING_BYTES));
        } else {
            out.reserve(added);
        }
        out.push_str(literal);
        out.push_str(text);
        i = end;
        literal_start = i;
    }
    if literal_start == 0 {
        return Some(format.to_string());
    }
    let tail = &format[literal_start..];
    if out.len() + tail.len() > STRING_BYTES {
        return None;
    }
    out.push_str(tail);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_literals_up_to_both_markers_at_block_edges() {
        let args = ["李".to_string(), "42".to_string()];
        for len in 0..=48 {
            let prefix = "x".repeat(len);
            let template = format!("{prefix}%@{prefix}{{1}}🦀%q{prefix}%2$lld%%");
            assert_eq!(fill(&template, &args).unwrap(), format!("{prefix}李{prefix}42🦀%q{prefix}42%"));
        }
    }

    #[test]
    fn numbered_braces_take_their_argument_once_and_other_braces_stay() {
        for (template, args, expected) in [
            ("{0} replied to {1}", ["Ada", "{0}"], "Ada replied to {0}"),
            ("{0}-{1} of %@", ["1", "9"], "1-9 of 1"),
            ("{2} {x} {} {0", ["a", "b"], "{2} {x} {} {0"),
            ("{0} files in {1}", ["3", "Docs"], "3 files in Docs"),
        ] {
            assert_eq!(fill(template, &args.map(String::from)).as_deref(), Some(expected), "{template}");
        }
    }

    #[test]
    fn shrinking_replacements_can_follow_a_full_output() {
        let args = ["x".repeat(STRING_BYTES), String::new()];
        assert_eq!(fill("%@{1}", &args).unwrap().len(), STRING_BYTES);
        assert_eq!(fill("%@{1}!", &args), None);
        assert_eq!(fill(&"x".repeat(STRING_BYTES + 1), &[]), None);
    }
}
