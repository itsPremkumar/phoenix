use crate::gate::Addressing;
use serde::{Deserialize, Serialize};
use std::fmt;

fn default_addressing() -> Addressing {
    Addressing::None
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct ThreadKey(
    pub String,
);

impl ThreadKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ThreadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    #[default]
    Trusted,
    External,
    Machine,
    Quoted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub actor_is_bot: bool,
    #[serde(default = "default_addressing")]
    pub addressed: Addressing,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub thread_key: ThreadKey,
    #[serde(default)]
    pub native_id: String,
    #[serde(default)]
    pub trust: Trust,
    #[serde(default)]
    pub meta: serde_json::Value,
}

impl Default for Trigger {
    fn default() -> Self {
        Self {
            id: String::default(),
            source_id: String::default(),
            kind: String::default(),
            actor: String::default(),
            actor_is_bot: bool::default(),
            addressed: Addressing::None,
            text: String::default(),
            at: i64::default(),
            thread_key: ThreadKey::default(),
            native_id: String::default(),
            trust: Trust::default(),
            meta: serde_json::Value::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScopeRule {
    pub row: String,
    pub observes_all: bool,
    pub listened: bool,
}

pub type SourceCfg = serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PollCtx {
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PollResult {
    pub triggers: Vec<Trigger>,
    pub next_cursor: Option<String>,
    pub poll_error: Option<String>,
}

/// Collapse a source's fallible poll into the shared `PollResult` error shape.
pub(crate) async fn poll_result(
    poll: impl std::future::Future<Output = Result<PollResult, String>>,
) -> PollResult {
    match poll.await {
        Ok(result) => result,
        Err(error) => PollResult {
            poll_error: Some(error),
            ..PollResult::default()
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ActorRef {
    pub id: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SourcePolicyPart {
    pub allowed: Vec<ActorRef>,
    pub bots: Vec<String>,
    pub cells: crate::gate::AdmissionCells,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
    pub description: String,
}

#[async_trait::async_trait]
pub trait WorkSource: Send + Sync {
    fn id(&self) -> &str;

    fn scope(&self, cfg: &SourceCfg) -> ScopeRule;

    async fn poll(&self, cx: &PollCtx) -> PollResult;

    fn thread_of(&self, t: &Trigger) -> ThreadKey;

    fn policy_part(&self) -> Option<SourcePolicyPart>;

    fn environment(&self) -> Vec<EnvVar>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    #[default]
    Ack,
    Answer,
    Attention,
    Result,
    Notice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dest {
    Thread(ThreadKey),
}

impl Default for Dest {
    fn default() -> Self {
        Self::Thread(ThreadKey::default())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Outbound {
    pub receipt_id: String,
    pub ticket_id: Option<String>,
    pub destination: Dest,
    pub purpose: Purpose,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SendResult {
    #[default]
    Sent,
    Gone,
    Waiting,
}

#[async_trait::async_trait]
pub trait WorkChannel: Send + Sync {
    async fn send(&self, msg: &Outbound) -> SendResult;

    fn deep_link(&self, dest: &Dest) -> Option<String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_deserializes_with_defaults() {
        let t: Trigger = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(t, Trigger::default());
        assert_eq!(t.id, "");
        assert_eq!(t.source_id, "");
        assert_eq!(t.kind, "");
        assert_eq!(t.actor, "");
        assert!(!t.actor_is_bot);
        assert_eq!(t.addressed, Addressing::None, "explicit addressing default");
        assert_eq!(t.text, "");
        assert_eq!(t.at, 0);
        assert_eq!(t.thread_key, ThreadKey::default());
        assert_eq!(t.native_id, "");
        assert_eq!(t.trust, Trust::Trusted, "plan D4 default provenance");
        assert!(t.meta.is_null());
    }

    #[test]
    fn trigger_roundtrips_all_fields() {
        let t = Trigger {
            id: "t0123456789".into(),
            source_id: "github-phoenix".into(),
            kind: "issue_comment".into(),
            actor: "prem".into(),
            actor_is_bot: true,
            addressed: Addressing::Mention,
            text: "@agent fix the flaky test".into(),
            at: 1_700_000_000_000,
            thread_key: ThreadKey("github:phoenix/phoenix#1234".into()),
            native_id: "comment-987".into(),
            trust: Trust::Quoted,
            meta: serde_json::json!({ "labels": ["bug"] }),
        };
        let value = serde_json::to_value(&t).unwrap();
        for name in [
            "id",
            "source_id",
            "kind",
            "actor",
            "actor_is_bot",
            "addressed",
            "text",
            "at",
            "thread_key",
            "native_id",
            "trust",
            "meta",
        ] {
            assert!(value.get(name).is_some(), "wire field `{name}` missing");
        }
        let back: Trigger = serde_json::from_value(value).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn trust_serde_is_snake_case() {
        for (tier, wire) in [
            (Trust::Trusted, "trusted"),
            (Trust::External, "external"),
            (Trust::Machine, "machine"),
            (Trust::Quoted, "quoted"),
        ] {
            assert_eq!(serde_json::to_value(tier).unwrap(), wire);
            let back: Trust = serde_json::from_value(serde_json::json!(wire)).unwrap();
            assert_eq!(back, tier);
        }
        let bad: Result<Trust, _> = serde_json::from_value(serde_json::json!("divine"));
        assert!(bad.is_err(), "unknown trust tier must be rejected");
    }

    #[test]
    fn thread_key_display_and_serde() {
        let key = ThreadKey("github:phoenix/phoenix#1234".into());
        assert_eq!(key.to_string(), "github:phoenix/phoenix#1234");
        assert_eq!(key.as_str(), "github:phoenix/phoenix#1234");
        assert_eq!(
            serde_json::to_value(&key).unwrap(),
            "github:phoenix/phoenix#1234"
        );
        let back: ThreadKey =
            serde_json::from_value(serde_json::json!("github:phoenix/phoenix#1234")).unwrap();
        assert_eq!(back, key);
    }

    struct FixedSource {
        trigger: Trigger,
    }

    #[async_trait::async_trait]
    impl WorkSource for FixedSource {
        fn id(&self) -> &str {
            "fixed"
        }

        fn scope(&self, _cfg: &SourceCfg) -> ScopeRule {
            ScopeRule {
                row: "unlisted_addressed".into(),
                observes_all: false,
                listened: true,
            }
        }

        async fn poll(&self, _cx: &PollCtx) -> PollResult {
            PollResult {
                triggers: vec![self.trigger.clone()],
                next_cursor: Some("next".into()),
                poll_error: None,
            }
        }

        fn thread_of(&self, _t: &Trigger) -> ThreadKey {
            ThreadKey("fixed:thread-1".into())
        }

        fn policy_part(&self) -> Option<SourcePolicyPart> {
            Some(SourcePolicyPart::default())
        }

        fn environment(&self) -> Vec<EnvVar> {
            Vec::new()
        }
    }

    #[tokio::test]
    async fn fake_source_works_through_dyn_work_source() {
        let source = FixedSource {
            trigger: Trigger {
                id: "t1".into(),
                source_id: "fixed".into(),
                ..Trigger::default()
            },
        };
        let boxed: Box<dyn WorkSource> = Box::new(source);
        assert_eq!(boxed.id(), "fixed");

        let result = boxed.poll(&PollCtx { cursor: None }).await;
        assert_eq!(result.triggers.len(), 1);
        assert_eq!(result.triggers[0].id, "t1");
        assert_eq!(result.next_cursor.as_deref(), Some("next"));
        assert!(result.poll_error.is_none());

        let scope = boxed.scope(&serde_json::json!({}));
        assert_eq!(scope.row, "unlisted_addressed");
        assert_eq!(
            boxed.thread_of(&result.triggers[0]),
            ThreadKey("fixed:thread-1".into())
        );
        assert!(boxed.policy_part().is_some());
        assert!(boxed.environment().is_empty());
    }

    struct FixedChannel;

    #[async_trait::async_trait]
    impl WorkChannel for FixedChannel {
        async fn send(&self, _msg: &Outbound) -> SendResult {
            SendResult::Sent
        }

        fn deep_link(&self, dest: &Dest) -> Option<String> {
            match dest {
                Dest::Thread(key) => Some(format!("https://example.test/{key}")),
            }
        }
    }

    #[tokio::test]
    async fn fake_channel_works_through_dyn_work_channel() {
        let boxed: Box<dyn WorkChannel> = Box::new(FixedChannel);
        let msg: Outbound = serde_json::from_value(serde_json::json!({
            "receipt_id": "r1",
            "destination": { "thread": "github:phoenix/phoenix#1234" },
            "purpose": "ack",
            "text": "On it.",
        }))
        .unwrap();
        assert_eq!(msg.purpose, Purpose::Ack);
        assert_eq!(msg.ticket_id, None, "missing optional field defaults");
        assert_eq!(boxed.send(&msg).await, SendResult::Sent);
        assert_eq!(
            boxed.deep_link(&Dest::Thread(ThreadKey(
                "github:phoenix/phoenix#1234".into()
            ))),
            Some("https://example.test/github:phoenix/phoenix#1234".to_string())
        );
    }

    #[test]
    fn policy_part_roundtrip_reuses_gate_cells() {
        let part: SourcePolicyPart = serde_json::from_value(serde_json::json!({
            "allowed": [{ "id": "prem", "display_name": "Prem" }],
            "bots": ["ci-bot"],
        }))
        .unwrap();
        assert_eq!(part.allowed.len(), 1);
        assert_eq!(part.allowed[0].id, "prem");
        assert_eq!(part.allowed[0].display_name.as_deref(), Some("Prem"));
        assert_eq!(part.bots, vec!["ci-bot".to_string()]);
        assert_eq!(
            part.cells,
            crate::gate::AdmissionCells::default(),
            "unspecified cells fall back to the plan defaults"
        );

        let full = serde_json::to_value(&part).unwrap();
        let back: SourcePolicyPart = serde_json::from_value(full).unwrap();
        assert_eq!(back, part);
    }

    #[test]
    fn poll_result_default_is_empty_and_error_is_explicit() {
        let result = PollResult::default();
        assert!(result.triggers.is_empty());
        assert!(result.next_cursor.is_none());
        assert!(result.poll_error.is_none());

        let errored: PollResult = serde_json::from_value(serde_json::json!({
            "poll_error": "rate limited",
        }))
        .unwrap();
        assert!(errored.triggers.is_empty());
        assert_eq!(errored.poll_error.as_deref(), Some("rate limited"));
    }
}
