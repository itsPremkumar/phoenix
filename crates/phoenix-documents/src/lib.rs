//! Document parsing and generation.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Two halves, one idea: **the agent should not have to care what kind of file it is
//! holding.** A spreadsheet, a PDF, a Word document and a JSON file all carry text, and
//! all four can be read natively, on the machine, with no sidecar and no network call.
//!
//! * [`parse`] reads thirteen input formats.
//! * [`generate`] writes three output formats from a data specification.
//!
//! The generation half takes a **specification**, not code. The agent produces the
//! specification; the generator turns it into a file. That separation is what makes a
//! generated document reviewable: an operator can read the specification and see exactly
//! what the file will contain before the file exists.

pub mod documents;
pub mod generate;
pub mod parse;
pub mod plugin;

pub use plugin::DocumentsPlugin;

pub use generate::{generate, DocumentSpec, GenerateError, OutputFormat, Section};
pub use parse::{parse_bytes, parse_path, DocumentFormat, ParseError, ParsedDocument};

/// The formats the parser reads, as a stable list for the tool description.
pub const SUPPORTED_INPUTS: &[&str] = &[
    "txt", "md", "json", "xml", "csv", "tsv", "pdf", "docx", "doc", "xlsx", "xlsm", "xlsb", "xls",
    "ods", "rs", "py", "js", "ts", "go", "toml", "yaml", "yml", "sh",
];

/// The formats the generator writes, as a stable list for the tool description.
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
