use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Go,
}

impl Language {
    pub fn of(path: &str) -> Option<Self> {
        let extension = path.rsplit('.').next()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "rs" => Language::Rust,
            "py" | "pyi" => Language::Python,
            "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
            "go" => Language::Go,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::Python => "python",
            Language::JavaScript => "javascript",
            Language::TypeScript => "typescript",
            Language::Go => "go",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    Impl,
    Import,
}

impl SymbolKind {
    pub fn as_str(&self) -> &'static str {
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
            SymbolKind::Impl => "impl",
            SymbolKind::Import => "import",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub path: String,
    pub line: usize,
    pub end_line: usize,
    pub signature: String,
    pub container: Option<String>,
    pub doc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CallEdge {
    pub caller: String,
    pub callee: String,
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    pub target: String,
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileGraph {
    pub symbols: Vec<Symbol>,
    pub calls: Vec<CallEdge>,
    pub imports: Vec<Import>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeGraph {
    pub files: HashMap<String, FileGraph>,
}

impl CodeGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, path: &str, graph: FileGraph) {
        self.files.insert(path.to_string(), graph);
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn symbol_count(&self) -> usize {
        self.files.values().map(|file| file.symbols.len()).sum()
    }

    pub fn edge_count(&self) -> usize {
        self.files.values().map(|file| file.calls.len()).sum()
    }

    pub fn symbols(&self) -> Vec<&Symbol> {
        let mut paths: Vec<&String> = self.files.keys().collect();
        paths.sort();
        paths
            .into_iter()
            .flat_map(|path| self.files[path].symbols.iter())
            .collect()
    }

    pub fn find_symbols(&self, name: &str, kind: Option<SymbolKind>) -> Vec<&Symbol> {
        let needle = name.to_ascii_lowercase();
        self.symbols()
            .into_iter()
            .filter(|symbol| {
                symbol.name.to_ascii_lowercase().contains(&needle)
                    && kind.map(|kind| kind == symbol.kind).unwrap_or(true)
            })
            .collect()
    }

    pub fn callers_of(&self, name: &str) -> Vec<&CallEdge> {
        let needle = name.to_ascii_lowercase();
        let mut edges: Vec<&CallEdge> = self
            .files
            .values()
            .flat_map(|file| file.calls.iter())
            .filter(|edge| edge.callee.to_ascii_lowercase() == needle)
            .collect();
        edges.sort_by(|left, right| left.path.cmp(&right.path).then(left.line.cmp(&right.line)));
        edges
    }

    pub fn callees_of(&self, name: &str) -> Vec<&CallEdge> {
        let needle = name.to_ascii_lowercase();
        let mut edges: Vec<&CallEdge> = self
            .files
            .values()
            .flat_map(|file| file.calls.iter())
            .filter(|edge| edge.caller.to_ascii_lowercase() == needle)
            .collect();
        edges.sort_by(|left, right| left.path.cmp(&right.path).then(left.line.cmp(&right.line)));
        edges
    }

    pub fn duplicates(&self, name: &str) -> Vec<&Symbol> {
        let needle = name.to_ascii_lowercase();
        let mut found: Vec<&Symbol> = self
            .symbols()
            .into_iter()
            .filter(|symbol| symbol.name.to_ascii_lowercase() == needle)
            .collect();
        found.sort_by(|left, right| left.path.cmp(&right.path));
        found
    }

    pub fn importers_of(&self, target: &str) -> Vec<&Import> {
        let needle = target.to_ascii_lowercase();
        let mut imports: Vec<&Import> = self
            .files
            .values()
            .flat_map(|file| file.imports.iter())
            .filter(|import| import.target.to_ascii_lowercase().contains(&needle))
            .collect();
        imports.sort_by(|left, right| left.path.cmp(&right.path));
        imports
    }
}

const NOT_CALLS: &[&str] = &["Some", "None", "Ok", "Err"];

pub fn callee_name(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let text = text.split('(').next().unwrap_or(text).trim();
    let name = match text.rsplit_once('.') {
        Some((_receiver, method)) => method,
        None => text,
    };
    let name = name.trim_matches(|c: char| c == ' ' || c == '&' || c == '*' || c == '!');
    if name.is_empty() {
        return None;
    }
    let name = name.split('<').next().unwrap_or(name);
    if NOT_CALLS.contains(&name) {
        return None;
    }
    Some(name.to_string())
}

pub fn extract(path: &str, source: &str) -> Option<FileGraph> {
    let language = Language::of(path)?;
    let mut parser = tree_sitter::Parser::new();
    let grammar = match language {
        Language::Rust => tree_sitter_rust::LANGUAGE.into(),
        Language::Python => tree_sitter_python::LANGUAGE.into(),
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Go => tree_sitter_go::LANGUAGE.into(),
    };
    parser.set_language(&grammar).ok()?;
    let tree = parser.parse(source, None)?;
    let mut graph = FileGraph::default();
    let mut stack: Vec<String> = Vec::new();
    walk(
        tree.root_node(),
        source,
        path,
        language,
        &mut graph,
        None,
        &mut stack,
    );
    Some(graph)
}

/// Parse `source` as the language of `path` and return its syntax errors.
///
/// `None` means no grammar covers the path's language, never "valid". An empty
/// vector means the parser consumed the whole source without an error or a
/// missing token. Tree-sitter recovers from errors, so a broken construct can
/// contain many error nodes; the list is deduplicated by position and bounded.
pub fn syntax_errors(path: &str, source: &str) -> Option<Vec<String>> {
    let language = Language::of(path)?;
    let mut parser = tree_sitter::Parser::new();
    let grammar = match language {
        Language::Rust => tree_sitter_rust::LANGUAGE.into(),
        Language::Python => tree_sitter_python::LANGUAGE.into(),
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Go => tree_sitter_go::LANGUAGE.into(),
    };
    parser.set_language(&grammar).ok()?;
    let tree = parser.parse(source, None)?;
    let mut errors = Vec::new();
    collect_syntax_errors(tree.root_node(), language, &mut errors);
    errors.truncate(5);
    Some(errors)
}

fn collect_syntax_errors(
    node: tree_sitter::Node<'_>,
    language: Language,
    errors: &mut Vec<String>,
) {
    if node.is_missing() {
        let position = node.start_position();
        errors.push(format!(
            "line {}, column {}: missing `{}`",
            position.row + 1,
            position.column + 1,
            node.kind()
        ));
        return;
    }
    if node.is_error() {
        let position = node.start_position();
        errors.push(format!(
            "line {}, column {}: unexpected input",
            position.row + 1,
            position.column + 1
        ));
        return;
    }
    // Python's grammar accepts an indentation-less compound statement as a
    // statement with an empty `block`, which is exactly an `IndentationError`
    // at runtime. No Python compound statement has a valid empty body, so an
    // empty block is reported even though the parser recovered silently.
    if language == Language::Python {
        if let Some(body) = node.child_by_field_name("body") {
            if body.kind() == "block" && body.named_child_count() == 0 {
                let position = node.start_position();
                errors.push(format!(
                    "line {}: `{}` has an empty body (expected an indented block)",
                    position.row + 1,
                    node.kind()
                ));
                return;
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_syntax_errors(child, language, errors);
    }
}

fn doc_above(node: tree_sitter::Node<'_>, source: &str) -> Option<String> {
    let previous = node.prev_sibling().or_else(|| {
        let parent = node.parent()?;
        parent.prev_sibling()
    })?;

    let mut lines: Vec<String> = Vec::new();
    let mut current = previous;
    while current.kind().contains("comment") {
        let text = current.utf8_text(source.as_bytes()).ok()?;
        let trimmed = text
            .trim_start_matches(['/', '*', '!', ' '])
            .trim_end_matches(['/', '*', ' '])
            .trim();
        lines.push(trimmed.to_string());
        let Some(previous) = current.prev_sibling() else {
            break;
        };
        if !previous.kind().contains("comment") {
            break;
        }
        current = previous;
    }
    if lines.is_empty() {
        return None;
    }
    lines.reverse();
    Some(lines.join("\n"))
}

fn signature_of(node: tree_sitter::Node<'_>, source: &str) -> String {
    let start = node.start_position().row;
    let end = node.end_position().row;
    let text = if start == end {
        node.utf8_text(source.as_bytes())
            .unwrap_or_default()
            .to_string()
    } else {
        source
            .lines()
            .nth(start)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    text.chars().take(240).collect()
}

fn walk(
    node: tree_sitter::Node<'_>,
    source: &str,
    path: &str,
    language: Language,
    graph: &mut FileGraph,
    container: Option<&str>,
    stack: &mut Vec<String>,
) {
    let kind = node.kind();
    let mut container = container.map(|value| value.to_string());
    let mut is_definition = false;
    let mut symbol_kind = SymbolKind::Function;
    let mut name: Option<String> = None;

    match language {
        Language::Rust => match kind {
            "function_item" => {
                symbol_kind = SymbolKind::Function;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "struct_item" => {
                symbol_kind = SymbolKind::Struct;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "enum_item" => {
                symbol_kind = SymbolKind::Enum;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "trait_item" => {
                symbol_kind = SymbolKind::Trait;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "type_item" => {
                symbol_kind = SymbolKind::Type;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "const_item" | "static_item" => {
                symbol_kind = SymbolKind::Constant;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "mod_item" => {
                symbol_kind = SymbolKind::Module;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "impl_item" => {
                symbol_kind = SymbolKind::Impl;
                let type_name = node
                    .child_by_field_name("type")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                name = type_name.clone();
                container = type_name;
                is_definition = true;
            }
            "use_declaration" => {
                let text = node.utf8_text(source.as_bytes()).unwrap_or_default();
                let target = text
                    .trim_start_matches("use ")
                    .trim_end_matches(';')
                    .trim()
                    .to_string();
                graph.imports.push(Import {
                    target,
                    path: path.to_string(),
                    line: node.start_position().row + 1,
                });
            }
            "call_expression" => {
                let callee = node
                    .child_by_field_name("function")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .and_then(callee_name);
                if let (Some(callee), Some(caller)) = (callee, stack.last()) {
                    graph.calls.push(CallEdge {
                        caller: caller.clone(),
                        callee,
                        path: path.to_string(),
                        line: node.start_position().row + 1,
                    });
                }
            }
            _ => {}
        },
        Language::Python => match kind {
            "function_definition" => {
                symbol_kind = SymbolKind::Function;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "class_definition" => {
                symbol_kind = SymbolKind::Class;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "call" => {
                let callee = node
                    .child_by_field_name("function")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .and_then(callee_name);
                if let (Some(callee), Some(caller)) = (callee, stack.last()) {
                    graph.calls.push(CallEdge {
                        caller: caller.clone(),
                        callee,
                        path: path.to_string(),
                        line: node.start_position().row + 1,
                    });
                }
            }
            "import_statement" | "import_from_statement" => {
                let text = node.utf8_text(source.as_bytes()).unwrap_or_default();
                graph.imports.push(Import {
                    target: text.trim().to_string(),
                    path: path.to_string(),
                    line: node.start_position().row + 1,
                });
            }
            _ => {}
        },
        Language::JavaScript | Language::TypeScript => match kind {
            "function_declaration" | "generator_function_declaration" => {
                symbol_kind = SymbolKind::Function;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "class_declaration" | "abstract_class_declaration" => {
                symbol_kind = SymbolKind::Class;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "method_definition" => {
                symbol_kind = SymbolKind::Method;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "interface_declaration" => {
                symbol_kind = SymbolKind::Interface;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "lexical_declaration" | "variable_declaration" => {
                if let Some(declared) = arrow_function_declarator(node, source) {
                    symbol_kind = SymbolKind::Function;
                    name = Some(declared);
                    is_definition = true;
                }
            }
            "call_expression" => {
                let callee = node
                    .child_by_field_name("function")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .and_then(callee_name);
                if let (Some(callee), Some(caller)) = (callee, stack.last()) {
                    graph.calls.push(CallEdge {
                        caller: caller.clone(),
                        callee,
                        path: path.to_string(),
                        line: node.start_position().row + 1,
                    });
                }
            }
            "import_statement" => {
                let text = node.utf8_text(source.as_bytes()).unwrap_or_default();
                graph.imports.push(Import {
                    target: text.trim().to_string(),
                    path: path.to_string(),
                    line: node.start_position().row + 1,
                });
            }
            _ => {}
        },
        Language::Go => match kind {
            "function_declaration" => {
                symbol_kind = SymbolKind::Function;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "method_declaration" => {
                symbol_kind = SymbolKind::Method;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "type_declaration" | "type_spec" => {
                symbol_kind = SymbolKind::Type;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "const_declaration" | "var_declaration" => {
                symbol_kind = SymbolKind::Constant;
                name = node
                    .child_by_field_name("name")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .map(|value| value.to_string());
                is_definition = true;
            }
            "call_expression" => {
                let callee = node
                    .child_by_field_name("function")
                    .and_then(|child| child.utf8_text(source.as_bytes()).ok())
                    .and_then(callee_name);
                if let (Some(callee), Some(caller)) = (callee, stack.last()) {
                    graph.calls.push(CallEdge {
                        caller: caller.clone(),
                        callee,
                        path: path.to_string(),
                        line: node.start_position().row + 1,
                    });
                }
            }
            "import_declaration" | "import_spec" => {
                let text = node.utf8_text(source.as_bytes()).unwrap_or_default();
                graph.imports.push(Import {
                    target: text.trim().to_string(),
                    path: path.to_string(),
                    line: node.start_position().row + 1,
                });
            }
            _ => {}
        },
    }

    if is_definition {
        if let Some(name) = name {
            graph.symbols.push(Symbol {
                name: name.clone(),
                kind: symbol_kind,
                path: path.to_string(),
                line: node.start_position().row + 1,
                end_line: node.end_position().row + 1,
                signature: signature_of(node, source),
                container: container.clone(),
                doc: doc_above(node, source),
            });
            stack.push(name);
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                walk(
                    child,
                    source,
                    path,
                    language,
                    graph,
                    container.as_deref(),
                    stack,
                );
            }
            stack.pop();
            return;
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(
            child,
            source,
            path,
            language,
            graph,
            container.as_deref(),
            stack,
        );
    }
}

fn arrow_function_declarator(node: tree_sitter::Node<'_>, source: &str) -> Option<String> {
    let declarator = match node.child_by_field_name("declarator") {
        Some(declarator) => declarator,
        None => {
            let mut cursor = node.walk();
            let mut found = None;
            for child in node.children(&mut cursor) {
                if child.kind().contains("declarator") {
                    found = Some(child);
                    break;
                }
            }
            found?
        }
    };
    let value = declarator.child_by_field_name("value")?;
    if !value.kind().contains("arrow_function") && !value.kind().contains("function") {
        return None;
    }
    declarator
        .child_by_field_name("name")
        .and_then(|child| child.utf8_text(source.as_bytes()).ok())
        .map(|value| value.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexLimits {
    pub max_files: usize,
    pub max_file_bytes: usize,
    pub max_depth: usize,
}

impl Default for IndexLimits {
    fn default() -> Self {
        Self {
            max_files: 2_000,
            max_file_bytes: 1024 * 1024,
            max_depth: 12,
        }
    }
}

const SKIPPED: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    ".nuxt",
    "coverage",
    ".idea",
    ".vscode",
];

pub fn index(roots: &[std::path::PathBuf], limits: IndexLimits) -> CodeGraph {
    let mut graph = CodeGraph::new();
    for root in roots {
        index_directory(root, limits, &mut graph, 0);
    }
    graph
}

fn index_directory(
    directory: &std::path::PathBuf,
    limits: IndexLimits,
    graph: &mut CodeGraph,
    depth: usize,
) {
    if depth > limits.max_depth || graph.file_count() >= limits.max_files {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if graph.file_count() >= limits.max_files {
            return;
        }
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if SKIPPED.contains(&name) {
            continue;
        }
        if path.is_dir() {
            index_directory(&path, limits, graph, depth + 1);
            continue;
        }
        if Language::of(&path.to_string_lossy()).is_none() {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if metadata.len() as usize > limits.max_file_bytes {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let label = path.to_string_lossy().to_string();
        if let Some(file) = extract(&label, &source) {
            graph.add(&label, file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_of_a_path_is_recognised() {
        assert_eq!(Language::of("src/main.rs"), Some(Language::Rust));
        assert_eq!(Language::of("a/b/c.py"), Some(Language::Python));
        assert_eq!(Language::of("x.tsx"), Some(Language::TypeScript));
        assert_eq!(Language::of("x.go"), Some(Language::Go));
        assert_eq!(Language::of("x.txt"), None);
        assert_eq!(Language::of("noextension"), None);
    }

    #[test]
    fn syntax_errors_are_empty_for_valid_source_and_reported_for_broken_source() {
        let valid = "def add(a, b):\n    return a + b\n";
        assert_eq!(syntax_errors("calc.py", valid), Some(Vec::new()));

        let broken = "def add(a, b):\nreturn a + b\n";
        let errors = syntax_errors("calc.py", broken).expect("python has a grammar");
        assert!(!errors.is_empty(), "the unindented body must be rejected");

        let unclosed = "fn main() {\n";
        let errors = syntax_errors("main.rs", unclosed).expect("rust has a grammar");
        assert!(!errors.is_empty(), "an unclosed block must be rejected");

        assert_eq!(syntax_errors("notes.txt", "anything"), None);
    }

    #[test]
    fn rust_functions_and_types_are_found() {
        let source = r#"
/// A documented function.
pub fn greet(name: &str) -> String {
    format!("hello {name}")
}

pub struct Config {
    pub port: u16,
}

pub enum Mode { Fast, Slow }

pub trait Runner { fn run(&self); }
"#;
        let graph = extract("main.rs", source).expect("extracted");
        let names: Vec<&str> = graph.symbols.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"greet"));
        assert!(names.contains(&"Config"));
        assert!(names.contains(&"Mode"));
        assert!(names.contains(&"Runner"));
        let greet = graph.symbols.iter().find(|s| s.name == "greet").unwrap();
        assert!(greet.doc.as_deref().unwrap_or("").contains("documented"));
    }

    #[test]
    fn rust_calls_become_edges() {
        let source = r#"
fn helper() -> u32 { 1 }

fn main() {
    let value = helper();
    println!("{}", value);
}
"#;
        let graph = extract("main.rs", source).expect("extracted");
        let edges: Vec<(&str, &str)> = graph
            .calls
            .iter()
            .map(|edge| (edge.caller.as_str(), edge.callee.as_str()))
            .collect();
        assert!(edges.contains(&("main", "helper")));
    }

    #[test]
    fn a_receiver_qualified_call_is_normalised_to_the_bare_name() {
        assert_eq!(callee_name("store.insert(x)"), Some("insert".into()));
        assert_eq!(callee_name("Arc::new"), Some("Arc::new".into()));
        assert_eq!(callee_name("Some(x)"), None);
        assert_eq!(callee_name("Ok(x)"), None);
        assert_eq!(callee_name(""), None);
    }

    #[test]
    fn a_method_keeps_its_container() {
        let source = r#"
struct Store;

impl Store {
    fn insert(&self) -> u32 { 1 }
}
"#;
        let graph = extract("store.rs", source).expect("extracted");
        let insert = graph
            .symbols
            .iter()
            .find(|symbol| symbol.name == "insert")
            .expect("the method is found");
        assert_eq!(insert.container.as_deref(), Some("Store"));
    }

    #[test]
    fn python_functions_and_calls_are_found() {
        let source = "def helper():\n    return 1\n\ndef main():\n    return helper()\n";
        let graph = extract("main.py", source).expect("extracted");
        assert!(graph.symbols.iter().any(|s| s.name == "helper"));
        assert!(graph
            .calls
            .iter()
            .any(|edge| edge.caller == "main" && edge.callee == "helper"));
    }

    #[test]
    fn go_functions_are_found() {
        let source = "package main\n\nfunc Hello() string { return \"hi\" }\n";
        let graph = extract("main.go", source).expect("extracted");
        assert!(graph.symbols.iter().any(|s| s.name == "Hello"));
    }

    #[test]
    fn javascript_arrow_functions_are_found() {
        let source = "const greet = (name) => `hi ${name}`;\nfunction other() { return 1; }\n";
        let graph = extract("a.js", source).expect("extracted");
        assert!(graph.symbols.iter().any(|s| s.name == "greet"));
        assert!(graph.symbols.iter().any(|s| s.name == "other"));
    }

    #[test]
    fn the_callers_of_a_function_are_found() {
        let source = r#"
fn target() -> u32 { 1 }

fn caller() -> u32 { target() }
"#;
        let mut graph = CodeGraph::new();
        graph.add("a.rs", extract("a.rs", source).expect("extracted"));
        let callers = graph.callers_of("target");
        assert_eq!(callers.len(), 1);
        assert_eq!(callers[0].caller, "caller");
        assert_eq!(callers[0].line, 4);
    }

    #[test]
    fn a_duplicate_implementation_is_found_across_files() {
        let source = "fn shared() -> u32 { 1 }\n";
        let mut graph = CodeGraph::new();
        graph.add("a.rs", extract("a.rs", source).expect("extracted"));
        graph.add("b.rs", extract("b.rs", source).expect("extracted"));
        let duplicates = graph.duplicates("shared");
        assert_eq!(duplicates.len(), 2);
    }

    #[test]
    fn an_unsupported_language_is_skipped() {
        assert!(extract("notes.txt", "hello").is_none());
    }

    #[test]
    fn a_directory_is_indexed_and_the_build_directories_are_skipped() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-codegraph-index-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(
            dir.join("src/main.rs"),
            "fn main() { helper(); }\nfn helper() {}\n",
        )
        .unwrap();
        std::fs::write(dir.join("target/generated.rs"), "fn generated() {}\n").unwrap();

        let graph = index(std::slice::from_ref(&dir), IndexLimits::default());
        assert_eq!(graph.file_count(), 1, "the build directory is skipped");
        assert!(graph.symbols().iter().any(|symbol| symbol.name == "helper"));
        assert!(graph
            .callers_of("helper")
            .iter()
            .any(|edge| edge.caller == "main"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
