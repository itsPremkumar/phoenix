//! Shared validation for `SurrealDB` record identifiers supplied from outside
//! the system (tool arguments, API payloads). Both callers previously carried
//! byte-identical copies; the only difference was the label in the error text,
//! which is now a parameter so each caller keeps its exact message.

/// Validates an externally supplied record id, returning the trimmed id.
///
/// `label` names the field in the error text (e.g. `"record id"`,
/// `"record_id"`) so every caller keeps its historical message verbatim.
///
/// # Errors
///
/// Returns an error when the trimmed id is empty or when it contains a
/// backtick, a backslash or a newline.
pub fn safe_record_id_checked<'a>(id: &'a str, label: &str) -> Result<&'a str, String> {
    if id.trim().is_empty() {
        return Err(format!("{label} is required"));
    }
    if id.contains('`') || id.contains('\\') || id.contains('\n') {
        return Err(format!("{label} contains unsupported characters"));
    }
    Ok(id)
}
