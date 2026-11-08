//! Injectable Slack Web API work source (plan §5.D D2 — the chat-channel
//! analog of the GitHub/GitLab adapters). No credentials, HTTP client, or
//! database are constructed here; the host supplies a [`SlackTransport`]
//! returning plain `serde_json::Value` payloads shaped like Slack Web API
//! responses (`{"ok": true, "messages": [...]}`).
//!
//! Poll model: per configured channel, `conversations.history` since the
//! channel watermark (the `oldest` cursor value). Bot-authored messages (the
//! `bot` flag or the configured bot user itself) are never work triggers.
//! A top-level message (`thread_ts` absent, or `thread_ts == ts`) is the
//! thread parent case → kind `slack_message` anchored at its own `ts`. A
//! reply row (`thread_ts != ts`) triggers a full `conversations.replies` read
//! of the parent thread → kind `slack_reply`, grouped under the parent's ts.
//! The transport owns what surfaces in history: pure thread replies a history
//! page never shows are observed whenever a reply row (or a host-merged
//! equivalent) appears in the stream.
//!
//! Mention detection is boundary-safe over Slack's `<@U123>` and
//! `<@U123|name>` token forms: `<@U1234>` is not a mention of `U123`, and
//! `<!here>`/`<!channel>` workspace pings never address the agent. Text
//! normalization replaces `<@U…>` tokens with `@display_name` (bare ids are
//! resolved through `users.info` via a per-round memoized cache) and
//! unescapes `&amp;`/`&lt;`/`&gt;`.
//!
//! Cursor `{version, channels: {id: last_ts}}` — one watermark per channel,
//! advanced to the newest observed `ts` only on a fully clean round; per-step
//! transport failures are soft (like the GitLab adapter) and keep the cursor.
//! Cross-round re-observation of the same message is harmless: trigger ids
//! are deterministic (`ids::key(&["slack", team, ts, channel])`), so intake
//! deduplicates by construction (plan §5.C C3). Trigger text is bounded to
//! the 4,000-character budget (plan D4).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::gate::Addressing;
use crate::ids;
use crate::sources::{
    ActorRef, EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey,
    Trigger, Trust, WorkSource,
};

/// Configured channels per instance; a history page is bounded per response.
const MAX_CHANNELS: usize = 64;
const MAX_BATCH: usize = 200;
const MAX_TRIGGERS: usize = 500;
const MAX_TEXT: usize = 4_000;

/// The I/O seam of the Slack adapter: every method returns a plain
/// [`Value`] shaped like the corresponding Slack Web API response
/// (`{"ok": true, ...}`). Transport error strings are deliberately not
/// propagated verbatim by the adapter — they can contain provider data.
#[async_trait::async_trait]
pub trait SlackTransport: Send + Sync {
    /// `conversations.history` — newest-first channel messages at or after
    /// the optional `oldest` watermark.
    async fn conversations_history(
        &self,
        channel: &str,
        oldest: Option<&str>,
    ) -> Result<Value, String>;
    /// `conversations.replies` — oldest-first messages of one thread
    /// (`thread_ts` included as the first row), at or after `oldest`.
    async fn conversations_replies(
        &self,
        channel: &str,
        thread_ts: &str,
        oldest: Option<&str>,
    ) -> Result<Value, String>;
    /// `conversations.info` — channel metadata (`{"ok":true,"channel":{...}}`).
    async fn conversations_info(&self, channel: &str) -> Result<Value, String>;
    /// `users.info` — user metadata for display-name resolution.
    async fn users_info(&self, user: &str) -> Result<Value, String>;
    /// `auth.test` — workspace/bot identity validation.
    async fn auth_test(&self) -> Result<Value, String>;
    /// The workspace team id this transport is bound to; part of every
    /// deterministic trigger id and the source instance id.
    fn team_id(&self) -> &str;
}

/// One observed channel (`{"id": "C123", "name": "general"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackChannelCfg {
    /// Slack channel id (`C…`); part of thread keys and trigger ids.
    #[serde(default)]
    pub id: String,
    /// Human display name (`general`), surfaced in trigger metadata only.
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackSourceCfg {
    /// The channels this instance observes. An empty list disables the source.
    #[serde(default)]
    pub channels: Vec<SlackChannelCfg>,
    /// The agent's own Slack user id (`U…`); its messages are skipped and
    /// `<@…>` mentions of it produce [`Addressing::Mention`].
    #[serde(default)]
    pub bot_user_id: String,
    /// Suggested poll cadence in seconds (clamped to 1..=3600 by the runner).
    #[serde(default = "default_poll")]
    pub poll_seconds: u64,
    /// Observe the channel's whole stream. When off, only messages that
    /// explicitly mention the bot are emitted.
    #[serde(default = "default_on")]
    pub observe_mentions: bool,
    /// Observe thread replies. When off, reply rows never trigger a thread
    /// read and no `slack_reply` triggers are produced.
    #[serde(default = "default_on")]
    pub observe_replies: bool,
    /// Users allowed to address the agent on this source (proposed policy).
    #[serde(default)]
    pub allowed_users: Vec<String>,
}
fn default_poll() -> u64 {
    30
}
fn default_on() -> bool {
    true
}
impl Default for SlackSourceCfg {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
            bot_user_id: String::new(),
            poll_seconds: default_poll(),
            observe_mentions: true,
            observe_replies: true,
            allowed_users: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SlackCursor {
    #[serde(default = "cursor_version")]
    version: u8,
    /// Per-channel watermark: the newest message `ts` observed on a clean
    /// round. Watermarks are compared numerically (`parse_ts`), never as
    /// strings, and round-trip as the transport's original `ts` text.
    #[serde(default)]
    channels: BTreeMap<String, String>,
}
fn cursor_version() -> u8 {
    1
}

pub struct SlackSource {
    cfg: SlackSourceCfg,
    transport: Arc<dyn SlackTransport>,
    policy: SourcePolicyPart,
    /// The transport's team id (`T…`), captured once; thread keys and ids
    /// are stable for the life of the instance.
    team: String,
    source_id: String,
}

impl SlackSource {
    /// Build a source over an injectable transport. The instance id is
    /// `slack-<team>` and the default policy proposes the configured bot user
    /// as a bot identity plus the configured allowed users.
    pub fn new(transport: Arc<dyn SlackTransport>, cfg: SlackSourceCfg) -> Self {
        let team = transport.team_id().to_string();
        let mut policy = SourcePolicyPart {
            allowed: cfg
                .allowed_users
                .iter()
                .map(|id| ActorRef {
                    id: id.clone(),
                    display_name: None,
                })
                .collect(),
            ..SourcePolicyPart::default()
        };
        if !cfg.bot_user_id.is_empty() && !policy.bots.iter().any(|b| b == &cfg.bot_user_id) {
            policy.bots.push(cfg.bot_user_id.clone());
        }
        let source_id = format!("slack-{team}");
        Self {
            cfg,
            transport,
            policy,
            team,
            source_id,
        }
    }

    /// Replace the default proposed policy part.
    pub fn with_policy(mut self, policy: SourcePolicyPart) -> Self {
        self.policy = policy;
        self
    }

    /// The suggested poll cadence, clamped to the runner's bounds.
    pub fn poll_interval_hint(&self) -> Option<u64> {
        Some(self.cfg.poll_seconds.clamp(1, 3600))
    }

    /// The scope row for one configured channel: the row label is the channel
    /// id (free-form per the [`ScopeRule`] contract) and visibility follows
    /// the observe switches — `observe_mentions` decides whether the
    /// channel's whole stream is observed, `observe_replies` whether threads
    /// are watched.
    pub fn channel_scope(&self, channel: &SlackChannelCfg) -> ScopeRule {
        let configured = !channel.id.trim().is_empty();
        ScopeRule {
            row: channel.id.clone(),
            observes_all: configured && self.cfg.observe_mentions,
            listened: configured && (self.cfg.observe_mentions || self.cfg.observe_replies),
        }
    }

    /// Validate the transport identity and channel configuration before
    /// polling: `auth.test` must succeed with the expected team and bot user,
    /// and every configured channel must resolve through `conversations.info`.
    /// Transport error details are deliberately not propagated (they can
    /// contain provider data), mirroring the other adapters.
    pub async fn verify(&self) -> Result<(), String> {
        let auth = self
            .transport
            .auth_test()
            .await
            .map_err(|_| "Slack auth.test failed".to_string())?;
        if !auth.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            return Err("Slack auth.test reported failure".into());
        }
        if let Some(team) = auth.get("team_id").and_then(Value::as_str) {
            if team != self.team {
                return Err("Slack auth.test team does not match the configured team".into());
            }
        }
        if !self.cfg.bot_user_id.is_empty() {
            if let Some(user) = auth.get("user_id").and_then(Value::as_str) {
                if user != self.cfg.bot_user_id {
                    return Err(
                        "Slack auth.test user does not match the configured bot user".into(),
                    );
                }
            }
        }
        for channel in &self.cfg.channels {
            let info = self
                .transport
                .conversations_info(&channel.id)
                .await
                .map_err(|_| {
                    format!("Slack conversations.info failed for channel {}", channel.id)
                })?;
            if info.get("ok").and_then(Value::as_bool) != Some(true)
                || info.pointer("/channel/id").and_then(Value::as_str) != Some(channel.id.as_str())
            {
                return Err(format!(
                    "Slack channel {} could not be verified",
                    channel.id
                ));
            }
        }
        Ok(())
    }

    /// Resolve one user's display name through `users.info`, memoized for the
    /// current poll round. Unresolvable users (transport miss, `ok:false`,
    /// empty names) fall back to their raw id — also memoized, so a failing
    /// lookup is retried at most once per round.
    async fn resolve_display_name(
        &self,
        user: &str,
        cache: &mut HashMap<String, String>,
    ) -> String {
        if user.is_empty() {
            return String::new();
        }
        if let Some(name) = cache.get(user) {
            return name.clone();
        }
        let resolved = match self.transport.users_info(user).await {
            Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                let profile = |key: &str| {
                    v.pointer(&format!("/user/profile/{key}"))
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                };
                profile("display_name")
                    .or_else(|| profile("real_name"))
                    .or_else(|| {
                        v.pointer("/user/name")
                            .and_then(Value::as_str)
                            .filter(|name| !name.is_empty())
                    })
                    .unwrap_or(user)
                    .to_string()
            }
            _ => user.to_string(),
        };
        cache.insert(user.to_string(), resolved.clone());
        resolved
    }

    /// Normalize one message's text for the trigger envelope: every
    /// `<@U…>` token becomes `@display_name` (bare ids resolved through the
    /// per-round cache first), then `&amp;`/`&lt;`/`&gt;` are unescaped.
    async fn normalized_text(&self, raw: &str, cache: &mut HashMap<String, String>) -> String {
        for id in bare_mention_ids(raw) {
            self.resolve_display_name(&id, cache).await;
        }
        render_text(raw, cache)
    }

    /// Build the trigger envelope for one Slack message. The deterministic id
    /// is `ids::key(&["slack", team, message_ts, channel])` and the thread key
    /// is `slack:<channel>:<thread_ts|ts>`.
    #[allow(clippy::too_many_arguments)]
    fn message_trigger(
        &self,
        channel: &SlackChannelCfg,
        message: &Value,
        ts: &str,
        kind: &str,
        thread_anchor: &str,
        addressed: Addressing,
        text: String,
    ) -> Trigger {
        let user = string(message, "user");
        let actor = if user.is_empty() { "unknown" } else { user };
        let actor_is_bot = actor == self.cfg.bot_user_id
            || self
                .policy
                .bots
                .iter()
                .any(|b| b.eq_ignore_ascii_case(actor));
        let mut meta = json!({
            "row": "slack",
            "channel": channel.id.as_str(),
            "channel_name": channel.name.as_str(),
            "ts": ts,
            "user": actor,
        });
        if kind == "slack_reply" {
            meta["thread_ts"] = json!(thread_anchor);
        }
        if !channel.name.is_empty() {
            meta["title"] = json!(format!("#{}", channel.name));
        }
        Trigger {
            id: ids::key(&["slack", &self.team, ts, &channel.id]),
            source_id: self.source_id.clone(),
            kind: kind.into(),
            actor: actor.into(),
            actor_is_bot,
            addressed,
            text: text.chars().take(MAX_TEXT).collect(),
            at: ts_ms(ts).unwrap_or(0),
            thread_key: ThreadKey(format!("slack:{}:{thread_anchor}", channel.id)),
            native_id: format!("{}:{ts}", channel.id),
            trust: if actor_is_bot {
                Trust::Machine
            } else {
                Trust::External
            },
            meta,
        }
    }

    async fn poll_inner(&self, cx: &PollCtx) -> Result<PollResult, String> {
        if self.cfg.channels.is_empty()
            || self.cfg.channels.iter().any(|c| c.id.trim().is_empty())
            || self.cfg.channels.len() > MAX_CHANNELS
        {
            return Err("invalid Slack channel configuration".into());
        }
        if !self.cfg.observe_mentions && !self.cfg.observe_replies {
            return Ok(PollResult::default());
        }
        let mut cursor = match cx.cursor.as_deref() {
            Some(raw) => serde_json::from_str::<SlackCursor>(raw)
                .map_err(|_| "invalid Slack cursor".to_string())?,
            None => SlackCursor {
                version: 1,
                ..SlackCursor::default()
            },
        };
        if cursor.version != 1 || cursor.channels.len() > MAX_CHANNELS {
            return Err("unsupported or oversized Slack cursor".into());
        }
        if cursor.channels.values().any(|ts| parse_ts(ts).is_none()) {
            return Err("invalid Slack cursor watermark".into());
        }
        let mut triggers = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut users: HashMap<String, String> = HashMap::new();
        let mut error: Option<String> = None;
        let mut next_watermarks = cursor.channels.clone();
        for channel in &self.cfg.channels {
            // The pre-round watermark bounds both the history read and the
            // thread reads of this round, so a reply row observed in history
            // stays inside the replies window.
            let watermark = cursor.channels.get(&channel.id).map(String::as_str);
            let history = match self
                .transport
                .conversations_history(&channel.id, watermark)
                .await
            {
                Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => v,
                _ => {
                    error.get_or_insert(format!(
                        "Slack history poll failed for channel {}",
                        channel.id
                    ));
                    continue;
                }
            };
            let Some(messages) = history.get("messages").and_then(Value::as_array) else {
                error.get_or_insert(format!(
                    "Slack history response for channel {} is malformed",
                    channel.id
                ));
                continue;
            };
            if messages.len() > MAX_BATCH {
                return Err(format!("Slack history batch exceeds {MAX_BATCH} messages"));
            }
            let mut max_ts = watermark.and_then(parse_ts);
            let mut max_raw = watermark.map(str::to_string);
            // Slack returns history newest first; emit triggers in stream
            // (oldest first) order.
            for message in messages.iter().rev() {
                let Some(ts) = message.get("ts").and_then(Value::as_str) else {
                    error.get_or_insert(format!(
                        "Slack message in channel {} is missing its ts",
                        channel.id
                    ));
                    continue;
                };
                if parse_ts(ts).is_none() {
                    error.get_or_insert(format!(
                        "Slack message in channel {} has an invalid ts",
                        channel.id
                    ));
                    continue;
                }
                // Skip decisions never hold back the watermark: a clean round
                // advances past bot chatter and filtered messages alike.
                bump_watermark(&mut max_ts, &mut max_raw, ts);
                if message.get("bot").and_then(Value::as_bool).unwrap_or(false)
                    || (!self.cfg.bot_user_id.is_empty()
                        && string(message, "user") == self.cfg.bot_user_id)
                {
                    continue;
                }
                let raw_text = string(message, "text");
                let addressed = mention_detection(raw_text, &self.cfg.bot_user_id);
                let visible = self.cfg.observe_mentions || addressed == Addressing::Mention;
                match message
                    .get("thread_ts")
                    .and_then(Value::as_str)
                    .filter(|thread| parse_ts(thread).is_some())
                {
                    // A reply row: the whole thread is read so a reply never
                    // loses its siblings. The row itself is emitted too and
                    // collapses onto the same deterministic id when the thread
                    // page also contains it.
                    Some(parent) if parent != ts => {
                        if !self.cfg.observe_replies {
                            continue;
                        }
                        if visible {
                            let text = self.normalized_text(raw_text, &mut users).await;
                            push(
                                &mut triggers,
                                &mut seen,
                                self.message_trigger(
                                    channel,
                                    message,
                                    ts,
                                    "slack_reply",
                                    parent,
                                    addressed,
                                    text,
                                ),
                            );
                        }
                        let replies = match self
                            .transport
                            .conversations_replies(&channel.id, parent, watermark)
                            .await
                        {
                            Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => v,
                            _ => {
                                error.get_or_insert(format!(
                                    "Slack thread replies poll failed for channel {}",
                                    channel.id
                                ));
                                continue;
                            }
                        };
                        let Some(reply_messages) =
                            replies.get("messages").and_then(Value::as_array)
                        else {
                            error.get_or_insert(format!(
                                "Slack thread replies response for channel {} is malformed",
                                channel.id
                            ));
                            continue;
                        };
                        if reply_messages.len() > MAX_BATCH {
                            return Err(format!(
                                "Slack thread replies batch exceeds {MAX_BATCH} messages"
                            ));
                        }
                        // conversations.replies returns messages oldest first,
                        // the parent row included; the parent is emitted from
                        // history, never from this page.
                        for reply in reply_messages {
                            let Some(reply_ts) = reply.get("ts").and_then(Value::as_str) else {
                                error.get_or_insert(format!(
                                    "Slack thread reply in channel {} is missing its ts",
                                    channel.id
                                ));
                                continue;
                            };
                            if reply_ts == parent {
                                continue;
                            }
                            if parse_ts(reply_ts).is_none() {
                                error.get_or_insert(format!(
                                    "Slack thread reply in channel {} has an invalid ts",
                                    channel.id
                                ));
                                continue;
                            }
                            bump_watermark(&mut max_ts, &mut max_raw, reply_ts);
                            let reply_text = string(reply, "text");
                            let reply_addressed =
                                mention_detection(reply_text, &self.cfg.bot_user_id);
                            if !self.cfg.observe_mentions && reply_addressed == Addressing::None {
                                continue;
                            }
                            let text = self.normalized_text(reply_text, &mut users).await;
                            push(
                                &mut triggers,
                                &mut seen,
                                self.message_trigger(
                                    channel,
                                    reply,
                                    reply_ts,
                                    "slack_reply",
                                    parent,
                                    reply_addressed,
                                    text,
                                ),
                            );
                        }
                    }
                    // Top-level message, or the thread parent itself.
                    _ => {
                        if !visible {
                            continue;
                        }
                        let text = self.normalized_text(raw_text, &mut users).await;
                        push(
                            &mut triggers,
                            &mut seen,
                            self.message_trigger(
                                channel,
                                message,
                                ts,
                                "slack_message",
                                ts,
                                addressed,
                                text,
                            ),
                        );
                    }
                }
            }
            if let Some(raw) = max_raw {
                next_watermarks.insert(channel.id.clone(), raw);
            }
        }
        if triggers.len() > MAX_TRIGGERS {
            return Err("Slack poll exceeds its output bound".into());
        }
        // A fully clean round advances every touched watermark; any soft
        // error keeps the previous cursor so the window is retried whole.
        if let Some(error) = error {
            return Ok(PollResult {
                triggers,
                next_cursor: None,
                poll_error: Some(error),
            });
        }
        cursor.channels = next_watermarks;
        Ok(PollResult {
            triggers,
            next_cursor: Some(serde_json::to_string(&cursor).map_err(|e| e.to_string())?),
            poll_error: None,
        })
    }
}

/// Boundary-safe Slack user-mention detection used for
/// [`Addressing::Mention`] (case-insensitive, mirroring the GitHub adapter's
/// `@login` rules but over Slack's token grammar).
///
/// `<@{bot_user_id}>` and `<@{bot_user_id}|name>` match only when the id
/// inside the token is exactly the bot id: the character after the matched id
/// must be `>` or `|`, so `<@U1234>` is *not* a mention of `U123`. The
/// workspace pings `<!here>` and `<!channel>` and channel links never match,
/// and an empty body or bot id never matches.
fn mention_detection(body: &str, bot_user_id: &str) -> Addressing {
    if body.is_empty() || bot_user_id.is_empty() {
        return Addressing::None;
    }
    let hay = body.to_lowercase();
    let needle = format!("<@{}", bot_user_id.to_lowercase());
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(offset) = hay[start..].find(&needle) {
        let at = start + offset;
        let end = at + needle.len();
        // The token must close (or start naming the user) right after the id.
        let closed = end < bytes.len() && (bytes[end] == b'>' || bytes[end] == b'|');
        if closed {
            return Addressing::Mention;
        }
        // Advance past the `@` (ASCII, so `at + 1` is a char boundary).
        start = at + 1;
    }
    Addressing::None
}

/// The Slack user ids referenced by bare `<@U…>` mention tokens in `raw`, in
/// first-appearance order. Tokens carrying `|name` resolve inline and need no
/// lookup; scanning is anchored on ASCII `<@`/`>` bytes, so it is
/// UTF-8-boundary safe.
fn bare_mention_ids(raw: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut search = raw;
    while let Some(at) = search.find("<@") {
        let Some(close) = search[at + 2..].find('>') else {
            break;
        };
        let inner = &search[at + 2..at + 2 + close];
        let named = match inner.split_once('|') {
            Some((_, name)) => !name.is_empty(),
            None => false,
        };
        if !named {
            let id = inner.split('|').next().unwrap_or(inner);
            if !id.is_empty() && !ids.iter().any(|known| known == id) {
                ids.push(id.to_string());
            }
        }
        search = &search[at + 2 + close + 1..];
    }
    ids
}

/// Replace every `<@U…>` token with `@name` — the inline `|name` when present,
/// otherwise the memoized display name, else the raw id — then unescape Slack
/// HTML entities. Non-mention tokens (`<#C…|…>`, `<url|label>`, `<!here>`) are
/// left untouched.
fn render_text(raw: &str, names: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut search = raw;
    while let Some(at) = search.find("<@") {
        let Some(close) = search[at + 2..].find('>') else {
            // Unterminated token: keep the remainder verbatim.
            break;
        };
        out.push_str(&search[..at]);
        let inner = &search[at + 2..at + 2 + close];
        let named = match inner.split_once('|') {
            Some((_, name)) if !name.is_empty() => Some(name),
            _ => None,
        };
        out.push('@');
        match named {
            Some(name) => out.push_str(name),
            None => {
                let id = inner.split('|').next().unwrap_or(inner);
                out.push_str(names.get(id).map(String::as_str).unwrap_or(id));
            }
        }
        search = &search[at + 2 + close + 1..];
    }
    out.push_str(search);
    unescape_entities(&out)
}

/// Unescape the HTML entities Slack embeds in message text. `&lt;`/`&gt;`
/// run before `&amp;` so an escaped escape (`&amp;lt;`) unescapes exactly once.
fn unescape_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Parse a Slack message timestamp (`"1700000000.000100"`) into
/// `(seconds, microseconds)` for exact ordering without float precision loss.
/// Fraction digits beyond microseconds are truncated; anything that is not
/// `digits[.digits]` is invalid.
fn parse_ts(ts: &str) -> Option<(u64, u32)> {
    let (secs, frac) = match ts.split_once('.') {
        Some((secs, frac)) => (secs, frac),
        None => (ts, ""),
    };
    if secs.is_empty() || !secs.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs: u64 = secs.parse().ok()?;
    let mut micros = 0u32;
    for (index, byte) in frac.bytes().take(6).enumerate() {
        micros += (byte - b'0') as u32 * 10u32.pow(5 - index as u32);
    }
    Some((secs, micros))
}

/// Convert a Slack `ts` into epoch milliseconds for [`Trigger::at`]
/// (`0` — the serde-default sentinel — only for malformed input).
fn ts_ms(ts: &str) -> Option<i64> {
    let (secs, micros) = parse_ts(ts)?;
    let secs = i64::try_from(secs).ok()?;
    secs.checked_mul(1000)?
        .checked_add(i64::from(micros / 1000))
}

/// Track the newest observed `ts` of a round, keeping the transport's
/// original `ts` text so the cursor round-trips byte-for-byte.
fn bump_watermark(max_ts: &mut Option<(u64, u32)>, max_raw: &mut Option<String>, ts: &str) {
    if let Some(parsed) = parse_ts(ts) {
        if max_ts.is_none_or(|current| parsed > current) {
            *max_ts = Some(parsed);
            *max_raw = Some(ts.to_string());
        }
    }
}

/// Read a top-level string field from a payload (empty when absent/mistyped).
fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Deduplicate within one round: history rows, the reply row itself, and the
/// thread page can all observe the same message, which carries one
/// deterministic id.
fn push(triggers: &mut Vec<Trigger>, seen: &mut BTreeSet<String>, trigger: Trigger) {
    if seen.insert(trigger.id.clone()) {
        triggers.push(trigger);
    }
}

#[async_trait::async_trait]
impl WorkSource for SlackSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        let parsed = serde_json::from_value::<SlackSourceCfg>(cfg.clone()).ok();
        let listened = parsed.as_ref().is_some_and(|c| {
            !c.channels.is_empty()
                && c.channels.iter().all(|ch| !ch.id.trim().is_empty())
                && (c.observe_mentions || c.observe_replies)
        });
        ScopeRule {
            row: "slack".into(),
            observes_all: listened && parsed.as_ref().is_some_and(|c| c.observe_mentions),
            listened,
        }
    }

    async fn poll(&self, cx: &PollCtx) -> PollResult {
        match self.poll_inner(cx).await {
            Ok(result) => result,
            Err(error) => PollResult {
                poll_error: Some(error),
                ..PollResult::default()
            },
        }
    }

    fn thread_of(&self, trigger: &Trigger) -> ThreadKey {
        trigger.thread_key.clone()
    }

    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(self.policy.clone())
    }

    fn environment(&self) -> Vec<EnvVar> {
        if self.team.trim().is_empty() {
            return Vec::new();
        }
        vec![
            EnvVar {
                key: "PHOENIX_SLACK_BOT".into(),
                value: self.cfg.bot_user_id.clone(),
                description: "Slack bot user id routing identity (not credentials).".into(),
            },
            EnvVar {
                key: "PHOENIX_SLACK_TEAM".into(),
                value: self.team.clone(),
                description: "Slack workspace team routing identity.".into(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const TEAM: &str = "T0123456";
    const BOT: &str = "U0BOT";
    const CH: &str = "C111";
    const CH2: &str = "C222";
    const TS0: &str = "1699999900.000100";
    const TS1: &str = "1700000000.000100";
    const TS2: &str = "1700000001.000200";
    const TS3: &str = "1700000002.000300";

    /// Map-backed transport: a missing key *is* the error knob, mirroring the
    /// Slack Web API shapes. `history` pages are stored newest-first and
    /// `replies` pages oldest-first, exactly like the real endpoints; the
    /// `oldest` watermark is honored with exclusive semantics (`ts > oldest`).
    struct FakeSlackTransport {
        team: String,
        auth_ok: bool,
        auth_team: String,
        auth_user: String,
        history: BTreeMap<String, Vec<Value>>,
        replies: BTreeMap<String, Vec<Value>>,
        users: BTreeMap<String, Value>,
        user_calls: Mutex<Vec<String>>,
        replies_calls: AtomicUsize,
    }
    impl Default for FakeSlackTransport {
        fn default() -> Self {
            Self {
                team: TEAM.into(),
                auth_ok: true,
                auth_team: TEAM.into(),
                auth_user: BOT.into(),
                history: BTreeMap::new(),
                replies: BTreeMap::new(),
                users: BTreeMap::new(),
                user_calls: Mutex::new(Vec::new()),
                replies_calls: AtomicUsize::new(0),
            }
        }
    }
    fn after_watermark(message: &Value, oldest: Option<&str>) -> bool {
        match oldest.and_then(parse_ts) {
            Some(watermark) => message
                .get("ts")
                .and_then(Value::as_str)
                .and_then(parse_ts)
                .is_some_and(|ts| ts > watermark),
            None => true,
        }
    }
    #[async_trait::async_trait]
    impl SlackTransport for FakeSlackTransport {
        async fn conversations_history(
            &self,
            channel: &str,
            oldest: Option<&str>,
        ) -> Result<Value, String> {
            let messages = self
                .history
                .get(channel)
                .ok_or_else(|| "history unavailable".to_string())?;
            let messages: Vec<Value> = messages
                .iter()
                .filter(|m| after_watermark(m, oldest))
                .cloned()
                .collect();
            Ok(json!({"ok": true, "messages": messages}))
        }
        async fn conversations_replies(
            &self,
            channel: &str,
            thread_ts: &str,
            oldest: Option<&str>,
        ) -> Result<Value, String> {
            self.replies_calls.fetch_add(1, Ordering::Relaxed);
            let key = format!("{channel}:{thread_ts}");
            let messages = self
                .replies
                .get(&key)
                .ok_or_else(|| "thread unavailable".to_string())?;
            let messages: Vec<Value> = messages
                .iter()
                .filter(|m| after_watermark(m, oldest))
                .cloned()
                .collect();
            Ok(json!({"ok": true, "messages": messages}))
        }
        async fn conversations_info(&self, channel: &str) -> Result<Value, String> {
            if self.history.contains_key(channel) {
                Ok(json!({"ok": true, "channel": {"id": channel, "name": "general"}}))
            } else {
                Err("channel unavailable".into())
            }
        }
        async fn users_info(&self, user: &str) -> Result<Value, String> {
            self.user_calls.lock().unwrap().push(user.to_string());
            self.users
                .get(user)
                .map(|u| json!({"ok": true, "user": u}))
                .ok_or_else(|| "user unavailable".into())
        }
        async fn auth_test(&self) -> Result<Value, String> {
            if self.auth_ok {
                Ok(json!({"ok": true, "team_id": self.auth_team, "user_id": self.auth_user}))
            } else {
                Ok(json!({"ok": false, "error": "invalid_auth"}))
            }
        }
        fn team_id(&self) -> &str {
            &self.team
        }
    }

    fn channel(id: &str) -> SlackChannelCfg {
        SlackChannelCfg {
            id: id.into(),
            name: format!("chan-{id}"),
        }
    }
    fn cfg() -> SlackSourceCfg {
        SlackSourceCfg {
            channels: vec![channel(CH)],
            bot_user_id: BOT.into(),
            ..SlackSourceCfg::default()
        }
    }
    fn source(t: FakeSlackTransport) -> SlackSource {
        SlackSource::new(Arc::new(t), cfg())
    }
    fn message(ts: &str, user: &str, text: &str) -> Value {
        json!({"ts": ts, "user": user, "text": text})
    }
    fn reply_row(ts: &str, thread_ts: &str, user: &str, text: &str) -> Value {
        json!({"ts": ts, "thread_ts": thread_ts, "user": user, "text": text})
    }

    #[tokio::test]
    async fn mention_message_is_deterministic_threaded_and_external() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![message(TS1, "U111", "<@U0BOT> please fix")],
            )]
            .into(),
            ..Default::default()
        };
        let s = source(t);
        let r = s.poll(&PollCtx::default()).await;
        assert!(r.poll_error.is_none());
        assert_eq!(r.triggers.len(), 1);
        let t = &r.triggers[0];
        assert_eq!(t.id, ids::key(&["slack", TEAM, TS1, CH]));
        assert_eq!(t.source_id, s.id());
        assert_eq!(t.kind, "slack_message");
        assert_eq!(t.addressed, Addressing::Mention);
        assert_eq!(t.thread_key, ThreadKey(format!("slack:{CH}:{TS1}")));
        assert_eq!(s.thread_of(t), t.thread_key);
        assert_eq!(t.trust, Trust::External);
        assert_eq!(t.actor, "U111");
        assert_eq!(t.native_id, format!("{CH}:{TS1}"));
        assert_eq!(t.at, ts_ms(TS1).unwrap());
        assert_eq!(t.text, "@U0BOT please fix");
    }

    #[tokio::test]
    async fn bot_self_messages_are_skipped_but_still_advance_the_watermark() {
        // Flagged bot message.
        let mut bot = message(TS1, "U999", "automated note");
        bot["bot"] = json!(true);
        let t = FakeSlackTransport {
            history: [(CH.to_string(), vec![bot, message(TS0, "U111", "hello")])].into(),
            ..Default::default()
        };
        let r = source(t).poll(&PollCtx::default()).await;
        assert_eq!(r.triggers.len(), 1, "only the human message is a trigger");
        assert_eq!(r.triggers[0].actor, "U111");
        let c: SlackCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(
            c.channels.get(CH).map(String::as_str),
            Some(TS1),
            "the bot message still advances the watermark"
        );

        // The configured bot user's own echo (no flag) is skipped too.
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![message(TS1, BOT, "echo"), message(TS0, "U111", "hello")],
            )]
            .into(),
            ..Default::default()
        };
        let r = source(t).poll(&PollCtx::default()).await;
        assert_eq!(r.triggers.len(), 1);
        assert!(r.poll_error.is_none());
    }

    #[tokio::test]
    async fn thread_replies_group_under_the_parent_thread() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![
                    reply_row(TS3, TS1, "U333", "second reply"),
                    reply_row(TS2, TS1, "U222", "first reply"),
                ],
            )]
            .into(),
            replies: [(
                format!("{CH}:{TS1}"),
                vec![
                    message(TS1, "U111", "parent"),
                    message(TS2, "U222", "first reply"),
                    message(TS3, "U333", "second reply"),
                ],
            )]
            .into(),
            ..Default::default()
        };
        let s = source(t);
        let r = s.poll(&PollCtx::default()).await;
        assert!(r.poll_error.is_none());
        assert_eq!(
            r.triggers.len(),
            2,
            "row + thread page collapse onto two ids"
        );
        assert_eq!(r.triggers[0].id, ids::key(&["slack", TEAM, TS2, CH]));
        assert_eq!(r.triggers[1].id, ids::key(&["slack", TEAM, TS3, CH]));
        for t in &r.triggers {
            assert_eq!(t.kind, "slack_reply");
            assert_eq!(t.thread_key, ThreadKey(format!("slack:{CH}:{TS1}")));
            assert_eq!(t.addressed, Addressing::None);
        }
        // The watermark covers the fetched replies, so a repoll is silent.
        let second = s
            .poll(&PollCtx {
                cursor: r.next_cursor,
            })
            .await;
        assert!(second.triggers.is_empty());
        assert!(second.poll_error.is_none());
    }

    #[tokio::test]
    async fn user_display_names_resolve_once_per_round() {
        let fake = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![
                    message(TS1, "U333", "ping <@U222> and <@U777>"),
                    message(TS0, "U111", "<@U222> <@U0BOT> one"),
                ],
            )]
            .into(),
            users: [(
                "U222".to_string(),
                json!({"id": "U222", "name": "alice", "profile": {"display_name": "Alice", "real_name": "Alice A"}}),
            )]
            .into(),
            ..Default::default()
        };
        let inner = Arc::new(fake);
        let s = SlackSource::new(inner.clone(), cfg());
        let r = s.poll(&PollCtx::default()).await;
        assert_eq!(r.triggers.len(), 2);
        assert_eq!(r.triggers[0].text, "@Alice @U0BOT one");
        assert_eq!(r.triggers[1].text, "ping @Alice and @U777");
        let calls = inner.user_calls.lock().unwrap();
        assert_eq!(
            calls.iter().filter(|u| u.as_str() == "U222").count(),
            1,
            "two mentions of U222 resolve through the memoized cache once"
        );
        assert_eq!(calls.len(), 3, "U222, the bot token, and the fallback U777");
    }

    #[tokio::test]
    async fn cursor_round_trips_and_advances_only_on_clean_rounds() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![
                    message(TS1, "U222", "<@U0BOT> help"),
                    message(TS0, "U111", "hello"),
                ],
            )]
            .into(),
            ..Default::default()
        };
        let s = source(t);
        let first = s.poll(&PollCtx::default()).await;
        assert_eq!(first.triggers.len(), 2);
        let cursor = first.next_cursor.unwrap();
        let c: SlackCursor = serde_json::from_str(&cursor).unwrap();
        assert_eq!(c.version, 1);
        assert_eq!(c.channels.get(CH).map(String::as_str), Some(TS1));
        let second = s
            .poll(&PollCtx {
                cursor: Some(cursor.clone()),
            })
            .await;
        assert!(second.triggers.is_empty(), "watermark-suppressed repoll");
        assert!(second.poll_error.is_none());
        // A broken round (history miss = error knob) keeps the cursor.
        let broken = SlackSource::new(Arc::new(FakeSlackTransport::default()), cfg());
        let r = broken
            .poll(&PollCtx {
                cursor: Some(cursor),
            })
            .await;
        assert!(r.poll_error.is_some());
        assert!(r.next_cursor.is_none());
    }

    #[tokio::test]
    async fn per_channel_failures_do_not_block_other_channels() {
        let t = FakeSlackTransport {
            history: [(CH.to_string(), vec![message(TS1, "U111", "<@U0BOT> hello")])].into(),
            ..Default::default()
        };
        let both = SlackSourceCfg {
            channels: vec![channel(CH), channel(CH2)],
            ..cfg()
        };
        let r = SlackSource::new(Arc::new(t), both)
            .poll(&PollCtx::default())
            .await;
        assert_eq!(r.triggers.len(), 1, "C111 still produced its trigger");
        assert_eq!(
            r.triggers[0].thread_key,
            ThreadKey(format!("slack:{CH}:{TS1}"))
        );
        assert!(r.poll_error.unwrap().contains(CH2), "C222 failed softly");
        assert!(r.next_cursor.is_none(), "no clean round, no advance");
    }

    #[tokio::test]
    async fn works_through_the_provider_neutral_dyn_source_contract() {
        let t = FakeSlackTransport {
            history: [(CH.to_string(), vec![message(TS1, "U111", "<@U0BOT> hello")])].into(),
            ..Default::default()
        };
        let s: Box<dyn WorkSource> = Box::new(source(t));
        assert_eq!(s.id(), format!("slack-{TEAM}"));
        assert_eq!(s.poll(&PollCtx::default()).await.triggers.len(), 1);
        assert!(s.policy_part().is_some());
        assert_eq!(s.environment().len(), 2);
        assert!(s.scope(&serde_json::to_value(cfg()).unwrap()).listened);
    }

    #[tokio::test]
    async fn trigger_text_is_bounded_on_unicode_char_boundaries() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![message(TS1, "U111", &"é".repeat(MAX_TEXT + 1))],
            )]
            .into(),
            ..Default::default()
        };
        let r = source(t).poll(&PollCtx::default()).await;
        assert_eq!(r.triggers[0].text.chars().count(), MAX_TEXT);
    }

    #[test]
    fn scope_switches_gate_observes_all_and_listening() {
        let s = source(FakeSlackTransport::default());
        let on = s.scope(&serde_json::to_value(cfg()).unwrap());
        assert_eq!(on.row, "slack");
        assert!(
            on.listened && on.observes_all,
            "chat-style scope observes all"
        );

        let mentions_off = SlackSourceCfg {
            observe_mentions: false,
            ..cfg()
        };
        let rule = s.scope(&serde_json::to_value(&mentions_off).unwrap());
        assert!(rule.listened);
        assert!(!rule.observes_all, "only addressed messages are visible");

        let both_off = SlackSourceCfg {
            observe_mentions: false,
            observe_replies: false,
            ..cfg()
        };
        assert!(!s.scope(&serde_json::to_value(&both_off).unwrap()).listened);
        assert!(
            !s.scope(&json!({"channels": "oops"})).listened,
            "invalid stored config disables the instance"
        );

        let per_channel = s.channel_scope(&channel(CH));
        assert_eq!(per_channel.row, CH);
        assert!(per_channel.listened && per_channel.observes_all);
        assert!(
            !s.channel_scope(&SlackChannelCfg {
                id: String::new(),
                name: "blank".into()
            })
            .listened
        );
    }

    #[test]
    fn mention_detection_is_boundary_safe() {
        for text in [
            "<@U123>",
            "<@U123|alice>",
            "<@u123|ALICE>",
            "hey <@U123>!",
            "x<@U123>y",
        ] {
            assert_eq!(
                mention_detection(text, "U123"),
                Addressing::Mention,
                "{text}"
            );
        }
        for text in [
            "<@U1234>",
            "<@U12>",
            "<@U123",
            "<@>",
            "<!here>",
            "<!channel>",
            "<#C123|general>",
            "",
        ] {
            assert_eq!(mention_detection(text, "U123"), Addressing::None, "{text}");
        }
        assert_eq!(mention_detection("<@U123>", ""), Addressing::None);
    }

    #[test]
    fn text_normalization_strips_mentions_and_unescapes_entities() {
        let mut names = HashMap::new();
        names.insert("U222".to_string(), "Alice".to_string());
        assert_eq!(
            render_text("a &amp; b &lt;c&gt; <@U222> <@U333|Bob>", &names),
            "a & b <c> @Alice @Bob"
        );
        assert_eq!(
            render_text("&amp;lt;", &names),
            "&lt;",
            "no double unescape"
        );
        assert_eq!(render_text("plain <@U222", &names), "plain <@U222");
        assert_eq!(
            render_text("<#C1|general> <!here>", &names),
            "<#C1|general> <!here>"
        );
        assert_eq!(
            bare_mention_ids("<@U222> <@U333|Bob> <@U222>"),
            vec!["U222".to_string()],
            "only bare tokens need a lookup; named tokens resolve inline"
        );
    }

    #[tokio::test]
    async fn invalid_cursor_is_an_explicit_error_not_a_reset() {
        for raw in [
            "bad",
            "{\"version\":2}",
            "{\"channels\":{\"C111\":\"not-a-ts\"}}",
        ] {
            let r = source(FakeSlackTransport {
                history: [(CH.to_string(), vec![message(TS1, "U111", "hello")])].into(),
                ..Default::default()
            })
            .poll(&PollCtx {
                cursor: Some(raw.into()),
            })
            .await;
            assert!(r.poll_error.is_some(), "{raw}");
            assert!(r.next_cursor.is_none());
        }
    }

    #[tokio::test]
    async fn verify_rejects_identity_and_channel_mismatches() {
        let ok = FakeSlackTransport {
            history: [(CH.to_string(), Vec::new())].into(),
            ..Default::default()
        };
        assert!(source(ok).verify().await.is_ok());
        let bad = FakeSlackTransport {
            auth_ok: false,
            ..Default::default()
        };
        assert!(source(bad)
            .verify()
            .await
            .unwrap_err()
            .contains("auth.test"));
        let user = FakeSlackTransport {
            auth_user: "UOTHER".into(),
            ..Default::default()
        };
        assert!(source(user)
            .verify()
            .await
            .unwrap_err()
            .contains("bot user"));
        let team = FakeSlackTransport {
            auth_team: "T999".into(),
            ..Default::default()
        };
        assert!(source(team).verify().await.unwrap_err().contains("team"));
        let missing = FakeSlackTransport::default();
        assert!(source(missing)
            .verify()
            .await
            .unwrap_err()
            .contains("conversations.info"));
    }

    #[test]
    fn cfg_defaults_are_stable() {
        let cfg: SlackSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, SlackSourceCfg::default());
        assert_eq!(cfg.poll_seconds, 30);
        assert!(cfg.observe_mentions && cfg.observe_replies);
        assert!(cfg.channels.is_empty());
        let channel: SlackChannelCfg =
            serde_json::from_value(json!({"id": "C1", "name": "general"})).unwrap();
        assert_eq!(channel.id, "C1");
        assert_eq!(channel.name, "general");
        let s = source(FakeSlackTransport::default());
        assert_eq!(s.poll_interval_hint(), Some(30));
        assert_eq!(s.id(), format!("slack-{TEAM}"));
    }

    #[test]
    fn environment_and_policy_are_non_secret() {
        let listed = SlackSourceCfg {
            allowed_users: vec!["U111".into()],
            ..cfg()
        };
        let s = SlackSource::new(Arc::new(FakeSlackTransport::default()), listed);
        let env = s.environment();
        assert_eq!(env.len(), 2);
        assert_eq!(env[0].key, "PHOENIX_SLACK_BOT");
        assert_eq!(env[0].value, BOT);
        assert_eq!(env[1].key, "PHOENIX_SLACK_TEAM");
        assert_eq!(env[1].value, TEAM);
        let part = s.policy_part().unwrap();
        assert!(part.bots.iter().any(|b| b.as_str() == BOT));
        assert_eq!(part.allowed[0].id, "U111");
        assert_eq!(part.allowed[0].display_name, None);

        // An unknown team exposes no routing environment at all.
        let t = FakeSlackTransport {
            team: String::new(),
            ..Default::default()
        };
        assert!(SlackSource::new(Arc::new(t), cfg())
            .environment()
            .is_empty());
    }

    #[tokio::test]
    async fn oversized_history_batches_fail_closed() {
        let messages = (0..=MAX_BATCH)
            .map(|i| message(&format!("1700000000.{i:06}"), "U111", "m"))
            .collect();
        let t = FakeSlackTransport {
            history: [(CH.to_string(), messages)].into(),
            ..Default::default()
        };
        let r = source(t).poll(&PollCtx::default()).await;
        assert!(r.poll_error.unwrap().contains("exceeds"));
        assert!(r.triggers.is_empty());
        assert!(r.next_cursor.is_none());
    }

    #[tokio::test]
    async fn messages_missing_ts_are_a_soft_error() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![json!({"user": "U111", "text": "no ts here"})],
            )]
            .into(),
            ..Default::default()
        };
        let r = source(t).poll(&PollCtx::default()).await;
        assert!(r.poll_error.is_some());
        assert!(r.next_cursor.is_none());
    }

    #[tokio::test]
    async fn unaddressed_messages_require_the_mentions_switch() {
        let t = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![
                    message(TS1, "U222", "<@U0BOT> help"),
                    message(TS0, "U111", "just chatting"),
                ],
            )]
            .into(),
            ..Default::default()
        };
        let mentions_off = SlackSourceCfg {
            observe_mentions: false,
            ..cfg()
        };
        let r = SlackSource::new(Arc::new(t), mentions_off)
            .poll(&PollCtx::default())
            .await;
        assert_eq!(r.triggers.len(), 1);
        assert_eq!(r.triggers[0].addressed, Addressing::Mention);
        // A clean round advances past the skipped chatter too.
        let c: SlackCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(c.channels.get(CH).map(String::as_str), Some(TS1));
    }

    #[tokio::test]
    async fn observe_replies_off_skips_thread_fetches() {
        let fake = FakeSlackTransport {
            history: [(
                CH.to_string(),
                vec![reply_row(TS2, TS1, "U222", "reply in thread")],
            )]
            .into(),
            replies: [(
                format!("{CH}:{TS1}"),
                vec![message(TS2, "U222", "reply in thread")],
            )]
            .into(),
            ..Default::default()
        };
        let inner = Arc::new(fake);
        let replies_off = SlackSourceCfg {
            observe_replies: false,
            ..cfg()
        };
        let s = SlackSource::new(inner.clone(), replies_off);
        let r = s.poll(&PollCtx::default()).await;
        assert!(r.triggers.is_empty());
        assert!(r.poll_error.is_none());
        assert_eq!(inner.replies_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn ids_and_threads_are_scoped_per_channel_and_team() {
        let messages = || vec![message(TS1, "U111", "<@U0BOT> hi")];
        let a = source(FakeSlackTransport {
            history: [(CH.to_string(), messages())].into(),
            ..Default::default()
        })
        .poll(&PollCtx::default())
        .await;
        let b = SlackSource::new(
            Arc::new(FakeSlackTransport {
                history: [(CH2.to_string(), messages())].into(),
                ..Default::default()
            }),
            SlackSourceCfg {
                channels: vec![channel(CH2)],
                ..cfg()
            },
        )
        .poll(&PollCtx::default())
        .await;
        assert_ne!(a.triggers[0].id, b.triggers[0].id);
        assert_ne!(a.triggers[0].thread_key, b.triggers[0].thread_key);

        let c = SlackSource::new(
            Arc::new(FakeSlackTransport {
                team: "T999".into(),
                history: [(CH.to_string(), messages())].into(),
                ..Default::default()
            }),
            cfg(),
        )
        .poll(&PollCtx::default())
        .await;
        assert_eq!(c.triggers[0].source_id, "slack-T999");
        // The deterministic id carries the team; the thread key is scoped by
        // Slack channel-id uniqueness (C ids are workspace-unique).
        assert_ne!(a.triggers[0].id, c.triggers[0].id);
        assert_eq!(a.triggers[0].thread_key, c.triggers[0].thread_key);
    }
}
