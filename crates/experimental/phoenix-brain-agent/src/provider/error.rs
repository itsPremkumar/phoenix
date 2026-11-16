use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("HTTP request failed: {}", reqwest_error_chain(.0))]
    HttpError(#[from] reqwest::Error),

    #[error(
        "API error ({status}){}: {message}",
        error_type
            .as_ref()
            .filter(|t| !t.is_empty())
            .map(|t| format!(" [{}]", t))
            .unwrap_or_default()
    )]
    ApiError {
        status: u16,
        message: String,
        error_type: Option<String>,
    },

    #[error("Invalid API key")]
    InvalidApiKey,

    #[error("Rate limit exceeded: {0}")]
    RateLimitExceeded(String),

    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    #[error("Model not found: {0}")]
    ModelNotFound(String),

    #[error("Context length exceeded: {0} tokens")]
    ContextLengthExceeded(u32),

    #[error("Streaming not supported by this provider")]
    StreamingNotSupported,

    #[error("Tools not supported by this provider")]
    ToolsNotSupported,

    #[error("JSON error: {0}")]
    JsonError(#[from] serde_json::Error),

    #[error("Streaming error: {0}")]
    StreamError(String),

    #[error("Request timed out after {0}s")]
    Timeout(u64),

    #[error("Thinking loop timeout: {0}s with no tool call emitted")]
    ThinkingLoopTimeout(u64),

    #[error("Repetition detected: {0}")]
    AnnouncementLoop(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

pub fn is_repetitive_tool_guardrail(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("repetitive tool call")
        || l.contains("identical name and arguments")
        || (l.contains("repeated") && l.contains("consecutive rounds"))
}

const QUOTA_EXHAUSTION_PHRASES: &[&str] = &[
    "exceeded your current quota",
    "insufficient_quota",
    "insufficient balance",
    "no credit balance",
    "credit balance is insufficient",
    "out of credits",
    "no credits left",
    "quota exceeded",
    "quota_exceeded",
    "quota exhausted",
    "quota_exhausted",
    "exhausted your quota",
    "monthly limit",
    "monthly quota",
    "free tier quota",
    "free allocated quota",
    "allocated quota",
    "allocationquota",
    "reached your monthly",
    "billing_hard_limit",
    "hard limit reached",
    "month's quota",
    "try again next month",
];

pub fn rate_limit_message(upstream: &str, retry_after: Option<u64>) -> String {
    if is_quota_exhausted_message(upstream) {
        return format!(
            "{} (quota or balance exhausted, not a temporary throttle: \
             recharge the provider or use /models to switch)",
            upstream
        );
    }
    match retry_after {
        Some(secs) => format!("{} (retry after {} seconds)", upstream, secs),
        None => format!("{} (rate limited, please retry later)", upstream),
    }
}

pub fn is_quota_exhausted_message(msg: &str) -> bool {
    let l = msg
        .to_lowercase()
        .replace(['\u{2018}', '\u{2019}'], "'");
    QUOTA_EXHAUSTION_PHRASES.iter().any(|p| l.contains(p))
}

pub const INLINE_RETRY_CEILING: std::time::Duration = std::time::Duration::from_secs(60);

impl ProviderError {
    pub fn declared_cooldown(&self) -> Option<std::time::Duration> {
        let msg = match self {
            ProviderError::RateLimitExceeded(m) => m.as_str(),
            ProviderError::ApiError {
                status, message, ..
            } if *status == 429 => message.as_str(),
            _ => return None,
        };
        parse_retry_seconds(msg).map(std::time::Duration::from_secs)
    }

    pub fn is_retryable(&self) -> bool {
        if self.is_quota_exhausted() {
            return false;
        }
        if self
            .declared_cooldown()
            .is_some_and(|d| d > INLINE_RETRY_CEILING)
        {
            return false;
        }
        match self {
            ProviderError::HttpError(_)
            | ProviderError::RateLimitExceeded(_)
            | ProviderError::Timeout(_)
            | ProviderError::ThinkingLoopTimeout(_)
            | ProviderError::StreamError(_) => true,
            ProviderError::ApiError { status: 500, message, .. }
                if is_repetitive_tool_guardrail(message) =>
            {
                false
            }
            ProviderError::ApiError { status, .. } if *status >= 500 => true,
            ProviderError::ApiError {
                status, message, ..
            } if (400..500).contains(status) && is_html_error_body(message) => true,
            ProviderError::ApiError {
                status: 400,
                message,
                error_type,
            } if is_transient_proxy_400(message, error_type.as_deref()) => true,
            ProviderError::ApiError { status, .. }
                if (400..500).contains(status) && self.is_temporarily_unavailable() =>
            {
                true
            }
            ProviderError::ApiError { status: 404, .. } if !self.is_model_unsupported() => true,
            _ => false,
        }
    }

    pub fn status_code(&self) -> Option<u16> {
        match self {
            ProviderError::ApiError { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn is_model_unsupported(&self) -> bool {
        match self {
            ProviderError::ModelNotFound(_) => true,
            ProviderError::ApiError {
                error_type,
                message,
                ..
            } => {
                let type_hit = error_type.as_ref().is_some_and(|t| {
                    let t = t.to_ascii_lowercase();
                    t == "modelerror"
                        || t == "model_error"
                        || t == "model_not_found"
                        || t == "invalid_model"
                });
                let msg = message.to_ascii_lowercase();
                let msg_hit = msg.contains("model")
                    && (msg.contains("not supported")
                        || msg.contains("not found")
                        || msg.contains("unsupported"));
                type_hit || msg_hit
            }
            _ => false,
        }
    }

    pub fn is_temporarily_unavailable(&self) -> bool {
        match self {
            ProviderError::ApiError {
                status,
                message,
                error_type,
            } if (400..500).contains(status) && *status != 429 => {
                if self.is_model_unsupported() {
                    return false;
                }
                is_temporary_unavailable_signal(message, error_type.as_deref())
            }
            _ => false,
        }
    }

    pub fn is_quota_exhausted(&self) -> bool {
        match self {
            ProviderError::RateLimitExceeded(msg) => is_quota_exhausted_message(msg),
            ProviderError::ApiError {
                status, message, ..
            } if *status == 429 => is_quota_exhausted_message(message),
            ProviderError::ApiError { status: 402, .. } => true,
            ProviderError::StreamError(msg) => is_quota_exhausted_message(msg),
            _ => false,
        }
    }
}

pub fn should_try_next_provider(err: &ProviderError) -> bool {
    if err.is_retryable() {
        return true;
    }
    if err.is_quota_exhausted() {
        return true;
    }
    if err
        .declared_cooldown()
        .is_some_and(|d| d > INLINE_RETRY_CEILING)
    {
        return true;
    }
    match err {
        ProviderError::ModelNotFound(_) => true,
        ProviderError::ApiError {
            status: 400..=403, ..
        }
        | ProviderError::InvalidApiKey => true,
        ProviderError::InvalidRequest(_) => true,
        ProviderError::ContextLengthExceeded(_) => true,
        _ => false,
    }
}

pub fn short_error_reason(err: &ProviderError) -> String {
    if err.is_quota_exhausted() {
        return "quota exhausted".to_string();
    }
    match err {
        ProviderError::RateLimitExceeded(_) => "rate limited".to_string(),
        ProviderError::ApiError { status, .. } if *status == 429 => "rate limited".to_string(),
        ProviderError::ApiError { status: 401, .. }
        | ProviderError::ApiError { status: 403, .. } => "auth error".to_string(),
        ProviderError::ApiError { status, .. } if *status >= 500 => {
            format!("server error {status}")
        }
        ProviderError::ApiError { status, .. } => format!("HTTP {status}"),
        ProviderError::InvalidApiKey => "missing/invalid API key".to_string(),
        ProviderError::ModelNotFound(_) => "model not found".to_string(),
        ProviderError::Timeout(_) => "timeout".to_string(),
        ProviderError::StreamError(_) => "stream error".to_string(),
        ProviderError::HttpError(_) => "connection error".to_string(),
        _ => "transient error".to_string(),
    }
}

pub fn chain_exhausted_summary(primary: &str, primary_reason: &str, tried: &[String]) -> String {
    let mut lines = vec![format!(
        "All providers in the fallback chain failed. {primary}: {primary_reason}."
    )];
    for t in tried {
        lines.push(format!("Fallback {t}"));
    }
    lines.push(
        "Switch to a working provider via /models, or wait for the quota window to reset."
            .to_string(),
    );
    lines.join("\n")
}

pub fn no_chain_setup_guidance() -> &'static str {
    "no fallback chain configured. To set one up: add [providers.fallback] \
     to config.toml with enabled = true and providers = [\"first\", \
     \"second\"] (tried in order, at least two recommended; each provider \
     must already have its keys in keys.toml), then /restart. OpenCrabs \
     will then fail over automatically when a provider fails."
}

pub fn with_chain_summary(err: ProviderError, summary: String) -> ProviderError {
    match err {
        ProviderError::RateLimitExceeded(m) => {
            ProviderError::RateLimitExceeded(format!("{m}\n{summary}"))
        }
        ProviderError::InvalidRequest(m) => {
            ProviderError::InvalidRequest(format!("{m}\n{summary}"))
        }
        ProviderError::ModelNotFound(m) => ProviderError::ModelNotFound(format!("{m}\n{summary}")),
        ProviderError::StreamError(m) => ProviderError::StreamError(format!("{m}\n{summary}")),
        ProviderError::Internal(m) => ProviderError::Internal(format!("{m}\n{summary}")),
        ProviderError::ApiError {
            status,
            message,
            error_type,
        } => ProviderError::ApiError {
            status,
            message: format!("{message}\n{summary}"),
            error_type,
        },
        other => other,
    }
}

pub(crate) fn is_temporary_unavailable_signal(message: &str, error_type: Option<&str>) -> bool {
    let ty = error_type.unwrap_or("").trim().to_ascii_lowercase();
    const TRANSIENT_TYPES: &[&str] = &[
        "overloaded_error",
        "overloaded",
        "server_error",
        "service_unavailable",
        "capacity_error",
        "capacity",
    ];
    if TRANSIENT_TYPES.iter().any(|t| ty == *t) {
        return true;
    }
    let m = message.to_ascii_lowercase();
    const PERMANENT_HINTS: &[&str] = &[
        "invalid api key",
        "unauthorized",
        "authentication",
        "permission denied",
        "not found",
        "not supported",
        "unsupported",
        "does not exist",
        "invalid model",
        "no such model",
    ];
    if PERMANENT_HINTS.iter().any(|h| m.contains(h)) {
        return false;
    }
    const TRANSIENT_HINTS: &[&str] = &[
        "overloaded",
        "over capacity",
        "at capacity",
        "no capacity",
        "temporarily unavailable",
        "temporarily overloaded",
        "currently unavailable",
        "currently overloaded",
        "service unavailable",
        "server is busy",
        "servers are busy",
        "too busy",
        "high demand",
        "try again",
        "please retry",
    ];
    TRANSIENT_HINTS.iter().any(|h| m.contains(h))
}

pub(crate) fn is_html_error_body(message: &str) -> bool {
    let head: String = message
        .trim_start()
        .chars()
        .take(256)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("<!doctype")
        || head.contains("<html")
        || head.contains("<head")
        || head.contains("<body")
}

pub(crate) fn is_transient_proxy_400(message: &str, error_type: Option<&str>) -> bool {
    if error_type.is_some_and(|t| !t.is_empty()) {
        return false;
    }
    let m = message.trim().to_ascii_lowercase();
    if m.is_empty() {
        return true;
    }
    const TRANSIENT_HINTS: &[&str] = &[
        "provider returned error",
        "upstream error",
        "internal error",
        "temporary",
        "try again",
        "bad gateway",
    ];
    TRANSIENT_HINTS.iter().any(|h| m.contains(h))
}

pub type Result<T> = std::result::Result<T, ProviderError>;

impl crate::utils::retry::RetryableError for ProviderError {
    fn is_retryable(&self) -> bool {
        provider_error_is_retryable(self)
    }

    fn retry_after(&self) -> Option<std::time::Duration> {
        self.declared_cooldown()
            .map(|d| d.min(std::time::Duration::from_secs(30)))
    }

    fn is_handshake_timeout(&self) -> bool {
        matches!(self, ProviderError::Timeout(_))
    }
}

fn provider_error_is_retryable(e: &ProviderError) -> bool {
    e.is_retryable()
}

pub fn user_facing_reason(err: &ProviderError) -> String {
    match err {
        ProviderError::HttpError(e) => describe_reqwest_error(e),
        other => other.to_string(),
    }
}

pub(crate) fn reqwest_error_chain(e: &reqwest::Error) -> String {
    let mut out = e.to_string();
    let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(e);
    while let Some(s) = src {
        out.push_str(": ");
        out.push_str(&s.to_string());
        src = s.source();
    }
    out
}

pub(crate) fn describe_reqwest_error(e: &reqwest::Error) -> String {
    let host = e.url().and_then(|u| u.host_str()).map(str::to_owned);
    let host_suffix = host
        .as_deref()
        .map(|h| format!(" ({h})"))
        .unwrap_or_default();

    if e.is_timeout() {
        let probe = match host.as_deref() {
            Some(h) if e.is_connect() => probe_dns(h, DNS_PROBE_TIMEOUT),
            _ => DnsProbe::Skipped,
        };
        return describe_timeout(e.is_connect(), probe, &host_suffix);
    }

    let mut deepest: Option<String> = None;
    let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(e);
    while let Some(s) = src {
        deepest = Some(s.to_string());
        src = s.source();
    }
    let detail = deepest.unwrap_or_else(|| e.to_string());
    let low = detail.to_ascii_lowercase();

    let label = if low.contains("dns")
        || low.contains("lookup address")
        || low.contains("nodename nor servname")
        || low.contains("name or service not known")
        || low.contains("no such host")
        || low.contains("failed to resolve")
        || low.contains("could not resolve")
    {
        "DNS lookup failed"
    } else if low.contains("connection refused") {
        "connection refused"
    } else if low.contains("connection reset") {
        "connection reset by peer"
    } else if low.contains("network is unreachable") {
        "network unreachable"
    } else if low.contains("no route to host") {
        "no route to host"
    } else if low.contains("timed out") || low.contains("timeout") {
        "timed out"
    } else if low.contains("certificate")
        || low.contains("tls")
        || low.contains("ssl")
        || low.contains("handshake")
    {
        "TLS/certificate error"
    } else {
        let trimmed: String = detail.chars().take(140).collect();
        return format!("{trimmed}{host_suffix}");
    };
    format!("{label}{host_suffix}")
}

const DNS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DnsProbe {
    Skipped,
    Resolved,
    Failed,
    TimedOut,
}

pub(crate) fn describe_timeout(is_connect: bool, probe: DnsProbe, host_suffix: &str) -> String {
    if !is_connect {
        return format!("request timed out{host_suffix}");
    }
    match probe {
        DnsProbe::Failed | DnsProbe::TimedOut => format!("DNS lookup failed{host_suffix}"),
        DnsProbe::Resolved | DnsProbe::Skipped => format!("connect timed out{host_suffix}"),
    }
}

pub(crate) fn probe_dns(host: &str, timeout: std::time::Duration) -> DnsProbe {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return DnsProbe::Resolved;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let name = host.to_owned();
    let spawned = std::thread::Builder::new()
        .name("dns-probe".into())
        .spawn(move || {
            use std::net::ToSocketAddrs;
            let outcome = match (name.as_str(), 0u16).to_socket_addrs() {
                Ok(mut addrs) => {
                    if addrs.next().is_some() {
                        DnsProbe::Resolved
                    } else {
                        DnsProbe::Failed
                    }
                }
                Err(_) => DnsProbe::Failed,
            };
            let _ = tx.send(outcome);
        });
    if spawned.is_err() {
        return DnsProbe::Skipped;
    }
    match rx.recv_timeout(timeout) {
        Ok(outcome) => outcome,
        Err(_) => DnsProbe::TimedOut,
    }
}

fn parse_retry_seconds(msg: &str) -> Option<u64> {
    use regex::Regex;
    let patterns = [
        r"(\d+)\s*seconds?",
        r"(\d+)\s*s\b",
        r"retry in (\d+)",
        r"wait (\d+)",
    ];
    for pattern in patterns {
        if let Ok(re) = Regex::new(pattern)
            && let Some(captures) = re.captures(msg)
            && let Some(num_str) = captures.get(1)
            && let Ok(secs) = num_str.as_str().parse::<u64>()
        {
            return Some(secs);
        }
    }
    None
}
