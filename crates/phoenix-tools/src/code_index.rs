//! The code index: a bounded, query-driven symbol lookup.
//!
//! The index answers "where is this defined" without reading a whole file into the context
//! window. A result carries the symbol's name, its kind, its signature, its `path:line` and
//! the one-line documentation that precedes it. A function body is never returned: the point
//! of the index is to point at the definition, not to replace reading it.
//!
//! The extraction is deliberately simple. A full parser would need a compiler front end
//! for every language; the index instead uses the conventions that hold across the
//! languages it covers — an indented `def`/`fn`/`func` header, a `struct`/`class`/`type`
//! header, and the doc comment above the declaration.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The languages the index understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
}

impl Language {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::TypeScript => "typescript",
            Language::JavaScript => "javascript",
            Language::Python => "python",
            Language::Go => "go",
        }
    }

    /// The language of a file, if the index covers it.
    pub fn of(path: &Path) -> Option<Language> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "rs" => Some(Language::Rust),
            "ts" | "tsx" => Some(Language::TypeScript),
            "js" | "jsx" | "mjs" | "cjs" => Some(Language::JavaScript),
            "py" | "pyi" => Some(Language::Python),
            "go" => Some(Language::Go),
            _ => None,
        }
    }
}

/// The kinds of symbol the index records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Struct,
    Class,
    Enum,
    Trait,
    Interface,
    Type,
    Constant,
    Module,
}

impl SymbolKind {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Function => "function",
            SymbolKind::Method => "method",
            SymbolKind::Struct => "struct",
            SymbolKind::Class => "class",
            SymbolKind::Enum => "enum",
            SymbolKind::Trait => "trait",
            SymbolKind::Interface => "interface",
            SymbolKind::Type => "type",
            SymbolKind::Constant => "constant",
            SymbolKind::Module => "module",
        }
    }
}

/// One indexed symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The symbol's name.
    pub name: String,
    /// The kind of symbol.
    pub kind: SymbolKind,
    /// The declaration line, trimmed.
    pub signature: String,
    /// The workspace-relative path.
    pub path: String,
    /// The one-based line of the declaration.
    pub line: usize,
    /// The one-line documentation above the declaration, if there is one.
    pub doc: Option<String>,
}

impl Symbol {
    /// The JSON shape of a symbol.
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "kind": self.kind.as_str(),
            "signature": self.signature,
            "path": self.path,
            "line": self.line,
            "doc": self.doc,
            "location": format!("{}:{}", self.path, self.line),
        })
    }
}

/// The bounds of one index query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexLimits {
    /// The maximum number of files that are read.
    pub max_files: usize,
    /// The maximum number of symbols that are returned.
    pub max_symbols: usize,
    /// The maximum size of a file that is read, in bytes.
    pub max_file_bytes: u64,
}

impl Default for IndexLimits {
    fn default() -> Self {
        Self {
            max_files: 400,
            max_symbols: 100,
            max_file_bytes: 512 * 1024,
        }
    }
}

/// The directories that are never indexed.
const SKIPPED_DIRECTORIES: &[&str] = &[
    "target",
    "node_modules",
    ".git",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    "coverage",
];

/// The files that are never indexed.
const SKIPPED_FILES: &[&str] = &["Cargo.lock", "package-lock.json", "yarn.lock"];

/// Index the files under a root and answer a query.
///
/// The query is a case-insensitive substring of the symbol's name, its path or its
/// documentation. An empty query lists everything the bounds allow.
pub fn query(
    root: &Path,
    roots: &[PathBuf],
    query_text: &str,
    kind: Option<SymbolKind>,
    limits: &IndexLimits,
) -> Result<Vec<Symbol>, String> {
    let query_text = query_text.trim().to_lowercase();
    let mut symbols = Vec::new();
    let mut files_read = 0usize;
    for directory in roots {
        collect(
            root,
            directory,
            &query_text,
            kind,
            limits,
            &mut symbols,
            &mut files_read,
        )?;
        if files_read >= limits.max_files || symbols.len() >= limits.max_symbols {
            break;
        }
    }
    symbols.truncate(limits.max_symbols);
    Ok(symbols)
}

/// Walk one directory and index the files it holds.
fn collect(
    root: &Path,
    directory: &Path,
    query_text: &str,
    kind: Option<SymbolKind>,
    limits: &IndexLimits,
    symbols: &mut Vec<Symbol>,
    files_read: &mut usize,
) -> Result<(), String> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(format!(
                "cannot read {}: {error}",
                directory.display()
            ))
        }
    };
    let mut directories = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            directories.push(path);
            continue;
        }
        if SKIPPED_FILES.contains(&name.as_str()) {
            continue;
        }
        if Language::of(&path).is_none() {
            continue;
        }
        if *files_read >= limits.max_files {
            return Ok(());
        }
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.len() > limits.max_file_bytes {
            continue;
        }
        *files_read += 1;
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            // A file that is not UTF-8 is skipped rather than failing the whole query.
            Err(_) => continue,
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        for symbol in extract(&content, &relative) {
            if let Some(kind) = kind {
                if symbol.kind != kind {
                    continue;
                }
            }
            if !query_text.is_empty() && !matches_query(&symbol, &query_text) {
                continue;
            }
            symbols.push(symbol);
            if symbols.len() >= limits.max_symbols {
                return Ok(());
            }
        }
    }
    for directory in directories {
        collect(
            root,
            &directory,
            query_text,
            kind,
            limits,
            symbols,
            files_read,
        )?;
        if *files_read >= limits.max_files || symbols.len() >= limits.max_symbols {
            return Ok(());
        }
    }
    Ok(())
}

/// Whether a symbol matches the query.
fn matches_query(symbol: &Symbol, query_text: &str) -> bool {
    symbol.name.to_lowercase().contains(query_text)
        || symbol.path.to_lowercase().contains(query_text)
        || symbol
            .doc
            .as_deref()
            .map(|doc| doc.to_lowercase().contains(query_text))
            .unwrap_or(false)
}

/// Extract the symbols of one file.
pub fn extract(content: &str, path: &str) -> Vec<Symbol> {
    let language = Language::of(Path::new(path)).unwrap_or(Language::Rust);
    let lines: Vec<&str> = content.lines().collect();
    let mut symbols = Vec::new();
    let mut pending_doc: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        // A doc comment is the documentation of the declaration that follows it.
        if let Some(doc) = doc_comment(trimmed, language) {
            pending_doc = Some(doc);
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            pending_doc = None;
            continue;
        }
        if let Some(symbol) = declaration(trimmed, language) {
            symbols.push(Symbol {
                name: symbol.0,
                kind: symbol.1,
                signature: trimmed.chars().take(240).collect(),
                path: path.to_string(),
                line: index + 1,
                doc: pending_doc.clone(),
            });
            pending_doc = None;
            continue;
        }
        if !trimmed.starts_with('[') && !trimmed.starts_with('#') {
            pending_doc = None;
        }
    }
    symbols
}

/// The one-line documentation of a declaration, if the line before it carries one.
fn doc_comment(trimmed: &str, language: Language) -> Option<String> {
    let text = match language {
        Language::Python => trimmed.strip_prefix("\"\"\"")?.trim_matches('"').trim().to_string(),
        _ => trimmed
            .strip_prefix("///")
            .or_else(|| trimmed.strip_prefix("//!"))?
            .trim()
            .to_string(),
    };
    if text.is_empty() {
        None
    } else {
        Some(text.chars().take(200).collect())
    }
}

/// The name and kind of a declaration, if the line is one.
fn declaration(trimmed: &str, language: Language) -> Option<(String, SymbolKind)> {
    match language {
        Language::Rust => rust_declaration(trimmed),
        Language::Python => python_declaration(trimmed),
        Language::Go => go_declaration(trimmed),
        Language::TypeScript | Language::JavaScript => script_declaration(trimmed),
    }
}

/// A Rust declaration.
fn rust_declaration(trimmed: &str) -> Option<(String, SymbolKind)> {
    let trimmed = strip_modifiers(trimmed);
    let keywords: [(&str, SymbolKind); 7] = [
        ("fn ", SymbolKind::Function),
        ("struct ", SymbolKind::Struct),
        ("enum ", SymbolKind::Enum),
        ("trait ", SymbolKind::Trait),
        ("type ", SymbolKind::Type),
        ("const ", SymbolKind::Constant),
        ("mod ", SymbolKind::Module),
    ];
    for (keyword, kind) in keywords {
        if let Some(rest) = trimmed.strip_prefix(keyword) {
            let name = rest
                .split(|character: char| !(character.is_alphanumeric() || character == '_'))
                .next()
                .unwrap_or_default();
            if name.is_empty() {
                return None;
            }
            return Some((name.to_string(), kind));
        }
    }
    if let Some(rest) = trimmed.strip_prefix("impl ") {
        let name = rest
            .split(|character: char| !(character.is_alphanumeric() || character == '_'))
            .find(|part| !part.is_empty())
            .unwrap_or_default();
        if name.is_empty() {
            return None;
        }
        return Some((name.to_string(), SymbolKind::Struct));
    }
    None
}

/// Strip the visibility and other modifiers that may precede a declaration.
///
/// `pub fn`, `pub(crate) fn`, `export function` and `async def` all name the same shape of
/// declaration as their bare form.
fn strip_modifiers(trimmed: &str) -> &str {
    let mut rest = trimmed;
    loop {
        let mut changed = false;
        // `pub(...)` carries its own closing parenthesis.
        if rest.starts_with("pub(") {
            if let Some(end) = rest.find(')') {
                rest = rest[end + 1..].trim_start();
                changed = true;
            }
        }
        for prefix in [
            "pub ",
            "export default ",
            "export ",
            "default ",
            "async ",
            "unsafe ",
            "extern ",
            "static ",
            "final ",
            "abstract ",
            "declare ",
        ] {
            if rest.starts_with(prefix) {
                rest = rest[prefix.len()..].trim_start();
                changed = true;
                break;
            }
        }
        if !changed {
            return rest;
        }
    }
}

/// A Python declaration.
fn python_declaration(trimmed: &str) -> Option<(String, SymbolKind)> {
    let trimmed = strip_modifiers(trimmed);
    let (rest, kind) = if let Some(rest) = trimmed.strip_prefix("def ") {
        (rest, SymbolKind::Function)
    } else if let Some(rest) = trimmed.strip_prefix("class ") {
        (rest, SymbolKind::Class)
    } else {
        return None;
    };
    let name = rest
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), kind))
}

/// A Go declaration.
fn go_declaration(trimmed: &str) -> Option<(String, SymbolKind)> {
    let (rest, kind) = if let Some(rest) = trimmed.strip_prefix("func ") {
        (rest, SymbolKind::Function)
    } else if let Some(rest) = trimmed.strip_prefix("type ") {
        (rest, SymbolKind::Type)
    } else {
        return None;
    };
    let name = rest
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), kind))
}

/// A TypeScript or JavaScript declaration.
fn script_declaration(trimmed: &str) -> Option<(String, SymbolKind)> {
    let trimmed = strip_modifiers(trimmed);
    let (rest, kind) = if let Some(rest) = trimmed.strip_prefix("function ") {
        (rest, SymbolKind::Function)
    } else if let Some(rest) = trimmed.strip_prefix("class ") {
        (rest, SymbolKind::Class)
    } else if let Some(rest) = trimmed.strip_prefix("interface ") {
        (rest, SymbolKind::Interface)
    } else if let Some(rest) = trimmed.strip_prefix("type ") {
        (rest, SymbolKind::Type)
    } else if let Some(rest) = trimmed.strip_prefix("enum ") {
        (rest, SymbolKind::Enum)
    } else {
        return None;
    };
    let name = rest
        .split(|character: char| {
            !(character.is_alphanumeric() || character == '_' || character == '$')
        })
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), kind))
}

/// Parse the wire name of a symbol kind.
pub fn parse_symbol_kind(raw: &str) -> Option<SymbolKind> {
    match raw.trim() {
        "function" => Some(SymbolKind::Function),
        "method" => Some(SymbolKind::Method),
        "struct" => Some(SymbolKind::Struct),
        "class" => Some(SymbolKind::Class),
        "enum" => Some(SymbolKind::Enum),
        "trait" => Some(SymbolKind::Trait),
        "interface" => Some(SymbolKind::Interface),
        "type" => Some(SymbolKind::Type),
        "constant" => Some(SymbolKind::Constant),
        "module" => Some(SymbolKind::Module),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rust_symbol_carries_its_documentation_and_position() {
        let content = "//! A crate.\n\n/// The answer.\npub fn answer() -> u32 {\n    42\n}\n";
        let symbols = extract(content, "src/lib.rs");
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "answer");
        assert_eq!(symbols[0].kind, SymbolKind::Function);
        assert_eq!(symbols[0].line, 4);
        assert_eq!(symbols[0].doc.as_deref(), Some("The answer."));
        // The body is never part of the record.
        assert!(!symbols[0].signature.contains("42"));
    }

    #[test]
    fn a_python_symbol_is_found() {
        let content = "def greet(name):\n    return name\n\n\nclass Bot:\n    pass\n";
        let symbols = extract(content, "bot.py");
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "greet");
        assert_eq!(symbols[0].kind, SymbolKind::Function);
        assert_eq!(symbols[1].name, "Bot");
        assert_eq!(symbols[1].kind, SymbolKind::Class);
    }

    #[test]
    fn a_typescript_symbol_is_found() {
        let content = "export function run(): void {}\nexport class Service {}\n";
        let symbols = extract(content, "app.ts");
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "run");
        assert_eq!(symbols[1].kind, SymbolKind::Class);
    }

    #[test]
    fn a_query_matches_the_name_the_path_and_the_documentation() {
        let content = "/// The store.\npub fn store() {}\n";
        let symbols = extract(content, "src/store.rs");
        assert!(matches_query(&symbols[0], "store"));
        assert!(matches_query(&symbols[0], "the store"));
        assert!(!matches_query(&symbols[0], "nothing"));
    }

    #[test]
    fn the_index_skips_the_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("target")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("target/lib.rs"), "pub fn built() {}\n").unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "pub fn real() {}\n").unwrap();
        let limits = IndexLimits::default();
        let symbols = query(dir.path(), &[dir.path().to_path_buf()], "", None, &limits).unwrap();
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "real");
    }

    #[test]
    fn a_canonical_root_is_indexed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/lib.rs"),
            "/// The answer.\npub fn answer() -> u32 {\n    42\n}\n",
        )
        .unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let limits = IndexLimits::default();
        let symbols = query(&root, &[root.clone()], "answer", None, &limits).unwrap();
        assert_eq!(symbols.len(), 1, "{symbols:?}");
    }
}