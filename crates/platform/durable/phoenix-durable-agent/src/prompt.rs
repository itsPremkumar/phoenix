//! Prompt assembly: committed transcript entries → provider messages.
//! Sections render into the system message; `instructions` render last.

use phoenix_core::{Message, Role};
use phoenix_durable_core::entry::{Entry, EntryData};

/// Assemble messages from the committed transcript (entries since the last
/// reset, with compaction summaries included) plus the system preamble.
pub fn assemble(
    entries: &[Entry],
    system_sections: &[String],
    instructions: Option<&str>,
) -> Vec<Message> {
    let mut messages: Vec<Message> = Vec::new();

    let mut system_text = system_sections.join("\n\n");
    if let Some(instructions) = instructions {
        if !system_text.is_empty() {
            system_text.push_str("\n\n");
        }
        system_text.push_str(instructions);
    }
    if !system_text.trim().is_empty() {
        messages.push(Message::new(Role::System, system_text));
    }

    for entry in entries {
        match &entry.data {
            EntryData::User { content, .. } => {
                messages.push(Message::new(Role::User, content.clone()));
            }
            EntryData::Assistant {
                content,
                tool_calls,
                ..
            } => {
                let mut message = Message::new(Role::Assistant, content.clone());
                message.tool_calls = tool_calls
                    .iter()
                    .map(|c| phoenix_core::ToolCall {
                        id: c.id.clone(),
                        name: c.name.clone(),
                        arguments: c.arguments.clone(),
                    })
                    .collect();
                messages.push(message);
            }
            EntryData::ToolResult {
                tool_call_id,
                tool_name,
                output,
                is_error,
                interrupted,
                ..
            } => {
                let text = if *interrupted {
                    format!("[interrupted] {output}")
                } else if *is_error {
                    format!("[error] {output}")
                } else {
                    output.clone()
                };
                let mut message = Message::new(Role::Tool, text);
                message.tool_call_id = Some(tool_call_id.clone());
                message.name = Some(tool_name.clone());
                messages.push(message);
            }
            EntryData::Compaction { summary, .. } => {
                messages.push(Message::new(
                    Role::System,
                    format!("Earlier context (summary): {summary}"),
                ));
            }
            EntryData::Custom { model_content, .. } => {
                if let Some(text) = model_content {
                    messages.push(Message::new(Role::User, text.clone()));
                }
            }
            EntryData::System { .. } | EntryData::Reset { .. } => {
                // Positional deltas are folded into the system preamble by the
                // caller; resets only bound the window.
            }
        }
    }
    messages
}
