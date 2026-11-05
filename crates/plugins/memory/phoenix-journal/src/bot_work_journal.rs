//! Owner-scoped bot work journals and the cross-roster blocker roll-up.
//!
//! Journal snapshots live in Phoenix's SurrealDB capability ledger. Every append
//! updates the compact read model and appends an immutable ledger event in the
//! same storage operation; entries are never edited or deleted in place.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixTool, PhoenixToolContext};
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use phoenix_storage_surrealdb::{BotRepository, BotRow};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock};

const COLLECTION: &str = "bot_work_journal";
const MAX_ENTRY_CHARS: usize = 2_000;
const MAX_EVIDENCE_ITEMS: usize = 100;
const MAX_JOURNAL_ENTRIES: usize = 500;
const MAX_OPEN_BLOCKERS: usize = 2_000;
const MAX_JOURNALS_SCAN: usize = 500;

static SECRET_PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)(-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:sk|pk|rk|ghp|gho|ghs|ghu|xox[baprs])[-_][A-Za-z0-9_-]{8,}|AKIA[0-9A-Z]{16}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}|(?:api[_-]?key|apikey|secret|token|passwd|password)\s*[:=]\s*\S+)"
    )
    .expect("the static journal secret pattern is valid")
});

static PRIVATE_REASONING_PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?im)(^\s*(?:chain of thought|cot|hidden reasoning|internal reasoning)\s*:|<thinking>|^\s*let me think (?:step by step|this through))",
    )
    .expect("the static journal reasoning pattern is valid")
});

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalArguments {
    action: String,
    #[serde(default)]
    bot: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    tried: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    evidence: Vec<String>,
    #[serde(default)]
    blocker: Option<String>,
    #[serde(default)]
    completed: Option<String>,
    #[serde(default)]
    next_step: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    offset: Option<usize>,
}

pub struct BotWorkJournalTool {
    ledger: Option<Arc<dyn CapabilityLedger>>,
    bots: Option<Arc<dyn BotRepository>>,
}

impl BotWorkJournalTool {
    pub fn new(
        ledger: Option<Arc<dyn CapabilityLedger>>,
        bots: Option<Arc<dyn BotRepository>>,
    ) -> Self {
        Self { ledger, bots }
    }
}

#[async_trait]
impl PhoenixTool for BotWorkJournalTool {
    fn plugin_id(&self) -> &str {
        "phoenix.agents.work_journal"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "bot_work_journal",
            "Append or read factual bot work records, or list unresolved blockers across this owner's bot roster. Never store credentials or hidden reasoning. A matching completion closes an open blocker automatically.",
            json!({
                "type":"object",
                "additionalProperties":false,
                "properties":{
                    "action":{"type":"string","enum":["append","read","waiting_on"]},
                    "bot":{"type":"string","minLength":1,"maxLength":128},
                    "title":{"type":"string","minLength":1,"maxLength":2000},
                    "tried":{"type":"string","maxLength":2000},
                    "outcome":{"type":"string","maxLength":2000},
                    "evidence":{"type":"array","maxItems":100,"items":{"type":"string","maxLength":2000}},
                    "blocker":{"type":"string","maxLength":2000},
                    "completed":{"type":"string","maxLength":2000},
                    "next_step":{"type":"string","maxLength":2000},
                    "limit":{"type":"integer","minimum":1,"maximum":100},
                    "offset":{"type":"integer","minimum":0}
                },
                "required":["action"]
            }),
            RiskLevel::Mutating,
        )
        .with_categories(&["agents", "workforce", "journaling"])
        .with_idempotent(true)
        .with_timeout_ms(30_000)
        .with_max_output_bytes(1024 * 1024)
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        ToolOutput::error("bot_work_journal requires authenticated Phoenix invocation context")
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(owner_id) = context
            .owner_id
            .as_deref()
            .filter(|owner| !owner.trim().is_empty())
        else {
            return ToolOutput::error("bot journal access requires an authenticated owner");
        };
        let Some(ledger) = self.ledger.as_ref() else {
            return ToolOutput::error(
                "bot journals require the durable SurrealDB capability ledger",
            );
        };
        let Some(bots) = self.bots.as_ref() else {
            return ToolOutput::error("bot journals require the owner-scoped bot repository");
        };
        let arguments: JournalArguments = match serde_json::from_value(arguments.clone()) {
            Ok(value) => value,
            Err(error) => {
                return ToolOutput::error(format!("journal arguments are invalid: {error}"))
            }
        };
        let ledger = ledger.scoped_to(owner_id);
        let bots = bots.scoped_to(owner_id);

        let result = match arguments.action.as_str() {
            "append" => {
                let Some(name) = arguments
                    .bot
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                else {
                    return ToolOutput::error("append requires a bot name");
                };
                let bot = match bots.get_bot_by_name(name).await {
                    Ok(Some(bot)) if bot.archived_at.is_none() => bot,
                    Ok(Some(_)) => {
                        return ToolOutput::error(
                            "an archived bot cannot receive new journal entries",
                        )
                    }
                    Ok(None) => {
                        return ToolOutput::error("the bot profile was not found for this owner")
                    }
                    Err(error) => {
                        return ToolOutput::error(format!(
                            "could not validate bot profile: {error}"
                        ))
                    }
                };
                append_entry(&ledger, &bot, &arguments, context).await
            }
            "read" => {
                let Some(name) = arguments
                    .bot
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                else {
                    return ToolOutput::error("read requires a bot name");
                };
                let bot = match bots.get_bot_by_name(name).await {
                    Ok(Some(bot)) => bot,
                    Ok(None) => {
                        return ToolOutput::error("the bot profile was not found for this owner")
                    }
                    Err(error) => {
                        return ToolOutput::error(format!(
                            "could not validate bot profile: {error}"
                        ))
                    }
                };
                read_journal(&ledger, &bot, arguments.limit.unwrap_or(20)).await
            }
            "waiting_on" => {
                waiting_on_you(
                    &ledger,
                    arguments.offset.unwrap_or(0),
                    arguments.limit.unwrap_or(100),
                )
                .await
            }
            _ => return ToolOutput::error("action must be append, read, or waiting_on"),
        };

        match result {
            Ok(value) => ToolOutput::ok(value.to_string()).with_structured(value),
            Err(error) => ToolOutput::error(format!("bot journal operation failed: {error}")),
        }
    }
}

async fn append_entry(
    ledger: &Arc<dyn CapabilityLedger>,
    bot: &BotRow,
    arguments: &JournalArguments,
    context: &PhoenixToolContext,
) -> Result<Value, PhoenixError> {
    let title = arguments.title.as_deref().unwrap_or_default().trim();
    if title.is_empty() {
        return Err(PhoenixError::Invalid(
            "journal entry requires a title".into(),
        ));
    }
    if arguments.evidence.len() > MAX_EVIDENCE_ITEMS {
        return Err(PhoenixError::Invalid(
            "journal evidence is limited to 100 items".into(),
        ));
    }
    let tried = clean_field(arguments.tried.as_deref());
    let outcome = clean_field(arguments.outcome.as_deref());
    let blocker = clean_field(arguments.blocker.as_deref());
    let completed = clean_field(arguments.completed.as_deref());
    let next_step = clean_field(arguments.next_step.as_deref());
    let evidence: Vec<String> = arguments
        .evidence
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    let content = std::iter::once(title.to_owned())
        .chain([
            tried.clone(),
            outcome.clone(),
            blocker.clone(),
            completed.clone(),
            next_step.clone(),
        ])
        .chain(evidence.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n");
    if content.chars().count() > MAX_ENTRY_CHARS {
        return Err(PhoenixError::Invalid(format!(
            "journal entry exceeds {MAX_ENTRY_CHARS} characters"
        )));
    }
    if SECRET_PATTERN.is_match(&content) {
        return Err(PhoenixError::Invalid(
            "journal entry refused because it contains credential-shaped content".into(),
        ));
    }
    if PRIVATE_REASONING_PATTERN.is_match(&content) {
        return Err(PhoenixError::Invalid(
            "journal entry refused because it contains private reasoning".into(),
        ));
    }
    let Some(call_id) = context.call_id.as_deref().filter(|call| !call.is_empty()) else {
        return Err(PhoenixError::Invalid(
            "append requires a provider call id for safe idempotency".into(),
        ));
    };
    if context.run_id.is_none() && context.thread_id.is_none() {
        return Err(PhoenixError::Invalid(
            "append requires a trusted thread or run identity for safe idempotency".into(),
        ));
    }

    let now = Utc::now();
    let state = if !blocker.is_empty() {
        "blocked"
    } else if !completed.is_empty() || !outcome.is_empty() {
        "done"
    } else {
        "noted"
    };
    let run_id = context
        .run_id
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let thread_id = context
        .thread_id
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    let event_id = stable_entry_id(&bot.id, &thread_id, &run_id, call_id);
    let payload = serde_json::to_vec(&(
        &bot.id, title, &tried, &outcome, &evidence, &blocker, &completed, &next_step,
    ))?;
    let payload_digest = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(payload))
    };
    let entry = json!({
        "id": event_id,
        "payload_digest": payload_digest,
        "bot_id": bot.id,
        "bot": bot.name,
        "day": now.format("%Y-%m-%d").to_string(),
        "at": now.to_rfc3339(),
        "title": title,
        "tried": tried,
        "outcome": outcome,
        "evidence": evidence,
        "blocker": blocker,
        "completed": completed,
        "next_step": next_step,
        "state": state
    });

    let record_id = journal_record_id(&bot.id);
    for _ in 0..4 {
        let current = ledger.get(COLLECTION, &record_id).await?;
        let (version, mut body) = match current {
            Some(record) => (record.version, record.body),
            None => (
                0,
                json!({"bot_id":bot.id,"bot":bot.name,"entries":[],"blockers":[]}),
            ),
        };
        let mut entries = body
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(existing) = entries
            .iter()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(event_id.as_str()))
        {
            if existing.get("payload_digest").and_then(Value::as_str)
                == Some(payload_digest.as_str())
            {
                return Ok(json!({"recorded":true,"idempotent":true,"entry":existing}));
            }
            return Err(PhoenixError::Conflict(
                "provider call id was already used for a different journal entry".into(),
            ));
        }
        let mut blockers = body
            .get("blockers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        apply_blocker_lifecycle(&mut blockers, &entry, &now);
        // The record is a compact projection of currently open blockers. The
        // append-only ledger event below retains closures and their evidence.
        let blocker_transition = blockers.clone();
        blockers.retain(|item| item.get("closed_at").is_none_or(Value::is_null));
        let open_count = blockers.len();
        if open_count > MAX_OPEN_BLOCKERS {
            return Err(PhoenixError::Invalid(
                "the journal has reached its open-blocker capacity; resolve a blocker before adding another".into(),
            ));
        }
        entries.push(entry.clone());
        if entries.len() > MAX_JOURNAL_ENTRIES {
            entries.drain(..entries.len() - MAX_JOURNAL_ENTRIES);
        }
        body["entries"] = json!(entries);
        body["blockers"] = json!(blockers);
        body["bot_id"] = json!(bot.id);
        body["bot"] = json!(bot.name);
        let event_body = json!({
            "entry":entry,
            "blocker_transition":blocker_transition,
            "blockers_open":open_count
        });
        match ledger
            .put_and_append_event(
                COLLECTION,
                &record_id,
                "active",
                body,
                Some(version),
                "work_journal_entry_appended",
                event_body,
            )
            .await
        {
            Ok((_, _)) => {
                return Ok(json!({"recorded":true,"idempotent":false,"entry":entry,"state":state}))
            }
            Err(PhoenixError::Conflict(_)) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(PhoenixError::Conflict(
        "journal changed repeatedly while recording; retry the tool call".into(),
    ))
}

async fn read_journal(
    ledger: &Arc<dyn CapabilityLedger>,
    bot: &BotRow,
    requested_limit: usize,
) -> Result<Value, PhoenixError> {
    let limit = requested_limit.clamp(1, 100);
    let Some(record) = ledger.get(COLLECTION, &journal_record_id(&bot.id)).await? else {
        return Ok(json!({"bot":bot.name,"enabled":false,"entries":[],"blockers_open":0}));
    };
    let mut entries = record
        .body
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    entries.sort_by(|left, right| {
        right
            .get("at")
            .and_then(Value::as_str)
            .cmp(&left.get("at").and_then(Value::as_str))
    });
    entries.truncate(limit);
    let blockers = record
        .body
        .get("blockers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let open_count = blockers
        .iter()
        .filter(|item| item.get("closed_at").is_none_or(Value::is_null))
        .count();
    Ok(json!({"bot":bot.name,"enabled":true,"entries":entries,"blockers_open":open_count}))
}

async fn waiting_on_you(
    ledger: &Arc<dyn CapabilityLedger>,
    offset: usize,
    requested_limit: usize,
) -> Result<Value, PhoenixError> {
    // Journal records are the discovery index, so blockers remain visible after a
    // profile is archived or removed from the current roster.
    let journals = ledger.list(COLLECTION, None, MAX_JOURNALS_SCAN).await?;
    let now = Utc::now();
    let mut rows = Vec::new();
    for record in &journals {
        if let Some(blockers) = record.body.get("blockers").and_then(Value::as_array) {
            for blocker in blockers
                .iter()
                .filter(|item| item.get("closed_at").is_none_or(Value::is_null))
            {
                let opened_at = blocker
                    .get("opened_at")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let days_waiting = DateTime::parse_from_rfc3339(opened_at)
                    .map(|opened| {
                        (now.signed_duration_since(opened.with_timezone(&Utc))
                            .num_days())
                        .max(0)
                    })
                    .unwrap_or(0);
                rows.push(json!({
                    "bot":blocker.get("bot").and_then(Value::as_str).or_else(|| record.body.get("bot").and_then(Value::as_str)).unwrap_or("unknown"),
                    "bot_id":record.body.get("bot_id").cloned().unwrap_or(Value::Null),
                    "needs":blocker.get("title").and_then(Value::as_str).unwrap_or_default(),
                    "days_waiting":days_waiting,
                    "opened_at":opened_at,
                    "opened_day":blocker.get("opened_day").cloned().unwrap_or(Value::Null)
                }));
            }
        }
    }
    rows.sort_by(|left, right| {
        right
            .get("days_waiting")
            .and_then(Value::as_i64)
            .cmp(&left.get("days_waiting").and_then(Value::as_i64))
            .then_with(|| {
                left.get("bot")
                    .and_then(Value::as_str)
                    .cmp(&right.get("bot").and_then(Value::as_str))
            })
            .then_with(|| {
                left.get("needs")
                    .and_then(Value::as_str)
                    .cmp(&right.get("needs").and_then(Value::as_str))
            })
    });
    let total = rows.len();
    let offset = offset.min(total);
    let limit = requested_limit.clamp(1, 100);
    let page = rows
        .iter()
        .skip(offset)
        .take(limit)
        .cloned()
        .collect::<Vec<_>>();
    let summary = if rows.is_empty() {
        "Nothing is waiting on you — no open blockers across the roster.".to_owned()
    } else {
        let parts = rows
            .iter()
            .take(10)
            .map(|row| {
                format!(
                    "{}: {}",
                    row.get("bot").and_then(Value::as_str).unwrap_or("unknown"),
                    row.get("needs")
                        .and_then(Value::as_str)
                        .unwrap_or("unspecified blocker")
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        if total > 10 {
            format!("{total} waiting on you — {parts} (+{} more)", total - 10)
        } else {
            format!("{total} waiting on you — {parts}")
        }
    };
    Ok(json!({
        "summary":summary,
        "total":total,
        "offset":offset,
        "limit":limit,
        "next_offset":(offset + page.len() < total).then_some(offset + page.len()),
        "items":page,
        "scan_truncated":journals.len() == MAX_JOURNALS_SCAN,
        "journal_records_scanned":journals.len()
    }))
}

fn apply_blocker_lifecycle(blockers: &mut Vec<Value>, entry: &Value, now: &DateTime<Utc>) {
    let blocker = entry
        .get("blocker")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !blocker.is_empty()
        && !blockers.iter().any(|item| {
            item.get("closed_at").is_none_or(Value::is_null)
                && item
                    .get("title")
                    .and_then(Value::as_str)
                    .is_some_and(|title| title.eq_ignore_ascii_case(blocker))
        })
    {
        blockers.push(json!({
            "bot":entry.get("bot"),
            "title":blocker,
            "opened_at":entry.get("at"),
            "opened_day":entry.get("day"),
            "closed_at":Value::Null
        }));
    }
    let completed = entry
        .get("completed")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let outcome = entry
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let outcome_terms = content_terms(outcome);
    for item in blockers
        .iter_mut()
        .filter(|item| item.get("closed_at").is_none_or(Value::is_null))
    {
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let exact_completion =
            !completed.trim().is_empty() && title.trim().eq_ignore_ascii_case(completed.trim());
        let blocker_terms = content_terms(title);
        let outcome_closes = entry.get("state").and_then(Value::as_str) == Some("done")
            && !blocker_terms.is_empty()
            && !outcome_terms.is_empty()
            && blocker_terms
                .iter()
                .all(|term| outcome_terms.contains(term));
        if exact_completion || outcome_closes {
            item["closed_at"] = json!(now.to_rfc3339());
        }
    }
}

fn content_terms(text: &str) -> std::collections::HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "was", "were", "not", "but", "its", "has",
        "have", "had", "can", "cannot", "will", "from", "into", "when", "then", "than", "them",
        "they", "you", "your", "our", "out", "get", "got", "did", "does", "all", "any", "one",
        "two",
    ];
    text.to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|term| term.len() > 2 && !STOP.contains(term))
        .map(str::to_owned)
        .collect()
}

fn clean_field(value: Option<&str>) -> String {
    value.unwrap_or_default().trim().to_owned()
}

fn journal_record_id(bot_id: &str) -> String {
    use sha2::Digest;
    format!(
        "journal_{}",
        hex::encode(sha2::Sha256::digest(bot_id.as_bytes()))
    )
}

fn stable_entry_id(bot_id: &str, thread_id: &str, run_id: &str, call_id: &str) -> String {
    use sha2::Digest;
    let scope = format!("{bot_id}\0{thread_id}\0{run_id}\0{call_id}");
    format!(
        "entry_{}",
        hex::encode(sha2::Sha256::digest(scope.as_bytes()))
    )
}

#[cfg(test)]
mod tests {
    use super::{
        apply_blocker_lifecycle, content_terms, stable_entry_id, PRIVATE_REASONING_PATTERN,
        SECRET_PATTERN,
    };
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn journal_policy_rejects_credentials_and_hidden_reasoning() {
        assert!(SECRET_PATTERN.is_match("token=abcd1234"));
        assert!(PRIVATE_REASONING_PATTERN.is_match("chain of thought: private"));
        assert!(!SECRET_PATTERN.is_match("token was refreshed"));
    }

    #[test]
    fn blocker_closes_on_exact_completion_or_evidenced_outcome() {
        let now = Utc::now();
        let mut blockers = vec![
            json!({"bot":"coder","title":"publish the release","opened_at":now.to_rfc3339(),"opened_day":"2026-10-29","closed_at":null}),
        ];
        apply_blocker_lifecycle(
            &mut blockers,
            &json!({"completed":"publish the release","state":"done"}),
            &now,
        );
        assert!(!blockers[0]["closed_at"].is_null());

        let mut blockers = vec![
            json!({"bot":"coder","title":"publish the release","opened_at":now.to_rfc3339(),"opened_day":"2026-10-29","closed_at":null}),
        ];
        apply_blocker_lifecycle(
            &mut blockers,
            &json!({"outcome":"published the release","state":"done"}),
            &now,
        );
        assert!(!blockers[0]["closed_at"].is_null());
    }

    #[test]
    fn journal_entry_ids_are_stable_and_terms_drop_common_words() {
        assert_eq!(
            stable_entry_id("bot", "thread", "run", "call"),
            stable_entry_id("bot", "thread", "run", "call")
        );
        assert_ne!(
            stable_entry_id("bot", "thread", "run", "call"),
            stable_entry_id("other", "thread", "run", "call")
        );
        assert_ne!(
            stable_entry_id("bot", "thread", "run", "call"),
            stable_entry_id("bot", "other-thread", "run", "call")
        );
        let terms = content_terms("publish the release");
        assert!(terms.contains("publish"));
        assert!(terms.contains("release"));
        assert_eq!(terms.len(), 2);
    }
}
