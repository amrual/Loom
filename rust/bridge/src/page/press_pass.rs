use super::{LoomBridgeAnswer, bytes, input::{integer, list, packet}};
use loom_runtime::session::Input;
use std::{cell::Cell, sync::OnceLock};

thread_local! {
    static ASKED: Cell<Option<u64>> = const { Cell::new(None) };
}

static WAKE: OnceLock<fn()> = OnceLock::new();

pub fn set_press_wake(wake: fn()) {
    let _ = WAKE.set(wake);
}

pub fn passed_press() -> Option<u64> {
    ASKED.get()
}

pub fn take_passed_press() -> Option<u64> {
    ASKED.take()
}

pub(super) fn request(data: &[u8]) -> Option<LoomBridgeAnswer> {
    let page = packet(data, |root| match list(root)? {
        [Input::Text("passesPress"), page] => integer::<u64>(*page),
        _ => None,
    })?;
    let waited = ASKED.replace(Some(page)).unwrap_or(0);
    if let Some(wake) = WAKE.get() {
        wake();
    }
    Some(bytes(|| Some(waited.to_le_bytes().to_vec())))
}
