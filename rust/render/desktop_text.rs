use super::{Error, TableRange, desktop_highlights::Shape, resources};
use loom_bridge::PageStyle;
use loom_render::{
    Frame,
    list::TextLine,
    page_font::{self, PageFont},
    page_text::{
        OUTSET, TextBackground, TextOutput, TextPart, TextRequest,
        host_text::{self, HostTextEntry, HostTextLayout, HostTextPiece, HostTextStep},
    },
    runtime::{Align, packed},
    text::{TextStyles, Value, for_each_run},
};
use safer_ffi::prelude::*;

pub(super) fn place_host_text(layout: &HostTextLayout, request: &TextRequest<'_>, output: &mut TextOutput<'_>) -> [f64; 2] {
    let origin = host_origin([layout.size.width, layout.size.height], request.inner, request.alignment);
    let view = output.view();
    if view.width <= 0. || view.height <= 0. {
        output.set_clip(Some(Frame::default()));
    } else {
        let bounds = layout.drawn_bounds();
        let (min_x, min_y) = (origin[0] + bounds.x, origin[1] + bounds.y);
        let (max_x, max_y) = (min_x + bounds.width, min_y + bounds.height);
        if min_x < view.x - OUTSET[0]
            || min_y < view.y - OUTSET[1]
            || max_x > view.x + view.width + OUTSET[0]
            || max_y > view.y + view.height + OUTSET[1]
        {
            clip_host_text(output);
        }
    }
    origin
}

pub(super) fn clip_host_text(output: &mut TextOutput<'_>) {
    let view = output.view();
    output.set_clip(Some(Frame {
        x: view.x - OUTSET[0],
        y: view.y - OUTSET[1],
        width: view.width + 2. * OUTSET[0],
        height: view.height + 2. * OUTSET[1],
    }));
}

fn host_origin([width, height]: [f64; 2], inner: Frame, alignment: Align) -> [f64; 2] {
    let room = (inner.width - width).max(0.);
    let lead = match alignment {
        Align::Center => room / 2.,
        Align::End => room,
        _ => 0.,
    };
    [
        inner.x + lead.round(),
        inner.y + ((inner.height - height) / 2.).round().max(0.),
    ]
}

fn host_face(piece: &HostTextPiece, default_color: u32) -> resources::Face<'_> {
    let mut flags = piece.flags;
    if !piece.font.features.is_empty() {
        let tags: Vec<&str> = piece
            .font
            .features
            .split(',')
            .map(str::trim)
            .filter(|t| t.len() == 4 && t.bytes().all(|b| b.is_ascii_alphanumeric()))
            .take(64)
            .collect();
        if !tags.is_empty() {
            flags |= crate::desktop::text::batch::feature_set(&tags) << 16;
        }
    }
    resources::Face {
        family: if piece.font.family.is_empty() {
            ".SystemUIFont"
        } else {
            &piece.font.family
        },
        size: piece.font.size as f32,
        weight: piece.font.weight as f32,
        flags,
        color: piece.color.map_or(default_color, |c| packed(c, 1.)),
    }
}

pub(super) struct HostLetters<'a> {
    pub text: String,
    pub block: resources::ShapedText,
    pub spans: Vec<resources::Span<'a>>,
    pub lines: Vec<usize>,
    pub starts: Vec<usize>,
}

fn host_fill(
    output: &mut TextOutput<'_>, origin: [f64; 2], default_color: u32,
    rect: Frame, color: Option<[f64; 4]>, covers_text: bool,
) -> Result<(), Error> {
    let color = color.map_or(default_color, |c| packed(c, 1.));
    if rect.width <= 0. || rect.height <= 0. || color & 255 == 0 {
        return Ok(());
    }
    output.background(TextBackground {
        frame: Frame { x: origin[0] + rect.x, y: origin[1] + rect.y, ..rect },
        radius: 0., color, covers_text, block: None,
    })
}

fn host_spans<'a>(piece: &'a HostTextPiece, mut span: resources::Span<'a>, default_color: u32, spans: &mut Vec<resources::Span<'a>>) {
    let TableRange { start, count } = span.bytes;
    for &(at, color) in piece.ink_changes.iter().take_while(|(at, _)| *at < count as usize) {
        let next = start + at as u32;
        spans.push(resources::Span { bytes: TableRange { start: span.bytes.start, count: next - span.bytes.start }, ..span });
        span.bytes.start = next;
        span.face.color = color.map_or(default_color, |color| packed(color, 1.));
    }
    span.bytes.count = start + count - span.bytes.start;
    spans.push(span);
}

pub(super) fn host_letters<'a>(
    layout: &'a HostTextLayout,
    request: &TextRequest<'_>,
    output: &mut TextOutput<'_>,
) -> Result<Option<HostLetters<'a>>, Error> {
    if request.marked.is_some() {
        return Ok(None);
    }
    let mut pieces = Vec::with_capacity(layout.steps.len());
    let mut fills = Vec::new();
    let mut after = false;
    for step in &layout.steps {
        let piece = match step {
            HostTextStep::Letters(piece) if !after => piece,
            HostTextStep::Fill { rect, color } => {
                after = !pieces.is_empty();
                fills.push((*rect, *color, after));
                continue;
            }
            _ => return Ok(None),
        };
        if piece.text.contains(['\n', '\r', '\0']) {
            return Ok(None);
        }
        if !piece.text.is_empty() {
            pieces.push(piece);
        }
    }
    if pieces.is_empty() || pieces.iter().map(|piece| piece.text.len() + 1).sum::<usize>() > host_text::MAX_TEXT_BYTES {
        return Ok(None);
    }
    let (origin, color) = (place_host_text(layout, request, output), packed(request.color, 1.));
    for (rect, ink, covers) in fills {
        host_fill(output, origin, color, rect, ink, covers)?;
    }
    let is_right_to_left = |piece: &HostTextPiece| loom_render::drawing::contains_right_to_left(&piece.text);
    let (mut text, mut source) = (String::new(), String::new());
    let (mut spans, mut rows, mut lines, mut starts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (index, piece) in pieces.iter().enumerate() {
        let last = index.checked_sub(1).map(|last| pieces[last]);
        if last.is_some_and(|last| is_right_to_left(last) || is_right_to_left(piece)) {
            text.push(' ');
        }
        let is_last = index + 1 == pieces.len();
        let start = u32::try_from(source.len()).map_err(|_| Error::Limit)?;
        let count = u32::try_from(piece.text.len()).map_err(|_| Error::Limit)?;
        starts.push(text.len());
        text.push_str(&piece.text);
        source.push_str(&piece.text);
        if !is_last {
            source.push('\n');
        }
        rows.push(resources::Row { bytes: TableRange { start, count }, cut: None });
        host_spans(piece, resources::Span {
            bytes: TableRange { start, count: count + u32::from(!is_last) },
            face: host_face(piece, color),
            gap: 0.,
            kern: piece.kern as f32,
            attachment: None,
        }, color, &mut spans);
        let line = lines.last().map_or(0, |line| line + usize::from(last.is_some_and(|last| last.baseline != piece.baseline)));
        lines.push(line);
    }
    let block = resources::ShapedText::prepare(&source, spans[0].face, &spans, &rows)?;
    for (line, piece) in (0..).zip(&pieces) {
        output.line(TextLine {
            block: block.handle(),
            line,
            x: (origin[0] + piece.x) as f32,
            baseline: (origin[1] + piece.baseline) as f32,
            scale: 1.,
            opacity: 1.,
            tint: None,
        })?;
    }
    let mut marks = spans.iter_mut();
    for ((piece, row), &start) in pieces.iter().zip(&rows).zip(&starts) {
        let end = row.bytes.start + row.bytes.count;
        for span in marks.by_ref().take(piece.ink_changes.len() + 1) {
            span.bytes.count = span.bytes.count.min(end - span.bytes.start);
            span.bytes.start = start as u32 + (span.bytes.start - row.bytes.start);
        }
    }
    Ok(Some(HostLetters { text, block, spans, lines, starts }))
}

pub(super) fn shape_host_text(
    origin: [f64; 2],
    layout: &HostTextLayout,
    request: &TextRequest<'_>,
    output: &mut TextOutput<'_>,
    blocks: &mut Vec<resources::ShapedText>,
) -> Result<bool, Error> {
    let (steps, covers) = layout.split_covers();
    let default_color = packed(request.color, 1.);
    let mut seen_letters = false;
    let mut seen_post_fill = false;
    let mut interleaved = !covers.is_empty();
    for step in steps {
        match step {
            HostTextStep::Letters(_) => {
                if seen_post_fill {
                    interleaved = true;
                    break;
                }
                seen_letters = true;
            }
            HostTextStep::Fill { .. } | HostTextStep::Cover { .. } => {
                if seen_letters {
                    seen_post_fill = true;
                }
            }
        }
    }
    let emit_piece = |piece: &HostTextPiece, output: &mut TextOutput<'_>, blocks: &mut Vec<resources::ShapedText>| -> Result<(), Error> {
        let raw = piece.text.split(['\n', '\r']).next().unwrap_or("");
        if raw.is_empty() {
            return Ok(());
        }
        let clean: std::borrow::Cow<'_, str> = if raw.as_bytes().contains(&0) {
            std::borrow::Cow::Owned(raw.replace('\0', " "))
        } else {
            std::borrow::Cow::Borrowed(raw)
        };
        let face = host_face(piece, default_color);
        let bytes = TableRange {
            start: 0,
            count: u32::try_from(clean.len()).map_err(|_| Error::Limit)?,
        };
        let span = resources::Span {
            bytes,
            face,
            gap: 0.,
            kern: piece.kern as f32,
            attachment: None,
        };
        let row = resources::Row { bytes, cut: None };
        let block = if piece.ink_changes.is_empty() {
            resources::ShapedText::prepare(&clean, face, &[span], &[row])?
        } else {
            let mut spans = Vec::with_capacity(piece.ink_changes.len() + 1);
            host_spans(piece, span, default_color, &mut spans);
            resources::ShapedText::prepare(&clean, face, &spans, &[row])?
        };
        output.line(TextLine {
            block: block.handle(),
            line: 0,
            x: (origin[0] + piece.x) as f32,
            baseline: (origin[1] + piece.baseline) as f32,
            scale: 1.,
            opacity: 1.,
            tint: None,
        })?;
        blocks.push(block);
        Ok(())
    };
    let emit_covers = |output: &mut TextOutput<'_>| -> Result<(), Error> {
        let Some(HostTextStep::Cover { color, .. }) = covers.first() else { return Ok(()) };
        let look = TextPart { dust: Some(color.unwrap_or(request.color)), opacity: 1., ..Default::default() };
        output.part(look, |output| {
            covers.iter().try_for_each(|step| match *step {
                HostTextStep::Cover { rect, .. } => output.spoiler(Frame { x: origin[0] + rect.x, y: origin[1] + rect.y, ..rect }),
                _ => Ok(()),
            })
        })
    };
    let emit_selection = |output: &mut TextOutput<'_>| -> Result<(), Error> {
        if let Some(marked) = request.marked
            && !request.marked_rects.is_empty()
        {
            let frames: Vec<Frame> = request
                .marked_rects
                .iter()
                .map(|&r| Frame { x: origin[0] + r.x, y: origin[1] + r.y, width: r.width, height: r.height })
                .collect();
            loom_render::selection_shape::corners(&frames, marked.color, |corner| output.background(corner))?;
        }
        Ok(())
    };
    if !interleaved {
        emit_selection(output)?;
        let mut after_letters = false;
        for step in steps {
            match step {
                HostTextStep::Fill { rect, color } => host_fill(output, origin, default_color, *rect, *color, after_letters)?,
                HostTextStep::Letters(piece) => {
                    after_letters = true;
                    emit_piece(piece, output, blocks)?;
                }
                HostTextStep::Cover { .. } => {}
            }
        }
        return Ok(false);
    }
    if steps.is_empty() {
        output.part(TextPart { opacity: 1., ..Default::default() }, emit_selection)?;
    }
    let mut i = 0;
    while i < steps.len() {
        let start = i;
        while i < steps.len() && matches!(steps[i], HostTextStep::Fill { .. }) {
            i += 1;
        }
        let letters_start = i;
        while i < steps.len() && matches!(steps[i], HostTextStep::Letters(_)) {
            i += 1;
        }
        let letters_end = i;
        let post_end = if i < steps.len() && steps[i..].iter().all(|s| matches!(s, HostTextStep::Fill { .. })) {
            i = steps.len();
            i
        } else {
            letters_end
        };
        output.part(TextPart { opacity: 1., ..Default::default() }, |output| {
            if start == 0 {
                emit_selection(output)?;
            }
            for step in &steps[start..letters_start] {
                if let HostTextStep::Fill { rect, color } = *step {
                    host_fill(output, origin, default_color, rect, color, false)?;
                }
            }
            for step in &steps[letters_start..letters_end] {
                if let HostTextStep::Letters(piece) = step {
                    emit_piece(piece, output, blocks)?;
                }
            }
            for step in &steps[letters_end..post_end] {
                if let HostTextStep::Fill { rect, color } = *step {
                    host_fill(output, origin, default_color, rect, color, true)?;
                }
            }
            Ok(())
        })?;
    }
    emit_covers(output)?;
    Ok(true)
}

pub(super) use loom_render::page_font::weight;

thread_local! {
    static STYLES: std::cell::RefCell<Option<TextStyles>> = const { std::cell::RefCell::new(None) };
    static NAMES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

const SYSTEM: &str = ".SystemUIFont";
const MAX_FAMILIES: usize = 64;
const MAX_FAMILY_BYTES: usize = 128;

fn kept(name: &str) -> Option<&'static str> {
    if name.is_empty() || name.len() > MAX_FAMILY_BYTES {
        return None;
    }
    NAMES.with_borrow_mut(|names| {
        if let Some(known) = names.iter().find(|known| **known == name) {
            return Some(*known);
        }
        if names.len() == MAX_FAMILIES {
            return None;
        }
        let kept: &'static str = Box::leak(name.into());
        names.push(kept);
        Some(kept)
    })
}

pub(super) fn face(
    font: &PageFont<'_>,
    values: loom_render::text::Values<'_>,
) -> Result<resources::Face<'static>, Error> {
    Ok(featured(
        font,
        &page_font::feature_tags(values, font.features)?,
    ))
}

pub(super) fn featured(font: &PageFont<'_>, features: &[&str]) -> resources::Face<'static> {
    loom_bridge::page_fonts(|fonts| {
        Some(styled(
            font,
            &*fonts.style(font, !features.is_empty())?,
            features,
        ))
    })
    .flatten()
    .unwrap_or_else(|| styled(font, &usual(font), features))
}

fn usual(font: &PageFont<'_>) -> PageStyle {
    let (size, weight) = font
        .style
        .and_then(style)
        .or_else(|| style("body"))
        .unwrap_or((13., 400.));
    PageStyle {
        size: font.size.unwrap_or(size.into()),
        weight: font
            .weight
            .map_or(weight, |name| self::weight(name).unwrap_or(400.))
            .into(),
        ..PageStyle::default()
    }
}

fn styled(font: &PageFont<'_>, style: &PageStyle, features: &[&str]) -> resources::Face<'static> {
    let (size, weight) = (style.size.clamp(1., 200.) as f32, style.weight as f32);
    let flags = |has_fixed_digits: bool, features: &[&str]| {
        let set = if features.is_empty() {
            0
        } else {
            crate::desktop::text::batch::feature_set(features)
        };
        set << 16 | u32::from(has_fixed_digits) << 3
    };
    if style.is_own {
        let features = style
            .features
            .split(',')
            .filter(|tag| !tag.is_empty())
            .collect::<Vec<_>>();
        return resources::Face {
            family: own_family(&style.family),
            size,
            weight,
            flags: flags(style.has_fixed_digits, &features),
            color: 0,
        };
    }
    let is_monospaced = style.family == "monospaced" || font.monospaced == Some(true);
    let font = PageFont {
        monospaced: Some(is_monospaced),
        digits: font.digits && !is_monospaced,
        ..*font
    };
    let family = if !style.family.is_empty()
        && !is_monospaced
        && matches!(font.design, None | Some("default"))
    {
        own_family(&style.family)
    } else {
        family(design(&font), weight)
    };
    resources::Face {
        family,
        size,
        weight,
        flags: flags(font.digits, features),
        color: 0,
    }
}

fn design<'a>(font: &PageFont<'a>) -> Option<&'a str> {
    match font.design {
        design @ Some("rounded" | "serif") => design,
        _ if font.monospaced == Some(true) => Some("monospaced"),
        Some("app") if font.digits => None,
        design => design,
    }
}

pub(super) fn family(design: Option<&str>, weight: f32) -> &'static str {
    match design {
        Some("rounded") if cfg!(target_os = "macos") => ".AppleSystemUIFontRounded",
        Some("rounded") => SYSTEM,
        Some("serif") if cfg!(target_os = "macos") => ".AppleSystemUIFontSerif",
        Some("serif") if cfg!(target_os = "windows") => "Georgia",
        Some("serif") => "DejaVu Serif",
        Some("monospaced") => monospaced(),
        _ => {
            let is_app = design == Some("app");
            loom_bridge::page_fonts(|fonts| fonts.family(weight.into(), is_app).map(own_family))
                .flatten()
                .unwrap_or(SYSTEM)
        }
    }
}

fn own_family(name: &str) -> &'static str {
    match name {
        "rounded" | "serif" | "monospaced" => family(Some(name), 400.),
        name => kept(name).unwrap_or(SYSTEM),
    }
}

pub(super) fn set_styles(styles: Option<&TextStyles>) {
    STYLES.set(styles.cloned());
}

fn style(name: &str) -> Option<(f32, f32)> {
    let of_theme = |(size, name): &(f64, String)| (*size as f32, weight(name).unwrap_or(400.));
    match STYLES.with_borrow(|styles| Some(styles.as_ref()?.get(name).map(of_theme))) {
        Some(font) if loom_bridge::page_fonts(|_| ()).is_none() => font,
        _ => standard_style(name),
    }
}

fn is_plain_style(name: &str) -> bool {
    loom_bridge::page_fonts(|fonts| fonts.has_plain(name))
        .flatten()
        .unwrap_or_else(|| style(name).is_some())
}

pub fn page_styles(own: &TextStyles) -> Vec<(String, f64, f64)> {
    let standard = ["largeTitle", "title", "title2", "headline", "body", "callout", "subheadline", "caption", "footnote"];
    let known = standard.into_iter().filter(|name| !own.contains_key(*name)).filter_map(|name| {
        standard_style(name).map(|(size, weight)| (name.to_owned(), size.into(), weight.into()))
    });
    let of_theme = |(name, (size, weight)): (&String, &(f64, String))| (name.clone(), *size, self::weight(weight).unwrap_or(400.).into());
    known.chain(own.iter().map(of_theme)).collect()
}

fn standard_style(name: &str) -> Option<(f32, f32)> {
    Some(match name {
        "largeTitle" => (26., 700.),
        "title" => (20., 600.),
        "title2" => (17., 600.),
        "headline" => (15., 600.),
        "body" => (13., 400.),
        "callout" | "subheadline" => (12., 400.),
        "caption" => (11., 400.),
        "footnote" => (10., 400.),
        _ => return None,
    })
}

pub(super) fn monospaced() -> &'static str {
    if cfg!(target_os = "windows") {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        ".AppleSystemUIFontMonospaced"
    } else {
        "DejaVu Sans Mono"
    }
}

fn named(value: Value, values: loom_render::text::Values<'_>) -> Result<&str, Error> {
    match value {
        Value::String(id) => values.string(id).map_err(|_| Error::Index),
        _ => Ok(""),
    }
}

pub(super) fn kerning(request: &TextRequest<'_>) -> f32 {
    request
        .values
        .double(super::desktop_counter::property(request, 271))
        .filter(|x| x.is_finite())
        .unwrap_or(0.)
        .clamp(-100., 100.) as f32
}

pub(super) type MediaSource = extern "C" fn(u64, u32, u32, u32, char_p::Raw, f64, f64, f64, f64, bool);
type MediaFrame = (u32, Frame, u32);

thread_local! {
    static MEDIA: std::cell::Cell<Option<MediaSource>> = const { std::cell::Cell::new(None) };
    static ANSWERS: std::cell::RefCell<Vec<Option<MediaFrame>>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn loom_host_page_inline_media(source: Option<MediaSource>) {
    MEDIA.set(source);
    crate::desktop::media::named_pictures::loom_host_page_registered_image_changed();
}

#[ffi_export]
pub fn loom_host_page_inline_reply(index: u32, handle: u32, x: f64, y: f64, width: f64, height: f64) -> bool {
    let frame = Frame { x, y, width, height };
    if ![x, y, width, height].into_iter().all(f64::is_finite) || width < 0. || height < 0. { return false; }
    ANSWERS.with_borrow_mut(|frames| {
        if frames.is_empty() {
            return crate::desktop::media::update_inline(handle, index, frame);
        }
        let Some(slot) = frames.get_mut(index as usize) else { return false };
        let stamp = if handle == 0 { 0 } else { crate::desktop::media::mount_inline(handle, index, frame) };
        *slot = Some((handle, frame, stamp));
        true
    })
}

pub(super) struct InlineMedia {
    identity: u64,
    tint: u32,
    items: Vec<(char_p::Box, Frame, bool)>,
    frames: Vec<Option<MediaFrame>>,
    fallback: std::cell::Cell<Option<u64>>,
    reels: Vec<Reel>,
}

#[test]
fn inline_names_wait_for_the_provider_to_announce_a_change() {
    use std::cell::Cell;
    use crate::desktop::media::named_pictures::loom_host_page_registered_image_changed;
    thread_local! {
        static CALLS: Cell<u32> = const { Cell::new(0) };
        static READY: Cell<bool> = const { Cell::new(false) };
    }
    extern "C" fn answer(_: u64, _: u32, index: u32, _: u32, _: char_p::Raw, _: f64, _: f64, _: f64, _: f64, _: bool) {
        CALLS.set(CALLS.get() + 1);
        if READY.get() { loom_host_page_inline_reply(index, 0, 0., 0., 12., 12.); }
    }
    let previous = MEDIA.replace(Some(answer));
    let mut media = InlineMedia {
        identity: 1, tint: 0, frames: Vec::new(), fallback: Default::default(), reels: Vec::new(),
        items: (0..12).map(|i| (char_p::Box::try_from(format!("icon{i}")).unwrap(), Frame::default(), false)).collect(),
    };
    media.frames = media.ask(answer);
    for _ in 0..90 { assert!(!media.changed()); }
    assert_eq!(CALLS.take(), 12);
    loom_host_page_registered_image_changed();
    for _ in 0..90 { assert!(!media.changed()); }
    assert_eq!(CALLS.take(), 12);
    READY.set(true);
    loom_host_page_registered_image_changed();
    assert!(media.changed());
    assert_eq!(CALLS.take(), 12);
    READY.set(false);
    MEDIA.set(previous);
}

#[derive(Clone)]
pub(super) struct Reel {
    pub at: usize,
    pub name: String,
    pub frame: Frame,
    pub ink: u32,
}

impl InlineMedia {
    pub(super) fn from_reels(identity: u64, reels: Vec<Reel>) -> Self {
        Self { identity, tint: 0, items: Vec::new(), frames: Vec::new(), fallback: Default::default(), reels }
    }

    pub(super) fn only_reels(&self) -> Option<&[Reel]> {
        (self.items.is_empty() && !self.reels.is_empty()).then_some(&self.reels)
    }

    pub(super) fn reels(&self) -> (u64, &[Reel]) {
        (self.identity, &self.reels)
    }

    fn ask(&self, source: MediaSource) -> Vec<Option<MediaFrame>> {
        let epoch = crate::desktop::media::named_pictures::registered_image_epoch();
        let count = self.items.len();
        let previous = ANSWERS.replace(vec![None; count]);
        for (index, (name, frame, covered)) in self.items.iter().enumerate() {
            source(self.identity, self.tint, index as u32, count as u32, name.as_ref().into(),
                   frame.x, frame.y, frame.width, frame.height, *covered);
        }
        let frames = ANSWERS.replace(previous);
        self.fallback.set(frames.iter().all(Option::is_none).then_some(epoch));
        frames
    }

    pub(super) fn changed(&self) -> bool {
        !self.items.is_empty()
            && self.fallback.get() != Some(crate::desktop::media::named_pictures::registered_image_epoch())
            && MEDIA.get().is_none_or(|source| self.ask(source) != self.frames)
    }

    pub(super) fn resolve(
        mounted: &mut Vec<Self>,
        request: &TextRequest<'_>,
        tint: u32,
        pictures: &mut [loom_render::list::Picture],
        requests: Vec<loom_render::page_paint::ImageRequest<'static>>,
        resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        if requests.len() != pictures.len() || requests.len() > loom_render::list::MAX_COMMANDS { return Err(Error::Limit); }
        let mut media = Self { identity: request.identity.0, tint, items: Vec::new(), frames: Vec::new(), fallback: Default::default(), reels: Vec::new() };
        let (mut others, mut asked) = (Vec::new(), Vec::new());
        for (image, &picture) in requests.into_iter().zip(pictures.iter()) {
            if !image.name.starts_with("frames:") {
                others.push(picture);
                asked.push(image);
            } else if picture.opacity > 0. {
                let frame = picture.shape.frame;
                let at = output.next_attachment();
                output.emoji(picture)?;
                media.reels.push(Reel { at, name: image.name.into_owned(), frame: Frame { x: frame.x, y: frame.y, width: frame.width, height: frame.height }, ink: image.current_rgba });
            }
        }
        let (pictures, requests) = (&mut others, asked);
        let mut frames = vec![None; pictures.len()];
        if let Some(source) = MEDIA.get().filter(|_| !pictures.is_empty()) {
            let items = requests.iter().zip(pictures.iter()).map(|(image, picture)| {
                let name = char_p::Box::try_from(image.name.to_string()).ok()?;
                let frame = picture.shape.frame;
                let item = Frame { x: frame.x - request.inner.x, y: frame.y - request.inner.y, ..frame };
                Some((name, item, picture.opacity <= 0.))
            }).collect::<Option<_>>();
            if let Some(items) = items {
                media.items = items;
                frames = media.ask(source);
                media.frames = frames.clone();
            }
        }
        if !media.items.is_empty() || !media.reels.is_empty() {
            mounted.push(media);
        }
        let missing: Vec<_> = requests.into_iter().zip(&frames).filter_map(|(request, frame)| frame.is_none().then_some(request)).collect();
        let mut answers = if missing.is_empty() {
            Vec::new().into_iter()
        } else {
            loom_render::page_images::PageImages::resolve_inline(missing, resolve)?.into_iter()
        };
        for (picture, frame) in pictures.iter_mut().zip(frames) {
            if let Some((handle, frame, _)) = frame {
                if handle == 0 { continue; }
                picture.handle = handle;
                picture.tint = None;
                picture.image = Frame { x: frame.x + request.inner.x, y: frame.y + request.inner.y, ..frame };
                picture.shape.frame = picture.image;
            } else if let Some(Some(asset)) = answers.next() {
                (picture.handle, picture.tint) = (asset.handle, asset.tint);
            } else {
                continue;
            }
            if picture.opacity > 0. { output.emoji(*picture)?; }
        }
        Ok(())
    }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct PageTextImageRequest {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PageTextImage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub handle: u32,
    pub in_line: bool,
    pub covered: bool,
}

pub(super) type ImagesAsk = extern "C" fn(char_p::Raw, u64, PageTextImageRequest);
thread_local! {
    static IMAGES: std::cell::Cell<Option<ImagesAsk>> = const { std::cell::Cell::new(None) };
    static HELD: std::cell::RefCell<Option<HostImages>> = const { std::cell::RefCell::new(None) };
}

pub fn loom_host_page_text_images_source(source: Option<ImagesAsk>) {
    super::answer_pages();
    IMAGES.set(source);
}

#[ffi_export]
pub fn loom_host_page_text_images(
    width: f64,
    height: f64,
    tint: u32,
    names: char_p::Ref<'_>,
    places: c_slice::Ref<'_, PageTextImage>,
) {
    let mut names = names.to_str().split('\n');
    let mut held = HostImages::default();
    held.session = crate::desktop::media::loom_image_session();
    held.size = [width, height];
    held.tint = (tint != 0).then_some(tint);
    for place in places.iter().take(16384) {
        let frame = Frame { x: place.x, y: place.y, width: place.width, height: place.height };
        let name = place.in_line.then(|| names.next()).flatten();
        if ![frame.x, frame.y, frame.width, frame.height].iter().all(|n| n.is_finite()) || frame.width < 0. || frame.height < 0. {
            continue;
        }
        if place.in_line {
            if let Some(name) = name.filter(|s| !s.is_empty()) && held.items.len() < 1024 {
                held.items.push((name.to_owned(), frame, place.covered));
            }
        } else {
            let handle = crate::desktop::media::preserve(place.handle);
            if handle != 0 {
                held.tiles.push((handle, frame));
            }
        }
    }
    HELD.with_borrow_mut(|answer| *answer = Some(held));
}

#[derive(Default)]
pub(super) struct HostImages {
    session: u64,
    pub size: [f64; 2],
    pub tint: Option<u32>,
    pub items: Vec<(String, Frame, bool)>,
    pub(super) tiles: Vec<(u32, Frame)>,
}

impl Drop for HostImages {
    fn drop(&mut self) {
        for &(id, _) in &self.tiles {
            crate::desktop::media::release_hosted(self.session, id);
        }
    }
}

impl HostImages {
    pub fn draw(&self, origin: [f64; 2], output: &mut TextOutput<'_>) -> Result<(), Error> {
        let place = |rect: Frame| Frame { x: origin[0] + rect.x, y: origin[1] + rect.y, ..rect };
        for &(handle, tile) in &self.tiles {
            let frame = place(tile);
            output.attachment(loom_render::list::Picture {
                handle, time: 0., shape: loom_render::list::BoxShape { frame, ..Default::default() },
                image: frame, tint: None, opacity: 1., grows: 1.,
            })?;
        }
        output.set_underlays(self.tiles.len());
        Ok(())
    }
}

struct CachedImages {
    generation: u64,
    query: PageTextImageRequest,
    images: HostImages,
    seen: bool,
}

impl CachedImages {
    fn covers(&self, query: PageTextImageRequest) -> bool {
        if query == self.query { return true; }
        if self.query != (PageTextImageRequest { x: self.query.x, y: self.query.y, width: self.query.width, height: self.query.height, ..query }) {
            return false;
        }
        let Some((_, first)) = self.images.tiles.first() else { return false };
        let Some((_, last)) = self.images.tiles.last() else { return false };
        let [w, h] = self.images.size;
        first.x <= query.x.max(0.) && first.y <= query.y.max(0.)
            && last.x + last.width >= (query.x + query.width).min(w)
            && last.y + last.height >= (query.y + query.height).min(h)
    }
}

#[derive(Default)]
pub(super) struct PictureTexts(std::cell::RefCell<Vec<(u64, HostImageCache)>>);

impl PictureTexts {
    pub fn take(&self, handle: u64) -> HostImageCache {
        let mut pages = self.0.borrow_mut();
        let Some(i) = pages.iter().position(|p| p.0 == handle) else { return HostImageCache::default() };
        pages.remove(i).1
    }

    pub fn keep(&self, handle: u64, images: HostImageCache) {
        if images.entries.is_empty() { return; }
        let mut pages = self.0.borrow_mut();
        pages.retain(|(id, _)| *id != handle);
        if pages.len() == 8 { pages.remove(0); }
        pages.push((handle, images));
    }

    pub fn retire(&mut self) {
        self.0.get_mut().retain(|(handle, _)| loom_bridge::is_kept(*handle));
    }
}

#[derive(Default)]
pub(super) struct HostImageCache {
    session: (u64, u64),
    entries: std::collections::HashMap<String, Vec<CachedImages>>,
}

impl HostImageCache {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    pub fn prepare_picture(
        &mut self,
        snapshot: &super::Snapshot<'_, '_>,
        layer: &loom_render::runtime::DisplayLayer,
        key: &loom_render::page_text::TextFastKey,
        scale: f64,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        if snapshot.layout.layout.tree.n(layer.element).kind != loom_render::Kind::Text { return Ok(false); }
        let session = snapshot.session;
        let item = session.instances().get(layer.instance as usize).ok_or(Error::Index)?;
        let props = item.properties.slice(session.properties()).ok_or(Error::Index)?;
        let Some((name, generation)) = host_text::host_text_ref(props, session.values()) else { return Ok(false) };
        let Ok(id) = u64::try_from(generation) else { return Ok(false) };
        let clip = loom_render::scene_content::visible_clip(snapshot.display, key.command as usize).unwrap_or(layer.frame);
        let visible = Frame { x: clip.x - key.inner.x, y: clip.y - key.inner.y, ..clip };
        let Some(images) = self.get(name, id, visible, scale, key.color) else { return Ok(false) };
        if images.tiles.is_empty() { return Ok(false); }
        let origin = host_origin(images.size, key.inner, key.alignment).map(|v| (v * scale).round() / scale);
        clip_host_text(output);
        images.draw(origin, output)?;
        Ok(true)
    }

    pub fn inline(&mut self, request: &TextRequest<'_>, scale: f64) -> Option<&HostImages> {
        let (host, generation) = host_text(request)?;
        self.get(&host, generation, Frame::default(), scale, request.color)
    }

    pub fn begin(&mut self, page: u64) {
        let session = (page, crate::desktop::media::loom_image_session());
        if self.session != session {
            self.entries.clear();
            self.session = session;
        }
        for item in self.entries.values_mut().flatten() { item.seen = false; }
    }

    pub fn finish(&mut self) {
        self.entries.retain(|_, items| {
            items.retain(|entry| entry.seen);
            !items.is_empty()
        });
    }

    pub fn get(&mut self, host: &str, generation: u64, visible: Frame, scale: f64, color: [f64; 4]) -> Option<&HostImages> {
        let ask = IMAGES.get()?;
        let [r, g, b, a] = color;
        let query = PageTextImageRequest { x: visible.x, y: visible.y, width: visible.width, height: visible.height, scale, r, g, b, a };
        let entries = self.entries.entry(host.to_owned()).or_default();
        let index = entries.iter().position(|item| item.generation == generation && item.covers(query)).unwrap_or_else(|| {
            let index = entries.len();
            let Ok(key) = char_p::Box::try_from(host.to_owned()) else { return index };
            HELD.with_borrow_mut(|held| *held = None);
            ask(key.as_ref().into(), generation, query);
            let images = HELD.with_borrow_mut(Option::take).unwrap_or_default();
            entries.push(CachedImages { generation, query, images, seen: true });
            index
        });
        let item = entries.get_mut(index)?;
        item.seen = true;
        Some(&item.images)
    }
}

/// The name and the generation of a registered text of the host that a text shows.
pub(super) fn host_text(request: &TextRequest<'_>) -> Option<(String, u64)> {
    let Value::List(range) = request.spans else {
        return None;
    };
    let values = request.span_values;
    let [Value::Record(id)] = *values.list(range).ok()? else {
        return None;
    };
    let (keys, fields) = values.record(id).ok()?;
    let (mut host, mut generation) = (None, None);
    for (&key, &value) in keys.iter().zip(fields) {
        match (values.string(key).ok()?, value) {
            ("host", Value::String(id)) => host = values.string(id).ok().filter(|s| !s.is_empty()),
            ("gen", Value::Int(n)) => generation = u64::try_from(n).ok(),
            _ => {}
        }
    }
    Some((host?.to_owned(), generation?))
}

/// The request for the picture of an emoji of a registered text of the host.
pub(super) fn host_emoji_request(
    request: &TextRequest<'_>,
    name: &str,
    frame: loom_render::Frame,
    ink: u32,
) -> loom_render::page_paint::ImageRequest<'static> {
    loom_render::page_paint::ImageRequest {
        identity: request.identity,
        name: name.to_owned().into(),
        shape: loom_render::list::BoxShape {
            frame: loom_render::Frame { x: 0., y: 0., ..frame },
            ..Default::default()
        },
        placement: Default::default(),
        sampling: Default::default(),
        mode: "stretch".into(),
        tint_rgba: None,
        accent_rgba: ink,
        current_rgba: ink,
        tint: Value::Null,
        symbol: Value::Null,
        grayscale: false,
        inline_emoji: true,
        original_colors: true,
        asked: None,
        optional: false,
        bitmap: false,
        placeholder_gradient: None,
        first: None,
    }
}

pub(super) struct Inline {
    pub span: usize,
    pub emoji: bool,
    pub request: loom_render::page_paint::ImageRequest<'static>,
}

pub(super) fn spans<'a>(
    request: &TextRequest<'a>,
    base: resources::Face<'a>,
    whole: TableRange,
    theme: &mut loom_render::runtime::Theme,
    inline: &mut Vec<Inline>,
    highlights: &mut Vec<super::desktop_highlights::Highlight>,
    spoilers: &mut Vec<TableRange>,
    links: &mut Vec<super::desktop_highlights::Link<'a>>,
    quotes: &mut Vec<super::desktop_quotes::Quoted<'a>>,
    mut missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<Vec<resources::Span<'a>>, Error> {
    let values = request.span_values;
    let mut result: Vec<resources::Span> = Vec::with_capacity(match request.spans {
        Value::List(range) => range.count as usize,
        Value::Spans(id) => values.spans(id).map_or(1, |s| s.runs.len().max(1)),
        _ => 1,
    });
    let prop = |key| {
        request
            .properties
            .iter()
            .rev()
            .find(|p| p.key == key && p.action.is_none())
            .map_or(Value::Null, |p| p.value)
    };
    let has_markdown = matches!(request.spans, Value::Spans(_))
        && !matches!(prop(67), Value::Null | Value::Bool(false));
    let base_kern = kerning(request);
    let font = super::effective_font(request)?;
    let has_legacy_strike = named(prop(215), request.values)? == "legacy";
    let mut append = |range: TableRange, attrs| {
        let mut face = base;
        let mut kern = base_kern;
        let mut ink = "";
        let mut background = "";
        let mut padding = None;
        let (mut badge, mut pill, mut block) = (false, false, false);
        let mut concealed = false;
        let mut link = None;
        let mut mono = false;
        let mut rounded = false;
        let mut code = false;
        let mut name = "";
        let mut size = None;
        let mut role = None;
        let mut run_weight = None;
        let (mut image, mut emoji) = ("", "");
        match attrs {
            Value::Null | Value::String(_) => {}
            Value::Record(id) => {
                let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                let host = if matches!(request.spans, Value::List(range) if range.count == 1) {
                    named(values.lookup(attrs, "host").map_err(|_| Error::Index)?, values)?
                } else { "" };
                if !host.is_empty() && request.host_texts.is_some_and(|names| names.contains(host)) {
                    let generation = match values.lookup(attrs, "gen").map_err(|_| Error::Index)? {
                        Value::Int(n) => n,
                        Value::Double(n) if n.is_finite() => n as i64,
                        _ => 0,
                    };
                    if !matches!(
                        request.host_text_layouts.and_then(|cache| cache.get(host, generation)),
                        Some(HostTextEntry::Plain)
                    ) {
                        missing("span", "host")?;
                        return Err(Error::Effect);
                    }
                }
                for (&key, &value) in keys.iter().zip(fields) {
                    if value == Value::Null {
                        continue;
                    }
                    match values.string(key).map_err(|_| Error::Index)? {
                        "text" => {}
                        "host" | "gen" if !host.is_empty() => {}
                        "image" => image = named(value, values)?,
                        "emoji" => emoji = named(value, values)?,
                        "style" => {
                            role = Some(named(value, values)?).filter(|name| is_plain_style(name))
                        }
                        "name" => name = named(value, values)?,
                        "kern" => {
                            if let Some(n) = values.double(value).filter(|n| n.is_finite()) {
                                kern = n.clamp(-100., 100.) as f32;
                            }
                        }
                        "size" => {
                            size = values
                                .double(value)
                                .filter(|n| n.is_finite())
                                .map(|n| n.clamp(1., 200.))
                        }
                        "mono" => mono = values.truth(value).map_err(|_| Error::Index)?,
                        "rounded" => rounded = values.truth(value).map_err(|_| Error::Index)?,
                        "code" => code = values.truth(value).map_err(|_| Error::Index)?,
                        "color" => ink = named(value, values)?,
                        "background" => background = named(value, values)?,
                        "backgroundPadding" => {
                            padding = values
                                .double(value)
                                .filter(|x| x.is_finite())
                                .map(|x| x.clamp(0., 16.))
                        }
                        "pill" => pill = values.truth(value).map_err(|_| Error::Index)?,
                        "badge" => badge = values.truth(value).map_err(|_| Error::Index)?,
                        "block" => block = values.truth(value).map_err(|_| Error::Index)?,
                        "link" => {
                            link = Some(named(value, values)?).filter(|target| !target.is_empty() || has_markdown);
                        }
                        "quote" => {
                            if let Some(style) = super::desktop_quotes::Quote::read(
                                values,
                                value,
                                theme,
                                &mut missing,
                            )? {
                                super::desktop_quotes::Quoted::add(quotes, range, style);
                            }
                        }
                        "spoiler" => {
                            concealed = values.truth(value).map_err(|_| Error::Index)?;
                        }
                        "weight" => {
                            let Value::String(id) = value else {
                                return Err(Error::Resource);
                            };
                            run_weight = Some(values.string(id).map_err(|_| Error::Index)?);
                        }
                        attr @ ("italic" | "strike" | "underline") => {
                            if values.truth(value).map_err(|_| Error::Resource)? {
                                face.flags |= match attr {
                                    "italic" => 1,
                                    "underline" => 2,
                                    _ => 4,
                                };
                            }
                        }
                        attr @ ("host" | "gen") => missing("span", attr)?,
                        _ => {}
                    }
                }
            }
            _ => return Err(Error::Resource),
        }
        if role.is_some() || run_weight.is_some() || size.is_some() || mono || code {
            let mut font = font;
            if role.is_some() {
                (font.style, font.size, font.weight) = (role, None, None);
            }
            font.weight = run_weight.or(font.weight);
            if mono {
                (font.monospaced, font.digits) = (Some(true), false);
            }
            if code && size.is_none() {
                size = Some((f64::from(self::face(&font, request.values)?.size) - 1.).max(1.));
            }
            font.size = size.or(font.size);
            let own = self::face(&font, request.values)?;
            face = resources::Face {
                flags: own.flags | face.flags & 7,
                color: face.color,
                ..own
            };
        }
        if !name.is_empty() && name.len() <= 128 {
            face.family = name;
        }
        if rounded {
            face.family = if cfg!(target_os = "macos") {
                ".AppleSystemUIFontRounded"
            } else {
                ".SystemUIFont"
            };
        }
        let shown = if concealed { request.uncovered } else { 1. };
        if let Some(target) = link.filter(|_| shown > 0.) {
            links.push(super::desktop_highlights::Link { bytes: range, target });
        }
        if shown < 1. {
            spoilers.push(range);
        }
        if !ink.is_empty() || link.is_some() {
            let own = !ink.is_empty();
            if !own {
                if let Value::Record(id) = prop(67) {
                    let values = request.values;
                    let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                    for (&k, &v) in keys.iter().zip(fields) {
                        if values.string(k).map_err(|_| Error::Index)? == "linkColor" {
                            ink = named(v, values)?;
                        }
                    }
                }
                if ink.is_empty() {
                    ink = "link";
                }
            }
            let color = theme.ink(ink, true);
            face.color = loom_render::runtime::packed(
                theme.color(color, if own { "text" } else { "accent" }),
                1.,
            );
        }
        if shown == 0. {
            face.color &= 0xffffff00;
        }
        if !image.is_empty() || !emoji.is_empty() {
            let is_emoji = image.is_empty();
            let points = f64::from(face.size);
            inline.push(Inline {
                span: result.len(),
                emoji: is_emoji,
                request: loom_render::page_paint::ImageRequest {
                    identity: request.identity,
                    name: (if is_emoji { emoji } else { image }).to_owned().into(),
                    shape: loom_render::list::BoxShape {
                        frame: loom_render::Frame {
                            width: points,
                            height: points,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    placement: Default::default(),
                    sampling: Default::default(),
                    mode: if is_emoji { "stretch" } else { "fit" }.into(),
                    tint_rgba: None,
                    accent_rgba: face.color,
                    current_rgba: face.color,
                    tint: Value::Null,
                    symbol: Value::Null,
                    grayscale: false,
                    inline_emoji: is_emoji,
                    original_colors: is_emoji,
                    asked: None,
                    optional: false,
                    bitmap: false,
                    placeholder_gradient: None,
                    first: None,
                },
            });
        }
        let mut gap = 0.;
        if !background.is_empty() {
            let token = theme.ink(background, false);
            let color = loom_render::runtime::packed(theme.color(token, "surface"), 1.);
            if color & 255 != 0 {
                let shape = if pill {
                    Shape::Pill
                } else if block {
                    Shape::Block
                } else if badge {
                    Shape::Badge
                } else {
                    Shape::Plain
                };
                let padding = padding.unwrap_or(if pill { 10. } else { 4. });
                let metrics = face.metrics()?;
                if shape == Shape::Plain {
                    gap = padding as f32;
                }
                if let Some(previous) = result.last_mut() {
                    previous.gap += gap;
                }
                highlights.push(super::desktop_highlights::Highlight {
                    shape,
                    bytes: range,
                    color: if shown == 0. { 0 } else { super::faded(color, shown) },
                    padding,
                    ascent: metrics.ascent.into(),
                    descent: metrics.descent.into(),
                });
            }
        }
        face.color = super::faded(face.color, shown);
        if has_legacy_strike && face.flags & 4 != 0 {
            face.flags &= !4;
            highlights.push(super::desktop_highlights::Highlight {
                shape: Shape::Strike,
                bytes: range,
                color: face.color,
                padding: 0.,
                ascent: face.metrics()?.cap_height.into(),
                descent: 0.,
            });
        }
        result.push(resources::Span {
            bytes: range,
            face,
            gap,
            kern,
            attachment: None,
        });
        Ok(())
    };
    match request.spans {
        Value::Null => match request.suffix {
            Some((at, color)) if at <= whole.count as usize => {
                let start = at as u32;
                append(TableRange { count: start, ..whole }, Value::Null)?;
                append(TableRange { start, count: whole.count - start }, Value::Null)?;
                if let Some(last) = result.last_mut() {
                    last.face.color = super::packed(color, 1.);
                }
            }
            _ => append(whole, Value::Null)?,
        },
        Value::Spans(id) => {
            let parsed = values.spans(id).map_err(|_| Error::Index)?;
            for_each_run(&request.text, parsed.runs, &mut append)?;
        }
        Value::List(range) => {
            let mut offset = 0usize;
            let items = values.list(range).map_err(|_| Error::Index)?;
            for &part in items.iter().take(512) {
                let (text, attrs) = if let Value::Record(id) = part {
                    let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                    let mut text = Value::Null;
                    for (&key, &value) in keys.iter().zip(fields) {
                        if values.string(key).map_err(|_| Error::Index)? == "text" {
                            text = value;
                        }
                    }
                    (text, part)
                } else {
                    (part, Value::Null)
                };
                let formatted;
                let piece = match text {
                    Value::Null => continue,
                    Value::String(id) => values.string(id).map_err(|_| Error::Index)?,
                    _ => {
                        formatted = values.text(text).map_err(|_| Error::Index)?;
                        formatted.as_str()
                    }
                };
                if !request
                    .text
                    .get(offset..)
                    .is_some_and(|tail| tail.starts_with(piece))
                {
                    return Err(Error::Resource);
                }
                append(
                    TableRange {
                        start: offset as u32,
                        count: piece.len() as u32,
                    },
                    attrs,
                )?;
                offset += piece.len();
            }
            if offset != request.text.len() {
                return Err(Error::Resource);
            }
        }
        _ => return Err(Error::Resource),
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) fn drawn_texts(page: u64) -> (Vec<(String, f32, f32, u32)>, Vec<f64>) {
    use super::{desktop_rows, resources::Paragraphs};
    crate::desktop::text::tests::install_bundled();
    let (mut faces, mut widths) = (Vec::new(), Vec::new());
    let draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        loom_render::page_text::PageText::default().prepare_layers(
            &snapshot,
            |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let (block, spans) = desktop_rows::shape(
                    &mut Paragraphs::default(),
                    &mut Vec::new(),
                    &request,
                    output,
                    &mut theme,
                    field,
                    None,
                    1.,
                    &mut Vec::new(),
                    |_| Ok(()),
                    |_, _| Ok(()),
                )?;
                faces.extend(spans.iter().map(|span| {
                    (
                        span.face.family.to_owned(),
                        span.face.size,
                        span.face.weight,
                        span.face.flags,
                    )
                }));
                widths.push(block.measured_line(0, false)?.width);
                Ok(())
            },
        )
    };
    loom_bridge::with_painted_page(page, draw).unwrap().unwrap();
    (faces, widths)
}

#[test]
fn page_styles_follow_the_theme_of_the_project() {
    let theme = [("title", 15., "medium"), ("row", 14., "nosuch")];
    set_styles(Some(&theme.map(|(name, size, weight)| (name.into(), (size, weight.into()))).into()));
    assert_eq!(["title", "row", "headline"].map(style), [Some((15., 500.)), Some((14., 400.)), None]);
    set_styles(None);
    assert_eq!(["title", "row"].map(style), [Some((20., 600.)), None]);
}

#[cfg(test)]
#[test]
fn host_text_pictures_follow_visible_tiles_and_the_text_generation() {
    use crate::desktop::media;
    thread_local! {
        static QUESTIONS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    extern "C" fn supply(_: char_p::Raw, _: u64, query: PageTextImageRequest) {
        QUESTIONS.set(QUESTIONS.get() + 1);
        let id = media::loom_image_create();
        media::loom_image_push(id, 1, 1, Some([255u8; 4].as_slice().into()));
        let side = 1024. / query.scale;
        let y = (query.y / side).floor() * side;
        let places = [
            PageTextImage { handle: id, y, width: 240., height: side, ..Default::default() },
            PageTextImage { x: 64., y: 80., width: 13., height: 13., in_line: true, ..Default::default() },
        ];
        loom_host_page_text_images(240., 3000., 0, safer_ffi::c!("emoji:one").into(), places.as_slice().into());
        media::loom_image_close(id);
    }
    loom_host_page_text_images_source(Some(supply));
    let mut cache = HostImageCache::default();
    let mut draw = |generation, y, scale, color| {
        cache.begin(7);
        let visible = Frame { x: 0., y, width: 240., height: 220. };
        let images = cache.get("message", generation, visible, scale, color).unwrap();
        assert_eq!(images.tiles.len(), 1);
        assert_eq!(images.items[0].0, "emoji:one");
        assert_ne!(media::loom_image_stamp(images.tiles[0].0), 0);
        cache.finish();
    };
    for frame in 0..60 {
        draw(1, f64::from(frame * 4), 2., [1.; 4]);
    }
    println!("60 scroll frames at 2x, 4 points per frame, {} image requests", QUESTIONS.get());
    assert_eq!(QUESTIONS.get(), 1);
    draw(1, 600., 2., [1.; 4]);
    draw(2, 600., 2., [1.; 4]);
    draw(2, 600., 1., [1.; 4]);
    draw(2, 600., 1., [0., 0., 0., 1.]);
    assert_eq!(QUESTIONS.get(), 5);
    loom_host_page_text_images_source(None);
}
