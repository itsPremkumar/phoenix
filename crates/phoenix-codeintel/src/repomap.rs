//! AST Symbol map and topology querying.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolQueryRequest {
    pub symbol_name: String,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolLocation {
    pub file_path: String,
    pub line_start: usize,
    pub line_end: usize,
    pub signature: String,
}
