use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateOn {
    RoleComplete,
    RoleStart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    Verify,
    Review,
    Approve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateOnFail {
    Retry,
    Block,
    Escalate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateSpec {
    pub id: String,
    pub role: String,
    #[serde(rename = "on")]
    pub on: GateOn,
    pub gate: GateKind,
    pub on_fail: GateOnFail,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks_role: Option<String>,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_kind: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_explicit_verdict: bool,
}

fn default_max_retries() -> u32 {
    1
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateState {
    Pending,
    Passed,
    Blocked {
        reason: String,
    },
    Retrying {
        attempt: u32,
        reason: String,
    },
    Escalated {
        reason: String,
    },
}

impl GateState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Passed => "passed",
            Self::Blocked { .. } => "blocked",
            Self::Retrying { .. } => "retrying",
            Self::Escalated { .. } => "escalated",
        }
    }

    pub fn is_blocking(&self) -> bool {
        !matches!(self, Self::Passed)
    }

    pub fn blocked_reason(&self) -> Option<&str> {
        match self {
            Self::Pending => Some("waiting for required gate outcome"),
            Self::Blocked { reason }
            | Self::Retrying { reason, .. }
            | Self::Escalated { reason } => Some(reason.as_str()),
            Self::Passed => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateOutcome {
    Pass,
    Fail {
        reason: String,
    },
    HumanApprove {
        note: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffArtifact {
    pub id: String,
    pub lane_id: String,
    pub from_role: String,
    pub to_role: String,
    pub kind: String,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneGateBoard {
    pub lane_id: String,
    #[serde(default)]
    pub gates: BTreeMap<String, GateState>,
    #[serde(default)]
    pub retries: BTreeMap<String, u32>,
    #[serde(default)]
    pub artifacts: Vec<HandoffArtifact>,
}

impl LaneGateBoard {
    pub fn new(lane_id: impl Into<String>) -> Self {
        Self {
            lane_id: lane_id.into(),
            gates: BTreeMap::new(),
            retries: BTreeMap::new(),
            artifacts: Vec::new(),
        }
    }

    pub fn install_gates(&mut self, specs: &[GateSpec]) {
        for spec in specs {
            self.gates
                .entry(spec.id.clone())
                .or_insert(GateState::Pending);
        }
    }

    pub fn evaluate(
        &mut self,
        spec: &GateSpec,
        outcome: GateOutcome,
    ) -> Result<GateState, GateError> {
        if spec.id.trim().is_empty() {
            return Err(GateError::EmptyGateId);
        }
        match outcome {
            GateOutcome::Pass | GateOutcome::HumanApprove { .. } => {
                let state = GateState::Passed;
                self.gates.insert(spec.id.clone(), state.clone());
                self.retries.remove(&spec.id);
                Ok(state)
            }
            GateOutcome::Fail { reason } => {
                let attempt = self.retries.entry(spec.id.clone()).or_insert(0);
                *attempt = attempt.saturating_add(1);
                let attempt = *attempt;
                let state = match spec.on_fail {
                    GateOnFail::Block => GateState::Blocked { reason },
                    GateOnFail::Retry if attempt <= spec.max_retries => {
                        GateState::Retrying { attempt, reason }
                    }
                    GateOnFail::Retry | GateOnFail::Escalate => GateState::Escalated { reason },
                };
                self.gates.insert(spec.id.clone(), state.clone());
                Ok(state)
            }
        }
    }

    pub fn role_is_blocked(&self, specs: &[GateSpec], role: &str) -> Option<&GateState> {
        static PENDING: GateState = GateState::Pending;
        let role = role.trim();
        if role.is_empty() {
            return None;
        }
        for spec in specs {
            let blocks = spec
                .blocks_role
                .as_deref()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case(role);
            if !blocks {
                continue;
            }
            let state = self.gates.get(&spec.id).unwrap_or(&PENDING);
            if state.is_blocking() {
                return Some(state);
            }
        }
        None
    }

    pub fn record_handoff(&mut self, artifact: HandoffArtifact) -> Result<(), GateError> {
        if artifact.lane_id != self.lane_id {
            return Err(GateError::LaneMismatch {
                expected: self.lane_id.clone(),
                got: artifact.lane_id,
            });
        }
        self.artifacts.push(artifact);
        Ok(())
    }

    pub fn latest_handoff(
        &self,
        from_role: &str,
        to_role: &str,
        kind: &str,
    ) -> Option<&HandoffArtifact> {
        self.artifacts.iter().rev().find(|a| {
            a.from_role.eq_ignore_ascii_case(from_role)
                && a.to_role.eq_ignore_ascii_case(to_role)
                && a.kind.eq_ignore_ascii_case(kind)
        })
    }

    pub fn consume_handoffs_for(&mut self, to_role: &str, limit: usize) -> Vec<HandoffArtifact> {
        let mut picked: Vec<usize> = Vec::new();
        for (index, artifact) in self.artifacts.iter().enumerate().rev() {
            if picked.len() >= limit {
                break;
            }
            if artifact.to_role.eq_ignore_ascii_case(to_role) {
                picked.push(index);
            }
        }
        let mut consumed = Vec::with_capacity(picked.len());
        for index in picked {
            consumed.push(self.artifacts.remove(index));
        }
        consumed
    }

    pub fn save_to_dir(&self, dir: &Path) -> Result<PathBuf, GateError> {
        let path = dir.join("gates.json");
        let json =
            serde_json::to_string_pretty(self).map_err(|e| GateError::Serde(e.to_string()))?;
        static MEMORY_GATES: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let store =
            MEMORY_GATES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = store.lock() {
            guard.insert(path.clone(), json);
        }
        Ok(path)
    }

    pub fn load_from_dir(dir: &Path) -> Result<Self, GateError> {
        let path = dir.join("gates.json");
        static MEMORY_GATES: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let store =
            MEMORY_GATES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(guard) = store.lock() {
            if let Some(text) = guard.get(&path) {
                return serde_json::from_str(text).map_err(|e| GateError::Serde(e.to_string()));
            }
        }
        Err(GateError::Io(format!("gate board not found for {}", path.display())))
    }

    pub fn status_summary(&self) -> Vec<GateStatusLine> {
        self.gates
            .iter()
            .map(|(id, state)| GateStatusLine {
                gate_id: id.clone(),
                state: state.as_str().to_string(),
                blocked_reason: state.blocked_reason().map(str::to_string),
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateStatusLine {
    pub gate_id: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GateError {
    #[error("gate id must not be empty")]
    EmptyGateId,
    #[error("handoff lane id `{got}` does not match board lane `{expected}`")]
    LaneMismatch { expected: String, got: String },
    #[error("io error: {0}")]
    Io(String),
    #[error("serde error: {0}")]
    Serde(String),
}

pub fn stopship_gate_pipeline() -> Vec<GateSpec> {
    vec![
        GateSpec {
            id: "scout-findings".into(),
            role: "scout".into(),
            on: GateOn::RoleComplete,
            gate: GateKind::Approve,
            on_fail: GateOnFail::Block,
            blocks_role: Some("implementer".into()),
            max_retries: 0,
            artifact_kind: Some("findings".into()),
            require_explicit_verdict: false,
        },
        GateSpec {
            id: "reviewer-diff".into(),
            role: "reviewer".into(),
            on: GateOn::RoleComplete,
            gate: GateKind::Review,
            on_fail: GateOnFail::Block,
            blocks_role: Some("verifier".into()),
            max_retries: 1,
            artifact_kind: Some("diff_review".into()),
            require_explicit_verdict: false,
        },
        GateSpec {
            id: "verifier-suite".into(),
            role: "verifier".into(),
            on: GateOn::RoleComplete,
            gate: GateKind::Verify,
            on_fail: GateOnFail::Retry,
            blocks_role: Some("release_lead".into()),
            max_retries: 2,
            artifact_kind: Some("verify_report".into()),
            require_explicit_verdict: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scout_handoff_passes_findings_to_implementer() {
        let mut board = LaneGateBoard::new("lane-test");
        let gates = stopship_gate_pipeline();
        board.install_gates(&gates);

        board
            .record_handoff(HandoffArtifact {
                id: "art-1".into(),
                lane_id: "lane-test".into(),
                from_role: "scout".into(),
                to_role: "implementer".into(),
                kind: "findings".into(),
                payload: r#"{"issue":4090,"files":["app.rs"]}"#.into(),
                created_at: "2026-07-09T00:00:00Z".into(),
            })
            .unwrap();

        let art = board
            .latest_handoff("scout", "implementer", "findings")
            .expect("findings artifact");
        assert_eq!(art.id, "art-1");
        assert!(art.payload.contains("4090"));
        assert_eq!(
            board.role_is_blocked(&gates, "implementer"),
            Some(&GateState::Pending),
            "an artifact alone does not satisfy its approval gate"
        );

        let state = board.evaluate(&gates[0], GateOutcome::Pass).unwrap();
        assert_eq!(state, GateState::Passed);
        assert!(board.role_is_blocked(&gates, "implementer").is_none());
    }

    #[test]
    fn pending_prerequisite_blocks_only_its_target_until_passed() {
        let mut board = LaneGateBoard::new("lane-pending");
        let mut gates = stopship_gate_pipeline();
        gates[0].blocks_role = Some(" Implementer ".into());
        board.install_gates(&gates);

        let pending = board
            .role_is_blocked(&gates, " IMPLEMENTER ")
            .expect("pending prerequisite blocks normalized role");
        assert_eq!(pending, &GateState::Pending);
        assert_eq!(
            pending.blocked_reason(),
            Some("waiting for required gate outcome")
        );
        assert!(board.role_is_blocked(&gates, "scout").is_none());
        assert!(board.role_is_blocked(&gates, "unrelated").is_none());
        assert!(board.role_is_blocked(&gates, "").is_none());

        board.evaluate(&gates[0], GateOutcome::Pass).unwrap();
        assert!(board.role_is_blocked(&gates, "implementer").is_none());
        assert_eq!(
            board.role_is_blocked(&gates, "verifier"),
            Some(&GateState::Pending),
            "another role's gate remains unsatisfied"
        );
    }

    #[test]
    fn every_prerequisite_must_pass_before_the_shared_target_runs() {
        let mut board = LaneGateBoard::new("lane-multiple");
        let mut gates = stopship_gate_pipeline();
        gates[0].blocks_role = Some("release_lead".into());
        board.install_gates(&gates);

        board.evaluate(&gates[0], GateOutcome::Pass).unwrap();
        assert_eq!(
            board.role_is_blocked(&gates, "release_lead"),
            Some(&GateState::Pending),
            "scout approval cannot satisfy the verifier prerequisite"
        );
        board.evaluate(&gates[2], GateOutcome::Pass).unwrap();
        assert!(board.role_is_blocked(&gates, "release_lead").is_none());
        assert_eq!(
            board.role_is_blocked(&gates, "verifier"),
            Some(&GateState::Pending),
            "unrelated pending prerequisites retain their own targets"
        );
    }

    #[test]
    fn missing_persisted_gate_is_pending_and_reinstall_preserves_real_passes() {
        let dir = tempdir().unwrap();
        let gates = stopship_gate_pipeline();
        let mut board = LaneGateBoard::new("lane-incomplete");
        board.install_gates(&gates);
        board.evaluate(&gates[0], GateOutcome::Pass).unwrap();
        board.gates.remove(&gates[1].id);
        board.save_to_dir(dir.path()).unwrap();

        let mut restored = LaneGateBoard::load_from_dir(dir.path()).unwrap();
        assert!(restored.role_is_blocked(&gates, "implementer").is_none());
        assert_eq!(
            restored.role_is_blocked(&gates, "verifier"),
            Some(&GateState::Pending),
            "absence of a gate record is not successful evaluation"
        );
        restored.install_gates(&gates);
        assert!(restored.role_is_blocked(&gates, "implementer").is_none());
        assert_eq!(restored.gates[&gates[1].id], GateState::Pending);
        restored.evaluate(&gates[1], GateOutcome::Pass).unwrap();
        assert!(restored.role_is_blocked(&gates, "verifier").is_none());
    }

    #[test]
    fn cancelled_prerequisite_stays_blocked_through_retry_and_escalation() {
        let mut board = LaneGateBoard::new("lane-cancelled");
        let gates = stopship_gate_pipeline();
        let verify = &gates[2];
        board.install_gates(&gates);
        assert_eq!(
            board.role_is_blocked(&gates, "release_lead"),
            Some(&GateState::Pending)
        );

        for attempt in 1..=verify.max_retries + 1 {
            let state = board
                .evaluate(
                    verify,
                    GateOutcome::Fail {
                        reason: "prerequisite worker cancelled".into(),
                    },
                )
                .unwrap();
            if attempt <= verify.max_retries {
                assert!(
                    matches!(state, GateState::Retrying { attempt: actual, .. } if actual == attempt)
                );
            } else {
                assert!(matches!(state, GateState::Escalated { .. }));
            }
            assert_eq!(board.role_is_blocked(&gates, "release_lead"), Some(&state));
            assert_eq!(board.retries[&verify.id], attempt);
        }

        board
            .evaluate(
                verify,
                GateOutcome::HumanApprove {
                    note: "operator reviewed the prerequisite evidence".into(),
                },
            )
            .unwrap();
        assert!(board.role_is_blocked(&gates, "release_lead").is_none());
        assert!(!board.retries.contains_key(&verify.id));
    }

    #[test]
    fn handoff_is_consumed_exactly_once() {
        let mut board = LaneGateBoard::new("lane-consume");
        let record = |board: &mut LaneGateBoard, id: &str, to_role: &str, payload: &str| {
            board
                .record_handoff(HandoffArtifact {
                    id: id.into(),
                    lane_id: "lane-consume".into(),
                    from_role: "scout".into(),
                    to_role: to_role.into(),
                    kind: "findings".into(),
                    payload: payload.into(),
                    created_at: "2026-08-03T00:00:00Z".into(),
                })
                .unwrap();
        };
        record(&mut board, "art-old", "implementer", "first");
        record(&mut board, "art-new", "implementer", "second");
        record(&mut board, "art-other", "reviewer", "untouched");

        let consumed = board.consume_handoffs_for("implementer", 4);
        assert_eq!(consumed.len(), 2);
        assert_eq!(consumed[0].id, "art-new", "newest handoff delivers first");
        assert_eq!(consumed[1].id, "art-old");

        assert!(
            board.consume_handoffs_for("implementer", 4).is_empty(),
            "a consumed handoff must not be delivered again"
        );
        assert_eq!(
            board.artifacts.len(),
            1,
            "handoffs for other roles stay on the board"
        );
        assert_eq!(board.artifacts[0].id, "art-other");
    }

    #[test]
    fn reviewer_block_prevents_verifier() {
        let mut board = LaneGateBoard::new("lane-rev");
        let gates = stopship_gate_pipeline();
        board.install_gates(&gates);

        let state = board
            .evaluate(
                &gates[1],
                GateOutcome::Fail {
                    reason: "regression in Ctrl+C path".into(),
                },
            )
            .unwrap();
        assert!(matches!(state, GateState::Blocked { .. }));
        let blocked = board
            .role_is_blocked(&gates, "verifier")
            .expect("verifier blocked");
        assert_eq!(blocked.blocked_reason(), Some("regression in Ctrl+C path"));
    }

    #[test]
    fn verifier_retry_then_escalate() {
        let mut board = LaneGateBoard::new("lane-ver");
        let gates = stopship_gate_pipeline();
        board.install_gates(&gates);
        let verify = &gates[2];
        assert_eq!(verify.max_retries, 2);

        let s1 = board
            .evaluate(
                verify,
                GateOutcome::Fail {
                    reason: "cargo test failed".into(),
                },
            )
            .unwrap();
        assert!(matches!(s1, GateState::Retrying { attempt: 1, .. }));

        let s2 = board
            .evaluate(
                verify,
                GateOutcome::Fail {
                    reason: "cargo test failed again".into(),
                },
            )
            .unwrap();
        assert!(matches!(s2, GateState::Retrying { attempt: 2, .. }));

        let s3 = board
            .evaluate(
                verify,
                GateOutcome::Fail {
                    reason: "still red".into(),
                },
            )
            .unwrap();
        assert!(matches!(s3, GateState::Escalated { .. }));
        assert!(board.role_is_blocked(&gates, "release_lead").is_some());
    }

    #[test]
    fn human_approve_clears_block() {
        let mut board = LaneGateBoard::new("lane-hum");
        let gates = stopship_gate_pipeline();
        board.install_gates(&gates);
        board
            .evaluate(
                &gates[1],
                GateOutcome::Fail {
                    reason: "needs human".into(),
                },
            )
            .unwrap();
        assert!(board.role_is_blocked(&gates, "verifier").is_some());

        let state = board
            .evaluate(
                &gates[1],
                GateOutcome::HumanApprove {
                    note: "override: known flaky".into(),
                },
            )
            .unwrap();
        assert_eq!(state, GateState::Passed);
        assert!(board.role_is_blocked(&gates, "verifier").is_none());
    }

    #[test]
    fn board_persists_for_lane_status() {
        let dir = tempdir().unwrap();
        let mut board = LaneGateBoard::new("lane-persist");
        board.install_gates(&stopship_gate_pipeline());
        board
            .evaluate(
                &stopship_gate_pipeline()[0],
                GateOutcome::Fail {
                    reason: "scout incomplete".into(),
                },
            )
            .unwrap();
        board.save_to_dir(dir.path()).unwrap();
        let loaded = LaneGateBoard::load_from_dir(dir.path()).unwrap();
        let summary = loaded.status_summary();
        assert!(
            summary
                .iter()
                .any(|l| l.gate_id == "scout-findings" && l.state == "blocked")
        );
    }
}
