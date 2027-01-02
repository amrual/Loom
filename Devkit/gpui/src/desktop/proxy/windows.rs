use super::address::{LONGEST, Place, Route, Target, port, undotted};
use std::net::{IpAddr, Ipv6Addr};

pub fn route(url: &str, detects: bool, [script, proxy, bypass]: [&str; 3], automatic: impl FnOnce(&str) -> Option<String>) -> Route {
    let script = script.trim();
    if detects || !script.is_empty() {
        if let Some(found) = automatic(script) {
            return named(url, &found, "");
        }
        if !script.is_empty() && proxy.is_empty() {
            return Route::Unavailable;
        }
    }
    named(url, proxy, bypass)
}

fn named(url: &str, proxies: &str, bypass: &str) -> Route {
    match Target::new(url) {
        Some(target) if !target.is_listed(bypass, ';', excepts) => listed(proxies, &target.scheme),
        _ => Route::Direct,
    }
}

fn listed(proxies: &str, scheme: &str) -> Route {
    if proxies.len() > LONGEST || !proxies.is_ascii() {
        return Route::Unavailable;
    }
    Route::chosen(proxies.split(';').flat_map(|part| {
        let mut words = part.split_whitespace();
        let kind = words.clone().next().unwrap_or_default().to_ascii_uppercase();
        let mut directive = |read: fn(&str, bool) -> Route| vec![words.nth(1).map_or(Route::Unavailable, |word| read(word, true))];
        match kind.as_str() {
            "PROXY" | "HTTP" => directive(Route::http),
            "SOCKS" | "SOCKS5" => directive(Route::socks),
            "HTTPS" | "SOCKS4" | "SOCKS4A" => vec![Route::Unavailable],
            _ => words.filter_map(|word| setting(word, scheme)).collect(),
        }
    }))
}

fn setting(word: &str, scheme: &str) -> Option<Route> {
    if word.eq_ignore_ascii_case("DIRECT") {
        return Some(Route::Direct);
    }
    let Some((kind, address)) = word.split_once('=') else { return Some(Route::proxy(word, true)) };
    match kind.to_ascii_lowercase().as_str() {
        "socks" | "socks5" => Some(Route::socks(address, true)),
        kind => (kind == scheme).then(|| Route::http(address, true)),
    }
}

fn excepts(rule: &str, target: &Target) -> bool {
    if rule.eq_ignore_ascii_case("<local>") {
        return target.address.map_or(!target.name.contains(['.', ':']), |address| address == Ipv6Addr::LOCALHOST);
    }
    let rest = match rule.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(&target.scheme) => rest,
        Some(_) => return false,
        None => rule,
    };
    let rest = rest.split('/').next().unwrap_or_default();
    let (host, given) = match Place::new(rest) {
        Some(place) if place.is_bracketed || place.port.and_then(port).is_some() => (place.host, place.port),
        _ => (rest, None),
    };
    let host = undotted(host).to_ascii_lowercase();
    let is_named = if host.starts_with('.') { target.name.ends_with(&host) } else { matches(host.as_bytes(), target.name.as_bytes()) };
    target.has_port(given) && (is_named || host.parse::<IpAddr>().is_ok_and(|address| target.address == Some(address)))
}

fn matches(pattern: &[u8], name: &[u8]) -> bool {
    let (mut at, mut read, mut retry) = (0, 0, None);
    while read < name.len() {
        match pattern.get(at) {
            Some(b'*') => {
                retry = Some((at, read));
                at += 1;
            }
            Some(byte) if *byte == b'?' || *byte == name[read] => {
                at += 1;
                read += 1;
            }
            _ => {
                let Some((star, from)) = retry else { return false };
                retry = Some((star, from + 1));
                (at, read) = (star + 1, from + 1);
            }
        }
    }
    pattern[at..].iter().all(|byte| *byte == b'*')
}
