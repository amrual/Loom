use super::{
    address::LONGEST,
    linux::{self, Answer},
    windows, *,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};

const PAC: &str = "https://corp.example/proxy.pac";
const UNUSABLE: [&str; 17] = [
    "socks5://proxy:0",
    "socks5://proxy:65536",
    "socks5://proxy:",
    "socks5://proxy:+80",
    "socks5://proxy:80x",
    "socks5://",
    "socks5://::1:1080",
    "socks5://[10.0.0.5]:1080",
    "socks5://[::1",
    "socks5://pr\u{1}oxy:1080",
    "socks5://proxy:８０",
    "socks4://proxy:1080",
    "socks4a://proxy:1080",
    "https://proxy:443",
    "ftp://proxy:21",
    "http://proxy:0",
    "http://name:word@proxy:8080",
];

fn socks(host: &str, port: u16) -> Route {
    Route::Socks(Endpoint { host: host.into(), port })
}

fn http(host: &str, port: u16) -> Route {
    Route::Http(Endpoint { host: host.into(), port })
}

fn portal(entries: &[&str]) -> Route {
    let entries = entries.iter().map(|entry| entry.to_string()).collect();
    linux::route("https://example.org/", |_| Answer::Proxies(entries), |_| panic!("the portal answered"))
}

fn environment(url: &str, values: &[(&str, &str)]) -> Route {
    let value = |name: &str| values.iter().find(|(given, _)| *given == name).map(|(_, value)| value.to_string());
    linux::route(url, |_| Answer::Missing, value)
}

fn fixed(url: &str, proxy: &str, bypass: &str) -> Route {
    windows::route(url, false, ["", proxy, bypass], |_| panic!("nothing is automatic"))
}

fn listed(proxy: &str) -> Route {
    fixed("https://example.org/", proxy, "")
}

fn scripted(detects: bool, script: &str, proxy: &str, found: Option<&str>) -> Route {
    windows::route("https://example.org/", detects, [script, proxy, ""], |_| found.map(str::to_owned))
}

fn is_excepted(url: &str, list: &str) -> bool {
    let told = environment(url, &[("all_proxy", "socks5://proxy"), ("no_proxy", list)]);
    assert!(told == Route::Direct || told == socks("proxy", 1080), "{url} {list:?}");
    told == Route::Direct
}

fn is_bypassed(url: &str, list: &str) -> bool {
    let told = fixed(url, "socks=proxy", list);
    assert!(told == Route::Direct || told == socks("proxy", 1080), "{url} {list:?}");
    told == Route::Direct
}

#[test]
fn an_unavailable_proxy_is_never_a_direct_connection() {
    let url = "https://example.org/";
    for entry in UNUSABLE {
        assert_eq!(portal(&[entry]), Route::Unavailable, "{entry}");
        assert_eq!(portal(&[entry, "direct://"]), Route::Unavailable, "{entry}");
        assert_eq!(environment(url, &[("https_proxy", entry)]), Route::Unavailable, "{entry}");
        assert_eq!(listed(entry), Route::Unavailable, "{entry}");
        assert_eq!(listed(&format!("{entry}; DIRECT")), Route::Unavailable, "{entry}");
        assert_eq!(scripted(false, PAC, "", Some(&format!("{entry}; DIRECT"))), Route::Unavailable, "{entry}");
    }
    assert_eq!(portal(&[]), Route::Unavailable);
    assert_eq!(linux::route(url, |_| Answer::Failed, |_| panic!("the portal failed")), Route::Unavailable);
    assert_eq!(scripted(false, PAC, "", None), Route::Unavailable);
    assert_eq!(scripted(true, PAC, "", None), Route::Unavailable);
    assert_eq!(scripted(false, PAC, "SOCKS4 10.0.0.5:1080", None), Route::Unavailable);
    assert_eq!(listed(&"socks=proxy;".repeat(LONGEST)), Route::Unavailable);
    assert_eq!(environment(url, &[("https_proxy", &format!("socks5://proxy/{}", "a".repeat(LONGEST)))]), Route::Unavailable);
}

#[test]
fn a_user_name_or_a_password_of_a_proxy_is_never_told() {
    let proxies = ["socks5://secret-name:secret-word@proxy:1080", "http://secret-name:secret-word@proxy:8080", "http://secret-name@proxy", "secret-name:secret-word@proxy:8080", "socks5://secret-name:secret-word@proxy:0", "socks5://secret-name:secret-word@"];
    for proxy in proxies {
        let answers = [
            portal(&[proxy]),
            environment("https://secret-name:secret-word@example.org/", &[("https_proxy", proxy)]),
            listed(proxy),
            listed(&format!("socks={proxy}")),
            listed(&format!("https={proxy}")),
            listed(&format!("SOCKS {proxy}; PROXY {proxy}")),
            scripted(true, PAC, "", Some(&format!("SOCKS5 {proxy}"))),
        ];
        for route in answers {
            let written = format!("{route:?}");
            let (_, host, _) = told(route);
            assert!(!written.contains("secret") && !host.to_str().contains("secret"), "{proxy}");
        }
    }
    let asked = RefCell::new(String::new());
    let ask = |url: &str| {
        asked.replace(url.into());
        Answer::Failed
    };
    linux::route("https://secret-name:secret-word@example.org/secret?secret#secret", ask, |_| None);
    assert_eq!(*asked.borrow(), "https://example.org/");
}

#[test]
fn an_address_without_a_host_is_direct_and_asks_nobody() {
    for url in ["file:///tmp/file", "mailto:name@example.org", "", "://example.org", "https://"] {
        assert_eq!(linux::route(url, |_| panic!("asked"), |_| panic!("read")), Route::Direct, "{url}");
        assert_eq!(fixed(url, "socks=proxy", ""), Route::Direct, "{url}");
    }
}

#[test]
fn only_the_scheme_the_host_and_the_port_are_asked() {
    for (url, expected) in [
        ("https://name:word@10.1.2.3:443/path?a=1#b", "https://10.1.2.3:443/"),
        ("https://example.org/some/path", "https://example.org/"),
        ("http://example.org:8080/path", "http://example.org:8080/"),
        ("http://example.org:/path", "http://example.org/"),
        ("ws://example.org/chat?a=1", "http://example.org/"),
        ("WSS://example.org:8443/chat", "https://example.org:8443/"),
        ("https://[::1]:8443/path", "https://[::1]:8443/"),
        ("wss://[2001:db8::1]?a=1", "https://[2001:db8::1]/"),
    ] {
        let asked = RefCell::new(String::new());
        let ask = |url: &str| {
            asked.replace(url.into());
            Answer::Proxies(vec!["direct://".into()])
        };
        assert_eq!(linux::route(url, ask, |_| None), Route::Direct, "{url}");
        assert_eq!(*asked.borrow(), expected);
    }
}

#[test]
fn the_first_socks_or_direct_entry_of_the_portal_ends_the_search() {
    for (entries, expected) in [
        (&["direct://", "socks5://proxy"] as &[_], Route::Direct),
        (&["DiReCt://"], Route::Direct),
        (&["socks5h://proxy:9050", "direct://"], socks("proxy", 9050)),
        (&["SOCKS://proxy"], socks("proxy", 1080)),
        (&["http://other:8080", "socks5://10.0.0.5:1080", "direct://"], socks("10.0.0.5", 1080)),
        (&["socks5://name:word@proxy:9050/path?a=1#b"], socks("proxy", 9050)),
        (&["socks5://bad:0", "socks5://proxy"], socks("proxy", 1080)),
        (&["direct://", "http://proxy:8080"], Route::Direct),
    ] {
        assert_eq!(portal(entries), expected, "{entries:?}");
    }
}

#[test]
fn unusable_entries_of_the_portal_are_remembered() {
    for entry in ["", "proxy:8080", "not-a-url", "http://", "direct://x", " direct://", " socks5://proxy:1080 "] {
        assert_eq!(portal(&[entry]), Route::Unavailable, "{entry}");
        assert_eq!(portal(&[entry, "direct://", "socks5://proxy"]), Route::Unavailable, "{entry}");
    }
}

#[test]
fn an_http_proxy_is_used_when_the_portal_names_no_socks_proxy() {
    for entries in [
        &["http://proxy:8080"] as &[_],
        &["HTTP://proxy:8080/", "direct://"],
        &["http://proxy:8080", "http://other:8080"],
        &["http://proxy:8080", "direct://", "socks5://other:1080"],
        &["https://other:443", "http://proxy:8080", "direct://"],
        &["socks5://bad:0", "http://proxy:8080"],
    ] {
        assert_eq!(portal(entries), http("proxy", 8080), "{entries:?}");
    }
    assert_eq!(portal(&["http://[2001:db8::1]"]), http("2001:db8::1", 80));
}

#[test]
fn long_entries_and_long_lists_of_the_portal_are_cut() {
    let exact = format!("{:a<2048}", "socks5://proxy/");
    let longer = format!("{exact}a");
    assert_eq!(portal(&[&exact]), socks("proxy", 1080));
    assert_eq!(portal(&[&longer]), Route::Unavailable);
    assert_eq!(portal(&[&longer, "direct://"]), Route::Unavailable);
    assert_eq!(portal(&[&longer, "socks5://other"]), socks("other", 1080));
    let after = |count: usize, rest: &[&str]| portal(&[vec!["https://bad"; count].as_slice(), rest].concat());
    assert_eq!(after(64, &["socks5://proxy"]), Route::Unavailable);
    assert_eq!(after(63, &["socks5://proxy", "direct://"]), socks("proxy", 1080));
    assert_eq!(after(62, &["direct://", "socks5://proxy"]), Route::Unavailable);
}

#[test]
fn a_socks_address_is_read_the_same_everywhere() {
    for (address, host, port) in [
        ("10.0.0.5", "10.0.0.5", 1080),
        ("Proxy.Example:1", "Proxy.Example", 1),
        ("proxy:65535/", "proxy", 65535),
        ("proxy:00080", "proxy", 80),
        ("proxy:9050#b", "proxy", 9050),
        ("[::1]", "::1", 1080),
        ("[2001:db8::1]:9050/", "2001:db8::1", 9050),
        ("[::ffff:10.0.0.5]:9050", "::ffff:10.0.0.5", 9050),
        ("name:word@proxy:9050/path?a#b", "proxy", 9050),
        ("na@me:wo@rd@[::1]:9050", "::1", 9050),
    ] {
        let expected = socks(host, port);
        for scheme in ["socks5", "socks5h", "socks", "SOCKS5"] {
            let named = format!("{scheme}://{address}");
            assert_eq!(portal(&[&named]), expected, "{named}");
            assert_eq!(environment("https://example.org/", &[("https_proxy", &format!(" {named} "))]), expected, "{named}");
            assert_eq!(listed(&named), expected, "{named}");
        }
        for text in [format!("socks={address}"), format!("SOCKS5={address}"), format!("SOCKS {address}"), format!("socks5\t{address}")] {
            assert_eq!(listed(&text), expected, "{text}");
        }
    }
    for address in ["", ":1080", "::1:1080", "[]:1080", "[proxy]:1080", "[1:2:3:4::5:6:7:8]:1080", "[::1]1080", "proxy:-1", "proxy:80:80", "proxy\u{1}", "proxé"] {
        assert_eq!(portal(&[&format!("socks5://{address}")]), Route::Unavailable, "{address}");
        assert_eq!(environment("https://example.org/", &[("https_proxy", &format!("socks5://{address}"))]), Route::Unavailable, "{address}");
        assert_eq!(listed(&format!("socks={address}")), Route::Unavailable, "{address}");
    }
}

#[test]
fn without_a_portal_the_variable_of_the_scheme_names_the_proxy() {
    let all = [
        ("https_proxy", "socks5://https"),
        ("HTTPS_PROXY", "socks5://HTTPS"),
        ("http_proxy", "socks5://http"),
        ("HTTP_PROXY", "socks5://HTTP"),
        ("all_proxy", "socks5://all"),
        ("ALL_PROXY", "socks5://ALL"),
    ];
    for (scheme, order) in [
        ("https", &[0usize, 1, 4, 5] as &[_]),
        ("wss", &[0, 1, 4, 5]),
        ("http", &[2, 4, 5]),
        ("ws", &[2, 4, 5]),
        ("ftp", &[4, 5]),
    ] {
        let url = format!("{scheme}://example.org/");
        let mut values = all;
        for &at in order {
            assert_eq!(environment(&url, &values), socks(all[at].1.strip_prefix("socks5://").unwrap(), 1080), "{scheme}");
            values[at].1 = [" ", ""][at % 2];
        }
        assert_eq!(environment(&url, &values), Route::Direct, "{scheme}");
    }
}

#[test]
fn an_http_proxy_of_the_environment_needs_no_scheme() {
    for (text, host, port) in [
        ("http://proxy:8080", "proxy", 8080),
        (" HTTP://proxy:8080/ ", "proxy", 8080),
        ("http://proxy", "proxy", 80),
        ("proxy:8080", "proxy", 8080),
        ("http://[::1]:3128", "::1", 3128),
    ] {
        for name in ["https_proxy", "HTTPS_PROXY", "all_proxy"] {
            assert_eq!(environment("https://example.org/", &[(name, text)]), http(host, port), "{name}={text}");
        }
    }
}

#[test]
fn the_exceptions_of_the_environment_do_not_apply_to_the_portal() {
    let read = Cell::new(0);
    let variable = |_: &str| {
        read.set(read.get() + 1);
        Some("*".to_owned())
    };
    let told = |entry: &str| linux::route("https://example.org/", |_| Answer::Proxies(vec![entry.into(), "direct://".into()]), variable);
    assert_eq!(told("socks5://proxy"), socks("proxy", 1080));
    assert_eq!(told("https://proxy"), Route::Unavailable);
    assert_eq!(read.get(), 0);
}

#[test]
fn no_proxy_is_a_list_of_names() {
    let list = "alpha.test,beta.test gamma.test\tdelta.test\necho.test";
    for name in ["alpha", "beta", "gamma", "delta", "echo"] {
        assert!(is_excepted(&format!("https://{name}.test/"), list), "{name}");
    }
    assert!(!is_excepted("https://other.test/", list));
    assert!(is_excepted("https://other.test/", "*") && is_excepted("https://[2001:db8::1]/", "*"));
    for rule in ["example.org", ".example.org", "EXAMPLE.ORG."] {
        for host in ["example.org", "a.example.org", "a.b.Example.ORG", "example.org."] {
            assert!(is_excepted(&format!("https://{host}/"), rule), "{host} {rule}");
        }
        for host in ["badexample.org", "example.org.other"] {
            assert!(!is_excepted(&format!("https://{host}/"), rule), "{host} {rule}");
        }
    }
    for rule in ["", " ", ",", ".", "..example.org", "example.org..", "a@example.org", "example.org:0", "example.org:abc", "example.org:99999", "éxample.org", "[::1", "[bad]", &format!("{}example.org", ",".repeat(LONGEST))] {
        assert!(!is_excepted("https://example.org/", rule), "{rule}");
    }
    assert!(!is_excepted("https://example.org../", "."));
    let value = |lower: &str, upper: &str| environment("https://example.org/", &[("https_proxy", "socks5://proxy"), ("no_proxy", lower), ("NO_PROXY", upper)]);
    assert_eq!(value(" ", "example.org"), Route::Direct);
    assert_eq!(value("other.test", "example.org"), socks("proxy", 1080));
}

#[test]
fn no_proxy_knows_addresses_networks_and_ports() {
    for (url, rule) in [
        ("https://127.0.0.1/", "127.0.0.1"),
        ("https://[0:0:0:0:0:0:0:1]/", "::1"),
        ("https://[::1]/", "[0:0:0:0:0:0:0:1]"),
        ("https://[2001:0db8:0:0:0:0:0:1]/", "2001:db8::1"),
        ("https://10.255.255.255/", "10.0.0.0/8"),
        ("https://10.0.0.0/", "10.0.0.0/32"),
        ("https://1.2.3.4/", "0.0.0.0/0"),
        ("https://[fd12::1]/", "fd00::/8"),
        ("https://[fd00::]/", "fd00::/128"),
        ("https://[fd00::]/", "::/0"),
        ("https://10.1.2.3/", "10.0.0.0/8:443"),
        ("https://[fd12::1]/", "fd00::/8:443"),
        ("https://[::1]:8443/", "[::1]:8443"),
        ("https://example.org:8080/", "example.org:8080"),
        ("https://example.org/", "example.org:443"),
        ("http://example.org/", "example.org:80"),
        ("wss://example.org/", "example.org:443"),
    ] {
        assert!(is_excepted(url, rule), "{url} {rule}");
    }
    for (url, rule) in [
        ("https://127.0.0.2/", "127.0.0.1"),
        ("https://[::ffff:127.0.0.1]/", "127.0.0.1"),
        ("https://10.0.0.1/", "0.0.1"),
        ("https://10.0.0.1/", "1"),
        ("https://10.0.0.1.example.org/", "10.0.0.1"),
        ("https://10.0.0.1/", "010.0.0.1"),
        ("https://010.0.0.1/", "10.0.0.1"),
        ("https://11.0.0.1/", "10.0.0.0/8"),
        ("https://10.0.0.1/", "10.0.0.0/32"),
        ("https://10.0.0.1/", "10.0.0.0/33"),
        ("https://10.0.0.1/", "10.0.0.0/-1"),
        ("https://10.0.0.1/", "10.0.0.0/abc"),
        ("https://10.0.0.1/", "10.0.0.01/8"),
        ("https://10.0.0.1/", "256.0.0.0/8"),
        ("https://[fd00::1]/", "fd00::/129"),
        ("https://[fd12::1]/", "0.0.0.0/0"),
        ("https://10.1.2.3/", "::/0"),
        ("https://[fe00::1]/", "fd00::/8"),
        ("http://10.1.2.3/", "10.0.0.0/8:443"),
        ("http://[fd12::1]/", "fd00::/8:443"),
        ("https://[::1]/", "[::1]:8443"),
        ("https://[2001:db8::1]:8443/", "2001:db8::1:8443"),
        ("https://[2001:db8::1]:8443/", "[2001:db8::1]x"),
        ("https://[2001:db8::1]:8443/", "[2001:db8::1]:0"),
        ("https://example.org:9090/", "example.org:8080"),
        ("http://example.org/", "example.org:443"),
        ("ftp://example.org/", "example.org:80"),
    ] {
        assert!(!is_excepted(url, rule), "{url} {rule}");
    }
}

#[test]
fn the_proxies_of_windows_are_read_in_their_order() {
    for proxy in ["", " ; ", "DIRECT", "direct;", "DIRECT; PROXY 10.0.0.5:8080", "DIRECT; SOCKS5 10.0.0.5", "http=10.0.0.5:8080", "ftp=10.0.0.5:21"] {
        assert_eq!(listed(proxy), Route::Direct, "{proxy}");
    }
    for proxy in [
        "http=10.0.0.9:8080;https=10.0.0.9:8443;socks=10.0.0.5:1080",
        "http=10.0.0.9:8080 socks=10.0.0.5:1080",
        "socks=10.0.0.5:1080;https=10.0.0.9:8443",
        "10.0.0.9:8080; socks5://10.0.0.5:1080",
        "PROXY 10.0.0.9:8080; SOCKS5 10.0.0.5:1080; DIRECT",
        "SOCKS 10.0.0.5; PROXY 10.0.0.9:8080",
        "SOCKS5 bad:0; SOCKS 10.0.0.5:1080",
    ] {
        assert_eq!(listed(proxy), socks("10.0.0.5", 1080), "{proxy}");
    }
    for proxy in ["PROXY", "PROXY 10.0.0.5:0", "HTTPS 10.0.0.5:443; DIRECT", "SOCKS4 10.0.0.5:1080", "SOCKS4A 10.0.0.5:1080", "https=", "https=https://10.0.0.5:8443", "name:word@10.0.0.5:8080", "socks=http://10.0.0.5:8080", "PROXY\u{a0}10.0.0.5:8080"] {
        assert_eq!(listed(proxy), Route::Unavailable, "{proxy}");
    }
}

#[test]
fn an_http_proxy_of_windows_is_used_when_no_socks_proxy_is_named() {
    for proxy in [
        "10.0.0.5:8080",
        "http://10.0.0.5:8080/",
        "10.0.0.5:8080 10.0.0.9:8080",
        "http=10.0.0.9:80;https=10.0.0.5:8080",
        "HTTPS=http://10.0.0.5:8080 ftp=10.0.0.9:21",
        "socks=bad:0;https=10.0.0.5:8080;https=10.0.0.9:8080",
        "proxy 10.0.0.5:8080; DIRECT",
        "HTTP 10.0.0.5:8080; PROXY 10.0.0.9:8080",
        "PROXY 10.0.0.9:0; PROXY 10.0.0.5:8080",
        "HTTPS 10.0.0.9:443; PROXY 10.0.0.5:8080; DIRECT",
        "SOCKS4 10.0.0.9:1080; PROXY 10.0.0.5:8080",
        "PROXY 10.0.0.5:8080; DIRECT; SOCKS 10.0.0.9:1080",
    ] {
        assert_eq!(listed(proxy), http("10.0.0.5", 8080), "{proxy}");
    }
    assert_eq!(listed("PROXY [2001:db8::1]:3128"), http("2001:db8::1", 3128));
    assert_eq!(listed("proxy.example"), http("proxy.example", 80));
    assert_eq!(fixed("http://example.org/", "http=10.0.0.5:8080;https=10.0.0.9:8080", ""), http("10.0.0.5", 8080));
    assert_eq!(fixed("wss://example.org/", "http=10.0.0.9:8080;https=10.0.0.5:8080", ""), http("10.0.0.5", 8080));
}

#[test]
fn a_script_answers_before_the_fixed_proxy() {
    let asked = RefCell::new(Vec::new());
    let found = |script: &str| {
        asked.borrow_mut().push(script.to_owned());
        Some("SOCKS5 [::1]:1080".to_owned())
    };
    let spaced = format!(" {PAC} ");
    for (detects, script) in [(true, &*spaced), (false, PAC), (true, "")] {
        assert_eq!(windows::route("https://example.org/", detects, [script, "socks=10.0.0.5", "*"], found), socks("::1", 1080));
    }
    assert_eq!(*asked.borrow(), [PAC, PAC, ""]);
    assert_eq!(scripted(false, PAC, "socks=10.0.0.5", Some("DIRECT")), Route::Direct);
    assert_eq!(scripted(true, PAC, "socks=10.0.0.5", None), socks("10.0.0.5", 1080));
    assert_eq!(scripted(false, PAC, "10.0.0.5:8080", None), http("10.0.0.5", 8080));
    assert_eq!(scripted(true, "", "", None), Route::Direct);
    assert_eq!(windows::route("https://10.1.2.3/", false, [PAC, "socks=10.0.0.5", "10.*"], |_| None), Route::Direct);
}

#[test]
fn the_exceptions_of_windows_know_names_addresses_and_schemes() {
    for (url, rule) in [
        ("https://intranet/", "<LOCAL>"),
        ("https://localhost/", "other; <local>"),
        ("https://[0::1]:8443/", "<local>"),
        ("https://api.corp.example/", "*.corp.example"),
        ("https://api.corp.example/", ".corp.example"),
        ("https://api.corp.example/", "a?i.corp.*"),
        ("https://api.corp.example/", "https://api.corp.example/v1/chat"),
        ("wss://api.corp.example/", "https://API.corp.example"),
        ("wss://files.example.org./", "FILES.example.org.:443"),
        ("https://[0:0:0:0:0:0:0:1]:8443/", "[::1]:8443"),
        ("https://[0:0:0:0:0:0:0:1]:8443/", "[::1]"),
        ("https://10.1.2.3/", "192.168.*;10.*"),
        ("https://example.org:8443/", "example.org:8443"),
        ("https://example.org/", "*"),
        ("https://example.org/", "*example*"),
        ("https://example.org/", "example.org*"),
    ] {
        assert!(is_bypassed(url, rule), "{url} {rule}");
    }
    for (url, rule) in [
        ("https://corp.example/", "<local>"),
        ("https://[2001:db8::2]/", "<local>"),
        ("https://corp.example/", "*.corp.example"),
        ("https://corp.example/", ".corp.example"),
        ("https://appi.corp.example/", "a?i.corp.*"),
        ("http://api.corp.example/", "https://api.corp.example/v1/chat"),
        ("https://[::1]:8443/", "[::1]:443"),
        ("https://[::2]/", "[::1]"),
        ("https://example.org/", "example.org:8443"),
        ("https://example.org/", "example"),
        ("https://example.org/", " ; \t\n "),
        ("https://example.org/", "https://"),
        ("https://example.org/", "/path"),
        ("https://[::1]/", "[::1"),
        ("https://[::1]/", "[::1]x"),
        ("https://[::1]/", "[::1]:0"),
    ] {
        assert!(!is_bypassed(url, rule), "{url} {rule}");
    }
}

#[test]
fn only_settings_that_differ_are_reported() {
    let (now, reports) = (Cell::new("first"), Cell::new(0));
    let mut noticed = noticing(|| now.get(), || reports.set(reports.get() + 1));
    noticed();
    assert_eq!(reports.get(), 0);
    now.set("second");
    noticed();
    noticed();
    assert_eq!(reports.get(), 1);
    now.set("first");
    noticed();
    assert_eq!(reports.get(), 2);
    let mut late = noticing(|| now.get(), || reports.set(reports.get() + 1));
    now.set("third");
    late();
    assert_eq!(reports.get(), 3);
}

#[test]
fn the_settings_of_gnome_and_kde_are_followed() {
    let files = |values: &[(&str, &str)]| linux::files(|name| values.iter().find(|(given, _)| *given == name).map(|(_, value)| value.to_string()));
    let inside = |folder: &str| ["dconf/user", "kioslaverc"].map(|name| PathBuf::from(folder).join(name)).to_vec();
    assert_eq!(files(&[("XDG_CONFIG_HOME", "/settings"), ("HOME", "/home")]), inside("/settings"));
    assert_eq!(files(&[("XDG_CONFIG_HOME", "settings"), ("HOME", "/home")]), inside("/home/.config"));
    assert_eq!(files(&[("HOME", "home")]), Vec::<PathBuf>::new());
}

#[test]
fn a_question_is_answered_once_before_the_call_returns() {
    static TOLD: Mutex<Vec<(u32, LoomProxyRoute, u16)>> = Mutex::new(Vec::new());
    extern "C" fn found(id: u32, route: LoomProxyRoute, _: char_p::Raw, port: u16) {
        lock(&TOLD).push((id, route, port));
    }
    loom_proxy_resolve(7, c"file:///tmp/file".into(), found);
    loom_proxy_resolve(8, c"mailto:name@example.org".into(), found);
    assert_eq!(*lock(&TOLD), [(7, LoomProxyRoute::Direct, 0), (8, LoomProxyRoute::Direct, 0)]);
    let (kind, host, port) = told(socks("10.0.0.5", 1080));
    assert_eq!((kind, host.to_str(), port), (LoomProxyRoute::Socks, "10.0.0.5", 1080));
    let (kind, host, port) = told(http("::1", 8080));
    assert_eq!((kind, host.to_str(), port), (LoomProxyRoute::Http, "::1", 8080));
    assert_eq!(told(Route::Unavailable).0, LoomProxyRoute::Unavailable);
}

#[test]
fn the_answers_are_those_of_swift() {
    let mut count = 0;
    for line in include_str!("swift_recorded.txt").lines() {
        let fields: Vec<String> = line.split('\t').map(|field| field.replace("\\t", "\t")).collect();
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        let (told, expected) = match fields[..] {
            ["L", url, entries, values, asked, answer] => {
                let ask = |question: &str| {
                    assert_eq!(question, asked, "{line}");
                    match entries {
                        "-" => Answer::Missing,
                        "!" => Answer::Failed,
                        "none" => Answer::Proxies(Vec::new()),
                        _ => Answer::Proxies(entries.split('|').map(str::to_owned).collect()),
                    }
                };
                let values: Vec<_> = values.split('|').filter_map(|value| value.split_once('=')).collect();
                let variable = |name: &str| values.iter().find(|(given, _)| *given == name).map(|(_, value)| value.to_string());
                (linux::route(url, ask, variable), answer)
            }
            ["W", url, detects, script, proxy, bypass, found, answer] => {
                let automatic = |_: &str| (found != "-").then(|| found.to_owned());
                (windows::route(url, detects == "1", [script, proxy, bypass], automatic), answer)
            }
            _ => panic!("{line}"),
        };
        let told = match told {
            Route::Direct => "direct".into(),
            Route::Socks(at) => format!("socks {} {}", at.host, at.port),
            Route::Http(at) => format!("http {} {}", at.host, at.port),
            Route::Unavailable => "unavailable".into(),
        };
        assert_eq!(told, expected, "{line}");
        count += 1;
    }
    assert_eq!(count, 2000);
}

#[cfg(target_os = "windows")]
#[test]
fn the_settings_of_this_user_are_followed_until_the_end() {
    extern "C" fn changed() {}
    for _ in 0..2 {
        loom_proxy_observe(Some(changed));
        assert!(lock(&WATCH).is_some());
    }
    loom_proxy_observe(None);
    assert!(lock(&WATCH).is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_changed_or_replaced_settings_file_is_reported() {
    use crate::desktop::test_folder::TestFolder;
    use std::{fs, sync::mpsc, time::Duration};
    let folder = TestFolder::new();
    fs::create_dir_all(folder.path("")).unwrap();
    let files = linux::files(|name| (name == "XDG_CONFIG_HOME").then(|| folder.path("")));
    let start = || {
        let (send, reports) = mpsc::channel();
        (follow(true, files.clone(), move || _ = send.send(())).unwrap(), reports)
    };
    for (name, text) in [("dconf/user", "first"), ("dconf/user", "longer"), ("kioslaverc", "first"), ("kioslaverc", "longer")] {
        let (_watch, reports) = start();
        folder.write(name, text);
        assert!(reports.recv_timeout(Duration::from_secs(5)).is_ok(), "{name} {text}");
        let time = fs::metadata(folder.path(name)).unwrap().modified().unwrap();
        folder.write("replacement", text);
        fs::File::options().write(true).open(folder.path("replacement")).unwrap().set_modified(time).unwrap();
        fs::rename(folder.path("replacement"), folder.path(name)).unwrap();
        assert!(reports.recv_timeout(Duration::from_secs(5)).is_ok(), "{name} replaced");
    }
    let (watch, reports) = start();
    folder.write("monitors.xml", "other");
    folder.write("dconf/other", "other");
    assert!(reports.recv_timeout(Duration::from_millis(500)).is_err());
    drop(watch);
    folder.write("kioslaverc", "after the end");
    assert!(reports.recv_timeout(Duration::from_millis(500)).is_err());
    assert!(follow(false, files, || {}).is_none());
}
