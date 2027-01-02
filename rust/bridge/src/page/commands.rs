pub const SET: i64 = 0;
pub const HANDLE: i64 = 1;
pub const TICK: i64 = 2;
pub const SOURCE: i64 = 4;
pub const ANSWER: i64 = 5;

pub mod control {
    pub const PRESS: i64 = 0;
    pub const RELEASE: i64 = 1;
    pub const HOVER: i64 = 2;
    pub const WHEEL: i64 = 3;
    pub const KEY: i64 = 4;
    pub const TRAVERSE: i64 = 5;
    pub const MOVE_PRESS: i64 = 6;
    pub const CANCEL_PRESS: i64 = 7;
    pub const DOUBLE_TAP: i64 = 8;
    pub const WHEEL_RULES: i64 = 9;
    pub const WHEEL_FRAME: i64 = 10;
    pub const LEAVE: i64 = 11;
    pub const CHECK_HOLD: i64 = 12;
    pub const SWIPE_RULES: i64 = 13;
    pub const DROP_SWIPE: i64 = 14;
    pub const CONTEXT_MENU: i64 = 15;
    pub const PINCH: i64 = 16;
    pub const DRAG_BEGIN: i64 = 17;
    pub const DRAG_MOVE: i64 = 18;
    pub const DRAG_END: i64 = 19;
    pub const REVEAL_FOCUS: i64 = 19;
    pub const LIFT_SPEED: i64 = 22;
    pub const HOST_BOUNCES: i64 = 23;
    pub const HOST_RESTS: i64 = 24;
    pub const STRETCH_EDGE: i64 = 25;
    pub const ESCAPE: i64 = 26;
    pub const CANCEL_SCROLL: i64 = 27;
    pub const BAR_PRESS: i64 = 28;
    pub const PAGER_WHEEL: i64 = 29;
    pub const OVERHEARD: i64 = 34;
    pub const CANCEL_PINCHES: i64 = 35;
    pub const KEEPS_FOCUS: i64 = 36;
}

pub mod typing {
    pub const KEY: i64 = 11;
    pub const TEXT: i64 = 12;
    pub const PASTE: i64 = 13;
    pub const MARKED: i64 = 14;
    pub const UNMARK: i64 = 15;
    pub const FOCUS: i64 = 16;
    pub const SELECT: i64 = 18;
    pub const DRAG: i64 = 21;
}

pub mod sign {
    pub const PULSE: i64 = 0;
    pub const SHAKE: i64 = 1;
    pub const LIGHT: i64 = 2;
    pub const DARK: i64 = 3;
}
