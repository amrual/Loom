use std::net::{IpAddr, Ipv6Addr};

pub const LONGEST: usize = 64 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Direct,
    Socks(Endpoint),
    Http(Endpoint),
    Unavailable,
}

impl Route {
    pub fn socks(text: &str, bare: bool) -> Self {
        endpoint(text, &["socks5", "socks5h", "socks"], bare, true, 1080).map_or(Self::Unavailable, Self::Socks)
    }

    pub fn http(text: &str, bare: bool) -> Self {
        endpoint(text, &["http"], bare, false, 80).map_or(Self::Unavailable, Self::Http)
    }

    pub fn proxy(text: &str, bare: bool) -> Self {
        match Self::socks(text, false) {
            Self::Unavailable => Self::http(text, bare),
            socks => socks,
        }
    }

    pub fn chosen(entries: impl IntoIterator<Item = Self>) -> Self {
        let mut chosen = Self::Direct;
        for entry in entries {
            match entry {
                Self::Direct => break,
                Self::Socks(_) => return entry,
                Self::Http(_) if !matches!(chosen, Self::Http(_)) => chosen = entry,
                Self::Unavailable if chosen == Self::Direct => chosen = entry,
                _ => {}
            }
        }
        chosen
    }
}

pub struct Place<'a> {
    pub host: &'a str,
    pub is_bracketed: bool,
    pub port: Option<&'a str>,
}

impl<'a> Place<'a> {
    pub fn new(text: &'a str) -> Option<Self> {
        if let Some(inner) = text.strip_prefix('[') {
            let (host, rest) = inner.split_once(']')?;
            let port = if rest.is_empty() { None } else { Some(rest.strip_prefix(':')?) };
            return Some(Self { host, is_bracketed: true, port });
        }
        let (host, port) = text.split_once(':').map_or((text, None), |(host, port)| (host, Some(port)));
        Some(Self { host, is_bracketed: false, port })
    }
}

pub fn digits<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

pub fn undotted(name: &str) -> &str {
    name.strip_suffix('.').unwrap_or(name)
}

pub fn port(text: &str) -> Option<u16> {
    digits(text).filter(|port| *port != 0)
}

pub fn authority(text: &str) -> (Option<&str>, &str) {
    let text = &text[..text.find(['/', '?', '#']).unwrap_or(text.len())];
    text.rsplit_once('@').map_or((None, text), |(user, rest)| (Some(user), rest))
}

fn endpoint(text: &str, schemes: &[&str], bare: bool, users: bool, usual: u16) -> Option<Endpoint> {
    if text.len() > LONGEST || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let rest = match text.split_once("://") {
        Some((scheme, rest)) => schemes.iter().any(|known| scheme.eq_ignore_ascii_case(known)).then_some(rest)?,
        None => bare.then_some(text)?,
    };
    let (user, rest) = authority(rest);
    let place = Place::new(rest).filter(|_| users || user.is_none())?;
    let is_host = if place.is_bracketed { place.host.parse::<Ipv6Addr>().is_ok() } else { !place.host.is_empty() && !place.host.contains(['[', ']']) };
    let port = place.port.map_or(Some(usual), port)?;
    is_host.then(|| Endpoint { host: place.host.to_owned(), port })
}

pub struct Target {
    pub scheme: String,
    pub name: String,
    pub address: Option<IpAddr>,
    port: Option<u16>,
}

impl Target {
    pub fn new(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let place = Place::new(authority(rest).1).filter(|place| !scheme.is_empty() && !place.host.is_empty())?;
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "ws" => "http".to_owned(),
            "wss" => "https".to_owned(),
            other => other.to_owned(),
        };
        let given = place.port.filter(|port| !port.is_empty());
        let usual = match scheme.as_str() {
            "http" => Some(80),
            "https" => Some(443),
            _ => None,
        };
        let name = place.host.to_lowercase();
        Some(Self {
            scheme,
            address: undotted(&name).parse().ok(),
            name: undotted(&name).to_owned(),
            port: given.map_or(usual, port),
        })
    }

    pub fn has_port(&self, given: Option<&str>) -> bool {
        given.is_none_or(|given| port(given).is_some_and(|given| self.port == Some(given)))
    }

    pub fn is_listed(&self, list: &str, separator: char, excepts: impl Fn(&str, &Self) -> bool) -> bool {
        list.len() <= LONGEST
            && list.is_ascii()
            && self.name.is_ascii()
            && list.split(|c: char| c == separator || c.is_whitespace()).any(|rule| !rule.is_empty() && excepts(rule, self))
    }
}
