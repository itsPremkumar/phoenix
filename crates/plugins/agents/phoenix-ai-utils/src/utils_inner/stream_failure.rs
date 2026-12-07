use std::fmt::Write as _;

use serde::Serialize;
use serde_json::Map;

use crate::types::AssistantMessage;
use crate::utils::diagnostics::{
    append_assistant_message_diagnostic, create_assistant_message_diagnostic, now_ms,
    DiagnosticErrorInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamFailureKind {
    Refusal,
    Safety,
    PaymentRequired,
    Overloaded,
    RateLimit,
    ServerError,
    Auth,
    Permission,
    InvalidRequest,
    MalformedResponse,
    StreamDrop,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamFailureInfo {
    pub kind: StreamFailureKind,
    #[serde(
        rename = "providerErrorType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub provider_error_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(rename = "requestId", default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(
        rename = "retryAfterMs",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub retry_after_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

impl StreamFailureInfo {
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            kind: StreamFailureKind::Unknown,
            provider_error_type: None,
            status: None,
            request_id: None,
            retry_after_ms: None,
            raw: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamFailureError {
    pub message: String,
    pub info: StreamFailureInfo,
}

impl std::fmt::Display for StreamFailureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StreamFailureError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionErrorKind {
    Connect,
    Timeout,
    Reset,
    H2Request(H2Failure),
    H2MidStream(H2Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum H2Failure {
    StreamReset { nghttp2_code: String },
    SessionClosed { code: u32 },
    Canceled,
    Protocol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionErrorProfile {
    Sdk,
    RawFetch,
    MistralSdk,
    AwsHttp1 { host: String, port: u16 },
    AwsHttp2 { host: String, port: u16 },
}

pub const AWS_DESERIALIZATION_HINT: &str =
    "\n  Deserialization error: to see the raw response, inspect the hidden field {error}.$response on this object.";

#[must_use]
pub fn h2_failure_text(failure: &H2Failure) -> String {
    match failure {
        H2Failure::StreamReset { nghttp2_code } => {
            format!("Stream closed with error code {nghttp2_code}")
        }
        H2Failure::SessionClosed { code } => format!("Session closed with error code {code}"),
        H2Failure::Canceled => "The pending stream has been canceled".to_string(),
        H2Failure::Protocol => "Protocol error".to_string(),
    }
}

#[must_use]
pub fn h2_failure_message(failure: &H2Failure, mid_stream: bool) -> String {
    let mut message = h2_failure_text(failure);
    if mid_stream {
        message.push_str(AWS_DESERIALIZATION_HINT);
    }
    message
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderHttpError {
    pub message: String,
    pub status: Option<u16>,
    pub body: Option<String>,
    pub headers: std::collections::HashMap<String, String>,
    pub request_id: Option<String>,
    pub sdk_name: Option<String>,
    pub retry_after_ms: Option<u64>,
    pub provider_error_type: Option<String>,
}

impl std::fmt::Display for ProviderHttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderHttpError {}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConnectionError {
    pub kind: ConnectionErrorKind,
    pub profile: ConnectionErrorProfile,
    pub cause: String,
}

pub const RUNTIME_CONNECT_REFUSED_MESSAGE: &str =
    "Unable to connect. Is the computer able to access the url?";

impl ProviderConnectionError {
    #[must_use]
    pub fn message(&self) -> String {
        match (&self.profile, &self.kind) {
            (
                ConnectionErrorProfile::Sdk,
                ConnectionErrorKind::Connect
                | ConnectionErrorKind::Reset
                | ConnectionErrorKind::H2Request(_)
                | ConnectionErrorKind::H2MidStream(_),
            ) => "Connection error.".to_string(),
            (
                ConnectionErrorProfile::Sdk | ConnectionErrorProfile::AwsHttp1 { .. },
                ConnectionErrorKind::Timeout,
            ) => "Request timed out.".to_string(),
            (
                ConnectionErrorProfile::RawFetch,
                ConnectionErrorKind::Connect
                | ConnectionErrorKind::Reset
                | ConnectionErrorKind::H2Request(_)
                | ConnectionErrorKind::H2MidStream(_),
            ) => RUNTIME_CONNECT_REFUSED_MESSAGE.to_string(),
            (
                ConnectionErrorProfile::RawFetch | ConnectionErrorProfile::MistralSdk,
                ConnectionErrorKind::Timeout,
            ) => {
                format!("Request timed out: {}", self.cause)
            }
            (
                ConnectionErrorProfile::MistralSdk,
                ConnectionErrorKind::Connect
                | ConnectionErrorKind::Reset
                | ConnectionErrorKind::H2Request(_)
                | ConnectionErrorKind::H2MidStream(_),
            ) => format!(
                "Unexpected HTTP client error: TypeError: {RUNTIME_CONNECT_REFUSED_MESSAGE}"
            ),
            (ConnectionErrorProfile::AwsHttp1 { host, port }, ConnectionErrorKind::Connect) => {
                format!("connect ECONNREFUSED {host}:{port}")
            }
            (ConnectionErrorProfile::AwsHttp1 { .. }, ConnectionErrorKind::Reset) => {
                "read ECONNRESET".to_string()
            }
            (
                ConnectionErrorProfile::AwsHttp1 { .. },
                ConnectionErrorKind::H2Request(_) | ConnectionErrorKind::H2MidStream(_),
            ) => "read ECONNRESET".to_string(),
            (ConnectionErrorProfile::AwsHttp2 { host, port }, ConnectionErrorKind::Connect) => {
                format!(
                    "The pending stream has been canceled (caused by: connect ECONNREFUSED {host}:{port})"
                )
            }
            (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::Timeout) => {
                "Request timed out.".to_string()
            }
            (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::Reset) => {
                "Protocol error".to_string()
            }
            (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::H2Request(failure)) => {
                h2_failure_message(failure, false)
            }
            (
                ConnectionErrorProfile::AwsHttp2 { .. },
                ConnectionErrorKind::H2MidStream(failure),
            ) => h2_failure_message(failure, true),
        }
    }

    #[must_use]
    pub fn error_name(&self) -> &'static str {
        if matches!(self.profile, ConnectionErrorProfile::RawFetch) {
            return "TypeError";
        }
        if matches!(self.profile, ConnectionErrorProfile::MistralSdk) {
            return "UnexpectedClientError";
        }
        if matches!(self.profile, ConnectionErrorProfile::AwsHttp1 { .. })
            && matches!(self.kind, ConnectionErrorKind::Reset)
        {
            return "TimeoutError";
        }
        "Error"
    }

    #[must_use]
    pub fn error_code(&self) -> Option<&'static str> {
        match (&self.profile, &self.kind) {
            (ConnectionErrorProfile::RawFetch, _) => Some("ConnectionRefused"),
            (ConnectionErrorProfile::MistralSdk, _) => Some("UnexpectedClientError"),
            (ConnectionErrorProfile::AwsHttp1 { .. }, ConnectionErrorKind::Connect) => {
                Some("ECONNREFUSED")
            }
            (ConnectionErrorProfile::AwsHttp1 { .. }, ConnectionErrorKind::Reset) => {
                Some("ECONNRESET")
            }
            (ConnectionErrorProfile::Sdk, _)
            | (
                ConnectionErrorProfile::AwsHttp1 { .. },
                ConnectionErrorKind::Timeout
                | ConnectionErrorKind::H2Request(_)
                | ConnectionErrorKind::H2MidStream(_),
            )
            | (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::Timeout) => None,
            (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::Connect) => {
                Some("ERR_HTTP2_STREAM_CANCEL")
            }
            (ConnectionErrorProfile::AwsHttp2 { .. }, ConnectionErrorKind::Reset) => {
                Some("ERR_HTTP2_ERROR")
            }
            (
                ConnectionErrorProfile::AwsHttp2 { .. },
                ConnectionErrorKind::H2Request(ref failure)
                | ConnectionErrorKind::H2MidStream(ref failure),
            ) => match failure {
                H2Failure::StreamReset { .. } => Some("ERR_HTTP2_STREAM_ERROR"),
                H2Failure::SessionClosed { .. } => Some("ERR_HTTP2_SESSION_ERROR"),
                H2Failure::Canceled => Some("ERR_HTTP2_STREAM_CANCEL"),
                H2Failure::Protocol => Some("ERR_HTTP2_ERROR"),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderWsTransportError {
    pub message: String,
    pub close_code: Option<u16>,
}

impl ProviderWsTransportError {
    #[must_use]
    pub fn error_name(&self) -> &'static str {
        match self.close_code {
            Some(_) => "WebSocketCloseError",
            None => "Error",
        }
    }
}

impl std::fmt::Display for ProviderWsTransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderWsTransportError {}

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderError {
    StreamFailure(StreamFailureError),
    /// Boxed because [`ProviderHttpError`] is the largest payload by far and
    /// would otherwise inflate every `Result<_, ProviderError>` in the workspace.
    Http(Box<ProviderHttpError>),
    Connection(ProviderConnectionError),
    Transport(ProviderWsTransportError),
    ContextLengthExceeded(String),
    Message(String),
    Aborted,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderError::StreamFailure(e) => write!(f, "{}", e.message),
            ProviderError::Http(e) => write!(f, "{}", e.message),
            ProviderError::Connection(e) => f.write_str(&e.message()),
            ProviderError::Transport(e) => f.write_str(&e.message),
            ProviderError::ContextLengthExceeded(message) => f.write_str(message),
            ProviderError::Message(m) => f.write_str(m),
            ProviderError::Aborted => f.write_str("Request was aborted"),
        }
    }
}

impl std::error::Error for ProviderError {}

impl ProviderError {
    #[must_use]
    pub fn from_http_status_body(
        status: u16,
        body: &str,
        headers: std::collections::HashMap<String, String>,
    ) -> Self {
        let message = if body.trim().is_empty() {
            format!("{status}")
        } else {
            format!("{status} {body}")
        };
        let http_error = ProviderHttpError {
            message,
            status: Some(status),
            body: Some(body.to_string()),
            headers,
            request_id: None,
            sdk_name: None,
            retry_after_ms: None,
            provider_error_type: None,
        };
        let parts = extract_parts_from_http(&http_error);
        if parts.info.kind == StreamFailureKind::Unknown {
            ProviderError::Http(Box::new(http_error))
        } else {
            ProviderError::Http(Box::new(ProviderHttpError {
                message: stream_failure_message(&parts.info, parts.detail.as_deref()),
                ..http_error
            }))
        }
    }
}

impl From<StreamFailureError> for ProviderError {
    fn from(value: StreamFailureError) -> Self {
        ProviderError::StreamFailure(value)
    }
}

impl From<ProviderHttpError> for ProviderError {
    fn from(value: ProviderHttpError) -> Self {
        ProviderError::Http(Box::new(value))
    }
}

const KIND_MESSAGES: &[(StreamFailureKind, &str)] = &[
    (StreamFailureKind::Refusal, "Model refused to respond"),
    (
        StreamFailureKind::Safety,
        "Response blocked by provider safety filters",
    ),
    (StreamFailureKind::Overloaded, "Provider overloaded"),
    (StreamFailureKind::RateLimit, "Provider rate limit exceeded"),
    (StreamFailureKind::ServerError, "Provider server error"),
    (StreamFailureKind::Auth, "Provider authentication failed"),
    (
        StreamFailureKind::Permission,
        "Provider denied access to the requested resource",
    ),
    (
        StreamFailureKind::InvalidRequest,
        "Provider rejected the request",
    ),
    (
        StreamFailureKind::MalformedResponse,
        "Provider returned a malformed response",
    ),
    (
        StreamFailureKind::PaymentRequired,
        "Provider requires payment",
    ),
    (
        StreamFailureKind::StreamDrop,
        "Provider dropped the response stream",
    ),
    (StreamFailureKind::Unknown, "Provider stream failed"),
];

fn kind_message(kind: StreamFailureKind) -> &'static str {
    KIND_MESSAGES
        .iter()
        .find(|(candidate, _)| *candidate == kind)
        .map_or("Provider stream failed", |(_, message)| *message)
}

#[must_use]
pub fn stream_failure_message(info: &StreamFailureInfo, detail: Option<&str>) -> String {
    let mut qualifiers: Vec<String> = Vec::new();
    if let Some(provider_error_type) = &info.provider_error_type {
        qualifiers.push(provider_error_type.clone());
    }
    if let Some(status) = info.status {
        qualifiers.push(status.to_string());
    }
    let mut message = kind_message(info.kind).to_string();
    if !qualifiers.is_empty() {
        let _ = write!(message, " ({})", qualifiers.join(", "));
    }
    if let Some(detail) = detail {
        let _ = write!(message, ": {detail}");
    }
    if let Some(request_id) = &info.request_id {
        let _ = write!(message, " [request_id: {request_id}]");
    }
    message
}

#[must_use]
pub fn classify_stream_failure(
    provider_error_type: Option<&str>,
    status: Option<u16>,
) -> StreamFailureKind {
    let type_lower = provider_error_type.unwrap_or("").to_lowercase();
    if status == Some(402) {
        return StreamFailureKind::PaymentRequired;
    }
    if type_lower == "refusal" {
        return StreamFailureKind::Refusal;
    }
    let safety = regex::Regex::new(
        r"sensitive|safety|prohibited_content|blocklist|spii|recitation|content.?filter|guardrail|flagged",
    )
    .expect("static regex");
    if safety.is_match(&type_lower) {
        return StreamFailureKind::Safety;
    }
    if type_lower.contains("overloaded") || status == Some(529) {
        return StreamFailureKind::Overloaded;
    }
    let rate_limit = regex::Regex::new(r"rate_limit|usage_limit|usage_not_included|throttl")
        .expect("static regex");
    if rate_limit.is_match(&type_lower) || status == Some(429) {
        return StreamFailureKind::RateLimit;
    }
    if type_lower.contains("authentication")
        || type_lower.contains("unauthorized")
        || status == Some(401)
    {
        return StreamFailureKind::Auth;
    }
    let permission =
        regex::Regex::new(r"permission|forbidden|access.?denied").expect("static regex");
    if permission.is_match(&type_lower) || status == Some(403) {
        return StreamFailureKind::Permission;
    }
    if type_lower.contains("invalid_request")
        || type_lower.contains("not_found_error")
        || status == Some(400)
        || status == Some(404)
    {
        return StreamFailureKind::InvalidRequest;
    }
    if type_lower.contains("malformed") {
        return StreamFailureKind::MalformedResponse;
    }
    if type_lower.contains("api_error")
        || type_lower.contains("server_error")
        || type_lower.contains("unavailable")
        || status.is_some_and(|status| status >= 500)
    {
        return StreamFailureKind::ServerError;
    }
    StreamFailureKind::Unknown
}

pub fn stream_failure_from_stop_reason(
    raw_stop_reason: Option<&str>,
    request_id: Option<&str>,
) -> StreamFailureError {
    let mut info = StreamFailureInfo {
        kind: match raw_stop_reason {
            Some(reason) => classify_stream_failure(Some(reason), None),
            None => StreamFailureKind::Unknown,
        },
        provider_error_type: raw_stop_reason.map(std::string::ToString::to_string),
        request_id: request_id.map(std::string::ToString::to_string),
        status: None,
        retry_after_ms: None,
        raw: None,
    };
    if info.kind == StreamFailureKind::Unknown
        && raw_stop_reason.is_some_and(|reason| reason.to_lowercase().contains("malformed"))
    {
        info.kind = StreamFailureKind::MalformedResponse;
    }
    let message = match raw_stop_reason {
        Some(_) => stream_failure_message(&info, None),
        None => {
            stream_failure_message(&info, Some("stream ended with an error and no stop reason"))
        }
    };
    StreamFailureError { message, info }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStreamBlock {
    Thinking,
    Text,
    ToolCall,
    None,
}

#[must_use]
pub fn stream_drop_failure(open_block: OpenStreamBlock) -> StreamFailureError {
    let detail = match open_block {
        OpenStreamBlock::Thinking => {
            "the stream ended inside a thinking block before the stop signal"
        }
        OpenStreamBlock::Text => "the stream ended inside a text block before the stop signal",
        OpenStreamBlock::ToolCall => {
            "the stream ended inside a tool-call block before the stop signal"
        }
        OpenStreamBlock::None => "the stream ended before any response content or stop signal",
    };
    let info = StreamFailureInfo {
        kind: StreamFailureKind::StreamDrop,
        provider_error_type: Some("stream_drop".to_string()),
        status: None,
        request_id: None,
        retry_after_ms: None,
        raw: None,
    };
    StreamFailureError {
        message: stream_failure_message(&info, Some(detail)),
        info,
    }
}

const MAX_RAW_LENGTH: usize = 2000;

#[must_use]
pub fn truncate_raw_payload(raw: &str) -> String {
    if raw.len() > MAX_RAW_LENGTH {
        let mut end = MAX_RAW_LENGTH;
        while end > 0 && !raw.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}\u{2026}", &raw[..end])
    } else {
        raw.to_string()
    }
}

mod http_retry;
use http_retry::header_value;
pub use http_retry::parse_retry_after_ms;

struct ExtractedParts {
    info: StreamFailureInfo,
    detail: Option<String>,
}

fn extract_parts_from_http(error: &ProviderHttpError) -> ExtractedParts {
    let mut body_type: Option<String> = None;
    let mut body_message: Option<String> = None;
    if let Some(body) = &error.body {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(body) {
            let mut node = &parsed;
            if let Some(nested) = node.get("error") {
                if nested.is_object() && nested.get("error").is_some() {
                    node = nested.get("error").unwrap();
                }
                if nested.is_object() {
                    node = nested;
                }
            }
            if let Some(value) = node.get("type").or_else(|| node.get("code")) {
                if let Some(text) = value.as_str() {
                    body_type = Some(text.to_string());
                }
            }
            if let Some(value) = node.get("message") {
                if let Some(text) = value.as_str() {
                    body_message = Some(text.to_string());
                }
            }
        }
    }

    let header_request_id = header_value(&error.headers, "request-id")
        .or_else(|| header_value(&error.headers, "x-request-id"));
    let request_id = error.request_id.clone().or(header_request_id);
    let retry_after_ms = error
        .retry_after_ms
        .or_else(|| parse_retry_after_ms(&error.headers));

    let provider_error_type = body_type
        .or_else(|| error.provider_error_type.clone())
        .or_else(|| error.sdk_name.clone());
    let mut kind = classify_stream_failure(
        provider_error_type
            .as_deref()
            .or(Some(error.message.as_str())),
        error.status,
    );
    if (kind == StreamFailureKind::Auth || kind == StreamFailureKind::Permission)
        && provider_error_type.is_none()
    {
        kind = classify_stream_failure(None, error.status);
    }

    ExtractedParts {
        info: StreamFailureInfo {
            kind,
            provider_error_type,
            status: error.status,
            request_id,
            retry_after_ms,
            raw: None,
        },
        detail: body_message,
    }
}

pub fn extract_stream_failure_info(error: &ProviderError) -> StreamFailureInfo {
    match error {
        ProviderError::StreamFailure(failure) => failure.info.clone(),
        ProviderError::Http(http) => extract_parts_from_http(http).info,
        ProviderError::Connection(connection) => StreamFailureInfo {
            provider_error_type: connection.error_code().map(str::to_string),
            ..StreamFailureInfo::unknown()
        },
        ProviderError::Transport(transport) => StreamFailureInfo {
            provider_error_type: match transport.error_name() {
                "Error" => None,
                name => Some(name.to_string()),
            },
            ..StreamFailureInfo::unknown()
        },
        ProviderError::Message(message) => StreamFailureInfo {
            kind: classify_stream_failure(Some(message), None),
            ..StreamFailureInfo::unknown()
        },
        ProviderError::ContextLengthExceeded(_) => StreamFailureInfo {
            kind: StreamFailureKind::InvalidRequest,
            provider_error_type: Some("ContextLengthExceeded".to_string()),
            ..StreamFailureInfo::unknown()
        },
        ProviderError::Aborted => StreamFailureInfo::unknown(),
    }
}

#[must_use]
pub fn format_stream_failure_message(error: &ProviderError) -> String {
    match error {
        ProviderError::StreamFailure(failure) => failure.message.clone(),
        ProviderError::Aborted => "Request was aborted".to_string(),
        ProviderError::Connection(connection) => connection.message(),
        ProviderError::Transport(transport) => transport.message.clone(),
        ProviderError::ContextLengthExceeded(message) => message.clone(),
        ProviderError::Http(http) => {
            let parts = extract_parts_from_http(http);
            if parts.info.kind == StreamFailureKind::Unknown {
                http.message.clone()
            } else {
                stream_failure_message(&parts.info, parts.detail.as_deref())
            }
        }
        ProviderError::Message(message) => message.clone(),
    }
}

pub fn diagnostic_error_info(error: &ProviderError) -> DiagnosticErrorInfo {
    let (name, message, code) = match error {
        ProviderError::StreamFailure(_) => (
            Some("StreamFailureError".to_string()),
            error.to_string(),
            None,
        ),
        ProviderError::Http(http) => (
            Some(http.sdk_name.clone().unwrap_or_else(|| "Error".to_string())),
            error.to_string(),
            None,
        ),
        ProviderError::Connection(connection) => (
            Some(connection.error_name().to_string()),
            error.to_string(),
            None,
        ),
        ProviderError::Transport(transport) => (
            Some(transport.error_name().to_string()),
            transport.message.clone(),
            transport.close_code.map(|code| {
                crate::types::DiagnosticCode::Num(crate::types::JsNumber::from(u64::from(code)))
            }),
        ),
        ProviderError::Message(_) => (None, error.to_string(), None),
        ProviderError::ContextLengthExceeded(_) => (
            Some("ContextLengthExceededError".to_string()),
            error.to_string(),
            None,
        ),
        ProviderError::Aborted => (
            Some("AbortError".to_string()),
            "Request was aborted".to_string(),
            None,
        ),
    };
    DiagnosticErrorInfo {
        name,
        message,
        stack: None,
        code,
        rest: Map::default(),
    }
}

pub fn record_stream_failure(
    model: (&str, &str, &str),
    output: &mut AssistantMessage,
    error: &ProviderError,
) {
    if output.stop_reason != crate::types::StopReason::Error {
        return;
    }
    let info = extract_stream_failure_info(error);
    let info_json = serde_json::to_value(&info).unwrap_or(serde_json::Value::Null);
    append_assistant_message_diagnostic(
        output,
        create_assistant_message_diagnostic(
            "provider_stream_failure",
            Some(diagnostic_error_info(error)),
            Some(info_json),
        ),
    );
    let raw_message = error.to_string();
    let error_message = output.error_message.clone().unwrap_or_default();
    crate::utils_inner::log::get_logger("ai.provider").error(
        "provider stream failure",
        serde_json::json!({
            "provider": model.0,
            "model": model.1,
            "api": model.2,
            "kind": info.kind,
            "providerErrorType": info.provider_error_type,
            "status": info.status,
            "requestId": info.request_id,
            "message": output.error_message,
            "cause": if raw_message == error_message {
                serde_json::Value::Null
            } else {
                serde_json::Value::String(truncate_raw_payload(&raw_message))
            },
        }),
    );
}

#[cfg(test)]
mod tests;
