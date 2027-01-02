use super::audio::lock;
use address::{Endpoint, Route};
#[cfg(target_os = "linux")]
use super::portal::{self, settings::FileWatch as Watch};
#[cfg(target_os = "windows")]
use loom_win32_shell::{proxy, registry::RegistryWatch as Watch};
use safer_ffi::prelude::*;
use std::sync::Mutex;

pub mod address;
#[cfg(any(target_os = "linux", test))]
pub mod linux;
#[cfg(any(target_os = "windows", test))]
mod windows;

static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoomProxyRoute {
    Direct,
    Socks,
    Http,
    Unavailable,
}

#[cfg(target_os = "windows")]
fn route(url: &str) -> Route {
    let settings = proxy::settings();
    windows::route(url, settings.detects, [&settings.script, &settings.proxy, &settings.bypass], |script| proxy::automatic(url, settings.detects, script))
}

#[cfg(target_os = "linux")]
fn route(url: &str) -> Route {
    linux::route(url, portal::proxies, linux::variable)
}

fn noticing<T: PartialEq>(read: impl Fn() -> T, changed: impl Fn()) -> impl FnMut() {
    let mut known = read();
    move || {
        let now = read();
        if now != known {
            known = now;
            changed();
        }
    }
}

#[cfg(target_os = "windows")]
fn watch(changed: impl Fn() + Send + 'static) -> Option<Watch> {
    const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    Watch::new(SETTINGS, noticing(proxy::settings, changed)).ok()
}

#[cfg(target_os = "linux")]
fn watch(changed: impl Fn() + Send + 'static) -> Option<Watch> {
    follow(portal::served(), linux::files(linux::variable), changed)
}

#[cfg(target_os = "linux")]
fn follow(has_portal: bool, files: Vec<std::path::PathBuf>, changed: impl Fn() + Send + 'static) -> Option<Watch> {
    if !has_portal {
        return None;
    }
    let watched = files.clone();
    Watch::start(move || watched.clone(), noticing(move || files.iter().map(|file| linux::version(file)).collect::<Vec<_>>(), changed))
}

fn told(route: Route) -> (LoomProxyRoute, char_p::Box, u16) {
    let (kind, at) = match route {
        Route::Direct => (LoomProxyRoute::Direct, Endpoint::default()),
        Route::Socks(at) => (LoomProxyRoute::Socks, at),
        Route::Http(at) => (LoomProxyRoute::Http, at),
        Route::Unavailable => (LoomProxyRoute::Unavailable, Endpoint::default()),
    };
    (kind, char_p::Box::try_from(at.host).unwrap_or_else(|_| c"".to_owned().into()), at.port)
}

#[ffi_export]
pub fn loom_proxy_resolve(id: u32, url: char_p::Ref<'_>, found: extern "C" fn(u32, LoomProxyRoute, char_p::Raw, u16)) {
    let (kind, host, port) = told(route(url.to_str()));
    found(id, kind, host.as_ref().into(), port);
}

#[ffi_export]
pub fn loom_proxy_observe(changed: Option<extern "C" fn()>) {
    let watch = changed.and_then(|changed| watch(move || changed()));
    let previous = std::mem::replace(&mut *lock(&WATCH), watch);
    drop(previous);
}

#[cfg(test)]
mod tests;
