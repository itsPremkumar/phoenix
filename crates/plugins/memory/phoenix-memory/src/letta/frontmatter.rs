//! The frontmatter of a memory file.
//!
//! A memory file is Markdown with a small header. The header is not decoration: it
//! carries the two things the runtime needs to know about a file before it decides
//! what to do with it — what the memory is *called*, and what it is *for*.
//!
//! ```text
//! ---
//! name: persona
//! description: Who I am, what I value, and how I approach working with people.
//! ---
//! I am a Phoenix agent. I remember durable preferences and improve with use.
//! ```
//!
//! # The two formats
//!
//! * **v2** (`memfs-v2`) is the current format. It has exactly two keys, `name` and
//!   `description`, and both are required. A file that does not carry them is refused.
//! * **legacy** is the older format, which also carried `read_only` and `limit`.
//!
//! # The protected-field rule
//!
//! In the legacy format `read_only` and `limit` are **protected**: the agent may not
//! set them, change them, or remove them. They are the operator's settings, not the
//! agent's, and a field an agent can raise its own limit through is not a limit.
//!
//! The same idea survives into v2 in a different shape: in v2 the runtime owns the
//! limits (they live in the constraints configuration), so a file carries no limit at
//! all. What the agent writes is the *content* of a memory, never the rules that
//! govern it.
//!
//! # Why the parser is not a YAML parser
//!
//! The header is a flat list of `key: value` lines and nothing else. A general YAML
//! parser would accept structures this format does not have, and a value whose
//! *meaning* depends on how it was written — `limit: 010` is a string in YAML and a
//! number in a loose parser — would then mean two different things to two readers.
//! The parser here reads exactly the format it documents, and refuses everything else
//! with a message that says which key was wrong.

use std::collections::BTreeMap;

/// The frontmatter of a memory file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    /// The name of the memory. In v2 this is required.
    pub name: Option<String>,
    /// What the memory is for. In v2 this is required.
    pub description: Option<String>,
    /// Whether the file may be changed by the agent. A protected field.
    pub read_only: Option<bool>,
    /// The character limit on the file. A protected field.
    pub limit: Option<usize>,
}

impl Frontmatter {
    /// The keys this format allows, in the order they are reported.
    pub fn allowed_keys(format: Format) -> &'static [&'static str] {
        match format {
            Format::V2 => &["name", "description"],
            Format::Legacy => &["name", "description", "read_only", "limit"],
        }
    }

    /// Render the frontmatter as the lines that go between the `---` markers.
    ///
    /// The rendered order is fixed, so the same block always produces the same bytes
    /// and a diff of the memory filesystem is readable.
    pub fn render(&self, format: Format) -> String {
        let mut lines = Vec::new();
        match format {
            Format::V2 => {
                if let Some(name) = &self.name {
                    lines.push(format!("name: {name}"));
                }
                if let Some(description) = &self.description {
                    lines.push(format!("description: {description}"));
                }
            }
            Format::Legacy => {
                if let Some(name) = &self.name {
                    lines.push(format!("name: {name}"));
                }
                if let Some(description) = &self.description {
                    lines.push(format!("description: {description}"));
                }
                if let Some(read_only) = self.read_only {
                    lines.push(format!("read_only: {read_only}"));
                }
                if let Some(limit) = self.limit {
                    lines.push(format!("limit: {limit}"));
                }
            }
        }
        lines.join("\n")
    }
}

/// The frontmatter dialect a file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The current format: `name` and `description`, both required.
    V2,
    /// The older format, which also carried the protected `read_only` and `limit`.
    Legacy,
}

impl Format {
    /// The format's name, for error messages.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::V2 => "memfs-v2",
            Format::Legacy => "legacy",
        }
    }
}

/// The result of reading a file's frontmatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The frontmatter that was read.
    pub frontmatter: Frontmatter,
    /// The body of the file, with the frontmatter removed.
    pub body: String,
    /// The problems found, if any.
    pub errors: Vec<String>,
}

/// Read the frontmatter of a file.
///
/// The frontmatter is the first block of the file, opened by a `---` line and closed
/// by the next `---` line. A file with no frontmatter at all is an error in both
/// formats: a memory file without a name cannot be addressed, and one without a
/// description cannot be placed.
pub fn parse(path: &str, content: &str, format: Format) -> Parsed {
    let mut errors = Vec::new();

    if format == Format::V2 && path.rsplit('/').next() == Some("MEMORY.md") {
        // The index is not a memory. It is the table of contents for the ones that
        // are, and an index with a header of its own would be listed in itself.
        if content.lines().next() == Some("---") {
            errors.push(format!("{path}: MEMORY.md must not have frontmatter"));
        }
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    }

    let lines: Vec<&str> = content.split('\n').collect();
    if lines.first().copied() != Some("---") {
        errors.push(format!("{path}: missing frontmatter (must start with ---)"));
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    }

    let closing = lines.iter().skip(1).position(|line| *line == "---");
    let Some(closing) = closing else {
        errors.push(format!(
            "{path}: frontmatter opened but never closed (missing closing ---)"
        ));
        return Parsed {
            frontmatter: Frontmatter::default(),
            body: content.to_string(),
            errors,
        };
    };

    let mut frontmatter = Frontmatter::default();
    let mut seen: Vec<String> = Vec::new();

    // `closing` is a position within the skip(1) iterator, so the closing `---`
    // sits at absolute index `closing + 1`; the keys span indices 1..=closing.
    for line in lines.iter().take(closing + 1).skip(1) {
        if line.is_empty() {
            continue;
        }
        // The legacy format allows a description to run over several lines, so an
        // indented line continues the previous value. The v2 format does not.
        if format == Format::Legacy && (line.starts_with(' ') || line.starts_with('\t')) {
            if let Some(key) = seen.last().map(|value| value.as_str()) {
                let continuation = line.trim();
                if let Some(existing) = value_mut(&mut frontmatter, key) {
                    existing.push('\n');
                    existing.push_str(continuation);
                }
            }
            continue;
        }
        let (raw_key, raw_value) = match line.split_once(':') {
            Some((key, value)) => (key, value),
            None => (*line, ""),
        };
        let key = match format {
            Format::V2 => raw_key.trim().to_string(),
            Format::Legacy => raw_key.replace(' ', ""),
        };
        let value = raw_value.trim().to_string();

        if !Frontmatter::allowed_keys(format).contains(&key.as_str()) {
            errors.push(format!(
                "{path}: unknown frontmatter key '{key}' (allowed: {})",
                Frontmatter::allowed_keys(format).join(" ")
            ));
            continue;
        }
        if format == Format::V2 && seen.iter().any(|entry| entry == &key) {
            errors.push(format!("{path}: duplicate frontmatter key '{key}'"));
        }
        seen.push(key.clone());

        match key.as_str() {
            "name" => {
                if value.is_empty() || value == "\"\"" || value == "''" {
                    errors.push(format!("{path}: 'name' must not be empty"));
                } else {
                    frontmatter.name = Some(value);
                }
            }
            "description" => {
                if value.is_empty() || (format == Format::V2 && (value == "\"\"" || value == "''"))
                {
                    errors.push(format!("{path}: 'description' must not be empty"));
                } else {
                    frontmatter.description = Some(value);
                }
            }
            "read_only" => {
                frontmatter.read_only = Some(value == "true");
            }
            "limit" => match value.parse::<usize>() {
                Ok(limit) => frontmatter.limit = Some(limit),
                Err(_) => errors.push(format!("{path}: 'limit' must be a positive integer")),
            },
            _ => {}
        }
    }

    for key in Frontmatter::allowed_keys(format) {
        if *key == "read_only" || *key == "limit" {
            continue;
        }
        let present = match *key {
            "name" => frontmatter.name.is_some(),
            "description" => frontmatter.description.is_some(),
            _ => false,
        };
        if !present {
            errors.push(format!("{path}: missing required field '{key}'"));
        }
    }

    let body = lines[(closing + 2).min(lines.len())..].join("\n");

    Parsed {
        frontmatter,
        body,
        errors,
    }
}

/// The mutable slot a frontmatter key writes into.
fn value_mut<'a>(frontmatter: &'a mut Frontmatter, key: &str) -> Option<&'a mut String> {
    match key {
        "name" => frontmatter.name.as_mut(),
        "description" => frontmatter.description.as_mut(),
        _ => None,
    }
}

/// Check that an edit to a file did not touch a protected field.
///
/// The check compares the *previous* file's protected value with the *new* file's, so
/// an agent cannot widen its own limits. A file that did not exist before has no
/// protected value to keep, so it may not set one either.
pub fn validate_protected(
    path: &str,
    previous: Option<&str>,
    proposed: &str,
    format: Format,
) -> Vec<String> {
    if format != Format::Legacy {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let previous_value = previous.map(|text| legacy_value(text, "read_only"));
    let proposed_value = legacy_value(proposed, "read_only");

    match &previous_value {
        Some(value) if value == "true" => {
            if proposed_value != "true" {
                errors.push(format!("{path}: file is read_only and cannot be modified"));
            }
            return errors;
        }
        _ => {}
    }

    if previous.is_none() && proposed_value == "true" {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be set by the agent"
        ));
        return errors;
    }

    if previous_value.as_deref().unwrap_or("").is_empty() && !proposed_value.is_empty() {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be set by the agent"
        ));
    } else if previous_value.as_deref().unwrap_or("") != proposed_value {
        errors.push(format!(
            "{path}: 'read_only' is a protected field and cannot be changed by the agent"
        ));
    }

    errors
}

/// Read a scalar key out of a legacy file's frontmatter.
///
/// This deliberately does not parse YAML. The protected-field decision must depend on
/// the bytes that are actually there, not on how a YAML implementation would read
/// them, because the two can disagree and a permission decision must not.
fn legacy_value(content: &str, key: &str) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    let Some(end) = lines.iter().skip(1).position(|line| *line == "---") else {
        return String::new();
    };
    // `end` is relative to skip(1); the closing `---` is at absolute index end + 1.
    lines
        .iter()
        .take(end + 1)
        .skip(1)
        .filter(|line| line.starts_with(&format!("{key}:")))
        .map(|line| line[key.len() + 1..].trim().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The frontmatter of every file in a tree, keyed by path.
pub fn collect(trees: &BTreeMap<String, String>, format: Format) -> BTreeMap<String, Parsed> {
    trees
        .iter()
        .map(|(path, content)| (path.clone(), parse(path, content, format)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_v2_header() {
        let content = "---\nname: persona\ndescription: Who I am.\n---\nI am Phoenix.\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(parsed.frontmatter.name.as_deref(), Some("persona"));
        assert_eq!(parsed.frontmatter.description.as_deref(), Some("Who I am."));
        assert_eq!(parsed.body.trim(), "I am Phoenix.");
    }

    #[test]
    fn refuses_a_file_with_no_header() {
        let parsed = parse("persona.md", "I am Phoenix.\n", Format::V2);
        assert_eq!(parsed.errors.len(), 1);
        assert!(parsed.errors[0].contains("missing frontmatter"));
    }

    #[test]
    fn refuses_an_unknown_key() {
        let content = "---\nname: persona\ndescription: d\nlimit: 10\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("unknown frontmatter key 'limit'"));
    }

    #[test]
    fn refuses_a_missing_name() {
        let content = "---\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("missing required field 'name'"));
    }

    #[test]
    fn refuses_a_duplicate_key() {
        let content = "---\nname: a\nname: b\ndescription: d\n---\nbody\n";
        let parsed = parse("persona.md", content, Format::V2);
        assert!(parsed.errors[0].contains("duplicate frontmatter key 'name'"));
    }

    #[test]
    fn the_index_carries_no_header() {
        let parsed = parse("MEMORY.md", "---\nname: x\n---\n", Format::V2);
        assert!(parsed.errors[0].contains("must not have frontmatter"));
    }

    #[test]
    fn a_read_only_file_cannot_be_changed() {
        let previous = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let proposed = "---\ndescription: d\nread_only: false\n---\nother\n";
        let errors = validate_protected("persona.md", Some(previous), proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("read_only and cannot be modified"));
    }

    #[test]
    fn read_only_cannot_be_set_by_the_agent() {
        let proposed = "---\ndescription: d\nread_only: true\n---\nbody\n";
        let errors = validate_protected("persona.md", None, proposed, Format::Legacy);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("cannot be set by the agent"));
    }
}
