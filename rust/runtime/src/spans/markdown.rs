use super::rich;
use crate::binary::Constants;
use crate::model::{
    StringId,
    Value::{self, Bool, Null, Record, Spans, String},
};
use crate::span_storage::SpanRun;
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STRING_BYTES, Values};

pub(crate) trait Provider {
    fn parse(
        &mut self,
        c: &Constants<'_>,
        a: &mut Arena,
        inputs: &[Value],
        mode: &str,
        link_weight: &str,
    ) -> Result<Vec<Value>>;
}

struct Native;

impl Provider for Native {
    fn parse(
        &mut self,
        c: &Constants<'_>,
        a: &mut Arena,
        inputs: &[Value],
        mode: &str,
        link_weight: &str,
    ) -> Result<Vec<Value>> {
        inputs
            .iter()
            .map(|value| {
                let String(id) = *value else {
                    return Err(Error::InvalidReference);
                };
                if mode == "rich" {
                    return super::emphasis::parse(c, a, id);
                }
                let source = Values {
                    constants: c,
                    arena: a,
                }
                .string(id)?;
                let parsed = loom_text_tools::parse(source, mode != "links");
                if parsed.text == source && parsed.bold.is_empty() && parsed.links.is_empty() {
                    return a.store_spans(c, id, &[], true);
                }
                if parsed.links.len() > COLLECTION_LIMIT || parsed.bold.len() > COLLECTION_LIMIT {
                    return Err(Error::Limit("markdown marks"));
                }
                let links: Vec<_> = parsed
                    .links
                    .into_iter()
                    .map(|link| (link.range, link.target.into_owned()))
                    .collect();
                let bold = parsed.bold;
                let String(text) = a.string(parsed.text.into_owned())? else {
                    return Err(Error::Limit("markdown text"));
                };
                let links = links
                    .into_iter()
                    .map(|(range, name)| {
                        let String(key) = a.string(name)? else {
                            return Err(Error::InvalidReference);
                        };
                        Ok((range, key))
                    })
                    .collect::<Result<Vec<_>>>()?;
                inline(
                    c,
                    a,
                    Inline {
                        text,
                        bold: &bold,
                        links: &links,
                    },
                    mode,
                    link_weight,
                )
            })
            .collect()
    }
}

pub(crate) fn has_marker(mode: &str, s: &str) -> bool {
    match mode {
        "links" => s.contains('['),
        "rich" => super::emphasis::has_marker(s),
        _ => s.contains('[') || s.contains("**"),
    }
}

pub(crate) fn compose(
    c: &Constants<'_>,
    a: &mut Arena,
    input: Value,
    mode: &str,
    ink: Value,
    link_weight: &str,
) -> Result<Value> {
    compose_with(c, a, input, mode, ink, link_weight, &mut Native)
}

pub fn utf8_run_ranges<'a>(
    source: &'a str,
    runs: &'a [SpanRun],
) -> impl Iterator<Item = Result<Option<(usize, usize)>>> + 'a {
    let mut chars = source.chars();
    let mut unit = 0u32;
    let mut advance = move |target| {
        while unit < target {
            unit += chars.next().ok_or(Error::InvalidReference)?.len_utf16() as u32;
        }
        if unit != target {
            return Err(Error::InvalidReference);
        }
        Ok(source.len() - chars.as_str().len())
    };
    let mut previous = 0;
    runs.iter().map(move |run| {
        if run.location < previous {
            return Ok(None);
        }
        previous = run.location.checked_add(run.length).ok_or(Error::InvalidReference)?;
        Ok(Some((advance(run.location)?, advance(previous)?)))
    })
}

enum RunText {
    Slice(usize, usize),
    Interned(StringId),
}

pub(crate) fn compose_with(
    c: &Constants<'_>,
    a: &mut Arena,
    input: Value,
    mode: &str,
    ink: Value,
    link_weight: &str,
    provider: &mut impl Provider,
) -> Result<Value> {
    let Spans(id) = rich::parse(c, a, input)? else {
        return Err(Error::InvalidReference);
    };
    if mode.is_empty() {
        return Ok(Spans(id));
    }
    let v = Values {
        constants: c,
        arena: a,
    };
    let p = v.spans(id)?;
    let p_text = p.text;
    let source = v.string(p.text)?;
    if !has_marker(mode, source) {
        return Ok(Spans(id));
    }
    let bases = if p.plain {
        vec![SpanRun {
            location: 0,
            length: crate::builtins::text::utf16_count(source) as u32,
            attributes: Null,
            attribute_bytes: 0,
        }]
    } else {
        p.runs.to_vec()
    };
    let mut texts = Vec::with_capacity(bases.len());
    let mut marked = Vec::new();
    let mut positions = Vec::new();
    if bases.len() == 1
        && bases[0].location == 0
        && bases[0].length as usize == crate::builtins::text::utf16_count(source)
    {
        marked.push(String(p.text));
        positions.push(0);
        texts.push(RunText::Interned(p.text));
    } else if let Some(ranges) = utf8_run_ranges(source, &bases).collect::<Result<Option<Vec<_>>>>()? {
        let mut to_intern = Vec::new();
        for (index, &(start, end)) in ranges.iter().enumerate() {
            let slice = &source[start..end];
            if has_marker(mode, slice) {
                to_intern.push((index, start, end));
            }
            texts.push(RunText::Slice(start, end));
        }
        for (index, start, end) in to_intern {
            let slice = Values {
                constants: c,
                arena: a,
            }
            .string(p_text)?[start..end]
                .to_owned();
            let value = a.string(slice)?;
            let String(sid) = value else {
                return Err(Error::InvalidReference);
            };
            texts[index] = RunText::Interned(sid);
            marked.push(value);
            positions.push(index);
        }
    } else {
        let units: Vec<_> = source.encode_utf16().collect();
        for (index, r) in bases.iter().enumerate() {
            let part = units
                .get(r.location as usize..(r.location + r.length) as usize)
                .ok_or(Error::InvalidReference)?;
            let s = std::string::String::from_utf16(part).map_err(|_| Error::InvalidReference)?;
            let has = has_marker(mode, &s);
            let value = a.string(s)?;
            let String(sid) = value else {
                return Err(Error::InvalidReference);
            };
            texts.push(RunText::Interned(sid));
            if has {
                marked.push(value);
                positions.push(index);
            }
        }
    }
    if marked.is_empty() {
        return Ok(Spans(id));
    }
    let decoded = provider.parse(c, a, &marked, mode, link_weight)?;
    if bases.len() == 1
        && bases[0].attributes == Null
        && ink == Null
        && decoded.len() == 1
        && let Spans(inner) = decoded[0]
    {
        let v = Values {
            constants: c,
            arena: a,
        };
        let parsed = v.spans(inner)?;
        if parsed.plain && parsed.text == p_text {
            return Ok(Spans(id));
        }
        return Ok(Spans(inner));
    }
    if decoded.len() != positions.len() {
        return Err(Error::InvalidReference);
    }
    let mut inner = positions.into_iter().zip(decoded).peekable();
    let mut combined = std::string::String::new();
    let mut result = Vec::with_capacity(bases.len() + 4);
    let mut location = 0u32;
    for (i, (base, text)) in bases.iter().zip(texts).enumerate() {
        let (part_slice, runs, units) = if inner.peek().is_some_and(|(index, _)| *index == i) {
            let Some((_, Spans(inner_id))) = inner.next() else {
                return Err(Error::InvalidReference);
            };
            let v = Values {
                constants: c,
                arena: a,
            };
            let unit = v.spans(inner_id)?;
            let part = v.string(unit.text)?;
            let units = crate::builtins::text::utf16_count(part) as u32;
            (RunText::Interned(unit.text), unit.runs.to_vec(), units)
        } else {
            (text, Vec::new(), base.length)
        };
        let v = Values {
            constants: c,
            arena: a,
        };
        let part = match part_slice {
            RunText::Slice(start, end) => &v.string(p_text)?[start..end],
            RunText::Interned(sid) => v.string(sid)?,
        };
        if combined.len() + part.len() > STRING_BYTES {
            return Err(Error::Limit("markdown text"));
        }
        if units == 0 {
            continue;
        }
        combined.push_str(part);
        if runs.is_empty() {
            result.push(SpanRun {
                location,
                length: units,
                ..*base
            });
        } else {
            let mut next = 0;
            for run in runs {
                if run.location != next || run.length == 0 {
                    return Err(Error::InvalidReference);
                }
                next += run.length;
                if result.len() >= COLLECTION_LIMIT {
                    return Err(Error::Limit("markdown runs"));
                }
                let style = overlay(c, a, base.attributes, run.attributes, ink)?;
                let bytes = rich::attribute_bytes(
                    Values {
                        constants: c,
                        arena: a,
                    },
                    style,
                )?;
                result.push(SpanRun {
                    location: location + run.location,
                    length: run.length,
                    attributes: style,
                    attribute_bytes: bytes,
                });
            }
            if next != units {
                return Err(Error::InvalidReference);
            }
        }
        location += units;
    }
    let plain = result.is_empty() || result.len() == 1 && result[0].attributes == Null;
    let String(text) = a.string(combined)? else {
        return Err(Error::InvalidReference);
    };
    a.store_spans(c, text, if plain { &[] } else { &result }, plain)
}

fn overlay(
    c: &Constants<'_>,
    a: &mut Arena,
    base: Value,
    inner: Value,
    ink: Value,
) -> Result<Value> {
    if inner == Null {
        return Ok(base);
    }
    let mut weight = None;
    let mut link = None;
    let mut italic = None;
    let mut strike = None;
    let mut spoiler = None;
    let mut code = None;
    let mut background = None;
    let mut mono_key = None;
    let mut mono_is_true = false;
    if let Record(inner_id) = inner {
        let v = Values {
            constants: c,
            arena: a,
        };
        let (keys, values) = v.record(inner_id)?;
        let mut all_kept = !keys.is_empty();
        for (&key, &val) in keys.iter().zip(values) {
            match v.string(key)? {
                "weight" if val != Null => weight = Some((key, val)),
                "link" if val != Null => link = Some((key, val)),
                "italic" if val == Bool(true) => italic = Some(key),
                "strike" if val == Bool(true) => strike = Some(key),
                "spoiler" if val == Bool(true) => spoiler = Some(key),
                "code" if val == Bool(true) => code = Some(key),
                "mono" => {
                    mono_key = Some(key);
                    mono_is_true = val == Bool(true);
                    if !mono_is_true {
                        all_kept = false;
                    }
                }
                "background" if val != Null => background = Some((key, val)),
                _ => all_kept = false,
            }
        }
        if code.is_none() && (mono_key.is_some() || background.is_some()) {
            all_kept = false;
        }
        if base == Null
            && all_kept
            && (code.is_none() || mono_is_true)
            && !(weight.is_some() && ink != Null && link.is_none())
        {
            return Ok(inner);
        }
    }
    let mono_id = if code.is_some() {
        Some(match mono_key {
            Some(key) => key,
            None => {
                let String(key) = a.push_text("mono")? else {
                    return Err(Error::InvalidReference);
                };
                key
            }
        })
    } else {
        None
    };
    let mut has_base_link = false;
    let mut has_base_bg = false;
    let mut entries: Vec<(StringId, Value)> = Vec::with_capacity(12);
    {
        let v = Values {
            constants: c,
            arena: a,
        };
        if let Record(base_id) = base {
            let (keys, values) = v.record(base_id)?;
            for (&key, &val) in keys.iter().zip(values) {
                match v.string(key)? {
                    "link" => has_base_link = true,
                    "background" => has_base_bg = true,
                    _ => {}
                }
                entries.push((key, val));
            }
        }
    }
    let needs_color = weight.is_some() && ink != Null && link.is_none() && !has_base_link;
    let color_id = if needs_color {
        let String(key) = a.push_text("color")? else {
            return Err(Error::InvalidReference);
        };
        Some(key)
    } else {
        None
    };
    let v = Values {
        constants: c,
        arena: a,
    };
    let mut set = |name: &str, key: StringId, val: Value| -> Result<()> {
        for (existing_key, existing_val) in &mut entries {
            if v.string(*existing_key)? == name {
                *existing_val = val;
                return Ok(());
            }
        }
        entries.push((key, val));
        Ok(())
    };
    if let Some((key, val)) = weight {
        set("weight", key, val)?;
    }
    if let Some((key, val)) = link {
        set("link", key, val)?;
    }
    if let Some(key) = italic {
        set("italic", key, Bool(true))?;
    }
    if let Some(key) = strike {
        set("strike", key, Bool(true))?;
    }
    if let Some(key) = spoiler {
        set("spoiler", key, Bool(true))?;
    }
    if let Some(key) = code {
        set("code", key, Bool(true))?;
        if let Some(mono) = mono_id {
            set("mono", mono, Bool(true))?;
        }
        if !has_base_bg
            && let Some((bg_key, bg_val)) = background
        {
            set("background", bg_key, bg_val)?;
        }
    }
    if let Some(key) = color_id {
        set("color", key, ink)?;
    }
    if entries.is_empty() {
        return Ok(Null);
    }
    entries.sort_by(|(ka, _), (kb, _)| {
        v.string(*ka)
            .unwrap_or("")
            .cmp(v.string(*kb).unwrap_or(""))
    });
    if entries.len() <= 16 {
        let mut keys = [StringId(0); 16];
        let mut values = [Null; 16];
        for (i, &(k, val)) in entries.iter().enumerate() {
            keys[i] = k;
            values[i] = val;
        }
        return a.record_ordered(c, &keys[..entries.len()], &values[..entries.len()]);
    }
    let keys: Vec<StringId> = entries.iter().map(|&(k, _)| k).collect();
    let values: Vec<Value> = entries.iter().map(|&(_, val)| val).collect();
    a.record_ordered(c, &keys, &values)
}

pub(crate) struct Inline<'a> {
    pub text: crate::model::StringId,
    pub bold: &'a [std::ops::Range<usize>],
    pub links: &'a [(std::ops::Range<usize>, crate::model::StringId)],
}

pub(crate) fn inline(
    c: &Constants<'_>,
    a: &mut Arena,
    input: Inline<'_>,
    mode: &str,
    link_weight: &str,
) -> Result<Value> {
    if input.bold.is_empty() && input.links.is_empty() {
        return a.store_spans(c, input.text, &[], true);
    }
    let v = Values {
        constants: c,
        arena: a,
    };
    let count = v.string(input.text)?.encode_utf16().count();
    if input.bold.len() > COLLECTION_LIMIT || input.links.len() > COLLECTION_LIMIT {
        return Err(Error::Limit("markdown marks"));
    }
    let mut marks = vec![0u32; count];
    let mut previous = 0;
    for range in input.bold {
        if range.start < previous {
            return Err(Error::InvalidReference);
        }
        marks
            .get_mut(range.clone())
            .ok_or(Error::InvalidReference)?
            .fill(1);
        previous = range.end;
    }
    previous = 0;
    for (i, (range, target)) in input.links.iter().enumerate() {
        v.string(*target)?;
        if range.start < previous {
            return Err(Error::InvalidReference);
        }
        let link = (i as u32 + 1) << 1;
        let values = marks
            .get_mut(range.clone())
            .ok_or(Error::InvalidReference)?;
        if link_weight.is_empty() {
            for mark in values {
                *mark |= link;
            }
        } else {
            values.fill(link);
        }
        previous = range.end;
    }
    let weight = if !input.bold.is_empty() {
        a.push_text(mode)?
    } else {
        Null
    };
    let link_weight = if !link_weight.is_empty() && !input.links.is_empty() {
        a.push_text(link_weight)?
    } else {
        Null
    };
    let mut runs = Vec::new();
    let mut start = 0;
    while start < count {
        let mark = marks[start];
        let mut end = start + 1;
        while end < count && marks[end] == mark {
            end += 1;
        }
        if runs.len() >= COLLECTION_LIMIT {
            return Err(Error::Limit("markdown runs"));
        }
        let link = mark >> 1;
        let attributes = if link != 0 {
            let target = String(input.links[link as usize - 1].1);
            let chosen = if mark & 1 == 1 { weight } else { link_weight };
            let fields = [("link", target), ("weight", chosen)];
            crate::builtins::locale::record(c, a, &fields[..if chosen == Null { 1 } else { 2 }])?
        } else if mark == 1 {
            crate::builtins::locale::record(c, a, &[("weight", weight)])?
        } else {
            Null
        };
        runs.push(SpanRun {
            location: start as u32,
            length: (end - start) as u32,
            attributes,
            attribute_bytes: rich::attribute_bytes(
                Values {
                    constants: c,
                    arena: a,
                },
                attributes,
            )?,
        });
        start = end;
    }
    let plain = runs.is_empty() || runs.len() == 1 && runs[0].attributes == Null;
    a.store_spans(c, input.text, if plain { &[] } else { &runs }, plain)
}
