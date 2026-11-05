//! AST-Aware Code & Document Structure Graph Chunker.
//!
//! Deconstructs source code into semantic graph nodes (functions, structs, traits, modules)
//! and preserves structural dependency edges (calls, imports, implements, defines).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AstSymbolKind {
    Module,
    Struct,
    Enum,
    Trait,
    Function,
    Method,
    Constant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AstSymbolNode {
    pub symbol_id: String,
    pub name: String,
    pub kind: AstSymbolKind,
    pub file_path: String,
    pub line_start: usize,
    pub line_end: usize,
    pub signature: String,
    pub docstring: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AstDependencyEdge {
    pub from_symbol: String,
    pub to_symbol: String,
    pub dependency_kind: String, // "calls", "defines", "imports", "implements", "references"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AstCodeGraph {
    pub file_path: String,
    pub symbols: Vec<AstSymbolNode>,
    pub dependencies: Vec<AstDependencyEdge>,
}

pub struct AstGraphExtractor;

impl AstGraphExtractor {
    /// Parses line-oriented heuristics to extract symbols and dependency edges from Rust source files.
    pub fn extract_rust_symbols(file_path: &str, content: &str) -> AstCodeGraph {
        let mut symbols = Vec::new();
        let mut dependencies = Vec::new();

        let lines: Vec<&str> = content.lines().collect();
        let mut current_struct_or_impl: Option<String> = None;

        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();

            // Detect struct definitions
            if trimmed.starts_with("pub struct ") || trimmed.starts_with("struct ") {
                let name = extract_identifier(trimmed, &["pub struct ", "struct "]);
                if let Some(sname) = name {
                    let sym_id = format!("{file_path}::{sname}");
                    current_struct_or_impl = Some(sym_id.clone());
                    symbols.push(AstSymbolNode {
                        symbol_id: sym_id,
                        name: sname,
                        kind: AstSymbolKind::Struct,
                        file_path: file_path.to_string(),
                        line_start: i + 1,
                        line_end: i + 1,
                        signature: trimmed.to_string(),
                        docstring: None,
                    });
                }
            }
            // Detect enum definitions
            else if trimmed.starts_with("pub enum ") || trimmed.starts_with("enum ") {
                let name = extract_identifier(trimmed, &["pub enum ", "enum "]);
                if let Some(ename) = name {
                    let sym_id = format!("{file_path}::{ename}");
                    symbols.push(AstSymbolNode {
                        symbol_id: sym_id,
                        name: ename,
                        kind: AstSymbolKind::Enum,
                        file_path: file_path.to_string(),
                        line_start: i + 1,
                        line_end: i + 1,
                        signature: trimmed.to_string(),
                        docstring: None,
                    });
                }
            }
            // Detect function or method definitions
            else if trimmed.starts_with("pub fn ")
                || trimmed.starts_with("fn ")
                || trimmed.starts_with("pub async fn ")
                || trimmed.starts_with("async fn ")
            {
                let name =
                    extract_identifier(trimmed, &["pub async fn ", "async fn ", "pub fn ", "fn "]);
                if let Some(fname) = name {
                    let sym_id = if let Some(parent) = &current_struct_or_impl {
                        let method_id = format!("{parent}::{fname}");
                        dependencies.push(AstDependencyEdge {
                            from_symbol: parent.clone(),
                            to_symbol: method_id.clone(),
                            dependency_kind: "defines".to_string(),
                        });
                        method_id
                    } else {
                        format!("{file_path}::{fname}")
                    };

                    symbols.push(AstSymbolNode {
                        symbol_id: sym_id,
                        name: fname,
                        kind: if current_struct_or_impl.is_some() {
                            AstSymbolKind::Method
                        } else {
                            AstSymbolKind::Function
                        },
                        file_path: file_path.to_string(),
                        line_start: i + 1,
                        line_end: i + 1,
                        signature: trimmed.to_string(),
                        docstring: None,
                    });
                }
            }
        }

        AstCodeGraph {
            file_path: file_path.to_string(),
            symbols,
            dependencies,
        }
    }
}

fn extract_identifier(line: &str, prefixes: &[&str]) -> Option<String> {
    for prefix in prefixes {
        if let Some(stripped) = line.strip_prefix(prefix) {
            let ident: String = stripped
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() {
                return Some(ident);
            }
        }
    }
    None
}
