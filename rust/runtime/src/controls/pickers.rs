#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeValue {
    pub hours: i64,
    pub minutes: i64,
    pub seconds: Option<i64>,
}

impl TimeValue {
    pub fn field(self, index: usize) -> Option<i64> {
        match index {
            0 => Some(self.hours),
            1 => Some(self.minutes),
            2 => self.seconds,
            _ => None,
        }
    }

    pub fn set(mut self, index: usize, value: i64) -> Self {
        match index {
            0 => self.hours = value,
            1 => self.minutes = value,
            _ => self.seconds = Some(value),
        }
        self
    }
    pub(crate) fn last(self) -> usize {
        1 + usize::from(self.seconds.is_some())
    }
    pub fn limit(index: usize) -> i64 {
        if index == 0 { 23 } else { 59 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimeKey {
    Digit(u8),
    Move(bool),
    Leave,
    Ignore,
}

pub fn time_key(code: u16, shift: bool, busy: bool, enabled: bool) -> TimeKey {
    if !enabled || busy && !matches!(code, 48 | 53) {
        return TimeKey::Ignore;
    }
    if let Some(digit) = super::input_keys::digit(code) {
        return TimeKey::Digit(digit);
    }
    match code {
        48 => TimeKey::Move(!shift),
        124 => TimeKey::Move(true),
        123 => TimeKey::Move(false),
        53 => TimeKey::Leave,
        _ => TimeKey::Ignore,
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct TimePicker {
    pub time: TimeValue,
    pub focused: Option<usize>,
    pub replaces: bool,
}

impl TimePicker {
    pub fn begin(&mut self, field: Option<usize>) {
        self.focused = field.or(self.focused).or(Some(0));
        self.replaces = true;
    }
    pub fn end(&mut self) {
        self.focused = None;
        self.replaces = false;
    }

    pub fn select(&mut self, field: usize) -> bool {
        if self.focused == Some(field) {
            return false;
        }
        self.begin(Some(field));
        true
    }

    pub fn show(&mut self, next: TimeValue) -> bool {
        if next == self.time {
            return false;
        }
        if self
            .focused
            .is_some_and(|i| next.field(i) != self.time.field(i))
        {
            self.replaces = true;
        }
        self.apply(next);
        true
    }

    pub fn apply(&mut self, next: TimeValue) {
        self.time = next;
        self.focused = self.focused.map(|i| i.min(next.last()));
    }

    pub fn neighbor(&self, right: bool) -> usize {
        let current = self.focused.unwrap_or(0);
        if right {
            if current < self.time.last() {
                current + 1
            } else {
                0
            }
        } else {
            current.checked_sub(1).unwrap_or(self.time.last())
        }
    }

    pub fn tabs_out(&self, forward: bool) -> bool {
        self.focused.is_some_and(|field| field == if forward { self.time.last() } else { 0 })
    }

    pub fn digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<(TimeValue, bool)> {
        if !enabled || busy {
            return None;
        }
        let i = self.focused?;
        let current = self.time.field(i)?;
        if self.replaces || current >= 10 {
            self.replaces = false;
            return Some((self.time.set(i, i64::from(digit)), false));
        }
        Some((
            self.time.set(
                i,
                current
                    .checked_mul(10)?
                    .checked_add(i64::from(digit))?
                    .min(TimeValue::limit(i)),
            ),
            true,
        ))
    }

    pub fn type_digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<TimeValue> {
        if digit > 9 {
            return None;
        }
        let (next, advances) = self.digit(digit, busy, enabled)?;
        if advances {
            self.select(self.neighbor(true));
        }
        self.apply(next);
        Some(next)
    }

    pub fn adjust(&mut self, i: usize, up: bool, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled {
            return None;
        }
        let value = self.time.field(i)?;
        if self.focused == Some(i) {
            self.replaces = true;
        }
        let limit = TimeValue::limit(i);
        Some(self.time.set(
            i,
            if up {
                if value >= limit { 0 } else { value + 1 }
            } else if value <= 0 {
                limit
            } else {
                value - 1
            },
        ))
    }

    pub fn enter(&mut self, i: usize, value: f64, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled || !value.is_finite() {
            return None;
        }
        let held = self.time.field(i)?;
        let entered = value.clamp(0., TimeValue::limit(i) as f64).round() as i64;
        if entered == held {
            return None;
        }
        if self.focused == Some(i) {
            self.replaces = true;
        }
        Some(self.time.set(i, entered))
    }
}

use super::{Point, swift_max, swift_min};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
}

pub trait ColorComponents {
    fn unpack(&self, rgb: u32) -> Hsv;
    fn pack(&self, hsv: Hsv) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPart {
    Plane,
    Brightness,
}

pub struct ColorGeometry {
    pub plane: Frame,
    pub bar: Frame,
}

impl ColorGeometry {
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            plane: Frame {
                x: 0.,
                y: 0.,
                width,
                height: swift_max(0., height - 40.),
            },
            bar: Frame {
                x: 42.,
                y: height - 40.,
                width: swift_max(0., width - 84.),
                height: 29.,
            },
        }
    }
    pub fn pointer(&self, brightness: f64) -> Frame {
        Frame {
            x: self.bar.x - 6. + self.bar.width * (1. - brightness),
            y: self.bar.y - 6.,
            width: 12.,
            height: 42.,
        }
    }
    pub fn part(&self, point: Point, pointer: Frame) -> ColorPart {
        let contains = |f: Frame| {
            point.x >= f.x && point.x < f.x + f.width && point.y >= f.y && point.y < f.y + f.height
        };
        if self.bar.width > 0. && (contains(self.bar) || contains(pointer)) {
            ColorPart::Brightness
        } else {
            ColorPart::Plane
        }
    }
    pub fn pick(&self, part: ColorPart, point: Point, mut c: Hsv) -> Hsv {
        let unit = |x: f64| if x > 0. { swift_min(1., x) } else { 0. };
        match part {
            ColorPart::Plane if self.plane.width > 0. && self.plane.height > 0. => {
                c.hue = unit(point.x / self.plane.width);
                c.saturation = unit(1. - point.y / self.plane.height);
            }
            ColorPart::Brightness if self.bar.width > 0. => {
                c.brightness = unit(1. - (point.x - self.bar.x) / self.bar.width)
            }
            _ => (),
        }
        c
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorTouch {
    Press(Point),
    Drag(Point),
    Release,
    Cancel,
}

impl ColorTouch {
    pub(crate) fn moved(self, x: f64, y: f64) -> Self {
        let shift = |p: Point| Point { x: p.x + x, y: p.y + y };
        match self {
            Self::Press(p) => Self::Press(shift(p)),
            Self::Drag(p) => Self::Drag(shift(p)),
            touch => touch,
        }
    }
}

pub struct ColorPicker {
    pub color: Hsv,
    shown: Option<u32>,
    part: Option<ColorPart>,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self {
            color: Hsv {
                hue: 0.,
                saturation: 1.,
                brightness: 1.,
            },
            shown: None,
            part: None,
        }
    }
}

impl ColorPicker {
    pub fn show(
        &mut self,
        text: &str,
        codec: &impl ColorComponents,
        rules: &impl super::characters::Characters,
    ) -> Result<(), super::field::FieldError> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        let digits = if hex.is_ascii() {
            hex.get(..6)
        } else {
            let mut size = 0;
            for (cluster, _) in super::characters::Clusters::new(rules, hex)?.take(6) {
                size += cluster.len();
            }
            (size == 6).then(|| &hex[..size])
        };
        let Some(next) = digits
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
        else {
            return Ok(());
        };
        self.show_rgb(next, codec);
        Ok(())
    }

    pub fn restore(color: Hsv, shown: Option<u32>, part: Option<ColorPart>) -> Self {
        Self { color, shown, part }
    }

    pub fn tracking(&self) -> (Option<u32>, Option<ColorPart>) {
        (self.shown, self.part)
    }

    pub fn show_rgb(&mut self, next: u32, codec: &impl ColorComponents) -> bool {
        if self.shown == Some(next) {
            return false;
        }
        let read = self.shown.is_none() || next != codec.pack(self.color);
        if read {
            self.color = codec.unpack(next);
        }
        self.shown = Some(next);
        read
    }

    pub fn press(
        &mut self,
        point: Point,
        geometry: &ColorGeometry,
        shown: Option<Frame>,
        codec: &impl ColorComponents,
    ) -> u32 {
        let part = geometry.part(
            point,
            shown.unwrap_or_else(|| geometry.pointer(self.color.brightness)),
        );
        self.part = Some(part);
        self.color = geometry.pick(part, point, self.color);
        codec.pack(self.color)
    }
    pub fn drag(
        &mut self,
        mut point: Point,
        geometry: &ColorGeometry,
        codec: &impl ColorComponents,
    ) -> Option<u32> {
        let part = self.part?;
        let before = codec.pack(self.color);
        if part == ColorPart::Plane {
            point.x = swift_max(1., point.x);
        }
        self.color = geometry.pick(part, point, self.color);
        let after = codec.pack(self.color);
        (after != before).then_some(after)
    }
    pub fn release(&mut self, codec: &impl ColorComponents) -> Option<u32> {
        self.part.take().map(|_| codec.pack(self.color))
    }
    pub fn cancel(&mut self) {
        self.part = None;
    }
}

use super::characters::{Characters, Clusters};
use super::field::FieldError;
use crate::{
    layout::box_model::Size,
    model::Value,
    session::Input,
    values::{Result as ValueResult, Values},
};

impl TimeValue {
    pub fn read(values: Values<'_>, value: Value) -> ValueResult<Self> {
        let mut time = Self::default();
        if let Value::Record(record) = value {
            let (keys, items) = values.record(record)?;
            for (&k, &v) in keys.iter().zip(items) {
                match values.string(k)? {
                    "hours" => time.hours = values.integer(v).unwrap_or(0),
                    "minutes" => time.minutes = values.integer(v).unwrap_or(0),
                    "seconds" => time.seconds = values.integer(v),
                    _ => (),
                }
            }
        }
        Ok(time)
    }
    pub fn with_record<T>(self, send: impl FnOnce(Input<'_>) -> T) -> T {
        send(Input::Record(&[
            ("hours", Input::Int(self.hours)),
            ("minutes", Input::Int(self.minutes)),
            ("seconds", self.seconds.map_or(Input::Null, Input::Int)),
        ]))
    }
    pub fn fields(self) -> impl ExactSizeIterator<Item = i64> {
        (0..self.last() + 1).map(move |i| self.field(i).unwrap())
    }
    pub fn digits(self) -> impl Iterator<Item = String> {
        self.fields().map(|n| {
            if n < 10 {
                format!("0{n}")
            } else {
                n.to_string()
            }
        })
    }
}

pub fn time_key_name(name: &str, shift: bool, busy: bool, enabled: bool) -> TimeKey {
    let code = match name {
        "left" => 123,
        "right" => 124,
        "tab" => 48,
        "escape" => 53,
        _ => return TimeKey::Ignore,
    };
    time_key(code, shift, busy, enabled)
}

impl TimePicker {
    pub fn begin_focus(&mut self, enabled: bool) -> bool {
        if enabled {
            self.begin(None)
        }
        enabled
    }
    pub fn press(&mut self, key: TimeKey) -> TimeKey {
        match key {
            TimeKey::Digit(digit) if self.type_digit(digit, false, true).is_none() => TimeKey::Ignore,
            TimeKey::Move(right) if !self.select(self.neighbor(right)) => TimeKey::Ignore,
            _ => key,
        }
    }

    pub fn type_text(
        &mut self,
        text: &str,
        busy: bool,
        enabled: bool,
        rules: &impl Characters,
    ) -> Result<Option<TimeValue>, FieldError> {
        if busy || !enabled {
            return Ok(None);
        }
        let mut it = Clusters::new(rules, text)?;
        let Some((cluster, g)) = it.next() else {
            return Ok(None);
        };
        if it.next().is_some() || cluster.chars().nth(1).is_some() {
            return Ok(None);
        }
        Ok(g.decimal.or_else(|| cluster.chars().next().and_then(whole_number_digit))
            .and_then(|digit| self.type_digit(digit, false, true)))
    }
    pub fn step(&mut self, i: usize, up: bool, busy: bool, enabled: bool) -> Option<TimeValue> {
        let next = self.adjust(i, up, busy, enabled)?;
        self.apply(next);
        Some(next)
    }
    pub fn set_field(
        &mut self,
        i: usize,
        value: f64,
        busy: bool,
        enabled: bool,
    ) -> Option<TimeValue> {
        let next = self.enter(i, value, busy, enabled)?;
        self.apply(next);
        Some(next)
    }
}

// Non-decimal Unicode scalars whose Swift `wholeNumberValue` is 0 through 9.
// Decimal scalars are handled by `Grapheme::decimal` above.
const WHOLE_NUMBER_RANGES: [(u32, u32, u8); 186] = [
    (0xB2, 0xB3, 2),
    (0xB9, 0xB9, 1),
    (0xC78, 0xC7B, 0),
    (0xC7C, 0xC7E, 1),
    (0x1369, 0x1371, 1),
    (0x17F0, 0x17F9, 0),
    (0x19DA, 0x19DA, 1),
    (0x2070, 0x2070, 0),
    (0x2074, 0x2079, 4),
    (0x2080, 0x2089, 0),
    (0x215F, 0x215F, 1),
    (0x2160, 0x2168, 1),
    (0x2170, 0x2178, 1),
    (0x2185, 0x2185, 6),
    (0x2189, 0x2189, 0),
    (0x2460, 0x2468, 1),
    (0x2474, 0x247C, 1),
    (0x2488, 0x2490, 1),
    (0x24EA, 0x24EA, 0),
    (0x24F5, 0x24FD, 1),
    (0x24FF, 0x24FF, 0),
    (0x2776, 0x277E, 1),
    (0x2780, 0x2788, 1),
    (0x278A, 0x2792, 1),
    (0x3007, 0x3007, 0),
    (0x3021, 0x3029, 1),
    (0x3192, 0x3195, 1),
    (0x3220, 0x3228, 1),
    (0x3280, 0x3288, 1),
    (0x3405, 0x3405, 5),
    (0x3483, 0x3483, 2),
    (0x382A, 0x382A, 5),
    (0x3B4D, 0x3B4D, 7),
    (0x4E00, 0x4E00, 1),
    (0x4E03, 0x4E03, 7),
    (0x4E09, 0x4E09, 3),
    (0x4E24, 0x4E24, 2),
    (0x4E5D, 0x4E5D, 9),
    (0x4E8C, 0x4E8C, 2),
    (0x4E94, 0x4E94, 5),
    (0x4E96, 0x4E96, 4),
    (0x4EE8, 0x4EE8, 3),
    (0x4F0D, 0x4F0D, 5),
    (0x4FE9, 0x4FE9, 2),
    (0x5006, 0x5006, 2),
    (0x5169, 0x5169, 2),
    (0x516B, 0x516B, 8),
    (0x516D, 0x516D, 6),
    (0x53C1, 0x53C1, 3),
    (0x53C2, 0x53C2, 3),
    (0x53C3, 0x53C3, 3),
    (0x53C4, 0x53C4, 3),
    (0x56DB, 0x56DB, 4),
    (0x58F1, 0x58F1, 1),
    (0x58F9, 0x58F9, 1),
    (0x5E7A, 0x5E7A, 1),
    (0x5EFE, 0x5EFE, 9),
    (0x5F0C, 0x5F0E, 1),
    (0x5F10, 0x5F10, 2),
    (0x62D0, 0x62D0, 7),
    (0x634C, 0x634C, 8),
    (0x67D2, 0x67D2, 7),
    (0x6D1E, 0x6D1E, 0),
    (0x6F06, 0x6F06, 7),
    (0x7396, 0x7396, 9),
    (0x8086, 0x8086, 4),
    (0x8CAE, 0x8CAE, 2),
    (0x8CB3, 0x8CB3, 2),
    (0x8D30, 0x8D30, 2),
    (0x920E, 0x920E, 9),
    (0x94A9, 0x94A9, 9),
    (0x9646, 0x9646, 6),
    (0x9678, 0x9678, 6),
    (0x96F6, 0x96F6, 0),
    (0xA6E6, 0xA6EE, 1),
    (0xA6EF, 0xA6EF, 0),
    (0xF96B, 0xF96B, 3),
    (0xF978, 0xF978, 2),
    (0xF9B2, 0xF9B2, 0),
    (0xF9D1, 0xF9D1, 6),
    (0xF9D3, 0xF9D3, 6),
    (0x10107, 0x1010F, 1),
    (0x10142, 0x10142, 1),
    (0x10143, 0x10143, 5),
    (0x10148, 0x10148, 5),
    (0x1014F, 0x1014F, 5),
    (0x10158, 0x10158, 1),
    (0x10159, 0x10159, 1),
    (0x1015A, 0x1015B, 1),
    (0x1015C, 0x1015C, 2),
    (0x1015D, 0x1015D, 2),
    (0x1015E, 0x1015E, 2),
    (0x1015F, 0x1015F, 5),
    (0x10173, 0x10173, 5),
    (0x1018A, 0x1018A, 0),
    (0x102E1, 0x102E9, 1),
    (0x10320, 0x10320, 1),
    (0x10321, 0x10321, 5),
    (0x103D1, 0x103D2, 1),
    (0x10858, 0x1085A, 1),
    (0x10879, 0x1087D, 1),
    (0x108A7, 0x108AA, 1),
    (0x108AB, 0x108AC, 4),
    (0x108FB, 0x108FB, 1),
    (0x108FC, 0x108FC, 5),
    (0x10916, 0x10916, 1),
    (0x1091A, 0x1091B, 2),
    (0x109C0, 0x109C8, 1),
    (0x10A40, 0x10A43, 1),
    (0x10A7D, 0x10A7D, 1),
    (0x10A9D, 0x10A9D, 1),
    (0x10AEB, 0x10AEB, 1),
    (0x10AEC, 0x10AEC, 5),
    (0x10B58, 0x10B5B, 1),
    (0x10B78, 0x10B7B, 1),
    (0x10BA9, 0x10BAC, 1),
    (0x10CFA, 0x10CFA, 1),
    (0x10CFB, 0x10CFB, 5),
    (0x10E60, 0x10E68, 1),
    (0x10F1D, 0x10F21, 1),
    (0x10F51, 0x10F51, 1),
    (0x10FC5, 0x10FC8, 1),
    (0x11052, 0x1105A, 1),
    (0x111E1, 0x111E9, 1),
    (0x11C5A, 0x11C62, 1),
    (0x12400, 0x12407, 2),
    (0x12408, 0x1240E, 3),
    (0x1240F, 0x12414, 4),
    (0x12415, 0x1241D, 1),
    (0x1241E, 0x12422, 1),
    (0x12423, 0x12424, 2),
    (0x12425, 0x1242B, 3),
    (0x1242C, 0x1242E, 1),
    (0x1242F, 0x12431, 3),
    (0x12434, 0x12436, 1),
    (0x12437, 0x12439, 3),
    (0x1243A, 0x1243A, 3),
    (0x1243B, 0x1243C, 3),
    (0x1243D, 0x1243D, 4),
    (0x1243E, 0x1243E, 4),
    (0x1243F, 0x1243F, 4),
    (0x12440, 0x12441, 6),
    (0x12442, 0x12442, 7),
    (0x12443, 0x12444, 7),
    (0x12445, 0x12446, 8),
    (0x12447, 0x12447, 9),
    (0x12448, 0x12448, 9),
    (0x12449, 0x12449, 9),
    (0x1244A, 0x1244E, 2),
    (0x1244F, 0x12452, 1),
    (0x12453, 0x12454, 4),
    (0x12455, 0x12455, 5),
    (0x12456, 0x12457, 2),
    (0x12458, 0x12459, 1),
    (0x12469, 0x1246E, 4),
    (0x16E80, 0x16E89, 0),
    (0x16E94, 0x16E96, 1),
    (0x1D2C0, 0x1D2C9, 0),
    (0x1D2E0, 0x1D2E9, 0),
    (0x1D360, 0x1D368, 1),
    (0x1D372, 0x1D376, 1),
    (0x1D377, 0x1D377, 1),
    (0x1D378, 0x1D378, 5),
    (0x1E8C7, 0x1E8CF, 1),
    (0x1EC71, 0x1EC79, 1),
    (0x1ECA3, 0x1ECAB, 1),
    (0x1ECB1, 0x1ECB2, 1),
    (0x1ED01, 0x1ED09, 1),
    (0x1ED2F, 0x1ED36, 2),
    (0x1F100, 0x1F100, 0),
    (0x1F101, 0x1F10A, 0),
    (0x1F10B, 0x1F10B, 0),
    (0x1F10C, 0x1F10C, 0),
    (0x20001, 0x20001, 7),
    (0x20064, 0x20064, 4),
    (0x200E2, 0x200E2, 4),
    (0x20121, 0x20121, 5),
    (0x2092A, 0x2092A, 1),
    (0x20AEA, 0x20AEA, 6),
    (0x20AFD, 0x20AFD, 3),
    (0x20B19, 0x20B19, 3),
    (0x22390, 0x22390, 2),
    (0x22998, 0x22998, 3),
    (0x23B1B, 0x23B1B, 3),
    (0x2626D, 0x2626D, 4),
    (0x2F890, 0x2F890, 9),
];

fn whole_number_digit(ch: char) -> Option<u8> {
    let code = u32::from(ch);
    let index = WHOLE_NUMBER_RANGES.partition_point(|&(_, end, _)| end < code);
    let &(start, end, base) = WHOLE_NUMBER_RANGES.get(index)?;
    (code >= start && code <= end).then(|| base + (code - start) as u8)
}

#[derive(Default)]
pub struct TimeLayout {
    pub fields: Vec<Frame>,
    pub separators: [Frame; 2],
}
impl TimeLayout {
    pub const FONT_SIZE: f32 = 13.;
    pub const FONT_WEIGHT: f32 = 400.;
    pub const FIELD_PADDING: Point = Point { x: 6., y: 4. };
    pub const FOCUS_RADIUS: f64 = 4.;
    pub const SEPARATOR_INK: &str = "secondary";

    pub fn field_inks(active: bool) -> (&'static str, Option<&'static str>) {
        if active { ("accentText", Some("accent")) } else { ("text", None) }
    }

    pub fn measured<E>(time: TimeValue, size: Point, mut line: impl FnMut(&str) -> Result<Size, E>) -> Result<Self, E> {
        let mut fields = Vec::with_capacity(3);
        for digits in time.digits() {
            let text = line(&digits)?;
            fields.push(Point { x: text.width.ceil() + Self::FIELD_PADDING.x, y: text.height + Self::FIELD_PADDING.y });
        }
        let colon = line(":")?;
        let mut layout = Self::default();
        layout.update(size, &fields, Point { x: colon.width.ceil(), y: colon.height });
        Ok(layout)
    }

    pub fn arrange(
        size: Point,
        minutes: f64,
        seconds: bool,
        separator: Point,
    ) -> (impl Fn(usize, Point) -> Frame, [Frame; 2]) {
        let frame = move |s: Point, x: f64| Frame {
            x,
            y: ((size.y - s.y) / 2.).round(),
            width: s.x,
            height: s.y,
        };
        let x = if seconds {
            ((size.x - minutes) / 2.).round()
        } else {
            size.x - minutes - 30.
        };
        let field = move |index, s: Point| {
            let left = match index {
                0 => x - s.x - separator.x - 5.,
                1 => x,
                _ => x + minutes + separator.x + 5.,
            };
            frame(s, left)
        };
        (field, [frame(separator, x - separator.x - 2.), frame(separator, x + minutes + 3.)])
    }

    pub fn update(&mut self, size: Point, fields: &[Point], separator: Point) -> bool {
        self.fields.clear();
        let [_, minutes, seconds @ ..] = fields else {
            self.separators = [Frame::default(); 2];
            return false;
        };
        let (place, separators) = Self::arrange(size, minutes.x, !seconds.is_empty(), separator);
        self.fields.extend(fields.iter().enumerate().map(|(i, &s)| place(i, s)));
        self.separators = separators;
        true
    }

    pub fn contains(f: Frame, p: Point) -> bool {
        p.x >= f.x && p.x < f.x + f.width && p.y >= f.y && p.y < f.y + f.height
    }

    pub fn field(&self, p: Point) -> Option<usize> {
        self.fields.iter().position(|&f| Self::contains(f, p))
    }
}
impl ColorGeometry {
    pub fn knob(&self, hsv: Hsv) -> Frame {
        let side = 45.;
        let x = self.plane.width * hsv.hue - side / 2.;
        let y = self.plane.height * (1. - hsv.saturation) - side / 2.;
        Frame {
            x: swift_max(0., swift_min(x, self.plane.width - side)),
            y: swift_max(0., swift_min(y, self.plane.height - side)),
            width: side,
            height: side,
        }
    }
    pub fn triangles(f: Frame) -> [[Point; 3]; 2] {
        let left = f.x + 0.5;
        let right = f.x + f.width - 0.5;
        let x = (left + right) / 2.;
        [(f.y + 0.5, 6.), (f.y + f.height - 0.5, -6.)].map(|(y, d)| {
            [
                Point { x: left, y },
                Point { x: right, y },
                Point { x, y: y + d },
            ]
        })
    }
}

pub fn hex(packed: u32) -> [u8; 7] {
    let mut out = [b'#'; 7];
    for (i, digit) in out[1..].iter_mut().enumerate() {
        *digit = b"0123456789abcdef"[((packed >> (20 - i * 4)) & 15) as usize]
    }
    out
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;
