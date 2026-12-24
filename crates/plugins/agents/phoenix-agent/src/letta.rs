use phoenix_core::{RiskLevel, ToolCall, ToolOutput, ToolSpec};
use serde_json::{json, Value};

use phoenix_memory::letta::{Actor, LettaService, SearchMode, SearchQuery};

pub const BLOCK_READ_TOOL: &str = "memory_block_read";

pub const BLOCK_WRITE_TOOL: &str = "memory_block_write";

pub const MESSAGE_SEARCH_TOOL: &str = "message_search";

pub const LETTA_TOOLS: &[&str] = &[BLOCK_READ_TOOL, BLOCK_WRITE_TOOL, MESSAGE_SEARCH_TOOL];

pub fn is_letta_tool(name: &str) -> bool {
    LETTA_TOOLS.contains(&name)
}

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

pub fn render_subagents() -> String {
    let catalogue = phoenix_memory::letta::discover_subagents(
        std::env::current_dir().ok().as_deref(),
        home_directory().as_deref(),
    );
    catalogue.render()
}

pub fn render_blocks(blocks: &[phoenix_memory::letta::MemoryBlock]) -> String {
    phoenix_memory::letta::blocks::render_blocks(blocks)
}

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

fn home_directory() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
}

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
- You are shown each block's current value. Do not propose something already recorded there; update the wording only when the old one is wrong or stale.
- `reason` is one line saying why it is worth keeping.
- If nothing is worth keeping, return {\"proposals\": []}. An empty answer is a good answer.
- Never include a secret, a credential or a one-off detail.
- You propose; you do not apply. The operator decides.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DreamProposalDraft {
    pub kind: String,
    pub label: String,
    pub value: String,
    pub reason: String,
}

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
                let description = if block.description.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", block.description)
                };
                let value: String = block.value.chars().take(400).collect();
                format!(
                    "- `{}`{}\n    current value: {}",
                    block.label,
                    description,
                    value.replace(['\r', '\n'], " ")
                )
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

/// A second-pass judgment about one proposed lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewVerdict {
    pub label: String,
    pub accept: bool,
    pub evidence: String,
}

pub const DREAM_REVIEW_SYSTEM_PROMPT: &str = "\
You are the second pass of an agent's memory consolidation. You check proposed \
lessons against the raw conversation transcript. Do not trust the proposal just \
because it sounds reasonable.\n\nReturn one JSON object and nothing else, in this shape:\n\n\
{\"reviews\":[{\"label\":\"human\",\"accept\":true,\"evidence\":\"a verbatim line from the transcript\"}]}\n\n\
Rules:\n\
- Accept only a lesson that is supported by something in the transcript.\n\
- `evidence` must be a short verbatim quote from the transcript that supports the lesson. \
If you cannot quote one, set `accept` to false and leave `evidence` empty.\n\
- Reject guesses, one-off details, secrets and anything that merely restates what the \
agent already knew.\n\
- Return one review per proposed lesson, using the same label.";

pub fn build_review_prompt(
    history: &[phoenix_core::Message],
    proposals: &[DreamProposalDraft],
) -> String {
    const MAX_TRANSCRIPT_CHARS: usize = 12_000;
    let mut transcript = String::new();
    for message in history.iter().rev() {
        let text = message.text();
        if text.trim().is_empty() {
            continue;
        }
        let line = format!("{}: {}\n", message.role.as_str(), text.trim());
        if transcript.len() + line.len() > MAX_TRANSCRIPT_CHARS {
            break;
        }
        transcript.insert_str(0, &line);
    }
    let proposed = proposals
        .iter()
        .map(|proposal| {
            format!(
                "- `{}`: {} (reason: {})",
                proposal.label, proposal.value, proposal.reason
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Check each proposed lesson against the transcript.\n\nProposals:\n{proposed}\n\n---\n\nTranscript:\n{transcript}"
    )
}

pub fn parse_review(text: &str) -> Vec<ReviewVerdict> {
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
    let Some(entries) = value.get("reviews").and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    let mut verdicts = Vec::new();
    for entry in entries {
        let Some(label) = entry.get("label").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(accept) = entry.get("accept").and_then(|value| value.as_bool()) else {
            continue;
        };
        if label.trim().is_empty() {
            continue;
        }
        verdicts.push(ReviewVerdict {
            label: label.trim().to_owned(),
            accept,
            evidence: entry
                .get("evidence")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .trim()
                .to_owned(),
        });
    }
    verdicts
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

    #[test]
    fn a_review_verdict_is_read() {
        let text =
            r#"{"reviews":[{"label":"human","accept":true,"evidence":"always use pnpm here"}]}"#;
        let verdicts = parse_review(text);
        assert_eq!(verdicts.len(), 1);
        assert!(verdicts[0].accept);
        assert_eq!(verdicts[0].evidence, "always use pnpm here");
    }

    #[test]
    fn a_review_without_evidence_is_rejected_by_the_caller() {
        let verdicts =
            parse_review(r#"{"reviews":[{"label":"human","accept":true,"evidence":""}]}"#);
        assert_eq!(verdicts.len(), 1);
        assert!(verdicts[0].evidence.is_empty());
    }

    #[test]
    fn malformed_reviews_produce_nothing() {
        assert!(parse_review("no json here").is_empty());
        assert!(parse_review(r#"{"reviews":[{"accept":true}]}"#).is_empty());
    }
}
