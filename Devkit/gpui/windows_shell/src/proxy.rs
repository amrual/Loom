use std::{
    collections::HashMap,
    ffi::c_void,
    ptr::null_mut,
    slice::from_raw_parts,
    sync::{
        LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_IO_PENDING, ERROR_SUCCESS, GlobalFree, HGLOBAL},
        Networking::WinHttp::{
            WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTO_DETECT_TYPE_DHCP,
            WINHTTP_AUTO_DETECT_TYPE_DNS_A, WINHTTP_AUTOPROXY_AUTO_DETECT,
            WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS,
            WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
            WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE, WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,
            WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_FLAG_ASYNC,
            WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_INTERNET_SCHEME_SOCKS, WINHTTP_PROXY_INFO,
            WINHTTP_PROXY_RESULT, WINHTTP_PROXY_RESULT_ENTRY, WinHttpCloseHandle,
            WinHttpCreateProxyResolver, WinHttpFreeProxyResult,
            WinHttpGetDefaultProxyConfiguration, WinHttpGetIEProxyConfigForCurrentUser,
            WinHttpGetProxyForUrlEx, WinHttpGetProxyResult, WinHttpOpen, WinHttpSetStatusCallback,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

const PATIENCE: Duration = Duration::from_secs(30);

static NEXT: AtomicUsize = AtomicUsize::new(1);
static WAITING: LazyLock<Mutex<HashMap<usize, Sender<bool>>>> = LazyLock::new(Mutex::default);

#[derive(Default, PartialEq)]
pub struct Settings {
    pub detects: bool,
    pub script: String,
    pub proxy: String,
    pub bypass: String,
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn waiting() -> MutexGuard<'static, HashMap<usize, Sender<bool>>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(value: PWSTR) -> String {
    if value.is_null() {
        String::new()
    } else {
        String::from_utf16_lossy(unsafe { value.as_wide() })
    }
}

fn taken(value: PWSTR) -> String {
    let taken = text(value);
    if !value.is_null() {
        let _ = unsafe { GlobalFree(Some(HGLOBAL(value.0.cast()))) };
    }
    taken
}

fn of_the_user() -> Option<Settings> {
    let mut found = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut found) }.ok()?;
    Some(Settings {
        detects: found.fAutoDetect.as_bool(),
        script: taken(found.lpszAutoConfigUrl),
        proxy: taken(found.lpszProxy),
        bypass: taken(found.lpszProxyBypass),
    })
}

fn of_the_machine() -> Option<Settings> {
    let mut found = WINHTTP_PROXY_INFO::default();
    unsafe { WinHttpGetDefaultProxyConfiguration(&mut found) }.ok()?;
    let (proxy, bypass) = (taken(found.lpszProxy), taken(found.lpszProxyBypass));
    if found.dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY {
        return Some(Settings::default());
    }
    Some(Settings {
        proxy,
        bypass,
        ..Settings::default()
    })
}

pub fn settings() -> Settings {
    of_the_user().or_else(of_the_machine).unwrap_or_default()
}

unsafe extern "system" fn answered(
    _: *mut c_void,
    id: usize,
    status: u32,
    _: *mut c_void,
    _: u32,
) {
    let found = status == WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE;
    if (found || status == WINHTTP_CALLBACK_STATUS_REQUEST_ERROR)
        && let Some(waiting) = waiting().remove(&id)
    {
        let _ = waiting.send(found);
    }
}

fn described(entry: &WINHTTP_PROXY_RESULT_ENTRY) -> String {
    if entry.fBypass.as_bool() || !entry.fProxy.as_bool() {
        return "DIRECT".into();
    }
    let host = text(entry.pwszProxy);
    if host.is_empty() || entry.ProxyPort == 0 {
        return "PROXY".into();
    }
    let kind = match entry.ProxyScheme {
        WINHTTP_INTERNET_SCHEME_SOCKS => "SOCKS",
        WINHTTP_INTERNET_SCHEME_HTTPS => "HTTPS",
        _ => "PROXY",
    };
    if host.contains(':') && !host.starts_with('[') {
        format!("{kind} [{host}]:{}", entry.ProxyPort)
    } else {
        format!("{kind} {host}:{}", entry.ProxyPort)
    }
}

fn result(resolver: &Handle) -> Option<String> {
    let mut found = WINHTTP_PROXY_RESULT::default();
    if unsafe { WinHttpGetProxyResult(resolver.0, &mut found) } != ERROR_SUCCESS.0 {
        return None;
    }
    let entries = if found.cEntries == 0 || found.pEntries.is_null() {
        &[]
    } else {
        unsafe { from_raw_parts(found.pEntries, found.cEntries as usize) }
    };
    let described: Vec<_> = entries.iter().map(described).collect();
    unsafe { WinHttpFreeProxyResult(&mut found) };
    (!described.is_empty()).then(|| described.join("; "))
}

fn ask(session: &Handle, url: &HSTRING, detects: bool, script: &HSTRING) -> Option<String> {
    let mut resolver = null_mut();
    if unsafe { WinHttpCreateProxyResolver(session.0, &mut resolver) } != ERROR_SUCCESS.0 {
        return None;
    }
    let resolver = Handle(resolver);
    let wanted =
        WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR;
    unsafe { WinHttpSetStatusCallback(resolver.0, Some(answered), wanted, 0) };
    let mut options = WINHTTP_AUTOPROXY_OPTIONS::default();
    if detects {
        options.dwFlags |= WINHTTP_AUTOPROXY_AUTO_DETECT;
        options.dwAutoDetectFlags = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
    }
    if !script.is_empty() {
        options.dwFlags |= WINHTTP_AUTOPROXY_CONFIG_URL;
        options.lpszAutoConfigUrl = PCWSTR(script.as_ptr());
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (send, answer) = mpsc::channel();
    waiting().insert(id, send);
    let status = unsafe { WinHttpGetProxyForUrlEx(resolver.0, url, &options, Some(id)) };
    let found = status == ERROR_SUCCESS.0
        || status == ERROR_IO_PENDING.0 && answer.recv_timeout(PATIENCE) == Ok(true);
    waiting().remove(&id);
    let proxy = if found { result(&resolver) } else { None };
    unsafe {
        WinHttpSetStatusCallback(resolver.0, None, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0)
    };
    proxy
}

pub fn automatic(url: &str, detects: bool, script: &str) -> Option<String> {
    let session = unsafe {
        WinHttpOpen(
            w!("Telegram"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            None,
            None,
            WINHTTP_FLAG_ASYNC,
        )
    };
    if session.is_null() {
        return None;
    }
    let session = Handle(session);
    let (url, script) = (HSTRING::from(url), HSTRING::from(script));
    let detected = if detects {
        ask(&session, &url, true, &script)
    } else {
        None
    };
    detected.or_else(|| {
        if script.is_empty() {
            None
        } else {
            ask(&session, &url, false, &script)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_INTERNET_SCHEME, WINHTTP_INTERNET_SCHEME_HTTP,
    };

    fn entry(
        host: &HSTRING,
        port: u16,
        scheme: WINHTTP_INTERNET_SCHEME,
    ) -> WINHTTP_PROXY_RESULT_ENTRY {
        WINHTTP_PROXY_RESULT_ENTRY {
            fProxy: true.into(),
            fBypass: false.into(),
            ProxyScheme: scheme,
            pwszProxy: PWSTR(host.as_ptr().cast_mut()),
            ProxyPort: port,
        }
    }

    #[test]
    fn an_answer_of_a_script_names_its_proxies() {
        let (name, address, bracketed, nothing) = (
            HSTRING::from("proxy.example"),
            HSTRING::from("::1"),
            HSTRING::from("[::1]"),
            HSTRING::new(),
        );
        let given = [
            (&name, 1080, WINHTTP_INTERNET_SCHEME_SOCKS, "SOCKS proxy.example:1080"),
            (&name, 443, WINHTTP_INTERNET_SCHEME_HTTPS, "HTTPS proxy.example:443"),
            (&name, 3128, WINHTTP_INTERNET_SCHEME_HTTP, "PROXY proxy.example:3128"),
            (&address, 1080, WINHTTP_INTERNET_SCHEME_SOCKS, "SOCKS [::1]:1080"),
            (&bracketed, 1080, WINHTTP_INTERNET_SCHEME_SOCKS, "SOCKS [::1]:1080"),
            (&name, 0, WINHTTP_INTERNET_SCHEME_SOCKS, "PROXY"),
            (&nothing, 1080, WINHTTP_INTERNET_SCHEME_SOCKS, "PROXY"),
        ];
        for (host, port, scheme, expected) in given {
            assert_eq!(described(&entry(host, port, scheme)), expected);
        }
        let mut direct = entry(&name, 1080, WINHTTP_INTERNET_SCHEME_SOCKS);
        direct.fBypass = true.into();
        assert_eq!(described(&direct), "DIRECT");
        direct.fBypass = false.into();
        direct.fProxy = false.into();
        assert_eq!(described(&direct), "DIRECT");
    }

    #[test]
    fn windows_tells_the_settings_of_this_user() {
        assert!(settings() == settings());
        assert!(of_the_user().is_some() && of_the_machine().is_some());
    }

    #[test]
    fn a_search_without_detection_or_a_script_asks_nothing() {
        assert_eq!(automatic("https://example.org/", false, ""), None);
    }
}
