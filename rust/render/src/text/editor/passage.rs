use super::{
    shaping::{HOST, letters, readings},
    source::{Attachment, Style, Text},
};
use crate::text::{
    line_fit::{Reading, Shaped, index_at, line_range, prepare, resolve_tabs_from, splits},
    line_geometry::{Laid, Placed, lay},
    stack::clip,
};
use loom_text_tools::composed_sequence;
use std::{borrow::Cow, ops::Range, sync::Arc};

pub(super) struct Shown {
    pub glyphs: Vec<Placed>,
    pub kept: usize,
    pub laid: Laid,
    clusters: Vec<Shaped>,
    levels: Vec<isize>,
    rtl: bool,
}

impl Shown {
    pub fn ink(&self) -> f64 {
        self.laid.width - self.laid.trailing
    }

    fn new(
        clusters: Cow<'_, [Shaped]>,
        mut levels: Vec<isize>,
        rtl: bool,
        tabs: Option<f64>,
    ) -> Option<Self> {
        let mut clusters = clusters.into_owned();
        if let Some(from) = tabs {
            resolve_tabs_from(&mut clusters, rtl, from);
        }
        let mut glyphs = vec![Placed::default(); clusters.len()];
        let laid = lay(&clusters, rtl, &mut levels, &mut [], &mut glyphs)?;
        if !laid.ordered {
            levels.clear();
        }
        Some(Self {
            glyphs,
            kept: laid.kept as usize,
            laid,
            clusters,
            levels,
            rtl,
        })
    }

    fn cut(self, width: f64, mark: &Self) -> Self {
        if !(self.ink() > width) {
            return self;
        }
        let clip = clip(
            &self.clusters,
            &self.levels,
            width - mark.laid.width,
            0,
            self.rtl,
        );
        let token = mark.clusters.iter().map(|cluster| Shaped {
            token: 1,
            style: -1,
            ..*cluster
        });
        let count = token.len();
        let clusters: Vec<_> = self.clusters[..clip.head]
            .iter()
            .copied()
            .chain(token)
            .chain(self.clusters[clip.tail..].iter().copied())
            .collect();
        let levels = if self.levels.is_empty() {
            Vec::new()
        } else {
            let mut levels = Vec::with_capacity(clip.head + count + (self.levels.len() - clip.tail));
            levels.extend_from_slice(&self.levels[..clip.head]);
            levels.extend(std::iter::repeat_n(clip.level, count));
            levels.extend_from_slice(&self.levels[clip.tail..]);
            levels
        };
        Self::new(Cow::Owned(clusters), levels, self.rtl, None).unwrap_or(self)
    }
}

pub(super) struct Passage {
    units: Vec<u16>,
    pub offset: usize,
    runs: Vec<(usize, Arc<Style>)>,
    clusters: Vec<Shaped>,
    readings: Vec<Reading>,
    tabs: bool,
    label: bool,
    pub items: Vec<(usize, Attachment)>,
}

impl Passage {
    pub fn new(text: &Text, range: Range<usize>, opens: bool, rtl: bool) -> Self {
        let context = if opens || range.is_empty() {
            None
        } else {
            Some(if rtl { 0x5d0 } else { 0x61 })
        };
        let offset = usize::from(context.is_some());
        let mut passage = Self {
            units: context
                .into_iter()
                .chain(text.units()[range.clone()].iter().copied())
                .collect(),
            offset,
            runs: Vec::new(),
            clusters: Vec::new(),
            readings: Vec::new(),
            tabs: false,
            label: text.label,
            items: Vec::new(),
        };
        for (part, style) in text.runs(range.clone()) {
            if offset > 0 && passage.runs.is_empty() {
                passage.runs.push((offset, Arc::new(style.letters())));
            }
            if let Some(item) = style.attachment {
                passage.items.extend(
                    (part.start - range.start..part.end - range.start).map(|unit| (unit, item)),
                );
            }
            passage
                .runs
                .push((part.end - range.start + offset, style.clone()));
        }
        let string = String::from_utf16_lossy(&passage.units);
        passage.clusters = passage.shape(0..passage.units.len(), Some(&string));
        let (breaks, parts) = match HOST.get() {
            Some(host) => (Some((host.breaks)(&string)), (host.readings)(&string)),
            None => (None, readings(&string)),
        };
        passage.readings = parts;
        passage.tabs = prepare(&mut passage.clusters, &passage.units, breaks.as_deref()).unwrap_or(false);
        passage
    }

    pub fn unit(&self, at: usize) -> u16 {
        self.units[at + self.offset]
    }

    pub fn ink_end(&self, visible: &Range<usize>) -> usize {
        visible.start + ink_end(&self.units[visible.start + self.offset..visible.end + self.offset])
    }

    pub fn style(&self, index: isize) -> Option<&Arc<Style>> {
        let run = if self.label && index == -1 {
            self.runs.last()
        } else {
            self.runs.get(usize::try_from(index).ok()?)
        };
        run.map(|run| &run.1)
    }

    fn shape(&self, range: Range<usize>, whole: Option<&str>) -> Vec<Shaped> {
        let start_of = |run: usize| run.checked_sub(1).map_or(0, |before| self.runs[before].0);
        let mut clusters = Vec::with_capacity(range.len());
        let mut push = |place: Range<usize>, advance: f64, color: bool, style: usize| {
            let units = &self.units[place.clone()];
            clusters.push(Shaped {
                location: place.start as isize,
                length: place.len() as isize,
                style: style as isize,
                advance,
                whitespace: units
                    .iter()
                    .all(|&unit| char::from_u32(unit.into()).is_some_and(char::is_whitespace))
                    .into(),
                tab: (units == [9]).into(),
                color: color.into(),
                ..Shaped::default()
            });
        };
        let mut first = self.runs.partition_point(|run| run.0 <= range.start);
        while first < self.runs.len() && start_of(first) < range.end {
            let style = &self.runs[first].1;
            let start = range.start.max(start_of(first));
            if let Some(item) = style.attachment {
                let width = if self.label {
                    item.width
                } else {
                    item.width.floor()
                };
                push(
                    start..range.end.min(self.runs[first].0),
                    width,
                    false,
                    first,
                );
                first += 1;
                continue;
            }
            let mut last = first;
            while last + 1 < self.runs.len()
                && self.runs[last].0 < range.end
                && self.runs[last + 1].1.shapes_like(style)
            {
                last += 1;
            }
            let part = start..range.end.min(self.runs[last].0);
            let text: Cow<'_, str> = match whole {
                Some(text) if part == range => Cow::Borrowed(text),
                _ => Cow::Owned(String::from_utf16_lossy(&self.units[part.clone()])),
            };
            for letter in letters(&text, &style.font, style.kern) {
                let place = part.start + letter.start..part.start + letter.start + letter.length;
                if place.is_empty() || place.end > part.end {
                    continue;
                }
                while first < last && self.runs[first].0 <= place.start {
                    first += 1;
                }
                let advance = if self.units[place.start] == 9 {
                    0.
                } else {
                    letter.advance
                };
                push(place, advance, letter.color, first);
            }
            first = last + 1;
        }
        for after in 1..clusters.len() {
            let (one, other) = (
                self.style(clusters[after - 1].style),
                self.style(clusters[after].style),
            );
            clusters[after - 1].joins = one
                .zip(other)
                .is_some_and(|(one, other)| one.shapes_like(other))
                .into();
        }
        clusters
    }

    fn part(&self, start: usize, count: usize, from: f64) -> Option<Shown> {
        let end = self.units.len().min(start + count);
        let (first, last) = (
            index_at(&self.clusters, start as isize),
            index_at(&self.clusters, end as isize),
        );
        let clusters = if splits(&self.clusters, first) || splits(&self.clusters, last) {
            Cow::Owned(self.shape(start..end, None))
        } else {
            Cow::Borrowed(&self.clusters[first..last.max(first)])
        };
        let mut levels = Vec::new();
        if !self.readings.is_empty() {
            levels.resize(clusters.len(), 0);
            if !Reading::levels(&self.readings, &clusters, &mut levels) {
                levels.clear();
            }
        }
        Shown::new(
            clusters,
            levels,
            Reading::right_to_left(&self.readings, start as isize),
            self.tabs.then_some(from),
        )
    }

    fn inked(&self, start: usize, count: usize, from: f64) -> f64 {
        let end = ink_end(&self.units[start..start + count]);
        self.part(start, end, from)
            .filter(|_| end > 0)
            .map_or(0., |line| line.laid.width)
    }

    fn suggested(&self, start: usize, width: f64, from: f64) -> usize {
        let shifted = self.tabs && from != 0.;
        let fit = |limit| {
            line_range(
                &self.clusters,
                &self.readings,
                self.units.len() as isize,
                start as isize,
                if shifted { width + 28. } else { width },
                true,
                limit,
            )
        };
        let mut line = fit(self.clusters.len());
        while line.end > line.first + 1 && (shifted || line.recheck) {
            let length = line.length as usize;
            let fits = if shifted {
                self.inked(start, length, from) <= width
            } else {
                self.part(start, length, from)
                    .is_none_or(|part| part.ink() <= width)
            };
            if fits {
                break;
            }
            line = fit(line.end - 1);
        }
        line.length as usize
    }

    pub fn line(&self, at: usize, count: usize, cut: Option<f64>, from: f64) -> Option<Shown> {
        if count == 0 {
            return None;
        }
        let line = self.part(at + self.offset, count, from)?;
        let Some(width) = cut else { return Some(line) };
        let style = self.style(-1).unwrap_or_else(|| {
            &self.runs[self.runs.partition_point(|run| run.0 <= at + self.offset)].1
        });
        let mark = ellipsis(style)?;
        Some(line.cut(width, &mark))
    }

    pub fn count(&self, at: usize, width: f64, from: f64) -> usize {
        if self.units.len() <= self.offset {
            return 0;
        }
        let start = at + self.offset;
        let least = composed_sequence(&self.units, start).len();
        let mut count = self
            .suggested(start, width, from)
            .max(least)
            .min(self.units.len() - start);
        if count == least {
            count += self.units[start + count..]
                .iter()
                .take_while(|&&unit| is_space(unit))
                .count();
        }
        if !self.units[start..start + count].contains(&9) {
            return count;
        }
        let end = start + ink_end(&self.units[start..start + count]);
        let tab = self.part(start, count, from).and_then(|line| {
            line.glyphs
                .iter()
                .filter(|glyph| {
                    let at = glyph.location as usize;
                    at > start
                        && self.units[at] == 9
                        && (glyph.advance < 0.01
                            || at >= end && glyph.x + glyph.advance - glyph.x.min(0.) > width)
                })
                .map(|glyph| glyph.location as usize)
                .min()
        });
        tab.map_or(count, |tab| least.max(tab - start))
    }
}

fn ellipsis(style: &Style) -> Option<Shown> {
    const MARK: &str = "\u{2026}";
    const UNITS: [u16; 1] = [0x2026];
    let host = HOST.get();
    let letters = letters(MARK, &style.font, style.kern);
    let mut clusters = Vec::with_capacity(letters.len());
    for letter in letters {
        let place = letter.start..letter.start + letter.length;
        if place.is_empty() || place.end > 1 {
            continue;
        }
        clusters.push(Shaped {
            location: place.start as isize,
            length: place.len() as isize,
            style: 0,
            advance: letter.advance,
            color: letter.color.into(),
            ..Shaped::default()
        });
    }
    let mut levels = Vec::new();
    let mut rtl = false;
    if let Some(host) = host {
        let breaks = (host.breaks)(MARK);
        let parts = (host.readings)(MARK);
        prepare(&mut clusters, &UNITS, Some(&breaks))?;
        if !parts.is_empty() {
            levels.resize(clusters.len(), 0);
            if !Reading::levels(&parts, &clusters, &mut levels) {
                levels.clear();
            }
            rtl = Reading::right_to_left(&parts, 0);
        }
    }
    Shown::new(Cow::Owned(clusters), levels, rtl, None)
}

pub(super) fn is_space(unit: u16) -> bool {
    matches!(unit, 0x20 | 0x3000 | 0x2000..=0x2006 | 0x2008..=0x200a)
}

fn ink_end(units: &[u16]) -> usize {
    units
        .iter()
        .rposition(|&unit| !is_space(unit) && unit != 9)
        .map_or(0, |last| last + 1)
}
