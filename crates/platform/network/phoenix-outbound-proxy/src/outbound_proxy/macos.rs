use std::ffi::c_void;
use std::ptr;
use std::time::Duration;
use std::time::Instant;

use super::MacosSystemProxyConfiguration;
use super::RequestOrigin;
use super::RouteFailureClass;
use super::SystemProxyDecision;
use system_configuration::core_foundation::array::CFArray;
use system_configuration::core_foundation::array::CFArrayRef;
use system_configuration::core_foundation::base::CFEqual;
use system_configuration::core_foundation::base::CFIndex;
use system_configuration::core_foundation::base::CFType;
use system_configuration::core_foundation::base::CFTypeRef;
use system_configuration::core_foundation::base::TCFType;
use system_configuration::core_foundation::base::kCFAllocatorDefault;
use system_configuration::core_foundation::dictionary::CFDictionary;
use system_configuration::core_foundation::dictionary::CFDictionaryRef;
use system_configuration::core_foundation::error::CFErrorRef;
use system_configuration::core_foundation::number::CFNumber;
use system_configuration::core_foundation::runloop::CFRunLoop;
use system_configuration::core_foundation::runloop::CFRunLoopSource;
use system_configuration::core_foundation::runloop::CFRunLoopSourceInvalidate;
use system_configuration::core_foundation::runloop::CFRunLoopSourceRef;
use system_configuration::core_foundation::runloop::kCFRunLoopDefaultMode;
use system_configuration::core_foundation::string::CFString;
use system_configuration::core_foundation::string::CFStringRef;
use system_configuration::core_foundation::url::CFURL;
use system_configuration::core_foundation::url::CFURLCreateWithString;
use system_configuration::core_foundation::url::CFURLRef;
use system_configuration::dynamic_store::SCDynamicStoreBuilder;

const PAC_EXECUTION_TIMEOUT: Duration = Duration::from_secs(5);

type ProxyDictionary = CFDictionary<CFString, CFType>;
type ProxyArray = CFArray<ProxyDictionary>;

#[repr(C)]
// SAFETY: C callback ABI: the function pointer fields are invoked by CFNetwork with
// the exact signatures declared here, and each is either null or a valid C function
// pointer.
struct CFStreamClientContext {
    version: CFIndex,
    info: *mut c_void,
    retain: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
    copy_description: Option<unsafe extern "C" fn(*mut c_void) -> CFStringRef>,
}

// SAFETY: C callback ABI: CFNetwork invokes this with a valid array or error object;
// the callback must not unwind across the FFI boundary.
type CFProxyAutoConfigurationResultCallback =
    unsafe extern "C" fn(*mut c_void, CFArrayRef, CFErrorRef);

#[link(name = "CFNetwork", kind = "framework")]
// SAFETY: Every declaration matches the documented CFNetwork C ABI; the statics are
// immutable globals and each function is called with valid CoreFoundation objects.
unsafe extern "C" {
    static kCFProxyTypeKey: CFStringRef;
    static kCFProxyHostNameKey: CFStringRef;
    static kCFProxyPortNumberKey: CFStringRef;
    static kCFProxyAutoConfigurationURLKey: CFStringRef;
    static kCFProxyAutoConfigurationJavaScriptKey: CFStringRef;
    static kCFProxyTypeNone: CFStringRef;
    static kCFProxyTypeHTTP: CFStringRef;
    static kCFProxyTypeHTTPS: CFStringRef;
    static kCFProxyTypeSOCKS: CFStringRef;
    static kCFProxyTypeAutoConfigurationURL: CFStringRef;
    static kCFProxyTypeAutoConfigurationJavaScript: CFStringRef;

    fn CFNetworkCopyProxiesForURL(url: CFURLRef, proxy_settings: CFDictionaryRef) -> CFArrayRef;
    fn CFNetworkExecuteProxyAutoConfigurationURL(
        proxy_auto_config_url: CFURLRef,
        target_url: CFURLRef,
        callback: CFProxyAutoConfigurationResultCallback,
        client_context: *mut CFStreamClientContext,
    ) -> CFRunLoopSourceRef;
    fn CFNetworkExecuteProxyAutoConfigurationScript(
        proxy_auto_config_script: CFStringRef,
        target_url: CFURLRef,
        callback: CFProxyAutoConfigurationResultCallback,
        client_context: *mut CFStreamClientContext,
    ) -> CFRunLoopSourceRef;
}

// The CFNetwork proxy dictionary uses these exported constants as immutable keys.
// Each accessor is the single reviewed unsafe read of its global; callers stay safe.
fn proxy_type_key() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeKey }
}

fn proxy_host_name_key() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyHostNameKey }
}

fn proxy_port_number_key() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyPortNumberKey }
}

fn proxy_auto_config_url_key() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyAutoConfigurationURLKey }
}

fn proxy_auto_config_script_key() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyAutoConfigurationJavaScriptKey }
}

fn proxy_type_none() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeNone }
}

fn proxy_type_http() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeHTTP }
}

fn proxy_type_https() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeHTTPS }
}

fn proxy_type_socks() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeSOCKS }
}

fn proxy_type_auto_config_url() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeAutoConfigurationURL }
}

fn proxy_type_auto_config_script() -> CFStringRef {
    // SAFETY: CFNetwork exports this immutable global constant for the process lifetime.
    unsafe { kCFProxyTypeAutoConfigurationJavaScript }
}

fn run_loop_default_mode() -> CFStringRef {
    // SAFETY: CoreFoundation exports this immutable global constant for the process lifetime.
    unsafe { kCFRunLoopDefaultMode }
}

pub(super) fn resolve(request_url: &str, origin: &RequestOrigin) -> SystemProxyDecision {
    let Some(target_url) = cf_url(request_url) else {
        return SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::InvalidProxyConfig,
        };
    };

    let Some(settings) = system_proxy_settings() else {
        return SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        };
    };

    let Some(proxies) = copy_proxies_for_url(&target_url, &settings) else {
        return SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        };
    };

    proxy_array_decision(&proxies, &target_url, origin)
}

pub(super) fn configuration(request_url: &str) -> MacosSystemProxyConfiguration {
    let Some(target_url) = cf_url(request_url) else {
        return MacosSystemProxyConfiguration::Unavailable;
    };
    let Some(settings) = system_proxy_settings() else {
        return MacosSystemProxyConfiguration::Unavailable;
    };
    let Some(proxies) = copy_proxies_for_url(&target_url, &settings) else {
        return MacosSystemProxyConfiguration::Unavailable;
    };

    (&proxies)
        .into_iter()
        .find_map(|proxy| {
            let proxy_type = cf_string_value(&proxy, proxy_type_key())?;
            if cf_string_equals(&proxy_type, proxy_type_auto_config_url())
                || cf_string_equals(&proxy_type, proxy_type_auto_config_script())
            {
                Some(MacosSystemProxyConfiguration::Automatic)
            } else if cf_string_equals(&proxy_type, proxy_type_http())
                || cf_string_equals(&proxy_type, proxy_type_https())
            {
                Some(MacosSystemProxyConfiguration::Manual)
            } else {
                cf_string_equals(&proxy_type, proxy_type_none())
                    .then_some(MacosSystemProxyConfiguration::Direct)
            }
        })
        .unwrap_or(MacosSystemProxyConfiguration::Unavailable)
}

fn system_proxy_settings() -> Option<CFDictionary<CFString, CFType>> {
    let store = SCDynamicStoreBuilder::new("Codex").build()?;
    store.get_proxies()
}

fn copy_proxies_for_url(
    target_url: &CFURL,
    settings: &CFDictionary<CFString, CFType>,
) -> Option<ProxyArray> {
    // SAFETY: Both arguments are valid CoreFoundation objects borrowed for the call;
    // the returned array follows the create rule and is adopted below.
    let proxies = unsafe {
        CFNetworkCopyProxiesForURL(
            target_url.as_concrete_TypeRef(),
            settings.as_concrete_TypeRef(),
        )
    };
    if proxies.is_null() {
        None
    } else {
        // SAFETY: The non-null array was returned under the create rule, so this value
        // takes ownership of exactly that reference.
        Some(unsafe { ProxyArray::wrap_under_create_rule(proxies) })
    }
}

fn proxy_array_decision(
    proxies: &ProxyArray,
    target_url: &CFURL,
    origin: &RequestOrigin,
) -> SystemProxyDecision {
    let mut saw_unsupported = false;
    let mut saw_unavailable = false;

    for proxy in proxies {
        match proxy_entry_decision(&proxy, target_url, origin) {
            ProxyEntryDecision::Direct => return SystemProxyDecision::Direct,
            ProxyEntryDecision::Proxy { url } => return SystemProxyDecision::Proxy { url },
            ProxyEntryDecision::UnsupportedScheme => saw_unsupported = true,
            ProxyEntryDecision::Unavailable => saw_unavailable = true,
        }
    }

    if saw_unsupported {
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::UnsupportedProxyScheme,
        }
    } else if saw_unavailable {
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable,
        }
    } else {
        SystemProxyDecision::Direct
    }
}

fn proxy_entry_decision(
    proxy: &ProxyDictionary,
    target_url: &CFURL,
    origin: &RequestOrigin,
) -> ProxyEntryDecision {
    let Some(proxy_type) = cf_string_value(proxy, proxy_type_key()) else {
        return ProxyEntryDecision::Unavailable;
    };

    if cf_string_equals(&proxy_type, proxy_type_none()) {
        return ProxyEntryDecision::Direct;
    }

    if cf_string_equals(&proxy_type, proxy_type_http()) {
        return concrete_proxy_entry(proxy, "http");
    }

    if cf_string_equals(&proxy_type, proxy_type_https()) {
        return concrete_proxy_entry(proxy, "http");
    }

    if cf_string_equals(&proxy_type, proxy_type_socks()) {
        return ProxyEntryDecision::UnsupportedScheme;
    }

    if cf_string_equals(&proxy_type, proxy_type_auto_config_url()) {
        let Some(pac_url) = cf_url_value(proxy, proxy_auto_config_url_key()) else {
            return ProxyEntryDecision::Unavailable;
        };
        return pac_decision(execute_pac_url(&pac_url, target_url), target_url, origin);
    }

    if cf_string_equals(&proxy_type, proxy_type_auto_config_script()) {
        let Some(script) = cf_string_value(proxy, proxy_auto_config_script_key()) else {
            return ProxyEntryDecision::Unavailable;
        };
        return pac_decision(
            execute_pac(|callback, context| {
                // SAFETY: All CoreFoundation arguments are valid objects borrowed for
                // the call and the callback/context live until the run loop returns.
                unsafe {
                    CFNetworkExecuteProxyAutoConfigurationScript(
                        script.as_concrete_TypeRef(),
                        target_url.as_concrete_TypeRef(),
                        callback,
                        context,
                    )
                }
            }),
            target_url,
            origin,
        );
    }

    ProxyEntryDecision::Unavailable
}

fn pac_decision(
    result: Result<ProxyArray, RouteFailureClass>,
    target_url: &CFURL,
    origin: &RequestOrigin,
) -> ProxyEntryDecision {
    let proxies = match result {
        Ok(proxies) => proxies,
        Err(RouteFailureClass::UnsupportedProxyScheme) => {
            return ProxyEntryDecision::UnsupportedScheme;
        }
        Err(_) => return ProxyEntryDecision::Unavailable,
    };

    match proxy_array_decision(&proxies, target_url, origin) {
        SystemProxyDecision::Direct => ProxyEntryDecision::Direct,
        SystemProxyDecision::Proxy { url } => ProxyEntryDecision::Proxy { url },
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::UnsupportedProxyScheme,
        } => ProxyEntryDecision::UnsupportedScheme,
        SystemProxyDecision::Unavailable { failure: _ } => ProxyEntryDecision::Unavailable,
    }
}

fn execute_pac_url(pac_url: &CFURL, target_url: &CFURL) -> Result<ProxyArray, RouteFailureClass> {
    execute_pac(|callback, context| {
        // SAFETY: Both URLs are valid CoreFoundation objects borrowed for the call and
        // the callback/context remain valid until the run loop returns.
        unsafe {
            CFNetworkExecuteProxyAutoConfigurationURL(
                pac_url.as_concrete_TypeRef(),
                target_url.as_concrete_TypeRef(),
                callback,
                context,
            )
        }
    })
}

fn execute_pac(
    create_source: impl FnOnce(
        CFProxyAutoConfigurationResultCallback,
        *mut CFStreamClientContext,
    ) -> CFRunLoopSourceRef,
) -> Result<ProxyArray, RouteFailureClass> {
    let mut state = PacRunLoopState { result: None };
    let mut context = CFStreamClientContext {
        version: 0,
        info: (&mut state as *mut PacRunLoopState).cast::<c_void>(),
        retain: None,
        release: None,
        copy_description: None,
    };

    let source = create_source(pac_result_callback, &mut context);
    if source.is_null() {
        return Err(RouteFailureClass::ProxyResolutionUnavailable);
    }

    // SAFETY: The source was returned under the create rule; this value adopts that
    // single reference and releases it when dropped.
    let source = unsafe { CFRunLoopSource::wrap_under_create_rule(source) };
    let run_loop = CFRunLoop::get_current();
    let mode = run_loop_default_mode();
    run_loop.add_source(&source, mode);

    let started_at = Instant::now();
    while state.result.is_none() && started_at.elapsed() < PAC_EXECUTION_TIMEOUT {
        CFRunLoop::run_in_mode(mode, Duration::from_millis(50), true);
    }

    if state.result.is_none() {
        // SAFETY: `source` is a live run-loop source owned by this frame; invalidating
        // it is allowed because it is removed from the run loop immediately after.
        unsafe { CFRunLoopSourceInvalidate(source.as_concrete_TypeRef()) };
    }
    run_loop.remove_source(&source, mode);
    state
        .result
        .unwrap_or(Err(RouteFailureClass::ConnectTimeout))
}

/// # Safety
///
/// `client` must be the `PacRunLoopState` pointer passed in `CFStreamClientContext`,
/// which stays alive until the run loop stops.
unsafe extern "C" fn pac_result_callback(
    client: *mut c_void,
    proxies: CFArrayRef,
    error: CFErrorRef,
) {
    // SAFETY: The callback contract guarantees `client` points to the live
    // `PacRunLoopState` created by `execute_pac` on this thread.
    let state = unsafe { &mut *client.cast::<PacRunLoopState>() };
    state.result = if !error.is_null() || proxies.is_null() {
        Some(Err(RouteFailureClass::ProxyResolutionUnavailable))
    } else {
        // SAFETY: The array is non-null and owned by the caller for the callback's
        // duration; the get rule keeps a retained reference beyond it.
        Some(Ok(unsafe { ProxyArray::wrap_under_get_rule(proxies) }))
    };
    CFRunLoop::get_current().stop();
}

struct PacRunLoopState {
    result: Option<Result<ProxyArray, RouteFailureClass>>,
}

fn concrete_proxy_entry(proxy: &ProxyDictionary, proxy_scheme: &str) -> ProxyEntryDecision {
    let Some(host) = cf_string_value(proxy, proxy_host_name_key())
        .map(|host| host.to_string())
        .filter(|host| !host.is_empty())
    else {
        return ProxyEntryDecision::Unavailable;
    };

    let host = bracket_ipv6_host(&host);
    let url = match cf_i32_value(proxy, proxy_port_number_key()) {
        Some(port) if port > 0 => format!("{proxy_scheme}://{host}:{port}"),
        _ => format!("{proxy_scheme}://{host}"),
    };
    ProxyEntryDecision::Proxy { url }
}

fn bracket_ipv6_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

fn cf_string_value(proxy: &ProxyDictionary, key: CFStringRef) -> Option<CFString> {
    proxy
        .find(key)
        .and_then(|value| value.downcast::<CFString>())
}

fn cf_i32_value(proxy: &ProxyDictionary, key: CFStringRef) -> Option<i32> {
    proxy
        .find(key)
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|value| value.to_i32())
}

fn cf_url_value(proxy: &ProxyDictionary, key: CFStringRef) -> Option<CFURL> {
    let value = proxy.find(key)?;
    if let Some(url) = value.downcast::<CFURL>() {
        Some(url)
    } else {
        value
            .downcast::<CFString>()
            .and_then(|value| cf_url(value.to_string().as_str()))
    }
}

fn cf_string_equals(value: &CFString, expected: CFStringRef) -> bool {
    // SAFETY: `value` is a live CFString and `expected` is one of the immutable
    // CFNetwork constants, valid for the process lifetime; CFEqual only compares them.
    unsafe { CFEqual(value.as_CFTypeRef(), expected as CFTypeRef) != 0 }
}

fn cf_url(value: &str) -> Option<CFURL> {
    let value = CFString::new(value);
    // SAFETY: The default allocator is valid, the CFString is borrowed for the call and
    // the null base URL is allowed; the result is adopted under the create rule below.
    let url = unsafe {
        CFURLCreateWithString(
            kCFAllocatorDefault,
            value.as_concrete_TypeRef(),
            ptr::null(),
        )
    };
    if url.is_null() {
        None
    } else {
        // SAFETY: The non-null URL was returned under the create rule, so this wrapper
        // takes ownership of exactly that reference.
        Some(unsafe { CFURL::wrap_under_create_rule(url) })
    }
}

enum ProxyEntryDecision {
    Direct,
    Proxy { url: String },
    UnsupportedScheme,
    Unavailable,
}

#[cfg(test)]
mod tests {
    use super::bracket_ipv6_host;
    use super::cf_url;
    use super::pac_decision;
    use super::ProxyEntryDecision;
    use super::RequestOrigin;
    use super::RouteFailureClass;

    #[test]
    fn ipv6_hosts_are_bracketed_exactly_once() {
        assert_eq!(bracket_ipv6_host("2001:db8::1"), "[2001:db8::1]");
        assert_eq!(bracket_ipv6_host("[2001:db8::1]"), "[2001:db8::1]");
        assert_eq!(bracket_ipv6_host("proxy.corp"), "proxy.corp");
    }

    #[test]
    fn pac_failures_map_to_entry_decisions() {
        let target = cf_url("https://example.com/").expect("a valid CFURL");
        let origin = RequestOrigin {
            scheme: "https".to_string(),
            host: "example.com".to_string(),
            port: 443,
        };
        assert!(matches!(
            pac_decision(
                Err(RouteFailureClass::UnsupportedProxyScheme),
                &target,
                &origin
            ),
            ProxyEntryDecision::UnsupportedScheme
        ));
        assert!(matches!(
            pac_decision(Err(RouteFailureClass::ConnectTimeout), &target, &origin),
            ProxyEntryDecision::Unavailable
        ));
    }
}
