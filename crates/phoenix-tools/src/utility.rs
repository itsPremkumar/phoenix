//! Small deterministic utilities that do not reach a provider or the network.
//!
//! These are the "breadth" tools: filesystem verbs that are too narrow for `fs_write`, and
//! pure text/time/UUID/URL helpers. They are advertised only when their prerequisites are
//! configured (`fs_*` needs a workspace jail), and every path goes through the same
//! [`PathJail`] as the rest of the built-ins.

use base64::Engine as _;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_security::PathJail;
use serde_json::{json, Map, Value};
use sha1::Digest as _;
use sha2::Digest as _;

/// The largest file `fs_checksum` and `fs_copy` will read.
const MAX_UTILITY_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// The largest text any pure-text tool will hash, encode or match.
const MAX_TEXT_BYTES: usize = 256 * 1024;

pub const FS_STAT_TOOL: &str = "fs_stat";
pub const FS_MKDIR_TOOL: &str = "fs_mkdir";
pub const FS_COPY_TOOL: &str = "fs_copy";
pub const FS_MOVE_TOOL: &str = "fs_move";
pub const FS_DELETE_TOOL: &str = "fs_delete";
pub const FS_CHECKSUM_TOOL: &str = "fs_checksum";
pub const BASE64_TOOL: &str = "text_base64";
pub const HASH_TOOL: &str = "text_hash";
pub const JSON_QUERY_TOOL: &str = "text_json_query";
pub const REGEX_TOOL: &str = "text_regex";
pub const TIME_TOOL: &str = "time_now";
pub const UUID_TOOL: &str = "uuid_generate";
pub const URL_TOOL: &str = "url_inspect";

const ALL_TOOLS: &[&str] = &[
    FS_STAT_TOOL,
    FS_MKDIR_TOOL,
    FS_COPY_TOOL,
    FS_MOVE_TOOL,
    FS_DELETE_TOOL,
    FS_CHECKSUM_TOOL,
    BASE64_TOOL,
    HASH_TOOL,
    JSON_QUERY_TOOL,
    REGEX_TOOL,
    TIME_TOOL,
    UUID_TOOL,
    URL_TOOL,
];

/// Whether `name` belongs to this module. Used by the registry dispatch.
pub fn is_tool(name: &str) -> bool {
    ALL_TOOLS.contains(&name)
}

/// The tools this module contributes.
///
/// The whole group belongs to the workspace toolkit: the filesystem verbs need the jail, and
/// the pure-text helpers are the rest of the same set. It is advertised as a unit, so a
/// registry without a workspace has no utilities at all and a registry that mounts the
/// filesystem plugin cannot register the same name twice.
pub fn specs(workspace_available: bool) -> Vec<ToolSpec> {
    if !workspace_available {
        return Vec::new();
    }
    let mut specs = Vec::new();
    {
        specs.push(
            ToolSpec::new(
                FS_STAT_TOOL,                "Describe a workspace path: file or directory, byte size, read-only flag and modification time.",
                json!({"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative path"}},"required":["path"],"additionalProperties":false}),
                RiskLevel::ReadOnly,
            )
            .with_timeout_ms(10_000)
            .with_max_output_bytes(4 * 1024)
            .with_categories(&["workspace", "filesystem"])
            .with_idempotent(true),
        );
        specs.push(
            ToolSpec::new(
                FS_MKDIR_TOOL,
                "Create a directory inside a configured workspace root, including missing parents. An existing directory is not an error.",
                json!({"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative directory path"}},"required":["path"],"additionalProperties":false}),
                RiskLevel::Mutating,
            )
            .with_timeout_ms(30_000)
            .with_max_output_bytes(4 * 1024)
            .with_categories(&["workspace", "filesystem"]),
        );
        specs.push(
            ToolSpec::new(
                FS_COPY_TOOL,
                "Copy one file inside the workspace. The source and destination must both resolve inside a configured root; an existing destination is overwritten.",
                json!({"type":"object","properties":{"from":{"type":"string","description":"Source file"},"to":{"type":"string","description":"Destination file"}},"required":["from","to"],"additionalProperties":false}),
                RiskLevel::Mutating,
            )
            .with_timeout_ms(30_000)
            .with_max_output_bytes(4 * 1024)
            .with_categories(&["workspace", "filesystem"]),
        );
        specs.push(
            ToolSpec::new(
                FS_MOVE_TOOL,
                "Move or rename one path inside the workspace. An existing destination is refused rather than overwritten.",
                json!({"type":"object","properties":{"from":{"type":"string","description":"Source path"},"to":{"type":"string","description":"Destination path"}},"required":["from","to"],"additionalProperties":false}),
                RiskLevel::Mutating,
            )
            .with_timeout_ms(30_000)
            .with_max_output_bytes(4 * 1024)
            .with_categories(&["workspace", "filesystem"]),
        );
        specs.push(
            ToolSpec::new(
                FS_DELETE_TOOL,
                "Delete one file, or one empty directory, inside the workspace. A non-empty directory and a workspace root are refused.",
                json!({"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative path"}},"required":["path"],"additionalProperties":false}),
                RiskLevel::Destructive,
            )
            .with_timeout_ms(30_000)
            .with_max_output_bytes(4 * 1024)
            .with_categories(&["workspace", "filesystem"]),
        );
        specs.push(
            ToolSpec::new(
                FS_CHECKSUM_TOOL,
                "Compute the SHA-256 digest of one workspace file, up to 8 MiB.",
                json!({"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative file path"}},"required":["path"],"additionalProperties":false}),
                RiskLevel::ReadOnly,
            )
            .with_timeout_ms(30_000)
            .with_max_output_bytes(2 * 1024)
            .with_categories(&["workspace", "filesystem"])
            .with_idempotent(true),
        );
    }
    specs.extend([
        ToolSpec::new(
            BASE64_TOOL,
            "Encode UTF-8 text as standard base64, or decode base64 back to UTF-8 text.",
            json!({"type":"object","properties":{"mode":{"type":"string","enum":["encode","decode"],"description":"Which direction to convert"},"text":{"type":"string","description":"Input; at most 256 KiB"}},"required":["mode","text"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(512 * 1024)
        .with_categories(&["text"])
        .with_idempotent(true),
        ToolSpec::new(
            HASH_TOOL,
            "Hash UTF-8 text with SHA-256 (default) or SHA-1 and return the lowercase hex digest.",
            json!({"type":"object","properties":{"text":{"type":"string","description":"Input; at most 256 KiB"},"algorithm":{"type":"string","enum":["sha256","sha1"],"description":"Hash algorithm; defaults to sha256"}},"required":["text"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(2 * 1024)
        .with_categories(&["text"])
        .with_idempotent(true),
        ToolSpec::new(
            JSON_QUERY_TOOL,
            "Parse a JSON document and return the value at an RFC 6901 JSON Pointer (the empty pointer is the whole document).",
            json!({"type":"object","properties":{"json":{"type":"string","description":"JSON document"},"pointer":{"type":"string","description":"RFC 6901 pointer, e.g. /items/0/name"}},"required":["json","pointer"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(32 * 1024)
        .with_categories(&["text"])
        .with_idempotent(true),
        ToolSpec::new(
            REGEX_TOOL,
            "Find up to `limit` non-overlapping matches of a regular expression in text and return their byte spans.",
            json!({"type":"object","properties":{"pattern":{"type":"string","description":"Rust regular expression"},"text":{"type":"string","description":"Text to search; at most 256 KiB"},"limit":{"type":"integer","description":"Maximum matches; defaults to 20, at most 100"}},"required":["pattern","text"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["text"])
        .with_idempotent(true),
        ToolSpec::new(
            TIME_TOOL,
            "Return the current UTC time as Unix seconds, RFC 3339 and a calendar date.",
            json!({"type":"object","properties":{},"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(5_000)
        .with_max_output_bytes(1024)
        .with_categories(&["time"])
        .with_idempotent(true),
        ToolSpec::new(
            UUID_TOOL,
            "Generate one or more random version-4 UUIDs.",
            json!({"type":"object","properties":{"count":{"type":"integer","description":"How many to generate; defaults to 1, at most 16"}},"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(5_000)
        .with_max_output_bytes(2 * 1024)
        .with_categories(&["utility"])
        .with_idempotent(true),
        ToolSpec::new(
            URL_TOOL,
            "Parse a URL and return its scheme, host, port, path, query and fragment without making a request. User information is omitted.",
            json!({"type":"object","properties":{"url":{"type":"string","description":"URL to inspect; at most 8192 bytes"}},"required":["url"],"additionalProperties":false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(5_000)
        .with_max_output_bytes(4 * 1024)
        .with_categories(&["web", "text"])
        .with_idempotent(true),
    ]);
    specs
}

/// Execute one utility tool. Callers must have checked [`is_tool`] first.
pub fn execute(name: &str, arguments: &Value, jail: Option<&PathJail>) -> ToolOutput {
    let Some(object) = arguments.as_object() else {
        return ToolOutput::error("arguments must be a JSON object");
    };
    match name {
        FS_STAT_TOOL => fs_stat(object, jail),
        FS_MKDIR_TOOL => fs_mkdir(object, jail),
        FS_COPY_TOOL => fs_copy(object, jail),
        FS_MOVE_TOOL => fs_move(object, jail),
        FS_DELETE_TOOL => fs_delete(object, jail),
        FS_CHECKSUM_TOOL => fs_checksum(object, jail),
        BASE64_TOOL => text_base64(object),
        HASH_TOOL => text_hash(object),
        JSON_QUERY_TOOL => text_json_query(object),
        REGEX_TOOL => text_regex(object),
        TIME_TOOL => time_now(),
        UUID_TOOL => uuid_generate(object),
        URL_TOOL => url_inspect(object),
        other => ToolOutput::error(format!("`{other}` is not a utility tool")),
    }
}

fn required<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str, ToolOutput> {
    match object.get(key).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ToolOutput::error(format!(
            "`{key}` must be a non-empty string"
        ))),
    }
}

fn configured_jail(jail: Option<&PathJail>) -> Result<&PathJail, ToolOutput> {
    jail.ok_or_else(|| ToolOutput::error("no workspace roots are configured"))
}

fn fs_stat(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let path = match required(object, "path") {
        Ok(path) => path,
        Err(error) => return error,
    };
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let resolved = match jail.resolve_existing(path) {
        Ok(resolved) => resolved,
        Err(error) => return ToolOutput::error(format!("cannot resolve `{path}`: {error}")),
    };
    let metadata = match std::fs::metadata(&resolved) {
        Ok(metadata) => metadata,
        Err(error) => return ToolOutput::error(format!("cannot stat `{path}`: {error}")),
    };
    let kind = if metadata.is_file() {
        "file"
    } else if metadata.is_dir() {
        "dir"
    } else {
        "other"
    };
    let modified = metadata
        .modified()
        .ok()
        .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339());
    let bytes = metadata.len();
    ToolOutput::ok(format!("{kind} {path} ({bytes} bytes)")).with_structured(json!({
        "path": path,
        "kind": kind,
        "bytes": bytes,
        "readonly": metadata.permissions().readonly(),
        "modified": modified,
    }))
}

fn fs_mkdir(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let path = match required(object, "path") {
        Ok(path) => path,
        Err(error) => return error,
    };
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let resolved = match jail.resolve_for_write(path) {
        Ok(resolved) => resolved,
        Err(error) => return ToolOutput::error(format!("cannot create `{path}`: {error}")),
    };
    if resolved.exists() && !resolved.is_dir() {
        return ToolOutput::error(format!("`{path}` exists and is not a directory"));
    }
    let existed = resolved.is_dir();
    match std::fs::create_dir_all(&resolved) {
        Ok(()) => ToolOutput::ok(if existed {
            format!("Directory {path} already exists.")
        } else {
            format!("Created directory {path}.")
        })
        .with_structured(json!({"path": path, "created": !existed})),
        Err(error) => ToolOutput::error(format!("cannot create `{path}`: {error}")),
    }
}

fn fs_copy(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let (Some(from), Some(to)) = (
        object.get("from").and_then(Value::as_str),
        object.get("to").and_then(Value::as_str),
    ) else {
        return ToolOutput::error("`from` and `to` must be non-empty strings");
    };
    if from.trim().is_empty() || to.trim().is_empty() {
        return ToolOutput::error("`from` and `to` must be non-empty strings");
    }
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let source = match jail.resolve_existing(from) {
        Ok(source) => source,
        Err(error) => return ToolOutput::error(format!("cannot resolve `{from}`: {error}")),
    };
    let target = match jail.resolve_for_write(to) {
        Ok(target) => target,
        Err(error) => return ToolOutput::error(format!("cannot write `{to}`: {error}")),
    };
    let metadata = match std::fs::metadata(&source) {
        Ok(metadata) => metadata,
        Err(error) => return ToolOutput::error(format!("cannot stat `{from}`: {error}")),
    };
    if !metadata.is_file() {
        return ToolOutput::error("`from` must be a regular file");
    }
    if metadata.len() > MAX_UTILITY_FILE_BYTES {
        return ToolOutput::error("`from` must be at most 8 MiB");
    }
    if target.is_dir() {
        return ToolOutput::error("`to` must not be an existing directory");
    }
    match std::fs::copy(&source, &target) {
        Ok(bytes) => ToolOutput::ok(format!("Copied {from} to {to} ({bytes} bytes)."))
            .with_structured(json!({"from": from, "to": to, "bytes": bytes})),
        Err(error) => ToolOutput::error(format!("cannot copy `{from}` to `{to}`: {error}")),
    }
}

fn fs_move(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let (Some(from), Some(to)) = (
        object.get("from").and_then(Value::as_str),
        object.get("to").and_then(Value::as_str),
    ) else {
        return ToolOutput::error("`from` and `to` must be non-empty strings");
    };
    if from.trim().is_empty() || to.trim().is_empty() {
        return ToolOutput::error("`from` and `to` must be non-empty strings");
    }
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let source = match jail.resolve_existing(from) {
        Ok(source) => source,
        Err(error) => return ToolOutput::error(format!("cannot resolve `{from}`: {error}")),
    };
    let target = match jail.resolve_for_write(to) {
        Ok(target) => target,
        Err(error) => return ToolOutput::error(format!("cannot write `{to}`: {error}")),
    };
    if target.exists() {
        return ToolOutput::error(format!("`{to}` already exists; refusing to overwrite"));
    }
    match std::fs::rename(&source, &target) {
        Ok(()) => ToolOutput::ok(format!("Moved {from} to {to}."))
            .with_structured(json!({"from": from, "to": to})),
        Err(error) => ToolOutput::error(format!("cannot move `{from}` to `{to}`: {error}")),
    }
}

fn fs_delete(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let path = match required(object, "path") {
        Ok(path) => path,
        Err(error) => return error,
    };
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let resolved = match jail.resolve_existing(path) {
        Ok(resolved) => resolved,
        Err(error) => return ToolOutput::error(format!("cannot resolve `{path}`: {error}")),
    };
    if jail.roots().iter().any(|root| root == &resolved) {
        return ToolOutput::error("refusing to delete a workspace root");
    }
    let metadata = match std::fs::metadata(&resolved) {
        Ok(metadata) => metadata,
        Err(error) => return ToolOutput::error(format!("cannot stat `{path}`: {error}")),
    };
    let kind = if metadata.is_dir() { "dir" } else { "file" };
    let result = if metadata.is_dir() {
        std::fs::remove_dir(&resolved)
    } else {
        std::fs::remove_file(&resolved)
    };
    match result {
        Ok(()) => ToolOutput::ok(format!("Deleted {kind} {path}."))
            .with_structured(json!({"path": path, "kind": kind})),
        Err(error) => ToolOutput::error(format!("cannot delete `{path}`: {error}")),
    }
}

fn fs_checksum(object: &Map<String, Value>, jail: Option<&PathJail>) -> ToolOutput {
    let path = match required(object, "path") {
        Ok(path) => path,
        Err(error) => return error,
    };
    let jail = match configured_jail(jail) {
        Ok(jail) => jail,
        Err(error) => return error,
    };
    let resolved = match jail.resolve_existing(path) {
        Ok(resolved) => resolved,
        Err(error) => return ToolOutput::error(format!("cannot resolve `{path}`: {error}")),
    };
    let metadata = match std::fs::metadata(&resolved) {
        Ok(metadata) => metadata,
        Err(error) => return ToolOutput::error(format!("cannot stat `{path}`: {error}")),
    };
    if !metadata.is_file() {
        return ToolOutput::error("`path` must be a regular file");
    }
    if metadata.len() > MAX_UTILITY_FILE_BYTES {
        return ToolOutput::error("`path` must be at most 8 MiB");
    }
    let bytes = match std::fs::read(&resolved) {
        Ok(bytes) => bytes,
        Err(error) => return ToolOutput::error(format!("cannot read `{path}`: {error}")),
    };
    let digest = hex::encode(sha2::Sha256::digest(&bytes));
    ToolOutput::ok(format!("sha256 {digest}  {path}")).with_structured(json!({
        "path": path,
        "bytes": bytes.len(),
        "sha256": digest,
    }))
}

fn text_base64(object: &Map<String, Value>) -> ToolOutput {
    let mode = match required(object, "mode") {
        Ok(mode) => mode,
        Err(error) => return error,
    };
    let text = match object.get("text").and_then(Value::as_str) {
        Some(text) => text,
        None => return ToolOutput::error("`text` must be a string"),
    };
    if text.len() > MAX_TEXT_BYTES {
        return ToolOutput::error("`text` must be at most 256 KiB");
    }
    match mode {
        "encode" => {
            let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
            ToolOutput::ok(encoded.clone()).with_structured(json!({
                "mode": "encode",
                "bytes": text.len(),
                "text": encoded,
            }))
        }
        "decode" => {
            let decoded = match base64::engine::general_purpose::STANDARD.decode(text.as_bytes()) {
                Ok(decoded) => decoded,
                Err(error) => return ToolOutput::error(format!("invalid base64: {error}")),
            };
            let decoded = match String::from_utf8(decoded) {
                Ok(decoded) => decoded,
                Err(_) => return ToolOutput::error("the decoded bytes are not UTF-8 text"),
            };
            ToolOutput::ok(decoded.clone()).with_structured(json!({
                "mode": "decode",
                "bytes": decoded.len(),
                "text": decoded,
            }))
        }
        other => ToolOutput::error(format!(
            "`mode` must be `encode` or `decode`, not `{other}`"
        )),
    }
}

fn text_hash(object: &Map<String, Value>) -> ToolOutput {
    let text = match object.get("text").and_then(Value::as_str) {
        Some(text) => text,
        None => return ToolOutput::error("`text` must be a string"),
    };
    if text.len() > MAX_TEXT_BYTES {
        return ToolOutput::error("`text` must be at most 256 KiB");
    }
    let algorithm = object
        .get("algorithm")
        .and_then(Value::as_str)
        .unwrap_or("sha256");
    let digest = match algorithm {
        "sha256" => hex::encode(sha2::Sha256::digest(text.as_bytes())),
        "sha1" => hex::encode(sha1::Sha1::digest(text.as_bytes())),
        other => return ToolOutput::error(format!("unsupported hash algorithm `{other}`")),
    };
    ToolOutput::ok(format!("{algorithm} {digest}")).with_structured(json!({
        "algorithm": algorithm,
        "bytes": text.len(),
        "digest": digest,
    }))
}

fn text_json_query(object: &Map<String, Value>) -> ToolOutput {
    let document = match object.get("json").and_then(Value::as_str) {
        Some(document) => document,
        None => return ToolOutput::error("`json` must be a string"),
    };
    let pointer = match object.get("pointer").and_then(Value::as_str) {
        Some(pointer) => pointer,
        None => return ToolOutput::error("`pointer` must be a string"),
    };
    if document.len() > MAX_TEXT_BYTES {
        return ToolOutput::error("`json` must be at most 256 KiB");
    }
    let value: Value = match serde_json::from_str(document) {
        Ok(value) => value,
        Err(error) => return ToolOutput::error(format!("invalid JSON: {error}")),
    };
    let Some(selected) = value.pointer(pointer) else {
        return ToolOutput::error(format!("no value at pointer `{pointer}`"));
    };
    let rendered = serde_json::to_string_pretty(selected).unwrap_or_default();
    ToolOutput::ok(rendered).with_structured(json!({
        "pointer": pointer,
        "value": selected,
    }))
}

fn text_regex(object: &Map<String, Value>) -> ToolOutput {
    let pattern = match required(object, "pattern") {
        Ok(pattern) => pattern,
        Err(error) => return error,
    };
    let text = match object.get("text").and_then(Value::as_str) {
        Some(text) => text,
        None => return ToolOutput::error("`text` must be a string"),
    };
    if text.len() > MAX_TEXT_BYTES {
        return ToolOutput::error("`text` must be at most 256 KiB");
    }
    let limit = object
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 100) as usize;
    let compiled = match regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
    {
        Ok(compiled) => compiled,
        Err(error) => return ToolOutput::error(format!("invalid regular expression: {error}")),
    };
    let mut matches = Vec::new();
    let mut truncated = false;
    for found in compiled.find_iter(text) {
        if matches.len() == limit {
            truncated = true;
            break;
        }
        matches.push(json!({
            "start": found.start(),
            "end": found.end(),
            "text": found.as_str(),
        }));
    }
    ToolOutput::ok(format!(
        "{} match(es){}",
        matches.len(),
        if truncated { " (truncated)" } else { "" }
    ))
    .with_structured(json!({
        "matches": matches,
        "count": matches.len(),
        "truncated": truncated,
    }))
}

fn time_now() -> ToolOutput {
    let now = chrono::Utc::now();
    ToolOutput::ok(now.to_rfc3339()).with_structured(json!({
        "unix": now.timestamp(),
        "rfc3339": now.to_rfc3339(),
        "date": now.format("%Y-%m-%d").to_string(),
    }))
}

fn uuid_generate(object: &Map<String, Value>) -> ToolOutput {
    let count = object
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 16) as usize;
    let uuids: Vec<String> = (0..count)
        .map(|_| uuid::Uuid::new_v4().to_string())
        .collect();
    ToolOutput::ok(uuids.join("\n")).with_structured(json!({"uuids": uuids}))
}

fn url_inspect(object: &Map<String, Value>) -> ToolOutput {
    let raw = match required(object, "url") {
        Ok(raw) => raw,
        Err(error) => return error,
    };
    if raw.len() > 8192 {
        return ToolOutput::error("`url` must be at most 8192 bytes");
    }
    let parsed = match url::Url::parse(raw) {
        Ok(parsed) => parsed,
        Err(error) => return ToolOutput::error(format!("invalid URL: {error}")),
    };
    ToolOutput::ok(format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or(""),
        parsed.path()
    ))
    .with_structured(json!({
        "scheme": parsed.scheme(),
        "host": parsed.host_str(),
        "port": parsed.port(),
        "path": parsed.path(),
        "query": parsed.query(),
        "fragment": parsed.fragment(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let root = tempdir().unwrap();
        let jail = PathJail::single(root.path()).unwrap();
        (root, jail)
    }

    #[test]
    fn filesystem_utilities_round_trip_inside_the_jail() {
        let (root, jail) = jail();
        std::fs::write(root.path().join("one.txt"), b"hello").unwrap();

        assert!(!execute(FS_STAT_TOOL, &json!({"path":"one.txt"}), Some(&jail)).is_error);
        assert!(!execute(FS_MKDIR_TOOL, &json!({"path":"nested/dir"}), Some(&jail)).is_error);
        assert!(
            !execute(
                FS_COPY_TOOL,
                &json!({"from":"one.txt","to":"nested/dir/two.txt"}),
                Some(&jail)
            )
            .is_error
        );
        let checksum = execute(FS_CHECKSUM_TOOL, &json!({"path":"one.txt"}), Some(&jail));
        assert!(!checksum.is_error);
        assert!(checksum.content.contains("sha256 "));
        assert!(
            !execute(
                FS_MOVE_TOOL,
                &json!({"from":"one.txt","to":"three.txt"}),
                Some(&jail)
            )
            .is_error
        );
        assert!(root.path().join("three.txt").exists());
        assert!(!root.path().join("one.txt").exists());
        assert!(!execute(FS_DELETE_TOOL, &json!({"path":"three.txt"}), Some(&jail)).is_error);
        assert!(
            !execute(
                FS_DELETE_TOOL,
                &json!({"path":"nested/dir/two.txt"}),
                Some(&jail)
            )
            .is_error
        );
        assert!(!execute(FS_DELETE_TOOL, &json!({"path":"nested/dir"}), Some(&jail)).is_error);

        // Every path helper is jailed.
        for tool in [FS_STAT_TOOL, FS_DELETE_TOOL, FS_CHECKSUM_TOOL] {
            let output = execute(tool, &json!({"path":"../outside"}), Some(&jail));
            assert!(output.is_error, "{tool} accepted an escaping path");
        }
        assert!(
            execute(
                FS_COPY_TOOL,
                &json!({"from":"one.txt","to":"../x"}),
                Some(&jail)
            )
            .is_error
        );
    }

    #[test]
    fn deleting_a_workspace_root_is_refused() {
        let (_root, jail) = jail();
        let output = execute(FS_DELETE_TOOL, &json!({"path":"."}), Some(&jail));
        assert!(output.is_error);
        assert!(output.content.contains("workspace root"));
    }

    #[test]
    fn the_text_tools_are_deterministic() {
        let encoded = execute(BASE64_TOOL, &json!({"mode":"encode","text":"hello"}), None);
        assert_eq!(encoded.structured.unwrap()["text"], "aGVsbG8=");
        let decoded = execute(
            BASE64_TOOL,
            &json!({"mode":"decode","text":"aGVsbG8="}),
            None,
        );
        assert_eq!(decoded.structured.unwrap()["text"], "hello");
        assert!(execute(BASE64_TOOL, &json!({"mode":"decode","text":"!"}), None).is_error);

        let hashed = execute(HASH_TOOL, &json!({"text":"abc"}), None);
        assert_eq!(
            hashed.structured.unwrap()["digest"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let sha1 = execute(HASH_TOOL, &json!({"text":"abc","algorithm":"sha1"}), None);
        assert_eq!(
            sha1.structured.unwrap()["digest"],
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );

        let query = execute(
            JSON_QUERY_TOOL,
            &json!({"json":"{\"a\":[{\"b\":42}]}","pointer":"/a/0/b"}),
            None,
        );
        assert_eq!(query.structured.unwrap()["value"], 42);
        assert!(
            execute(
                JSON_QUERY_TOOL,
                &json!({"json":"{}","pointer":"/missing"}),
                None
            )
            .is_error
        );

        let regex = execute(
            REGEX_TOOL,
            &json!({"pattern":"a+","text":"caaab","limit":1}),
            None,
        );
        let structured = regex.structured.unwrap();
        assert_eq!(structured["count"], 1);
        assert_eq!(structured["matches"][0]["text"], "aaa");
    }

    #[test]
    fn the_small_tools_are_bounded_and_offline() {
        let time = execute(TIME_TOOL, &json!({}), None);
        assert!(!time.is_error);
        assert!(time.structured.unwrap()["unix"].as_i64().unwrap() > 0);

        let uuids = execute(UUID_TOOL, &json!({"count":20}), None);
        assert!(!uuids.is_error);
        assert_eq!(
            uuids.structured.unwrap()["uuids"].as_array().unwrap().len(),
            16
        );

        let url = execute(
            URL_TOOL,
            &json!({"url":"https://example.com/a?b=1#c"}),
            None,
        );
        let structured = url.structured.unwrap();
        assert_eq!(structured["scheme"], "https");
        assert_eq!(structured["host"], "example.com");
        assert_eq!(structured["query"], "b=1");
        assert!(execute(URL_TOOL, &json!({"url":"not a url"}), None).is_error);
    }

    #[test]
    fn every_advertised_utility_has_a_handler() {
        let specs = specs(true);
        assert_eq!(specs.len(), ALL_TOOLS.len());
        for spec in &specs {
            assert!(is_tool(&spec.name), "{} has no dispatch", spec.name);
        }
    }

    #[test]
    fn the_group_is_advertised_only_with_a_workspace() {
        // The whole group belongs to the workspace toolkit, so a registry without a
        // workspace has no utilities at all.
        assert!(specs(false).is_empty());
        assert_eq!(specs(true).len(), ALL_TOOLS.len());
    }
}
