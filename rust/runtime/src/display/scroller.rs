use super::motion::FRAME;
use super::scene::{Pen, Shell, Step};
use super::theme::Ink;
use crate::controls::page::scroll_position;
use crate::controls::scroll::{Indicator, Scroller};
use crate::controls::scroll_bar::Bars;
use crate::layout::page::{PageLayout, insets};
use crate::layout::tree::Kind;
use crate::model::{Frame, Value};
use crate::session::Session;
use crate::values::Result;
use loom_motion::Curve;

const HOLD: f64 = 1.0;
const FADE: f64 = 0.3;
const SHADE: f64 = 0.35;
const TURN: f64 = 0.15;

mod key {
    pub const INDICATORS: u16 = 236;
    pub const INSETS: u16 = 246;
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    id: crate::identity::InstanceId,
    element: u32,
    insets: [f64; 2],
    left: Option<f64>,
    style: Option<Indicator>,
    turn: Option<Turn>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    from: f64,
    start: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollerFade {
    bar: Scroller,
    offset: f64,
    scale: f64,
    color: super::Rgba,
    age: f64,
    hold: f64,
    fade: f64,
}

impl ScrollerFade {
    pub(super) fn after(self, start: f64) -> Self {
        Self { age: self.age - start, ..self }
    }

    pub fn offset(self) -> f64 { self.offset }

    pub fn limit(self) -> f64 { (self.bar.content - self.bar.visible).max(0.) }

    pub fn following(self, offset: f64, elapsed: f64) -> (f64, f64, super::Rgba, f64) {
        let (start, _) = self.bar.knob(self.offset, self.scale);
        let (top, height) = self.bar.knob(offset, self.scale);
        let (color, wait) = Self { age: 0., ..self }.sample(elapsed.max(0.));
        (top - start, height, color, wait)
    }

    pub fn sample(self, time: f64) -> (super::Rgba, f64) {
        let age = self.age + time;
        let strength = Scroller::strength(age, self.hold, self.fade);
        let mut color = self.color;
        color[3] *= strength;
        let wait = if strength <= 0. { f64::INFINITY } else if age < self.hold { self.hold - age } else { FRAME };
        (color, wait)
    }
}

#[derive(Default)]
pub(crate) struct Scrollers {
    pub(crate) style: Option<Indicator>,
    pub(crate) insets: [f64; 2],
    hosted: bool,
    now: f64,
    shown: [Option<Shown>; 2],
}

impl Shown {
    fn timing(self) -> (f64, f64) {
        self.style.map_or((HOLD, FADE), |s| (s.hold, s.fade))
    }

    fn strength(self, now: f64) -> f64 {
        let (hold, fade) = self.timing();
        self.left.map_or(1., |left| Scroller::strength(now - left, hold, fade))
    }
}

impl Turn {
    fn width(self, to: f64, now: f64) -> f64 {
        let curve = Curve::named("easeOut", TURN, 0.);
        self.from + (to - self.from) * curve.progress(now - self.start)
    }
}

impl Scrollers {
    pub fn shows(&self) -> bool {
        !self.hosted && self.shown.iter().flatten().any(|bar| bar.strength(self.now) > 0.)
    }
}

impl PageLayout {
    pub fn native_scroller(&self, element: u32, frame: Frame) -> Option<(Shell, super::Rgba, Option<[f64; 2]>)> {
        if !self.scrollers.hosted { return None; }
        let bar = self.shown_scroller(element)?;
        let (shell, color, _) = self.scroller(bar, frame)?;
        let (hold, fade) = bar.timing();
        Some((shell, color, bar.left.map(|at| [at + hold, fade])))
    }

    pub fn scroller_turn(&self, element: u32) -> Option<([f64; 2], f64)> {
        let Turn { from, start } = self.shown_scroller(element)?.turn?;
        Some(([start, TURN], from))
    }

    fn scroller_width(&self, shown: Shown) -> f64 {
        let expanded = shown.left.is_none();
        match (shown.style, self.layout.tree.n(shown.element).kind == Kind::TokenField) {
            (Some(style), _) => if expanded { style.expanded } else { style.width },
            (None, false) => if expanded { Scroller::HOVER_WIDTH } else { Scroller::WIDTH },
            (None, true) => if expanded { Scroller::TOKENS_HOVER_WIDTH } else { Scroller::TOKENS_WIDTH },
        }
    }

    fn bar_turn(&self, bar: Shown, now: f64) -> Option<Turn> {
        if !self.scrollers.hosted { return None; }
        let before = self.shown_scroller(bar.element).or(bar.left.is_none().then_some(Shown { left: Some(now), turn: None, ..bar }))?;
        if before.left.is_none() == bar.left.is_none() {
            return before.turn.filter(|turn| now - turn.start < TURN);
        }
        let width = self.scroller_width(before);
        let from = before.turn.map_or(width, |turn| turn.width(width, now));
        Some(Turn { from, start: now })
    }

    pub(crate) fn scroller_scale(&self) -> f64 {
        if self.native_loops { self.layout.scale.max(1.) } else { 0. }
    }

    pub(crate) fn follow_scrollers(&mut self, session: &Session<'_>, bars: &mut Bars, time: f64, direct: bool) -> Result<()> {
        self.scrollers.now = time;
        self.scrollers.hosted = self.native_loops && direct;
        let faded = bars.scrolled.filter(|&(id, _)| bars.shown != Some(id));
        let mut shown = [None; 2];
        if !self.native_loops || direct {
            let pointer = bars.shown.map(|id| (id, None)).or_else(|| {
                let (leaving, _) = faded?;
                let prior = self.scrollers.shown.iter().flatten().find(|bar| bar.id != leaving && bar.left.is_some())?;
                Some((prior.id, prior.left))
            });
            let asked = [pointer, faded.map(|(id, at)| (id, Some(at)))];
            for (shown, (id, left)) in shown.iter_mut().zip(asked).filter_map(|(shown, asked)| Some((shown, asked?))) {
                let Some(element) = self.live(id).filter(|&e| matches!(self.layout.tree.n(e).kind, Kind::Scroll | Kind::TokenField)) else { continue };
                let style = self.scrollers.style.filter(|_| self.layout.tree.n(element).kind == Kind::Scroll);
                let bar = Shown { id, element, insets: [0.; 2], left, style, turn: None };
                if bar.strength(time) <= 0. {
                    if faded.is_some_and(|(leaving, _)| leaving == id) { bars.scrolled = None; }
                    continue;
                }
                *shown = self.scroller_insets(session, element)?.map(|insets| Shown { insets, turn: self.bar_turn(bar, time), ..bar });
            }
        }
        self.passes += u64::from(!self.scrollers.hosted && shown != self.scrollers.shown);
        self.scrollers.shown = shown;
        Ok(())
    }

    fn scroller_insets(&self, session: &Session<'_>, e: u32) -> Result<Option<[f64; 2]>> {
        let item = session.instances().get(self.instance_of(e) as usize);
        let props = item.and_then(|item| item.properties.slice(session.properties())).unwrap_or_default();
        let mut found = self.scrollers.insets;
        for prop in props {
            match prop.key {
                key::INDICATORS if prop.value != Value::Null && !session.values().truth(prop.value)? => return Ok(None),
                key::INSETS => found = insets(session.values(), prop.value)?,
                _ => {}
            }
        }
        Ok(Some(found))
    }

    fn shown_scroller(&self, element: u32) -> Option<Shown> {
        self.scrollers.shown.iter().flatten().find(|s| s.element == element).copied()
    }

    pub(crate) fn indicator_strength(&self, element: u32) -> f64 {
        self.shown_scroller(element).map_or(0., |s| s.strength(self.scrollers.now))
    }

    fn scroller(&self, shown: Shown, frame: Frame) -> Option<(Shell, super::Rgba, Option<ScrollerFade>)> {
        let e = shown.element;
        let (position, _, chrome) = scroll_position(&self.layout.tree, e);
        let holds_tokens = self.layout.tree.n(e).kind == Kind::TokenField;
        let margin = if holds_tokens { Scroller::TOKENS_MARGIN } else { 0.0 };
        let insets = shown.style.map_or(shown.insets, |style| style.insets(shown.insets, chrome));
        let bar = Scroller::over(&position, insets, margin)?;
        let age = shown.left.map(|left| self.scrollers.now - left);
        let expanded = age.is_none();
        let width = self.scroller_width(shown);
        let (inset, radius) = shown.style.map_or((Scroller::INSET, width / 2.), |style| (style.inset, Scroller::radius(width, expanded, style.radius)));
        let (y, height) = bar.knob(position.value, self.scroller_scale());
        let knob = Frame {
            x: frame.x + frame.width - inset - width,
            y: frame.y + y,
            width,
            height,
        };
        let color = if self.native_loops || shown.style.is_some() {
            shown.style.and_then(|s| s.color).unwrap_or_else(|| {
                let mut color = self.theme.color(Ink::NONE, "secondary");
                color[3] = 0.6;
                color
            })
        } else {
            let mut color = self.theme.color(Ink::NONE, "text");
            color[3] *= SHADE;
            color
        };
        let clock = age.map(|age| {
            let (hold, fade) = shown.timing();
            ScrollerFade { bar, offset: position.value, scale: self.scroller_scale(), color, age, hold, fade }
        });
        Some((Shell { frame: knob, radii: [radius; 4], smooth: false }, color, clock))
    }

    pub(super) fn put_scroller(&self, e: u32, frame: Frame, pen: &mut Pen<'_>) {
        if self.scrollers.hosted { return; }
        let Some((shell, mut color, clock)) = self.shown_scroller(e).and_then(|s| self.scroller(s, frame)) else { return };
        if let Some(clock) = clock {
            let (sample, wait) = clock.sample(0.);
            if !wait.is_finite() { return; }
            pen.fade(clock, wait);
            color = sample;
        }
        pen.put(Step::Fill { shell, color });
    }
}
