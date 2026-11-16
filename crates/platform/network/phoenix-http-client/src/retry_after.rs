use http::HeaderMap;
use http::header::RETRY_AFTER;
use std::time::Duration;
use std::time::SystemTime;
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryAfter(Instant);

impl RetryAfter {
    pub fn from_delay(delay: Duration) -> Option<Self> {
        Instant::now().checked_add(delay).map(Self)
    }

    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        Self::from_header(headers.get(RETRY_AFTER)?.to_str().ok()?)
    }

    pub fn from_header(value: &str) -> Option<Self> {
        let now = SystemTime::now();
        let received_at = Instant::now();
        let value = value.trim();
        let delay = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
            Duration::from_secs(value.parse().ok()?)
        } else {
            httpdate::parse_http_date(value)
                .ok()?
                .duration_since(now)
                .unwrap_or_default()
        };
        received_at.checked_add(delay).map(Self)
    }

    pub fn deadline(self) -> Instant {
        self.0
    }

    pub fn remaining_delay(self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }
}

#[cfg(test)]
#[path = "retry_after_tests.rs"]
mod tests;
