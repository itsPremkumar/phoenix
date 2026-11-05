//! The structural code graph tool.
//!
//! The existing `code_index` answers "where is this defined?" with a text heuristic. It
//! is fast, it needs no parser, and it is right often enough. It cannot answer "who
//! calls this?", and it misses a definition whose signature is split across lines.
//!
//! This tool answers the structural questions by **parsing** the sources:
//!
//! * `symbols` — the definitions, with their signature, container and documentation.
//! * `callers` — who calls a function, with the file and the line of each call.
//! * `callees` — what a function calls.
//! * `duplicates` — the same name defined in more than one place.
//! * `importers` — which files import a path.
//!
//! # The honest limitation
//!
//! The graph resolves **text**, not types. An edge says "this text calls that text".
//! Turning that into "this function calls that function" needs type information, and a
//! graph that pretends to have it is worse than one that admits it does not. The
//! `callers` action therefore reports the *call sites* and lets the caller judge.

use std::path::PathBuf;

use crate::codegraph::{CodeGraph, IndexLimits, SymbolKind};
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

/// The catalog entry for the structural code graph tool.
pub fn code_graph_spec() -> ToolSpec {
    ToolSpec::new(
        "code_graph",
        "Search the workspace's parsed code structure. `symbols` lists the definitions \
         (functions, types, traits, classes, constants) with their signature and \
         documentation; `callers` and `callees` answer who calls what; `duplicates` finds \
         the same name defined in several places; `importers` finds the files that depend \
         on a path. The sources are parsed, so a definition is found even when its \
         signature spans several lines. A call edge is a textual match, not a resolved \
         one: read the call site before you rely on it.",
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["symbols", "callers", "callees", "duplicates", "importers"]
                },
                "name": {
                    "type": "string",
                    "description": "The symbol or path to look for."
                },
                "kind": {
                    "type": "string",
                    "enum": ["function", "method", "struct", "class", "enum", "trait", "interface", "type", "constant", "module", "impl"],
                    "description": "Only return symbols of this kind."
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 200,
                    "description": "The maximum number of results; defaults to 50."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(60_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["workspace", "code"])
    .with_idempotent(true)
}

/// The arguments of the tool.
#[derive(Debug, Clone, Default)]
pub struct CodeGraphArguments {
    pub action: String,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<usize>,
}

impl CodeGraphArguments {
    /// Read the arguments, rejecting anything unexpected.
    pub fn parse(arguments: &Value) -> Result<Self, String> {
        let object = arguments
            .as_object()
            .ok_or_else(|| "arguments must be a JSON object".to_string())?;
        let mut parsed = CodeGraphArguments::default();
        for (key, value) in object {
            let text = || -> Result<String, String> {
                value
                    .as_str()
                    .map(|value| value.to_string())
                    .ok_or_else(|| format!("`{key}` must be a string"))
            };
            match key.as_str() {
                "action" => parsed.action = text()?,
                "name" => parsed.name = Some(text()?),
                "kind" => parsed.kind = Some(text()?),
                "limit" => {
                    parsed.limit = Some(
                        value
                            .as_u64()
                            .ok_or_else(|| "`limit` must be an integer".to_string())?
                            as usize,
                    )
                }
                other => return Err(format!("unexpected argument `{other}`")),
            }
        }
        if parsed.action.trim().is_empty() {
            return Err("`action` is required".to_string());
        }
        Ok(parsed)
    }
}

/// The kind a caller asked for.
fn kind_of(raw: Option<&str>) -> Option<SymbolKind> {
    Some(match raw? {
        "function" => SymbolKind::Function,
        "method" => SymbolKind::Method,
        "struct" => SymbolKind::Struct,
        "class" => SymbolKind::Class,
        "enum" => SymbolKind::Enum,
        "trait" => SymbolKind::Trait,
        "interface" => SymbolKind::Interface,
        "type" => SymbolKind::Type,
        "constant" => SymbolKind::Constant,
        "module" => SymbolKind::Module,
        "impl" => SymbolKind::Impl,
        _ => return None,
    })
}

/// Run the tool.
pub fn execute(roots: &[PathBuf], arguments: &CodeGraphArguments) -> ToolOutput {
    if roots.is_empty() {
        return ToolOutput::error("no workspace roots are configured");
    }
    let name = arguments.name.clone().unwrap_or_default();
    if matches!(
        arguments.action.as_str(),
        "symbols" | "callers" | "callees" | "duplicates" | "importers"
    ) && name.trim().is_empty()
    {
        return ToolOutput::error("`name` is required for this action");
    }
    let limit = arguments.limit.unwrap_or(50).clamp(1, 200);
    let graph = crate::codegraph::index(roots, IndexLimits::default());

    match arguments.action.as_str() {
        "symbols" => {
            let kind = kind_of(arguments.kind.as_deref());
            let found = graph.find_symbols(&name, kind);
            let symbols: Vec<Value> = found
                .iter()
                .take(limit)
                .map(|symbol| {
                    json!({
                        "name": symbol.name,
                        "kind": symbol.kind.as_str(),
                        "path": symbol.path,
                        "line": symbol.line,
                        "end_line": symbol.end_line,
                        "signature": symbol.signature,
                        "container": symbol.container,
                        "doc": symbol.doc,
                    })
                })
                .collect();
            let structured = json!({
                "action": "symbols",
                "query": name,
                "symbols": symbols,
                "count": symbols.len(),
                "indexed_files": graph.file_count(),
                "indexed_symbols": graph.symbol_count(),
            });
            if symbols.is_empty() {
                return ToolOutput::ok(format!(
                    "No symbol matches {name:?}. The index covers {} file(s) and {} symbol(s).",
                    graph.file_count(),
                    graph.symbol_count()
                ))
                .with_structured(structured);
            }
            let lines: Vec<String> = found
                .iter()
                .take(limit)
                .map(|symbol| {
                    format!(
                        "{} {}  {}:{}",
                        symbol.kind.as_str(),
                        symbol.name,
                        symbol.path,
                        symbol.line
                    )
                })
                .collect();
            ToolOutput::ok(lines.join("\n")).with_structured(structured)
        }
        "callers" => {
            let edges = graph.callers_of(&name);
            let structured = json!({
                "action": "callers",
                "query": name,
                "callers": edges.iter().take(limit).map(|edge| json!({
                    "caller": edge.caller,
                    "callee": edge.callee,
                    "path": edge.path,
                    "line": edge.line,
                })).collect::<Vec<_>>(),
                "count": edges.len(),
            });
            if edges.is_empty() {
                return ToolOutput::ok(format!("Nothing calls {name:?}."))
                    .with_structured(structured);
            }
            let lines: Vec<String> = edges
                .iter()
                .take(limit)
                .map(|edge| {
                    format!(
                        "{}:{}  {} -> {}",
                        edge.path, edge.line, edge.caller, edge.callee
                    )
                })
                .collect();
            ToolOutput::ok(lines.join("\n")).with_structured(structured)
        }
        "callees" => {
            let edges = graph.callees_of(&name);
            let structured = json!({
                "action": "callees",
                "query": name,
                "callees": edges.iter().take(limit).map(|edge| json!({
                    "caller": edge.caller,
                    "callee": edge.callee,
                    "path": edge.path,
                    "line": edge.line,
                })).collect::<Vec<_>>(),
                "count": edges.len(),
            });
            if edges.is_empty() {
                return ToolOutput::ok(format!("{name:?} calls nothing in the index."))
                    .with_structured(structured);
            }
            let lines: Vec<String> = edges
                .iter()
                .take(limit)
                .map(|edge| {
                    format!(
                        "{}:{}  {} -> {}",
                        edge.path, edge.line, edge.caller, edge.callee
                    )
                })
                .collect();
            ToolOutput::ok(lines.join("\n")).with_structured(structured)
        }
        "duplicates" => {
            let found = graph.duplicates(&name);
            let structured = json!({
                "action": "duplicates",
                "query": name,
                "definitions": found.iter().take(limit).map(|symbol| json!({
                    "name": symbol.name,
                    "kind": symbol.kind.as_str(),
                    "path": symbol.path,
                    "line": symbol.line,
                })).collect::<Vec<_>>(),
                "count": found.len(),
            });
            if found.len() < 2 {
                return ToolOutput::ok(format!("{name:?} is defined once."))
                    .with_structured(structured);
            }
            let lines: Vec<String> = found
                .iter()
                .take(limit)
                .map(|symbol| format!("{}:{}  {}", symbol.path, symbol.line, symbol.name))
                .collect();
            ToolOutput::ok(lines.join("\n")).with_structured(structured)
        }
        "importers" => {
            let imports = graph.importers_of(&name);
            let structured = json!({
                "action": "importers",
                "query": name,
                "importers": imports.iter().take(limit).map(|import| json!({
                    "target": import.target,
                    "path": import.path,
                    "line": import.line,
                })).collect::<Vec<_>>(),
                "count": imports.len(),
            });
            if imports.is_empty() {
                return ToolOutput::ok(format!("Nothing imports {name:?}."))
                    .with_structured(structured);
            }
            let lines: Vec<String> = imports
                .iter()
                .take(limit)
                .map(|import| format!("{}:{}  {}", import.path, import.line, import.target))
                .collect();
            ToolOutput::ok(lines.join("\n")).with_structured(structured)
        }
        other => ToolOutput::error(format!(
            "unknown action {other:?}; use symbols, callers, callees, duplicates or importers"
        )),
    }
}

/// The graph of a set of roots, for a caller that wants it directly.
pub fn graph_for(roots: &[PathBuf]) -> CodeGraph {
    crate::codegraph::index(roots, IndexLimits::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_read() {
        let parsed = CodeGraphArguments::parse(&json!({
            "action": "callers",
            "name": "foo",
            "limit": 10
        }))
        .expect("parsed");
        assert_eq!(parsed.action, "callers");
        assert_eq!(parsed.name.as_deref(), Some("foo"));
        assert_eq!(parsed.limit, Some(10));
    }

    #[test]
    fn an_unexpected_argument_is_refused() {
        assert!(CodeGraphArguments::parse(&json!({"action": "symbols", "surprise": 1})).is_err());
    }

    #[test]
    fn an_action_that_needs_a_name_says_so() {
        let output = execute(
            &[PathBuf::from(".")],
            &CodeGraphArguments {
                action: "callers".into(),
                ..CodeGraphArguments::default()
            },
        );
        assert!(output.is_error);
    }

    #[test]
    fn an_unknown_action_is_refused() {
        let output = execute(
            &[PathBuf::from(".")],
            &CodeGraphArguments {
                action: "nonsense".into(),
                name: Some("x".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(output.is_error);
    }

    #[test]
    fn a_symbol_is_found_in_a_workspace() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-code-graph-tool-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.rs"),
            "/// The answer.\npub fn answer() -> u32 { 42 }\n",
        )
        .unwrap();

        let output = execute(
            &[dir.clone()],
            &CodeGraphArguments {
                action: "symbols".into(),
                name: Some("answer".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("answer"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_callers_of_a_function_are_found() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-code-graph-callers-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.rs"),
            "fn target() -> u32 { 1 }\nfn caller() -> u32 { target() }\n",
        )
        .unwrap();

        let output = execute(
            &[dir.clone()],
            &CodeGraphArguments {
                action: "callers".into(),
                name: Some("target".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("caller"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
