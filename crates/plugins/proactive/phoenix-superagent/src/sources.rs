//! The Source/Channel SPI for the superagent (plan §5.D D1 — the "not only
//! GitHub" unlock).
//!
//! Two contract traits and the data types that flow through them:
//!
//! * [`WorkSource`] — one configured source instance (GitHub, webhook, cron,
//!   chat, ...). It produces [`Trigger`]s from its native stream, declares the
//!   [`ScopeRule`] it operates under, maps triggers to [`ThreadKey`]s, and
//!   declares its policy part (allowed list, bot identities, admission cells)
//!   and execution environment.
//! * [`WorkChannel`] — one outbound transport. It delivers [`Outbound`]
//!   messages idempotently by receipt id and renders a [`Dest`] as a
//!   human-clickable deep link.
//!
//! Sources are plugin modules under `superagent.integrations.<id>` with their
//! own config schema, health entries, and read cursors in host KV (plan D1).
//! [`SourceCfg`] arrives as raw JSON and is validated per-source by the
//! registry; a stored config that fails validation disables that instance
//! rather than crashing the host.
//!
//! Types shared with the admission gate ([`Addressing`],
//! [`AdmissionCells`](crate::gate::AdmissionCells)) are reused from
//! [`crate::gate`] — there is one canonical definition of each. The owned
//! [`ActorRef`] here is the serde-serializable counterpart of the borrowed
//! gate view [`crate::gate::ActorRef`].
//!
//! Both traits are written with [`async_trait`](macro@async_trait::async_trait)
//! (already a crate dependency) so they are immediately dyn-compatible:
//! callers hold sources and channels as `Box<dyn WorkSource>` /
//! `Box<dyn WorkChannel>` behind the registry. The tests at the bottom pin
//! that object safety.

use crate::gate::Addressing;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A `serde` default for [`Trigger::addressed`]: a message that did not
/// address the agent at all.
///
/// [`crate::gate::Addressing`] itself has no `Default` impl (there is no
/// universally meaningful default), so this field carries an explicit default
/// function to satisfy the repo-wide serde-defaults rule.
fn default_addressing() -> Addressing {
    Addressing::None
}

/// The canonical thread identity a trigger belongs to and an outbound message
/// is delivered to.
///
/// The inner string is source-qualified and stable across restarts (e.g.
/// `"github:phoenix/phoenix#1234"`, `"feishu:om_abc/om_def"`); its exact shape
/// is decided by each source via [`WorkSource::thread_of`]. It is the join key
/// between triggers, tickets, and subscriptions, so it must never be remapped
/// after the fact.
///
/// (No thread key existed anywhere in the crate when this module was written;
/// the durable thread record remains [`crate::domain::model::Thread`].)
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct ThreadKey(
    /// The stable, source-qualified thread string.
    pub String,
);

impl ThreadKey {
    /// View the thread key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ThreadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How much the platform vouches for a text block inside a trigger
/// (plan §5.D D4 provenance tiers).
///
/// Untrusted blocks render as quoted material and cannot reference tools,
/// policy, or capabilities — the injection defense is structural, not
/// prompt-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Content authored by the team itself (repo surfaces the agent serves).
    #[default]
    Trusted,
    /// Content from anyone outside the team: external issue reporters, chat
    /// strangers, third-party comments.
    External,
    /// Machine-authored content: bots, CI, automation. Identifiable but never
    /// human.
    Machine,
    /// Quoted material from another context; rendered as a quote regardless of
    /// its original author.
    Quoted,
}

/// One incoming unit of work as produced by a [`WorkSource`].
///
/// This is the source-side envelope that flows into the admission gate
/// ([`crate::gate::admit`]) and then into assessment. It is deliberately
/// distinct from [`crate::domain::model::Trigger`], the durable domain record
/// written after intake: this type is the SPI contract, that type is the
/// storage schema.
///
/// Every field carries a serde default so existing stored records and partial
/// JSON stay readable (repo rule in `AGENTS.md`). `id` is deterministic: it is
/// derived via [`crate::ids::key`] from the source id, the kind, and the
/// native event id (e.g.
/// `crate::ids::key(&["trigger", &source_id, &kind, &native_id])`), so the
/// same native event observed twice — live event, backfill, topic poll —
/// produces one id and is deduplicated by construction (plan §5.C C3).
/// Constructors must still set `id` explicitly; the serde default is an empty
/// string only for record readability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    /// Deterministic trigger id derived via [`crate::ids::key`]; see the
    /// struct docs for the exact algebra.
    #[serde(default)]
    pub id: String,
    /// Canonical id of the source instance that produced this trigger
    /// (matches [`WorkSource::id`] and the `superagent.integrations.<id>`
    /// config key).
    #[serde(default)]
    pub source_id: String,
    /// Source-specific event kind (e.g. `"issue_comment"`, `"ci_failure"`,
    /// `"chat_message"`). Interpreted by the assessment layer, opaque to the
    /// SPI.
    #[serde(default)]
    pub kind: String,
    /// Source-local actor id behind the event (GitHub login, chat user id).
    /// Identities are never mapped across sources (plan A4).
    #[serde(default)]
    pub actor: String,
    /// Whether the source reports the actor as a bot. Bots never produce
    /// explicit admissions and never take the follow-up path (gate rule 1).
    #[serde(default)]
    pub actor_is_bot: bool,
    /// How the message addressed the agent. Defaults to
    /// [`Addressing::None`] because [`crate::gate::Addressing`] has no
    /// `Default` impl; the explicit default function keeps every field
    /// default-covered per the repo serde rule.
    #[serde(default = "default_addressing")]
    pub addressed: Addressing,
    /// The message text, trimmed to the trigger text budget (≤ 4,000 chars,
    /// plan D4). Blocks carry [`Trust`] provenance at the assessment layer.
    #[serde(default)]
    pub text: String,
    /// When the native event happened, in epoch milliseconds. `0` is only ever
    /// produced by the serde default on malformed records; real producers
    /// always set it.
    #[serde(default)]
    pub at: i64,
    /// The thread this trigger belongs to, as decided by the source
    /// ([`WorkSource::thread_of`]).
    #[serde(default)]
    pub thread_key: ThreadKey,
    /// The source's native event id (GitHub comment id, chat message id, ...).
    /// Feeds the deterministic `id` and idempotent intake.
    #[serde(default)]
    pub native_id: String,
    /// Provenance tier of the text (plan D4); defaults to [`Trust::Trusted`].
    #[serde(default)]
    pub trust: Trust,
    /// Source-specific extra fields (labels, reactions, CI metadata, ...) the
    /// assessment layer may consult. Free-form to keep the SPI stable across
    /// sources.
    #[serde(default)]
    pub meta: serde_json::Value,
}

/// Hand-written so the `addressed` field can default to
/// [`Addressing::None`] despite [`crate::gate::Addressing`] having no
/// `Default` impl; every other field uses its own `Default`.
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

/// The scope a source operates under for one validated config
/// (plan D1 `WorkSource::scope` — "→ admission-table row").
///
/// These flags feed the gate's visibility rules: a scope that does not
/// observe all messages never sees unaddressed messages
/// ([`crate::gate::GateCode::NoMention`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScopeRule {
    /// The admission-table row label this source's unaddressed traffic maps
    /// to; one of the [`crate::gate::AdmissionRow`] snake_case names
    /// (`"listed_unaddressed"`, `"unlisted_addressed"`,
    /// `"unlisted_unaddressed"`). Free-form rather than the enum so new rows
    /// do not require an SPI change; the registry validates the value against
    /// the enum when wiring the gate.
    pub row: String,
    /// Whether the source observes all messages of its stream (chat-style
    /// scopes) or only addressed ones (issue-style scopes).
    pub observes_all: bool,
    /// Whether the superagent actually listens to this source. An installed
    /// but unlistened source is configured but produces no triggers.
    pub listened: bool,
}

/// Per-source configuration as stored (`superagent.integrations.<id>`).
///
/// Deliberately opaque at the SPI level: each source validates its own schema
/// (D1). The registry validates instances; a stored config that fails
/// validation disables that instance instead of crashing the host.
pub type SourceCfg = serde_json::Value;

/// What a [`WorkSource::poll`] pass starts from: the previously stored read
/// cursor (owned via host KV, plan D1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PollCtx {
    /// The cursor returned by the previous successful poll
    /// ([`PollResult::next_cursor`]); `None` on the first poll or after a
    /// cursor reset.
    pub cursor: Option<String>,
}

/// What one [`WorkSource::poll`] pass produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PollResult {
    /// The triggers observed in this pass, in stream order.
    pub triggers: Vec<Trigger>,
    /// The cursor to persist for the next poll. `None` keeps the previous
    /// cursor (or none at all) — a source only advances its cursor on
    /// success.
    pub next_cursor: Option<String>,
    /// A soft failure: the poll could not complete. The cursor is not
    /// advanced, the triggers are ignored, and the poll is retried with the
    /// same cursor. Sources report transient failures here instead of
    /// panicking so one bad poll never kills the pass loop.
    pub poll_error: Option<String>,
}

/// An owned, serde-serializable actor reference.
///
/// The serde-owning counterpart of the borrowed view
/// [`crate::gate::ActorRef`]: the gate works over borrowed snapshots, while
/// this type crosses config and record boundaries
/// ([`SourcePolicyPart::allowed`]). Same semantics: identities are never
/// mapped across sources.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ActorRef {
    /// Stable source-local identifier (GitHub login, chat user id).
    pub id: String,
    /// Display name as presented by the source, when available.
    pub display_name: Option<String>,
}

/// The source's declared share of host policy
/// (plan D1 `policy_part` — "allowed list, bots, cells, roster sync").
///
/// Returned by [`WorkSource::policy_part`]; the host merges source parts into
/// the effective policy rather than letting sources grant themselves
/// authority (repo architecture boundary: plugins request, they do not grant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SourcePolicyPart {
    /// Senders allowed to address the agent on this source (rule 2 of the
    /// gate: listed + addressed is always explicit).
    pub allowed: Vec<ActorRef>,
    /// Source-local bot identities; bots are candidates at best, never
    /// explicit (gate rule 1).
    pub bots: Vec<String>,
    /// The source's proposed 3-cell admission table
    /// ([`crate::gate::AdmissionCells`], plan defaults inferred/ignore/ignore).
    pub cells: crate::gate::AdmissionCells,
}

/// One execution environment variable a source requires in worker sessions
/// (plan D1 `environment` — key, value, description).
///
/// Values here are source *declared* (e.g. a resolved repo name), not secrets;
/// secrets never live in config or this structure (repo rule: secrets stay in
/// the OS secret store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EnvVar {
    /// Environment variable name (e.g. `GITHUB_REPOSITORY`).
    pub key: String,
    /// The value to expose to worker sessions.
    pub value: String,
    /// One-line human explanation shown in the panel/audit surface.
    pub description: String,
}

/// The source/channel SPI: one configured source instance producing work
/// (plan §5.D D1).
///
/// Implemented per source plugin module (`superagent.integrations.<id>`).
/// Everything is synchronous except [`WorkSource::poll`] — scope, thread
/// mapping, policy, and environment are declarative and must not do IO, so
/// the registry can consult them cheaply and offline.
///
/// Uses [`async_trait`](macro@async_trait::async_trait) (a crate dependency)
/// rather than native async-in-trait so the trait is dyn-compatible today:
/// callers store `Box<dyn WorkSource>` in the registry. With native async
/// fn in trait, `poll` would return an unnameable future type and break
/// object safety.
#[async_trait::async_trait]
pub trait WorkSource: Send + Sync {
    /// The canonical id of this source instance, matching the
    /// `superagent.integrations.<id>` config key and [`Trigger::source_id`].
    fn id(&self) -> &str;

    /// The scope this source operates under for the given (registry-validated)
    /// config. Feeds the gate's visibility rules and the admission-table row.
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule;

    /// Run one bounded poll pass. `cx.cursor` carries the previously persisted
    /// read cursor (owned via host KV); the result carries the triggers plus
    /// the cursor to persist next. A source advances its cursor only on
    /// success and reports transient failures via [`PollResult::poll_error`].
    async fn poll(&self, cx: &PollCtx) -> PollResult;

    /// Map a trigger to its canonical thread. Must be stable across restarts
    /// — the thread key is the join key between triggers, tickets, and
    /// subscriptions.
    fn thread_of(&self, t: &Trigger) -> ThreadKey;

    /// This source's share of host policy (allowed list, bots, admission
    /// cells), or `None` if the source declares none and inherits the
    /// instance defaults.
    fn policy_part(&self) -> Option<SourcePolicyPart>;

    /// The execution environment variables this source wants exposed to
    /// worker sessions (key, value, human description).
    fn environment(&self) -> Vec<EnvVar>;
}

/// Why an [`Outbound`] message exists (plan §5.B reply taxonomy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// First-reply acknowledgment ("on it") so a person knows the agent took
    /// the request.
    #[default]
    Ack,
    /// The answer to a question.
    Answer,
    /// A request for human attention/decision.
    Attention,
    /// The result of finished work (PR link, report).
    Result,
    /// A proactive notice nobody explicitly asked for (subscription fan-out).
    Notice,
}

/// Where an outbound message is delivered.
///
/// Sealed to threads today; extensible with new variants (DMs, channels,
/// issue comments) without breaking callers, which must match exhaustively
/// with a catch-all or be updated deliberately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dest {
    /// Deliver to a thread, identified by its [`ThreadKey`].
    Thread(ThreadKey),
}

impl Default for Dest {
    /// The neutral destination: an empty thread key, valid only for
    /// deserialization of malformed records; real producers always set a real
    /// destination.
    fn default() -> Self {
        Self::Thread(ThreadKey::default())
    }
}

/// One outbound message a channel delivers (plan D1 `WorkChannel::send`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Outbound {
    /// Idempotency key for the send (plan §5.C C2 — "idempotent by receipt
    /// id"). Derived deterministically via [`crate::ids::receipt_key`]; a
    /// retried send with the same receipt id must not post twice.
    pub receipt_id: String,
    /// The ticket this message belongs to, when one exists (links replies to
    /// work).
    pub ticket_id: Option<String>,
    /// Where the message goes.
    pub destination: Dest,
    /// Why the message exists (drives formatting and panel classification).
    pub purpose: Purpose,
    /// The message body.
    pub text: String,
}

/// The outcome of one [`WorkChannel::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SendResult {
    /// Delivered (or deduplicated: the receipt id was already spent — that is
    /// still `Sent`, the send is idempotent).
    #[default]
    Sent,
    /// The destination no longer exists: deleted thread, closed conversation.
    /// The pending message is dropped, not retried.
    Gone,
    /// Temporarily undeliverable (rate limit, transport backoff). The message
    /// is requeued and retried.
    Waiting,
}

/// The outbound SPI: one delivery transport (plan §5.D D1).
///
/// Channels reuse `phoenix-channels` transports where one exists (Slack,
/// Discord, email) but implement this trait to join the superagent's
/// idempotent reply path.
///
/// Uses [`async_trait`](macro@async_trait::async_trait) (a crate dependency)
/// so the trait is dyn-compatible today: callers store `Box<dyn WorkChannel>`
/// in the registry; with native async fn in trait, `send` would return an
/// unnameable future type and break object safety.
#[async_trait::async_trait]
pub trait WorkChannel: Send + Sync {
    /// Deliver one message, idempotent by [`Outbound::receipt_id`]: a retried
    /// send must not post twice. Never panics on transport trouble — report
    /// [`SendResult::Gone`] or [`SendResult::Waiting`] instead.
    async fn send(&self, msg: &Outbound) -> SendResult;

    /// A human-clickable deep link for the destination, when the transport
    /// can render one (e.g. a web URL for a chat thread); `None` otherwise.
    /// A plain `String` keeps the SPI free of URL-parsing dependencies.
    fn deep_link(&self, dest: &Dest) -> Option<String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------------------------
    // Trigger serde
    // ------------------------------------------------------------------

    /// An empty JSON object deserializes to a fully-default trigger: every
    /// field is covered by a serde default (repo rule in `AGENTS.md`), the
    /// addressed field included (its explicit default function).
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

    /// A fully-populated trigger roundtrips through JSON unchanged, with the
    /// documented snake_case field names stable on the wire.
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

    /// Provenance tiers serialize as their stable snake_case names (plan D4)
    /// and refuse unknown values.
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

    // ------------------------------------------------------------------
    // ThreadKey
    // ------------------------------------------------------------------

    /// `Display` renders the raw thread string, and serde treats the key as a
    /// plain string (`transparent`), so stored records stay readable.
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

    // ------------------------------------------------------------------
    // Object safety of the two traits
    // ------------------------------------------------------------------

    /// A source that returns one fixed trigger and cursor, exercising every
    /// trait method.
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

    /// A [`FixedSource`] works through `Box<dyn WorkSource>`: the trait style
    /// chosen here (async_trait) is dyn-compatible, which is how the registry
    /// holds sources.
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

    /// A channel that always reports delivery.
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

    /// A [`FixedChannel`] works through `Box<dyn WorkChannel>`: the outbound
    /// side of the SPI is dyn-compatible too, and the default outbound fields
    /// all deserialize.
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

    /// The policy part roundtrips with serde defaults, reusing the gate's
    /// admission cells (one canonical definition).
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

    /// Poll results carry soft failures: an error poll leaves the cursor
    /// alone and yields no triggers.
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
