//! The per-channel rate governor.
//!
//! A messaging provider will rate-limit a chat that sends too fast, and it answers a
//! rate limit with an error rather than with a queue. A chatty agent therefore has to
//! pace itself, and the pacing has to be **per channel**: Telegram's limits have nothing
//! to do with Slack's.
//!
//! The governor is a token bucket. A message takes a token; when there are none left,
//! the message is queued for later rather than dropped. A dropped reply is a silent
//! failure the operator will blame on the agent.

use std::collections::HashMap;
use std::time::Duration;

use chrono::Utc;

use crate::DEFAULT_MESSAGES_PER_MINUTE;

/// The default burst: how many messages may be sent at once.
pub const DEFAULT_BURST: u32 = 5;

/// What the governor decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateLimit {
    /// The message may go out now.
    Allowed,
    /// The message must wait for the given duration.
    Delayed(Duration),
}

/// A token bucket per channel.
#[derive(Debug, Clone)]
pub struct RateGovernor {
    /// The messages allowed per minute.
    pub per_minute: u32,
    /// The burst: how many may go out at once.
    pub burst: u32,
    buckets: HashMap<String, Bucket>,
}

#[derive(Debug, Clone)]
struct Bucket {
    tokens: u32,
    last_refill: chrono::DateTime<Utc>,
}

impl Default for RateGovernor {
    fn default() -> Self {
        Self::new(DEFAULT_MESSAGES_PER_MINUTE, DEFAULT_BURST)
    }
}

impl RateGovernor {
    /// Build a governor.
    pub fn new(per_minute: u32, burst: u32) -> Self {
        Self {
            per_minute: per_minute.clamp(1, 600),
            burst: burst.clamp(1, 120),
            buckets: HashMap::new(),
        }
    }

    /// Take a token for a channel.
    ///
    /// The bucket refills at `per_minute / 60` tokens per second.
    pub fn take(&mut self, channel: &str) -> RateLimit {
        let now = Utc::now();
        let per_second = self.per_minute as f64 / 60.0;
        let bucket = self
            .buckets
            .entry(channel.to_string())
            .or_insert(Bucket {
                tokens: self.burst,
                last_refill: now,
            });

        let elapsed = now.signed_duration_since(bucket.last_refill);
        let refill = (elapsed.num_milliseconds().max(0) as f64 / 1000.0) * per_second;
        if refill > 0.0 {
            bucket.tokens = ((bucket.tokens as f64 + refill) as u32).min(self.burst);
            bucket.last_refill = now;
        }

        if bucket.tokens > 0 {
            bucket.tokens -= 1;
            RateLimit::Allowed
        } else {
            // The wait is however long one token takes.
            let seconds = (1.0 / per_second).max(1.0);
            RateLimit::Delayed(Duration::from_secs_f64(seconds))
        }
    }

    /// The tokens left for a channel.
    pub fn remaining(&self, channel: &str) -> u32 {
        self.buckets.get(channel).map(|bucket| bucket.tokens).unwrap_or(0)
    }

    /// Forget every bucket.
    pub fn reset(&mut self) {
        self.buckets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_burst_is_allowed() {
        let mut governor = RateGovernor::new(60, 3);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
    }

    #[test]
    fn the_burst_is_bounded() {
        let mut governor = RateGovernor::new(60, 2);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert!(matches!(
            governor.take("telegram"),
            RateLimit::Delayed(_)
        ));
    }

    #[test]
    fn the_buckets_are_per_channel() {
        let mut governor = RateGovernor::new(60, 1);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(
            governor.take("slack"),
            RateLimit::Allowed,
            "one channel's burst must not consume another's"
        );
    }

    #[test]
    fn a_delayed_message_says_how_long_to_wait() {
        let mut governor = RateGovernor::new(60, 1);
        governor.take("telegram");
        match governor.take("telegram") {
            RateLimit::Delayed(duration) => assert!(duration.as_secs_f64() >= 0.5),
            other => panic!("expected a delay, got {other:?}"),
        }
    }
}
