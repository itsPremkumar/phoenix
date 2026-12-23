use std::path::{Path, PathBuf};

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

#[must_use]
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

#[must_use]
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

#[must_use]
pub fn execute_parse(path: &Path) -> ToolOutput {
    match crate::parse_path(path) {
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
    let spec = match serde_json::from_value::<crate::DocumentSpec>(json!({
        "title": title,
        "sections": sections,
    })) {
        Ok(spec) => spec,
        Err(error) => {
            return ToolOutput::error(format!("the document specification is malformed: {error}"))
        }
    };
    match crate::generate(path, &spec) {
        Ok(()) => {
            let bytes = std::fs::metadata(path).map_or(0, |meta| meta.len());
            let structured = json!({
                "path": path.display().to_string(),
                "format": crate::OutputFormat::of(path).map(|f| f.as_str()),
                "bytes": bytes,
                "sections": spec.sections.len(),
            });
            ToolOutput::ok(format!(
                "Wrote the {} document to {} ({} bytes).",
                structured
                    .get("format")
                    .and_then(Value::as_str)
                    .unwrap_or("?"),
                path.display(),
                bytes
            ))
            .with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// # Errors
///
/// Returns an error when `path` is missing, empty, too long, absolute, escapes
/// the workspace root (including through a symbolic link or junction), or
/// cannot be resolved against the filesystem.
pub fn resolve(root: &Path, arguments: &Value) -> Result<PathBuf, String> {
    let path = arguments
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "required string argument `path` is missing".to_string())?;
    if path.trim().is_empty() || path.len() > 4096 {
        return Err("`path` must be non-empty and at most 4096 bytes".to_string());
    }
    let candidate = Path::new(path);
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
    let root = std::fs::canonicalize(root)
        .map_err(|error| format!("the workspace root cannot be resolved: {error}"))?;
    let joined = root.join(candidate);
    let resolved = match std::fs::canonicalize(&joined) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // The file does not exist yet (a write): resolve its parent so a
            // link in the middle of the path cannot smuggle the write out.
            let parent = joined
                .parent()
                .ok_or_else(|| "`path` has no parent directory".to_string())?;
            let parent = std::fs::canonicalize(parent)
                .map_err(|error| format!("the parent of `path` cannot be resolved: {error}"))?;
            let file_name = joined
                .file_name()
                .ok_or_else(|| "`path` has no file name".to_string())?;
            let target = parent.join(file_name);
            // The file itself does not exist, but a dangling link at the last
            // component would still be followed by a write: refuse anything
            // that exists there.
            match std::fs::symlink_metadata(&target) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Ok(_) => return Err("`path` must not be a symbolic link".to_string()),
                Err(error) => return Err(format!("`path` cannot be resolved: {error}")),
            }
            target
        }
        Err(error) => return Err(format!("`path` cannot be resolved: {error}")),
    };
    if !resolved.starts_with(&root) {
        return Err("`path` must stay inside the workspace".to_string());
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> std::io::Result<PathBuf> {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-documents-resolve-{label}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn a_path_outside_the_workspace_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("jail")?;
        assert!(resolve(&root, &json!({"path": "../secret"})).is_err());
        assert!(resolve(&root, &json!({"path": "/etc/passwd"})).is_err());
        std::fs::create_dir_all(root.join("docs"))?;
        resolve(&root, &json!({"path": "docs/a.md"}))?;
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn a_missing_path_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let root = temp_root("missing")?;
        assert!(resolve(&root, &json!({})).is_err());
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_link_that_escapes_the_workspace_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let base = temp_root("escape")?;
        let root = base.join("workspace");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root)?;
        std::fs::create_dir_all(&outside)?;
        std::fs::write(outside.join("secret.txt"), b"secret")?;

        let link = root.join("link");
        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&outside, &link);
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_dir(&outside, &link);
        if created.is_err() {
            // Creating links needs a privilege this environment may deny.
            std::fs::remove_dir_all(&base)?;
            return Ok(());
        }
        assert!(resolve(&root, &json!({"path": "link/secret.txt"})).is_err());
        assert!(resolve(&root, &json!({"path": "link/new.txt"})).is_err());

        let dangling = root.join("dangling.txt");
        #[cfg(unix)]
        let dangling_created = std::os::unix::fs::symlink(outside.join("missing.txt"), &dangling);
        #[cfg(windows)]
        let dangling_created =
            std::os::windows::fs::symlink_file(outside.join("missing.txt"), &dangling);
        if dangling_created.is_ok() {
            assert!(resolve(&root, &json!({"path": "dangling.txt"})).is_err());
        }
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }
}
