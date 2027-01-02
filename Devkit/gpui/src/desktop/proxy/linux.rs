use super::address::{Place, Route, Target, authority, digits, undotted};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
};
#[cfg(target_os = "linux")]
use std::{env, fs, os::unix::fs::MetadataExt, path::Path, time::SystemTime};

const ENTRIES: usize = 64;
const LONGEST_ENTRY: usize = 2048;

#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum Answer {
    Proxies(Vec<String>),
    Missing,
    Failed,
}

pub fn route(url: &str, ask: impl FnOnce(&str) -> Answer, variable: impl Fn(&str) -> Option<String>) -> Route {
    let Some(target) = Target::new(url) else { return Route::Direct };
    match ask(&asked(url, &target)) {
        Answer::Proxies(entries) => Route::chosen(entries.iter().take(ENTRIES).map(|entry| portal(entry)).chain([Route::Unavailable])),
        Answer::Missing => environment(&target, variable),
        Answer::Failed => Route::Unavailable,
    }
}

#[cfg(target_os = "linux")]
pub fn variable(name: &str) -> Option<String> {
    env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

pub fn files(variable: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let folder = |name: &str| variable(name).filter(|path| path.starts_with('/')).map(PathBuf::from);
    let settings = folder("XDG_CONFIG_HOME").or_else(|| Some(folder("HOME")?.join(".config")));
    settings.map_or_else(Vec::new, |settings| ["dconf/user", "kioslaverc"].map(|name| settings.join(name)).into())
}

#[cfg(target_os = "linux")]
pub fn version(file: &Path) -> Option<(u64, u64, SystemTime)> {
    let found = fs::metadata(file).ok()?;
    Some((found.ino(), found.len(), found.modified().ok()?))
}

fn asked(url: &str, target: &Target) -> String {
    let place = url.split_once("://").map_or("", |(_, rest)| authority(rest).1);
    format!("{}://{}/", target.scheme, place.strip_suffix(':').unwrap_or(place))
}

fn portal(entry: &str) -> Route {
    if entry.eq_ignore_ascii_case("direct://") {
        Route::Direct
    } else if entry.chars().count() <= LONGEST_ENTRY {
        Route::proxy(entry, false)
    } else {
        Route::Unavailable
    }
}

fn environment(target: &Target, variable: impl Fn(&str) -> Option<String>) -> Route {
    let first = |names: &[&str]| names.iter().filter_map(|name| variable(name)).map(|value| value.trim().to_owned()).find(|value| !value.is_empty());
    if first(&["no_proxy", "NO_PROXY"]).is_some_and(|list| target.is_listed(&list, ',', excepts)) {
        return Route::Direct;
    }
    let names: &[&str] = match target.scheme.as_str() {
        "https" => &["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"],
        "http" => &["http_proxy", "all_proxy", "ALL_PROXY"],
        _ => &["all_proxy", "ALL_PROXY"],
    };
    first(names).map_or(Route::Direct, |proxy| Route::proxy(&proxy, true))
}

fn excepts(rule: &str, target: &Target) -> bool {
    if rule == "*" {
        return true;
    }
    if let Some((network, rest)) = rule.split_once('/') {
        let (prefix, port) = rest.split_once(':').map_or((rest, None), |(prefix, port)| (prefix, Some(port)));
        let inside = || Some(is_inside(target.address?, network.parse().ok()?, digits(undotted(prefix))?));
        return target.has_port(port) && inside() == Some(true);
    }
    if let Ok(address) = undotted(rule).parse::<Ipv6Addr>() {
        return target.address == Some(address.into());
    }
    let Some(place) = Place::new(rule).filter(|place| target.has_port(place.port)) else { return false };
    if place.is_bracketed {
        return place.host.parse::<Ipv6Addr>().is_ok_and(|address| target.address == Some(address.into()));
    }
    if let Ok(address) = undotted(place.host).parse::<Ipv4Addr>() {
        return target.address == Some(address.into());
    }
    let name = place.host.to_ascii_lowercase();
    let name = undotted(name.strip_prefix('.').unwrap_or(&name));
    let inside = || target.name.strip_suffix(name).is_some_and(|rest| rest.ends_with('.'));
    target.address.is_none() && !name.is_empty() && (target.name == name || inside())
}

fn is_inside(address: IpAddr, network: IpAddr, prefix: u32) -> bool {
    match (address, network) {
        (IpAddr::V4(address), IpAddr::V4(network)) if prefix <= 32 => (address.to_bits() ^ network.to_bits()).checked_shr(32 - prefix).unwrap_or(0) == 0,
        (IpAddr::V6(address), IpAddr::V6(network)) if prefix <= 128 => (address.to_bits() ^ network.to_bits()).checked_shr(128 - prefix).unwrap_or(0) == 0,
        _ => false,
    }
}
