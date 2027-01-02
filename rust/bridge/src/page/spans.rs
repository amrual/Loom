use super::frame::Writer;
use crate::{LoomBridgeAnswer, bytes};
use loom_runtime::{
    model::Value,
    session::{Input, packet},
    span_storage::{Spans, composed},
    values::Values,
};

pub(crate) fn parse(kind: u64, data: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        packet::page(data, |input| {
            if kind == 1 {
                return loom_runtime::span_storage::normalized_quote(input, |values, quote| {
                    let mut w = Writer(Vec::new());
                    w.value(values, quote, 0)?;
                    Some(w.0)
                });
            }
            let Input::List([spans, Input::Text(mode), ink, Input::Text(weight)]) = input else {
                return None;
            };
            if (mode.is_empty() || *mode == "rich")
                && matches!(ink, Input::Null)
                && let Input::List(items) = spans
                && let Some(output) = simple(items, mode)
            {
                return Some(output);
            }
            composed(*spans, mode, *ink, weight, encode)
        })?
    })
}

fn encode(values: Values<'_>, spans: Spans<'_>) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    let string = values.string(spans.text).ok()?;
    w.string(string)?;
    w.count(spans.runs.len())?;
    for run in spans.runs {
        w.u32(run.location)?;
        w.u32(run.length)?;
        let mut bits = 0u32;
        let mut slots = [Value::Null; 12];
        if let Value::Record(id) = run.attributes {
            let (keys, items) = values.record(id).ok()?;
            for (&key, &value) in keys.iter().zip(items) {
                let Some(i) = slot(values.string(key).ok()?) else {
                    continue;
                };
                if i >= 12 {
                    slots[i - 12] = value;
                }
                bits |= 1 << i;
            }
        }
        w.u32(bits)?;
        for (index, value) in slots.into_iter().enumerate() {
            if bits & (1 << (index + 12)) == 0 {
                continue;
            }
            match value {
                Value::String(id) => w.string(values.string(id).ok()?)?,
                Value::Double(n) => w.floats(&[n])?,
                Value::Record(_) if index == 11 => w.value(values, value, 0)?,
                _ => return None,
            }
        }
    }
    Some(w.0)
}

fn slot(name: &str) -> Option<usize> {
    Some(match name {
        "italic" => 0,
        "mono" => 1,
        "rounded" => 2,
        "badge" => 3,
        "block" => 4,
        "strike" => 5,
        "underline" => 6,
        "code" => 7,
        "spoiler" => 8,
        "pill" => 11,
        "weight" => 12,
        "link" => 13,
        "name" => 14,
        "emoji" => 15,
        "image" => 16,
        "style" => 17,
        "color" => 18,
        "background" => 19,
        "size" => 20,
        "kern" => 21,
        "backgroundPadding" => 22,
        "quote" => 23,
        _ => return None,
    })
}

fn simple(items: &[Input<'_>], mode: &str) -> Option<Vec<u8>> {
    use loom_runtime::span_storage::{
        inline_color, inline_marked, rich_markdown, span_limits,
    };
    let (max_runs, max_bytes) = span_limits();
    if items.len() > max_runs {
        return None;
    }
    let mut text = String::new();
    let mut body = Writer(Vec::with_capacity(128));
    let mut count = 0usize;
    let mut at = 0u32;
    for &item in items.iter().take(max_runs) {
        let mut bits = 0u32;
        let mut color = None;
        let source = match item {
            Input::Text(s) => s,
            Input::Record(fields) => {
                let mut text = None;
                for &(key, value) in fields {
                    match (key, value) {
                        ("text", Input::Text(s)) => text = Some(s),
                        ("color", Input::Text(s)) => color = Some(inline_color(s)?),
                        (_, Input::Bool(flag)) => {
                            let i = slot(key)?;
                            if i >= 12 {
                                return None;
                            }
                            bits |= u32::from(flag) << i;
                        }
                        _ => return None,
                    }
                }
                text?
            }
            _ => return None,
        };
        if source.is_empty() || source.len() > max_bytes {
            return None;
        }
        let mut emit = |length: u32, style: u8, link: Option<&str>| -> Option<()> {
            if length == 0 {
                return Some(());
            }
            let inline = u32::from(crate::markdown::run_flags(style));
            let code = inline & (1 << 7) != 0;
            let bold = inline & (1 << 14) != 0;
            let flags = bits
                | (inline & 0xfff)
                | u32::from(code) << 19
                | u32::from(bold) << 12
                | u32::from(link.is_some()) << 13
                | u32::from(color.is_some()) << 18;
            body.u32(at)?;
            body.u32(length)?;
            body.u32(flags)?;
            if bold {
                body.string("bold")?;
            }
            if let Some(link) = link {
                body.string(link)?;
            }
            if let Some(color) = color {
                body.string(color)?;
            }
            if code {
                body.string("secondary@0.12")?;
            }
            count += 1;
            at = at.checked_add(length)?;
            Some(())
        };
        if mode == "rich" && inline_marked(source) {
            let parsed = rich_markdown(source).ok()?;
            for (range, style, link) in parsed.runs() {
                emit(
                    range.end - range.start,
                    style,
                    link.map(|i| parsed.links[i as usize].as_str()),
                )?;
            }
            text.push_str(&parsed.text);
        } else {
            emit(source.encode_utf16().count() as u32, 0, None)?;
            text.push_str(source);
        }
        if text.len() > max_bytes {
            return None;
        }
    }
    let mut out = Writer(Vec::with_capacity(text.len() + body.0.len() + 8));
    out.string(&text)?;
    out.count(count)?;
    out.0.extend_from_slice(&body.0);
    Some(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::{Bool, List, Null, Record, Text};

    #[test]
    fn escaped_and_unpaired_delimiters_leave_only_the_code_concealed() {
        let parsed = loom_runtime::span_storage::rich_markdown(r"code ||1234|| and \|| a || lone").unwrap();
        assert_eq!(parsed.text, "code 1234 and || a || lone");
        let hidden = parsed.runs().filter_map(|(range, style, _)| {
            loom_runtime::span_storage::inline_style(style).3.then_some(range)
        }).collect::<Vec<_>>();
        assert_eq!(hidden, [5..9]);
        let pieces = [
            Record(&[("text", Text("a "))]),
            Record(&[("text", Text("b")), ("spoiler", Bool(true))]),
            Record(&[("text", Text("c")), ("spoiler", Bool(true)), ("weight", Text("bold"))]),
        ];
        composed(List(&pieces), "", Null, "", |values, spans| {
            let concealed = spans.runs.iter().filter(|run| {
                values.lookup(run.attributes, "spoiler").unwrap() == Value::Bool(true)
            }).flat_map(|run| run.location..run.location + run.length);
            assert!(concealed.eq(2..4));
            Some(())
        }).unwrap();
    }

    #[test]
    fn bold_and_link_runs_are_maximal_and_cover_each_utf16_unit() {
        let pieces = [
            "a", "é", "👍", " ", "**", "**", "**", "*", "[", "](", ")", "[b](u)", "[b](u)",
            "[c **d** e](v)", "[**](w)", "\\", "text",
        ];
        let mut seed = 7u64;
        let mut marked = 0;
        for _ in 0..3_000 {
            let mut source = String::new();
            for _ in 0..9 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                source.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            for mode in ["medium", "links"] {
                let parsed = loom_text_tools::parse(&source, mode != "links");
                for weight in ["", "medium", "bold"] {
                    composed(List(&[Text(&source)]), mode, Null, weight, |values, spans| {
                        assert_eq!(values.string(spans.text).unwrap(), parsed.text, "{source}");
                        let mut end = 0;
                        let mut previous = None;
                        for run in spans.runs {
                            let attribute = |name| match values.lookup(run.attributes, name).unwrap() {
                                Value::Null => None,
                                Value::String(id) => Some(values.string(id).unwrap()),
                                _ => panic!("invalid {name}"),
                            };
                            let mark = (attribute("weight"), attribute("link"));
                            assert_eq!(run.location, end, "{source}");
                            assert_ne!(previous, Some(mark), "{source}");
                            previous = Some(mark);
                            end += run.length;
                            for unit in run.location..end {
                                let unit = unit as usize;
                                let link = parsed.links.iter().find(|l| l.range.contains(&unit)).map(|l| l.target.as_ref());
                                let expected = if link.is_some() && !weight.is_empty() {
                                    Some(weight)
                                } else {
                                    parsed.bold.iter().any(|range| range.contains(&unit)).then_some(mode)
                                };
                                assert_eq!(mark, (expected, link), "{source}");
                            }
                        }
                        if spans.runs.is_empty() {
                            assert!(parsed.links.is_empty() && parsed.bold.is_empty(), "{source}");
                        } else {
                            assert_eq!(end as usize, parsed.text.encode_utf16().count(), "{source}");
                        }
                        marked += usize::from(spans.runs.len() > 1);
                        Some(())
                    }).unwrap();
                }
            }
        }
        assert!(marked > 5_000);
    }

    #[test]
    fn marked_spans_keep_unmarked_runs_and_obey_links_only() {
        let span = |text| [("text", Text(text)), ("weight", Text("medium"))];
        let plain = [Record(&span("One ~ two | three ")), Record(&span("привет ⭐ e\u{301}"))];
        let original = composed(List(&plain), "", Null, "", encode).unwrap();
        assert_eq!(composed(List(&plain), "rich", Null, "", encode).unwrap(), original);
        let marked = [Record(&span("Plain ")), Record(&span("a **bold** word")), Record(&span(" and `code`"))];
        composed(List(&marked), "rich", Null, "", |values, spans| {
            assert_eq!(values.string(spans.text).unwrap(), "Plain a bold word and code");
            assert!(spans.runs.iter().any(|run| values.lookup(run.attributes, "code").unwrap() == Value::Bool(true)));
            Some(())
        }).unwrap();
        let links = [Record(&span("a **b** ")), Record(&span("[c](d)"))];
        composed(List(&links), "links", Null, "", |values, spans| {
            assert_eq!(values.string(spans.text).unwrap(), "a **b** c");
            Some(())
        }).unwrap();
    }

    #[test]
    fn direct_and_stored_styles_agree_on_inline_attributes() {
        for source in [
            "🙂**a**",
            "Hello **world** and [a link](https://example.org) ",
            "Some `code`",
            "||hidden||",
            "~~text~~",
        ] {
            let first = [
                ("text", Text(source)),
                ("color", Text("text")),
                ("italic", Bool(true)),
            ];
            let second = [("text", Text("more ~~here~~")), ("underline", Bool(true))];
            let spans = [Record(&first), Record(&second)];
            for mode in ["", "rich"] {
                let full = composed(List(&spans), mode, Null, "", encode).unwrap();
                let direct = simple(&spans, mode).unwrap();
                assert_eq!(direct, full, "{source:?} in {mode:?}");
            }
        }
    }

    #[test]
    fn styled_markdown_keeps_utf16_ranges_and_attributes_inside_their_limits() {
        type Attribute<'a> = Box<dyn Fn(&mut Writer) -> Option<()> + 'a>;
        fn string(text: &str) -> Attribute<'_> {
            Box::new(move |w| w.string(text))
        }
        fn number(value: f64) -> Attribute<'static> {
            Box::new(move |w| w.floats(&[value]))
        }
        let expected = |text: &str, runs: Vec<(u32, u32, u32, Vec<Attribute<'_>>)>| {
            let mut w = Writer(Vec::new());
            w.string(text).unwrap();
            w.count(runs.len()).unwrap();
            for (location, length, bits, attributes) in runs {
                for number in [location, length, bits] {
                    w.u32(number).unwrap();
                }
                for attribute in attributes {
                    attribute(&mut w).unwrap();
                }
            }
            w.0
        };
        let first = [
            ("text", Text("🙂**a**")),
            ("color", Text("text")),
            ("italic", Bool(true)),
        ];
        let second = [("text", Text("[b](target)")), ("strike", Bool(true))];
        let spans = [Record(&first), Record(&second)];
        let runs = vec![
            (0, 2, 1 | 1 << 18, vec![string("text")]),
            (
                2,
                1,
                1 | 1 << 12 | 1 << 18,
                vec![string("bold"), string("text")],
            ),
            (3, 1, 1 << 5 | 1 << 13, vec![string("target")]),
        ];
        let expected_text = expected("🙂ab", runs);
        assert_eq!(
            composed(List(&spans), "rich", Null, "", encode),
            Some(expected_text.clone())
        );
        assert_eq!(simple(&spans, "rich"), Some(expected_text));

        let styled = [
            ("text", Text("abc")),
            ("size", Input::Int(300)),
            ("kern", Input::Int(-200)),
            ("backgroundPadding", Input::Int(24)),
            ("name", Text("Fixture")),
            ("style", Text("title")),
        ];
        let runs = vec![(
            0,
            3,
            1 << 14 | 1 << 17 | 1 << 20 | 1 << 21 | 1 << 22,
            vec![
                string("Fixture"),
                string("title"),
                number(200.),
                number(-100.),
                number(16.),
            ],
        )];
        let found = composed(List(&[Record(&styled)]), "", Null, "", encode);
        assert_eq!(found, Some(expected("abc", runs)));

        let title = [("text", Text("Title\n")), ("size", Input::Int(18))];
        let body = [("text", Text("a **b** [c](u) d")), ("size", Input::Int(13))];
        let spans = [Record(&title), Record(&body)];
        let size = 1 << 20;
        let runs = vec![
            (0, 6, size, vec![number(18.)]),
            (6, 2, size, vec![number(13.)]),
            (8, 1, size | 1 << 12, vec![string("medium"), number(13.)]),
            (9, 1, size, vec![number(13.)]),
            (10, 1, size | 1 << 13, vec![string("u"), number(13.)]),
            (11, 2, size, vec![number(13.)]),
        ];
        assert_eq!(composed(List(&spans), "medium", Null, "", encode), Some(expected("Title\na b c d", runs)));

        let plain = [Record(&[("text", Text("a **b**"))])];
        assert_eq!(simple(&plain, ""), Some(expected("a **b**", vec![(0, 7, 0, vec![])])));
        let links = [Record(&[("text", Text("t***@g.com [x](y)"))])];
        let runs = vec![(0, 11, 0, vec![]), (11, 1, 1 << 13, vec![string("y")])];
        assert_eq!(composed(List(&links), "links", Null, "", encode), Some(expected("t***@g.com x", runs)));

        let rich = [Record(&[("text", Text("a `b` ~~c~~")), ("color", Text("red"))])];
        let color = 1 << 18;
        let runs = vec![
            (0, 2, color, vec![string("red")]),
            (2, 1, color | 1 << 1 | 1 << 7 | 1 << 19, vec![string("red"), string("secondary@0.12")]),
            (3, 1, color, vec![string("red")]),
            (4, 1, color | 1 << 5, vec![string("red")]),
        ];
        assert_eq!(simple(&rich, "rich"), Some(expected("a b c", runs)));

        let background = ("background", Text("#00000020"));
        let topic = [("text", Text("Topic\n")), background, ("block", Bool(true))];
        let message = [("text", Text("Bob: hi")), background];
        let runs = vec![
            (0, 6, 1 << 19 | 1 << 4, vec![string("#00000020")]),
            (6, 7, 1 << 19, vec![string("#00000020")]),
        ];
        let found = composed(List(&[Record(&topic), Record(&message)]), "", Null, "", encode);
        assert_eq!(found, Some(expected("Topic\nBob: hi", runs)));
    }

    #[test]
    fn direct_styles_refuse_more_than_the_run_limit_instead_of_truncating() {
        let fields = [("text", Text("x"))];
        let (max_runs, _) = loom_runtime::span_storage::span_limits();
        let items: Vec<_> = (0..=max_runs).map(|_| Record(&fields)).collect();
        assert!(simple(&items, "").is_none());
    }

    #[test]
    fn direct_and_inline_quotes_normalize_the_same_header_icon_and_space() {
        let title = "a👨‍👦".repeat(140);
        let fields = [
            ("id", Text("x")), ("space", Input::Int(81)), ("icon", Text("")),
            ("header", Text(&title)), ("link", Text("copy:0")), ("collapsible", Bool(true)),
        ];
        let check = |values: Values<'_>, quote| {
            let header = values.lookup(quote, "header").unwrap();
            assert_eq!(values.text(header).unwrap(), "a👨‍👦".repeat(128));
            assert_eq!(values.lookup(quote, "space").unwrap(), Value::Double(40.));
            assert_eq!(values.lookup(quote, "icon").unwrap(), Value::Null);
            let mut writer = Writer(Vec::new());
            writer.value(values, quote, 0)?;
            Some(writer.0)
        };
        let direct = loom_runtime::span_storage::normalized_quote(Record(&fields), check).unwrap();
        let span = [("text", Text("x")), ("quote", Record(&fields))];
        let inline = composed(List(&[Record(&span)]), "", Null, "", |values, spans| {
            check(values, values.lookup(spans.runs[0].attributes, "quote").unwrap())
        }).unwrap();
        assert_eq!(direct, inline);
    }
}
