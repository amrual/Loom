use super::{
    frame::Writer,
    input::{integer, list, number, text},
};
use loom_motion::MediaSource;
use loom_runtime::session::Input;
use std::collections::HashMap;

const DECIMAL_BASES: [u32; 77] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50, 0x11DA0,
    0x11DE0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE, 0x1D7D8, 0x1D7E2,
    0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

fn decimal_digit(ch: char) -> Option<u8> {
    let code = u32::from(ch);
    let idx = DECIMAL_BASES.partition_point(|&base| base <= code);
    let base = *DECIMAL_BASES.get(idx.checked_sub(1)?)?;
    let offset = code - base;
    (offset < 10).then_some(offset as u8)
}

fn decimal_digits(value: &str) -> Vec<u8> {
    loom_strings::characters(value)
        .filter_map(|cluster| {
            let mut chars = cluster.chars();
            let ch = chars.next()?;
            chars.next().is_none().then(|| decimal_digit(ch)).flatten()
        })
        .collect()
}

fn clamp_side(value: f64, least: f64, most: f64) -> f64 {
    value.min(most).max(least)
}

fn settled_window_frame(
    min_w: f64,
    min_h: f64,
    max_w: f64,
    max_h: f64,
    ratio_w: f64,
    ratio_h: f64,
    frame: [f64; 4],
    start: Option<[f64; 4]>,
) -> [f64; 4] {
    let (fx, fy, fw, fh) = (frame[0], frame[1], frame[2], frame[3]);
    let (sw, sh) = if ratio_w > 0.0 && ratio_h > 0.0 {
        let ratio = ratio_w / ratio_h;
        let within = |v: f64, least: f64, most: f64| v > least - 0.5 && v < most + 0.5;
        let rounded = (fw / ratio - fh).abs().min((fh * ratio - fw).abs()) <= 1.0;
        if rounded && within(fw, min_w, max_w) && within(fh, min_h, max_h) {
            (fw, fh)
        } else {
            let follows_width = match start {
                Some([_, _, s_w, s_h]) => (fw - s_w).abs() >= (fh - s_h).abs() * ratio,
                None => fw <= fh * ratio,
            };
            let width = clamp_side(
                if follows_width { fw } else { fh * ratio },
                min_w.max(min_h * ratio),
                max_w.min(max_h * ratio),
            );
            (width.round(), (width / ratio).round())
        }
    } else {
        (clamp_side(fw, min_w, max_w), clamp_side(fh, min_h, max_h))
    };
    let [sx, sy, stw, sth] = start.unwrap_or(frame);
    let leads = |first: f64, last: f64| first.abs() - last.abs() > 0.1;
    let holds_right = leads(fx - sx, (fx + fw) - (sx + stw));
    let holds_bottom = leads(fy - sy, (fy + fh) - (sy + sth));
    [
        if holds_right { fx + fw - sw } else { fx },
        if holds_bottom { fy + fh - sh } else { fy },
        sw,
        sh,
    ]
}

fn standardize_share(path: &str) -> Option<String> {
    if !path.starts_with("//") {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/').filter(|part| !part.is_empty() && *part != ".") {
        if part != ".." {
            parts.push(part);
        } else if parts.len() > 2 {
            parts.pop();
        }
    }
    Some(format!("//{}", parts.join("/")))
}

fn resolve_share(path: &str, target: &str, network: &str) -> String {
    let prefix = format!("{network}/");
    if target.starts_with(&prefix) && !path.starts_with(&prefix) {
        return format!("/{}", &target[network.len()..]);
    }
    if target.starts_with('/') {
        path.to_owned()
    } else {
        target.to_owned()
    }
}

fn spoken_headings<'a>(
    labels: &[&'a str],
    candidates: &[(usize, i64, &'a str)],
) -> Vec<(i64, String)> {
    let mut uses: HashMap<&'a str, usize> = HashMap::new();
    for &label in labels {
        if !label.is_empty() {
            *uses.entry(label).or_insert(0) += 1;
        }
    }
    let mut out = Vec::new();
    for &(index, control, title) in candidates {
        let Some(&label) = labels.get(index) else { continue };
        if uses.get(label).copied().unwrap_or(0) > 1 && !title.is_empty() {
            let heading = if title == title.to_uppercase() {
                loom_strings::capitalized(title).into_owned()
            } else {
                title.to_owned()
            };
            out.push((control, heading));
        }
    }
    out
}

fn node_covers(node: &[Input<'_>]) -> Option<Option<bool>> {
    let [
        Input::Bool(hidden),
        opacity,
        corner_radius,
        Input::Bool(has_corners),
        Input::Bool(has_mask),
        rotation,
        scale,
        bg_alpha,
        material,
        ..,
    ] = *node
    else {
        return None;
    };
    if hidden
        || number(opacity)? < 1.0
        || number(corner_radius)? > 0.0
        || has_corners
        || has_mask
        || number(rotation)? != 0.0
        || number(scale)? != 1.0
    {
        return Some(None);
    }
    if number(bg_alpha)? >= 1.0 {
        return Some(Some(true));
    }
    if matches!(material, Input::Text("ultraDark")) {
        return Some(Some(true));
    }
    Some(Some(false))
}

fn rect_contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    if outer[2] < 0.0 || outer[3] < 0.0 || inner[2] < 0.0 || inner[3] < 0.0 {
        return false;
    }
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

fn rect_intersection(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    (x1 >= x0 && y1 >= y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

fn rect_is_empty(r: [f64; 4]) -> bool {
    r[2] <= 0.0 || r[3] <= 0.0
}

fn rect_intersects(a: [f64; 4], b: [f64; 4]) -> bool {
    !rect_is_empty(a)
        && !rect_is_empty(b)
        && a[0] < b[0] + b[2]
        && b[0] < a[0] + a[2]
        && a[1] < b[1] + b[3]
        && b[1] < a[1] + a[3]
}

fn whole_coord(v: f64) -> i64 {
    if v.is_finite() { v.clamp(-1_000_000.0, 1_000_000.0) as i64 } else { 0 }
}

const PLAIN_CAPTURE_KEYS: &[&str] = &[
    "bounds", "position", "anchorPoint", "zPosition", "transform", "sublayerTransform",
    "contentsGravity", "contentsRect", "contentsCenter", "contentsScale", "magnificationFilter",
    "minificationFilter", "backgroundColor", "borderColor", "borderWidth", "cornerRadius",
    "maskedCorners", "masksToBounds", "opacity", "hidden", "doubleSided", "geometryFlipped",
    "shadowColor", "shadowOpacity", "shadowOffset", "shadowRadius", "shadowPath",
    "allowsGroupOpacity", "shouldRasterize", "rasterizationScale",
];

const SHAPE_CAPTURE_KEYS: &[&str] = &[
    "path", "fillColor", "fillRule", "strokeColor", "lineWidth", "lineCap", "lineJoin",
    "miterLimit", "strokeStart", "strokeEnd", "lineDashPattern", "lineDashPhase",
];

const GRADIENT_CAPTURE_KEYS: &[&str] = &["colors", "locations", "startPoint", "endPoint", "type"];

fn capture_keys(kind: u8, include_corner_curve: bool) -> Option<Vec<&'static str>> {
    let mut keys = match kind {
        0 => PLAIN_CAPTURE_KEYS.to_vec(),
        1 => PLAIN_CAPTURE_KEYS.to_vec(),
        2 => PLAIN_CAPTURE_KEYS.to_vec(),
        3 => return Some(SHAPE_CAPTURE_KEYS.to_vec()),
        4 => return Some(GRADIENT_CAPTURE_KEYS.to_vec()),
        _ => return None,
    };
    if include_corner_curve {
        keys.push("cornerCurve");
    }
    match kind {
        1 => keys.extend_from_slice(SHAPE_CAPTURE_KEYS),
        2 => keys.extend_from_slice(GRADIENT_CAPTURE_KEYS),
        _ => {}
    }
    Some(keys)
}

fn exact_pixel_side(side: f64, scale: f64) -> i64 {
    let v = (side * scale).ceil();
    if v.is_finite() && v >= (i64::MIN as f64) && v < -(i64::MIN as f64) {
        v as i64
    } else {
        0
    }
}

fn capture_excludes(
    is_hidden: bool,
    is_skipped: bool,
    is_ancestor: bool,
    bounds: [f64; 4],
    masks_to_bounds: bool,
    has_sublayers: bool,
    local_clip: Option<[f64; 4]>,
) -> bool {
    if is_hidden || is_skipped {
        return true;
    }
    let Some(clip) = local_clip else { return false };
    if is_ancestor {
        return false;
    }
    let expanded = [bounds[0] - 64.0, bounds[1] - 64.0, bounds[2] + 128.0, bounds[3] + 128.0];
    let outside = !rect_intersects(expanded, clip);
    outside && (masks_to_bounds || !has_sublayers)
}

const THEME_FONT_STYLES: &[(&str, f64, &str)] = &[
    ("largeTitle", 26.0, "bold"),
    ("title", 20.0, "semibold"),
    ("title2", 17.0, "semibold"),
    ("headline", 15.0, "semibold"),
    ("body", 13.0, "regular"),
    ("callout", 12.0, "regular"),
    ("subheadline", 12.0, "regular"),
    ("caption", 11.0, "regular"),
    ("footnote", 10.0, "regular"),
];

fn theme_font_style<'a>(
    spec_style: Option<&str>,
    spec_size: Option<f64>,
    spec_weight: Option<&'a str>,
    styles: &[(&str, f64, &'a str)],
) -> (f64, &'a str) {
    let wanted = spec_style.unwrap_or("body");
    let base = styles
        .iter()
        .find(|&&(k, _, _)| k == wanted)
        .or_else(|| styles.iter().find(|&&(k, _, _)| k == "body"))
        .map(|&(_, s, w)| (s, w))
        .unwrap_or((13.0, "regular"));
    let size = spec_size.unwrap_or(base.0).min(200.0).max(1.0);
    (size, spec_weight.unwrap_or(base.1))
}

fn theme_font_source(digits: bool, monospaced: bool, design_name: Option<&str>) -> u8 {
    if digits {
        0
    } else if monospaced {
        1
    } else if design_name == Some("app") {
        2
    } else {
        3
    }
}

fn theme_font_native<'a>(
    style: Option<&str>,
    digits: bool,
    monospaced: bool,
    design_name: Option<&str>,
    feature_set: i64,
    weight: Option<&str>,
    size: Option<f64>,
    fonts: &[(&'a str, f64)],
) -> Option<&'a str> {
    let style = style?;
    if digits || monospaced || design_name.is_some() || feature_set != 0 {
        return None;
    }
    if let Some(weight) = weight {
        let variant_key = format!("{style}.{weight}");
        if let Some(&(k, s)) = fonts.iter().find(|&&(k, _)| k == variant_key)
            && size.is_none_or(|wanted| wanted == s)
        {
            return Some(k);
        }
    }
    let &(k, s) = fonts.iter().find(|&&(k, _)| k == style)?;
    size.is_none_or(|wanted| wanted == s).then_some(k)
}

fn theme_font_face_name(family: &str, styles: &[(bool, &str)], italic: bool) -> String {
    let face = styles.iter().rev().find(|&&(ok, _)| ok).map_or("Regular", |&(_, name)| name);
    let suffix = if italic {
        if face == "Regular" { "Italic".to_owned() } else { format!("{face}Italic") }
    } else {
        face.to_owned()
    };
    if suffix.is_empty() { family.to_owned() } else { format!("{family}-{suffix}") }
}

fn optional_text<'a>(value: Input<'a>) -> Option<Option<&'a str>> {
    match value {
        Input::Null => Some(None),
        Input::Text(s) => Some(Some(s)),
        _ => None,
    }
}

fn optional_number(value: Input<'_>) -> Option<Option<f64>> {
    match value {
        Input::Null => Some(None),
        other => Some(Some(number(other)?)),
    }
}

fn element_reach(
    bounds: [f64; 4],
    whole: [f64; 4],
    own_hidden: bool,
    disabled: bool,
    responds: bool,
    outside_advice: &str,
    clipped_advice: &str,
    ancestors: &[(&str, bool, bool, bool, [f64; 4])],
) -> (Option<[f64; 4]>, u8, String, Option<String>, Option<String>) {
    let mut visible = if own_hidden { None } else { rect_intersection(whole, bounds) };
    if visible.is_some() {
        for &(_, hidden, clips, _, frame) in ancestors {
            if hidden {
                visible = None;
                break;
            }
            if clips {
                visible = visible.and_then(|v| rect_intersection(v, frame));
            }
        }
    }
    let is_visible = visible.is_some_and(|r| !rect_is_empty(r));
    let (obstacle_kind, obstacle_detail) = if is_visible {
        (0u8, String::new())
    } else if own_hidden {
        (1, String::new())
    } else if let Some(&(id, _, _, _, _)) = ancestors.iter().find(|&&(_, hidden, _, _, _)| hidden) {
        (1, if id.is_empty() { "a view".to_owned() } else { format!("#{id}") })
    } else if rect_is_empty(whole) {
        (2, String::new())
    } else if rect_intersection(whole, bounds).is_none_or(rect_is_empty) {
        (3, String::new())
    } else if let Some(&(id, _, _, is_scroll, _)) = ancestors
        .iter()
        .find(|&&(_, _, clips, _, frame)| clips && rect_intersection(whole, frame).is_none_or(rect_is_empty))
    {
        let fallback = if is_scroll { "its scroll view" } else { "a clipping view around it" };
        (4, if id.is_empty() { fallback.to_owned() } else { format!("#{id}") })
    } else {
        (5, String::new())
    };
    let place = format!(
        "x {}, y {}, {}×{}",
        whole_coord(whole[0]),
        whole_coord(whole[1]),
        whole_coord(whole[2]),
        whole_coord(whole[3]),
    );
    let hidden_reason = match obstacle_kind {
        0 => None,
        1 => Some(if obstacle_detail.is_empty() {
            "it is hidden or fully transparent".to_owned()
        } else {
            format!("{obstacle_detail} around it is hidden or fully transparent")
        }),
        2 => Some(format!("it has no size ({place})")),
        3 => Some(format!(
            "it is outside the {}×{} viewport ({place}); {outside_advice}",
            whole_coord(bounds[2]),
            whole_coord(bounds[3]),
        )),
        4 => Some(format!("it is clipped by {obstacle_detail} ({place}); {clipped_advice}")),
        _ => Some(format!("it is not visible ({place})")),
    };
    let tap_problem = if let Some(ref reason) = hidden_reason {
        Some(reason.clone())
    } else if !disabled && !responds {
        Some("it does not respond to taps; give it .onTap { … }, or tap the Button, Toggle or other control itself".to_owned())
    } else {
        None
    };
    (visible, obstacle_kind, obstacle_detail, hidden_reason, tap_problem)
}

fn tree_hides(area: [f64; 4], node: Input<'_>) -> Option<bool> {
    if area[2] <= 0.0 || area[3] <= 0.0 {
        return Some(false);
    }
    let items = list(node)?;
    if items.len() != 14 {
        return None;
    }
    let Some(covers) = node_covers(items)? else {
        return Some(false);
    };
    let frame = [
        number(items[9])? - 0.5,
        number(items[10])? - 0.5,
        number(items[11])? + 1.0,
        number(items[12])? + 1.0,
    ];
    if !rect_contains(frame, area) {
        return Some(false);
    }
    if covers {
        return Some(true);
    }
    for &child in list(items[13])? {
        if tree_hides(area, child)? {
            return Some(true);
        }
    }
    Some(false)
}

pub(super) fn dispatch(args: &[Input<'_>]) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    match *args {
        [
            Input::Text("windowLimits"),
            min_w,
            min_h,
            max_w,
            max_h,
            ratio_w,
            ratio_h,
            fx,
            fy,
            fw,
            fh,
            ref rest @ ..,
        ] => {
            let start = match *rest {
                [Input::Null] => None,
                [sx, sy, sw, sh] => Some([number(sx)?, number(sy)?, number(sw)?, number(sh)?]),
                _ => return None,
            };
            let settled = settled_window_frame(
                number(min_w)?,
                number(min_h)?,
                number(max_w)?,
                number(max_h)?,
                number(ratio_w)?,
                number(ratio_h)?,
                [number(fx)?, number(fy)?, number(fw)?, number(fh)?],
                start,
            );
            w.floats(&settled)?;
        }
        [Input::Text("windowsShare"), Input::Text("standardize"), Input::Text(path)] => {
            match standardize_share(path) {
                Some(result) => {
                    w.byte(1)?;
                    w.string(&result)?;
                }
                None => w.byte(0)?,
            }
        }
        [
            Input::Text("windowsShare"),
            Input::Text("resolve"),
            Input::Text(path),
            Input::Text(target),
            Input::Text(network),
        ] => {
            w.string(&resolve_share(path, target, network))?;
        }
        [Input::Text("codeCells"), count, width, height] => {
            let count: i64 = integer(count)?;
            let n = count as f64;
            let total = n * 40.0 + (n - 1.0).max(0.0) * 8.0 + 20.0;
            let ox = ((number(width)? - total) / 2.0).round() + 10.0;
            let oy = ((number(height)? - 40.0) / 2.0).round();
            w.floats(&[ox, oy])?;
        }
        [Input::Text("codeCellAt"), count, ox, oy, px, py] => {
            let count: i64 = integer(count)?;
            let (ox, oy, px, py) = (number(ox)?, number(oy)?, number(px)?, number(py)?);
            let found = if count > 0 && py >= oy && py < oy + 40.0 {
                (0..count).find(|&i| {
                    let x0 = ox + (i as f64) * 48.0;
                    px >= x0 && px < x0 + 40.0
                })
            } else {
                None
            };
            match found {
                Some(index) => {
                    w.byte(1)?;
                    w.u32(index as u32)?;
                }
                None => w.byte(0)?,
            }
        }
        [Input::Text("codeDigits"), Input::Text(value)] => {
            let digits = decimal_digits(value);
            w.count(digits.len())?;
            w.put(&digits)?;
        }
        [Input::Text("codeSanitize"), Input::Text(value), limit] => {
            let limit = integer::<i64>(limit)?.max(0) as usize;
            let clean: String = decimal_digits(value)
                .into_iter()
                .take(limit)
                .map(|d| (b'0' + d) as char)
                .collect();
            w.string(&clean)?;
        }
        [
            Input::Text("spokenHeadings"),
            Input::List(raw_labels),
            Input::List(raw_candidates),
        ] => {
            let labels: Option<Vec<&str>> = raw_labels.iter().copied().map(text).collect();
            let labels = labels?;
            let mut candidates = Vec::with_capacity(raw_candidates.len());
            for &entry in raw_candidates {
                let &[idx, control, title] = list(entry)? else { return None };
                candidates.push((integer::<usize>(idx)?, integer::<i64>(control)?, text(title)?));
            }
            let headings = spoken_headings(&labels, &candidates);
            w.count(headings.len())?;
            for (control, heading) in headings {
                w.u64(control as u64)?;
                w.string(&heading)?;
            }
        }
        [Input::Text("windowCoverNode"), ref rest @ ..] => {
            match node_covers(rest)? {
                None => w.byte(0)?,
                Some(false) => w.byte(1)?,
                Some(true) => w.byte(2)?,
            }
        }
        [Input::Text("windowCover"), ax, ay, aw, ah, root] => {
            let hides = tree_hides([number(ax)?, number(ay)?, number(aw)?, number(ah)?], root)?;
            w.byte(u8::from(hides))?;
        }
        [Input::Text("mediaSource"), Input::Text(raw)] => {
            let Some(source) = MediaSource::read(raw) else {
                w.byte(0)?;
                return Some(w.0);
            };
            w.byte(1)?;
            w.string(source.kind())?;
            w.string(source.name())?;
            let bits = u8::from(source.is_data())
                | (u8::from(source.has("loop")) << 1)
                | (u8::from(source.has("once")) << 2)
                | (u8::from(source.has("still")) << 3)
                | (u8::from(source.has("last")) << 4)
                | (u8::from(!source.has("paused")) << 5)
                | (u8::from(!source.has("manual")) << 6);
            w.byte(bits)?;
            w.count(source.flags().len())?;
            for &flag in source.flags() {
                w.string(flag)?;
            }
            match source.from() {
                Some(v) => {
                    w.byte(1)?;
                    w.u64(v as u64)?;
                }
                None => w.byte(0)?,
            }
            match source.to() {
                Some(v) => {
                    w.byte(1)?;
                    w.u64(v as u64)?;
                }
                None => w.byte(0)?,
            }
            match source.replay() {
                Some(v) => {
                    w.byte(1)?;
                    w.string(v)?;
                }
                None => w.byte(0)?,
            }
            w.count(source.triggers().len())?;
            for &frame in source.triggers() {
                w.u64(frame as u64)?;
            }
        }
        [
            Input::Text("elementReach"),
            bx, by, bw, bh,
            ex, ey, ew, eh,
            Input::Bool(own_hidden),
            Input::Bool(disabled),
            Input::Bool(responds),
            Input::Text(outside_advice),
            Input::Text(clipped_advice),
            Input::List(raw_ancestors),
        ] => {
            let mut ancestors = Vec::with_capacity(raw_ancestors.len());
            for &entry in raw_ancestors {
                let &[Input::Text(id), Input::Bool(hidden), Input::Bool(clips), Input::Bool(is_scroll), fx, fy, fw, fh] = list(entry)? else {
                    return None;
                };
                ancestors.push((id, hidden, clips, is_scroll, [number(fx)?, number(fy)?, number(fw)?, number(fh)?]));
            }
            let (visible, obs_kind, obs_detail, hidden_reason, tap_problem) = element_reach(
                [number(bx)?, number(by)?, number(bw)?, number(bh)?],
                [number(ex)?, number(ey)?, number(ew)?, number(eh)?],
                own_hidden,
                disabled,
                responds,
                outside_advice,
                clipped_advice,
                &ancestors,
            );
            match visible {
                Some(r) => {
                    w.byte(1)?;
                    w.floats(&r)?;
                }
                None => w.byte(0)?,
            }
            w.byte(obs_kind)?;
            w.string(&obs_detail)?;
            match hidden_reason {
                Some(s) => {
                    w.byte(1)?;
                    w.string(&s)?;
                }
                None => w.byte(0)?,
            }
            match tap_problem {
                Some(s) => {
                    w.byte(1)?;
                    w.string(&s)?;
                }
                None => w.byte(0)?,
            }
        }
        [Input::Text("captureKeys"), kind, Input::Bool(include_corner_curve)] => {
            let keys = capture_keys(integer(kind)?, include_corner_curve)?;
            w.count(keys.len())?;
            for key in keys {
                w.string(key)?;
            }
        }
        [Input::Text("captureCanvas"), Input::Text("pixelSize"), width, height, scale] => {
            let scale = number(scale)?;
            w.u64(exact_pixel_side(number(width)?, scale) as u64)?;
            w.u64(exact_pixel_side(number(height)?, scale) as u64)?;
        }
        [Input::Text("captureCanvas"), Input::Text("holderFrame"), pw, ph, scale] => {
            let scale = number(scale)?;
            w.floats(&[0.0, 0.0, (integer::<i64>(pw)? as f64) / scale, (integer::<i64>(ph)? as f64) / scale])?;
        }
        [
            Input::Text("captureTraversal"),
            Input::Text("stop"),
            Input::Bool(reached),
            Input::Bool(is_stop),
        ] => {
            let stop = reached || is_stop;
            w.byte(u8::from(stop))?;
        }
        [
            Input::Text("captureTraversal"),
            Input::Text("excludes"),
            Input::Bool(is_hidden),
            Input::Bool(is_skipped),
            Input::Bool(is_ancestor),
            bx, by, bw, bh,
            Input::Bool(masks_to_bounds),
            Input::Bool(has_sublayers),
            ref clip @ ..,
        ] => {
            let local_clip = match *clip {
                [Input::Null] => None,
                [cx, cy, cw, ch] => Some([number(cx)?, number(cy)?, number(cw)?, number(ch)?]),
                _ => return None,
            };
            let skip = capture_excludes(
                is_hidden,
                is_skipped,
                is_ancestor,
                [number(bx)?, number(by)?, number(bw)?, number(bh)?],
                masks_to_bounds,
                has_sublayers,
                local_clip,
            );
            w.byte(u8::from(skip))?;
        }
        [Input::Text("themeFonts"), Input::Text("styles")] => {
            w.count(THEME_FONT_STYLES.len())?;
            for &(name, size, weight) in THEME_FONT_STYLES {
                w.string(name)?;
                w.floats(&[size])?;
                w.string(weight)?;
            }
        }
        [Input::Text("themeFonts"), Input::Text("style"), style, size, weight, Input::List(raw_styles)] => {
            let mut styles = Vec::with_capacity(raw_styles.len());
            for &entry in raw_styles {
                let &[Input::Text(name), sz, Input::Text(wt)] = list(entry)? else { return None };
                styles.push((name, number(sz)?, wt));
            }
            let (out_size, out_weight) = theme_font_style(optional_text(style)?, optional_number(size)?, optional_text(weight)?, &styles);
            w.floats(&[out_size])?;
            w.string(out_weight)?;
        }
        [Input::Text("themeFonts"), Input::Text("source"), Input::Bool(digits), Input::Bool(monospaced), design] => {
            w.byte(theme_font_source(digits, monospaced, optional_text(design)?))?;
        }
        [Input::Text("themeFonts"), Input::Text("design"), design] => {
            match optional_text(design)?.filter(|&d| d != "app") {
                Some(d) => {
                    w.byte(1)?;
                    w.string(d)?;
                }
                None => w.byte(0)?,
            }
        }
        [
            Input::Text("themeFonts"),
            Input::Text("native"),
            style,
            Input::Bool(digits),
            Input::Bool(monospaced),
            design,
            features,
            weight,
            size,
            Input::List(raw_fonts),
        ] => {
            let mut fonts = Vec::with_capacity(raw_fonts.len());
            for &entry in raw_fonts {
                let &[Input::Text(k), sz] = list(entry)? else { return None };
                fonts.push((k, number(sz)?));
            }
            match theme_font_native(
                optional_text(style)?,
                digits,
                monospaced,
                optional_text(design)?,
                integer(features)?,
                optional_text(weight)?,
                optional_number(size)?,
                &fonts,
            ) {
                Some(key) => {
                    w.byte(1)?;
                    w.string(key)?;
                }
                None => w.byte(0)?,
            }
        }
        [Input::Text("themeFonts"), Input::Text("isFixedPitch"), Input::Text(name)] => {
            let low = name.to_lowercase();
            let fixed = ["mono", "menlo", "courier"].iter().any(|needle| low.contains(needle));
            w.byte(u8::from(fixed))?;
        }
        [Input::Text("themeFonts"), Input::Text("faceName"), Input::Text(family), Input::List(raw_styles), Input::Bool(italic)] => {
            let mut styles = Vec::with_capacity(raw_styles.len());
            for &entry in raw_styles {
                let &[Input::Bool(ok), Input::Text(name)] = list(entry)? else { return None };
                styles.push((ok, name));
            }
            w.string(&theme_font_face_name(family, &styles, italic))?;
        }
        _ => return None,
    }
    Some(w.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(
        min: [f64; 2],
        max: [f64; 2],
        ratio: [f64; 2],
        frame: [f64; 4],
        start: Option<[f64; 4]>,
    ) -> [f64; 4] {
        let mut args = vec![
            Input::Text("windowLimits"),
            Input::Double(min[0]),
            Input::Double(min[1]),
            Input::Double(max[0]),
            Input::Double(max[1]),
            Input::Double(ratio[0]),
            Input::Double(ratio[1]),
            Input::Double(frame[0]),
            Input::Double(frame[1]),
            Input::Double(frame[2]),
            Input::Double(frame[3]),
        ];
        match start {
            None => args.push(Input::Null),
            Some(s) => args.extend(s.map(Input::Double)),
        }
        let out = dispatch(&args).unwrap();
        let nums: Vec<f64> = out.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
        [nums[0], nums[1], nums[2], nums[3]]
    }

    #[test]
    fn window_limits_each_side_stays_between_its_limits() {
        let start = Some([100.0, 50.0, 300.0, 200.0]);
        let inf = [f64::INFINITY, f64::INFINITY];
        for frame in [[0.0, 0.0, 5000.0, 1.0], [100.0, 50.0, 1.0, 4000.0]] {
            assert_eq!(settle([0.0, 0.0], inf, [0.0, 0.0], frame, start), frame);
        }
        for (given, expected) in [
            ([100.0, 50.0, 120.0, 1200.0], [100.0, 50.0, 250.0, 900.0]),
            ([100.0, 50.0, 1200.0, 90.0], [100.0, 50.0, 1000.0, 200.0]),
            ([100.0, 50.0, 300.0, 200.0], [100.0, 50.0, 300.0, 200.0]),
        ] {
            assert_eq!(settle([250.0, 200.0], [1000.0, 900.0], [0.0, 0.0], given, start), expected);
        }
    }

    #[test]
    fn window_limits_unpulled_edge_stays_and_proportions_follow_dominant_side() {
        let start = Some([100.0, 50.0, 300.0, 200.0]);
        let inf = [f64::INFINITY, f64::INFINITY];
        for (given, expected) in [
            ([300.0, 50.0, 100.0, 200.0], [150.0, 50.0, 250.0, 200.0]),
            ([100.0, 200.0, 300.0, 50.0], [100.0, 100.0, 300.0, 150.0]),
            ([20.0, 90.0, 100.0, 50.0], [20.0, 90.0, 250.0, 150.0]),
        ] {
            assert_eq!(settle([250.0, 150.0], inf, [0.0, 0.0], given, start), expected);
        }
        let s16 = Some([0.0, 0.0, 320.0, 180.0]);
        for (given, expected) in [
            ([0.0, 0.0, 640.0, 180.0], [0.0, 0.0, 640.0, 360.0]),
            ([0.0, 0.0, 320.0, 90.0], [0.0, 0.0, 160.0, 90.0]),
            ([0.0, 0.0, 640.0, 200.0], [0.0, 0.0, 640.0, 360.0]),
        ] {
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], given, s16), expected);
        }
        let s2 = Some([0.0, 0.0, 300.0, 150.0]);
        for (given, expected) in [
            ([0.0, 0.0, 700.0, 200.0], [0.0, 0.0, 400.0, 200.0]),
            ([0.0, 0.0, 60.0, 100.0], [0.0, 0.0, 200.0, 100.0]),
        ] {
            assert_eq!(settle([100.0, 100.0], [400.0, 400.0], [2.0, 1.0], given, s2), expected);
        }
    }

    #[test]
    fn window_limits_opposite_corner_scales_rounding_bounds_and_idempotence() {
        let inf = [f64::INFINITY, f64::INFINITY];
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let side = |pixels: i32| f64::from(pixels as f32 / scale);
            for place in (101..900).step_by(37) {
                let start = [side(place), side(place + 13), side(640), side(360)];
                let (right, bottom) = (place + 640, place + 373);
                for (dx, dy) in [(-80, -3), (-7, -60), (90, 11), (33, 70), (-200, -190), (1, -90), (-1, 90)] {
                    let (left, top) = (place + dx, place + 13 + dy);
                    let pulled = settle([160.0, 90.0], [1280.0, 1280.0], [16.0, 9.0], [side(left), side(top), side(right - left), side(bottom - top)], Some(start));
                    assert!(((pulled[0] + pulled[2]) - (start[0] + start[2])).abs() <= 0.01);
                    assert!(((pulled[1] + pulled[3]) - (start[1] + start[3])).abs() <= 0.01);
                    let other = settle([160.0, 90.0], [1280.0, 1280.0], [16.0, 9.0], [start[0], start[1], side(640 + dx), side(360 + dy)], Some(start));
                    assert_eq!([other[0], other[1]], [start[0], start[1]]);
                }
            }
        }
        for (given, expected) in [
            ([960.0, 0.0, 960.0, 1040.0], [960.0, 0.0, 960.0, 540.0]),
            ([0.0, 520.0, 1920.0, 520.0], [0.0, 520.0, 924.0, 520.0]),
            ([5.0, 5.0, 100.0, 700.0], [5.0, 5.0, 160.0, 90.0]),
        ] {
            assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], given, None), expected);
        }
        let ratio = 16.0 / 9.0;
        let start = [100.0, 50.0, 300.0, 200.0];
        for width in 162..=1280 {
            let height = (f64::from(width) / ratio).floor();
            for (w, h) in [(f64::from(width), height), ((height * ratio).floor(), height)] {
                if w >= 160.0 && h >= 90.0 {
                    let frame = [100.0, 50.0, w, h];
                    assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], frame, None), frame);
                    assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], frame, Some(start)), frame);
                }
            }
        }
        for s in [None, Some([0.0, 0.0, 300.0, 200.0])] {
            for (w, h) in [(160.0, 89.0), (159.0, 90.0), (159.0, 89.0)] {
                assert_eq!(settle([160.0, 90.0], [480.0, 480.0], [16.0, 9.0], [0.0, 0.0, w, h], s), [0.0, 0.0, 160.0, 90.0]);
            }
        }
        assert_eq!(settle([160.0, 90.0], [480.0, 480.0], [16.0, 9.0], [0.0, 0.0, 481.0, 270.0], None), [0.0, 0.0, 480.0, 270.0]);
        let s320 = Some([0.0, 0.0, 320.0, 180.0]);
        for width in 100..=700 {
            let once = settle([0.0, 0.0], inf, [16.0, 9.0], [0.0, 0.0, f64::from(width), 180.0], s320);
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], once, s320), once);
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], once, Some(once)), once);
        }
    }

    #[test]
    fn windows_share_standardizes_dots_and_resolves_server_paths() {
        for (path, expected) in [
            ("//server/share/Loom/pages/../parts.loom", "//server/share/Loom/parts.loom"),
            ("//server/share/./Loom//parts.loom", "//server/share/Loom/parts.loom"),
            ("//server/share/Loom/../../../parts.loom", "//server/share/parts.loom"),
            ("//wsl.localhost/Ubuntu/home/ada/a.loom", "//wsl.localhost/Ubuntu/home/ada/a.loom"),
        ] {
            assert_eq!(standardize_share(path).as_deref(), Some(expected));
        }
        for path in ["C:/Loom/../a.loom", "/Loom/a.loom", "a.loom", ""] {
            assert_eq!(standardize_share(path), None);
        }
        for (path, target, expected) in [
            ("//server/share/a.loom", "C:/work/UNC/server/share/a.loom", "//server/share/a.loom"),
            ("Z:/a.loom", "C:/work/UNC/server/share/a.loom", "//server/share/a.loom"),
            ("//server/share/new.loom", "/server/share/new.loom", "//server/share/new.loom"),
            ("C:/link/a.loom", "C:/Loom/a.loom", "C:/Loom/a.loom"),
            ("C:/work/UNC/Loom/a.loom", "C:/work/UNC/Loom/a.loom", "C:/work/UNC/Loom/a.loom"),
        ] {
            assert_eq!(resolve_share(path, target, "C:/work/UNC"), expected);
        }
    }

    #[test]
    fn code_entry_cells_center_hit_test_and_filter_decimal_digits() {
        let origin = dispatch(&[Input::Text("codeCells"), Input::Int(5), Input::Double(300.0), Input::Double(61.0)]).unwrap();
        let ox = f64::from_le_bytes(origin[0..8].try_into().unwrap());
        let oy = f64::from_le_bytes(origin[8..16].try_into().unwrap());
        assert_eq!((ox, oy), (34.0, 11.0));
        assert_eq!(ox + 4.0 * 48.0, 226.0);
        let one = dispatch(&[Input::Text("codeCells"), Input::Int(1), Input::Double(60.0), Input::Double(40.0)]).unwrap();
        assert_eq!(f64::from_le_bytes(one[0..8].try_into().unwrap()), 10.0);
        assert_eq!(f64::from_le_bytes(one[8..16].try_into().unwrap()), 0.0);
        let hit = |count, x0, y0, px, py| -> Option<u32> {
            let out = dispatch(&[Input::Text("codeCellAt"), Input::Int(count), Input::Double(x0), Input::Double(y0), Input::Double(px), Input::Double(py)]).unwrap();
            (out[0] == 1).then(|| u32::from_le_bytes(out[1..5].try_into().unwrap()))
        };
        assert_eq!(hit(5, ox, oy, 34.0, 11.0), Some(0));
        assert_eq!(hit(5, ox, oy, 74.0, 11.0), None);
        assert_eq!(hit(5, ox, oy, 265.0, 50.0), Some(4));
        assert_eq!(hit(5, ox, oy, 34.0, 51.0), None);
        assert_eq!(hit(0, 10.0, 0.0, 30.0, 20.0), None);
        assert_eq!(decimal_digits("+7 (9٣)-x"), vec![7, 9, 3]);
        assert_eq!(decimal_digits("十1百2万3"), vec![1, 2, 3]);
        assert_eq!(decimal_digits("⑩Ⅻ²①4"), vec![4]);
        assert_eq!(decimal_digits("１٢۳४5"), vec![1, 2, 3, 4, 5]);
        let sanitized = dispatch(&[Input::Text("codeSanitize"), Input::Text("a1b2c3d4e5"), Input::Int(4)]).unwrap();
        assert_eq!(&sanitized[4..], b"1234");
    }

    #[test]
    fn spoken_headings_pair_repeated_controls_and_title_case_capitals() {
        assert_eq!(
            spoken_headings(&["Edit", "Edit", "Done"], &[(0, 1, "Sound"), (1, 3, "Photos"), (2, 5, "Finish")]),
            vec![(1, "Sound".into()), (3, "Photos".into())]
        );
        assert_eq!(spoken_headings(&["Edit", "Edit"], &[(0, 1, "Sound")]), vec![(1, "Sound".into())]);
        assert_eq!(spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, "Sound")]), vec![(1, "Sound".into())]);
        assert_eq!(spoken_headings(&["Edit", "Edit"], &[]), vec![]);
        assert_eq!(
            spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, "SOUND AND HAPTICS"), (1, 3, "macOS 15"), (2, 5, "2")]),
            vec![(1, "Sound And Haptics".into()), (3, "macOS 15".into()), (5, "2".into())]
        );
        assert_eq!(spoken_headings(&["", ""], &[(0, 1, "Sound"), (1, 3, "Photos")]), vec![]);
        assert_eq!(spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, ""), (2, 5, "Photos")]), vec![(5, "Photos".into())]);
    }

    #[test]
    fn window_cover_only_hides_when_opaque_unclipped_and_covering_area() {
        let area = [0.0, 0.0, 300.0, 200.0];
        fn leaf<'a>(hidden: bool, opacity: f64, radius: f64, rot: f64, scale: f64, bg_alpha: f64, mat: &'a str, frame: [f64; 4]) -> Vec<Input<'a>> {
            vec![
                Input::Bool(hidden), Input::Double(opacity), Input::Double(radius),
                Input::Bool(false), Input::Bool(false), Input::Double(rot), Input::Double(scale),
                Input::Double(bg_alpha), Input::Text(mat),
                Input::Double(frame[0]), Input::Double(frame[1]), Input::Double(frame[2]), Input::Double(frame[3]),
                Input::List(&[]),
            ]
        }
        for (bg_alpha, mat) in [(1.0, ""), (0.0, "ultraDark")] {
            let solid = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, area);
            assert_eq!(tree_hides(area, Input::List(&solid)), Some(true));
            let child = [Input::List(&solid)];
            let wrap = [
                Input::Bool(false), Input::Double(1.0), Input::Double(0.0), Input::Bool(false), Input::Bool(false),
                Input::Double(0.0), Input::Double(1.0), Input::Double(0.0), Input::Text(""),
                Input::Double(0.0), Input::Double(0.0), Input::Double(300.0), Input::Double(200.0), Input::List(&child),
            ];
            assert_eq!(tree_hides(area, Input::List(&wrap)), Some(true));
            for (h, op, rad, rot, sc) in [
                (false, 0.99, 0.0, 0.0, 1.0),
                (false, 1.0, 20.0, 0.0, 1.0),
                (true, 1.0, 0.0, 0.0, 1.0),
                (false, 1.0, 0.0, 0.0, 0.9),
                (false, 1.0, 0.0, 3.0, 1.0),
            ] {
                let open = leaf(h, op, rad, rot, sc, bg_alpha, mat, area);
                assert_eq!(tree_hides(area, Input::List(&open)), Some(false));
                let wrap_open = [
                    Input::Bool(h), Input::Double(op), Input::Double(rad), Input::Bool(false), Input::Bool(false),
                    Input::Double(rot), Input::Double(sc), Input::Double(0.0), Input::Text(""),
                    Input::Double(0.0), Input::Double(0.0), Input::Double(300.0), Input::Double(200.0), Input::List(&child),
                ];
                assert_eq!(tree_hides(area, Input::List(&wrap_open)), Some(false));
            }
            let half = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, [0.0, 0.0, 300.0, 100.0]);
            assert_eq!(tree_hides(area, Input::List(&half)), Some(false));
        }
        for (bg_alpha, mat) in [(0.0, ""), (0.5, ""), (0.0, "window"), (0.0, "light"), (0.0, "dark")] {
            let open = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, area);
            assert_eq!(tree_hides(area, Input::List(&open)), Some(false));
        }
    }

    #[test]
    fn element_reach_reports_visibility_obstacles_hidden_reasons_and_tap_problems() {
        let bounds = [0.0, 0.0, 300.0, 200.0];
        let (v, o, _, r, _) = element_reach(bounds, [10.0, 10.0, 20.0, 20.0], false, false, true, "scroll", "scroll inside", &[("list", false, true, true, bounds)]);
        assert_eq!((v, o, r), (Some([10.0, 10.0, 20.0, 20.0]), 0, None));
        let (v, _, _, _, _) = element_reach(bounds, [10.0, 90.0, 20.0, 40.0], false, false, true, "scroll", "scroll inside", &[("list", false, true, true, [0.0, 0.0, 100.0, 100.0])]);
        assert_eq!(v, Some([10.0, 90.0, 20.0, 10.0]));
        let (v, o, d, r, _) = element_reach(bounds, bounds, false, false, true, "scroll", "scroll inside", &[("box", true, false, false, bounds)]);
        assert_eq!((v, o, d.as_str(), r.as_deref()), (None, 1, "#box", Some("#box around it is hidden or fully transparent")));
        let (_, o, d, _, _) = element_reach(bounds, bounds, false, false, true, "scroll", "scroll inside", &[("", true, false, false, bounds)]);
        assert_eq!((o, d.as_str()), (1, "a view"));
        let (_, o, d, r, _) = element_reach(bounds, bounds, true, false, true, "scroll", "scroll inside", &[]);
        assert_eq!((o, d.as_str(), r.as_deref()), (1, "", Some("it is hidden or fully transparent")));
        let (_, _, _, r, _) = element_reach(bounds, [5.0, 6.0, 0.0, 9.0], false, false, true, "scroll", "scroll inside", &[]);
        assert_eq!(r.as_deref(), Some("it has no size (x 5, y 6, 0×9)"));
        let (_, _, _, r, _) = element_reach(bounds, [0.0, 900.0, 30.0, 20.0], false, false, true, "scroll", "scroll inside", &[]);
        assert_eq!(r.as_deref(), Some("it is outside the 300×200 viewport (x 0, y 900, 30×20); scroll"));
        let (_, _, _, r, _) = element_reach(bounds, [0.0, 1e300, 30.0, 20.0], false, false, true, "scroll", "scroll inside", &[]);
        assert_eq!(r.as_deref(), Some("it is outside the 300×200 viewport (x 0, y 1000000, 30×20); scroll"));
        let (_, o, d, _, _) = element_reach(
            bounds,
            [0.0, 150.0, 10.0, 10.0],
            false,
            false,
            true,
            "scroll",
            "scroll inside",
            &[("box", false, true, false, [0.0, 0.0, 50.0, 50.0]), ("list", false, true, true, [0.0, 0.0, 100.0, 100.0])],
        );
        assert_eq!((o, d.as_str()), (4, "#box"));
        let (_, _, _, r, _) = element_reach(
            bounds,
            [0.0, 150.0, 10.0, 10.0],
            false,
            false,
            true,
            "scroll",
            "scroll inside",
            &[("", false, false, false, [0.0, 0.0, 50.0, 50.0]), ("list", false, true, true, [0.0, 0.0, 100.0, 100.0])],
        );
        assert_eq!(r.as_deref(), Some("it is clipped by #list (x 0, y 150, 10×10); scroll inside"));
        let (_, o, _, r, _) = element_reach(
            bounds,
            [0.0, 40.0, 10.0, 40.0],
            false,
            false,
            true,
            "scroll",
            "scroll inside",
            &[("box", false, true, false, [0.0, 0.0, 50.0, 50.0]), ("list", false, true, true, [0.0, 60.0, 100.0, 40.0])],
        );
        assert_eq!((o, r.as_deref()), (5, Some("it is not visible (x 0, y 40, 10×40)")));
        let (_, _, _, _, tp) = element_reach(bounds, bounds, false, false, true, "scroll", "scroll inside", &[]);
        assert_eq!(tp, None);
        let (_, _, _, _, tp) = element_reach(bounds, bounds, false, false, false, "scroll", "scroll inside", &[]);
        assert!(tp.as_deref().unwrap().starts_with("it does not respond to taps"));
        let (_, _, _, _, tp) = element_reach(bounds, bounds, false, true, false, "scroll", "scroll inside", &[]);
        assert_eq!(tp, None);
        let (_, _, _, _, tp) = element_reach(bounds, bounds, true, false, true, "scroll", "scroll inside", &[]);
        assert_eq!(tp.as_deref(), Some("it is hidden or fully transparent"));
    }

    #[test]
    fn capture_state_keys_traversal_and_canvas_geometry_match_limits() {
        let plain = capture_keys(0, false).unwrap();
        assert_eq!(plain, PLAIN_CAPTURE_KEYS);
        assert!(!plain.contains(&"cornerCurve"));
        let plain_curve = capture_keys(0, true).unwrap();
        assert!(plain_curve.contains(&"cornerCurve"));
        assert_eq!(plain_curve.len(), PLAIN_CAPTURE_KEYS.len() + 1);
        let shape = capture_keys(1, true).unwrap();
        assert!(shape.contains(&"path") && shape.contains(&"lineDashPhase") && !shape.contains(&"locations"));
        let gradient = capture_keys(2, true).unwrap();
        assert!(gradient.contains(&"colors") && gradient.contains(&"locations") && !gradient.contains(&"path"));
        assert_eq!(dispatch(&[Input::Text("captureTraversal"), Input::Text("stop"), Input::Bool(false), Input::Bool(false)]), Some(vec![0]));
        assert_eq!(dispatch(&[Input::Text("captureTraversal"), Input::Text("stop"), Input::Bool(false), Input::Bool(true)]), Some(vec![1]));
        assert_eq!(dispatch(&[Input::Text("captureTraversal"), Input::Text("stop"), Input::Bool(true), Input::Bool(false)]), Some(vec![1]));
        let clip = Some([0.0, 0.0, 100.0, 100.0]);
        let near = [0.0, 0.0, 20.0, 20.0];
        let far = [500.0, 500.0, 20.0, 20.0];
        assert!(capture_excludes(true, false, false, near, false, false, clip));
        assert!(capture_excludes(false, true, false, near, false, false, clip));
        assert!(!capture_excludes(false, false, true, far, true, false, clip));
        assert!(capture_excludes(false, false, false, far, false, false, clip));
        assert!(!capture_excludes(false, false, false, far, false, true, clip));
        assert!(capture_excludes(false, false, false, far, true, true, clip));
        assert!(!capture_excludes(false, false, false, [150.0, 0.0, 20.0, 20.0], true, false, clip));
        assert!(!capture_excludes(false, false, false, far, true, false, None));
        assert_eq!((exact_pixel_side(40.2, 2.0), exact_pixel_side(19.1, 2.0)), (81, 39));
        let holder = dispatch(&[Input::Text("captureCanvas"), Input::Text("holderFrame"), Input::Int(80), Input::Int(40), Input::Double(2.0)]).unwrap();
        let h: Vec<f64> = holder.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(h, vec![0.0, 0.0, 40.0, 20.0]);
        let lower = i64::MIN as f64;
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -lower, lower.next_down()] {
            assert_eq!(exact_pixel_side(invalid, 1.0), 0);
        }
        assert_eq!((exact_pixel_side(f64::MAX, 2.0), exact_pixel_side(7.25, 2.0)), (0, 15));
        let upper = (-lower).next_down();
        assert_eq!((exact_pixel_side(lower, 1.0), exact_pixel_side(upper, 1.0)), (i64::MIN, upper as i64));
    }

    #[test]
    fn theme_fonts_style_source_design_native_and_face_names() {
        assert_eq!(theme_font_style(None, None, None, THEME_FONT_STYLES), (13.0, "regular"));
        assert_eq!(theme_font_style(Some("title2"), None, None, THEME_FONT_STYLES), (17.0, "semibold"));
        assert_eq!(theme_font_style(Some("title2"), Some(9.0), None, THEME_FONT_STYLES), (9.0, "semibold"));
        assert_eq!(theme_font_style(Some("title2"), None, Some("light"), THEME_FONT_STYLES), (17.0, "light"));
        assert_eq!(theme_font_style(None, Some(15.0), Some("bold"), THEME_FONT_STYLES), (15.0, "bold"));
        assert_eq!(theme_font_style(Some("poster"), None, None, &[("body", 14.0, "medium")]), (14.0, "medium"));
        assert_eq!(theme_font_style(Some("poster"), None, None, &[]), (13.0, "regular"));
        assert_eq!(theme_font_style(None, Some(0.0), None, THEME_FONT_STYLES), (1.0, "regular"));
        assert_eq!(theme_font_style(None, Some(f64::NEG_INFINITY), None, THEME_FONT_STYLES), (1.0, "regular"));
        assert_eq!(theme_font_style(None, Some(200.5), None, THEME_FONT_STYLES), (200.0, "regular"));
        assert_eq!(theme_font_style(None, None, None, &[("body", 900.0, "regular")]), (200.0, "regular"));
        assert_eq!(theme_font_source(true, true, Some("app")), 0);
        assert_eq!(theme_font_source(false, true, Some("app")), 1);
        assert_eq!(theme_font_source(false, false, Some("app")), 2);
        assert_eq!(theme_font_source(false, false, Some("serif")), 3);
        assert_eq!(theme_font_source(false, false, None), 3);
        assert_eq!(dispatch(&[Input::Text("themeFonts"), Input::Text("design"), Input::Null]), Some(vec![0]));
        assert_eq!(dispatch(&[Input::Text("themeFonts"), Input::Text("design"), Input::Text("app")]), Some(vec![0]));
        let serif = dispatch(&[Input::Text("themeFonts"), Input::Text("design"), Input::Text("serif")]).unwrap();
        assert_eq!((serif[0], &serif[5..]), (1, b"serif".as_slice()));
        let fonts = [("body", 13.0), ("body.semibold", 14.0), ("caption", 11.0)];
        assert_eq!(theme_font_native(Some("body"), false, false, None, 0, None, None, &fonts), Some("body"));
        assert_eq!(theme_font_native(Some("body"), false, false, None, 0, None, Some(13.0), &fonts), Some("body"));
        assert_eq!(theme_font_native(Some("body"), false, false, None, 0, None, Some(15.0), &fonts), None);
        assert_eq!(theme_font_native(Some("body"), false, false, None, 0, Some("semibold"), None, &fonts), Some("body.semibold"));
        assert_eq!(theme_font_native(Some("body"), false, false, None, 0, Some("semibold"), Some(13.0), &fonts), Some("body"));
        assert_eq!(theme_font_native(Some("caption"), false, false, None, 0, Some("semibold"), None, &fonts), Some("caption"));
        assert_eq!(theme_font_native(Some("title"), false, false, None, 0, None, None, &fonts), None);
        assert_eq!(theme_font_native(None, false, false, None, 0, Some("semibold"), None, &fonts), None);
        assert_eq!(theme_font_native(Some("body"), true, false, None, 0, None, None, &fonts), None);
        assert_eq!(theme_font_native(Some("body"), false, true, None, 0, None, None, &fonts), None);
        assert_eq!(theme_font_native(Some("body"), false, false, Some("rounded"), 0, None, None, &fonts), None);
        assert_eq!(theme_font_native(Some("body"), false, false, None, 1, None, None, &fonts), None);
        assert_eq!(theme_font_face_name("Courier", &[(true, ""), (false, "Bold")], false), "Courier");
        assert_eq!(theme_font_face_name("Courier", &[(true, ""), (true, "Bold")], false), "Courier-Bold");
        assert_eq!(theme_font_face_name("Courier", &[(true, ""), (false, "Bold")], true), "Courier-Italic");
        assert_eq!(theme_font_face_name("Courier", &[(true, ""), (true, "Bold")], true), "Courier-BoldItalic");
        assert_eq!(theme_font_face_name("Avenir", &[(false, "Bold")], false), "Avenir-Regular");
        assert_eq!(theme_font_face_name("Avenir", &[(false, "Bold")], true), "Avenir-Italic");
    }
}
