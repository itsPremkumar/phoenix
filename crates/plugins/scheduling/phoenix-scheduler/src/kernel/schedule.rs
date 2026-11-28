//! Trigger type surface for the consolidated scheduler.
//!
//! During phase 1 the canonical parsers stay where they already live:
//! [`crate::schedule::parse`] for the durable scheduler,
//! [`crate::automations::schedule::Schedule`] for the automations facade, and
//! `phoenix_scheduler_cron::cron` for the cron grammar. This module deliberately
//! does **not** reimplement cron parsing; it only provides the serializable
//! shape that the feature trait operates on.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A serializable trigger mirroring the three observed schedule kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    /// Fire once at an RFC 3339 instant.
    At {
        /// RFC 3339 instant, for example `2026-06-01T09:00:00Z`.
        at: String,
    },
    /// Fire every `seconds`, optionally anchored to an RFC 3339 instant.
    Every {
        /// Interval in seconds; must be at least one.
        seconds: i64,
        /// Optional phase anchor; `None` means the creation time is the anchor.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
    },
    /// Fire on a cron expression, optionally staggered.
    Cron {
        /// Cron expression in the existing canonical grammar (`crate::cron`).
        expression: String,
        /// Optional deterministic stagger window in seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_seconds: Option<u64>,
    },
}

impl Trigger {
    /// Builds a one-shot trigger from a UTC instant.
    pub fn at(instant: DateTime<Utc>) -> Self {
        Self::At {
            at: instant.to_rfc3339(),
        }
    }

    /// Builds an interval trigger without an explicit phase anchor.
    pub fn every(seconds: i64) -> Self {
        Self::Every {
            seconds,
            anchor: None,
        }
    }

    /// Builds an interval trigger anchored to a UTC instant.
    pub fn every_from(seconds: i64, anchor: DateTime<Utc>) -> Self {
        Self::Every {
            seconds,
            anchor: Some(anchor.to_rfc3339()),
        }
    }

    /// Builds a plain cron trigger.
    pub fn cron(expression: impl Into<String>) -> Self {
        Self::Cron {
            expression: expression.into(),
            stagger_seconds: None,
        }
    }

    /// Builds a cron trigger with a deterministic stagger window.
    pub fn cron_staggered(expression: impl Into<String>, stagger_seconds: u64) -> Self {
        Self::Cron {
            expression: expression.into(),
            stagger_seconds: Some(stagger_seconds),
        }
    }

    /// Returns the stable snake_case kind of this trigger.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::At { .. } => "at",
            Self::Every { .. } => "every",
            Self::Cron { .. } => "cron",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equiv_parser_p4_trigger_serde() {
        let staggered = Trigger::cron_staggered("0 9 * * *", 300);
        let json = serde_json::to_string(&staggered).unwrap();
        assert_eq!(serde_json::from_str::<Trigger>(&json).unwrap(), staggered);
        assert!(json.contains("\"kind\":\"cron\""));
        assert!(json.contains("\"stagger_seconds\":300"));

        let plain: Trigger =
            serde_json::from_str(r#"{"kind":"cron","expression":"0 9 * * *"}"#).unwrap();
        assert_eq!(plain, Trigger::cron("0 9 * * *"));

        let every = Trigger::every_from(
            60,
            chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
        );
        assert_eq!(
            serde_json::from_str::<Trigger>(&serde_json::to_string(&every).unwrap()).unwrap(),
            every
        );
        assert_eq!(Trigger::at(every_anchor()).kind(), "at");
    }

    fn every_anchor() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    }
}
