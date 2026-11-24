use serde::{Deserialize, Serialize};

use crate::lifecycle_jobs::{
    is_valid_at, job_request, states, storage_error, JobResult, MemoryRecord, Substrate,
    SubstrateCategory, SubstratePillar,
};

pub const PROSPECTIVE_SOURCE_KIND: &str = "prospective";

pub const PROSPECTIVE_TAG: &str = "prospective";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TriggerWhen {
    At {
        at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_secs: Option<u64>,
    },
    Cron {
        cron: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_secs: Option<u64>,
    },
    EventMatch {
        event_match: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_secs: Option<u64>,
    },
    Threshold {
        threshold: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_secs: Option<u64>,
    },
    AfterMilestone {
        after_milestone: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_interval_secs: Option<u64>,
    },
}

impl TriggerWhen {
    pub fn to_json(&self) -> JobResult<serde_json::Value> {
        serde_json::to_value(self)
            .map_err(|error| storage_error(format!("prospective: trigger serialization: {error}")))
    }

    pub fn from_json(value: &serde_json::Value) -> JobResult<Self> {
        serde_json::from_value(value.clone())
            .map_err(|error| storage_error(format!("prospective: trigger parse: {error}")))
    }
}

fn is_empty_object(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::Object(object) => object.is_empty(),
        _ => false,
    }
}

#[derive(Clone)]
pub struct ProspectiveMemory {
    substrate: Substrate,
}

impl ProspectiveMemory {
    pub fn new(substrate: Substrate) -> Self {
        ProspectiveMemory { substrate }
    }

    pub async fn intend(
        &self,
        owner: &str,
        workspace: &str,
        when: TriggerWhen,
        action: &str,
        valid_until: Option<String>,
    ) -> JobResult<String> {
        if action.trim().is_empty() {
            return Err(storage_error("prospective: the action must not be empty"));
        }
        let trigger = when.to_json()?;
        let empty_payload = match &when {
            TriggerWhen::At { at, .. } => at.trim().is_empty(),
            TriggerWhen::Cron { cron, .. } => cron.trim().is_empty(),
            TriggerWhen::EventMatch { event_match, .. } => is_empty_object(event_match),
            TriggerWhen::Threshold { threshold, .. } => is_empty_object(threshold),
            TriggerWhen::AfterMilestone {
                after_milestone, ..
            } => after_milestone.trim().is_empty(),
        };
        if empty_payload {
            return Err(storage_error(
                "prospective: the trigger must carry one of at / cron / event_match / threshold / after_milestone",
            ));
        }
        let mut req = job_request(owner, workspace, action);
        req.category = Some(SubstrateCategory::Instructions);
        req.pillar = Some(SubstratePillar::Experiential);
        req.source_kind = Some(PROSPECTIVE_SOURCE_KIND.to_string());
        req.tags = vec![PROSPECTIVE_TAG.to_string()];
        req.valid_until = valid_until;
        self.substrate
            .remember_prospective(&req, &trigger)
            .await
            .map_err(|error| storage_error(format!("prospective: intend: {error}")))
    }

    pub async fn due(&self, owner: &str, now: &str) -> JobResult<Vec<MemoryRecord>> {
        let surfaced = self
            .substrate
            .due_intentions(owner, now)
            .await
            .map_err(|error| storage_error(format!("prospective: due scan: {error}")))?;
        Ok(surfaced
            .into_iter()
            .filter(|record| is_actionable_intention(record, now))
            .collect())
    }

    pub async fn complete(&self, record_id: &str) -> JobResult<()> {
        self.substrate
            .mark_intention_done(record_id)
            .await
            .map_err(|error| storage_error(format!("prospective: complete: {error}")))
    }

    pub async fn cancel(&self, record_id: &str, at: &str) -> JobResult<bool> {
        self.substrate
            .close_record(record_id, None, at)
            .await
            .map_err(|error| storage_error(format!("prospective: cancel: {error}")))
    }

    pub async fn trigger_of(&self, record_id: &str) -> JobResult<Option<TriggerWhen>> {
        let Some(record) = self
            .substrate
            .record(record_id)
            .await
            .map_err(|error| storage_error(format!("prospective: fetch: {error}")))?
        else {
            return Ok(None);
        };
        match record.trigger_when.as_ref() {
            Some(value) => TriggerWhen::from_json(value).map(Some),
            None => Ok(None),
        }
    }
}

fn is_actionable_intention(record: &MemoryRecord, now: &str) -> bool {
    record.category == SubstrateCategory::Instructions.as_str()
        && record.state == states::ACTIVE
        && is_valid_at(
            Some(record.valid_from.as_str()),
            record.valid_until.as_deref(),
            now,
        )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;
    use serde_json::json;

    fn setup() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    #[tokio::test]
    async fn intend_writes_an_instructions_record_with_the_trigger() {
        let (substrate, mock) = setup();
        let prospective = ProspectiveMemory::new(substrate);

        let id = prospective
            .intend(
                "owner-a",
                "ws",
                TriggerWhen::EventMatch {
                    event_match: json!({"kind": "deploy.finished", "env": "prod"}),
                    cooldown_secs: None,
                    min_interval_secs: None,
                },
                "summarize the deploy and notify the channel",
                None,
            )
            .await
            .unwrap();

        let state = mock.lock();
        let record = state.find(&id).expect("intention written");
        assert_eq!(record.category, "instructions");
        assert_eq!(
            record.content,
            "summarize the deploy and notify the channel"
        );
        assert_eq!(
            state.triggers.get(&id),
            Some(&json!({"event_match": {"kind": "deploy.finished", "env": "prod"}})),
            "the trigger is stored alongside the record"
        );
    }

    #[tokio::test]
    async fn trigger_shapes_round_trip() {
        let cron = TriggerWhen::Cron {
            cron: "0 9 * * *".to_string(),
            cooldown_secs: None,
            min_interval_secs: None,
        };
        let json = cron.to_json().unwrap();
        assert_eq!(json, json!({"cron": "0 9 * * *"}));
        assert_eq!(TriggerWhen::from_json(&json).unwrap(), cron);

        let threshold = TriggerWhen::Threshold {
            threshold: json!({"metric": "error_rate", "above": 0.1}),
            cooldown_secs: None,
            min_interval_secs: None,
        };
        let json = threshold.to_json().unwrap();
        assert_eq!(TriggerWhen::from_json(&json).unwrap(), threshold);

        let at = TriggerWhen::At {
            at: "2026-11-08T12:00:00Z".to_string(),
            cooldown_secs: None,
            min_interval_secs: None,
        };
        let json = at.to_json().unwrap();
        assert_eq!(json, json!({"at": "2026-11-08T12:00:00Z"}));
        assert_eq!(TriggerWhen::from_json(&json).unwrap(), at);

        let milestone = TriggerWhen::AfterMilestone {
            after_milestone: "m1_complete".to_string(),
            cooldown_secs: None,
            min_interval_secs: None,
        };
        let json = milestone.to_json().unwrap();
        assert_eq!(json, json!({"after_milestone": "m1_complete"}));
        assert_eq!(TriggerWhen::from_json(&json).unwrap(), milestone);

        let parsed: TriggerWhen =
            serde_json::from_value(json!({"event_match": {"kind": "x"}})).unwrap();
        assert!(matches!(parsed, TriggerWhen::EventMatch { .. }));
        let parsed_at: TriggerWhen =
            serde_json::from_value(json!({"at": "2026-11-08T12:00:00Z"})).unwrap();
        assert!(matches!(parsed_at, TriggerWhen::At { .. }));
        let parsed_milestone: TriggerWhen =
            serde_json::from_value(json!({"after_milestone": "m1"})).unwrap();
        assert!(matches!(
            parsed_milestone,
            TriggerWhen::AfterMilestone { .. }
        ));
    }

    #[tokio::test]
    async fn due_applies_the_local_structural_filter() {
        let (substrate, mock) = setup();
        let prospective = ProspectiveMemory::new(substrate);
        {
            let mut state = mock.lock();
            let due_intention = state.insert(
                "int_1",
                "wake the on-call",
                Some("ops"),
                "experiential",
                "instructions",
                "2026-01-01T00:00:00+00:00",
            );
            state.due_rows.push(due_intention);
            let plain_fact = state.insert(
                "int_2",
                "a plain fact",
                Some("ops"),
                "experiential",
                "knowledge",
                "2026-01-01T00:00:00+00:00",
            );
            state.due_rows.push(plain_fact);
            let cancelled = state.insert(
                "int_3",
                "an old reminder",
                Some("ops"),
                "experiential",
                "instructions",
                "2026-01-01T00:00:00+00:00",
            );
            let cancelled = MemoryRecord {
                state: "superseded".to_string(),
                ..cancelled
            };
            state.due_rows.push(cancelled);
            let expired = state.insert(
                "int_4",
                "a lapsed intention",
                Some("ops"),
                "experiential",
                "instructions",
                "2026-01-01T00:00:00+00:00",
            );
            let expired = MemoryRecord {
                valid_until: Some("2026-01-02T00:00:00+00:00".to_string()),
                ..expired
            };
            state.due_rows.push(expired);
        }

        let due = prospective
            .due("owner-a", "2026-02-01T00:00:00+00:00")
            .await
            .unwrap();
        let ids: Vec<&str> = due.iter().map(|record| record.id.as_str()).collect();
        assert_eq!(ids, vec!["int_1"], "only the actionable intention survives");
    }

    #[tokio::test]
    async fn complete_and_cancel_take_the_documented_paths() {
        let (substrate, mock) = setup();
        let prospective = ProspectiveMemory::new(substrate);

        let id = prospective
            .intend(
                "owner-a",
                "ws",
                TriggerWhen::Cron {
                    cron: "0 9 * * *".to_string(),
                    cooldown_secs: None,
                    min_interval_secs: None,
                },
                "morning brief",
                None,
            )
            .await
            .unwrap();
        prospective.complete(&id).await.unwrap();
        {
            let state = mock.lock();
            assert!(state
                .calls
                .iter()
                .any(|call| *call == format!("intention_done:{id}")));
            assert_eq!(state.state_of(&id).as_deref(), Some("done"));
        }

        let other = prospective
            .intend(
                "owner-a",
                "ws",
                TriggerWhen::Threshold {
                    threshold: json!({"metric": "latency_p99", "above": 500}),
                    cooldown_secs: None,
                    min_interval_secs: None,
                },
                "investigate latency",
                None,
            )
            .await
            .unwrap();
        let cancelled = prospective
            .cancel(&other, "2026-02-01T00:00:00+00:00")
            .await
            .unwrap();
        assert!(cancelled);
        let state = mock.lock();
        assert_eq!(state.state_of(&other).as_deref(), Some("superseded"));
        let record = state.find(&other).unwrap();
        assert_eq!(
            record.valid_until.as_deref(),
            Some("2026-02-01T00:00:00+00:00")
        );
    }

    #[tokio::test]
    async fn empty_actions_and_triggers_are_rejected() {
        let (substrate, _mock) = setup();
        let prospective = ProspectiveMemory::new(substrate);

        let empty_action = prospective
            .intend(
                "owner-a",
                "ws",
                TriggerWhen::Cron {
                    cron: "0 9 * * *".to_string(),
                    cooldown_secs: None,
                    min_interval_secs: None,
                },
                "   ",
                None,
            )
            .await
            .unwrap_err();
        assert!(empty_action.to_string().contains("action"));

        let empty_trigger = prospective
            .intend(
                "owner-a",
                "ws",
                TriggerWhen::EventMatch {
                    event_match: json!({}),
                    cooldown_secs: None,
                    min_interval_secs: None,
                },
                "do the thing",
                None,
            )
            .await
            .unwrap_err();
        assert!(empty_trigger.to_string().contains("trigger"));
    }
}
