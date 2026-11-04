//! The structural search and rewrite.
//!
//! A regular-expression search over file contents finds text, and text is not
//! structure: `foo(` inside a string is not a call, and `foo(a, g(b))` is one call and
//! not two. The matcher here works on the *structure* of the source: it masks out the
//! strings and the comments, and it balances the brackets, so a match is a syntactic
//! shape and not a spelling.
//!
//! The patterns are the familiar ones: `call $FUNC($$$ARGS)`, `$OBJ.$METHOD($$$ARGS)`,
//! `def $NAME($$$ARGS)`, `import $NAME`, `if $COND` and `$NAME = $VALUE`. The language
//! decides which spellings of a pattern are recognised; the same pattern means the same
//! shape in every language.
//!
//! The rewrite replaces the matched text. It is bounded by the same limits as the
//! search, and it reports how many places it changed, so a rewrite that changed nothing
//! is visible.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The languages the matcher covers.
pub const LANGUAGES: &[crate::codeintel::code_index::Language] = &[
    crate::codeintel::code_index::Language::Rust,
    crate::codeintel::code_index::Language::TypeScript,
    crate::codeintel::code_index::Language::JavaScript,
    crate::codeintel::code_index::Language::Python,
    crate::codeintel::code_index::Language::Go,
];

/// The shape a pattern matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pattern {
    /// A call: `call $FUNC($$$ARGS)`.
    Call {
        /// The name of the function, when the pattern names one.
        function: Option<String>,
    },
    /// A method call: `$OBJ.$METHOD($$$ARGS)`.
    MethodCall {
        /// The name of the method, when the pattern names one.
        method: Option<String>,
    },
    /// A function definition: `def $NAME($$$ARGS)`.
    FunctionDef {
        /// The name of the function, when the pattern names one.
        name: Option<String>,
    },
    /// An import: `import $NAME`.
    Import {
        /// The module, when the pattern names one.
        module: Option<String>,
    },
    /// A conditional: `if $COND`.
    If {
        /// The condition, when the pattern names one.
        condition: Option<String>,
    },
    /// An assignment: `$NAME = $VALUE`.
    Assignment {
        /// The name, when the pattern names one.
        name: Option<String>,
    },
}

impl Pattern {
    /// The pattern's text, for the report.
    pub fn describe(&self) -> String {
        match self {
            Pattern::Call {
                function: Some(name),
            } => format!("{name}($$$ARGS)"),
            Pattern::Call { .. } => "call $FUNC($$$ARGS)".to_string(),
            Pattern::MethodCall { method: Some(name) } => format!("$OBJ.{name}($$$ARGS)"),
            Pattern::MethodCall { .. } => "$OBJ.$METHOD($$$ARGS)".to_string(),
            Pattern::FunctionDef { name: Some(name) } => format!("def {name}($$$ARGS)"),
            Pattern::FunctionDef { .. } => "def $NAME($$$ARGS)".to_string(),
            Pattern::Import {
                module: Some(module),
            } => format!("import {module}"),
            Pattern::Import { .. } => "import $NAME".to_string(),
            Pattern::If { .. } => "if $COND".to_string(),
            Pattern::Assignment { name: Some(name) } => format!("{name} = $VALUE"),
            Pattern::Assignment { .. } => "$NAME = $VALUE".to_string(),
        }
    }
}

/// Read a pattern.
///
/// The spellings are the familiar ones. A pattern that names nothing in particular uses
/// `$NAME`; a pattern that names a particular thing uses the name.
pub fn parse_pattern(text: &str) -> Result<Pattern, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("a pattern is needed".into());
    }
    if text.starts_with("call ") {
        return Ok(Pattern::Call {
            function: Some(text[5..].trim().to_string()),
        });
    }
    if let Some((receiver, method)) = text.split_once('.') {
        if !receiver.is_empty() && method.trim_start().starts_with('$') {
            return Ok(Pattern::MethodCall {
                method: Some(method.trim().to_string()),
            });
        }
    }
    for keyword in ["def ", "fn ", "func "] {
        if let Some(rest) = text.strip_prefix(keyword) {
            return Ok(Pattern::FunctionDef {
                name: Some(rest.trim().to_string()),
            });
        }
    }
    for keyword in ["import ", "use ", "#include ", "from "] {
        if let Some(rest) = text.strip_prefix(keyword) {
            return Ok(Pattern::Import {
                module: Some(rest.trim().to_string()),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("if ") {
        return Ok(Pattern::If {
            condition: Some(rest.trim().to_string()),
        });
    }
    if text.contains('=') && !text.contains("==") {
        let name = text
            .split('=')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        return Ok(Pattern::Assignment { name: Some(name) });
    }
    // A bare `name(...)` is a call to that name.
    if text.ends_with(')') && text.contains('(') {
        return Ok(Pattern::Call {
            function: Some(text.trim().to_string()),
        });
    }
    Err(format!(
        "the pattern `{text}` is not one this matcher knows"
    ))
}

/// One match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuralMatch {
    /// The byte offset the match starts at.
    pub start: usize,
    /// The byte offset the match ends at.
    pub end: usize,
    /// The first line of the match, counted from one.
    pub start_line: usize,
    /// The last line of the match, counted from one.
    pub end_line: usize,
    /// The matched text.
    pub text: String,
    /// What the pattern captured.
    pub captures: BTreeMap<String, String>,
}

/// The bounds of a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchLimits {
    /// The most files that are read.
    pub max_files: usize,
    /// The most matches that are returned.
    pub max_matches: usize,
    /// The largest file that is read, in bytes.
    pub max_file_bytes: u64,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            max_files: 400,
            max_matches: 200,
            max_file_bytes: 512 * 1024,
        }
    }
}

/// Mark the characters of the source that are code.
///
/// A string literal, a comment and a character that is inside either are not code, so a
/// matcher never sees them.
pub fn code_mask(source: &str) -> Vec<bool> {
    let bytes = source.as_bytes();
    let mut mask = vec![true; bytes.len()];
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        match byte {
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
                // A line comment runs to the end of the line.
                while index < bytes.len() && bytes[index] != b'\n' {
                    mask[index] = false;
                    index += 1;
                }
            }
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
                // A block comment runs to its end.
                mask[index] = false;
                mask[index + 1] = false;
                index += 2;
                while index < bytes.len() {
                    if bytes[index] == b'*' && index + 1 < bytes.len() && bytes[index + 1] == b'/' {
                        mask[index] = false;
                        mask[index + 1] = false;
                        index += 2;
                        break;
                    }
                    mask[index] = false;
                    index += 1;
                }
            }
            b'"' | b'\'' | b'`' => {
                let quote = byte;
                mask[index] = false;
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' && index + 1 < bytes.len() {
                        mask[index] = false;
                        mask[index + 1] = false;
                        index += 2;
                        continue;
                    }
                    if bytes[index] == quote {
                        mask[index] = false;
                        index += 1;
                        break;
                    }
                    mask[index] = false;
                    index += 1;
                }
            }
            _ => index += 1,
        }
    }
    mask
}

/// Find the matches of a pattern in a source.
///
/// A shape that lies inside another match belongs to that match: the caller
/// rewrites the outer shape and the inner one goes with it, so only the
/// outermost shapes are reported and each reported shape is one place to
/// change.
pub fn search(source: &str, pattern: &Pattern) -> Vec<StructuralMatch> {
    let mask = code_mask(source);
    let mut matches = Vec::new();
    match pattern {
        Pattern::Call { function } => {
            let wanted = function.as_deref().map(|name| name.trim().to_string());
            for (name, start) in identifiers(source, &mask) {
                // Every call is a call, however it is written into the line: a
                // method call with a receiver is one too. What the bare
                // pattern leaves out is a shape an outer call already carries.
                if let Some(wanted) = &wanted {
                    if !name_matches(pattern_head(wanted), &name) {
                        continue;
                    }
                }
                if let Some(end) = balanced_call(source, &mask, start + name.len()) {
                    let mut captures = BTreeMap::new();
                    if let Some(wanted) = &wanted {
                        let name_part = pattern_head(wanted);
                        if name_part.starts_with('$') {
                            captures.insert(capture_name(name_part), name.clone());
                        }
                    }
                    captures.insert("ARGS".to_string(), arguments(source, start, end));
                    matches.push(make_match(source, start, end, captures));
                }
            }
        }
        Pattern::MethodCall { method } => {
            let wanted = method.as_deref().map(|name| name.trim().to_string());
            for (name, start) in identifiers(source, &mask) {
                // The name is preceded by a dot: it is a method, not a function.
                if start == 0 || source.as_bytes()[start - 1] != b'.' {
                    continue;
                }
                if let Some(wanted) = &wanted {
                    if !name_matches(pattern_head(wanted), &name) {
                        continue;
                    }
                }
                if let Some(end) = balanced_call(source, &mask, start + name.len()) {
                    let mut captures = BTreeMap::new();
                    if let Some(wanted) = &wanted {
                        let name_part = pattern_head(wanted);
                        if name_part.starts_with('$') {
                            captures.insert(capture_name(name_part), name.clone());
                        }
                    }
                    captures.insert("ARGS".to_string(), arguments(source, start, end));
                    matches.push(make_match(source, start, end, captures));
                }
            }
        }
        Pattern::FunctionDef { name } => {
            let wanted = name.as_deref().map(|value| value.trim().to_string());
            for (_keyword, (found, start)) in keywords(source, &mask, &["fn ", "def ", "func "]) {
                if let Some(wanted) = &wanted {
                    if !name_matches(pattern_head(wanted), &found) {
                        continue;
                    }
                }
                if let Some(end) = balanced_call(source, &mask, start + found.len()) {
                    let mut captures = BTreeMap::new();
                    if let Some(wanted) = &wanted {
                        let name_part = pattern_head(wanted);
                        if name_part.starts_with('$') {
                            captures.insert(capture_name(name_part), found.clone());
                        }
                    }
                    captures.insert("ARGS".to_string(), arguments(source, start, end));
                    matches.push(make_match(source, start, end, captures));
                }
            }
        }
        Pattern::Import { module } => {
            let wanted = module.as_deref().map(|value| value.trim().to_string());
            for (_keyword, (_found, start)) in
                keywords(source, &mask, &["import ", "use ", "#include ", "from "])
            {
                let line_end = source[start..]
                    .find('\n')
                    .map(|offset| start + offset)
                    .unwrap_or(source.len());
                let text = source[start..line_end].trim();
                if let Some(wanted) = &wanted {
                    if !name_matches(wanted, text) {
                        continue;
                    }
                }
                let mut captures = BTreeMap::new();
                if let Some(wanted) = &wanted {
                    if wanted.starts_with('$') {
                        captures.insert(capture_name(wanted), text.to_string());
                    }
                }
                matches.push(make_match(source, start, line_end, captures));
            }
        }
        Pattern::If { condition } => {
            let wanted = condition.as_deref().map(|value| value.trim().to_string());
            for (_keyword, (_found, start)) in keywords(source, &mask, &["if "]) {
                let line_end = source[start..]
                    .find('\n')
                    .map(|offset| start + offset)
                    .unwrap_or(source.len());
                let text = source[start..line_end].trim();
                if let Some(wanted) = &wanted {
                    if !name_matches(wanted, text) {
                        continue;
                    }
                }
                let mut captures = BTreeMap::new();
                if let Some(wanted) = &wanted {
                    if wanted.starts_with('$') {
                        captures.insert(capture_name(wanted), text.to_string());
                    }
                }
                matches.push(make_match(source, start, line_end, captures));
            }
        }
        Pattern::Assignment { name } => {
            let wanted = name.as_deref().map(|value| value.trim().to_string());
            for (start, found) in assignments(source, &mask) {
                if let Some(wanted) = &wanted {
                    if !name_matches(wanted, &found) {
                        continue;
                    }
                }
                let line_end = source[start..]
                    .find('\n')
                    .map(|offset| start + offset)
                    .unwrap_or(source.len());
                let mut captures = BTreeMap::new();
                if let Some(wanted) = &wanted {
                    if wanted.starts_with('$') {
                        captures.insert(capture_name(wanted), found.clone());
                    }
                }
                captures.insert(
                    "VALUE".to_string(),
                    source[start..line_end].trim().to_string(),
                );
                matches.push(make_match(source, start, line_end, captures));
            }
        }
    }
    matches.sort_by_key(|found| (found.start, found.end));
    // The containment rule of the contract: an inner shape rides with the
    // outer shape that covers it, so each reported shape is one call the
    // caller acts on, and no two reported shapes overlap.
    let mut reported: Vec<StructuralMatch> = Vec::new();
    for found in matches {
        let carried = reported
            .last()
            .map(|outer| found.start >= outer.start && found.end <= outer.end)
            .unwrap_or(false);
        if !carried {
            reported.push(found);
        }
    }
    reported
}

/// Replace the matched text and report how many places changed.
pub fn rewrite(
    source: &str,
    pattern: &Pattern,
    replacement: &str,
) -> Result<(String, usize), String> {
    let matches = search(source, pattern);
    if matches.is_empty() {
        return Ok((source.to_string(), 0));
    }
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut changed = 0usize;
    for found in &matches {
        if found.start < cursor {
            continue;
        }
        out.push_str(&source[cursor..found.start]);
        out.push_str(replacement);
        cursor = found.end;
        changed += 1;
    }
    out.push_str(&source[cursor..]);
    Ok((out, changed))
}

/// Search a tree and rewrite what it finds.
pub fn rewrite_tree(
    root: &Path,
    pattern: &Pattern,
    replacement: &str,
    limits: &SearchLimits,
) -> Result<usize, String> {
    let mut changed = 0usize;
    let mut files = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let listing = match std::fs::read_dir(&directory) {
            Ok(listing) => listing,
            Err(_) => continue,
        };
        for entry in listing.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if name.starts_with('.') || name == "target" || name == "node_modules" {
                    continue;
                }
                stack.push(path);
                continue;
            }
            if crate::codeintel::code_index::Language::of(&path).is_none() {
                continue;
            }
            if files >= limits.max_files {
                break;
            }
            let metadata = match std::fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.len() > limits.max_file_bytes {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            files += 1;
            let (rewritten, count) = rewrite(&content, pattern, replacement)?;
            if count > 0 {
                std::fs::write(&path, &rewritten)
                    .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
                changed += count;
            }
        }
    }
    Ok(changed)
}

/// The identifiers of the source, with their offsets.
fn identifiers(source: &str, mask: &[bool]) -> Vec<(String, usize)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if !mask[index] || !is_identifier_start(byte) {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && mask[index] && is_identifier_byte(bytes[index]) {
            index += 1;
        }
        // A name that is followed by `(` is a call; the matcher checks that itself.
        found.push((source[start..index].to_string(), start));
    }
    found
}

/// The keywords of the source, with the name that follows them.
fn keywords(source: &str, mask: &[bool], wanted: &[&str]) -> Vec<(String, (String, usize))> {
    let mut found = Vec::new();
    for keyword in wanted {
        let bytes = keyword.as_bytes();
        let mut index = 0usize;
        while index + bytes.len() <= source.len() {
            if &source.as_bytes()[index..index + bytes.len()] != bytes {
                index += 1;
                continue;
            }
            if !mask[index] {
                index += 1;
                continue;
            }
            // The keyword has to start a word.
            if index > 0 && is_identifier_byte(source.as_bytes()[index - 1]) {
                index += 1;
                continue;
            }
            let name_start = index + bytes.len();
            let mut end = name_start;
            while end < source.len() && mask[end] && is_identifier_byte(source.as_bytes()[end]) {
                end += 1;
            }
            found.push((
                (*keyword).to_string(),
                (source[name_start..end].to_string(), name_start),
            ));
            index = name_start;
        }
    }
    found
}

/// The assignments of the source: the name and where it starts.
fn assignments(source: &str, mask: &[bool]) -> Vec<(usize, String)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !mask[index] || bytes[index] != b'=' {
            index += 1;
            continue;
        }
        // `==` is a comparison, not an assignment.
        let before = index > 0 && bytes[index - 1] == b'=';
        let after = index + 1 < bytes.len() && bytes[index + 1] == b'=';
        if before || after {
            index += 1;
            continue;
        }
        let mut start = index;
        while start > 0 && is_identifier_byte(bytes[start - 1]) {
            start -= 1;
        }
        let name = source[start..index].trim().to_string();
        if name.is_empty() || !is_identifier_start(name.as_bytes()[0]) {
            index += 1;
            continue;
        }
        found.push((start, name));
        index += 1;
    }
    found
}

/// The end of the call that opens at the given offset, if it opens one.
fn balanced_call(source: &str, mask: &[bool], open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    if open >= bytes.len() || bytes[open] != b'(' || !mask[open] {
        return None;
    }
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        if !mask[index] {
            index += 1;
            continue;
        }
        match bytes[index] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// The arguments of the call that starts at the given offset.
fn arguments(source: &str, start: usize, end: usize) -> String {
    let open = source[start..end].find('(').map(|offset| start + offset);
    let Some(open) = open else {
        return String::new();
    };
    let close = end.saturating_sub(1);
    if close <= open {
        return String::new();
    }
    source[open + 1..close].trim().to_string()
}

/// Whether a wanted name matches a found name.
///
/// A wanted name that starts with `$` is a wildcard and matches anything.
fn name_matches(wanted: &str, found: &str) -> bool {
    let wanted = wanted.trim();
    if wanted.starts_with('$') {
        return true;
    }
    wanted == found
}

/// The part of a wanted pattern that names the thing.
///
/// A call pattern names up to its first bracket — `$FUNC($$$ARGS)` names the
/// capture `$FUNC` and `nested($$$ARGS)` names `nested` — and the rest of the
/// pattern is the arguments, not part of the name.
fn pattern_head(wanted: &str) -> &str {
    let head = wanted.split('(').next().unwrap_or(wanted);
    head.trim()
}

/// The name of the capture a wanted name stands for.
///
/// `$FUNC($$$ARGS)` stands for the capture `FUNC`, not for the whole spelling
/// of the pattern: the capture key is the leading word after the `$`.
fn capture_name(wanted: &str) -> String {
    let stripped = wanted.trim().trim_start_matches('$');
    let end = stripped
        .find(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .unwrap_or(stripped.len());
    stripped[..end].to_string()
}

/// Build a match.
fn make_match(
    source: &str,
    start: usize,
    end: usize,
    captures: BTreeMap<String, String>,
) -> StructuralMatch {
    let start_line = source[..start].matches('\n').count() + 1;
    let end_line = source[..end].matches('\n').count() + 1;
    StructuralMatch {
        start,
        end,
        start_line,
        end_line,
        text: source[start..end].to_string(),
        captures,
    }
}

/// Whether a byte starts an identifier.
fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
}

/// Whether a byte is inside an identifier.
fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
fn main() {
    let x = compute(1, nested(2));
    println!("compute( is not a call here");
    // compute( in a comment is not a call either
    other.compute(3);
}
"#;

    #[test]
    fn a_call_inside_a_string_is_not_a_match() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(
            matches
                .iter()
                .all(|found| !found.text.contains("not a call"))
        );
    }

    #[test]
    fn the_arguments_are_captured_with_their_brackets_balanced() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        let compute = matches
            .iter()
            .find(|found| {
                found
                    .captures
                    .get("FUNC")
                    .map(|name| name == "compute")
                    .unwrap_or(false)
            })
            .unwrap();
        assert_eq!(compute.captures.get("ARGS").unwrap(), "1, nested(2)");
    }

    #[test]
    fn a_named_call_matches_only_that_name() {
        let pattern = parse_pattern("nested($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("ARGS").unwrap(), "2");
    }

    #[test]
    fn a_method_call_is_distinguished_from_a_function_call() {
        let pattern = parse_pattern("$OBJ.$METHOD($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("METHOD").unwrap(), "compute");
    }

    #[test]
    fn a_function_definition_is_matched() {
        let pattern = parse_pattern("def $NAME($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("NAME").unwrap(), "main");
    }

    #[test]
    fn the_rewrite_replaces_every_match_and_reports_the_count() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let (out, count) = rewrite(SOURCE, &pattern, "gone()").unwrap();
        assert_eq!(count, 3);
        assert!(!out.contains("compute(1, nested(2))"));
        // The call inside the string is left alone.
        assert!(out.contains("compute( is not a call here"));
    }

    #[test]
    fn an_unknown_pattern_is_refused() {
        assert!(parse_pattern("@@@").is_err());
    }

    #[test]
    fn a_rewrite_that_finds_nothing_changes_nothing() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let (out, count) = rewrite("nothing here", &pattern, "x").unwrap();
        assert_eq!(count, 0);
        assert_eq!(out, "nothing here");
    }
}
