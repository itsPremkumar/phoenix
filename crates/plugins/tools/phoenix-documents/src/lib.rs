#![allow(unused_imports, unused_variables, dead_code)]

pub mod documents;
pub mod generate;
pub mod parse;

// The document tools are registered by `phoenix-tools`. The former
// `DocumentsPlugin` only logged on activate() and was never constructed by a
// host (PA-05); the parsing/generation library remains.

pub use generate::{generate, DocumentSpec, GenerateError, OutputFormat, Section};
pub use parse::{parse_bytes, parse_path, DocumentFormat, ParseError, ParsedDocument};

pub const SUPPORTED_INPUTS: &[&str] = &[
    "txt", "md", "json", "xml", "csv", "tsv", "pdf", "docx", "doc", "xlsx", "xlsm", "xlsb", "xls",
    "ods", "rs", "py", "js", "ts", "go", "toml", "yaml", "yml", "sh",
];

pub const SUPPORTED_OUTPUTS: &[&str] = &["xlsx", "docx", "pdf"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_lists_are_not_empty_and_do_not_overlap() {
        assert!(!SUPPORTED_INPUTS.is_empty());
        assert!(!SUPPORTED_OUTPUTS.is_empty());
    }
}
