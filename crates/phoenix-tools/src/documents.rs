//! The document tools: parsing a file and generating one.
//!
//! The agent reads files of many kinds and produces files of a few. Both are native: the
//! parsers are Rust libraries, the generators write the format directly, and neither
//! needs a Python sidecar, an external converter or a network call.

use std::path::{Path, PathBuf};

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

/// The catalog entry for the document parser.
pub fn parse_document_spec() -> ToolSpec {
    ToolSpec::new(
        "parse_document",
        "Read a document and return its text. PDF, Word (.docx and the legacy .doc), \
         Excel and OpenDocument spreadsheets, CSV, JSON, XML, Markdown and plain text are \
         all read natively, on this machine, with no external service. A spreadsheet comes \
         back as its sheets with the rows rendered as pipe-separated values. A scanned PDF \
         has no text layer and comes back empty: render its pages with `pdf_to_images` and \
         read them with a vision model instead.",
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The document to read, inside the workspace."
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(60_000)
    .with_max_output_bytes(256 * 1024)
    .with_categories(&["documents"])
    .with_idempotent(true)
}

/// The catalog entry for the document generator.
pub fn generate_document_spec() -> ToolSpec {
    ToolSpec::new(
        "generate_document",
        "Write a document: an .xlsx spreadsheet, a .docx Word document or a .pdf. The \
         document is described by a specification — a title and a list of sections — so the \
         result is reviewable before it exists. A spreadsheet gets a frozen header row, an \
         autofilter and live formulas; a Word document gets headings, paragraphs, bullet \
         lists and tables; a PDF gets a laid-out page. Write to a path inside the \
         workspace and tell the person where it is.",
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Where to write the document. The extension chooses the format: .xlsx, .docx or .pdf."
                },
                "title": {"type": "string", "description": "The document's title."},
                "sections": {
                    "type": "array",
                    "description": "The pieces of the document, in order.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {
                                "type": "string",
                                "enum": ["heading", "paragraph", "bullets", "table", "page_break", "image"]
                            },
                            "text": {"type": "string"},
                            "items": {"type": "array", "items": {"type": "string"}},
                            "headers": {"type": "array", "items": {"type": "string"}},
                            "rows": {
                                "type": "array",
                                "items": {"type": "array", "items": {"type": "string"}}
                            },
                            "path": {"type": "string"},
                            "caption": {"type": "string"}
                        },
                        "required": ["kind"]
                    }
                }
            },
            "required": ["path", "title", "sections"],
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(60_000)
    .with_max_output_bytes(16 * 1024)
    .with_categories(&["documents"])
}

/// Read a document from a path.
pub fn execute_parse(path: &Path) -> ToolOutput {
    match phoenix_documents::parse_path(path) {
        Ok(document) => {
            if document.text.trim().is_empty() {
                let mut notes = document.notes.clone();
                notes.push(
                    "the document produced no text. A scanned PDF has no text layer: render \
                     its pages and read them with a vision model"
                        .to_string(),
                );
                let structured = json!({
                    "format": document.format.as_str(),
                    "text": document.text,
                    "pages": document.pages,
                    "sheets": document.sheets,
                    "notes": notes,
                });
                return ToolOutput::ok(format!(
                    "Read the {} document, but it produced no text.",
                    document.format.as_str()
                ))
                .with_structured(structured);
            }
            let structured = json!({
                "format": document.format.as_str(),
                "text": document.text,
                "pages": document.pages,
                "sheets": document.sheets,
                "notes": document.notes,
            });
            ToolOutput::ok(document.text).with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Write a document from a specification.
pub fn execute_generate(path: &Path, arguments: &Value) -> ToolOutput {
    let Some(object) = arguments.as_object() else {
        return ToolOutput::error("arguments must be a JSON object");
    };
    let title = object
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let sections = object
        .get("sections")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let spec = match serde_json::from_value::<phoenix_documents::DocumentSpec>(json!({
        "title": title,
        "sections": sections,
    })) {
        Ok(spec) => spec,
        Err(error) => {
            return ToolOutput::error(format!("the document specification is malformed: {error}"))
        }
    };
    match phoenix_documents::generate(path, &spec) {
        Ok(()) => {
            let bytes = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            let structured = json!({
                "path": path.display().to_string(),
                "format": phoenix_documents::OutputFormat::of(path).map(|f| f.as_str()),
                "bytes": bytes,
                "sections": spec.sections.len(),
            });
            ToolOutput::ok(format!(
                "Wrote the {} document to {} ({} bytes).",
                structured["format"].as_str().unwrap_or("?"),
                path.display(),
                bytes
            ))
            .with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// The path an argument names, resolved inside the workspace.
pub fn resolve(root: &Path, arguments: &Value) -> Result<PathBuf, String> {
    let path = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "required string argument `path` is missing".to_string())?;
    if path.trim().is_empty() || path.len() > 4096 {
        return Err("`path` must be non-empty and at most 4096 bytes".to_string());
    }
    let candidate = Path::new(path);
    // An absolute path is refused on every platform, and the check does not rely on
    // `Path::is_absolute`, which does not recognise a POSIX path on Windows.
    let looks_absolute = candidate.is_absolute()
        || path.starts_with('/')
        || path.starts_with('\\')
        || candidate
            .components()
            .any(|component| matches!(component, std::path::Component::Prefix(_)));
    if looks_absolute {
        return Err("`path` must be relative to the workspace".to_string());
    }
    if candidate
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("`path` must not leave the workspace".to_string());
    }
    Ok(root.join(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_outside_the_workspace_is_refused() {
        let root = Path::new("/workspace");
        assert!(resolve(root, &json!({"path": "../secret"})).is_err());
        assert!(resolve(root, &json!({"path": "/etc/passwd"})).is_err());
        assert!(resolve(root, &json!({"path": "docs/a.md"})).is_ok());
    }

    #[test]
    fn a_missing_path_is_refused() {
        assert!(resolve(Path::new("/workspace"), &json!({})).is_err());
    }
}
