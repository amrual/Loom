use super::{
    choice::{ChoiceInput, Effects, Steps},
    pickers::ColorTouch,
    segments::Touch,
    Point,
    gesture::{DragButton, DragGesture, DragReport, DragShape, FingerDrag, FingerEvent, FingerStep, Reach},
    hit::{Hit, HitNode, HitTree, HitWalk, NativeCover},
    keyboard::{FocusOrder, KeyResult, focused_key, scroll_step},
    links::LinkPress,
    pointer::PointerPress,
    scroll::{ScrollPosition, Scroller, ScrollerPress},
    scroll_bar::BarHits,
    tooltip::TooltipState,
    tracking::{SliderInput, Tracking},
    wheel::{Phase, ScrollOutcome, ScrollRoute},
    widgets::{Control, Kind},
};
use crate::{display::ThumbLook, identity::InstanceId, model::ActionId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextContentType {
    Username,
    Password,
    OneTimeCode,
}

impl TextContentType {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "username" => Some(Self::Username),
            "password" => Some(Self::Password),
            "oneTimeCode" => Some(Self::OneTimeCode),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Username => "username",
            Self::Password => "password",
            Self::OneTimeCode => "oneTimeCode",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MorphRadius {
    Auto,
    Fixed(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSelectionMode {
    Standard,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectableTextTarget {
    pub target: InstanceId,
    pub instance: u32,
    pub local: super::Point,
    pub select_whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookTarget {
    pub target: InstanceId,
    pub instance: u32,
    pub local: super::Point,
    pub action: ActionId,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PagerTarget {
    pub selected: u32,
    pub count: u32,
    pub rendered: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub identity: crate::identity::InstanceId,
    pub scroll_policy: super::stretch::Policy,
    pub pager: Option<PagerTarget>,
    pub control: Control,
    pub toggled: bool,
    pub chosen: Option<bool>,
    pub switch: Point,
    pub scrub_hover: bool,
    pub checks_window: bool,
    pub table_row_activation: bool,
    pub rtl: bool,
    pub mirrored_coordinates: bool,
    pub on_menu: Option<ActionId>,
    pub on_text_action: Option<ActionId>,
    pub on_hover: Option<ActionId>,
    pub hover_point: bool,
    pub hover_color: bool,
    pub state_content: bool,
    pub press_feedback: bool,
    pub swallows_scroll: bool,
    pub swallows_in_tree: bool,
    pub blocks_paging: bool,
    pub blocks_paging_in_tree: bool,
    pub has_pagers_in_tree: bool,
    pub hover_questions: Option<u8>,
    pub on_scroll: Option<ActionId>,
    pub on_swipe: Option<ActionId>,
    pub reveal_edge: Option<f64>,
    pub reveal_has_edge: bool,
    pub reveal_drag: bool,
    pub reveal_sides: u8,
    pub has_reveal_rows: bool,
    pub has_reveal_drags: bool,
    pub has_swipe_handlers: Option<bool>,
    pub has_scroll_handlers: Option<bool>,
    pub has_token_fields: Option<bool>,
    pub on_drag: Option<ActionId>,
    pub reads_drag_button: bool,
    pub on_press: Option<ActionId>,
    pub on_double_tap: Option<ActionId>,
    pub on_magnify: Option<ActionId>,
    pub on_rotate: Option<ActionId>,
    pub on_look: Option<ActionId>,
    pub on_drop: bool,
    pub on_drop_hover: bool,
    pub drop_kinds: super::drops::DropKinds,
    pub is_media: bool,
    pub is_picker: bool,
    pub is_shut_field: bool,
    pub is_cursor_field: bool,
    pub takes_press_first: bool,
    pub takes_text: bool,
    pub is_text: bool,
    pub selectable: bool,
    pub select_whole: bool,
    pub role_none: bool,
    pub cursor: Option<u32>,
    pub tooltip: Option<u32>,
    pub allow: Option<u32>,
    pub embed_state: Option<u32>,
    pub content_type: Option<TextContentType>,
    pub morph_radius: Option<MorphRadius>,
    pub corner_radius: f64,
    pub glass_radius: Option<f64>,
    pub drag_threshold: Option<f64>,
    pub yields_to_controls: bool,
    pub declines_focus: bool,
    pub move_disabled: bool,
    pub row_descends: bool,
    pub is_scroll_control: bool,
    pub scroll: Option<ScrollPosition>,
    pub token_scroll: Option<u32>,
    pub insets: [f64; 2],
    pub scroller_insets: [f64; 2],
    pub scroller_reach: f64,
    pub hides_indicators: bool,
    pub covers: bool,
    pub code_cells: u8,
}

impl Target {
    pub fn takes_press(&self) -> bool {
        match self.control.kind {
            Kind::Field => !self.is_shut_field,
            _ => self.is_picker || self.control.interactive(),
        }
    }

    pub(crate) fn keeps_window_still(&self) -> bool {
        self.control.kind == Kind::Field
            || self.is_picker
            || !self.control.disabled && self.on_drag.is_some()
            || self.scrolls_content()
            || self.control.interactive()
    }

    fn scrolls_content(&self) -> bool {
        self.scroll.is_some_and(|s| s.furthest > 0.) && !(self.scroll_policy.pager && self.control.disabled)
    }

    fn keeps_press(&self) -> bool {
        self.takes_press_first || self.control.kind == Kind::Field
    }

    fn keeps_drag(&self) -> bool {
        use Kind::{ChartPreview, Segments, Slider, StepSlider, Toggle};
        self.keeps_press() || matches!(self.control.kind, ChartPreview | Segments | Slider | StepSlider | Toggle)
    }

    fn picks_color(&self) -> bool {
        self.is_picker && self.control.kind != Kind::Field && !self.control.disabled && !self.control.busy
    }

    pub fn is_pointer_control(&self) -> bool {
        self.is_scroll_control
            || self.control.interactive()
            || self.on_press.is_some()
            || self.control.kind == Kind::Field
    }

    pub fn morph_corner_radius(&self, layer_radius: f64, width: f64, height: f64) -> f64 {
        let limit = super::swift_max(0.0, super::swift_min(width, height) / 2.0);
        match self.morph_radius {
            None => layer_radius,
            Some(MorphRadius::Fixed(fixed)) => super::swift_max(0.0, super::swift_min(fixed, limit)),
            Some(MorphRadius::Auto) => {
                let mut radius = layer_radius;
                if radius <= 0.0 {
                    radius = self.corner_radius;
                }
                if radius <= 0.0
                    && let Some(glass) = self.glass_radius
                {
                    radius = glass;
                }
                super::swift_max(0.0, super::swift_min(radius, limit))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pinch {
    Magnify,
    Rotate,
}

fn mirrored(scene: &Scene<'_>, instance: u32, control: Control, mut p: Point) -> Point {
    if control.mirrored {
        p.x = scene.tree.nodes[instance as usize].frame.width - p.x;
    }
    p
}

impl Pinch {
    fn action(self, t: &Target) -> Option<ActionId> {
        match self {
            Self::Magnify => t.on_magnify,
            Self::Rotate => t.on_rotate,
        }
    }
}

pub(super) fn is_hidden(nodes: &[HitNode], id: u32) -> bool {
    std::iter::successors(Some(id), |&child| nodes.get(child as usize)?.parent.filter(|&p| p < child))
        .any(|at| nodes.get(at as usize).is_none_or(|node| node.hidden || node.invisible))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovedPointer {
    Drag,
    Press,
}

#[derive(Clone, Copy, Default)]
struct OriginGeometry {
    origin: Point,
    width: f64,
    rtl: bool,
    mirrored: bool,
}

impl OriginGeometry {
    fn raw_local(self, point: Point) -> Point {
        Point {
            x: point.x - self.origin.x,
            y: point.y - self.origin.y,
        }
    }

    fn logical_local(self, point: Point) -> Point {
        let mut local = self.raw_local(point);
        if self.rtl && !self.mirrored {
            local.x = self.width - local.x;
        }
        local
    }
}

#[derive(Clone, Copy, Default)]
struct OriginState {
    geom: OriginGeometry,
    can_pinch: [bool; 2],
}

impl OriginState {
    fn accepts(self, kind: Pinch) -> bool {
        self.can_pinch[kind as usize]
    }

    fn monitors_pinches(self) -> bool {
        self.can_pinch[0] || self.can_pinch[1]
    }
}

#[derive(Default, Clone, Copy)]
struct PinchTarget {
    resolved: bool,
    instance: Option<u32>,
    removed: Option<(RemovedPointer, OriginGeometry)>,
}

#[derive(Default)]
pub struct PointerLook {
    pub held: bool,
    pub changed: bool,
    pub left: bool,
    pub color: Option<InstanceId>,
    pub content: Option<InstanceId>,
    pub tooltip: Option<(InstanceId, u32)>,
}

pub struct Scene<'a> {
    pub sliders: &'a mut [SliderInput],
    pub choices: &'a [ChoiceInput],
    pub scale: f64,
    pub tree: HitTree<'a>,
    pub targets: &'a mut [Target],
    pub token_scrolls: &'a mut [ScrollPosition],
    pub focus_order: &'a [u32],
    pub focus_left_out: &'a [(u32, u32)],
    pub root: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeysScroll {
    pub middle: Point,
    pub first: Option<u32>,
    pub as_on_mac: bool,
}

const WHEEL_LINE: f64 = 40.;

#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    Field(super::field_display::FieldUpdate<'a>),
    RevealOption(super::reveal::Choice),
    Pick {
        instance: u32,
        index: usize,
    },
    ContextMenu {
        point: Point,
        segments: Option<(u32, f64, &'a [crate::model::Frame])>,
    },
    Press {
        point: Point,
    },
    HostPress { keeps_focus: bool },
    ClickPress {
        point: Point,
        clicks: u32,
    },
    BarPress {
        point: Point,
    },
    MovePress {
        point: Point,
        threshold: f64,
    },
    CheckHold {
        point: Point,
        window_hit: bool,
        shown: bool,
    },
    Release {
        point: Point,
        window_local: Option<Point>,
        cancelled: bool,
    },
    CancelPress,
    ReportSteps,
    Leave,
    HoldShift,
    KeepPage,
    ForgetScrub,
    RepeatsKey,
    DragBegin {
        point: Point,
    },
    /// The right button went down. A menu on the way takes the press first.
    RightDragBegin {
        point: Point,
    },
    DragMove {
        point: Point,
        threshold: f64,
        modifiers: u32,
    },
    DragEnd {
        point: Point,
        threshold: f64,
        modifiers: u32,
    },
    PressHandlerBegin {
        point: Point,
        replacing: bool,
    },
    PressHandlerEnd {
        point: Option<Point>,
    },
    CancelScroll,
    DoubleTap {
        point: Point,
        clicks: u32,
    },
    Pinch {
        kind: Pinch,
        point: Point,
        phase: Phase,
        amount: f64,
    },
    CancelPinches,
    /// Whether the batch is only for `windowInput`, or was already told to it.
    Overheard(bool),

    Hover {
        point: Point,
        leave_local: Option<Point>,
        content_changed: bool,
    },
    HoverAction { point: Option<Point>, slide: Option<(u32, f64)> },
    LeaveLook,
    LeaveHover(Point),
    Finger {
        event: FingerEvent,
        point: Point,
        reach: Reach,
    },
    Wheel {
        point: Point,
        dx: f64,
        dy: f64,
        phase: Phase,
        momentum: Phase,
        precise: bool,
        modifiers: u32,
        inverted: bool,
    },
    PagerWheel {
        point: Point,
        dx: f64,
        dy: f64,
        phase: Phase,
        momentum: Phase,
        inverted: bool,
    },
    WheelRules {
        rolls: bool,
        embedded: bool,
    },
    LiftSpeed {
        velocity: Point,
    },
    /// Whether the window lets a list stretch past its end (`LoomView.scrollElasticity`).
    HostBounces(bool),
    HostTrackpad(&'a loom_motion::ScrollEvent),
    /// Whether the host ends a scroll that no lift ends once the wheel has been quiet (`Screen.endsScrollAtRest`).
    HostRests(bool),
    /// A pull that a host above this page left unclaimed, to stretch the list under `point`.
    StretchEdge {
        point: Point,
        delta: f64,
        vertical: bool,
    },
    DropSwipe,
    /// What `Page::wheel_rows` decided, for hosts that scroll their lists themselves.
    StepRow(super::row_wheel::RowStep),
    CloseRows {
        animated: bool,
        /// Whether the rows leave at once, as with their window.
        drops: bool,
    },
    SwipeRules {
        late: bool,
        refused: [bool; 2],
    },
    WheelFrame,
    ScrollMotion {
        instance: u32,
        motion: super::stretch::Motion,
        bounces: bool,
    },
    TurnPage {
        instance: u32,
        direction: super::scroll::PageDirection,
    },
    ScrollBy {
        instance: u32,
        distance: f64,
    },
    RevealFocus,
    Focus(Option<u32>),
    Traverse {
        forward: bool,
    },
    Key(&'a str),
    Detached(u32),
}

impl Input<'_> {
    fn closes_tooltip(&self) -> bool {
        matches!(
            self,
            Self::Field(_)
                | Self::Press { .. }
                | Self::ClickPress { .. }
                | Self::BarPress { .. }
                | Self::DragBegin { .. }
                | Self::PressHandlerBegin { .. }
                | Self::Wheel { .. }
                | Self::Traverse { .. }
                | Self::Key(_)
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TimedInput<'a> {
    pub time: f64,
    pub event: Input<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    ScrollByKey {
        instance: u32,
        step: f64,
        glides: bool,
    },
    SwipeDrag {
        instance: u32,
        report: super::swipe::Report,
    },
    RowSwipe(super::reveal::Gesture),
    RevealOption(super::reveal::Choice),
    Swipe {
        instance: u32,
        action: ActionId,
        direction: i32,
    },
    Pick {
        instance: u32,
        index: usize,
    },
    TouchColor {
        instance: u32,
        touch: ColorTouch,
    },
    TouchTitles {
        instance: u32,
        touch: Touch,
    },
    ChooseToken {
        instance: u32,
        token: Option<super::token_input::TokenKey>,
    },
    RemoveToken {
        instance: u32,
        id: Option<i64>,
    },
    ContextMenu {
        instance: u32,
        action: ActionId,
        local: Point,
        window: Point,
        segment: Option<usize>,
    },
    Slider {
        instance: u32,
        value: f64,
    },
    ChartRange {
        instance: u32,
        range: [f64; 2],
    },
    ChartSeries {
        instance: u32,
        visible: [u64; 4],
    },
    ChartZoom {
        instance: u32,
        x: f64,
        index: usize,
    },
    ChartZoomOut {
        instance: u32,
    },
    Scrub {
        instance: u32,
        action: ActionId,
        phase: super::tracking::Phase,
        value: Option<f64>,
    },
    Preview {
        instance: u32,
        fraction: Option<f64>,
    },
    EndSwitchPreview {
        instance: u32,
    },
    SwitchPreview {
        instance: u32,
        side: bool,
        offset: f64,
    },
    Turn {
        instance: u32,
        toggle: u32,
        side: bool,
        local: Point,
    },
    Focus(Option<u32>),
    DoubleTap {
        instance: u32,
        action: ActionId,
        local: Point,
    },
    Pinch {
        kind: Pinch,
        instance: u32,
        action: ActionId,
        amount: f64,
        local: Point,
        ended: bool,
        cancelled: bool,
    },
    Activate {
        instance: u32,
        local: Option<Point>,
    },
    Adjust {
        instance: u32,
        direction: i32,
    },
    Hold {
        instance: u32,
        action: ActionId,
    },
    OpenLink {
        instance: u32,
        link: u32,
    },
    Uncover {
        instance: u32,
        size: [f64; 2],
    },
    Hover {
        instance: u32,
        action: ActionId,
        inside: bool,
        local: Option<Point>,
    },
    LeaveHovered,
    LeavePressed(Point),
    LeaveDragged(DragReport),
    LeavePinch {
        kind: Pinch,
        source: RemovedPointer,
        amount: f64,
        local: Point,
        began: bool,
        ended: bool,
        cancelled: bool,
    },
    PanelPlacement {
        identity: u64,
        transform: [f64; 6],
    },
    SearchHoverAgain,
    HoverColor(Option<u32>),
    HoverContent(Option<u32>),
    PressLook(Option<u32>),
    Finger(FingerStep),
    Scroll {
        instance: u32,
        offset: f64,
        sticks_to_bottom: bool,
    },
    Wheel {
        instance: u32,
        action: ActionId,
        delta: Point,
        local: Point,
        phase: Phase,
        momentum: Phase,
        time: f64,
        precise: bool,
        modifiers: u32,
        inverted: bool,
    },
    Consumed,
    Drag {
        instance: u32,
        action: ActionId,
        report: DragReport,
    },
    PressHandler {
        instance: u32,
        action: ActionId,
        pressed: bool,
        local: Point,
    },
}

struct Press {
    tracking: Tracking,
    instance: u32,
    state: PointerPress,
    due: Option<f64>,
}

#[derive(Default)]
pub struct Controls {
    pub(crate) switch_choices: Vec<super::widgets::ToggleChoice>,
    dynamics: super::stretch::Dynamics,
    pub(super) edge: Option<super::edge::Edge>,
    scrub: super::seek::ScrubState,
    pub(super) steps: Steps,
    pub(crate) reduces_motion: bool,
    pub(crate) mac_wheel: bool,
    pub(crate) reduces_transparency: bool,
    pub(crate) walk: HitWalk,
    press: Option<Press>,
    pub(super) links: LinkPress,
    hover: Option<u32>,
    pub(crate) keeps_hovered: bool,
    pub(crate) looks_again: bool,
    rests_at: Option<Point>,
    pressed_at_rest: bool,
    hover_is_removed: bool,
    hover_point: Point,
    hover_color: Option<u32>,
    hover_content: Option<u32>,
    pub(crate) covered: Option<crate::identity::InstanceId>,
    press_look: Option<u32>,
    press_point: Option<(u32, Point)>,
    scroll: ScrollRoute,
    pub(super) wheel_router: super::chain::Router,
    wheel_chain: Vec<super::chain::Target>,
    pub(crate) wheel_owner: Option<u32>,
    pub(super) trackpad: Option<loom_motion::GestureVelocity>,
    wheel_field: Option<crate::identity::InstanceId>,
    pub(crate) wheel_list: Option<u32>,
    pub(crate) editor_wheel: Option<super::chain::Target>,
    rolls_wheel: bool,
    wheel_in_child: bool,
    pub(super) lift_speed: Point,
    pub(super) host_stops_bounce: bool,
    pub(super) host_rests: bool,
    late_swipe: bool,
    refused_swipes: [bool; 2],
    drops_swipe: bool,
    wheel_roll: Option<(u32, super::scroll::WheelRoll)>,
    title_wheel: super::segments_wheel::TitleWheel,
    wheel_lifted: bool,
    pub(super) wheel_pulled: bool,
    pub(super) wheel_phased: bool,
    pub(super) wheel_held: bool,
    host_wheel: bool,
    handler_glide: Option<Point>,
    wheel_heard: Option<crate::identity::InstanceId>,
    wheel_left: Vec<crate::identity::InstanceId>,
    pub(super) glide: Option<super::edge::Glide>,
    view_swipe: Option<(u32, f64)>,
    row_swipe: Option<super::reveal::Gesture>,
    pub(super) open_rows: Vec<(crate::identity::InstanceId, bool, [super::swipe::Resume; 2])>,
    pub(super) passed_row: Option<super::reveal::Gesture>,
    pub(super) streaming_row: bool,
    pub(super) streamed_turn: Option<super::row_wheel::RowTurn>,
    pub(super) row_stream: super::swipe::Stream,
    pub(super) row_wheel: super::row_wheel::RowWheel,
    pub(super) scroll_point: Point,
    pinch_point: Point,
    pinches: [PinchTarget; 2],
    drag: Option<DragGesture>,
    removed_drag: Option<DragGesture>,
    drag_anchor: Option<crate::session::LazyAnchor>,
    drag_origin: Option<OriginState>,
    press_handler: Option<(u32, Point, Point)>,
    removed_press_handler: Option<(Point, Point)>,
    press_anchor: Option<crate::session::LazyAnchor>,
    press_origin: Option<OriginState>,
    finger: FingerDrag,
    pub focus: Option<u32>,
    pub(crate) focus_is_removed: bool,
    focus_follower: Option<InstanceId>,
    pub(crate) host_tab_path: Vec<(u32, InstanceId)>,
    pub(crate) has_marked_text: bool,
    pub(crate) pending_field: Option<usize>,
    pub(crate) tips: Option<TooltipState>,
    pub(crate) bars: super::scroll_bar::Bars,
    pub(super) bar_scale: f64,
    bar_time: f64,
    bars_are_frozen: bool,
    pub(crate) defer_bar_page: bool,
    holds_shift: bool,
    keeps_page: bool,
    repeats_key: bool,
    pointer: Option<Point>,
    pub(crate) keys_scroll: KeysScroll,
    pub(super) changes: Vec<Change>,
    live_scrolls: Vec<LiveScrollStep>,
    live_scroll_cancelled: bool,
    pub(crate) paging: super::paging::Paging,
    pub(crate) paging_pager: Option<crate::identity::InstanceId>,
    pager_step: Option<PagerStep>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum PagerAction {
    Begin(f64),
    Track(f64),
    Cancel,
    Release(f64),
    End,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PagerStep {
    pub pager: crate::identity::InstanceId,
    pub action: PagerAction,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LiveScrollStep {
    pub identity: crate::identity::InstanceId,
    pub before: f64,
    pub after: f64,
    pub precise: bool,
    pub elastic: bool,
    pub ends_after: bool,
    pub held: bool,
    pub time: f64,
}

pub(super) enum StepHook<'a, 'b> {
    PressTarget(u32, InstanceId, bool),
    Input {
        walk: &'a mut HitWalk,
        scene: &'a Scene<'b>,
        input: &'a TimedInput<'b>,
        links: &'a mut LinkPress,
        changes: &'a mut Vec<Change>,
        keeps_focus: bool,
    },
    CloseSwipes {
        time: f64,
        lifted: Option<super::reveal::Gesture>,
    },
    DocumentKey {
        key: &'b str,
        shift: bool,
        repeated: bool,
    },
}

impl Target {
    pub(super) fn hover_mask(&self) -> u8 {
        u8::from(self.on_hover.is_some())
            | (u8::from(self.hover_color) << 1)
            | (u8::from(self.state_content) << 2)
            | (u8::from(self.scrub_hover) << 3)
            | (u8::from(self.tooltip.is_some()) << 6)
    }
}

pub(super) fn pressed(walk: &mut HitWalk, scene: &Scene<'_>, p: Point) -> Option<Hit> {
    let mut cover = NativeCover::new(scene.tree.nodes.iter().any(|node| node.above_natives));
    let mut selectable = false;
    let mut control = None;
    let first = walk.first(&scene.tree, scene.root, p, |hit| {
        let Some(t) = scene.targets.get(hit.instance as usize) else {
            return false;
        };
        if t.code_cells != 0 {
            let frame = crate::model::Frame { x: 0., y: 0., ..scene.tree.nodes[hit.instance as usize].frame };
            if super::code_entry::CodeCells::new(frame, t.code_cells).index(hit.point).is_none() {
                return false;
            }
        }
        if cover.hides(scene.tree.nodes, scene.targets, hit.instance, |_| true) {
            return false;
        }
        if control.is_none() && t.takes_press() && (!selectable || t.keeps_press()) {
            control = Some(hit);
        }
        selectable |= t.is_text && t.selectable;
        t.takes_press_first
    });
    let is_free = |hit: &Hit| !scene.targets[hit.instance as usize].control.busy;
    first.filter(is_free).or(control.filter(is_free))
}

impl Scene<'_> {
    pub(crate) fn visible_scroll(&self, id: u32) -> Option<ScrollPosition> {
        self.targets.get(id as usize)?.scroll.filter(|_| !is_hidden(self.tree.nodes, id))
    }

    fn drag_shape(&self, instance: u32) -> DragShape {
        let (Some(target), Some(node)) = (self.targets.get(instance as usize), self.tree.nodes.get(instance as usize)) else {
            return DragShape::default();
        };
        DragShape { threshold: target.drag_threshold, width: node.frame.width, rtl: target.rtl }
    }

    fn origin_state(&self, instance: u32, point: Point, local: Point) -> OriginState {
        let (Some(target), Some(node)) = (self.targets.get(instance as usize), self.tree.nodes.get(instance as usize)) else {
            return OriginState::default();
        };
        let active = !target.control.disabled && !target.control.busy;
        OriginState {
            geom: OriginGeometry {
                origin: Point {
                    x: point.x - local.x,
                    y: point.y - local.y,
                },
                width: node.frame.width,
                rtl: target.rtl,
                mirrored: target.mirrored_coordinates,
            },
            can_pinch: [
                active && target.on_magnify.is_some(),
                active && target.on_rotate.is_some(),
            ],
        }
    }

    fn slider_hit(&self, hit: Hit) -> Option<(usize, Point)> {
        let index = self.sliders.binary_search_by_key(&hit.instance, |s| s.instance).ok()?;
        let control = self.targets[hit.instance as usize].control;
        Some((index, mirrored(self, hit.instance, control, hit.point)))
    }

    pub(crate) fn slide(&mut self, by: Option<(u32, f64)>) -> Option<(u32, Point)> {
        let (scroll, distance) = by?;
        let offset = self.tree.nodes.get_mut(scroll as usize)?.scroll_offset.as_mut()?;
        let place = *offset;
        offset.y += distance;
        Some((scroll, place))
    }

    pub(crate) fn put_back(&mut self, place: Option<(u32, Point)>) {
        if let Some((scroll, place)) = place {
            self.tree.nodes[scroll as usize].scroll_offset = Some(place);
        }
    }

    pub(super) fn token_position(&self, target: &Target) -> Option<ScrollPosition> {
        self.token_scrolls.get(target.token_scroll? as usize).copied()
    }

    pub(super) fn set_scroll_offset(
        &mut self,
        instance: u32,
        position: ScrollPosition,
    ) -> Option<(u32, Option<Point>)> {
        if self.targets[instance as usize].token_scroll.is_some() {
            return None;
        }
        let node = self.tree.nodes.get_mut(instance as usize)?;
        let before = node.scroll_offset;
        let offset = node.scroll_offset.get_or_insert_default();
        if position.horizontal {
            offset.x = position.value;
        } else {
            offset.y = position.value;
        }
        Some((instance, before))
    }
}

impl Controls {
    pub fn settling(&self) -> impl Iterator<Item = u32> + '_ {
        self.dynamics.settling()
    }

    pub fn hovered(&self) -> Option<u32> {
        self.hover
    }

    pub(crate) fn presses(&self) -> bool {
        self.press.is_some()
    }

    pub(crate) fn hold_deadline(&self) -> Option<f64> {
        self.press.as_ref()?.due
    }

    pub fn press_look(&self) -> Option<u32> {
        self.press_look
    }

    pub(crate) fn take_press_point(&mut self) -> Option<(u32, Point)> {
        self.press_point.take()
    }

    pub(crate) fn take_text_action(&mut self) -> Option<Box<super::text_actions::TextActionHit>> {
        self.links.tapped.take()
    }

    pub(crate) fn check_press_target(&mut self, window: bool, topmost: bool) {
        if let Some(press) = &mut self.press {
            press.state.checks_window_hit |= window;
            press.state.checks_topmost = topmost;
        }
    }

    pub(crate) fn window_press(&self) -> Option<u32> {
        let press = self.press.as_ref()?;
        press.state.checks_window_hit.then_some(press.instance)
    }

    pub(crate) fn presses_link(&self) -> bool {
        self.links.takes_press()
    }

    fn set_press_look(&mut self, id: Option<u32>) {
        if self.press_look != id {
            self.press_look = id;
            self.changes.push(Change::PressLook(id));
        }
    }

    pub(crate) fn ask_for_hover(&mut self) {
        if self.hover_is_removed {
            self.changes.push(Change::SearchHoverAgain);
        }
    }

    pub fn needs_hover_search(&self) -> bool {
        self.hover.is_none() && self.changes.contains(&Change::SearchHoverAgain)
    }

    pub(crate) fn report(&mut self, changes: Vec<Change>) {
        self.changes = changes;
    }

    pub(crate) fn drags(&self) -> bool {
        self.drag.as_ref().or(self.removed_drag.as_ref()).is_some_and(|drag| drag.active)
    }

    pub(crate) fn forget_drag(&mut self) {
        self.drag = None;
        self.removed_drag = None;
        self.drag_anchor = None;
        self.drag_origin = None;
    }

    /// Forgets the handler that left a wheel event, so the same event finds the next one around it.
    /// A gesture is left only by its first event.
    pub(crate) fn leave_wheel(&mut self, kept: &mut Vec<Change>) -> bool {
        let is_start = |change: &Change| matches!(change, Change::Wheel { phase: Phase::None | Phase::Began, momentum: Phase::None, .. });
        let Some(handler) = self.wheel_heard.take().filter(|_| self.changes.iter().any(is_start)) else { return false };
        self.wheel_left.push(handler);
        self.scroll = Default::default();
        kept.extend(self.changes.drain(..).filter(|change| !matches!(change, Change::Wheel { .. } | Change::Consumed)));
        true
    }

    pub(crate) fn end_leaving(&mut self, mut kept: Vec<Change>) {
        if self.wheel_left.is_empty() {
            return;
        }
        self.wheel_left.clear();
        kept.append(&mut self.changes);
        self.changes = kept;
    }

    pub(crate) fn holds_link(&self) -> bool {
        self.links.takes_press()
    }

    pub(super) fn changes_mut(&mut self) -> &mut [Change] {
        &mut self.changes
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    fn switch_below(&mut self, scene: &Scene<'_>, point: Point, owner: u32) -> Option<(u32, Point)> {
        let found = self.hit(scene, point, |_, t| t.control.kind == Kind::Toggle && !t.control.disabled)?;
        let mut id = found.instance;
        while id != owner {
            id = scene.tree.nodes.get(id as usize)?.parent.filter(|p| *p < id)?;
        }
        Some((found.instance, found.point))
    }

    pub fn kept_side(&self, id: crate::identity::InstanceId) -> Option<bool> {
        self.switch_choices.iter().find(|choice| choice.id == id).map(|choice| choice.side)
    }

    pub fn held_switch(&self) -> Option<(u32, Option<(bool, f64)>)> {
        let Tracking::Switch(drag, toggle) = self.press.as_ref()?.tracking else {
            return None;
        };
        Some((toggle, drag.dragged.then_some((drag.side, drag.offset))))
    }

    pub(crate) fn hit(
        &mut self,
        scene: &Scene<'_>,
        p: Point,
        check: impl Fn(u32, &Target) -> bool,
    ) -> Option<Hit> {
        self.walk
            .first(&scene.tree, scene.root, p, |h| {
                scene
                    .targets
                    .get(h.instance as usize)
                    .is_some_and(|t| check(h.instance, t))
            })
            .filter(|h| !scene.targets[h.instance as usize].control.busy)
    }

    fn drag_hit(&mut self, scene: &Scene<'_>, point: Point) -> Option<Hit> {
        let hit = self.hit(scene, point, |_, t| t.on_drag.is_some() && !t.control.disabled)?;
        (!self.yields(scene, hit.instance, point, false)).then_some(hit)
    }

    pub(crate) fn is_right_dragged(&self) -> bool {
        self.drag.as_ref().or(self.removed_drag.as_ref()).is_some_and(|drag| drag.button == Some(DragButton::Right))
    }

    pub(crate) fn left_drag_point(&self) -> Option<Point> {
        self.drag.as_ref().or(self.removed_drag.as_ref()).filter(|drag| drag.button != Some(DragButton::Right))?.last()
    }

    pub(crate) fn left_dragged(&self) -> Option<u32> {
        self.drag.as_ref().filter(|drag| drag.button != Some(DragButton::Right)).map(|drag| drag.instance)
    }

    fn right_drag_hit(&mut self, scene: &Scene<'_>, point: Point) -> Option<Hit> {
        let hit = self.hit(scene, point, |_, t| {
            !t.control.disabled && (t.on_menu.is_some() || t.on_drag.is_some() && t.reads_drag_button)
        })?;
        (scene.targets[hit.instance as usize].on_menu.is_none() && !self.yields(scene, hit.instance, point, false)).then_some(hit)
    }

    fn begin_drag(&mut self, scene: &Scene<'_>, point: Point, time: f64, button: DragButton) -> bool {
        let current = self.drag.as_ref().or(self.removed_drag.as_ref());
        if current.is_some_and(|drag| (drag.button == Some(DragButton::Right)) != (button == DragButton::Right) && (drag.active || button == DragButton::Right)) {
            return false;
        }
        self.forget_drag();
        let hit = match button {
            DragButton::Left => self.drag_hit(scene, point),
            DragButton::Right => self.right_drag_hit(scene, point),
        };
        let Some(hit) = hit else { return false };
        if pressed(&mut self.walk, scene, point).is_some_and(|p| scene.targets[p.instance as usize].keeps_drag()) {
            return false;
        }
        let mut drag = DragGesture::new(hit.instance, point, hit.point, Some(time));
        drag.shape = scene.drag_shape(hit.instance);
        drag.origin_shape = drag.shape;
        drag.button = scene.targets[hit.instance as usize].reads_drag_button.then_some(button);
        self.drag_origin = Some(scene.origin_state(hit.instance, point, hit.point));
        self.drag = Some(drag);
        true
    }

    pub(crate) fn finger_targets(&mut self, scene: &Scene<'_>, point: Point, in_scroll: bool, session: &crate::session::Session<'_>) -> super::gesture::Targets {
        let control = pressed(&mut self.walk, scene, point).and_then(|hit| {
            let at = hit.instance as usize;
            Some((crate::layout::tree::Kind::from_code(session.instances()[at].kind)?, scene.targets[at].control.disabled))
        });
        let mut targets = super::gesture::Targets { control, ..Default::default() };
        if let Some(hit) = self.drag_hit(scene, point) {
            targets.draggable = true;
            targets.long_press = scene.targets[hit.instance as usize].control.long_press.is_some();
            targets.scrolling = in_scroll || self.hit(scene, point, |_, t| t.scrolls_content()).is_some();
            targets.menu = !targets.long_press && !targets.scrolling
                && self.hit(scene, point, |_, t| t.on_menu.is_some() && !t.control.disabled).is_some();
        }
        targets
    }

    pub(crate) fn menu_hit(&mut self, scene: &Scene<'_>, point: Point) -> Option<Hit> {
        let hit = self.hit(scene, point, |_, t| t.on_menu.is_some() && !t.control.disabled)?;
        (!self.yields(scene, hit.instance, point, false)).then_some(hit)
    }

    pub fn batch<'a>(
        &'a mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
    ) -> &'a [Change] {
        self.batch_with(scene, events, |_| false)
    }

    pub(super) fn batch_with(
        &mut self,
        scene: &mut Scene<'_>,
        events: &[TimedInput<'_>],
        mut intercept: impl FnMut(StepHook<'_, '_>) -> bool,
    ) -> &[Change] {
        self.changes.clear();
        self.walk.panel_hits.clear();
        if !scene.tree.panels.is_empty() {
            self.walk.panel_point = events.iter().rev().find_map(|input| match input.event {
                Input::ClickPress { point, .. }
                | Input::BarPress { point }
                | Input::Release { point, .. }
                | Input::Hover { point, .. }
                | Input::MovePress { point, .. }
                | Input::DragBegin { point, .. }
                | Input::DragMove { point, .. }
                | Input::DragEnd { point, .. }
                | Input::PagerWheel { point, .. }
                | Input::Wheel { point, .. } => Some(point),
                _ => None,
            });
        }
        self.live_scrolls.clear();
        self.live_scroll_cancelled = false;
        self.wheel_list = None;
        self.pager_step = None;
        self.holds_shift = false;
        self.keeps_page = false;
        self.repeats_key = false;
        self.links.begin_batch();
        self.pending_field = None;
        self.bar_time = events.first().map_or(self.bar_time, |input| input.time);
        self.follow_steps(scene, events);
        let mut keeps_focus = false;
        let mut is_held = false;
        for (position, input) in events.iter().enumerate() {
            is_held |= matches!(input.event, Input::MovePress { .. });
            let input = &mut input.clone();
            if let Input::Wheel {
                phase, momentum, ..
            } = input.event
            {
                self.begin_wheel(phase, momentum);
            }
            let rolls = matches!(input.event, Input::Wheel { .. });
            self.links.follow(&input.event);
            if matches!(input.event, Input::CancelScroll)
                || matches!(input.event, Input::Press { .. } | Input::ClickPress { .. } | Input::BarPress { .. })
                    && (self.wheel_lifted || self.wheel_owner.is_none())
            {
                if self.trackpad.take().is_some() && self.wheel_pulled {
                    self.drop_edge(scene);
                }
                self.stop_glide();
            }
            self.bar_time = input.time;
            self.aim_bar(scene, input.event, is_held);
            if let Some(tips) = &mut self.tips {
                match input.event {
                    Input::ContextMenu { .. } => tips.leave_for_menu(),
                    event if event.closes_tooltip() => tips.dismiss(),
                    _ => (),
                }
            }
            if (self.edge.is_some() || self.wheel_pulled) && self.follow_edge(scene, input) {
                continue;
            }
            if !rolls
                && intercept(StepHook::Input {
                    walk: &mut self.walk,
                    scene,
                    input,
                    links: &mut self.links,
                    changes: &mut self.changes,
                    keeps_focus,
                })
            {
                continue;
            }
            if self.follow_bar(scene, input.event) {
                if let Input::Release { point, cancelled, .. } = input.event {
                    self.show_bar(scene, Some(point));
                    if !cancelled {
                        self.hover(scene, point, None, true, true, input.time);
                    }
                }
                continue;
            }
            match input.event {
                Input::Field(update) => {
                    if let Some(id) = self.focus
                        && let Some(target) = scene.targets.get(id as usize)
                        && target.identity == update.identity
                        && target.control.kind == Kind::Field
                        && !target.control.disabled
                    {
                        self.pending_field = Some(position);
                        self.has_marked_text = update.edit.marked().is_some();
                    }
                }
                Input::RevealOption(choice) => {
                    if let Some(t) = scene.targets.get(choice.instance as usize)
                        && t.identity == choice.identity
                        && !t.control.busy
                        && !t.control.disabled
                        && t.reveal_edge.is_some()
                    {
                        self.changes.push(Change::RevealOption(choice));
                    }
                }
                Input::Pick { instance, index } => {
                    if let Some(t) = scene.targets.get(instance as usize)
                        && matches!(t.control.kind, Kind::Segments | Kind::StepSlider)
                        && !t.control.disabled
                        && !t.control.busy
                    {
                        self.changes.push(Change::Pick { instance, index });
                    }
                }
                Input::ContextMenu { point, segments } => {
                    if self.begin_drag(scene, point, input.time, DragButton::Right) {
                        self.changes.push(Change::Consumed);
                    } else if let Some(hit) = self.menu_hit(scene, point) {
                        let t = scene.targets[hit.instance as usize];
                        if let Some(action) = t.on_menu {
                            let segment = match segments.filter(|(id, ..)| *id == hit.instance) {
                                _ if t.control.kind != Kind::Segments => None,
                                Some((_, x, slots)) => slots.iter().position(|f| x >= f.x && x < f.x + f.width),
                                None => ChoiceInput::find(scene.choices, hit.instance)
                                    .and_then(|choice| choice.title(choice.on_titles(mirrored(scene, hit.instance, t.control, hit.point)))),
                            };
                            self.changes.push(Change::ContextMenu {
                                instance: hit.instance,
                                action,
                                local: hit.point,
                                window: point,
                                segment,
                            });
                        }
                    }
                }
                Input::BarPress { point } => {
                    if self.press_bar(scene, point, input.time) {
                        self.changes.push(Change::Consumed);
                    }
                }
                Input::Press { point } | Input::ClickPress { point, .. } => {
                    self.clear_tab_place();
                    self.cancel_tracking(scene);
                    if self.drag.as_ref().is_some_and(|drag| drag.button == Some(DragButton::Right) && !drag.active) {
                        self.forget_drag();
                    }
                    if self.press_bar(scene, point, input.time) {
                        continue;
                    }
                    let clicks = if let Input::ClickPress { clicks, .. } = input.event {
                        if let Some(id) = self.focus
                            && scene
                                .targets
                                .get(id as usize)
                                .is_some_and(|t| t.control.kind != Kind::Field)
                            && !keeps_focus && !scene.declines_focus_at(&mut self.walk, point)
                        {
                            self.set_focus(None);
                        }
                        clicks
                    } else {
                        1
                    };
                    if !self.links.uncovers()
                        && let Some(hit) = pressed(&mut self.walk, scene, point)
                        && let t = scene.targets[hit.instance as usize]
                        && t.takes_press()
                    {
                        if clicks > 1 && t.table_row_activation && !t.keeps_press() {
                            continue;
                        }
                        if matches!(input.event, Input::ClickPress { .. }) {
                            intercept(StepHook::PressTarget(hit.instance, t.identity, false));
                        }
                        let state = PointerPress::new(t.control, point, t.checks_window);
                        if t.is_picker {
                            if t.picks_color() {
                                let instance = hit.instance;
                                self.changes.push(Change::TouchColor { instance, touch: ColorTouch::Press(hit.point) });
                                self.press = Some(Press { tracking: Tracking::Color, instance, state, due: None });
                            }
                            continue;
                        }
                        let switch = match t.control.kind {
                            Kind::Toggle if !t.control.disabled => Some((hit.instance, hit.point)),
                            Kind::Toggle => None,
                            _ => self.switch_below(scene, point, hit.instance),
                        };
                        let tracking = match t.control.kind {
                            _ if switch.is_some() => {
                                let Some((toggle, at)) = switch else { continue };
                                let below = scene.targets[toggle as usize];
                                if toggle != hit.instance {
                                    self.forget_drag();
                                }
                                let shown = below.chosen.unwrap_or(below.toggled);
                                let drag = super::widgets::ToggleDrag::new(at, shown, below.toggled);
                                Tracking::Switch(drag, toggle)
                            }
                            Kind::Slider => {
                                let Some((index, p)) = scene.slider_hit(hit) else {
                                    continue;
                                };
                                if matches!(input.event, Input::ClickPress { clicks: 1, .. }) {
                                    self.move_scrub_hover(scene, t.scrub_hover.then_some((index, p)));
                                }
                                let Some(slide) = scene.sliders[index].press(
                                    p,
                                    clicks,
                                    scene.scale,
                                    &mut self.scrub,
                                    &mut self.changes,
                                ) else {
                                    continue;
                                };
                                Tracking::Slider(slide)
                            }
                            Kind::Segments | Kind::StepSlider
                                if !t.control.disabled && !t.control.busy =>
                            {
                                let choice = ChoiceInput::find(scene.choices, hit.instance);
                                let p = mirrored(scene, hit.instance, t.control, hit.point);
                                match choice {
                                    Some(c) if t.control.kind == Kind::StepSlider => {
                                        if self.steps.press(t.identity, c, p, self.effects(), input.time) {
                                            Tracking::Steps
                                        } else {
                                            Tracking::None
                                        }
                                    }
                                    Some(c) if state.activates_on_press => {
                                        if let Some(index) = c.title(c.on_titles(p)) {
                                            let instance = hit.instance;
                                            self.changes.push(Change::Pick { instance, index });
                                        }
                                        Tracking::None
                                    }
                                    Some(c) => c.hold(c.on_titles(p), input.time).map_or(Tracking::None, |titles| {
                                        let (instance, touch) = (hit.instance, Touch::Press(c.on_titles(p)));
                                        self.changes.push(Change::TouchTitles { instance, touch });
                                        Tracking::Titles(Box::new(titles))
                                    }),
                                    None => Tracking::None,
                                }
                            }
                            _ => Tracking::None,
                        };
                        self.press = Some(Press {
                            tracking,
                            instance: hit.instance,
                            state,
                            due: t
                                .control
                                .hold_delay(0.35)
                                .filter(|_| t.control.kind != Kind::Field && !self.links.takes_press())
                                .map(|delay| input.time + delay),
                        });
                        if t.press_feedback || t.state_content && !t.control.disabled {
                            self.press_point = Some((hit.instance, hit.point));
                            self.set_press_look(Some(hit.instance));
                        }
                        if state.activates_on_press
                            && t.control.can_activate()
                            && !matches!(t.control.kind, Kind::Field | Kind::Segments | Kind::ChartPreview | Kind::ChartLegend)
                        {
                            self.changes.push(Change::Activate {
                                instance: hit.instance,
                                local: Some(hit.point),
                            });
                        }
                    }
                }
                Input::MovePress { point, threshold } => {
                    let effects = self.effects();
                    if let Some((_, last, _)) = &mut self.press_handler {
                        *last = point;
                    } else if let Some((last, _)) = &mut self.removed_press_handler {
                        *last = point;
                    }
                    if let Some(id) = self.press.as_ref().map(|p| p.instance)
                        && let Some(t) = scene.targets.get(id as usize)
                        && (t.press_feedback || t.state_content)
                    {
                        let shown = (!t.control.disabled || t.press_feedback && t.control.kind != Kind::Button)
                            && self.hit(scene, point, |i, _| i == id).is_some();
                        self.set_press_look(shown.then_some(id));
                    }
                    if let Some(press) = &mut self.press {
                        let threshold = self.drag.as_ref()
                            .and_then(|drag| scene.targets.get(drag.instance as usize)?.drag_threshold)
                            .unwrap_or(threshold);
                        press.state.travel.move_to(point, threshold);
                        let id = press.instance;
                        if let Some(&t) = scene.targets.get(id as usize)
                            && !matches!(press.tracking, Tracking::None)
                            && let Some(mut p) =
                                self.walk.local_point(&scene.tree, scene.root, id, point)
                        {
                            let frame = scene.tree.nodes[id as usize].frame;
                            let choice = ChoiceInput::find(scene.choices, id);
                            if let Tracking::Switch(_, toggle) = press.tracking {
                                if let Some(&below) = scene.targets.get(toggle as usize)
                                    && let Some(p) = self.walk.local_point(&scene.tree, scene.root, toggle, point)
                                {
                                    press.tracking.toggle(below, p, &mut self.changes);
                                }
                            } else if let Tracking::Titles(titles) = &mut press.tracking {
                                let p = mirrored(scene, id, t.control, p);
                                if !press.state.held
                                    && let Some(choice) = choice
                                {
                                    let p = choice.on_titles(p);
                                    choice.drag(titles, p, input.time);
                                    let (instance, touch) = (id, Touch::Drag(p));
                                    self.changes.push(Change::TouchTitles { instance, touch });
                                }
                            } else if let Tracking::Steps = press.tracking {
                                let p = mirrored(scene, id, t.control, p);
                                if let Some(choice) = choice {
                                    self.steps.drag(t.identity, choice, p, effects, input.time);
                                }
                            } else if let Tracking::Color = press.tracking {
                                if t.picks_color() {
                                    self.changes.push(Change::TouchColor { instance: id, touch: ColorTouch::Drag(p) });
                                }
                            } else if let Tracking::Slider(slide) = &mut press.tracking {
                                if t.control.mirrored {
                                    p.x = frame.width - p.x;
                                }
                                if let Some(slider) = SliderInput::find(scene.sliders, id) {
                                    slide.moved(slider, p, &mut self.scrub, &mut self.changes);
                                }
                            }
                        }
                    }
                }
                Input::CheckHold {
                    point,
                    window_hit,
                    shown,
                } => {
                    if let Some(press) = &mut self.press
                        && press.due.is_some_and(|time| input.time >= time)
                    {
                        press.due = None;
                        let still = if press.state.checks_window_hit {
                            window_hit && press.state.travel.allows_window_hold(point)
                                && (!press.state.checks_topmost || pressed(&mut self.walk, scene, point).is_some_and(|h| h.instance == press.instance))
                        } else {
                            press.state.travel.allows_long_press(point)
                        };
                        if still
                            && let Some(t) = scene.targets.get(press.instance as usize)
                            && scene.above(press.instance).all(|id| !scene.tree.nodes[id as usize].hidden)
                            && let Some(action) = press.state.hold(t.control, shown)
                        {
                            if t.control.delay.is_some()
                                && let Some(drag) = self.drag.as_mut()
                            {
                                let mut id = press.instance;
                                loop {
                                    if id == drag.instance {
                                        drag.active = true;
                                        break;
                                    }
                                    let Some(parent) = scene
                                        .tree
                                        .nodes
                                        .get(id as usize)
                                        .and_then(|n| n.parent)
                                        .filter(|p| *p < id)
                                    else {
                                        break;
                                    };
                                    id = parent;
                                }
                            }
                            self.changes.push(Change::Hold {
                                instance: press.instance,
                                action,
                            });
                        }
                    }
                }
                Input::Release {
                    point,
                    window_local,
                    cancelled,
                } => {
                    self.set_press_look(None);
                    let Some(press) = self.press.take() else {
                        continue;
                    };
                    let Some(t) = scene.targets.get(press.instance as usize) else {
                        continue;
                    };
                    let c = t.control;
                    let id = press.instance;
                    if let Tracking::Color = press.tracking {
                        let touch = if cancelled || !t.picks_color() || self.walk.local_point(&scene.tree, scene.root, id, point).is_none() {
                            ColorTouch::Cancel
                        } else {
                            ColorTouch::Release
                        };
                        self.changes.push(Change::TouchColor { instance: id, touch });
                        continue;
                    }
                    if let Tracking::Slider(slide) = press.tracking {
                        if let Some(slider) = SliderInput::find(scene.sliders, id) {
                            slider.scrubber.detached = is_hidden(scene.tree.nodes, id);
                            let local = if cancelled {
                                None
                            } else {
                                self.walk
                                    .local_point(&scene.tree, scene.root, id, point)
                                    .map(|mut p| {
                                        if c.mirrored {
                                            p.x = scene.tree.nodes[id as usize].frame.width - p.x;
                                        }
                                        p
                                    })
                            };
                            if slider.scrubber.disabled || slider.scrubber.busy {
                                self.rests_at = None;
                            }
                            slide.finish(slider, local, &mut self.scrub, &mut self.changes);
                        }
                        continue;
                    }
                    if let Tracking::Steps = press.tracking {
                        if cancelled || c.busy || c.disabled || is_hidden(scene.tree.nodes, id) {
                            self.steps.cancel();
                        } else {
                            let choice = ChoiceInput::find(scene.choices, id);
                            self.steps.release(t.identity, choice, self.effects(), input.time);
                        }
                        continue;
                    }
                    if let Tracking::Switch(d, toggle) = &press.tracking
                        && d.dragged
                    {
                        self.changes.push(Change::EndSwitchPreview { instance: *toggle });
                        if is_hidden(scene.tree.nodes, *toggle) {
                            continue;
                        }
                    }
                    let activated = if t.table_row_activation { c.tap_on_press } else { press.state.activates_on_press };
                    if cancelled
                        || self.links.takes_press()
                        || press.state.held
                        || activated
                        || !c.can_activate()
                    {
                        continue;
                    }
                    if let Tracking::Titles(titles) = press.tracking {
                        if let Some(choice) = ChoiceInput::find(scene.choices, id)
                            && let Some(p) =
                                self.walk.local_point(&scene.tree, scene.root, id, point)
                        {
                            let p = choice.on_titles(mirrored(scene, id, c, p));
                            let (instance, touch) = (id, Touch::Release(p));
                            self.changes.push(Change::TouchTitles { instance, touch });
                            if let Some(index) = choice.release(*titles, p, input.time) {
                                self.changes.push(Change::Pick { instance, index });
                            }
                        }
                        continue;
                    }
                    if let Some(node) = scene.tree.nodes.get(id as usize)
                        && let Tracking::Switch(_, toggle) = press.tracking
                        && let Some(&below) = scene.targets.get(toggle as usize)
                        && press.tracking.release_toggle(
                            id,
                            c,
                            below,
                            Point {
                                x: node.frame.width,
                                y: node.frame.height,
                            },
                            &mut self.changes,
                        )
                    {
                        continue;
                    }
                    if matches!(
                        c.kind,
                        Kind::Field
                            | Kind::Segments
                            | Kind::Slider
                            | Kind::StepSlider
                            | Kind::ChartPreview
                            | Kind::ChartLegend
                    ) {
                        continue;
                    }
                    if press.state.travel.is_drag
                        && (c.kind != Kind::Toggle || c.disabled)
                    {
                        continue;
                    }
                    if press.state.checks_topmost && pressed(&mut self.walk, scene, point).is_none_or(|hit| hit.instance != id) {
                        continue;
                    }
                    let local = if press.state.checks_window_hit {
                        window_local
                    } else {
                        self.hit(scene, point, |id, _| id == press.instance)
                            .map(|h| h.point)
                    };
                    if let Some(local) = local {
                        let change = match press.tracking {
                            Tracking::Switch(_, toggle) if toggle != id => {
                                let switch = scene.targets[toggle as usize];
                                Change::Turn {
                                    instance: id,
                                    toggle,
                                    side: !switch.chosen.unwrap_or(switch.toggled),
                                    local,
                                }
                            }
                            _ => Change::Activate {
                                instance: id,
                                local: Some(local),
                            },
                        };
                        self.changes.push(change);
                    }
                }
                Input::ReportSteps | Input::Leave => {
                    let Self { steps, changes, .. } = self;
                    let until = if matches!(input.event, Input::Leave) { f64::INFINITY } else { input.time };
                    steps.report(until, |id, index| {
                        if let Some(at) = scene.targets.iter().position(|t| t.identity == id) {
                            let instance = at as u32;
                            changes.push(Change::Pick { instance, index });
                        }
                    });
                }
                Input::DragBegin { point } => {
                    self.begin_drag(scene, point, input.time, DragButton::Left);
                }
                Input::RightDragBegin { point } => {
                    if self.begin_drag(scene, point, input.time, DragButton::Right) {
                        self.changes.push(Change::Consumed);
                    }
                }
                Input::DragMove {
                    point,
                    threshold,
                    modifiers,
                }
                | Input::DragEnd {
                    point,
                    threshold,
                    modifiers,
                } => {
                    let ended = matches!(input.event, Input::DragEnd { .. });
                    if let Some(drag) = &mut self.drag
                        && let Some(t) = scene.targets.get(drag.instance as usize)
                        && let Some(action) = t.on_drag
                        && let Some(report) = {
                            drag.shape = scene.drag_shape(drag.instance);
                            if self
                                .drag_anchor
                                .as_ref()
                                .is_none_or(|anchor| t.identity == anchor.origin)
                            {
                                drag.origin_shape = drag.shape;
                                if let Some(local) = self.walk.local_point(&scene.tree, scene.root, drag.instance, point) {
                                    self.drag_origin = Some(scene.origin_state(drag.instance, point, local));
                                }
                            }
                            drag.sample(point, threshold, ended, input.time, modifiers)
                        }
                    {
                        self.changes.push(Change::Drag {
                            instance: drag.instance,
                            action,
                            report,
                        });
                        if let Some(press) = &mut self.press {
                            press.due = None;
                            if matches!(press.tracking, Tracking::None) {
                                self.press = None;
                                self.set_press_look(None);
                            }
                        }
                    }
                    if let Some(drag) = &mut self.removed_drag
                        && let Some(report) = drag.sample(point, threshold, ended, input.time, modifiers)
                    {
                        self.changes.push(Change::LeaveDragged(report));
                    }
                    if ended {
                        self.forget_drag();
                    }
                }
                Input::HostPress { keeps_focus: keep } => keeps_focus = keep,
                Input::PressHandlerBegin { point, replacing } => {
                    if (self.press_handler.is_some() || self.removed_press_handler.is_some()) && !replacing {
                        continue;
                    }
                    if replacing {
                        self.end_press_handler(scene, None);
                    }
                    if scene.bar_at(&mut self.walk, point).is_some() { continue; }
                    let button = pressed(&mut self.walk, scene, point);
                    if !button.is_some_and(|hit| scene.targets[hit.instance as usize].keeps_press())
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                        t.on_press.is_some() && !t.control.disabled
                    }) && !self.yields(scene, hit.instance, point, false)
                        && let Some(action) = scene.targets[hit.instance as usize].on_press
                    {
                        let local =
                            self.walk
                                .press_point(scene, hit.instance, point, Some(hit.point))
                                .unwrap_or_default();
                        if let Some(button) = button {
                            intercept(StepHook::PressTarget(button.instance, scene.targets[button.instance as usize].identity, true));
                        }
                        self.removed_press_handler = None;
                        self.press_anchor = None;
                        self.press_origin = Some(scene.origin_state(hit.instance, point, local));
                        self.press_handler = Some((hit.instance, point, local));
                        self.changes.push(Change::PressHandler {
                            instance: hit.instance,
                            action,
                            pressed: true,
                            local,
                        });
                    }
                }
                Input::PressHandlerEnd { point } => self.end_press_handler(scene, point),
                Input::DoubleTap { point, clicks } => {
                    let pressed = self.press.as_ref().and_then(|press| scene.targets.get(press.instance as usize));
                    if clicks == 2
                        && !self.drags()
                        && !self.press.as_ref().is_some_and(|press| press.state.travel.is_drag)
                        && !pressed.is_some_and(|t| t.control.keeps_double_click())
                        && scene.bar_at(&mut self.walk, point).is_none()
                        && let Some(hit) = self.hit(scene, point, |_, t| {
                            t.picks_color() || t.on_double_tap.is_some() && !t.control.disabled
                        })
                        && let Some(action) = scene.targets[hit.instance as usize].on_double_tap
                    {
                        self.changes.push(Change::DoubleTap {
                            instance: hit.instance,
                            action,
                            local: hit.point,
                        });
                    }
                }
                Input::Pinch {
                    kind,
                    point,
                    phase,
                    amount,
                } => self.pinch(scene, kind, point, phase, amount),
                Input::CancelPinches => {
                    self.pinch(
                        scene,
                        Pinch::Magnify,
                        self.pinch_point,
                        Phase::Cancelled,
                        0.,
                    );
                    self.pinch(scene, Pinch::Rotate, self.pinch_point, Phase::Cancelled, 0.);
                }
                Input::CancelScroll => {
                    self.live_scroll_cancelled = true;
                    self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    self.view_swipe = None;
                    self.wheel_router.reset();
                    self.wheel_owner = None;
                    self.title_wheel = Default::default();
                    self.paging.reset();
                    if let Some(pager) = self.paging_pager.take() {
                        self.pager_step = Some(PagerStep {
                            pager,
                            action: PagerAction::End,
                        });
                    }
                    if let Some(instance) = self.scroll.cancel()
                        && let Some(t) = scene.targets.get(instance as usize)
                        && !t.control.disabled
                        && let Some(action) = t.on_scroll
                        && let Some(local) = self.logical_local(scene, instance, self.scroll_point)
                    {
                        self.changes.push(Change::Wheel {
                            instance,
                            action,
                            delta: Point {
                                x: if t.rtl { -0. } else { 0. },
                                y: 0.,
                            },
                            local,
                            phase: Phase::Cancelled,
                            momentum: Phase::None,
                            time: input.time,
                            precise: true,
                            modifiers: 0,
                            inverted: false,
                        });
                    }
                }
                Input::ForgetScrub => self.scrub.clear_active(),
                Input::CancelPress => {
                    let was_bar = self.holds_bar();
                    self.forget_drag();
                    self.cancel_tracking(scene);
                    if was_bar {
                        self.show_bar(scene, self.pointer);
                    }
                }
                Input::Hover {
                    point,
                    leave_local,
                    content_changed,
                } => {
                    if !is_held && !content_changed && self.press.is_some() {
                        self.cancel_tracking(scene);
                    }
                    let relights = content_changed || !is_held || self.presses_view(scene);
                    self.hover(scene, point, leave_local, content_changed, relights, input.time);
                }
                Input::HoverAction { point, slide } => {
                    self.leave_removed();
                    let place = scene.slide(slide);
                    let questions = if scene.sliders.is_empty() { 1 } else { 1 | 8 };
                    let targets = point.map_or_else(Default::default, |p| self.hover_targets(scene, p, questions).targets);
                    let [hit, _, _, scrubbed, ..] = targets.map(|t| t.map(|h| Hit { instance: h.instance, point: h.local }));
                    self.scrub_hover(scene, scrubbed);
                    self.hover_action(scene, hit, None, point, false);
                    scene.put_back(place);
                }
                Input::LeaveHover(point) => {
                    self.leave_removed();
                    self.hover_action(scene, None, None, Some(point), false);
                }
                Input::LeaveLook => {
                    self.set_press_look(None);
                    if let Some(tips) = &mut self.tips {
                        tips.aim(None, None, input.time);
                    }
                    if self.hover_color.take().is_some() {
                        self.changes.push(Change::HoverColor(None));
                    }
                    if self.hover_content.take().is_some() {
                        self.changes.push(Change::HoverContent(None));
                    }
                    self.scrub_hover(scene, None);
                }
                Input::Finger {
                    event,
                    point,
                    reach,
                } => self.finger.follow(
                    event,
                    point,
                    |_| reach,
                    |s| self.changes.push(Change::Finger(s)),
                ),
                Input::TurnPage { instance, .. }
                | Input::ScrollBy { instance, .. }
                | Input::ScrollMotion { instance, .. } => {
                    let Some(target) = scene.targets.get_mut(instance as usize) else {
                        continue;
                    };
                    let moved = match input.event {
                        Input::TurnPage { direction, .. } => {
                            let Some(scroll) = target.scroll.as_mut() else {
                                continue;
                            };
                            let Some(step) = scroll.turning(direction, Some(0.)) else {
                                continue;
                            };
                            self.dynamics.forget(instance);
                            scroll.move_by(step)
                        }
                        Input::ScrollBy { distance, .. } => {
                            self.dynamics.forget(instance);
                            target.scroll.as_mut().is_some_and(|s| s.move_by(distance))
                        }
                        Input::ScrollMotion {
                            motion, bounces, ..
                        } => self.dynamics.advance(
                            instance,
                            target,
                            motion,
                            input.time,
                            scene.scale,
                            bounces,
                        ),
                        _ => unreachable!(),
                    };
                    if moved && let Some(s) = target.scroll {
                        self.publish_scroll(scene, instance, s);
                    }
                }
                Input::RevealFocus => {
                    if let Some(id) = self.focus {
                        let scrolled = self.bars.scrolled;
                        scene.reveal_focus(id, |scene, instance, delta| {
                            if let Some(s) = scene.targets[instance as usize].scroll.as_mut()
                                && s.move_by(delta)
                            {
                                let state = *s;
                                self.dynamics.forget(instance);
                                self.publish_scroll(scene, instance, state);
                            }
                        });
                        self.bars.scrolled = scrolled;
                    }
                }
                Input::Wheel {
                    point,
                    dx,
                    dy,
                    phase,
                    momentum,
                    precise,
                    modifiers,
                    inverted,
                } => {
                    self.scroll_point = point;
                    let phased = phase != Phase::None || momentum != Phase::None && self.glide.is_none();
                    self.wheel_held = momentum == Phase::None && matches!(phase, Phase::MayBegin | Phase::Began | Phase::Changed);
                    let lifts = !std::mem::replace(&mut self.wheel_phased, phased)
                        && precise
                        && phase == Phase::Ended
                        && (dx, dy) == (0., 0.);
                    if momentum == Phase::None {
                        if phase == Phase::Cancelled && self.glide.is_some() {
                            self.stop_glide();
                        } else if !lifts {
                            self.glide = (!phased).then(Default::default);
                        }
                    } else if self.glide.is_some() {
                        if let Some(field) = self.turned_field(scene) {
                            self.turn_tokens(scene, field, -dy, momentum);
                        } else {
                            self.glide(scene, point, Point { x: dx, y: dy }, input.time);
                        }
                        continue;
                    }
                    if precise {
                        self.wheel_roll = None;
                    }
                    if precise
                        && momentum == Phase::None
                        && (self.continue_row_swipe(dx, inverted, phase, input.time)
                            || self.continue_view_swipe(scene, dx, phase, input.time))
                    {
                        continue;
                    }
                    if self.drops_swipe && precise && momentum == Phase::None {
                        if phase == Phase::None && self.wheel_router.locked(input.time) {
                            self.wheel_router.claim(input.time);
                            self.changes.push(Change::Consumed);
                            continue;
                        }
                        self.drops_swipe = false;
                    }
                    let field = if momentum == Phase::None {
                        self.tokens_under(scene, point, dx, dy)
                    } else {
                        self.turned_field(scene)
                    };
                    if field.is_none() && !self.paging.is_paging() && self.wheel_blocked(scene, point) {
                        self.changes.push(Change::Consumed);
                        continue;
                    }
                    let mut route = std::mem::take(&mut self.scroll);
                    let (target, resolved, mut owner, _) = route.bindings();
                    if self.host_wheel && momentum != Phase::None && target.is_some() {
                        route.route(Phase::Ended, Phase::None, || None);
                        owner = target;
                    }
                    let implicit = self.host_wheel && precise && phase == Phase::None && momentum == Phase::None;
                    let resolved = resolved && !(implicit && target.is_none() && self.host_rests && !self.wheel_router.locked(input.time));
                    if momentum == Phase::None && let Some(last) = self.handler_glide.take()
                        && let ScrollOutcome::Deliver { instance, phase, momentum } = route.route(Phase::None, Phase::Ended, || None)
                        && let Some(target) = scene.targets.get(instance as usize)
                        && !target.control.disabled
                        && let Some(action) = target.on_scroll
                        && let Some(local) = self.logical_local(scene, instance, last)
                    {
                        self.changes.push(Change::Wheel {
                            instance, action, delta: Point::default(), local, phase, momentum,
                            time: input.time, precise: true, modifiers, inverted,
                        });
                    }
                    if implicit && resolved && target.is_none() && self.wheel_handler(scene, point).is_some()
                        && self.wheel_container(scene, point).is_none()
                    {
                        self.scroll = route;
                        continue;
                    }
                    let handler_phase = if !implicit { phase } else if resolved { Phase::Changed } else { Phase::Began };
                    let handler_momentum = if self.host_wheel && owner.is_some() && momentum == Phase::Changed {
                        if self.handler_glide.replace(point).is_some() { momentum } else { Phase::Began }
                    } else {
                        self.handler_glide = None;
                        momentum
                    };
                    let outcome = route.route(handler_phase, handler_momentum, || {
                        if field.is_some() { None } else { self.wheel_handler(scene, point) }
                    });
                    self.scroll = route;
                    if momentum == Phase::None && (dx != 0. || dy != 0.) {
                        let taken = field.filter(|_| matches!(outcome, ScrollOutcome::Pass));
                        self.wheel_field = taken.map(|field| scene.targets[field as usize].identity);
                    }
                    match outcome {
                        ScrollOutcome::Pass => {
                            if phase == Phase::Cancelled || momentum == Phase::Cancelled {
                                let consumed = self.pager_wheel(
                                    scene,
                                    point,
                                    dx,
                                    dy,
                                    phase,
                                    momentum,
                                    inverted,
                                    input.time,
                                );
                                self.title_wheel = Default::default();
                                self.wheel_router.reset();
                                self.wheel_owner = None;
                                self.wheel_field = None;
                                if consumed {
                                    self.changes.push(Change::Consumed);
                                }
                            } else if lifts {
                                self.lift_wheel(scene, point, input.time);
                                if self.reduces_motion {
                                    self.stop_glide();
                                }
                                self.release_edge(scene, input.time);
                            } else {
                                if let Some(field) = field {
                                    let lines = self.wheel_line(precise, false);
                                    self.turn_tokens(scene, field, -dy * lines, momentum);
                                    continue;
                                }
                                if intercept(StepHook::Input {
                                    walk: &mut self.walk,
                                    scene,
                                    input,
                                    links: &mut self.links,
                                    changes: &mut self.changes,
                                    keeps_focus,
                                }) {
                                    continue;
                                }
                                if !self.paging.is_paging()
                                    && precise
                                    && momentum == Phase::None
                                    && !matches!(phase, Phase::Ended | Phase::MayBegin)
                                    && dx.abs() > dy.abs()
                                    && self
                                        .begin_wheel_swipe(scene, point, dx, inverted, input.time)
                                {
                                    continue;
                                }
                                if !self.paging.is_paging() && self.wheel_slider(scene, point, dy) {
                                    continue;
                                }
                                if self.pager_wheel(
                                    scene,
                                    point,
                                    dx,
                                    dy,
                                    phase,
                                    momentum,
                                    inverted,
                                    input.time,
                                ) {
                                    self.changes.push(Change::Consumed);
                                    continue;
                                }
                                let event = super::segments_wheel::WheelEvent {
                                    phase: phase.flags(),
                                    momentum: momentum.flags(),
                                    delta: Point { x: dx, y: dy },
                                    ..Default::default()
                                };
                                let Some(delta) =
                                    self.wheel_titles(scene, point, event, precise, input.time)
                                else {
                                    self.changes.push(Change::Consumed);
                                    continue;
                                };
                                self.wheel_containers(
                                    scene,
                                    point,
                                    delta,
                                    precise,
                                    momentum == Phase::None,
                                    input.time,
                                );
                                if phase == Phase::Ended {
                                    self.release_edge(scene, input.time);
                                }
                            }
                        }
                        ScrollOutcome::Swallow if self.host_wheel && momentum != Phase::None => self.stop_glide(),
                        ScrollOutcome::Swallow => self.changes.push(Change::Consumed),
                        ScrollOutcome::Deliver {
                            instance,
                            phase,
                            momentum,
                        } => {
                            if let Some(t) = scene.targets.get(instance as usize)
                                && !t.control.disabled
                                && let Some(action) = t.on_scroll
                            {
                                self.glide = None;
                                self.wheel_heard = Some(t.identity);
                                let Some(mut local) =
                                    self.walk
                                        .local_point(&scene.tree, scene.root, instance, point)
                                else {
                                    continue;
                                };
                                if self.host_wheel && !matches!(phase, Phase::Ended | Phase::Cancelled) {
                                    self.changes.push(Change::Consumed);
                                }
                                if t.rtl && !t.mirrored_coordinates {
                                    local.x =
                                        scene.tree.nodes[instance as usize].frame.width - local.x;
                                }
                                self.changes.push(Change::Wheel {
                                    instance,
                                    action,
                                    delta: Point {
                                        x: if t.rtl { -dx } else { dx },
                                        y: dy,
                                    },
                                    local,
                                    phase,
                                    momentum,
                                    time: input.time,
                                    precise,
                                    modifiers,
                                    inverted,
                                });
                            }
                        }
                    }
                }
                Input::HoldShift | Input::KeepPage | Input::RepeatsKey | Input::Overheard(_) => {}
                Input::StepRow(super::row_wheel::RowStep::Turn(turn)) => self.turn_row(scene, turn, input.time),
                Input::StepRow(super::row_wheel::RowStep::Pass(turn)) => self.pass_row(scene, turn, input.time),
                Input::StepRow(super::row_wheel::RowStep::Close) | Input::CloseRows { .. } => {
                    self.cancel_row_turn(scene, input.time);
                    intercept(StepHook::Input {
                        walk: &mut self.walk,
                        scene,
                        input,
                        links: &mut self.links,
                        changes: &mut self.changes,
                        keeps_focus,
                    });
                }
                Input::DropSwipe => {
                    let router = std::mem::take(&mut self.wheel_router);
                    self.drops_swipe = self.row_swipe.is_some() || self.view_swipe.is_some();
                    self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    self.view_swipe = None;
                    self.wheel_router = router;
                }
                Input::SwipeRules { late, refused } => {
                    (self.late_swipe, self.refused_swipes) = (late, refused);
                }
                Input::LiftSpeed { velocity } => self.lift_speed = velocity,
                Input::HostTrackpad(event) => {
                    self.host_stops_bounce = false;
                    self.track_fling(scene, event, input.time);
                }
                Input::HostBounces(bounces) => {
                    self.trackpad = None;
                    self.host_stops_bounce = !bounces;
                    if !bounces {
                        self.drop_edge(scene);
                    }
                }
                Input::HostRests(rests) => {
                    self.host_wheel = true;
                    self.host_rests = rests;
                }
                Input::StretchEdge { point, delta, vertical } => {
                    use super::wheel::Axis;
                    let along = if vertical { Axis::Vertical } else { Axis::Horizontal };
                    self.stretch_edge(scene, point, delta, along, None, input.time);
                }
                Input::PagerWheel { point, dx, dy, phase, momentum, inverted } => {
                    if self.pager_wheel(scene, point, dx, dy, phase, momentum, inverted, input.time) {
                        self.changes.push(Change::Consumed);
                    }
                }
                Input::WheelRules { rolls, embedded } => {
                    self.rolls_wheel = rolls;
                    self.wheel_in_child = embedded;
                    if !rolls {
                        self.wheel_roll = None;
                    }
                }
                Input::WheelFrame => {
                    self.roll_wheel(scene, input.time);
                    if self.wheel_roll.is_some() || self.edge.is_some() {
                        self.changes.push(Change::Consumed);
                    }
                }
                Input::Focus(next) => {
                    let target = next.and_then(|i| scene.targets.get(i as usize));
                    let disabled = target.is_some_and(|t| t.control.is_disabled_field());
                    use super::focus::{Request, request};
                    let request = match next {
                        None => request(None, false, disabled),
                        Some(id) if target.is_some() && !is_hidden(scene.tree.nodes, id) => {
                            request(Some(id), false, disabled)
                        }
                        Some(_) => Request::Ignore,
                    };
                    match request {
                        Request::Focus(id) => self.set_focus(Some(id)),
                        Request::Clear => {
                            self.clear_tab_place();
                            self.set_focus(None);
                        }
                        Request::Ignore => (),
                    }
                }
                Input::Traverse { forward } => {
                    let next = self.tab_stop(scene, self.focus, forward);
                    self.set_focus(next);
                    if let Some(target) = next.and_then(|id| scene.targets.get(id as usize))
                        && target.control.kind == Kind::Field
                    {
                        self.pending_field.get_or_insert(position);
                    }
                }
                Input::Key(key) => {
                    if key == "escape" {
                        if self.cancel_drag_on_escape(scene) {
                            self.changes.push(Change::Consumed);
                            continue;
                        }
                        if !self.has_marked_text {
                            let lifted = self.cancel_swipe_gesture(input.time);
                            if intercept(StepHook::CloseSwipes {
                                time: input.time,
                                lifted,
                            }) {
                                self.changes.push(Change::Consumed);
                                continue;
                            }
                        }
                    }
                    let focused = self.focus.and_then(|at| Some((at, *scene.targets.get(at as usize)?)));
                    match focused {
                        None => {
                            if intercept(StepHook::DocumentKey {
                                key,
                                shift: self.holds_shift,
                                repeated: self.repeats_key,
                            }) {
                                self.holds_shift = false;
                                self.repeats_key = false;
                                self.changes.push(Change::Consumed);
                                continue;
                            }
                            self.scroll_by_key(scene, key);
                        }
                        Some((instance, t)) => match focused_key(key, t.control) {
                            KeyResult::Select(right) => {
                                if let Some(index) = ChoiceInput::find(scene.choices, instance).and_then(|choice| choice.neighbour(right)) {
                                    self.changes.push(Change::TouchTitles { instance, touch: Touch::Reveal(index) });
                                    self.changes.push(Change::Pick { instance, index });
                                } else {
                                    self.changes.push(Change::Consumed);
                                }
                            }
                            KeyResult::Pass if t.control.kind == Kind::Field => (),
                            KeyResult::Pass => {
                                if intercept(StepHook::DocumentKey {
                                    key,
                                    shift: self.holds_shift,
                                    repeated: self.repeats_key,
                                }) {
                                    self.holds_shift = false;
                                    self.repeats_key = false;
                                    self.changes.push(Change::Consumed);
                                    continue;
                                }
                                self.scroll_by_key(scene, key);
                            }
                            KeyResult::Clear
                                if key == "escape"
                                    && self.has_marked_text
                                    && t.control.kind == Kind::Field => {}
                            KeyResult::Clear => self.set_focus(None),
                            KeyResult::Consume => self.changes.push(Change::Consumed),
                            KeyResult::Activate if self.repeats_key && (key == "space" || t.control.kind == Kind::Toggle) => {
                                self.changes.push(Change::Consumed);
                            }
                            KeyResult::Activate => self.changes.push(Change::Activate {
                                instance,
                                local: None,
                            }),
                            KeyResult::Adjust(direction) => {
                                let change = self.adjust(instance, t.identity, direction);
                                self.changes.extend(change);
                            }
                        }
                    }
                }
                Input::Detached(id) => {
                    if scene
                        .targets
                        .get(id as usize)
                        .is_some_and(|t| self.paging_pager == Some(t.identity))
                    {
                        self.paging.reset();
                        self.paging_pager = None;
                    }
                    if self.row_swipe.is_some_and(|g| g.instance == id) {
                        self.continue_row_swipe(0., true, Phase::Cancelled, input.time);
                    }
                    self.scroll.forget(id);
                    if self.view_swipe.is_some_and(|(i, _)| i == id) {
                        self.view_swipe = None;
                        self.wheel_router.reset();
                    }
                    self.dynamics.forget(id);
                    self.edge.take_if(|edge| edge.instance == id);
                    for pinch in &mut self.pinches {
                        if pinch.instance == Some(id) {
                            pinch.instance = None;
                        }
                    }
                    if self.drag.as_ref().is_some_and(|d| d.instance == id) {
                        self.forget_drag();
                    }
                    if self
                        .press_handler
                        .is_some_and(|(instance, ..)| instance == id)
                    {
                        self.press_handler = None;
                        self.press_anchor = None;
                        self.press_origin = None;
                    }
                    if self
                        .press
                        .as_ref()
                        .is_some_and(|press| press.instance == id)
                    {
                        self.press = None;
                    }
                    if self.press_look == Some(id) {
                        self.set_press_look(None);
                    }
                    if self.hover_content == Some(id) {
                        self.hover_content = None;
                        self.changes.push(Change::HoverContent(None));
                    }
                    if self.hover_color == Some(id) {
                        self.hover_color = None;
                        self.changes.push(Change::HoverColor(None));
                    }
                    if self.wheel_roll.is_some_and(|(at, _)| at == id) {
                        self.wheel_roll = None;
                    }
                    if self.wheel_owner == Some(id) {
                        self.wheel_owner = None;
                        self.wheel_router.reset();
                    }
                    if self.hover == Some(id) {
                        self.hover = None;
                    }
                    if self.focus == Some(id) {
                        self.set_focus(None);
                    }
                }
            }
        }
        self.follow_bar(scene, Input::ReportSteps);
        if let Some(point) = self.walk.panel_point {
            self.walk.first(&scene.tree, scene.root, point, |_| false);
        }
        for hit in self.walk.panel_hits.drain(..) {
            if let Some((identity, transform)) =
                scene.tree.panel_placement(hit.instance, Some(hit.point))
            {
                self.changes.push(Change::PanelPlacement {
                    identity,
                    transform,
                });
            }
        }
        &self.changes
    }

    fn active_pointer(&self, scene: &Scene<'_>, handles: impl Fn(&Target) -> bool) -> Option<u32> {
        [
            self.drag.as_ref().map(|d| d.instance),
            self.press_handler.map(|p| p.0),
        ]
        .into_iter()
        .flatten()
        .find(|&id| {
            scene
                .targets
                .get(id as usize)
                .is_some_and(|t| !t.control.disabled && !t.control.busy && handles(t))
        })
    }

    fn removed_monitors_pinches(&self) -> bool {
        self.removed_drag.is_some()
            && self.drag_origin.is_some_and(OriginState::monitors_pinches)
            || self.removed_press_handler.is_some()
                && self.press_origin.is_some_and(OriginState::monitors_pinches)
    }

    fn active_pinch_target(
        &self,
        scene: &Scene<'_>,
        kind: Pinch,
    ) -> (Option<u32>, Option<(RemovedPointer, OriginGeometry)>) {
        if let Some(drag) = &self.drag {
            if !is_hidden(scene.tree.nodes, drag.instance)
                && scene
                    .targets
                    .get(drag.instance as usize)
                    .is_some_and(|t| !t.control.disabled && !t.control.busy && kind.action(t).is_some())
            {
                return (Some(drag.instance), None);
            }
        } else if self.removed_drag.is_some()
            && let Some(origin) = self.drag_origin
            && origin.accepts(kind)
        {
            return (None, Some((RemovedPointer::Drag, origin.geom)));
        }
        if let Some((instance, ..)) = self.press_handler {
            if !is_hidden(scene.tree.nodes, instance)
                && scene
                    .targets
                    .get(instance as usize)
                    .is_some_and(|t| !t.control.disabled && !t.control.busy && kind.action(t).is_some())
            {
                return (Some(instance), None);
            }
        } else if self.removed_press_handler.is_some()
            && let Some(origin) = self.press_origin
            && origin.accepts(kind)
        {
            return (None, Some((RemovedPointer::Press, origin.geom)));
        }
        (None, None)
    }

    pub fn monitors_pinches(&self, scene: &Scene<'_>, in_window: bool) -> bool {
        in_window
            && (self
                .pinches
                .iter()
                .any(|p| p.instance.is_some() || p.removed.is_some())
                || self
                    .active_pointer(scene, |t| t.on_magnify.is_some() || t.on_rotate.is_some())
                    .is_some()
                || self.removed_monitors_pinches())
    }

    pub(crate) fn pinch_handler(&mut self, scene: &Scene<'_>, kind: Pinch, point: Point) -> Option<u32> {
        self.hit(scene, point, |_, t| {
            kind.action(t).is_some() && !t.control.disabled
        })
        .filter(|h| !self.yields(scene, h.instance, point, false))
        .map(|h| h.instance)
    }

    fn pinch(&mut self, scene: &Scene<'_>, kind: Pinch, point: Point, phase: Phase, amount: f64) {
        if !self.pinches.iter().any(|p| p.resolved)
            && !self.removed_monitors_pinches()
            && !scene
                .targets
                .iter()
                .any(|t| t.on_magnify.is_some() || t.on_rotate.is_some())
        {
            return;
        }
        self.pinch_point = point;
        let index = kind as usize;
        let ended = matches!(phase, Phase::Ended | Phase::Cancelled);
        let began = phase == Phase::Began || phase == Phase::None && !self.pinches[index].resolved;
        if began {
            let (live, removed) = self.active_pinch_target(scene, kind);
            let instance = if removed.is_none() {
                live.or_else(|| self.pinch_handler(scene, kind, point))
            } else {
                None
            };
            self.pinches[index] = PinchTarget {
                resolved: true,
                instance,
                removed,
            };
        }
        let target = self.pinches[index];
        if ended {
            self.pinches[index] = PinchTarget::default();
        }
        if let Some(instance) = target.instance
            && let Some(t) = scene.targets.get(instance as usize)
            && let Some(action) = kind.action(t)
            && let Some(local) = self.logical_local(scene, instance, point)
        {
            self.changes.push(Change::Pinch {
                kind,
                instance,
                action,
                amount,
                local,
                ended,
                cancelled: phase == Phase::Cancelled,
            });
        } else if let Some((source, geom)) = target.removed {
            self.changes.push(Change::LeavePinch {
                kind,
                source,
                amount,
                local: geom.logical_local(point),
                began,
                ended,
                cancelled: phase == Phase::Cancelled,
            });
        }
    }

    pub(crate) fn holds_pinch(&self, scene: &Scene<'_>, kind: Pinch) -> bool {
        let (live, removed) = self.active_pinch_target(scene, kind);
        live.is_some() || removed.is_some()
    }

    pub fn adjust(&mut self, instance: u32, id: InstanceId, direction: i32) -> Option<Change> {
        let Some(next) = self.steps.step(id, direction) else {
            return Some(Change::Adjust {
                instance,
                direction,
            });
        };
        next.map(|index| Change::Pick { instance, index })
    }

    pub fn follows_frames(&self) -> bool {
        !self.steps.is_empty() || self.edge.is_some() || self.holds_bar()
    }

    pub(crate) fn step_thumb(&self, id: InstanceId) -> Option<&super::step_slider::StepSlider> {
        self.steps.thumb(id)
    }

    pub(crate) fn step_wake(&self, time: f64) -> Option<f64> {
        self.steps.wake(time)
    }

    pub fn steps_move(&self, time: f64) -> bool {
        self.edge.as_ref().is_some_and(|edge| !edge.is_held())
            || self.step_wake(time).is_some_and(|wait| wait <= crate::display::FRAME)
    }

    pub(crate) fn edge_due(&self) -> Option<f64> {
        self.edge.as_ref().and_then(super::edge::Edge::due)
    }

    pub(crate) fn settling_bounce(&self) -> Option<(u32, loom_motion::GlidePlan)> {
        self.edge.as_ref().and_then(super::edge::Edge::settling_bounce)
    }

    pub(crate) fn non_edge_steps_move(&self, time: f64) -> bool {
        self.step_wake(time).is_some_and(|wait| wait <= crate::display::FRAME)
    }

    pub fn thumbs(&mut self, time: f64) -> Vec<(InstanceId, ThumbLook)> {
        self.steps.looks(time)
    }

    fn effects(&self) -> Effects {
        Effects {
            calm: self.reduces_motion,
            glass: !self.reduces_transparency,
        }
    }

    pub fn held_titles(&self) -> Option<u32> {
        let press = self.press.as_ref()?;
        matches!(press.tracking, Tracking::Titles(_)).then_some(press.instance)
    }

    pub(crate) fn follow_steps(&mut self, scene: &Scene<'_>, events: &[TimedInput<'_>]) {
        if let Some(event) = events.first() {
            let effects = self.effects();
            self.steps.follow(event.time, effects, |id, pressed| {
                let at = scene.targets.iter().position(|t| t.identity == id)?;
                let control = scene.targets[at].control;
                if control.disabled || pressed && control.busy {
                    return None;
                }
                ChoiceInput::find(scene.choices, at as u32)
            });
        }
    }

    fn wheel_slider(&mut self, scene: &mut Scene<'_>, point: Point, dy: f64) -> bool {
        if !scene.sliders.iter().any(SliderInput::is_vertical) {
            return false;
        }
        let Some(hit) = self.hit(scene, point, |_, t| {
            t.control.kind == Kind::Slider && t.control.vertical && t.control.interactive()
        }) else {
            return false;
        };
        if scene.targets[hit.instance as usize].control.busy {
            return false;
        }
        if let Some(slider) = SliderInput::find(scene.sliders, hit.instance) {
            slider.nudge(dy, &mut self.changes);
        }
        self.changes.push(Change::Consumed);
        true
    }

    fn wheel_titles(
        &mut self,
        scene: &Scene<'_>,
        point: Point,
        event: super::segments_wheel::WheelEvent,
        precise: bool,
        time: f64,
    ) -> Option<Point> {
        if scene.choices.is_empty() || precise && self.wheel_router.locked(time) {
            return Some(event.delta);
        }
        let mut wheel = std::mem::take(&mut self.title_wheel);
        let mut find = || {
            let hit = self.hit(scene, point, |id, t| {
                t.control.kind == Kind::Segments
                    && ChoiceInput::find(scene.choices, id).is_some_and(|c| c.overflow() > 0.)
            })?;
            let overflow = ChoiceInput::find(scene.choices, hit.instance)?.overflow();
            Some((scene.targets[hit.instance as usize].identity, overflow))
        };
        let mut scrolled = None;
        let scroll = |id, distance| scrolled = Some((id, distance));
        let left = if precise && event.phase.0 == 0 && event.momentum.0 == 0 {
            match find() {
                Some((id, _)) => wheel.turn(id, event.delta, time, self.wheel_router.timeout(), scroll),
                None => Some(event.delta),
            }
        } else {
            wheel.route(event, find, scroll)
        };
        self.title_wheel = wheel;
        if let Some((id, distance)) = scrolled {
            self.scroll_titles(scene, id, distance * self.wheel_line(precise, true));
        }
        left
    }

    pub(super) fn scroll_titles(&mut self, scene: &Scene<'_>, id: crate::identity::InstanceId, distance: f64) {
        if let Some(at) = scene.targets.iter().position(|t| t.identity == id) {
            self.changes.push(Change::TouchTitles {
                instance: at as u32,
                touch: Touch::Scroll(distance),
            });
            if let Some(glide) = &mut self.glide {
                glide.owner = Some(id);
            }
        }
    }

    fn lift_wheel(&mut self, scene: &mut Scene<'_>, point: Point, time: f64) {
        let mut scrolled = None;
        let left = self.title_wheel.finish(|id, distance| scrolled = Some((id, distance)));
        if let Some((id, distance)) = scrolled {
            self.scroll_titles(scene, id, distance);
        }
        if let Some(delta) = left {
            self.wheel_containers(scene, point, delta, true, true, time);
        }
    }

    fn cancel_tracking(&mut self, scene: &mut Scene<'_>) {
        self.set_press_look(None);
        self.steps.cancel();
        if let Some(Press {
            tracking: Tracking::Switch(d, toggle),
            ..
        }) = &self.press
            && d.dragged
        {
            self.changes.push(Change::EndSwitchPreview {
                instance: *toggle,
            });
        }
        if let Some(Press { instance, tracking: Tracking::Color, .. }) = self.press {
            self.changes.push(Change::TouchColor { instance, touch: ColorTouch::Cancel });
        }
        if let Some(Press {
            instance,
            tracking: Tracking::Slider(slide),
            ..
        }) = self.press.take()
            && let Some(slider) = SliderInput::find(scene.sliders, instance)
        {
            slide.finish(slider, None, &mut self.scrub, &mut self.changes);
        }
    }

    fn begin_wheel(&mut self, phase: Phase, momentum: Phase) {
        if phase == Phase::Began || self.wheel_lifted && momentum == Phase::None {
            self.wheel_router.reset();
            self.wheel_owner = None;
        }
        if momentum == Phase::None {
            self.wheel_lifted = phase == Phase::Ended;
        }
    }

    pub(crate) fn pressed_bar(&self) -> Option<u32> {
        self.press.as_ref().filter(|_| self.holds_bar()).map(|press| press.instance)
    }

    pub(crate) fn holds_thumb(&self) -> bool {
        matches!(&self.press, Some(p) if matches!(p.tracking, Tracking::Bar { grab: Some(_), .. }))
    }

    fn holds_bar(&self) -> bool {
        matches!(&self.press, Some(p) if matches!(p.tracking, Tracking::Bar { .. }))
    }

    pub(crate) fn bar_page_due(&self) -> Option<f64> {
        let Some(Press { tracking: Tracking::Bar { next_page, .. }, .. }) = &self.press else {
            return None;
        };
        *next_page
    }

    pub(crate) fn holds_bar_of(&self, instances: &[crate::session::Instance], id: InstanceId) -> bool {
        self.pressed_bar().and_then(|at| instances.get(at as usize)).is_some_and(|entry| entry.identity == id)
    }

    fn stops_paging(&mut self) -> bool {
        let Some(Press { tracking: Tracking::Bar { next_page, .. }, .. }) = &mut self.press else {
            return false;
        };
        next_page.take().is_some()
    }

    pub(crate) fn cancel_drag_on_escape(&mut self, scene: &mut Scene<'_>) -> bool {
        if self
            .press
            .as_ref()
            .is_some_and(|press| matches!(&press.tracking, Tracking::Switch(..)))
        {
            self.cancel_tracking(scene);
            self.press = None;
            return true;
        }
        self.stops_paging()
    }

    fn aim_bar(&mut self, scene: &Scene<'_>, event: Input<'_>, is_held: bool) {
        let is_key = matches!(event, Input::Key(_));
        self.holds_shift &= is_key || matches!(event, Input::Press { .. } | Input::ClickPress { .. } | Input::BarPress { .. } | Input::RepeatsKey);
        self.repeats_key &= is_key || matches!(event, Input::HoldShift);
        self.rests_at = match event {
            Input::Hover { point, content_changed, .. } if !is_held => Some(point).filter(|_| !content_changed || self.rests_at.is_some()),
            Input::Release { point, .. } => self.pointer.map(|_| point),
            Input::Press { point } | Input::ClickPress { point, .. } | Input::BarPress { point } => {
                self.pressed_at_rest = self.rests_at == Some(point) && self.pointer == Some(point);
                None
            }
            Input::CancelPress if self.pressed_at_rest => self.pointer,
            Input::MovePress { .. } | Input::DragMove { .. } | Input::Leave | Input::LeaveLook => None,
            _ => self.rests_at,
        };
        if matches!(event, Input::Release { .. } | Input::CancelPress | Input::MovePress { .. } | Input::DragMove { .. } | Input::Leave | Input::LeaveLook | Input::Hover { .. }) {
            self.pressed_at_rest = false;
        }
        match event {
            Input::MovePress { .. } | Input::DragMove { .. } => self.bars_are_frozen = !self.holds_bar(),
            Input::Release { .. } | Input::CancelPress => self.bars_are_frozen = false,
            Input::Hover { point, content_changed, .. } => {
                self.bars_are_frozen &= content_changed || is_held;
                if !content_changed && !is_held && self.holds_bar() {
                    self.press = None;
                }
                self.pointer = Some(point);
                self.show_bar(scene, Some(point));
            }
            Input::Leave | Input::LeaveLook => {
                self.pointer = None;
                self.show_bar(scene, None);
            }
            Input::HoldShift => self.holds_shift = true,
            Input::KeepPage => self.keeps_page = true,
            Input::RepeatsKey => self.repeats_key = true,
            _ => {}
        }
    }

    fn scroll_by_key(&mut self, scene: &Scene<'_>, key: &str) {
        let back = std::mem::take(&mut self.holds_shift);
        let glides = !std::mem::take(&mut self.repeats_key) && !matches!(key, "up" | "down");
        let KeysScroll { middle, first, as_on_mac } = self.keys_scroll;
        if as_on_mac && self.focus.is_some() {
            return;
        }
        let scrolled = |id: u32| {
            let scroll = scene.visible_scroll(id)?;
            (!scroll.horizontal && scroll.furthest > 0.).then_some(scroll)
        };
        let point = self.pointer.unwrap_or(middle);
        let under = if self.pointer.is_none() && scene.targets.get(scene.root as usize).is_some_and(|t| t.has_pagers_in_tree) {
            None
        } else {
            self.walk.first(&scene.tree, scene.root, point, |hit| scrolled(hit.instance).is_some())
        };
        let step = |id: u32| {
            let scroll = scrolled(id)?;
            Some((scroll, scroll_step(key, back, scroll.page_length, !as_on_mac)?))
        };
        let moves = |&id: &u32| step(id).is_some_and(|(scroll, step)| scroll.clamp(scroll.value + step) != scroll.value);
        if let Some(nearest) = under.map(|hit| hit.instance).or(first)
            && let mut chain = scene.above(nearest).take_while(|&id| !scene.targets[id as usize].swallows_scroll)
            && let instance = chain.find(moves).unwrap_or(nearest)
            && let Some((_, step)) = step(instance)
        {
            self.dynamics.forget(instance);
            if glides {
                self.wheel_roll = None;
            }
            self.bars.scrolled = Some((scene.targets[instance as usize].identity, self.bar_time));
            self.leave_fling(instance);
            self.changes.extend([Change::ScrollByKey { instance, step, glides }, Change::Consumed]);
        }
    }

    pub(crate) fn bar_at(&mut self, scene: &Scene<'_>, point: Point) -> Option<InstanceId> {
        scene.bar_at(&mut self.walk, point).map(|bar| scene.targets[bar.0 as usize].identity)
    }

    fn show_bar(&mut self, scene: &Scene<'_>, point: Option<Point>) {
        if !self.holds_bar() {
            let point = point.filter(|_| !self.bars_are_frozen);
            let found = point.and_then(|point| self.bar_at(scene, point));
            self.bars.show(found, self.bar_time);
        }
    }

    fn press_bar(&mut self, scene: &mut Scene<'_>, point: Point, time: f64) -> bool {
        let Some((instance, y, mut s, bar)) = scene.bar_at(&mut self.walk, point) else {
            return false;
        };
        let before = s.value;
        let (knob, length) = bar.knob(before, self.bar_scale);
        let keeps_page = std::mem::take(&mut self.keeps_page);
        let (grab, next_page) = match Scroller::press(y, knob, length, std::mem::take(&mut self.holds_shift), s.page_length) {
            ScrollerPress::Holds { grab, moves } => {
                if moves {
                    s.settle(bar.offset(y, grab, length));
                }
                (Some(grab), None)
            }
            ScrollerPress::Pages(distance) => {
                let turns = !keeps_page;
                if turns {
                    s.move_by(distance);
                }
                (None, turns.then_some(time + Scroller::PAGE_PAUSE))
            }
        };
        let control = scene.targets[instance as usize].control;
        self.press = Some(Press {
            tracking: Tracking::Bar { grab, point, next_page },
            instance,
            state: PointerPress::new(control, point, false),
            due: None,
        });
        self.forget_drag();
        self.bars.shown = Some(scene.targets[instance as usize].identity);
        self.move_by_bar(scene, instance, before, s, time);
        self.hover(scene, point, None, false, true, time);
        true
    }

    fn move_by_bar(&mut self, scene: &mut Scene<'_>, instance: u32, before: f64, s: ScrollPosition, time: f64) {
        self.move_scroll(scene, instance, s);
        if s.value != before {
            self.note_live_scroll(scene, instance, before, s, false, false, false, time);
        }
    }

    pub(super) fn move_scroll(&mut self, scene: &mut Scene<'_>, instance: u32, s: ScrollPosition) {
        self.dynamics.forget(instance);
        let target = &mut scene.targets[instance as usize];
        if let Some(index) = target.token_scroll {
            let Some(position) = scene.token_scrolls.get_mut(index as usize) else { return };
            *position = s;
        } else {
            target.scroll = Some(s);
        }
        self.publish_scroll(scene, instance, s);
    }

    fn follow_bar(&mut self, scene: &mut Scene<'_>, event: Input<'_>) -> bool {
        let Some(Press {
            tracking: Tracking::Bar { grab: held, point: pointer, next_page },
            instance,
            ..
        }) = &mut self.press
        else {
            return false;
        };
        match event {
            Input::MovePress { point, .. } => *pointer = point,
            Input::ReportSteps | Input::Leave => (),
            Input::Release { .. } => {
                self.press = None;
                return true;
            }
            Input::DragBegin { .. }
            | Input::PressHandlerBegin { .. }
            | Input::DoubleTap { .. }
            | Input::ContextMenu { .. } => return true,
            _ => return false,
        }
        let (id, point, grab, due) = (*instance, *pointer, *held, *next_page);
        if let Some(grab) = grab {
            let local = self.walk.local_point(&scene.tree, scene.root, id, point);
            if let Some(((mut s, bar), p)) = scene.scroller(id).zip(local) {
                let (knob, length) = bar.knob(s.value, self.bar_scale);
                let offset = bar.offset(p.y, grab, length);
                let aligned = s.value == s.clamp(s.value) && (knob + grab * length - p.y).abs() <= 1e-6;
                if !aligned && (offset - s.value).abs() > 0.01 {
                    let before = s.value;
                    s.settle(offset);
                    self.move_by_bar(scene, id, before, s, self.bar_time);
                }
            } else if let Some(Press { tracking: Tracking::Bar { grab, next_page, .. }, .. }) = &mut self.press {
                *grab = None;
                *next_page = None;
            }
        } else if let Some(due) = due {
            let local = self.walk.local_point(&scene.tree, scene.root, id, point);
            match scene.scroller(id).zip(local) {
                None => {
                    if let Some(Press { tracking: Tracking::Bar { next_page, .. }, .. }) = &mut self.press {
                        *next_page = None;
                    }
                }
                Some(((mut s, bar), p)) if matches!(event, Input::ReportSteps) && !self.defer_bar_page && self.bar_time >= due => {
                    if let Some(offset) = bar.page_offset(s, p.y, self.bar_scale) {
                        let before = s.value;
                        s.settle(offset);
                        self.move_by_bar(scene, id, before, s, self.bar_time);
                        if let Some(Press { tracking: Tracking::Bar { next_page, .. }, .. }) = &mut self.press {
                            *next_page = Some(self.bar_time + Scroller::PAGE_INTERVAL);
                        }
                    } else if let Some(Press { tracking: Tracking::Bar { next_page, .. }, .. }) = &mut self.press {
                        *next_page = None;
                    }
                }
                Some(_) => (),
            }
        }
        !matches!(event, Input::ReportSteps | Input::Leave)
    }

    fn end_press_handler(&mut self, scene: &Scene<'_>, point: Option<Point>) {
        self.press_anchor = None;
        let press_origin = self.press_origin.take();
        let left = |last, pressed| press_origin.map_or(pressed, |origin| origin.geom.raw_local(point.unwrap_or(last)));
        let Some((instance, last, pressed)) = self.press_handler.take() else {
            if let Some((last, pressed)) = self.removed_press_handler.take() {
                self.changes.push(Change::LeavePressed(left(last, pressed)));
            }
            return;
        };
        if let Some(action) = scene
            .targets
            .get(instance as usize)
            .and_then(|t| t.on_press)
        {
            let local = self
                .walk
                .press_point(scene, instance, point.unwrap_or(last), None)
                .unwrap_or_else(|| left(last, pressed));
            self.changes.push(Change::PressHandler {
                instance,
                action,
                pressed: false,
                local,
            });
        }
    }

    fn logical_local(&mut self, scene: &Scene<'_>, instance: u32, point: Point) -> Option<Point> {
        let mut local = self
            .walk
            .local_point(&scene.tree, scene.root, instance, point)?;
        let t = scene.targets.get(instance as usize)?;
        if t.rtl && !t.mirrored_coordinates {
            local.x = scene.tree.nodes.get(instance as usize)?.frame.width - local.x;
        }
        Some(local)
    }

    fn yields(
        &mut self,
        scene: &Scene<'_>,
        instance: u32,
        point: Point,
        scroll_only: bool,
    ) -> bool {
        if !scene.targets[instance as usize].yields_to_controls {
            return false;
        }
        let within = |mut id: u32| {
            loop {
                if id == instance {
                    return true;
                }
                let Some(parent) = scene
                    .tree
                    .nodes
                    .get(id as usize)
                    .and_then(|n| n.parent)
                    .filter(|p| *p < id)
                else {
                    return false;
                };
                id = parent;
            }
        };
        self.hit(scene, point, |id, t| {
            within(id)
                || t.is_scroll_control
                || !scroll_only
                    && (t.control.interactive()
                        || t.on_press.is_some()
                        || t.control.kind == Kind::Field)
        })
        .is_some_and(|h| !within(h.instance))
    }

    pub(crate) fn fingers_scroll(&self, now: f64) -> bool {
        !self.wheel_lifted && (self.wheel_held || self.wheel_router.locked(now))
    }

    pub(crate) fn wheel_axis(&self) -> Option<super::wheel::Axis> {
        self.wheel_router.axis
    }

    fn wheel_container(&mut self, scene: &Scene<'_>, point: Point) -> Option<u32> {
        self.hit(scene, point, |id, _| scene.visible_scroll(id).is_some()).map(|hit| hit.instance)
    }

    pub(crate) fn wheel_targets(&mut self, scene: &Scene<'_>, point: Point, dx: f64, dy: f64, paging: Option<PagerInput>) -> WheelTargets {
        let tokens = self.tokens_under(scene, point, dx, dy).is_some();
        let container = self.wheel_container(scene, point);
        let handler = self.wheel_handler(scene, point).filter(|&at| !scene.targets[at as usize].control.busy);
        let above = self.swallower(scene, point);
        let pager = paging.filter(|_| !tokens && handler.is_none() && above.is_none()).and_then(|input| {
            let start = if let Some(id) = input.owner {
                scene.targets.iter().position(|t| t.identity == id)? as u32
            } else {
                let start = container?;
                if self.paging_blocked(scene, point) || !scene.choices.is_empty() && self.hit(scene, point, |id, t| {
                    t.control.kind == Kind::Segments && ChoiceInput::find(scene.choices, id).is_some_and(|c| c.overflow() > 0.)
                }).is_some() { return None }
                start
            };
            use super::{chain, wheel::Axis};
            let mut pagers = Vec::new();
            for at in scene.above(start) {
                let target = &scene.targets[at as usize];
                let Some(scroll) = target.scroll.filter(|s| s.horizontal) else { continue };
                if target.scroll_policy.pager {
                    if !target.control.disabled {
                        pagers.push(chain::Target::new(target.identity, at, Axis::Horizontal, scroll.value, scroll.furthest));
                    }
                } else if scroll.furthest > 0. {
                    break;
                }
            }
            if pagers.is_empty() { return None }
            let mut route = chain::Router::default();
            if input.locked && input.precise {
                route.axis = Some(Axis::Horizontal);
                route.owner = input.owner;
            }
            let mut steps = Vec::new();
            let (_, rest) = route.turn(&pagers, Point { x: dx, y: dy }, input.precise, |step| steps.push(step));
            Some(PagerTurn { owner: route.owner, locked: route.axis.is_some(), consumed: !steps.is_empty() || route.owner.is_some() && rest == 0., steps })
        });
        WheelTargets { targets: [container, handler, above], tokens, pager }
    }

    pub(crate) fn scrolls_at(&mut self, scene: &Scene<'_>, point: Point, in_field: bool) -> ScrollsAt {
        let touch = self.hit(scene, point, |_, t| t.scrolls_content()).is_some();
        let wheel = touch && self.hit(scene, point, |_, t| {
            let policy = t.scroll_policy;
            t.scrolls_content() && (t.scroll.is_some_and(|s| !s.horizontal) || !policy.pager && (!policy.horizontal_only || policy.passes_wheel))
        }).is_some();
        let settled = if self.swallower(scene, point).is_some() {
            Some(false)
        } else if in_field || self.tokens_under(scene, point, 0., 1.).is_some() {
            Some(true)
        } else {
            self.hit(scene, point, |_, t| t.control.kind == Kind::Slider && t.control.vertical && t.takes_press()).map(|_| false)
        };
        ScrollsAt { touch, wheel, settled }
    }

    pub(crate) fn wheel_handler(&mut self, scene: &Scene<'_>, point: Point) -> Option<u32> {
        if scene
            .targets
            .get(scene.root as usize)
            .is_some_and(|t| t.has_scroll_handlers == Some(false))
        {
            return None;
        }
        let left = std::mem::take(&mut self.wheel_left);
        let hit = self.hit(scene, point, |_, t| {
            t.on_scroll.is_some() && !t.control.disabled && !left.contains(&t.identity)
        });
        self.wheel_left = left;
        hit.filter(|h| !self.yields(scene, h.instance, point, true)).map(|h| h.instance)
    }

    pub(crate) fn wheel_blocked(&mut self, scene: &Scene<'_>, point: Point) -> bool {
        self.swallower(scene, point).is_some()
    }

    fn swallower(&mut self, scene: &Scene<'_>, point: Point) -> Option<u32> {
        if !scene.targets.get(scene.root as usize).is_some_and(|t| t.swallows_in_tree) {
            return None;
        }
        let hit = self.hit(scene, point, |_, _| true).filter(|hit| !scene.targets[hit.instance as usize].control.busy)?;
        scene.above(hit.instance).find(|&at| scene.targets[at as usize].swallows_scroll)
    }

    /// True when the topmost drawn view under `point` is a view flagged with
    /// `blocksPaging`, or sits inside one. A swipe that starts there must not page a `Pager`.
    pub(crate) fn paging_blocked(&mut self, scene: &Scene<'_>, point: Point) -> bool {
        if !scene.targets.get(scene.root as usize).is_some_and(|t| t.blocks_paging_in_tree) {
            return false;
        }
        self.hit(scene, point, |_, _| true)
            .is_some_and(|hit| scene.above(hit.instance).any(|at| scene.targets[at as usize].blocks_paging))
    }

    pub(crate) fn take_pager_step(&mut self) -> Option<PagerStep> {
        self.pager_step.take()
    }

    pub(crate) fn can_begin_paging(
        &mut self,
        scene: &Scene<'_>,
        instance: u32,
        directed: f64,
        point: Point,
    ) -> bool {
        let Some(target) = scene.targets.get(instance as usize) else {
            return false;
        };
        let Some(pager) = target.pager else {
            return false;
        };
        if target.control.disabled || !pager.rendered {
            return false;
        }
        let neighbor = if directed > 0. {
            pager.selected.checked_sub(1)
        } else {
            pager.selected.checked_add(1)
        };
        if !neighbor.is_some_and(|n| n < pager.count) {
            return false;
        }
        if self.hit(scene, point, |id, _| id == instance).is_none() {
            return false;
        }
        if self.open_rows.iter().any(|&(id, ..)| {
            scene
                .targets
                .iter()
                .any(|t| t.identity == id && t.reveal_has_edge)
        }) {
            return false;
        }
        if self.paging_blocked(scene, point) {
            return false;
        }
        let blocker = self.walk.first(&scene.tree, scene.root, point, |h| {
            let Some(t) = scene.targets.get(h.instance as usize) else {
                return false;
            };
            t.scroll.is_some_and(|s| s.horizontal && s.furthest > 0.) && !t.scroll_policy.pager
                || !t.control.disabled
                    && t.reveal_edge.is_some_and(|edge| {
                        super::swipe::edge_claims(Some(edge), || {
                            (h.point.x, scene.tree.nodes[h.instance as usize].frame.width)
                        })
                    })
                || t.on_swipe.is_some()
        });
        !blocker.is_some_and(|hit| scene.above(hit.instance).any(|at| at == instance))
    }

    #[allow(clippy::too_many_arguments)]
    fn pager_wheel(
        &mut self,
        scene: &Scene<'_>,
        point: Point,
        dx: f64,
        dy: f64,
        phase: Phase,
        momentum: Phase,
        inverted: bool,
        time: f64,
    ) -> bool {
        if !scene
            .targets
            .get(scene.root as usize)
            .is_some_and(|t| t.has_pagers_in_tree)
        {
            return false;
        }
        if momentum == Phase::None && matches!(phase, Phase::Began | Phase::MayBegin) {
            self.paging_pager = self
                .hit(scene, point, |_, t| {
                    t.scroll_policy.pager && t.pager.is_some_and(|p| p.count > 1)
                })
                .map(|hit| scene.targets[hit.instance as usize].identity);
        }
        let target = self.paging_pager.and_then(|id| {
            scene
                .targets
                .iter()
                .position(|t| t.identity == id)
                .map(|i| (i as u32, id, scene.targets[i].rtl))
        });
        let sign = if target.is_some_and(|(_, _, rtl)| rtl) {
            -1.
        } else {
            1.
        };
        let mut paging = std::mem::take(&mut self.paging);
        let (consumed, step) = paging.handle(
            phase.flags(),
            momentum.flags(),
            Point { x: dx, y: dy },
            time,
            inverted,
            |delta| {
                target.is_some_and(|(instance, _, _)| {
                    self.can_begin_paging(scene, instance, delta * sign, point)
                })
            },
        );
        self.paging = paging;
        if let Some((_, pager, _)) = target {
            use super::paging::Step;
            let action = match step {
                Step::None | Step::Offer(_) => None,
                Step::Begin(delta) => Some(PagerAction::Begin(delta * sign)),
                Step::Track(delta) => Some(PagerAction::Track(delta * sign)),
                Step::Cancel => Some(PagerAction::Cancel),
                Step::Release(velocity) => Some(PagerAction::Release(velocity * sign)),
            };
            if let Some(action) = action {
                self.pager_step = Some(PagerStep { pager, action });
            }
        }
        consumed
    }

    fn tokens_under(&mut self, scene: &Scene<'_>, point: Point, dx: f64, dy: f64) -> Option<u32> {
        let turns = dy != 0. && dy.abs() >= dx.abs();
        if !turns
            || scene.targets.get(scene.root as usize).is_some_and(|t| t.has_token_fields == Some(false))
            || scene.targets.iter().all(|t| t.token_scroll.is_none())
        {
            return None;
        }
        let (mut is_covered, mut has_handler) = (false, false);
        let found = self.walk.first(&scene.tree, scene.root, point, |hit| {
            let Some(t) = scene.targets.get(hit.instance as usize) else { return false };
            if t.is_cursor_field {
                return true;
            }
            is_covered |= t.scroll.is_some();
            if t.on_scroll.is_some() && !t.control.disabled && !std::mem::replace(&mut has_handler, true) {
                is_covered |= !t.control.busy;
            }
            is_covered
        })?;
        let field = found.instance;
        let target = &scene.targets[field as usize];
        if is_covered || target.token_scroll.is_none() || target.control.busy {
            return None;
        }
        self.swallower(scene, point).is_none_or(|swallower| scene.above(field).any(|at| at == swallower)).then_some(field)
    }

    fn turned_field(&mut self, scene: &Scene<'_>) -> Option<u32> {
        let id = self.wheel_field?;
        let at = scene.targets.iter().position(|t| t.identity == id && t.token_scroll.is_some() && !t.control.busy);
        if at.is_none() {
            self.wheel_field = None;
        }
        at.map(|at| at as u32)
    }

    fn turn_tokens(&mut self, scene: &mut Scene<'_>, field: u32, distance: f64, momentum: Phase) {
        let Some(mut s) = scene.token_position(&scene.targets[field as usize]) else { return };
        if momentum == Phase::None {
            self.wheel_router.reset();
            self.wheel_owner = None;
        }
        let wanted = s.value + distance;
        if s.move_by(distance) {
            self.move_scroll(scene, field, s);
            if momentum != Phase::None && wanted == s.value {
                self.changes.push(Change::Consumed);
            }
        } else if momentum == Phase::None {
            self.changes.push(Change::Consumed);
        }
    }

    pub(crate) fn swipe_hit(&mut self, scene: &Scene<'_>, point: Point, row: bool, titles: bool) -> Option<Hit> {
        if !row {
            return self.hit(scene, point, |_, t| t.on_swipe.is_some() && !t.control.disabled);
        }
        let root = scene.targets.get(scene.root as usize)?;
        if !root.has_reveal_rows { return None; }
        let accepts_drag = root.has_reveal_drags && self.hit(scene, point, |id, t| {
            t.scroll.is_some_and(|s| s.horizontal && s.furthest > 1.) && !t.scroll_policy.pager
                || titles
                    && t.control.kind == Kind::Segments
                    && ChoiceInput::find(scene.choices, id).is_some_and(|c| c.overflow() > 0.)
        }).is_none();
        scene.reveal_hit(&mut self.walk, point, accepts_drag)
    }

    fn begin_wheel_swipe(
        &mut self,
        scene: &Scene<'_>,
        point: Point,
        dx: f64,
        inverted: bool,
        time: f64,
    ) -> bool {
        if self.wheel_router.locked(time)
            || scene
                .targets
                .get(scene.root as usize)
                .is_none_or(|t| t.has_swipe_handlers == Some(false))
        {
            return false;
        }
        if !self.late_swipe
            && let Some(hit) = self.swipe_hit(scene, point, true, true)
        {
            let t = &scene.targets[hit.instance as usize];
            let turned = if inverted { dx } else { -dx };
            let leading = (turned > 0.) != t.rtl;
            let start = super::reveal::Gesture {
                instance: hit.instance,
                identity: t.identity,
                rtl: t.rtl,
                phase: Phase::Began,
                time,
                sampled: time,
                direction: if turned > 0. { 1. } else { -1. },
                translation: 0.,
            };
            let open = self.open_rows.iter().find(|(id, ..)| *id == t.identity);
            let refused = self.refused_swipes[usize::from(leading)] && !open.is_some_and(|(_, active, _)| *active);
            let offers = t.reveal_sides & (if leading { 1 } else { 2 }) != 0;
            use super::swipe::Resume;
            if !refused && match open.map_or(Resume::Ended, |(.., resumes)| resumes[usize::from(turned > 0.)]) {
                Resume::Refused => false,
                Resume::Continues => true,
                Resume::Ended => offers,
            } {
                self.streaming_row = t.reveal_drag;
                if self.streaming_row {
                    self.passed_row = Some(start);
                    self.row_stream.samples.clear();
                    self.row_stream.width = scene.tree.nodes[hit.instance as usize].frame.width;
                    let report = self.row_stream.begin(time, t.rtl);
                    self.changes.push(Change::SwipeDrag {
                        instance: hit.instance,
                        report,
                    });
                } else {
                    self.changes.push(Change::RowSwipe(start));
                }
                self.row_swipe = Some(start);
                self.wheel_owner = None;
                return self.continue_row_swipe(dx, inverted, Phase::Changed, time);
            }
            if !refused && !t.reveal_drag {
                self.passed_row = Some(start);
            }
        }
        let Some(hit) = self.swipe_hit(scene, point, false, true) else {
            return false;
        };
        self.view_swipe = Some((hit.instance, dx));
        self.wheel_owner = None;
        self.wheel_router.claim(time);
        self.changes.push(Change::Consumed);
        true
    }

    fn continue_row_swipe(&mut self, dx: f64, inverted: bool, phase: Phase, time: f64) -> bool {
        let Some(mut g) = self.row_swipe else {
            return false;
        };
        (g.time, g.sampled) = (time, time);
        if matches!(phase, Phase::Ended | Phase::Cancelled) {
            g.phase = phase;
            self.row_swipe = None;
            self.wheel_router.reset();
            self.scroll.cancel();
        } else {
            g.translation += if inverted { dx } else { -dx };
            g.phase = Phase::Changed;
            self.row_swipe = Some(g);
            self.wheel_router.claim(time);
        }
        if self.streaming_row {
            let report = if matches!(phase, Phase::Ended | Phase::Cancelled) {
                self.streaming_row = false;
                self.row_stream
                    .finish(None, None, phase == Phase::Cancelled, time, g.rtl)
            } else {
                self.row_stream
                    .change(g.translation, false, None, time, g.rtl)
            };
            self.changes.push(Change::SwipeDrag {
                instance: g.instance,
                report,
            });
        } else {
            self.changes.push(Change::RowSwipe(g));
        }
        true
    }

    pub(crate) fn cancel_swipe_gesture(&mut self, time: f64) -> Option<super::reveal::Gesture> {
        let lifted = if self.row_swipe.is_some() && !self.streaming_row {
            self.continue_row_swipe(0., true, Phase::Cancelled, time);
            match self.changes.pop() {
                Some(Change::RowSwipe(gesture)) => Some(gesture),
                other => {
                    self.changes.extend(other);
                    None
                }
            }
        } else {
            self.continue_row_swipe(0., true, Phase::Cancelled, time);
            None
        };
        if self.view_swipe.take().is_some() {
            self.wheel_router.reset();
        }
        lifted
    }

    pub(crate) fn held_swipe(&self) -> Option<super::swipe::Held> {
        use super::swipe::Held;
        match (self.row_swipe, self.view_swipe) {
            (Some(_), _) if self.streaming_row => Some(Held::Drag),
            (Some(_), _) => Some(Held::Row),
            (None, Some(_)) => Some(Held::View),
            (None, None) => None,
        }
    }

    fn continue_view_swipe(&mut self, scene: &Scene<'_>, dx: f64, phase: Phase, time: f64) -> bool {
        let Some((instance, distance)) = self.view_swipe else {
            return false;
        };
        if matches!(phase, Phase::Ended | Phase::Cancelled) {
            self.view_swipe = None;
            self.wheel_router.reset();
            self.scroll.cancel();
            if let Some(t) = scene.targets.get(instance as usize)
                && phase == Phase::Ended
                && let Some(action) = t.on_swipe
                && let Some(direction) = super::swipe::view_direction(distance, !t.control.disabled, t.rtl)
            {
                self.changes.push(Change::Swipe {
                    instance,
                    action,
                    direction,
                });
                return true;
            }
        } else {
            self.view_swipe = Some((instance, distance + dx));
            self.wheel_router.claim(time);
        }
        self.changes.push(Change::Consumed);
        true
    }

    fn wheel_line(&self, precise: bool, strip: bool) -> f64 {
        match (precise, self.mac_wheel, strip) {
            (true, ..) => 1.,
            (false, false, _) => WHEEL_LINE,
            (false, true, false) => super::stretch::LIST_LINE,
            (false, true, true) => super::stretch::STRIP_LINE,
        }
    }

    fn wheel_containers(
        &mut self,
        scene: &mut Scene<'_>,
        point: Point,
        delta: Point,
        precise: bool,
        pulls: bool,
        time: f64,
    ) {
        use super::wheel::Axis;
        if !precise || !self.wheel_router.locked(time) {
            self.wheel_owner = None;
        }
        if self.wheel_owner.is_some_and(|id| {
            scene
                .targets
                .get(id as usize)
                .is_none_or(|t| t.control.busy || t.scroll.is_none_or(|s| s.furthest <= 0.))
                || is_hidden(scene.tree.nodes, id)
        }) {
            self.wheel_owner = None;
            self.wheel_router.reset();
        }
        let kept = pulls && self.wheel_owner.is_some();
        let mut target = self.wheel_owner.or_else(|| self.wheel_container(scene, point));
        let rolls = !precise && self.rolls_wheel && !self.reduces_motion;
        let mut pending = None;
        self.wheel_chain.clear();
        if self.wheel_owner.is_none() && let Some(editor) = self.editor_wheel
            && self.hit(scene, point, |id, t| t.is_cursor_field || scene.visible_scroll(id).is_some())
                .is_some_and(|hit| hit.instance == editor.instance && scene.targets[hit.instance as usize].identity == editor.id)
        {
            self.wheel_chain.push(editor);
        }
        while let Some(id) = target {
            let t = &scene.targets[id as usize];
            if let Some(s) = t.scroll
                && !t.scroll_policy.pager
            {
                let axis = if s.horizontal {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                };
                let mut entry =
                    super::chain::Target::new(t.identity, id, axis, s.value, s.furthest);
                if s.horizontal {
                    let strip = t.scroll_policy.strip(s, t.rtl);
                    entry.redirects = !strip.horizontal_only
                        || !precise && strip.passing_distance(delta.y).is_some();
                    entry.mirrored = !precise && t.rtl;
                } else if let Some((at, roll)) = self.wheel_roll && at == id {
                    pending = Some((id, roll.pending));
                    if self.reduces_motion {
                        self.wheel_roll = None;
                    }
                    if roll.pending * delta.y < 0. {
                        entry.offset = s.clamp(entry.offset + roll.pending);
                    }
                }
                self.wheel_chain.push(entry);
            }
            target = scene.tree.nodes[id as usize].parent.filter(|p| *p < id);
        }
        let strip = self.wheel_chain.iter().find(|t| t.axis == Axis::Horizontal && t.limit > 0.);
        let unit = self.wheel_line(precise, strip.is_some_and(|t| t.redirects || delta.x.abs() > delta.y.abs()));
        let pixels = Point {
            x: delta.x * unit,
            y: delta.y * unit,
        };
        let mut router = std::mem::take(&mut self.wheel_router);
        let chain = std::mem::take(&mut self.wheel_chain);
        let before = self.changes.len();
        let mut turned = None;
        let mut moved = None;
        let (axis, left) = router.route(&chain, pixels, precise, time, |step| {
            if let Some(editor) = &mut self.editor_wheel && step.instance == editor.instance {
                editor.offset = step.offset;
                self.changes.push(Change::Consumed);
                return;
            }
            if pending.is_some_and(|(id, _)| id == step.instance) {
                pending = None;
            }
            let place = if rolls && step.axis == Axis::Vertical {
                let Some(earlier) = turned.replace(step) else {
                    return;
                };
                earlier
            } else {
                step
            };
            let (instance, offset) = (place.instance, place.offset);
            moved = Some(instance);
            if let Some(s) = scene.targets[instance as usize].scroll.as_mut() {
                let start = s.value;
                s.settle(offset);
                let state = *s;
                self.dynamics.forget(instance);
                self.publish_scroll(scene, instance, state);
                self.note_live_scroll(scene, instance, start, state, precise, false, false, time);
            }
        });
        if precise && self.wheel_owner.is_none() && router.axis == Some(axis) {
            self.wheel_owner = chain
                .iter()
                .find(|t| t.axis == axis && t.limit > 0.)
                .filter(|t| self.editor_wheel.is_none_or(|editor| editor.id != t.id))
                .map(|t| t.instance);
        }
        if axis == Axis::Vertical && let Some((id, distance)) = pending {
            if distance * pixels.y > 0. {
                self.wheel_roll = None;
            } else if (turned.is_some() || self.reduces_motion) && let Some(mut s) = scene.targets[id as usize].scroll {
                let start = s.value;
                s.settle(s.clamp(start + distance));
                if s.value != start {
                    self.move_scroll(scene, id, s);
                    self.note_live_scroll(scene, id, start, s, false, false, false, time);
                }
            }
        }
        if let Some(step) = turned {
            let instance = step.instance;
            if let Some(s) = &mut scene.targets[instance as usize].scroll {
                s.settle(s.clamp(s.value));
            }
            let joined = self
                .wheel_roll
                .filter(|(at, _)| *at == instance)
                .and_then(|(_, roll)| roll.joined(step.consumed));
            if let Some(roll) = joined {
                self.wheel_roll = Some((instance, roll));
            } else {
                let roll = super::scroll::WheelRoll::started(step.consumed, time);
                self.wheel_roll = Some((instance, roll));
                self.roll_wheel(scene, time);
            }
            if self.changes.len() == before {
                self.changes.push(Change::Consumed);
            }
        }
        if self.wheel_owner.is_some() && (left == 0. || kept && axis == Axis::Horizontal) && self.changes.len() == before {
            self.changes.push(Change::Consumed);
        }
        if pulls {
            if (!precise || self.host_stops_bounce) && axis == Axis::Vertical && delta.y != 0. {
                self.wheel_list = chain.iter().find(|t| t.axis == axis && t.limit > 0.).map(|t| t.instance);
            }
            let owner = turned.map(|step| step.instance).or(moved).or_else(|| {
                let id = router.owner?;
                chain.iter().find(|t| t.id == id).map(|t| t.instance)
            });
            if let Some(glide) = &mut self.glide {
                glide.owner = owner.map(|id| scene.targets[id as usize].identity);
            }
            if precise && !self.wheel_in_child
                && (axis == Axis::Vertical || delta.x.abs() > delta.y.abs())
            {
                self.stretch_edge(scene, point, -left, axis, owner, time);
            }
        }
        self.wheel_router = router;
        self.wheel_chain = chain;
    }

    fn roll_wheel(&mut self, scene: &mut Scene<'_>, time: f64) {
        let Some((instance, roll)) = self.wheel_roll.take() else {
            return;
        };
        let scale = scene.scale;
        let Some(s) = scene
            .targets
            .get_mut(instance as usize)
            .and_then(|t| t.scroll.as_mut())
        else {
            return;
        };
        let before = s.value;
        self.wheel_roll = roll.advance(s, time, scale).map(|roll| (instance, roll));
        let state = *s;
        if state.value != before {
            self.dynamics.forget(instance);
            self.publish_scroll(scene, instance, state);
            self.note_live_scroll(scene, instance, before, state, false, false, false, time);
        }
    }

    pub(super) fn note_live_scroll(
        &mut self,
        scene: &Scene<'_>,
        instance: u32,
        before: f64,
        s: ScrollPosition,
        precise: bool,
        elastic: bool,
        ends_after: bool,
        time: f64,
    ) {
        if s.horizontal {
            return;
        }
        if let Some(target) = scene.targets.get(instance as usize)
            && target.token_scroll.is_none()
            && !target.scroll_policy.pager
        {
            self.live_scrolls.push(LiveScrollStep {
                identity: target.identity,
                before,
                after: s.value,
                precise,
                elastic,
                ends_after,
                held: self.pressed_bar() == Some(instance),
                time,
            });
        }
    }

    pub(crate) fn take_live_scrolls(&mut self) -> (Vec<LiveScrollStep>, bool) {
        (
            std::mem::take(&mut self.live_scrolls),
            std::mem::take(&mut self.live_scroll_cancelled),
        )
    }

    fn publish_scroll(&mut self, scene: &mut Scene<'_>, instance: u32, s: ScrollPosition) {
        self.leave_fling(instance);
        if !s.horizontal {
            self.bars.scrolled = Some((scene.targets[instance as usize].identity, self.bar_time));
        }
        scene.set_scroll_offset(instance, s);
        self.changes.push(Change::Scroll {
            instance,
            offset: s.value,
            sticks_to_bottom: s.sticks_to_bottom,
        });
    }

    pub(crate) fn tab_stop(&self, scene: &Scene<'_>, current: Option<u32>, forward: bool) -> Option<u32> {
        let follower = self
            .focus_follower
            .filter(|_| current.or(self.focus).is_none())
            .and_then(|id| scene.targets.iter().position(|target| target.identity == id))
            .map(|at| at as u32);
        follower.filter(|at| forward && scene.focus_order.contains(at)).or_else(|| {
            FocusOrder::step(scene.focus_order, scene.focus_left_out, current.or(follower), forward)
        })
    }

    pub(crate) fn clear_tab_place(&mut self) {
        self.host_tab_path.clear();
        self.focus_follower = None;
    }

    pub(crate) fn track_tab_ring(&mut self, instances: &[crate::session::Instance], id: InstanceId, at: Option<u32>) {
        if let Some(at) = at {
            self.clear_tab_place();
            self.host_tab_path.extend(focus_path(instances, Some(at)));
        } else if self.host_tab_path.first().is_some_and(|&(_, held)| held == id) {
            self.focus_follower = removed_follower(instances, &self.host_tab_path);
            self.host_tab_path.clear();
        }
    }

    pub(crate) fn set_focus(&mut self, next: Option<u32>) {
        if self.focus != next {
            self.clear_tab_place();
            self.pending_field = None;
            self.has_marked_text = false;
            self.focus = next;
            self.changes.push(Change::Focus(next));
        }
    }

    fn emit_hover(&mut self, scene: &Scene<'_>, id: u32, inside: bool, p: Option<Point>) -> bool {
        let Some(t) = scene.targets.get(id as usize) else {
            return false;
        };
        let Some(action) = t.on_hover else {
            return false;
        };
        let local = if t.hover_point {
            if let Some(p) = p {
                self.hover_point = p;
            }
            Some(self.hover_point)
        } else {
            None
        };
        self.changes.push(Change::Hover {
            instance: id,
            action,
            inside,
            local,
        });
        true
    }

    fn point_in_left_view(&mut self, scene: &Scene<'_>, p: Point) -> Option<Point> {
        let old = self.hover.filter(|_| !self.holds_bar())?;
        let hears_point = scene
            .targets
            .get(old as usize)
            .is_some_and(|t| t.hover_point);
        (hears_point && (self.bars_are_frozen || scene.bar_at(&mut self.walk, p).is_none()))
            .then(|| self.walk.point_inside(&scene.tree, scene.root, old, p))
            .flatten()
    }

    fn scrub_hover(&mut self, scene: &Scene<'_>, hit: Option<Hit>) {
        if scene.sliders.is_empty() && !self.scrub.has_hover()
            || self
                .press
                .as_ref()
                .is_some_and(|p| matches!(p.tracking, Tracking::Slider(_)))
        {
            return;
        }
        self.move_scrub_hover(scene, hit.and_then(|h| scene.slider_hit(h)));
    }

    fn move_scrub_hover(&mut self, scene: &Scene<'_>, hit: Option<(usize, Point)>) {
        let next = hit.map(|(index, local)| {
            let slider = scene.sliders[index];
            (slider.scrubber, slider.hover_value(local))
        });
        let find = |id| scene.sliders.iter().find(|s| s.scrubber.id == id);
        self.scrub.move_hover(
            next.map(|n| n.0),
            next.map(|n| n.1),
            |id| find(id).map(|s| s.scrubber),
            |change| {
                if let Some(slider) = find(change.id) {
                    self.changes.push(Change::Scrub {
                        instance: slider.instance,
                        action: change.action,
                        phase: super::tracking::Phase::Hover,
                        value: change.value,
                    });
                }
            },
        );
    }

    fn presses_view(&self, scene: &Scene<'_>) -> bool {
        self.press.as_ref().is_some_and(|press| {
            let is_slid = matches!(press.tracking, Tracking::Slider(_) | Tracking::Steps);
            !is_slid && scene.targets.get(press.instance as usize).is_some_and(|t| t.control.kind != Kind::ChartPreview)
        })
    }

    pub(crate) fn resting_pointer(&self) -> Option<Point> {
        match &self.tips {
            _ if !self.is_free() => None,
            Some(tips) => tips.pointer(),
            None => self.rests_at.filter(|_| self.looks_again),
        }
    }

    fn is_free(&self) -> bool {
        self.press.is_none() && !self.drags()
    }

    pub(crate) fn look_again(&mut self, scene: &Scene<'_>, p: Point, time: f64) -> bool {
        let old = (self.hover_color, self.hover_content, self.bars.shown);
        self.show_bar(scene, Some(p));
        self.look(scene, p, true, time);
        old != (self.hover_color, self.hover_content, self.bars.shown)
    }

    fn hover_targets(&mut self, scene: &Scene<'_>, p: Point, questions: u8) -> super::pointer::HoverTargets {
        use super::pointer::{HoverCandidate, HoverTargets};
        let mut targets = HoverTargets::new(questions);
        let mut bar = BarHits::default();
        if !targets.complete() && !self.holds_bar() {
            let mut slot = None;
            self.walk.first(&scene.tree, scene.root, p, |hit| {
                let bar_checked = self.bars_are_frozen || bar.take(scene, hit);
                if let Some(t) = scene.targets.get(hit.instance as usize)
                    && slot.is_none_or(|slot| scene.above(slot).any(|at| at == hit.instance))
                {
                    if self.covered == Some(t.identity) {
                        slot = Some(hit.instance);
                    }
                    targets.take(HoverCandidate {
                        instance: hit.instance,
                        local: hit.point,
                        busy: t.control.busy,
                        disabled: t.control.disabled,
                        action: t.on_hover.is_some(),
                        color: t.hover_color,
                        content: t.state_content,
                        scrub: t.scrub_hover && t.control.kind == Kind::Slider,
                        tooltip: t.tooltip.is_some()
                            && questions & 64 != 0
                            && targets.targets[6].is_none()
                            && !is_hidden(scene.tree.nodes, hit.instance),
                        ..Default::default()
                    });
                }
                bar_checked && targets.complete()
            });
        }
        if scene.bar(&bar).is_some() {
            return HoverTargets::new(0);
        }
        targets.drop_busy();
        targets
    }

    pub(crate) fn pointer_look(&mut self, scene: &Scene<'_>, point: Point) -> PointerLook {
        if !self.is_free() {
            return PointerLook { held: true, ..Default::default() };
        }
        let questions = scene.targets[scene.root as usize].hover_questions.unwrap_or(u8::MAX);
        let [action, color, content, scrub, _, _, tip] = self.hover_targets(scene, point, questions).targets;
        let identity = |hit: super::pointer::HoverCandidate| scene.targets[hit.instance as usize].identity;
        let changed = self.hover_changed(scene, action)
            || color.map(|h| h.instance) != self.hover_color
            || content.map(|h| h.instance) != self.hover_content
            || scrub.is_some() || self.scrub.has_hover();
        PointerLook {
            held: false,
            changed,
            left: self.has_lost_hovered(scene),
            color: color.map(identity),
            content: content.map(identity),
            tooltip: tip.map(|h| (identity(h), h.instance)),
        }
    }

    fn has_lost_hovered(&self, scene: &Scene<'_>) -> bool {
        self.hover_is_removed || self.hover.is_some_and(|id| {
            scene.targets.get(id as usize).is_none_or(|t| t.control.disabled) || is_hidden(scene.tree.nodes, id)
        })
    }

    fn hover_changed(&self, scene: &Scene<'_>, next: Option<super::pointer::HoverCandidate>) -> bool {
        self.hover_is_removed || next.map(|h| h.instance) != self.hover
            || next.is_some_and(|h| scene.targets[h.instance as usize].hover_point && h.local != self.hover_point)
    }

    pub(crate) fn hears_hover(&self, scene: &Scene<'_>) -> bool {
        self.hover.is_some()
            || self.hover_is_removed
            || scene.targets.get(scene.root as usize).and_then(|t| t.hover_questions).unwrap_or(u8::MAX) & 1 != 0
    }

    pub(crate) fn hover_moves(&mut self, scene: &mut Scene<'_>, p: Point, slide: Option<(u32, f64)>) -> bool {
        if self.hover_is_removed {
            return true;
        }
        let place = scene.slide(slide);
        let next = self.hover_targets(scene, p, 1).targets[0];
        scene.put_back(place);
        self.hover_changed(scene, next)
    }

    fn leave_removed(&mut self) {
        if std::mem::take(&mut self.hover_is_removed) {
            self.changes.push(Change::LeaveHovered);
        }
    }

    fn look(&mut self, scene: &Scene<'_>, p: Point, relights: bool, time: f64) -> [Option<Hit>; 7] {
        let questions = scene
            .targets
            .get(scene.root as usize)
            .and_then(|t| t.hover_questions)
            .unwrap_or(u8::MAX);
        let asks_tips = self.tips.is_some() && self.is_free();
        let targets = self.hover_targets(scene, p, if asks_tips { questions } else { questions & !64 });
        let hits = targets.targets.map(|target| {
            target.map(|h| Hit {
                instance: h.instance,
                point: h.local,
            })
        });
        if let Some(tips) = &mut self.tips {
            let target = hits[6].map(|h| scene.targets[h.instance as usize].identity);
            tips.aim(target, Some(p), time);
        }
        let color = hits[1].map(|h| h.instance);
        if relights && color != self.hover_color {
            self.hover_color = color;
            self.changes.push(Change::HoverColor(color));
        }
        let content_target = hits[2].map(|h| h.instance);
        if relights && content_target != self.hover_content {
            self.hover_content = content_target;
            self.changes.push(Change::HoverContent(content_target));
        }
        hits
    }

    fn hover(&mut self, scene: &Scene<'_>, p: Point, leave: Option<Point>, content: bool, relights: bool, time: f64) {
        self.leave_removed();
        let [hit, _, _, scrubbed, ..] = self.look(scene, p, relights, time);
        self.scrub_hover(scene, scrubbed);
        self.hover_action(scene, hit, leave, Some(p), content);
    }

    fn hover_action(&mut self, scene: &Scene<'_>, hit: Option<Hit>, leave: Option<Point>, p: Option<Point>, content: bool) {
        let next = hit.map(|h| h.instance);
        if self.hover == next {
            if let Some(h) = hit
                && scene.targets[h.instance as usize].hover_point
                && (!content || h.point != self.hover_point)
            {
                self.emit_hover(scene, h.instance, true, Some(h.point));
            }
            return;
        }
        let leave = leave.or_else(|| self.point_in_left_view(scene, p?));
        if let Some(old) = self.hover
            && self.emit_hover(scene, old, false, leave)
            && content
        {
            self.hover = None;
            self.changes.push(Change::SearchHoverAgain);
            return;
        }
        self.hover = next;
        if let Some(h) = hit {
            self.emit_hover(scene, h.instance, true, Some(h.point));
        }
    }
}

fn focus_path(instances: &[crate::session::Instance], focus: Option<u32>) -> impl Iterator<Item = (u32, InstanceId)> + '_ {
    std::iter::successors(focus, |&at| instances.get(at as usize)?.parent.filter(|&up| up < at))
        .filter_map(|at| Some((at, instances.get(at as usize)?.identity)))
}

fn removed_follower(instances: &[crate::session::Instance], path: &[(u32, InstanceId)]) -> Option<InstanceId> {
    let is_gone = |id| instances.iter().all(|instance| instance.identity != id);
    let &(at, _) = path.iter().rev().find(|(_, id)| is_gone(*id))?;
    Some(instances.get(at as usize)?.identity)
}

#[derive(Default)]
pub struct CapturedInstances {
    ids: [Option<crate::identity::InstanceId>; 18],
    focus_path: Vec<(u32, crate::identity::InstanceId)>,
    drag_anchor: Option<crate::session::LazyAnchor>,
    press_anchor: Option<crate::session::LazyAnchor>,
}

impl CapturedInstances {
    pub fn pointed(&self) -> crate::layout::Pointed {
        let [pressed, colored, content, ..] = self.ids;
        crate::layout::Pointed { pressed, colored, content }
    }

    pub fn focused(&self) -> Option<crate::identity::InstanceId> {
        self.ids[3]
    }

    pub fn pressed(&self) -> Option<crate::identity::InstanceId> {
        self.ids[5]
    }

    pub(crate) fn kept_gestures(&self) -> [Option<crate::identity::InstanceId>; 4] {
        [self.ids[6], self.ids[7], self.ids[10], self.ids[11]]
    }

    pub fn focus(&self, instances: &[crate::session::Instance]) -> Option<u32> {
        let focus = self.focused()?;
        instances.iter().position(|instance| instance.identity == focus).map(|index| index as u32)
    }
}

impl Controls {
    pub fn pointed(&self, instances: &[crate::session::Instance]) -> crate::layout::Pointed {
        let [pressed, colored, content] = [self.press_look, self.hover_color, self.hover_content]
            .map(|index| instances.get(index? as usize).map(|instance| instance.identity));
        crate::layout::Pointed { pressed, colored, content }
    }

    pub fn pressed(&self, instances: &[crate::session::Instance]) -> Option<crate::identity::InstanceId> {
        let index = self.press.as_ref()?.instance;
        instances.get(index as usize).map(|instance| instance.identity)
    }

    pub(crate) fn kept_gestures(&self, instances: &[crate::session::Instance]) -> [Option<crate::identity::InstanceId>; 4] {
        [
            self.drag.as_ref().map(|d| d.instance),
            self.press_handler.map(|p| p.0),
            self.pinches[0].instance,
            self.pinches[1].instance,
        ]
        .map(|index| instances.get(index? as usize).map(|instance| instance.identity))
    }

    pub fn focused(&self, instances: &[crate::session::Instance]) -> Option<crate::identity::InstanceId> {
        instances.get(self.focus? as usize).map(|instance| instance.identity)
    }

    pub(crate) fn tracks_instances(&self) -> bool {
        self.removed_press_handler.is_some() || self.removed_drag.is_some() || self.held_instances().iter().any(Option::is_some)
    }

    pub fn capture(&self, session: &mut crate::session::Session<'_>) -> CapturedInstances {
        if self.keeps_hovered {
            session.hold_hovered(self.hover, self.hover_point);
        }
        if self.removed_drag.is_none()
            && !self.changes.iter().any(|change| matches!(change, Change::LeaveDragged(_)))
        {
            session.hold_dragged(
                self.drag.as_ref().map(|drag| drag.instance),
                self.drag_anchor.as_ref().map(|anchor| anchor.origin),
            );
        }
        if self.removed_press_handler.is_none()
            && !self.changes.iter().any(|change| matches!(change, Change::LeavePressed(_)))
        {
            session.hold_pressed(
                self.press_handler.map(|(instance, ..)| instance),
                self.press_anchor.as_ref().map(|anchor| anchor.origin),
            );
        }
        session.retain_pinched(|kind| {
            self.pinches[kind as usize].removed.is_some()
                || self.changes.iter().any(|change| {
                    matches!(change, Change::LeavePinch { kind: k, .. } if *k == kind)
                })
        });
        session.hold_focused(self.focus);
        let mut captured = self.capture_instances(session.instances());
        if self.drag_anchor.is_none()
            && let Some(drag) = &self.drag
        {
            captured.drag_anchor = session.lazy_anchor(drag.instance);
        }
        if self.press_anchor.is_none()
            && let Some((instance, ..)) = self.press_handler
        {
            captured.press_anchor = session.lazy_anchor(instance);
        }
        captured
    }

    pub(crate) fn rebind(&mut self, mut captured: CapturedInstances, session: &mut crate::session::Session<'_>) {
        let (hovered, dragged) = (self.hover.is_some(), self.drag.is_some());
        let pressed = self.press_handler.is_some();
        let drag_anchor = captured.drag_anchor.take();
        let press_anchor = captured.press_anchor.take();
        self.rebind_instances(captured, session.instances());
        if (self.drag.is_some() || self.removed_drag.is_some()) && self.drag_anchor.is_none() {
            self.drag_anchor = drag_anchor;
        }
        if (self.press_handler.is_some() || self.removed_press_handler.is_some())
            && self.press_anchor.is_none()
        {
            self.press_anchor = press_anchor;
        }
        if let Some(anchor) = &self.drag_anchor {
            let current = self.drag.as_ref().map(|drag| drag.instance);
            if let Some(id) = session.resolve_lazy_anchor(current, anchor) {
                if let Some(drag) = &mut self.drag {
                    drag.instance = id;
                } else if let Some(mut drag) = self.removed_drag.take() {
                    drag.instance = id;
                    self.drag = Some(drag);
                    session.reattach_dragged();
                }
            } else {
                let lost = if let Some(mut drag) = self.drag.take() {
                    drag.shape = drag.origin_shape;
                    self.removed_drag = Some(drag);
                    true
                } else {
                    dragged
                };
                if lost && !session.lose_dragged() {
                    self.removed_drag = None;
                    self.drag_anchor = None;
                    self.drag_origin = None;
                }
            }
        } else if dragged && self.drag.is_none() && !session.lose_dragged() {
            self.removed_drag = None;
            self.drag_origin = None;
        }
        if let Some(anchor) = &self.press_anchor {
            let current = self.press_handler.map(|(instance, ..)| instance);
            if let Some(id) = session.resolve_lazy_anchor(current, anchor) {
                if let Some(handler) = &mut self.press_handler {
                    handler.0 = id;
                } else if let Some((point, local)) = self.removed_press_handler.take() {
                    self.press_handler = Some((id, point, local));
                    session.reattach_pressed();
                }
            } else {
                let lost = if let Some((_, point, local)) = self.press_handler.take() {
                    self.removed_press_handler = Some((point, local));
                    true
                } else {
                    pressed
                };
                if lost && !session.lose_pressed() {
                    self.removed_press_handler = None;
                    self.press_anchor = None;
                    self.press_origin = None;
                }
            }
        } else if pressed && self.press_handler.is_none() && !session.lose_pressed() {
            self.removed_press_handler = None;
            self.press_origin = None;
        }
        if let Some(Press { instance, tracking: Tracking::Titles(titles), .. }) = &mut self.press {
            let steps = session.instances().get(*instance as usize)
                .and_then(|i| i.properties.slice(session.properties()))
                .and_then(|props| props.iter().rev().find(|p| p.key == crate::layout::page::STEPS && p.action.is_none()));
            let count = match steps.map(|p| p.value) {
                Some(crate::model::Value::List(items)) => items.count as usize,
                _ => 0,
            };
            titles.state.follow_title_count(count);
            if !titles.state.tracking() {
                self.press = None;
            }
        }
        let hidden = |instance| {
            std::iter::successors(Some(instance), |&child| {
                session.instances().get(child as usize)?.parent.filter(|&p| p < child)
            }).any(|at| crate::access::holds(session, at, crate::access::key::HIDDEN).unwrap_or(true))
        };
        if let Some(Press { instance, tracking: Tracking::Slider(slide), .. }) = &mut self.press {
            slide.stopped |= hidden(*instance)
                || slide.knob && !crate::access::can_adjust(session, *instance).unwrap_or(false);
        }
        if let Some(Press { instance, tracking, state, due }) = &mut self.press
            && ((matches!(tracking, Tracking::Color | Tracking::Titles(_)) || state.ends_with_button
                || matches!(tracking, Tracking::None) && due.is_some())
                && !crate::access::can_adjust(session, *instance).unwrap_or(false)
                || matches!(tracking, Tracking::Color | Tracking::Titles(_) | Tracking::None) && hidden(*instance))
        {
            if state.ends_with_button || matches!(tracking, Tracking::None) {
                self.press_look = None;
            }
            if matches!(tracking, Tracking::Switch(..))
                && crate::access::holds(session, *instance, crate::access::key::DISABLED).unwrap_or(false)
            {
                state.held = true;
                *due = None;
            } else {
                self.press = None;
            }
        }
        if self.keeps_hovered && hovered && self.hover.is_none() {
            self.hover_is_removed = true;
            session.lose_hovered();
        }
    }

    pub(crate) fn held_instances(&self) -> [Option<u32>; 18] {
        let (scroll, momentum) = self.scroll.indices();
        [
            self.press_look,
            self.hover_color,
            self.hover_content,
            self.focus,
            self.hover,
            self.press.as_ref().map(|p| p.instance),
            self.drag.as_ref().map(|d| d.instance),
            self.press_handler.map(|p| p.0),
            scroll,
            momentum,
            self.pinches[0].instance,
            self.pinches[1].instance,
            self.wheel_owner,
            self.view_swipe.map(|v| v.0),
            self.row_swipe.map(|v| v.instance),
            self.wheel_roll.map(|v| v.0),
            self.edge.as_ref().map(|edge| edge.instance),
            self.held_switch().map(|(toggle, _)| toggle),
        ]
    }

    pub fn capture_instances(&self, instances: &[crate::session::Instance]) -> CapturedInstances {
        CapturedInstances {
            ids: self.held_instances().map(|id| {
                id.and_then(|i| instances.get(i as usize))
                    .map(|i| i.identity)
            }),
            focus_path: focus_path(instances, self.focus).collect(),
            drag_anchor: None,
            press_anchor: None,
        }
    }

    pub fn rebind_instances(
        &mut self,
        captured: CapturedInstances,
        instances: &[crate::session::Instance],
    ) {
        let mut indices = [None; 18];
        let mut pending = [(0usize, crate::identity::InstanceId(0)); 18];
        let mut pending_len = 0usize;
        for (i, id) in captured.ids.iter().enumerate() {
            if let Some(id) = *id {
                pending[pending_len] = (i, id);
                pending_len += 1;
            }
        }
        if pending_len != 0 {
            for (index, instance) in instances.iter().enumerate() {
                let mut at = 0;
                while at < pending_len {
                    if pending[at].1 == instance.identity {
                        indices[pending[at].0] = u32::try_from(index).ok();
                        pending_len -= 1;
                        pending[at] = pending[pending_len];
                    } else {
                        at += 1;
                    }
                }
                if pending_len == 0 {
                    break;
                }
            }
        }
        let [
            press_look,
            color,
            hover_content,
            focus,
            hover,
            press,
            drag,
            handler,
            scroll,
            momentum,
            magnify,
            rotate,
            wheel_owner,
            view_swipe,
            row_swipe,
            wheel_roll,
            edge,
            toggle,
        ] = indices;
        self.wheel_roll = self.wheel_roll.zip(wheel_roll).map(|((_, r), id)| (id, r));
        self.edge = self.edge.take().zip(edge).map(|(mut held, id)| {
            held.instance = id;
            held
        });
        if self.row_swipe.is_some() && row_swipe.is_none() {
            self.wheel_router.reset();
        }
        self.row_swipe = self.row_swipe.zip(row_swipe).map(|(mut g, id)| {
            g.instance = id;
            g
        });
        if self.view_swipe.is_some() && view_swipe.is_none() {
            self.wheel_router.reset();
        }
        self.view_swipe = self.view_swipe.zip(view_swipe).map(|((_, d), id)| (id, d));
        self.hover_content = hover_content;
        self.press_look = press_look;
        self.wheel_owner = wheel_owner;
        self.hover_color = color;
        self.pinches[0].instance = magnify;
        self.pinches[1].instance = rotate;
        if self.focus.is_some() && focus.is_none() {
            self.focus_is_removed = true;
            self.focus_follower = removed_follower(instances, &captured.focus_path);
        }
        self.focus = focus;
        self.hover = hover;
        if let Some((p, id)) = self.press.as_mut().zip(press) {
            p.instance = id;
            if let Tracking::Switch(_, held) = &mut p.tracking {
                if let Some(toggle) = toggle {
                    *held = toggle;
                } else {
                    p.tracking = Tracking::None;
                }
            }
        } else {
            self.press = None;
        }
        if let Some((d, id)) = self.drag.as_mut().zip(drag) {
            d.instance = id;
        } else if let Some(mut drag) = self.drag.take() {
            drag.shape = drag.origin_shape;
            self.removed_drag = Some(drag);
        }
        if let Some(((_, point, local), id)) = self.press_handler.zip(handler) {
            self.press_handler = Some((id, point, local));
        } else if let Some((_, point, local)) = self.press_handler.take() {
            self.removed_press_handler = Some((point, local));
        }
        self.scroll.rebind(scroll, momentum);
        self.dynamics.rebind(instances);
    }
}

#[cfg(test)]
#[path = "pinch_tests.rs"]
mod pinch_tests;

pub struct PagerInput {
    pub owner: Option<InstanceId>,
    pub locked: bool,
    pub precise: bool,
}

pub struct PagerTurn {
    pub owner: Option<InstanceId>,
    pub locked: bool,
    pub consumed: bool,
    pub steps: Vec<super::chain::Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollsAt {
    pub touch: bool,
    pub wheel: bool,
    pub settled: Option<bool>,
}

pub struct WheelTargets {
    pub targets: [Option<u32>; 3],
    pub tokens: bool,
    pub pager: Option<PagerTurn>,
}
