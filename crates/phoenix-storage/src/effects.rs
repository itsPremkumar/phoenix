//! Recovered backend-neutral contracts; no database implementation.

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectStatus {
    Pending,
    Accounted,
    Unknown,
    Reconciled,
}

impl EffectStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            EffectStatus::Pending => "pending",
            EffectStatus::Accounted => "accounted",
            EffectStatus::Unknown => "unknown",
            EffectStatus::Reconciled => "reconciled",
        }
    }
    pub fn parse(raw: &str) -> Option<EffectStatus> {
        match raw {
            "pending" => Some(EffectStatus::Pending),
            "accounted" => Some(EffectStatus::Accounted),
            "unknown" => Some(EffectStatus::Unknown),
            "reconciled" => Some(EffectStatus::Reconciled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectVerdict {
    Ok,
    Failed,
    Unknown,
}

impl EffectVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            EffectVerdict::Ok => "ok",
            EffectVerdict::Failed => "failed",
            EffectVerdict::Unknown => "unknown",
        }
    }
    pub fn parse(raw: &str) -> Option<EffectVerdict> {
        match raw.trim() {
            "ok" => Some(EffectVerdict::Ok),
            "failed" => Some(EffectVerdict::Failed),
            "unknown" => Some(EffectVerdict::Unknown),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideEffect {
    pub id: String,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub call_id: Option<String>,
    pub tool: String,
    pub level: String,
    pub status: String,
    pub verdict: Option<String>,
    pub verdict_note: Option<String>,
    pub payload_digest: String,
    pub created_at: String,
    pub accounted_at: Option<String>,
    pub reconciled_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectSummary {
    pub by_status: Vec<(String, i64)>,
    pub by_level: Vec<(String, i64)>,
    pub unaccounted: i64,
    pub oldest_unaccounted_seconds: Option<i64>,
}

pub fn payload_digest(tool: &str, arguments: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(tool.as_bytes());
    hasher.update(b"\n");
    hasher.update(arguments.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
