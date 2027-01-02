use super::{desktop_rows::{self, Flow}, desktop_text_cache::shaping_properties, face, resources};
use loom_render::{
    Frame, Kind,
    page_text::{FieldLines, TextPlace, TextRequest, requested},
    runtime::{Align, Size, Theme},
    text::{
        AccessHost, DrawsSymbol, EvaluatedProperty, ImageItem, InstanceId, PictureSource, Session, ShownText, TextAnswer, TextHost,
        TextItem, TextLink, TextPress, TextQueries, TextSpot, TextStyles, Value, Values, content,
    },
};
use crate::desktop::text::{loom_ink_begin, loom_ink_end};
use loom_bridge::{PageLetters, PagePoint, PageText};
use std::{cell::RefCell, collections::HashMap};

const KEPT: usize = 1 << 16;
const PLAIN: f64 = 13.;

#[derive(Clone, Copy)]
struct Shape {
    broke: Option<bool>,
    baseline: f64,
}

pub struct DesktopMeasurer {
    paragraphs: resources::Paragraphs,
    pictures: resources::NamedPictures,
    theme: Theme,
    scale: f64,
    shapes: HashMap<InstanceId, Shape>,
}

impl AccessHost for DesktopMeasurer {}

thread_local! {
    static PICTURES: RefCell<DesktopMeasurer> = RefCell::new(DesktopMeasurer::new(1.));
    static PAGES: RefCell<(u64, resources::Paragraphs, Theme)> = RefCell::new((0, Default::default(), Theme::standard(false)));
}

pub(super) fn page_text(host: &loom_bridge::Hosted, instance: u32, width: f64, session: &Session<'_>) -> Option<PageText> {
    let item = session.instances().get(instance as usize)?;
    let props = item.properties.slice(session.properties())?;
    if item.kind != Kind::Text as u8 {
        return None;
    }
    let values = session.values();
    let string = |key| {
        let p = props.iter().rev().find(|p| p.key == key && p.action.is_none())?;
        let Value::String(id) = p.value else { return None };
        values.string(id).ok()
    };
    let private = string(244).filter(|s| !s.is_empty());
    let (text, spans) = if private.is_some() { (String::new(), Value::Null) } else { content(values, Kind::Text, props).ok()? };
    measuring(|paragraphs, theme| {
        let props = shaping_properties(session, instance, props);
        requested(session, instance, &props, text, spans, place(width), |mut request| {
            let mut page = None;
            let flow = if let Some(name) = private {
                if let Some((owner, supplied)) = host.private_label(name, string(286).unwrap_or_default()) {
                    page = Some(owner);
                    if let Some(text) = supplied {
                        request.text = text;
                    }
                }
                request.spans = Value::Null;
                Flow::Private
            } else {
                Flow::Page(Some(host))
            };
            let empty = request.text.is_empty();
            if empty && (private.is_some() || super::desktop_text::kerning(&request) != 0.) {
                request.text.push('\u{200b}');
            }
            let unknown = |_: &str, _: &str| Err(super::Error::Resource);
            let laid = desktop_rows::measure(
                paragraphs,
                flow,
                &request,
                theme,
                None,
                |_| Err(super::Error::Resource),
                unknown,
                page.is_some() && !empty,
            );
            let mut laid = laid.ok()?;
            let size = if let Some(quotes) = &laid.quotes {
                quotes.size
            } else {
                let room = if laid.counts { f64::INFINITY } else { width };
                Size {
                    width: laid.narrowest.max(laid.cut_width.unwrap_or(0.)).min(room).ceil(),
                    height: laid.rows.len().max(1) as f64 * laid.grid.advance(),
                }
            };
            let shape = shape(&laid, if empty { "" } else { &request.text });
            if let Some(page) = page {
                let block = if empty { 0 } else { std::mem::take(&mut laid.block.handle) };
                let rolls = props.iter().any(|p| matches!(p.key, 131 | 173) && p.action.is_none());
                crate::desktop::text::private::place(page, item.identity.0, block, if rolls { request.text } else { String::new() });
            }
            Some(PageText { size, broke: shape.broke.filter(|_| laid.indent.width() == 0.), baseline: shape.baseline })
        })
        .ok()?
    })
}

pub(super) fn page_title(title: &str, size: f32, weight: Option<&str>, design: Option<&str>) -> Option<PageText> {
    let weight = weight.and_then(super::desktop_text::weight).unwrap_or(400.);
    let text = if title.is_empty() { "\u{200b}" } else { title };
    measuring(|paragraphs, _| {
        let family = super::desktop_text::family(design, weight);
        let face = resources::Face { family, size, weight, flags: 0, color: 255 };
        let laid = desktop_rows::plain(paragraphs, text, face, f64::INFINITY, 1).ok()?;
        let size = laid.measured(&mut Vec::new(), f64::INFINITY).ok()?.answer(true).size;
        let shape = shape(&laid, text);
        Some(PageText { size, broke: shape.broke, baseline: shape.baseline })
    })
}

pub(super) fn page_picture(item: ImageItem<'_>, session: &Session<'_>) -> Size {
    PICTURES.with_borrow_mut(|measurer| measurer.page_image(item, session))
}

pub(super) fn page_icon(name: &str) -> Option<Size> {
    PICTURES.with_borrow_mut(|measurer| measurer.icon_size(name))
}

fn with_ink<T>(read: impl FnOnce() -> T) -> T {
    struct Ink;

    impl Drop for Ink {
        fn drop(&mut self) {
            loom_ink_end();
        }
    }

    let _ink = loom_ink_begin().then(|| Ink);
    read()
}

fn measuring<T>(measure: impl FnOnce(&mut resources::Paragraphs, &mut Theme) -> Option<T>) -> Option<T> {
    with_ink(|| with_paragraphs(measure))
}

fn with_paragraphs<T>(measure: impl FnOnce(&mut resources::Paragraphs, &mut Theme) -> Option<T>) -> Option<T> {
    PAGES.with(|pages| {
        let (generation, paragraphs, theme) = &mut *pages.try_borrow_mut().ok()?;
        let current = crate::desktop::text::generation();
        if *generation != current {
            *paragraphs = Default::default();
            *generation = current;
        }
        measure(paragraphs, theme)
    })
}

pub(super) fn at_spot<T>(
    spot: TextSpot,
    session: &Session<'_>,
    read: impl FnOnce(&TextRequest<'_>) -> Option<T>,
) -> Option<T> {
    let item = session.instances().get(spot.instance as usize)?;
    if item.kind != Kind::Text as u8 || spot.layout != [0; 3] && spot.layout[1] != session.revision() {
        return None;
    }
    let props = item.properties.slice(session.properties())?;
    let (text, spans) = content(session.values(), Kind::Text, props).ok()?;
    if spot.text != text || spot.spans != spans {
        return None;
    }
    let place = TextPlace {
        inner: spot.inner,
        color: spot.color,
        suffix: None,
        hint: false,
        alignment: spot.align,
        natural: spot.natural,
        indents_from_right: spot.indents_from_right,
        uncovered: spot.uncovered,
        marked: None,
        reveal: None,
    };
    let props = shaping_properties(session, spot.instance, props);
    requested(session, spot.instance, &props, spot.text, spot.spans, place, |request| read(&request)).ok()?
}

fn with_spot_palette<'a, T>(
    session: &'a Session<'_>,
    request: &TextRequest<'_>,
    fallback: &mut Theme,
    mut layout: impl FnMut(&mut Theme, Option<&mut super::desktop_text_cache::Lookup<'a>>) -> T,
) -> T {
    session.with_text_palette(None, |theme| {
        let mut lookup = super::desktop_text_cache::PageText::of(session).query(request, theme.generation());
        layout(theme, lookup.as_mut())
    }).unwrap_or_else(|| layout(fallback, None))
}

fn on_page<T>(
    host: &loom_bridge::Hosted,
    spot: TextSpot,
    session: &Session<'_>,
    read: impl FnOnce(&desktop_rows::Laid<'_>, &TextRequest<'_>) -> Result<T, super::Error>,
) -> Option<T> {
    let pictures = |rows: &mut loom_render::page_images::PageImages| {
        PICTURES.with_borrow_mut(|measurer| measurer.pictures.answer_inline(rows, measurer.scale))
    };
    with_ink(|| {
        at_spot(spot, session, |request| {
            let laid = with_paragraphs(|paragraphs, fallback| {
                with_spot_palette(session, request, fallback, |theme, lookup| {
                    desktop_rows::resolve_layout(
                        paragraphs,
                        Flow::Page(Some(host)),
                        request,
                        theme,
                        None,
                        pictures,
                        |_, _| Err(super::Error::Resource),
                        lookup,
                    )
                }).ok()
            })?;
            read(&laid, request).ok()
        })
    })
}

pub(super) fn page_shown(host: &loom_bridge::Hosted, spot: TextSpot, session: &Session<'_>) -> Option<ShownText> {
    on_page(host, spot, session, |laid, request| Ok(ShownText { letters: laid.shown_letters(request)?, text: request.text.to_string() }))
}

pub(super) fn page_letters(host: &loom_bridge::Hosted, spot: TextSpot, session: &Session<'_>) -> Option<PageLetters> {
    on_page(host, spot, session, |laid, request| laid.page_letters(request))
}

pub(super) fn page_point(host: &loom_bridge::Hosted, spot: TextSpot, session: &Session<'_>) -> Option<PagePoint> {
    let at = [spot.point.x, spot.point.y];
    on_page(host, spot, session, |laid, request| laid.point_at(request, at))
}

pub(super) fn page_press(host: &loom_bridge::Hosted, spot: TextSpot, session: &Session<'_>) -> Option<TextPress> {
    let at = [spot.point.x, spot.point.y];
    on_page(host, spot, session, |laid, request| laid.press_at(request, at))?
}

pub(super) fn page_links(host: &loom_bridge::Hosted, spot: TextSpot, session: &Session<'_>, links: &[TextLink]) -> Option<Vec<Option<Frame>>> {
    on_page(host, spot, session, |laid, request| laid.link_frames(request, links))
}

pub(super) fn page_field(item: TextItem<'_>, width: f64, session: &Session<'_>, props: &[EvaluatedProperty]) -> Option<TextAnswer> {
    let secure = props.iter().rev().find(|p| p.key == 63 && p.action.is_none());
    let masked = secure.is_some_and(|p| session.values().truth(p.value) == Ok(true));
    let kind = session.instances().get(item.instance as usize)?.kind;
    let lines = FieldLines::measured_label(kind, item.line_limit, masked)?;
    let width = width.max(0.);
    let height = measuring(|paragraphs, theme| {
        requested(session, item.instance, props, item.text.to_owned(), Value::Null, place(width), |request| {
            let unknown = |_: &str, _: &str| Err(super::Error::Resource);
            let laid = desktop_rows::measure(
                paragraphs,
                Flow::Drawn,
                &request,
                theme,
                Some(lines),
                |_| Err(super::Error::Resource),
                unknown,
                false,
            );
            laid.ok().map(|laid| laid.rows.len().max(1) as f64 * laid.grid.advance())
        }).ok()?
    })?;
    Some(TextAnswer { size: Size { width, height }, reusable: true })
}

pub(super) fn page_field_baseline(session: &Session<'_>, instance: u32, height: f64) -> Option<f64> {
    measuring(|_, _| PICTURES.with_borrow(|measurer| measurer.face(session, instance, |face| {
        let metrics = face.metrics().ok()?;
        let baseline = f64::from(metrics.ascent).round();
        let line = (baseline + f64::from(metrics.descent)).ceil();
        Some((height - line) / 2. + baseline)
    })))
}

fn shape(laid: &desktop_rows::Laid<'_>, text: &str) -> Shape {
    let cut = laid.rows.last().is_some_and(|row| {
        let end = (row.bytes.start + row.bytes.count) as usize;
        row.cut.is_some() || text.get(end..).is_some_and(|rest| !rest.is_empty() && rest != "\n")
    });
    let broke = (!text.is_empty()).then_some(cut || laid.rows.len() > 1);
    let baseline = laid.quotes.as_ref().and_then(|quotes| quotes.bands.first())
        .map_or_else(|| laid.grid.baseline(0), |band| band.origin[1]);
    Shape { broke, baseline }
}

impl DesktopMeasurer {
    pub fn new(scale: f64) -> Self {
        Self {
            paragraphs: Default::default(),
            pictures: Default::default(),
            theme: Theme::standard(false),
            scale,
            shapes: HashMap::new(),
        }
    }

    pub fn proof_image_size(name: &str, dark: bool) -> Option<Size> {
        let mut pictures = resources::NamedPictures::default();
        pictures.proof_appearance = Some(dark);
        pictures.natural(name, None)
    }

    pub fn proof_draws_symbol(name: &str, dark: bool) -> bool {
        let mut pictures = resources::NamedPictures::default();
        pictures.proof_appearance = Some(dark);
        resources::NamedPictures::is_symbol(name)
            && pictures.natural_with_theme(name, Some((16., 400.)), false).is_some()
    }

    pub fn proof(&mut self, dark: bool) {
        self.pictures.proof_appearance = Some(dark);
    }

    fn laid<'a>(&mut self, request: &TextRequest<'a>) -> Option<desktop_rows::Laid<'a>> {
        let Self {
            paragraphs,
            pictures,
            theme,
            scale,
            ..
        } = self;
        desktop_rows::lay(
            paragraphs,
            Flow::Drawn,
            request,
            theme,
            None,
            |rows| pictures.answer_inline(rows, *scale),
            |_, _| Ok(()),
        )
        .ok()
    }

    fn lay(&mut self, request: &TextRequest<'_>, width: f64) -> Option<(Size, Shape)> {
        let laid = self.laid(request)?;
        let size = laid.measured(&mut Vec::new(), width).ok()?.answer(true).size;
        Some((size, shape(&laid, &request.text)))
    }

    fn face<T>(
        &self,
        session: &Session<'_>,
        instance: u32,
        visit: impl FnOnce(resources::Face<'_>) -> Option<T>,
    ) -> Option<T> {
        let item = session.instances().get(instance as usize)?;
        let props = item.properties.slice(session.properties())?;
        requested(
            session,
            instance,
            props,
            String::new(),
            Value::Null,
            place(0.),
            |request| visit(face(&request).ok()?),
        )
        .ok()?
    }
}

pub(super) fn place(width: f64) -> TextPlace {
    TextPlace {
        inner: Frame {
            width,
            ..Default::default()
        },
        color: [0., 0., 0., 1.],
        suffix: None,
        hint: false,
        alignment: Align::Start,
        natural: false,
        indents_from_right: false,
        uncovered: 0.,
        marked: None,
        reveal: None,
    }
}

fn symbol(props: &[EvaluatedProperty]) -> Value {
    props
        .iter()
        .rev()
        .find(|p| p.key == 270 && p.action.is_none())
        .map_or(Value::Null, |property| property.value)
}

impl DesktopMeasurer {
    fn label_width(&mut self, label: &str, size: f32, weight: f32) -> Option<f64> {
        let face = resources::Face { family: ".SystemUIFont", size, weight, flags: 0, color: 255 };
        let clusters = self.paragraphs.clusters(label, face, 0., true).ok()?;
        Some(clusters.iter().map(|c| f64::from(c.advance)).sum::<f64>().ceil())
    }

    pub(super) fn at_spot<T>(
        &mut self,
        spot: TextSpot,
        session: &Session<'_>,
        read: impl FnOnce(&desktop_rows::Laid<'_>, &TextRequest<'_>) -> Result<T, super::Error>,
    ) -> Option<T> {
        at_spot(spot, session, |request| {
            let laid = with_spot_palette(session, request, &mut self.theme, |theme, lookup| {
                desktop_rows::resolve_layout(
                    &mut self.paragraphs,
                    Flow::Drawn,
                    request,
                    theme,
                    None,
                    |rows| self.pictures.answer_inline(rows, self.scale),
                    |_, _| Ok(()),
                    lookup,
                )
            }).ok()?;
            read(&laid, request).ok()
        })
    }

    fn linked<T>(
        &mut self,
        spot: TextSpot,
        session: &Session<'_>,
        read: impl FnOnce(&desktop_rows::Laid<'_>, &TextRequest<'_>) -> Result<T, super::Error>,
    ) -> Option<T> {
        let read = |laid: &desktop_rows::Laid<'_>, request: &TextRequest<'_>| {
            (request.spans != Value::Null).then(|| read(laid, request)).transpose()
        };
        self.at_spot(spot, session, read)?
    }
}

impl TextHost for DesktopMeasurer {
    fn text_queries(&self) -> Option<TextQueries> {
        Some(super::desktop_queries::answer)
    }

    fn symbols(&self) -> Option<DrawsSymbol> {
        Some(Self::proof_draws_symbol)
    }

    fn image_dimensions(&self) -> Option<fn(&str, bool) -> Option<[f64; 2]>> {
        Some(|name, dark| {
            let size = Self::proof_image_size(name, dark)?;
            Some([size.width, size.height])
        })
    }

    fn set_text_styles(&mut self, styles: Option<&TextStyles>) {
        super::desktop_text::set_styles(styles);
    }

    fn set_theme_pictures(&mut self, folder: Option<&std::path::Path>) {
        let appearance = self.pictures.proof_appearance;
        self.pictures = resources::NamedPictures::default();
        self.pictures.proof_appearance = appearance;
        crate::desktop::media::named_pictures::set_theme_pictures(folder);
    }

    fn set_pictures(&mut self, source: Option<PictureSource>) {
        crate::desktop::media::named_pictures::set_own(source);
    }

    fn marker_width(&mut self, size: f32) -> Option<f64> {
        self.label_width("A", size, 400.)
    }

    fn segment_width(&mut self, label: &str, size: f32) -> Option<f64> {
        self.label_width(label, size, 500.)
    }

    fn line_size(&mut self, text: &str, size: f32, weight: f32, room: Option<f64>) -> Option<Size> {
        let label = super::desktop_steps::lines(&mut Vec::new(), &mut self.paragraphs)(text, size, weight, room).ok()?;
        Some(Size { width: label.width, height: label.height })
    }

    fn weighted_width(&mut self, label: &str, size: f32, weight: &str) -> Option<f64> {
        self.label_width(label, size, if weight == "semibold" { 600. } else { 400. })
    }

    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let face = resources::Face {
            family: ".SystemUIFont",
            size: PLAIN as f32,
            weight: 400.,
            flags: 0,
            color: 255,
        };
        let width = self
            .paragraphs
            .clusters(item.text, face, 0., true)
            .map_or(0., |clusters| {
                clusters.iter().map(|c| f64::from(c.advance)).sum::<f64>()
            });
        let height = face
            .metrics()
            .map_or(0., |m| (f64::from(m.ascent) + f64::from(m.descent)).floor());
        TextAnswer {
            size: Size {
                width: width.ceil(),
                height,
            },
            reusable: true,
        }
    }

    fn text_lines(&mut self, item: TextItem<'_>, width: f64, session: &Session<'_>) -> Option<(f64, usize)> {
        let props = shaping_properties(session, item.instance, &[]);
        requested(session, item.instance, &props, item.text.to_owned(), Value::Null, place(width), |request| {
            let laid = self.laid(&request)?;
            let size = laid.measured(&mut Vec::new(), width).ok()?.answer(true).size;
            Some((size.width, laid.rows.len()))
        })
        .ok()?
    }

    fn icon_size(&mut self, name: &str) -> Option<Size> {
        self.pictures.natural(name, None).filter(|s| s.width > 0. && s.height > 0.)
    }

    fn image(&mut self, name: &str) -> Size {
        self.pictures.natural(name, None).unwrap_or(Size {
            width: PLAIN + 4.,
            height: PLAIN + 4.,
        })
    }

    fn field_prompt(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        props: &[EvaluatedProperty],
    ) -> Option<TextAnswer> {
        page_field(item, width, session, props)
    }

    fn page_text(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        props: &[EvaluatedProperty],
        spans: Value,
        _: Option<bool>,
    ) -> TextAnswer {
        let props = shaping_properties(session, item.instance, props);
        let answer = requested(
            session,
            item.instance,
            &props,
            item.text.to_owned(),
            spans,
            place(width.max(0.)),
            |request| {
                let (size, shape) = self.lay(&request, width.max(0.))?;
                if self.shapes.len() >= KEPT {
                    self.shapes.clear();
                }
                self.shapes.insert(request.identity, shape);
                Some(size)
            },
        );
        match answer {
            Ok(Some(size)) => TextAnswer {
                size,
                reusable: true,
            },
            _ => self.text(item, width),
        }
    }

    fn page_image(&mut self, item: ImageItem<'_>, session: &Session<'_>) -> Size {
        let ImageItem {
            name,
            width,
            height,
            instance,
        } = item;
        if width.is_none() && height.is_none() && !name.is_empty() {
            let props = session
                .instances()
                .get(instance as usize)
                .and_then(|i| i.properties.slice(session.properties()))
                .unwrap_or_default();
            let values = session.values();
            let style = symbol(props);
            let look = loom_render::page_font::symbol(values, style).map(|(size, weight)| {
                let weight = weight
                    .or_else(|| self.face(session, instance, |face| Some(face.weight)))
                    .unwrap_or(400.);
                (size, weight)
            });
            let theme = self.pictures.proof_appearance.is_none()
                || resources::NamedPictures::fallback(values, style, name).is_none_or(str::is_empty);
            if let Some(size) = self.pictures.natural_with_theme(name, look, theme) {
                let mark = loom_render::page_paint::checkmark_name(values, props)
                    .and_then(|name| self.pictures.natural(name, None));
                return loom_render::placement::checkbox_size(size, mark);
            }
        }
        let side = || {
            self.face(session, instance, |face| Some(f64::from(face.size)))
                .unwrap_or(PLAIN)
                + 4.
        };
        Size {
            width: width.or(height).unwrap_or_else(side),
            height: height.or(width).unwrap_or_else(side),
        }
    }

    fn text_press(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<TextPress> {
        let at = [spot.point.x, spot.point.y];
        self.linked(spot, session, |laid, request| laid.press_at(request, at))?
    }

    fn link_frames(&mut self, spot: TextSpot, links: &[TextLink], session: &Session<'_>) -> Vec<Option<Frame>> {
        self.linked(spot, session, |laid, request| laid.link_frames(request, links))
            .unwrap_or_else(|| vec![None; links.len()])
    }

    fn shown_text(&mut self, spot: TextSpot, session: &Session<'_>) -> Option<ShownText> {
        self.at_spot(spot, session, |laid, request| {
            Ok(ShownText { letters: laid.shown_letters(request)?, text: request.text.to_string() })
        })
    }

    fn text_broke(&mut self, element: InstanceId) -> Option<bool> {
        self.shapes.get(&element)?.broke
    }

    fn first_baseline(&mut self, element: InstanceId) -> Option<f64> {
        self.shapes.get(&element).map(|shape| shape.baseline)
    }

    fn field_baseline(&mut self, session: &Session<'_>, instance: u32, height: f64) -> Option<f64> {
        page_field_baseline(session, instance, height)
    }
}
