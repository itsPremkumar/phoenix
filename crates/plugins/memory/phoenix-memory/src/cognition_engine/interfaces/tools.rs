//! The memory tools: agentic retrieval as a dispatch surface.
//!
//! Framework-assembled recall has a ceiling: the model only sees what the
//! pipeline guessed it needed. The industry's direction — and this crate's last
//! big gap — is to let the model call memory operations itself, the way it
//! calls a shell or a browser. `MemoryTool` is that vocabulary, `MemoryToolCall`
//! is one invocation, and [`dispatch`] executes it against a
//! [`CognitionService`]. Every verb returns a string, because every caller is a
//! model; every failure returns an error string, never a panic — a failed
//! memory tool must read like a failed tool, not a crashed turn.

use crate::cognition_engine::types::{
    BlackboardKind, CognitionResult, OwnerScope, ProfileKind, SkillStatus,
};

/// The memory tool vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryTool {
    /// Hybrid search over the durable memory records.
    MemorySearch,
    /// Write a durable memory record.
    MemoryWrite,
    /// Mark a durable record dormant (the forget verb).
    MemoryForget,
    /// Grow the reflection tree now.
    MemoryReflect,
    /// Re-run A-MEM linking over a note.
    MemoryLink,
    /// Walk the causal chains of an entity.
    CausalChain,
    /// Look up the skill library.
    SkillLookup,
    /// Record a skill outcome.
    SkillRecord,
    /// Read a swarm board.
    BoardRead,
    /// Write to a swarm board.
    BoardWrite,
    /// Read a profile.
    ProfileGet,
    /// Remember a known unknown.
    UnknownRemember,
    /// Resolve a known unknown.
    UnknownResolve,
    /// Export the memory bundle.
    Export,
    /// Import a memory bundle.
    Import,
}

impl MemoryTool {
    /// The tool's wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryTool::MemorySearch => "memory_search",
            MemoryTool::MemoryWrite => "memory_write",
            MemoryTool::MemoryForget => "memory_forget",
            MemoryTool::MemoryReflect => "memory_reflect",
            MemoryTool::MemoryLink => "memory_link",
            MemoryTool::CausalChain => "causal_chain",
            MemoryTool::SkillLookup => "skill_lookup",
            MemoryTool::SkillRecord => "skill_record",
            MemoryTool::BoardRead => "board_read",
            MemoryTool::BoardWrite => "board_write",
            MemoryTool::ProfileGet => "profile_get",
            MemoryTool::UnknownRemember => "unknown_remember",
            MemoryTool::UnknownResolve => "unknown_resolve",
            MemoryTool::Export => "memory_export",
            MemoryTool::Import => "memory_import",
        }
    }

    /// Parse the wire name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "memory_search" => MemoryTool::MemorySearch,
            "memory_write" => MemoryTool::MemoryWrite,
            "memory_forget" => MemoryTool::MemoryForget,
            "memory_reflect" => MemoryTool::MemoryReflect,
            "memory_link" => MemoryTool::MemoryLink,
            "causal_chain" => MemoryTool::CausalChain,
            "skill_lookup" => MemoryTool::SkillLookup,
            "skill_record" => MemoryTool::SkillRecord,
            "board_read" => MemoryTool::BoardRead,
            "board_write" => MemoryTool::BoardWrite,
            "profile_get" => MemoryTool::ProfileGet,
            "unknown_remember" => MemoryTool::UnknownRemember,
            "unknown_resolve" => MemoryTool::UnknownResolve,
            "memory_export" => MemoryTool::Export,
            "memory_import" => MemoryTool::Import,
            _ => return None,
        })
    }

    /// Every verb, in registry order.
    pub const ALL: &'static [MemoryTool] = &[
        MemoryTool::MemorySearch,
        MemoryTool::MemoryWrite,
        MemoryTool::MemoryForget,
        MemoryTool::MemoryReflect,
        MemoryTool::MemoryLink,
        MemoryTool::CausalChain,
        MemoryTool::SkillLookup,
        MemoryTool::SkillRecord,
        MemoryTool::BoardRead,
        MemoryTool::BoardWrite,
        MemoryTool::ProfileGet,
        MemoryTool::UnknownRemember,
        MemoryTool::UnknownResolve,
        MemoryTool::Export,
        MemoryTool::Import,
    ];
}

/// One invocation: a verb plus its loose arguments.
#[derive(Debug, Clone)]
pub struct MemoryToolCall {
    /// Which verb to run.
    pub tool: MemoryTool,
    /// The arguments, JSON — the model's output is loose by nature.
    pub args: serde_json::Value,
}

/// One argument, read tolerantly from the call.
fn arg_str<'a>(args: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    args.get(name)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn arg_u64(args: &serde_json::Value, name: &str) -> Option<usize> {
    args.get(name)
        .and_then(serde_json::Value::as_u64)
        .map(|value| value as usize)
}

/// Execute one memory tool call against the service's owner scope.
///
/// The `owner` is supplied by the runtime boundary, never taken from the call:
/// a model that names another owner in its arguments is refused, the same way
/// a forged header is.
pub async fn dispatch(
    service: &crate::cognition_engine::service::CognitionService,
    owner: &OwnerScope,
    call: &MemoryToolCall,
) -> CognitionResult<String> {
    let repo = service.repo();
    let args = &call.args;
    match call.tool {
        MemoryTool::MemorySearch => {
            let query = arg_str(args, "query").unwrap_or("");
            let limit = arg_u64(args, "limit").unwrap_or(6);
            let candidates = service.search_candidates_for_tools(query, limit).await?;
            Ok(if candidates.is_empty() {
                "no memory records matched".to_string()
            } else {
                candidates
            })
        }
        MemoryTool::MemoryWrite => {
            let content = arg_str(args, "content").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("content is required".into())
            })?;
            let kind = arg_str(args, "kind").unwrap_or("note");
            let memory_type = match kind {
                "fact" => crate::MemoryType::Semantic,
                "insight" => crate::MemoryType::Reflective,
                _ => crate::MemoryType::Note,
            };
            require_capture(service, memory_type)?;
            repo.write_note(owner, content, kind).await?;
            Ok("memory written".to_string())
        }
        MemoryTool::MemoryForget => {
            let record_id = arg_str(args, "record_id").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record(
                    "record_id is required".into(),
                )
            })?;
            repo.dormant_record(owner, record_id).await?;
            Ok("memory set dormant".to_string())
        }
        MemoryTool::MemoryReflect => {
            require_capture(service, crate::MemoryType::Reflective)?;
            let episodes: Vec<String> = args
                .get("episodes")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let config = service.config();
            match crate::cognition_engine::reflection::maybe_reflect(
                repo,
                owner,
                config,
                &episodes,
                service.llm().await.as_deref(),
            )
            .await?
            {
                Some(node) => Ok(format!("reflected: {}", node.statement)),
                None => Ok("reflection not due (need more episodes or a model)".to_string()),
            }
        }
        MemoryTool::MemoryLink => {
            require_retrieval(service, crate::MemoryType::Note)?;
            let note_id = arg_str(args, "note_id").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("note_id is required".into())
            })?;
            let text = arg_str(args, "text").unwrap_or("");
            let linked =
                crate::cognition_engine::zettel::link_new_note(repo, owner, note_id, text, 5)
                    .await?;
            Ok(format!("linked {} neighbors", linked.len()))
        }
        MemoryTool::CausalChain => {
            require_retrieval(service, crate::MemoryType::Semantic)?;
            let entity_name = arg_str(args, "entity").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("entity is required".into())
            })?;
            let entity =
                crate::cognition_engine::graph::fuzzy_find_entity(repo, owner, entity_name, 0.4)
                    .await?;
            let Some(entity) = entity else {
                return Ok(format!("unknown entity: {entity_name}"));
            };
            let chains = crate::cognition_engine::causality::chains_forward(
                repo,
                owner,
                &entity.record_id,
                8,
            )
            .await?;
            Ok(if chains.is_empty() {
                format!("no causal chains from {}", entity.name)
            } else {
                crate::cognition_engine::causality::render(&chains, 8)
            })
        }
        MemoryTool::SkillLookup => {
            require_retrieval(service, crate::MemoryType::Procedural)?;
            let query = arg_str(args, "query").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("query is required".into())
            })?;
            let skills =
                crate::cognition_engine::skills::lookup(repo, owner, query, true, 5).await?;
            Ok(if skills.is_empty() {
                "no skills matched".to_string()
            } else {
                crate::cognition_engine::skills::render(&skills, 2048)
            })
        }
        MemoryTool::SkillRecord => {
            require_capture(service, crate::MemoryType::Procedural)?;
            let skill_id = arg_str(args, "skill_id").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record(
                    "skill_id is required".into(),
                )
            })?;
            let ok = args
                .get("success")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let status =
                crate::cognition_engine::skills::record_outcome(repo, owner, skill_id, ok, 3, 2)
                    .await?;
            Ok(format!("outcome recorded; skill is now {status:?}"))
        }
        MemoryTool::BoardRead => {
            require_retrieval(service, crate::MemoryType::Shared)?;
            let swarm_id = arg_str(args, "swarm_id").unwrap_or("default");
            let entries =
                crate::cognition_engine::blackboard::read_board(repo, owner, swarm_id, None, 20)
                    .await?;
            Ok(if entries.is_empty() {
                format!("board {swarm_id} is empty")
            } else {
                crate::cognition_engine::blackboard::render(&entries, 2048)
            })
        }
        MemoryTool::BoardWrite => {
            require_capture(service, crate::MemoryType::Shared)?;
            let swarm_id = arg_str(args, "swarm_id").unwrap_or("default");
            let content = arg_str(args, "content").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("content is required".into())
            })?;
            let topic = arg_str(args, "topic").unwrap_or("general");
            let key = arg_str(args, "key").unwrap_or("");
            let kind = arg_str(args, "kind")
                .and_then(crate::cognition_engine::types::BlackboardKind::parse_wire)
                .unwrap_or(BlackboardKind::Note);
            let written_by = arg_str(args, "written_by").unwrap_or("model");
            let entry = crate::cognition_engine::blackboard::write(
                repo, owner, swarm_id, topic, key, content, kind, written_by,
            )
            .await?;
            Ok(format!(
                "written as {} revision {}",
                entry.record_id, entry.revision
            ))
        }
        MemoryTool::ProfileGet => {
            let subject = arg_str(args, "subject").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("subject is required".into())
            })?;
            let kind = arg_str(args, "kind")
                .and_then(ProfileKind::parse_wire)
                .unwrap_or(ProfileKind::User);
            require_retrieval(
                service,
                match kind {
                    ProfileKind::User => crate::MemoryType::Preference,
                    _ => crate::MemoryType::Parametric,
                },
            )?;
            let profile =
                crate::cognition_engine::profiles::load(repo, owner, subject, kind).await?;
            Ok(crate::cognition_engine::profiles::render(&[profile], 2048))
        }
        MemoryTool::UnknownRemember => {
            require_capture(service, crate::MemoryType::Reflective)?;
            let question = arg_str(args, "question").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record(
                    "question is required".into(),
                )
            })?;
            let unknown = crate::cognition_engine::metamemory::remember_unknown(
                repo,
                owner,
                question,
                arg_str(args, "why").map(str::to_string),
                0.5,
            )
            .await?;
            Ok(format!("remembered unknown {}", unknown.record_id))
        }
        MemoryTool::UnknownResolve => {
            require_capture(service, crate::MemoryType::Reflective)?;
            let record_id = arg_str(args, "record_id").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record(
                    "record_id is required".into(),
                )
            })?;
            let answer = arg_str(args, "answer").ok_or_else(|| {
                crate::cognition_engine::types::CognitionError::Record("answer is required".into())
            })?;
            crate::cognition_engine::metamemory::resolve_unknown(repo, owner, record_id, answer)
                .await?;
            Ok("unknown resolved".to_string())
        }
        MemoryTool::Export => {
            let bundle = crate::cognition_engine::portable::export(repo, owner).await?;
            Ok(format!("bundle exported ({} bytes)", bundle.len()))
        }
        MemoryTool::Import => {
            let bundle = arg_str(args, "bundle").unwrap_or("");
            if bundle.is_empty() {
                return Ok("no bundle supplied".to_string());
            }
            let report = crate::cognition_engine::portable::import(repo, owner, bundle).await?;
            Ok(format!(
                "imported {} records, skipped {} existing",
                report.imported, report.skipped
            ))
        }
    }
}

fn require_capture(
    service: &crate::cognition_engine::service::CognitionService,
    memory_type: crate::MemoryType,
) -> CognitionResult<()> {
    if service.capture_enabled(memory_type) {
        Ok(())
    } else {
        Err(crate::cognition_engine::types::CognitionError::Record(
            format!(
                "capture is disabled for {} memory by policy",
                memory_type.as_str()
            ),
        ))
    }
}

fn require_retrieval(
    service: &crate::cognition_engine::service::CognitionService,
    memory_type: crate::MemoryType,
) -> CognitionResult<()> {
    if service.retrieval_enabled(memory_type) {
        Ok(())
    } else {
        Err(crate::cognition_engine::types::CognitionError::Record(
            format!(
                "retrieval is disabled for {} memory by policy",
                memory_type.as_str()
            ),
        ))
    }
}

/// The tool names a model sees, in registry order.
pub fn tool_names() -> Vec<&'static str> {
    MemoryTool::ALL.iter().map(|tool| tool.as_str()).collect()
}

/// Skill status parse is on the type; blackboard kinds and profile kinds get
/// wire-parse helpers here so `dispatch` reads cleanly.
impl crate::cognition_engine::types::BlackboardKind {
    /// Parse the wire name, for tool arguments.
    pub fn parse_wire(value: &str) -> Option<Self> {
        Some(match value {
            "note" => crate::cognition_engine::types::BlackboardKind::Note,
            "claim" => crate::cognition_engine::types::BlackboardKind::Claim,
            "answer" => crate::cognition_engine::types::BlackboardKind::Answer,
            "artifact" => crate::cognition_engine::types::BlackboardKind::Artifact,
            "task" => crate::cognition_engine::types::BlackboardKind::Task,
            "signal" => crate::cognition_engine::types::BlackboardKind::Signal,
            _ => return None,
        })
    }
}

impl crate::cognition_engine::types::ProfileKind {
    /// Parse the wire name, for tool arguments.
    pub fn parse_wire(value: &str) -> Option<Self> {
        crate::cognition_engine::types::ProfileKind::parse(value)
    }
}

/// The trait-side seam: `dispatch` needs a search over durable records and a
/// write/forget path that phase 1 kept on the framework side. These two
/// helpers on `CognitionRepo` keep the tool surface honest about what it can
/// touch (see `write_note` / `dormant_record` in repo.rs).
impl SkillStatus {
    /// Display form for tool output.
    pub fn display(&self) -> &'static str {
        self.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_round_trips_through_its_wire_name() {
        for tool in MemoryTool::ALL {
            assert_eq!(MemoryTool::parse(tool.as_str()), Some(*tool));
        }
    }

    #[test]
    fn unknown_names_do_not_parse() {
        assert!(MemoryTool::parse("rm_rf_memory").is_none());
        assert!(MemoryTool::parse("").is_none());
    }

    #[test]
    fn tool_names_are_unique() {
        let mut names = tool_names();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "wire names must not collide");
    }

    #[test]
    fn arguments_are_read_tolerantly() {
        let args = serde_json::json!({"query": "  storage engine  ", "limit": 4});
        assert_eq!(arg_str(&args, "query"), Some("storage engine"));
        assert_eq!(arg_u64(&args, "limit"), Some(4));
        assert_eq!(arg_str(&args, "missing"), None);
        assert_eq!(arg_str(&args, "empty"), None);
        let args = serde_json::json!({"empty": ""});
        assert_eq!(arg_str(&args, "empty"), None);
    }
}
