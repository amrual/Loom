use std::cell::RefCell;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomPointerMove {
    dx: f32,
    dy: f32,
}

type Spot = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    fn center(self) -> Spot {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }
}

struct Warp {
    home: Spot,
    area: Area,
}

enum Lock {
    Warp(Warp),
    Held,
}

impl Warp {
    fn step(&mut self, pointer: Spot, area: Area) -> (bool, LoomPointerMove) {
        if area != self.area {
            self.area = area;
            return (true, LoomPointerMove::default());
        }
        let center = area.center();
        let (dx, dy) = (pointer.0 - center.0, pointer.1 - center.1);
        (dx != 0 || dy != 0, LoomPointerMove { dx: dx as f32, dy: dy as f32 })
    }
}

thread_local! {
    static LOCK: RefCell<Option<Lock>> = RefCell::default();
}

#[cfg(target_os = "linux")]
mod follow;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use follow::{follow, pressed};
#[cfg(target_os = "linux")]
pub use wayland::leave;
pub use wayland::is_held;
#[cfg(target_os = "linux")]
use x11 as desk;

#[cfg(not(target_os = "linux"))]
mod wayland {
    use super::LoomPointerMove;

    pub fn lock() -> bool {
        false
    }

    pub fn step() -> (LoomPointerMove, bool) {
        Default::default()
    }

    pub fn is_held() -> bool {
        false
    }

    pub fn unlock() {}
}

#[cfg(target_os = "windows")]
mod desk {
    use super::{Area, Spot};
    use winsafe::{ClipCursor, GetCursorPos, HWND, RECT, SetCursorPos, ShowCursor};

    pub fn area() -> Option<Area> {
        let window = HWND::GetActiveWindow()?;
        let area = window.ClientToScreenRc(window.GetClientRect().ok()?).ok()?;
        (area.right - area.left > 2 && area.bottom - area.top > 2)
            .then_some(Area { left: area.left, top: area.top, right: area.right, bottom: area.bottom })
    }

    pub fn pointer() -> Option<Spot> {
        GetCursorPos().ok().map(|spot| (spot.x, spot.y))
    }

    pub fn hold(area: Area) -> bool {
        let Area { left, top, right, bottom } = area;
        ClipCursor(Some(&RECT { left, top, right, bottom })).is_ok() && place(area.center())
    }

    pub fn place(spot: Spot) -> bool {
        SetCursorPos(spot.0, spot.1).is_ok()
    }

    pub fn free() {
        _ = ClipCursor(None);
    }

    pub fn show(visible: bool) {
        ShowCursor(visible);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod desk {
    use super::{Area, Spot};

    pub fn area() -> Option<Area> {
        None
    }

    pub fn pointer() -> Option<Spot> {
        None
    }

    pub fn hold(_: Area) -> bool {
        false
    }

    pub fn place(_: Spot) -> bool {
        false
    }

    pub fn free() {}

    pub fn show(_: bool) {}
}

#[cfg(not(test))]
pub(crate) fn host_capture() -> loom_bridge::PointerCaptureHost {
    loom_bridge::PointerCaptureHost {
        lock: loom_pointer_lock,
        is_locked: loom_pointer_locked,
        take_move: || {
            let step = loom_pointer_move();
            (f64::from(step.dx), f64::from(step.dy))
        },
        unlock: loom_pointer_unlock,
    }
}

pub(crate) fn loom_pointer_lock() -> bool {
    if loom_pointer_locked() {
        return false;
    }
    if wayland::lock() {
        LOCK.set(Some(Lock::Held));
        return true;
    }
    let Some((area, home)) = desk::area().zip(desk::pointer()) else { return false };
    if !desk::hold(area) {
        desk::free();
        return false;
    }
    desk::show(false);
    LOCK.set(Some(Lock::Warp(Warp { home, area })));
    true
}

pub(crate) fn loom_pointer_locked() -> bool {
    LOCK.with_borrow(Option::is_some)
}

pub(crate) fn loom_pointer_move() -> LoomPointerMove {
    match LOCK.with_borrow(|lock| lock.as_ref().map(|lock| matches!(lock, Lock::Held))) {
        None => return LoomPointerMove::default(),
        Some(true) => {
            let (step, is_locked) = wayland::step();
            if !is_locked {
                loom_pointer_unlock();
            }
            return step;
        }
        Some(false) => {}
    }
    let seen = desk::area().zip(desk::pointer());
    let step = LOCK.with_borrow_mut(|lock| {
        let (Some(Lock::Warp(warp)), Some((area, pointer))) = (lock, seen) else { return None };
        Some((warp.step(pointer, area), area))
    });
    let Some(((moved, step), area)) = step else {
        loom_pointer_unlock();
        return LoomPointerMove::default();
    };
    if moved && !desk::hold(area) {
        loom_pointer_unlock();
    }
    step
}

pub(crate) fn loom_pointer_unlock() {
    match LOCK.take() {
        Some(Lock::Warp(warp)) => {
            desk::free();
            desk::place(warp.home);
            desk::show(true);
        }
        Some(Lock::Held) => wayland::unlock(),
        None => {}
    }
}

#[cfg(test)]
pub(crate) use trial::host_capture;

#[cfg(test)]
pub(crate) mod trial {
    use std::cell::{Cell, RefCell};

    thread_local! {
        pub static IS_LOCKED: Cell<bool> = const { Cell::new(false) };
        pub static IS_REFUSED: Cell<bool> = const { Cell::new(false) };
        pub static LOCKS: Cell<usize> = const { Cell::new(0) };
        pub static MOVES: RefCell<Vec<(f64, f64)>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn take_desk() {
        super::LOCK.set(Some(super::Lock::Held));
    }

    pub(crate) fn host_capture() -> loom_bridge::PointerCaptureHost {
        loom_bridge::PointerCaptureHost {
            lock: || {
                let locks = !IS_REFUSED.get();
                LOCKS.set(LOCKS.get() + usize::from(locks));
                IS_LOCKED.set(locks);
                locks
            },
            is_locked: || IS_LOCKED.get(),
            take_move: || MOVES.take().iter().fold((0., 0.), |(x, y), (dx, dy)| (x + dx, y + dy)),
            unlock: || IS_LOCKED.set(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area { left: 100, top: 50, right: 501, bottom: 350 };

    #[test]
    fn a_move_is_the_way_from_the_middle_of_the_window() {
        let mut lock = Warp { home: (120, 60), area: AREA };
        assert_eq!(AREA.center(), (300, 200));
        assert_eq!(lock.step((300, 200), AREA), (false, LoomPointerMove::default()));
        assert_eq!(lock.step((312, 193), AREA), (true, LoomPointerMove { dx: 12., dy: -7. }));
        assert_eq!(lock.step((100, 349), AREA), (true, LoomPointerMove { dx: -200., dy: 149. }));
        assert_eq!(lock.home, (120, 60));
    }

    #[test]
    fn a_window_that_moved_takes_the_pointer_along_without_a_step() {
        let mut lock = Warp { home: (120, 60), area: AREA };
        let moved = Area { left: -400, top: 50, right: 1, bottom: 350 };
        assert_eq!(lock.step((300, 200), moved), (true, LoomPointerMove::default()));
        assert_eq!(lock.step(moved.center(), moved), (false, LoomPointerMove::default()));
        assert_eq!(lock.step((-201, 200), moved), (true, LoomPointerMove { dx: -2., dy: 0. }));
    }

    #[test]
    fn nothing_moves_without_a_lock() {
        assert!(!loom_pointer_locked());
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());
        loom_pointer_unlock();
        assert!(!loom_pointer_locked());
    }
}
