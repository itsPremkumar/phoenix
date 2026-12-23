use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentFormat {
    PlainText,
    Markdown,
    Json,
    Xml,
    Csv,
    Pdf,
    Docx,
    LegacyDoc,
    Spreadsheet,
}

impl DocumentFormat {
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "txt" | "md" | "markdown" | "rs" | "py" | "js" | "ts" | "go" | "toml" | "yaml"
            | "yml" | "sh" | "c" | "h" | "cpp" | "java" | "rb" | "sql" | "ini" | "cfg" => {
                DocumentFormat::PlainText
            }
            "json" => DocumentFormat::Json,
            "xml" => DocumentFormat::Xml,
            "csv" | "tsv" => DocumentFormat::Csv,
            "pdf" => DocumentFormat::Pdf,
            "docx" => DocumentFormat::Docx,
            "doc" => DocumentFormat::LegacyDoc,
            "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" => DocumentFormat::Spreadsheet,
            _ => return None,
        })
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            DocumentFormat::PlainText => "text",
            DocumentFormat::Markdown => "markdown",
            DocumentFormat::Json => "json",
            DocumentFormat::Xml => "xml",
            DocumentFormat::Csv => "csv",
            DocumentFormat::Pdf => "pdf",
            DocumentFormat::Docx => "docx",
            DocumentFormat::LegacyDoc => "doc",
            DocumentFormat::Spreadsheet => "spreadsheet",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedDocument {
    pub format: DocumentFormat,
    pub text: String,
    pub pages: Option<usize>,
    pub sheets: Vec<String>,
    pub notes: Vec<String>,
}

impl ParsedDocument {
    #[must_use]
    pub fn text_only(format: DocumentFormat, text: String) -> Self {
        Self {
            format,
            text,
            pages: None,
            sheets: Vec::new(),
            notes: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("the file format is not one the parser supports")]
    UnsupportedFormat,
    #[error("the file is larger than the {MAX_DOCUMENT_BYTES}-byte limit")]
    TooLarge,
    #[error("cannot read the document: {0}")]
    Io(String),
    #[error("the document is not readable as the format its name claims: {0}")]
    Malformed(String),
}

/// # Errors
///
/// Returns an error when the format is unsupported, the file is too large,
/// cannot be read, or is malformed for its claimed format.
pub fn parse_path(path: &Path) -> Result<ParsedDocument, ParseError> {
    let format = DocumentFormat::of(path).ok_or(ParseError::UnsupportedFormat)?;
    let bytes = read_path_limited(path, MAX_DOCUMENT_BYTES)?;
    parse_bytes(format, &bytes)
}

/// Read at most `limit` bytes from `path`.
///
/// Opening once and reading through the same handle closes the gap between a
/// size check and the read, and the capped read keeps a file that grows after
/// the check from being loaded without bound.
fn read_path_limited(path: &Path, limit: u64) -> Result<Vec<u8>, ParseError> {
    let file = std::fs::File::open(path).map_err(|error| ParseError::Io(error.to_string()))?;
    let metadata = file
        .metadata()
        .map_err(|error| ParseError::Io(error.to_string()))?;
    if metadata.len() > limit {
        return Err(ParseError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| ParseError::Io(error.to_string()))?;
    let read = u64::try_from(bytes.len()).map_err(|_| ParseError::TooLarge)?;
    if read > limit {
        return Err(ParseError::TooLarge);
    }
    Ok(bytes)
}

/// # Errors
///
/// Returns an error when the bytes are malformed for `format` or the format's
/// backend is not compiled in.
pub fn parse_bytes(format: DocumentFormat, bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    match format {
        DocumentFormat::PlainText
        | DocumentFormat::Markdown
        | DocumentFormat::Json
        | DocumentFormat::Xml
        | DocumentFormat::Csv => {
            let text = String::from_utf8_lossy(bytes).to_string();
            Ok(ParsedDocument::text_only(format, text))
        }
        DocumentFormat::Pdf => parse_pdf(bytes),
        DocumentFormat::Docx => parse_docx(bytes),
        DocumentFormat::LegacyDoc => Ok(parse_legacy_doc(bytes)),
        DocumentFormat::Spreadsheet => parse_spreadsheet(bytes),
    }
}

#[cfg(feature = "pdf")]
fn parse_pdf(bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    match pdf_extract::extract_text_from_mem(bytes) {
        Ok(text) => {
            let pages = text.matches('\u{c}').count() + 1;
            Ok(ParsedDocument {
                format: DocumentFormat::Pdf,
                text: text.replace('\u{c}', "\n\n"),
                pages: Some(pages),
                sheets: Vec::new(),
                notes: Vec::new(),
            })
        }
        Err(error) => Err(ParseError::Malformed(error.to_string())),
    }
}

#[cfg(not(feature = "pdf"))]
fn parse_pdf(_bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    Err(ParseError::UnsupportedFormat)
}

fn parse_docx(bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|error| ParseError::Malformed(error.to_string()))?;
    let document = archive
        .by_name("word/document.xml")
        .map_err(|error| ParseError::Malformed(error.to_string()))?;
    let xml = read_decompressed_limited(document, MAX_DOCUMENT_BYTES)?;

    let mut text = String::new();
    let mut current = String::new();
    let mut in_text_node = false;
    let mut reader = quick_xml::Reader::from_str(&xml);
    // Word splits a sentence across arbitrarily many runs, so a run's trailing
    // space is significant: trimming each text event would turn
    // `<w:t>Hello </w:t><w:t>world</w:t>` into "Helloworld". Whitespace between
    // elements is ignored because only text inside <w:t> is collected.
    reader.config_mut().trim_text(false);
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(quick_xml::events::Event::Start(element)) => {
                // Only <w:t> holds visible run text. Field codes (w:instrText)
                // and tracked deletions (w:delText) must not be extracted.
                if element.local_name().as_ref() == "t" {
                    in_text_node = true;
                }
            }
            Ok(quick_xml::events::Event::Empty(element)) => {
                if element.local_name().as_ref() == "t" {
                    in_text_node = false;
                }
            }
            Ok(quick_xml::events::Event::Text(text)) => {
                if in_text_node {
                    current.push_str(text.xml10_content().as_ref());
                }
            }
            Ok(quick_xml::events::Event::End(element)) => {
                if element.local_name().as_ref() == "t" {
                    in_text_node = false;
                }
                if element.local_name().as_ref() == "p" {
                    if !current.trim().is_empty() {
                        text.push_str(current.trim());
                        text.push('\n');
                    }
                    current.clear();
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(ParseError::Malformed(error.to_string())),
        }
        buffer.clear();
    }
    if !current.trim().is_empty() {
        text.push_str(current.trim());
        text.push('\n');
    }
    Ok(ParsedDocument::text_only(DocumentFormat::Docx, text))
}

/// Read a decompressed archive entry with a hard cap.
///
/// The entry's declared size cannot be trusted and a small compressed input can
/// expand without bound, so the limit is enforced on the bytes actually
/// produced.
fn read_decompressed_limited(reader: impl Read, limit: u64) -> Result<String, ParseError> {
    let mut xml = String::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_string(&mut xml)
        .map_err(|error| ParseError::Malformed(error.to_string()))?;
    let read = u64::try_from(xml.len()).map_err(|_| ParseError::TooLarge)?;
    if read > limit {
        return Err(ParseError::TooLarge);
    }
    Ok(xml)
}

fn parse_legacy_doc(bytes: &[u8]) -> ParsedDocument {
    let mut text = String::new();
    let mut run = Vec::new();
    let mut index = 0usize;
    while let Some([low, high, ..]) = bytes.get(index..) {
        let unit = u16::from_le_bytes([*low, *high]);
        if unit == 0x0d || unit == 0x07 {
            if !run.is_empty() {
                text.push_str(&String::from_utf16_lossy(&run));
                run.clear();
                text.push('\n');
            }
            index += 2;
            continue;
        }
        if (0x20..0xD800).contains(&unit) || (0xE000..=0xFFFF).contains(&unit) {
            run.push(unit);
        } else if !run.is_empty() {
            text.push_str(&String::from_utf16_lossy(&run));
            run.clear();
        } else {
            // A lone surrogate or control unit that is not part of a run.
        }
        index += 2;
    }
    if !run.is_empty() {
        text.push_str(&String::from_utf16_lossy(&run));
    }
    let mut document = ParsedDocument::text_only(DocumentFormat::LegacyDoc, text);
    document.notes.push(
        "the legacy binary Word format is read on a best-effort basis; convert the file \
         to .docx for an exact rendering"
            .to_string(),
    );
    document
}

#[cfg(feature = "xlsx-read")]
fn parse_spreadsheet(bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    use calamine::Reader;

    let mut workbook = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes))
        .map_err(|error| ParseError::Malformed(error.to_string()))?;
    let mut text = String::new();
    let mut sheets = Vec::new();
    let names: Vec<String> = workbook.sheet_names().clone();
    for name in &names {
        sheets.push(name.clone());
        let Ok(range) = workbook.worksheet_range(name) else {
            continue;
        };
        let heading = format!("## {name}\n");
        text.push_str(&heading);
        for row in range.rows() {
            let cells: Vec<String> = row
                .iter()
                .map(|cell| match cell {
                    calamine::Data::String(value) => value.clone(),
                    calamine::Data::Float(value) => format!("{value}"),
                    calamine::Data::Int(value) => value.to_string(),
                    calamine::Data::Bool(value) => value.to_string(),
                    calamine::Data::DateTime(value) => format!("{value}"),
                    calamine::Data::Error(value) => format!("#ERR{value}"),
                    calamine::Data::Empty => String::new(),
                    other => format!("{other:?}"),
                })
                .collect();
            text.push_str(&cells.join(" | "));
            text.push('\n');
        }
        text.push('\n');
    }
    Ok(ParsedDocument {
        format: DocumentFormat::Spreadsheet,
        text,
        pages: None,
        sheets,
        notes: Vec::new(),
    })
}

#[cfg(not(feature = "xlsx-read"))]
fn parse_spreadsheet(_bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    Err(ParseError::UnsupportedFormat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_of_a_path_is_recognised() {
        assert_eq!(
            DocumentFormat::of(Path::new("a.pdf")),
            Some(DocumentFormat::Pdf)
        );
        assert_eq!(
            DocumentFormat::of(Path::new("a.xlsx")),
            Some(DocumentFormat::Spreadsheet)
        );
        assert_eq!(
            DocumentFormat::of(Path::new("a.ods")),
            Some(DocumentFormat::Spreadsheet)
        );
        assert_eq!(DocumentFormat::of(Path::new("a.exe")), None);
    }

    #[test]
    fn a_text_document_is_read_unchanged() {
        let document = parse_bytes(DocumentFormat::PlainText, b"hello\nworld").expect("parsed");
        assert_eq!(document.text, "hello\nworld");
    }

    #[test]
    fn a_json_document_is_read_unchanged() {
        let document = parse_bytes(DocumentFormat::Json, b"{\"a\":1}").expect("parsed");
        assert_eq!(document.text, "{\"a\":1}");
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn a_malformed_pdf_is_reported_rather_than_panicking() {
        let error = parse_bytes(DocumentFormat::Pdf, b"not a pdf").expect_err("must fail");
        assert!(matches!(error, ParseError::Malformed(_)));
    }

    #[test]
    fn a_malformed_docx_is_reported_rather_than_panicking() {
        let error = parse_bytes(DocumentFormat::Docx, b"not a docx").expect_err("must fail");
        assert!(matches!(error, ParseError::Malformed(_)));
    }

    fn temp_file(name: &str, contents: &[u8]) -> std::io::Result<std::path::PathBuf> {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-documents-parse-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        std::fs::write(&path, contents)?;
        Ok(path)
    }

    #[test]
    fn a_file_is_read_only_up_to_the_limit() -> Result<(), Box<dyn std::error::Error>> {
        let large = temp_file("large.txt", &[b'a'; 32])?;
        assert!(matches!(
            read_path_limited(&large, 8),
            Err(ParseError::TooLarge)
        ));
        let small = temp_file("small.txt", b"hello")?;
        assert_eq!(read_path_limited(&small, 8)?, b"hello".to_vec());
        for path in [large, small] {
            if let Some(parent) = path.parent() {
                std::fs::remove_dir_all(parent)?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_compressed_entry_that_expands_past_the_limit_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use std::io::Write;

        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut archive = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            archive.start_file("word/document.xml", options)?;
            // One mebibyte of one byte compresses to about a kibibyte.
            let chunk = vec![b'a'; 1024 * 1024];
            archive.write_all(&chunk)?;
            archive.finish()?;
        }
        let bytes = buffer.into_inner();
        assert!(bytes.len() < 64 * 1024, "the entry is highly compressed");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        let document = archive.by_name("word/document.xml")?;
        assert!(matches!(
            read_decompressed_limited(document, 1024),
            Err(ParseError::TooLarge)
        ));
        Ok(())
    }

    fn docx_with_document_xml(xml: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        use std::io::Write;

        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut archive = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            archive.start_file("word/document.xml", options)?;
            archive.write_all(xml.as_bytes())?;
            archive.finish()?;
        }
        Ok(buffer.into_inner())
    }

    #[test]
    fn run_text_keeps_the_spaces_between_split_runs() -> Result<(), Box<dyn std::error::Error>> {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:body><w:p>\
<w:r><w:t xml:space=\"preserve\">Hello </w:t></w:r>\
<w:r><w:t>world</w:t></w:r>\
</w:p></w:body></w:document>";
        let document = parse_bytes(DocumentFormat::Docx, &docx_with_document_xml(xml)?)?;
        assert_eq!(document.text, "Hello world\n");
        Ok(())
    }
}
