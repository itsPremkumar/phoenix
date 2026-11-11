//! The stateful-agent layer as the model sees it.
//!
//! The layer gives the agent three things it does not otherwise have:
//!
//! * **Its own memory blocks.** A block is a named piece of text the agent may
//!   rewrite. The read-only blocks are the operator's, and the agent cannot write
//!   them however the request is phrased.
//! * **A searchable transcript.** Every message the agent ever sent or received,
//!   findable by what was said.
//! * **A catalogue of subagents.** The focused workers it can call.
//!
//! The tools live here rather than in the tool registry because they need the
//! layer's store, and the layer's store is opened by the host, not by the
//! registry. The same pattern the clarification tool uses.
//!
//! # The write path
//!
//! `memory_block_write` writes as [`Actor::Agent`]. That is the whole point: the
//! agent's writes are bounded by the block's limit and stopped by the block's
//! read-only flag, and the operator's writes go through the operator's own
//! surface. The tool is not a way around the operator's rules, and it is not
//! meant to be.

use phoenix_core::{RiskLevel, ToolCall, ToolOutput, ToolSpec};
use serde_json::{json, Value};

use phoenix_memory::letta::{Actor, LettaService, SearchMode, SearchQuery};

/// The tool that reads a memory block.
pub const BLOCK_READ_TOOL: &str = "memory_block_read";

/// The tool that writes a memory block.
pub const BLOCK_WRITE_TOOL: &str = "memory_block_write";

/// The tool that searches the transcript.
pub const MESSAGE_SEARCH_TOOL: &str = "message_search";

/// The names of the tools the layer contributes.
pub const LETTA_TOOLS: &[&str] = &[BLOCK_READ_TOOL, BLOCK_WRITE_TOOL, MESSAGE_SEARCH_TOOL];

/// Whether a call name is one of the layer's tools.
pub fn is_letta_tool(name: &str) -> bool {
    LETTA_TOOLS.contains(&name)
}

/// The tool specifications the layer contributes.
///
/// The tools are advertised only when the layer is enabled, because a tool the
/// model cannot use is a tool the model will try to use.
pub fn tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            BLOCK_READ_TOOL,
            "Read one of your memory blocks. A memory block is a named piece of text you keep: your identity, what you know about the person you work for, or a durable fact about the project. Read a block before you write it, and read one when you need to know what you already know.",
            json!({"type":"object","properties":{"label":{"type":"string","maxLength":200,"description":"The block's name, such as `persona` or `human`."}},"required":["label"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(5_000)
        .with_max_output_bytes(16 * 1024)
        .with_categories(&["memory"])
        .with_idempotent(true),
        ToolSpec::new(
            BLOCK_WRITE_TOOL,
            "Write one of your memory blocks. Use it when you learn something durable about the person, the project or your own way of working. Write only what will still be true next week, and say why in one line. A read-only block refuses your write, and a block over its limit refuses it too, so keep the text short.",
            json!({"type":"object","properties":{"label":{"type":"string","maxLength":200,"description":"The block's name."},"value":{"type":"string","maxLength":20000,"description":"The new text of the block."},"reason":{"type":"string","maxLength":500,"description":"One line saying why this is worth remembering."}},"required":["label","value"],"additionalProperties":false}),
            RiskLevel::Mutating,
        )
        .with_timeout_ms(5_000)
        .with_max_output_bytes(8 * 1024)
        .with_categories(&["memory"]),
        ToolSpec::new(
            MESSAGE_SEARCH_TOOL,
            "Search your own past conversations, and the conversations of the other agents. Use it when the user refers to something decided earlier, or when you need to find a discussion you have already had.",
            json!({"type":"object","properties":{"query":{"type":"string","maxLength":2000,"description":"What to look for."},"limit":{"type":"integer","minimum":1,"maximum":50,"description":"How many results to return. Defaults to 10."}},"required":["query"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(16 * 1024)
        .with_categories(&["memory"])
        .with_idempotent(true),
    ]
}

/// The subagent catalogue the agent may call.
///
/// The catalogue is a list of what exists and what each one may touch, because a
/// read-only subagent that is called to write is a bug the model cannot see.
pub fn render_subagents() -> String {
    let catalogue = phoenix_memory::letta::discover_subagents(
        std::env::current_dir().ok().as_deref(),
        home_directory().as_deref(),
    );
    catalogue.render()
}

/// The memory blocks rendered as standing context.
///
/// The rendering is synchronous-friendly: the caller awaits the block list and
/// formats it. This helper only formats.
pub fn render_blocks(blocks: &[phoenix_memory::letta::MemoryBlock]) -> String {
    phoenix_memory::letta::blocks::render_blocks(blocks)
}

/// Resolve a call the layer owns.
pub async fn resolve(
    service: &LettaService,
    call: &ToolCall,
    scope: &str,
    owner: &str,
) -> ToolOutput {
    match call.name.as_str() {
        BLOCK_READ_TOOL => read_block(service, call, scope, owner).await,
        BLOCK_WRITE_TOOL => write_block(service, call, scope, owner).await,
        MESSAGE_SEARCH_TOOL => search_messages(service, call, scope, owner).await,
        _ => ToolOutput::error(format!("`{}` is not a stateful-agent tool", call.name)),
    }
}

/// Read a memory block.
async fn read_block(
    service: &LettaService,
    call: &ToolCall,
    scope: &str,
    owner: &str,
) -> ToolOutput {
    let Some(label) = call.arguments.get("label").and_then(Value::as_str) else {
        return ToolOutput::error("`memory_block_read` needs a `label`");
    };
    match service.blocks().get(owner, scope, label).await {
        Ok(Some(block)) => ToolOutput::ok(
            json!({
                "label": block.label,
                "description": block.description,
                "value": block.value,
                "read_only": block.read_only,
                "limit": block.limit,
                "version": block.version,
            })
            .to_string(),
        ),
        Ok(None) => ToolOutput::error(format!(
            "there is no memory block named `{label}`; the blocks you have are: {}",
            available_blocks(service, scope, owner).await
        )),
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Write a memory block.
async fn write_block(
    service: &LettaService,
    call: &ToolCall,
    scope: &str,
    owner: &str,
) -> ToolOutput {
    let Some(label) = call.arguments.get("label").and_then(Value::as_str) else {
        return ToolOutput::error("`memory_block_write` needs a `label`");
    };
    let Some(value) = call.arguments.get("value").and_then(Value::as_str) else {
        return ToolOutput::error("`memory_block_write` needs a `value`");
    };
    let reason = call.arguments.get("reason").and_then(Value::as_str);

    match service
        .blocks()
        .edit(owner, scope, label, value, Actor::Agent, reason, None)
        .await
    {
        Ok(edit) => ToolOutput::ok(
            json!({
                "label": label,
                "version": edit.block.version,
                "characters": edit.characters,
                "changed": edit.changed,
            })
            .to_string(),
        ),
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Search the transcript.
async fn search_messages(
    service: &LettaService,
    call: &ToolCall,
    scope: &str,
    owner: &str,
) -> ToolOutput {
    let Some(query) = call.arguments.get("query").and_then(Value::as_str) else {
        return ToolOutput::error("`message_search` needs a `query`");
    };
    let limit = call
        .arguments
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 50) as usize;

    let search = SearchQuery {
        text: query.to_string(),
        owner_id: owner.to_string(),
        scope: scope.to_string(),
        vector: None,
        limit,
        candidate_pool: limit.saturating_mul(4).max(64),
        mode: SearchMode::Lexical,
    };
    match service.search().search(&search).await {
        Ok(outcome) => {
            let hits: Vec<Value> = outcome
                .hits
                .iter()
                .map(|hit| {
                    json!({
                        "message_id": hit.message_id,
                        "thread_id": hit.thread_id,
                        "role": hit.role,
                        "content": hit.content,
                        "created_at": hit.created_at,
                    })
                })
                .collect();
            ToolOutput::ok(json!({"hits": hits, "strategy": outcome.strategy}).to_string())
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// The names of the blocks the agent has, for an error message that helps.
async fn available_blocks(service: &LettaService, scope: &str, owner: &str) -> String {
    match service.blocks().list(owner, scope).await {
        Ok(blocks) if blocks.is_empty() => "none yet".to_string(),
        Ok(blocks) => blocks
            .iter()
            .map(|block| block.label.clone())
            .collect::<Vec<_>>()
            .join(", "),
        Err(_) => "unknown".to_string(),
    }
}

/// The user's home directory, when there is one.
fn home_directory() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
}

// ---------------------------------------------------------------------------
// The dreaming pass
// ---------------------------------------------------------------------------

/// The system prompt the reflection reads.
///
/// The pass **proposes**. It never writes to memory, and it is told so, because a
/// reflection that writes is a reflection that can destroy a good memory with a
/// confident bad one, and the operator would have no way to see it happen.
pub const DREAM_SYSTEM_PROMPT: &str = "\
You review an agent's recent conversation and decide what is worth remembering.

Return one JSON object and nothing else, in this shape:

{\"proposals\": [{\"kind\": \"block\", \"label\": \"human\", \"value\": \"...\", \"reason\": \"...\"}]}

Rules:
- One entry per durable thing. \"The operator prefers pnpm in this repo\" is durable. \
\"The user asked about the parser\" is not.
- `label` names the memory block the lesson belongs in. Use `human` for what you know \
about the person, `project` for a durable fact about the work, and `persona` for \
something about your own way of working.
- `value` is the lesson itself, in one or two sentences. It must still be true next week.
- `reason` is one line saying why it is worth keeping.
- If nothing is worth keeping, return {\"proposals\": []}. An empty answer is a good answer.
- Never include a secret, a credential or a one-off detail.
- You propose; you do not apply. The operator decides.";

/// A proposed memory change, as the reflection described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DreamProposalDraft {
    /// What kind of change it is: `block`, `update` or `forget`.
    pub kind: String,
    /// The memory block it touches.
    pub label: String,
    /// The text it proposes.
    pub value: String,
    /// Why it is proposing this.
    pub reason: String,
}

/// Build the prompt the reflection reads.
///
/// The transcript is bounded, and the bound keeps the *end*: the recent turns are
/// what the reflection is about, and the beginning is what it already knows.
pub fn build_dream_prompt(
    history: &[phoenix_core::Message],
    blocks: &[phoenix_memory::letta::MemoryBlock],
) -> String {
    const MAX_TURNS: usize = 24;
    const MAX_CHARS: usize = 12_000;

    let recent: Vec<&phoenix_core::Message> = if history.len() > MAX_TURNS {
        history[history.len() - MAX_TURNS..].iter().collect()
    } else {
        history.iter().collect()
    };

    let mut transcript = String::new();
    for message in recent {
        let role = match message.role {
            phoenix_core::Role::User => "user",
            phoenix_core::Role::Assistant => "assistant",
            phoenix_core::Role::Tool => "tool",
            _ => "system",
        };
        let text = message.text();
        if text.trim().is_empty() {
            continue;
        }
        transcript.push_str(role);
        transcript.push_str(": ");
        transcript.push_str(text.trim());
        transcript.push_str("\n\n");
    }
    if transcript.len() > MAX_CHARS {
        // Keep the end. The recent turns are the ones the reflection is about.
        let start = transcript.len() - MAX_CHARS;
        let mut cut = start;
        while cut < transcript.len() && !transcript.is_char_boundary(cut) {
            cut += 1;
        }
        transcript = format!("[...earlier turns omitted...]\n\n{}", &transcript[cut..]);
    }

    let known: String = if blocks.is_empty() {
        "There are no memory blocks yet. Propose the label you would use.".to_string()
    } else {
        blocks
            .iter()
            .map(|block| {
                if block.description.is_empty() {
                    format!("- `{}`", block.label)
                } else {
                    format!("- `{}` — {}", block.label, block.description)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    format!(
        "Review the conversation below and propose what is worth remembering.\n\n\
         The memory blocks you may propose into are:\n\n{known}\n\n\
         ---\n\n{transcript}"
    )
}

/// Read the proposals out of the reflection's answer.
///
/// The answer is parsed leniently: the model may wrap the JSON in prose, and a
/// reflection that produced prose instead of JSON produced nothing worth keeping.
/// A malformed answer is therefore an empty proposal list, not an error — the
/// pass is a background one, and a failure to parse must not fail the turn.
pub fn parse_dream_proposals(text: &str) -> Vec<DreamProposalDraft> {
    let Some(start) = text.find('{') else {
        return Vec::new();
    };
    let Some(end) = text.rfind('}') else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text[start..=end]) else {
        return Vec::new();
    };
    let Some(entries) = value.get("proposals").and_then(|value| value.as_array()) else {
        return Vec::new();
    };

    let mut proposals = Vec::new();
    for entry in entries {
        let Some(label) = entry.get("label").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(text) = entry.get("value").and_then(|value| value.as_str()) else {
            continue;
        };
        if label.trim().is_empty() || text.trim().is_empty() {
            continue;
        }
        proposals.push(DreamProposalDraft {
            kind: entry
                .get("kind")
                .and_then(|value| value.as_str())
                .unwrap_or("block")
                .to_string(),
            label: label.trim().to_string(),
            value: text.trim().to_string(),
            reason: entry
                .get("reason")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string(),
        });
    }
    proposals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_well_formed_answer_is_read() {
        let text = r#"{"proposals":[{"kind":"block","label":"human","value":"The operator prefers pnpm.","reason":"Said twice."}]}"#;
        let proposals = parse_dream_proposals(text);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].label, "human");
        assert_eq!(proposals[0].value, "The operator prefers pnpm.");
        assert_eq!(proposals[0].reason, "Said twice.");
    }

    #[test]
    fn an_empty_answer_is_an_empty_list() {
        let proposals = parse_dream_proposals(r#"{"proposals":[]}"#);
        assert!(proposals.is_empty());
    }

    #[test]
    fn prose_around_the_json_is_tolerated() {
        let text =
            "Here is my review:\n{\"proposals\":[{\"label\":\"human\",\"value\":\"x\"}]}\nDone.";
        let proposals = parse_dream_proposals(text);
        assert_eq!(proposals.len(), 1);
    }

    #[test]
    fn a_malformed_answer_produces_nothing() {
        assert!(parse_dream_proposals("I could not decide.").is_empty());
        assert!(parse_dream_proposals("{\"proposals\": [").is_empty());
    }

    #[test]
    fn an_entry_without_a_label_is_dropped() {
        let text = r#"{"proposals":[{"value":"orphan"}]}"#;
        assert!(parse_dream_proposals(text).is_empty());
    }
}
