use std::ffi::c_void;
use std::ptr;

use super::ParsedProxyListDecision;
use super::RequestOrigin;
use super::RouteFailureClass;
use super::SystemProxyDecision;
use super::no_proxy_matches_origin;
use super::parse_proxy_list;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::Foundation::FALSE;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_AUTODETECTION_FAILED;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_CANNOT_CONNECT;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_CONNECTION_ERROR;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_INVALID_URL;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_LOGIN_FAILURE;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_NAME_NOT_RESOLVED;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CERT_CN_INVALID;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CERT_DATE_INVALID;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CERT_REV_FAILED;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CERT_REVOKED;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_CHANNEL_ERROR;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_FAILURE;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_INVALID_CA;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SECURE_INVALID_CERT;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_TIMEOUT;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_UNHANDLED_SCRIPT_TYPE;
use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_UNRECOGNIZED_SCHEME;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_ACCESS_TYPE_NAMED_PROXY;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_ACCESS_TYPE_NO_PROXY;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_AUTOPROXY_OPTIONS;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_CURRENT_USER_IE_PROXY_CONFIG;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_PROXY_INFO;
use windows_sys::Win32::Networking::WinHttp::WinHttpCloseHandle;
use windows_sys::Win32::Networking::WinHttp::WinHttpGetIEProxyConfigForCurrentUser;
use windows_sys::Win32::Networking::WinHttp::WinHttpGetProxyForUrl;
use windows_sys::Win32::Networking::WinHttp::WinHttpOpen;
use windows_sys::core::PWSTR;

fn resolve_with_winhttp_options(
    request_url: &str,
    origin: &RequestOrigin,
    mut options: WINHTTP_AUTOPROXY_OPTIONS,
) -> SystemProxyDecision {
    let Some(session) = WinHttpSession::open() else {
        return SystemProxyDecision::Unavailable {
            failure: classify_winhttp_error(last_error()),
        };
    };

    let request_url = wide_null(request_url);
    let mut proxy_info = WINHTTP_PROXY_INFO {
        dwAccessType: WINHTTP_ACCESS_TYPE_NO_PROXY,
        lpszProxy: ptr::null_mut(),
        lpszProxyBypass: ptr::null_mut(),
    };
    // SAFETY: `session` owns a live WinHTTP handle, `request_url` is a null-terminated
    // wide string that outlives the call, and `options`/`proxy_info` are valid
    // initialized out-parameters. On success WinHTTP allocates the returned wide
    // strings with `GlobalAlloc` and transfers ownership to the caller, which
    // `ProxyInfo::from_raw` adopts and frees exactly once.
    let ok = unsafe {
        WinHttpGetProxyForUrl(
            session.0,
            request_url.as_ptr(),
            ptr::from_mut(&mut options),
            ptr::from_mut(&mut proxy_info),
        )
    };
    if ok == FALSE {
        return SystemProxyDecision::Unavailable {
            failure: classify_winhttp_error(last_error()),
        };
    }

    let proxy_info = ProxyInfo::from_raw(proxy_info);
    if proxy_info.access_type == WINHTTP_ACCESS_TYPE_NO_PROXY {
        return SystemProxyDecision::Direct;
    }
    if proxy_info.access_type != WINHTTP_ACCESS_TYPE_NAMED_PROXY {
        return SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        };
    }
    let Some(proxy) = proxy_info.proxy.as_deref() else {
        return SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        };
    };
    proxy_list_decision(proxy, origin)
}

fn proxy_list_decision(proxy_list: &str, origin: &RequestOrigin) -> SystemProxyDecision {
    match parse_proxy_list(proxy_list, &origin.scheme) {
        ParsedProxyListDecision::Direct => SystemProxyDecision::Direct,
        ParsedProxyListDecision::Proxy(url) => SystemProxyDecision::Proxy { url },
        ParsedProxyListDecision::UnsupportedScheme => SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::UnsupportedProxyScheme,
        },
        ParsedProxyListDecision::Unavailable => SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        },
    }
}

fn current_user_ie_proxy_config() -> Result<IeProxyConfig, RouteFailureClass> {
    let mut raw = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG {
        fAutoDetect: FALSE,
        lpszAutoConfigUrl: ptr::null_mut(),
        lpszProxy: ptr::null_mut(),
        lpszProxyBypass: ptr::null_mut(),
    };
    // SAFETY: `raw` is a fully initialized out-structure on this stack frame; the API
    // only fills its fields and transfers ownership of any returned wide strings.
    let ok = unsafe { WinHttpGetIEProxyConfigForCurrentUser(ptr::from_mut(&mut raw)) };
    if ok == FALSE {
        let error = last_error();
        if error == ERROR_FILE_NOT_FOUND {
            return Ok(IeProxyConfig::default());
        }
        return Err(classify_winhttp_error(error));
    }

    let auto_config_url = GlobalWideString::from_raw(raw.lpszAutoConfigUrl).into_string();
    let static_proxy = GlobalWideString::from_raw(raw.lpszProxy).into_string();
    let proxy_bypass = GlobalWideString::from_raw(raw.lpszProxyBypass).into_string();

    Ok(IeProxyConfig {
        auto_config_url,
        static_proxy,
        proxy_bypass,
    })
}

#[derive(Debug, Default)]
struct IeProxyConfig {
    auto_config_url: Option<String>,
    static_proxy: Option<String>,
    proxy_bypass: Option<String>,
}

struct ProxyInfo {
    access_type: u32,
    proxy: Option<String>,
}

impl ProxyInfo {
    fn from_raw(raw: WINHTTP_PROXY_INFO) -> Self {
        drop(GlobalWideString::from_raw(raw.lpszProxyBypass).into_string());
        Self {
            access_type: raw.dwAccessType,
            proxy: GlobalWideString::from_raw(raw.lpszProxy).into_string(),
        }
    }
}

/// Owns a null-terminated UTF-16 string allocated by a `WinHTTP` API with
/// `GlobalAlloc`, or a null pointer when `WinHTTP` returned no string.
struct GlobalWideString(PWSTR);

impl GlobalWideString {
    fn from_raw(ptr: PWSTR) -> Self {
        Self(ptr)
    }

    fn into_string(self) -> Option<String> {
        if self.0.is_null() {
            return None;
        }
        let mut len = 0;
        loop {
            let unit_ptr = self.0.wrapping_add(len);
            // SAFETY: `self.0` points at a null-terminated UTF-16 string owned by this
            // value; the scan stops at the terminator, so every read stays inside the
            // allocation.
            let unit = unsafe { *unit_ptr };
            if unit == 0 {
                break;
            }
            len += 1;
        }
        // SAFETY: `self.0` is non-null and `len` counts the initialized UTF-16 units
        // before the terminator; the allocation outlives this borrow.
        let slice = unsafe { std::slice::from_raw_parts(self.0, len) };
        let string = String::from_utf16_lossy(slice);
        non_empty(string)
    }
}

/// `WinHTTP` reports "no value" as a null pointer or as an empty string; both
/// normalize to `None` so callers never observe an empty `Some`.
fn non_empty(text: String) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

impl Drop for GlobalWideString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is a non-null pointer allocated by the WinHTTP API with
            // `GlobalAlloc`; this value owns it and frees it exactly once.
            unsafe {
                GlobalFree(self.0.cast::<c_void>());
            }
        }
    }
}

struct WinHttpSession(*mut c_void);

impl WinHttpSession {
    fn open() -> Option<Self> {
        let agent = wide_null("Codex");
        // SAFETY: `agent` is a null-terminated wide string that outlives the call and
        // the remaining arguments are documented null/default values.
        let handle = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }
}

impl Drop for WinHttpSession {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is a live WinHTTP session handle owned by this value and
            // is closed exactly once here.
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn proxy_bypass_matches_origin(proxy_bypass: &str, origin: &RequestOrigin) -> bool {
    proxy_bypass
        .split(|ch: char| ch == ';' || ch == ',' || ch.is_whitespace())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .any(|entry| {
            if entry.eq_ignore_ascii_case("<local>") {
                !origin.host.contains('.')
            } else {
                no_proxy_matches_origin(entry, origin)
            }
        })
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    // `Error::last_os_error` is the safe std wrapper around `GetLastError`;
    // `unsigned_abs` preserves the error code's 32 bits from the signed carrier.
    std::io::Error::last_os_error()
        .raw_os_error()
        .map_or(0, i32::unsigned_abs)
}

fn classify_winhttp_error(code: u32) -> RouteFailureClass {
    match code {
        ERROR_WINHTTP_TIMEOUT => RouteFailureClass::ConnectTimeout,
        ERROR_WINHTTP_LOGIN_FAILURE => RouteFailureClass::ProxyAuthenticationRequired,
        ERROR_WINHTTP_AUTODETECTION_FAILED
        | ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT
        | ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR
        | ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT
        | ERROR_WINHTTP_UNHANDLED_SCRIPT_TYPE => RouteFailureClass::ProxyResolutionUnavailable,
        ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_REVOKED
        | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
        | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_INVALID_CERT => RouteFailureClass::TlsError,
        ERROR_WINHTTP_INVALID_URL | ERROR_WINHTTP_UNRECOGNIZED_SCHEME => {
            RouteFailureClass::InvalidProxyConfig
        }
        _ => RouteFailureClass::ResolverError,
    }
}
