use loom_compiler::PropKey;
use loom_runtime::{
    environment::Color,
    layout::tree::Kind,
    model::Value,
    session::{Instance, Session},
    values::Values,
};

fn property_key(id: u16) -> Option<PropKey> {
    const COUNT: usize = PropKey::ALL[PropKey::ALL.len() - 1] as usize + 1;
    const KEYS: [Option<PropKey>; COUNT] = {
        let mut table = [None; COUNT];
        let mut i = 0;
        while i < PropKey::ALL.len() {
            let key = PropKey::ALL[i];
            table[key as usize] = Some(key);
            i += 1;
        }
        table
    };
    KEYS.get(id as usize).copied().flatten()
}

fn markdown(enabled: bool, links: bool, custom: bool) -> u8 {
    match (enabled, links, custom) {
        (false, _, _) => 0,
        (_, true, _) => 1,
        (_, _, true) => 2,
        _ => 3,
    }
}

pub(crate) fn kind_flags(id: u8) -> u16 {
    use Kind::*;
    let Some(kind) = Kind::from_code(id) else {
        return 0;
    };
    let insets = matches!(
        kind,
        Divider | Image | Spinner | Svg | Media | Segments | Toggle | Progress | ColorPicker
    );
    let rounds = !matches!(
        kind,
        Divider
            | Toggle
            | ColorPicker
            | Progress
            | Slider
            | StepSlider
            | RadialProgress
            | InfiniteProgress
            | VoiceBlob
            | PieChart
            | FireTimer
            | Chart
            | ChartPreview
            | ChartLegend
            | GlassWave
    );
    u16::from(kind.transparent())
        | u16::from(kind.is_input() && kind != TextField) << 1
        | u16::from(matches!(kind, Scroll | HScroll)) << 2
        | u16::from(kind.needs_layer(|| false)) << 3
        | u16::from(kind.needs_layer(|| true)) << 4
        | u16::from(insets) << 5
        | u16::from(rounds) << 6
        | u16::from(matches!(kind, Toggle | StepSlider | Progress)) << 7
        | u16::from(matches!(kind, TimePicker | CodeField | KeyEntry)) << 8
        | u16::from(kind.row() || kind == HScroll) << 9
        | u16::from(kind == Fits) << 10
        | u16::from(kind == Slider) << 11
        | u16::from(kind == StepSlider) << 12
}

#[test]
fn property_keys_resolve_every_known_id() {
    for &key in PropKey::ALL {
        assert_eq!(property_key(key as u16), Some(key));
    }
    assert_eq!(property_key(u16::MAX), None);
}

pub(super) fn scrolls(kind: u8, pager: bool, disabled: bool, width: f64, height: f64, content_width: f64, content_height: f64) -> bool {
    match Kind::from_code(kind) {
        Some(Kind::Scroll) => content_height > height,
        Some(Kind::HScroll) => !(pager && disabled) && content_width > width,
        _ => false,
    }
}

#[test]
fn host_layout_scrolls_checks_axis_and_pager_disable() {
    assert!(scrolls(Kind::Scroll as u8, false, true, 10., 10., 1., 20.));
    assert!(!scrolls(Kind::HScroll as u8, true, true, 10., 10., 20., 20.));
    assert!(scrolls(Kind::HScroll as u8, true, false, 10., 10., 20., 20.));
}

#[test]
fn pager_clamps_the_selected_index_before_reading_the_child() {
    use loom_runtime::layout::tree::Tree;
    for (value, index) in [(f64::NAN, 0), (f64::NEG_INFINITY, 0), (-2.1, 0), (1.9, 1), (f64::INFINITY, 3)] {
        assert_eq!(Tree::page_index(value, 4), index);
        assert_eq!(Tree::page_index(value, 0), 0);
    }
}

fn inspected_value(values: Values<'_>, value: Value) -> Option<Value> {
    if let Value::Spans(id) = value {
        let spans = values.spans(id).ok()?;
        if spans.runs.is_empty() { return Some(Value::String(spans.text)); }
    }
    Some(value)
}

fn text_present(values: Values<'_>, value: Value) -> Option<bool> {
    Some(match inspected_value(values, value)? {
        Value::Null => false,
        Value::String(id) => !values.string(id).ok()?.is_empty(),
        _ => true,
    })
}

fn enabled(values: Values<'_>, value: Value) -> Option<bool> {
    let value = inspected_value(values, value)?;
    Some(matches!(value, Value::Spans(_)) || values.truth(value).ok()?)
}

#[inline]
pub(super) fn native_property(key: u16) -> bool {
    use PropKey::*;
    !matches!(property_key(key), Some(
        MinWidth | MinValue | MaxValue | Condition | Items | Key | Priority | Justify | Markers |
        Compact | PixelCenter | Margin | MarginH | MarginV | MarginTop | MarginBottom | MarginLeading |
        MarginTrailing | Svg | Rasterize | PressOpacity | Progress | Twist | Clockwise | CancelIcon |
        IconOffset | Inset | Crossfade | Step | CounterCount | CounterKerned | CounterReversed | Sticky |
        Cutout | Badge | Animated | Force | HardEdges | OffTint | DisabledTint | Blobs | Scene3d | Node3d |
        MoveDisabled | Cursor | DropKinds | CeilShares | Tooltip | RowSpacing | MinCellWidth | CellHeight |
        Section | AboveNatives | Knob | Origin | Loading | ChartType | Series | AxisX | ChartRange |
        ChartVisible | ChartOptions | LoadMore | Audio | AccessibilityUnclippedFrame | ScrollBinding |
        GeometryBinding | BelowNatives | BlocksPaging | SwallowsScroll | BendsBottom | PixelSnap |
        DragThreshold | Focusable | Fit | GlassSize | AlignsOverflow | SnapshotSource | LongPressDelay |
        FlightSource | ChangeOf | GlassWave | HoldsFirst | HoverPoint | RowHeight | ContentType | SubmitKey |
        DragButton | PreservesTextSelectionOnPress | SelectionOnlyTextMenu
    ))
}

pub(super) fn host_effect(values: Values<'_>, key: u16, value: Value, effects: &mut [u16; 6]) -> Option<bool> {
    use PropKey::{AlphaMorphology, Backface, BeginTime, Body, BorderSides, ColorAnimation,
        Dash, Game, HoverTint, Joint, MaskContent, MatchedGeometry, Panel3d, Physics, PointerTransform,
        PressImage, PressTint, Replicate, Ripple, Sampling, Scrub, Shader, Speed, Stroke, TimeOffset};
    let present = value != Value::Null;
    let (group, bit, set) = match property_key(key) {
        Some(AlphaMorphology) => (0, 0, present),
        Some(PointerTransform) => (0, 1, present),
        Some(Replicate) => (0, 2, present),
        Some(Sampling) => (0, 3, text_present(values, value)?),
        Some(Speed) => (0, 4, values.double(inspected_value(values, value)?).is_some_and(|x| x.is_finite() && x != 1.)),
        Some(TimeOffset | BeginTime) => (0, 5 + key - TimeOffset as u16, values.double(inspected_value(values, value)?).is_some_and(|x| x.is_finite() && x != 0.)),
        Some(Scrub) => (0, 7, present),
        Some(Dash) => (0, 8, present),
        Some(Stroke) => (0, 9, present),
        Some(MaskContent) => (0, 10, enabled(values, value)?),
        Some(Backface) => (1, 0, present && !enabled(values, value)?),
        Some(Shader) => (1, 2, present),
        Some(Game) => (2, 0, present),
        Some(Joint) => (2, 1, present),
        Some(BorderSides) => (2, 2, present),
        Some(MatchedGeometry) => (2, 3, text_present(values, value)?),
        Some(ColorAnimation) => (2, 4, loom_runtime::display::curve(values, inspected_value(values, value)?).0 > 0.),
        Some(Panel3d) => (2, 5, present),
        Some(Physics) => (3, 0, present),
        Some(Body) => (4, 0, present),
        Some(PressImage) => (5, 0, text_present(values, value)?),
        Some(HoverTint | PressTint | Ripple) => {
            let tint = match inspected_value(values, value)? {
                Value::String(id) => Color::parse(values.string(id).ok()?).is_some(),
                _ => false,
            };
            if key == Ripple as u16 { (1, 1, tint) } else { (5, 1 + key - HoverTint as u16, tint) }
        }
        _ => return Some(false),
    };
    let mask = 1 << bit;
    if set { effects[group] |= mask; } else { effects[group] &= !mask; }
    Some(true)
}

fn has_markdown(values: Values<'_>, value: Value) -> Option<bool> {
    let (on, links, weight) = match value {
        Value::Bool(on) => (on, false, None),
        Value::Record(id) => {
            let (keys, fields) = values.record(id).ok()?;
            let (mut links, mut weight) = (false, None);
            for (&key, &field) in keys.iter().zip(fields) {
                match values.string(key).ok()? {
                    "links" => links = enabled(values, field)?,
                    "weight" => weight = Some(field),
                    _ => {}
                }
            }
            (true, links, weight)
        }
        _ => (true, false, Some(value)),
    };
    match markdown(on, links, weight.is_some()) {
        0 => Some(false),
        2 => text_present(values, weight?),
        _ => Some(true),
    }
}

pub(super) fn include_pointers(session: &Session<'_>, item: &Instance, census: &mut u8) -> Option<()> {
    if *census == 31 || (item.properties.count == 0 && item.kind != Kind::StepSlider as u8) { return Some(()); }
    let values = session.values();
    let text = item.kind == Kind::Text as u8;
    let (mut hover, mut cursor, mut actions) = (false, false, false);
    let (mut markdown, mut spans, mut selectable) = (false, false, false);
    for prop in item.properties.slice(session.properties())? {
        match (property_key(prop.key), prop.action) {
            (Some(PropKey::OnTextAction), Some(_)) => actions = true,
            (Some(PropKey::HoverColor), None) if *census & 1 == 0 => {
                hover = match inspected_value(values, prop.value)? {
                    Value::String(id) => Color::parse(values.string(id).ok()?).is_some(),
                    _ => false,
                };
            }
            (Some(PropKey::Cursor), None) => cursor = text_present(values, prop.value)?,
            (Some(PropKey::Markdown), None) if text => markdown = has_markdown(values, prop.value)?,
            (Some(PropKey::Spans), None) if text => spans = prop.value != Value::Null,
            (Some(PropKey::Selectable), None) if text => selectable = enabled(values, prop.value)?,
            _ => {}
        }
    }
    *census |= pointers(item.kind, hover, cursor, actions, markdown || spans, selectable);
    Some(())
}

fn pointers(kind: u8, hover: bool, cursor: bool, actions: bool, markup: bool, selectable: bool) -> u8 {
    let text = kind == Kind::Text as u8;
    u8::from(hover)
        | u8::from(cursor || kind == Kind::StepSlider as u8) << 1
        | u8::from(text && markup) << 2
        | u8::from(text && selectable) << 3
        | u8::from(actions) << 4
}

#[test]
fn pointers_separate_text_flags_from_view_actions() {
    assert_eq!(pointers(Kind::Text as u8, true, true, true, true, true), 31);
    assert_eq!(pointers(Kind::Rect as u8, true, true, true, true, true), 19);
    assert_eq!(pointers(Kind::StepSlider as u8, false, false, false, false, false), 2);
    assert_eq!(pointers(Kind::Slider as u8, false, false, false, true, true), 0);
}

#[test]
fn the_flags_of_kinds_and_properties_match_the_language() {
    use loom_compiler::NodeKind::{self, *};
    use loom_runtime::layout::page::affects_layout;

    let kinds = |bit: u32| -> Vec<_> {
        NodeKind::ALL.iter().copied().filter(|&kind| (kind as u16) < 200 && kind_flags(kind as u8) & 1 << bit != 0).collect()
    };
    assert_eq!(kinds(0), [Conditional, ForEach, Group, Bind]);
    assert_eq!(kinds(1), [SearchField, TokenField, TimePicker, CodeField, KeyEntry]);
    assert_eq!(kinds(2), [Scroll, Hscroll]);
    assert_eq!(kinds(7), [Toggle, Progress, StepSlider]);
    let keys = PropKey::ALL.iter().map(|&key| key as u16).filter(|&key| key < 1024);
    assert!(!affects_layout(297));
    assert!(!affects_layout(PropKey::Shader as u16));
    assert_eq!(keys.filter(|&key| !affects_layout(key)).count(), 183);
}

#[test]
fn drop_kinds_parse_names_and_lists() {
    use loom_runtime::{controls::drops::DropKinds, session::Input::{Int, List, Text}};
    for (kinds, bits) in [
        (Text("files, images"), 3),
        (Text("files,image"), 3),
        (List(&[Text("text")]), 4),
        (List(&[Text("file"), Text("string"), Int(42)]), 5),
        (List(&[Text("file,image")]), 7),
        (Text("nonsense"), 7),
    ] {
        assert_eq!(DropKinds::parse(kinds).bits(), bits);
    }
    assert_eq!((DropKinds::FILES | DropKinds::TEXT).names().collect::<Vec<_>>(), ["files", "text"]);
}
