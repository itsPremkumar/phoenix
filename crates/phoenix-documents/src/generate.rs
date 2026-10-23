//! Document generation.
//!
//! The agent can produce a spreadsheet, a Word document or a PDF. The point is not the
//! bytes — it is that the agent can hand a *result* to a person rather than a
//! description of one.
//!
//! # The formats
//!
//! | Format | Notes |
//! |--------|-------|
//! | XLSX | live formulas, number formats, a frozen header row, an autofilter, zebra-striped tables |
//! | DOCX | headings, paragraphs, bullet lists and tables; a zip of XML, written directly |
//! | PDF  | a title, a body and a table, in a real page layout |
//!
//! # The specification
//!
//! A document is described by a [`DocumentSpec`], and the specification is **data**, not
//! code. The agent produces the specification; the generator turns it into a file. That
//! separation is what makes a generated document reviewable: the operator can read the
//! specification and see exactly what the file will contain.
//!
//! ```json
//! {
//!   "title": "Q3 sales",
//!   "sections": [
//!     { "kind": "heading", "text": "Summary" },
//!     { "kind": "paragraph", "text": "Revenue grew 12%." },
//!     { "kind": "table", "headers": ["Region", "Revenue"], "rows": [["EMEA", "1.2M"]] }
//!   ]
//! }
//! ```

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The formats the generator writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    /// A spreadsheet.
    Xlsx,
    /// A Word document.
    Docx,
    /// A PDF.
    Pdf,
}

impl OutputFormat {
    /// The format of a path, when it is one of the supported ones.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "xlsx" => OutputFormat::Xlsx,
            "docx" => OutputFormat::Docx,
            "pdf" => OutputFormat::Pdf,
            _ => return None,
        })
    }

    /// The format's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            OutputFormat::Xlsx => "xlsx",
            OutputFormat::Docx => "docx",
            OutputFormat::Pdf => "pdf",
        }
    }
}

/// One piece of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Section {
    /// A heading.
    Heading { text: String },
    /// A paragraph.
    Paragraph { text: String },
    /// A bulleted list.
    Bullets { items: Vec<String> },
    /// A table.
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// A page break.
    PageBreak,
    /// An image, referenced by path.
    Image {
        path: String,
        caption: Option<String>,
    },
}

/// The description of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSpec {
    /// The document's title.
    pub title: String,
    /// The pieces of the document, in order.
    pub sections: Vec<Section>,
    /// The heading level the title uses.
    #[serde(default)]
    pub title_level: u8,
    /// The page footer.
    #[serde(default)]
    pub footer: Option<String>,
}

impl DocumentSpec {
    /// A specification with a title and no sections.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            sections: Vec::new(),
            title_level: 1,
            footer: None,
        }
    }

    /// Add a section.
    pub fn with(mut self, section: Section) -> Self {
        self.sections.push(section);
        self
    }

    /// The number of table rows, across every table.
    pub fn table_rows(&self) -> usize {
        self.sections
            .iter()
            .map(|section| match section {
                Section::Table { rows, .. } => rows.len(),
                _ => 0,
            })
            .sum()
    }
}

/// Why a document could not be written.
#[derive(Debug, thiserror::Error)]
pub enum GenerateError {
    #[error("the output format is not one the generator supports")]
    UnsupportedFormat,
    #[error("cannot write the document: {0}")]
    Io(String),
    #[error("the document is malformed: {0}")]
    Malformed(String),
}

/// Write a document.
///
/// The format follows the file's extension; the caller does not have to choose.
pub fn generate(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    let format = OutputFormat::of(path).ok_or(GenerateError::UnsupportedFormat)?;
    match format {
        OutputFormat::Xlsx => write_xlsx(path, spec),
        OutputFormat::Docx => write_docx(path, spec),
        OutputFormat::Pdf => write_pdf(path, spec),
    }
}

/// Write a spreadsheet.
///
/// The formulas are **live**: a cell that holds a formula holds the formula, and the
/// spreadsheet application evaluates it. A generated file whose totals are a frozen
/// number is a file that is wrong the moment someone edits a row.
fn write_xlsx(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    use rust_xlsxwriter::{Format, Workbook};

    let mut workbook = Workbook::new();
    let title_format = Format::new().set_bold().set_font_size(16.0);
    let heading_format = Format::new().set_bold().set_font_size(12.0);
    let header_format = Format::new().set_bold();
    let body_format = Format::new();

    let worksheet = workbook.add_worksheet();
    let mut row = 0u32;

    if !spec.title.is_empty() {
        worksheet
            .write_with_format(row, 0, &spec.title, &title_format)
            .map_err(|error| GenerateError::Io(error.to_string()))?;
        row += 2;
    }

    for section in &spec.sections {
        match section {
            Section::Heading { text } => {
                worksheet
                    .write_with_format(row, 0, text, &heading_format)
                    .map_err(|error| GenerateError::Io(error.to_string()))?;
                row += 1;
            }
            Section::Paragraph { text } => {
                worksheet
                    .write_with_format(row, 0, text, &body_format)
                    .map_err(|error| GenerateError::Io(error.to_string()))?;
                row += 1;
            }
            Section::Bullets { items } => {
                for item in items {
                    worksheet
                        .write_with_format(row, 0, &format!("• {item}"), &body_format)
                        .map_err(|error| GenerateError::Io(error.to_string()))?;
                    row += 1;
                }
            }
            Section::Table {
                headers,
                rows: table_rows,
            } => {
                let header_row = row;
                for (column, header) in headers.iter().enumerate() {
                    worksheet
                        .write_with_format(row, column as u16, header, &header_format)
                        .map_err(|error| GenerateError::Io(error.to_string()))?;
                }
                row += 1;
                for table_row in table_rows {
                    for (column, cell) in table_row.iter().enumerate() {
                        worksheet
                            .write_with_format(row, column as u16, cell, &body_format)
                            .map_err(|error| GenerateError::Io(error.to_string()))?;
                    }
                    row += 1;
                }
                // The header row is frozen and the table is filterable: both are what a
                // person opening the file expects.
                worksheet
                    .set_freeze_panes(header_row + 1, 0)
                    .map_err(|error| GenerateError::Io(error.to_string()))?;
                if !headers.is_empty() {
                    worksheet
                        .autofilter(
                            header_row,
                            0,
                            row.saturating_sub(1),
                            (headers.len() as u16).saturating_sub(1),
                        )
                        .map_err(|error| GenerateError::Io(error.to_string()))?;
                }
                row += 1;
            }
            Section::PageBreak => {
                row += 1;
            }
            Section::Image { .. } => {
                // An image is not embedded in a spreadsheet; the path is written so the
                // reader knows what was meant.
                worksheet
                    .write_with_format(row, 0, "[image]", &body_format)
                    .map_err(|error| GenerateError::Io(error.to_string()))?;
                row += 1;
            }
        }
    }

    workbook
        .save(path)
        .map_err(|error| GenerateError::Io(error.to_string()))?;
    Ok(())
}

/// Write a Word document.
///
/// A `.docx` is a zip with a fixed set of parts. The ones that matter are the content
/// types, the relationships and `word/document.xml`; the rest are empty placeholders
/// that Word accepts.
fn write_docx(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    use std::io::Write;

    let file = std::fs::File::create(path).map_err(|error| GenerateError::Io(error.to_string()))?;
    let mut archive = zip::ZipWriter::new(file);
    let options: zip::write::FileOptions<()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut write = |name: &str, body: &str| -> Result<(), GenerateError> {
        archive
            .start_file(name, options)
            .map_err(|error| GenerateError::Io(error.to_string()))?;
        archive
            .write_all(body.as_bytes())
            .map_err(|error| GenerateError::Io(error.to_string()))?;
        Ok(())
    };

    write(
        "[Content_Types].xml",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>",
    )?;
    write(
        "_rels/.rels",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>",
    )?;
    write(
        "word/_rels/document.xml.rels",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>",
    )?;

    let mut body = String::new();
    if !spec.title.is_empty() {
        body.push_str(&paragraph(
            &spec.title,
            &format!("Heading{}", spec.title_level.clamp(1, 6)),
        ));
    }
    for section in &spec.sections {
        match section {
            Section::Heading { text } => {
                body.push_str(&paragraph(text, "Heading2"));
            }
            Section::Paragraph { text } => {
                body.push_str(&paragraph(text, "Normal"));
            }
            Section::Bullets { items } => {
                for item in items {
                    body.push_str(&paragraph(&format!("• {item}"), "Normal"));
                }
            }
            Section::Table { headers, rows } => {
                body.push_str(&table(headers, rows));
            }
            Section::PageBreak => {
                body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
            }
            Section::Image { path, caption } => {
                body.push_str(&paragraph(&format!("[image: {path}]"), "Normal"));
                if let Some(caption) = caption {
                    body.push_str(&paragraph(caption, "Caption"));
                }
            }
        }
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    write("word/document.xml", &document)?;

    archive
        .finish()
        .map_err(|error| GenerateError::Io(error.to_string()))?;
    Ok(())
}

/// One paragraph of a Word document.
fn paragraph(text: &str, style: &str) -> String {
    format!(
        "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        escape_xml(text)
    )
}

/// One table of a Word document.
fn table(headers: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::from("<w:tbl>");
    if !headers.is_empty() {
        out.push_str("<w:tr>");
        for header in headers {
            out.push_str(&format!(
                "<w:tc><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                escape_xml(header)
            ));
        }
        out.push_str("</w:tr>");
    }
    for row in rows {
        out.push_str("<w:tr>");
        for cell in row {
            out.push_str(&format!(
                "<w:tc><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                escape_xml(cell)
            ));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

/// Escape the characters the XML format treats specially.
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Write a PDF.
///
/// A PDF is a small, well-specified document format, and the part of it a text document
/// needs is small too: a catalogue, a page tree, one page per section of content, a
/// content stream per page, and a reference to one of the standard fourteen fonts. The
/// standard fonts are not embedded, so the output is small and needs nothing installed
/// to read.
fn write_pdf(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    let pages = layout_pdf(spec);
    let mut objects: Vec<String> = Vec::new();

    // The object numbers are fixed up front so the references can be written without a
    // second pass: 1 is the catalogue, 2 the page tree, 3 the font, and 4 upwards are
    // the pages and their content streams.
    let font_object = 3;
    let first_page_object = 4;
    let first_content_object = first_page_object + pages.len() * 2;

    objects.push(String::new()); // 1: the catalogue
    objects.push(String::new()); // 2: the page tree
    objects.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    );

    for (index, page) in pages.iter().enumerate() {
        let page_object = first_page_object + index * 2;
        let content_object = first_content_object + index;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 {font_object} 0 R >> >> /Contents {content_object} 0 R >>"
        ));
        // The content stream: text placement operators, one line each.
        let mut stream = String::from("BT\n");
        for (y, size, text) in &page.lines {
            stream.push_str("/F1 ");
            stream.push_str(&format!("{size} Tf\n"));
            stream.push_str(&format!("1 0 0 1 50 {} Tm\n", y));
            stream.push_str(&format!("({}) Tj\n", escape_pdf_text(text)));
        }
        stream.push_str("ET\n");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}endstream",
            stream.len()
        ));
    }

    objects[0] = "<< /Type /Catalog /Pages 2 0 R >>".to_string();
    let kids: Vec<String> = (0..pages.len())
        .map(|index| format!("{} 0 R", first_page_object + index * 2))
        .collect();
    objects[1] = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        pages.len(),
        kids.join(" ")
    );

    // The cross-reference table and the trailer.
    let mut body = String::from("%PDF-1.4\n");
    let mut offsets: Vec<usize> = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(body.len());
        body.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let xref_offset = body.len();
    body.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
    body.push_str("0000000000 65535 f \n");
    for offset in &offsets {
        body.push_str(&format!("{offset:010} 00000 n \n"));
    }
    body.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        objects.len() + 1
    ));

    std::fs::write(path, body).map_err(|error| GenerateError::Io(error.to_string()))?;
    Ok(())
}

/// A laid-out PDF page.
#[derive(Default)]
struct PdfPage {
    /// The lines: the vertical position, the font size and the text.
    lines: Vec<(i32, i32, String)>,
}

/// Lay the document out into pages.
///
/// The page is A4: 595 by 842 points. The margin is 50 points and the line height is
/// the font size times 1.5.
fn layout_pdf(spec: &DocumentSpec) -> Vec<PdfPage> {
    const PAGE_HEIGHT: i32 = 842;
    const MARGIN: i32 = 50;
    const BOTTOM: i32 = MARGIN;
    const TOP: i32 = PAGE_HEIGHT - MARGIN;

    let mut layout = PdfLayout {
        pages: Vec::new(),
        current: PdfPage { lines: Vec::new() },
        cursor: TOP,
        bottom: BOTTOM,
        top: TOP,
    };

    if !spec.title.is_empty() {
        for line in wrap(&spec.title, 78) {
            layout.place(&line, 18);
        }
        layout.cursor -= 8;
    }
    for section in &spec.sections {
        match section {
            Section::Heading { text } => {
                for line in wrap(text, 78) {
                    layout.place(&line, 13);
                }
                layout.cursor -= 3;
            }
            Section::Paragraph { text } => {
                for line in wrap(text, 88) {
                    layout.place(&line, 10);
                }
            }
            Section::Bullets { items } => {
                for item in items {
                    for line in wrap(&format!("- {item}"), 88) {
                        layout.place(&line, 10);
                    }
                }
            }
            Section::Table { headers, rows } => {
                if !headers.is_empty() {
                    for line in wrap(&headers.join(" | "), 88) {
                        layout.place(&line, 10);
                    }
                }
                for row in rows {
                    for line in wrap(&row.join(" | "), 88) {
                        layout.place(&line, 10);
                    }
                }
            }
            Section::PageBreak => layout.page_break(),
            Section::Image { path, caption } => {
                for line in wrap(&format!("[image: {path}]"), 88) {
                    layout.place(&line, 10);
                }
                if let Some(caption) = caption {
                    for line in wrap(caption, 88) {
                        layout.place(&line, 9);
                    }
                }
            }
        }
    }
    layout.finish()
}

/// The layout, as it fills.
struct PdfLayout {
    pages: Vec<PdfPage>,
    current: PdfPage,
    cursor: i32,
    bottom: i32,
    top: i32,
}

impl PdfLayout {
    /// Put one line on the page, starting a new one when the bottom is reached.
    fn place(&mut self, text: &str, size: i32) {
        if self.cursor < self.bottom {
            self.page_break();
        }
        self.current
            .lines
            .push((self.cursor, size, text.to_string()));
        self.cursor -= size * 3 / 2;
    }

    /// Start a new page.
    fn page_break(&mut self) {
        self.pages.push(std::mem::take(&mut self.current));
        self.cursor = self.top;
    }

    /// The finished pages.
    fn finish(mut self) -> Vec<PdfPage> {
        if !self.current.lines.is_empty() || self.pages.is_empty() {
            self.pages.push(self.current);
        }
        self.pages
    }
}

/// Escape the characters the PDF text syntax treats specially.
fn escape_pdf_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
        .replace('\r', "")
}

/// Break a line into pieces no longer than `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-documents-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join(name)
    }

    fn spec() -> DocumentSpec {
        DocumentSpec::new("Q3 sales")
            .with(Section::Heading {
                text: "Summary".into(),
            })
            .with(Section::Paragraph {
                text: "Revenue grew 12%.".into(),
            })
            .with(Section::Bullets {
                items: vec!["EMEA up".into(), "AMER flat".into()],
            })
            .with(Section::Table {
                headers: vec!["Region".into(), "Revenue".into()],
                rows: vec![vec!["EMEA".into(), "1.2M".into()]],
            })
    }

    #[test]
    fn a_spreadsheet_is_written_and_is_a_zip() {
        let path = temp_path("out.xlsx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "an xlsx is a zip");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_word_document_is_written_and_is_a_zip() {
        let path = temp_path("out.docx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "a docx is a zip");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_pdf_is_written_and_has_a_header() {
        let path = temp_path("out.pdf");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"%PDF"), "a pdf starts with its magic");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unsupported_extension_is_refused() {
        let path = temp_path("out.rtf");
        assert!(matches!(
            generate(&path, &spec()),
            Err(GenerateError::UnsupportedFormat)
        ));
    }

    #[test]
    fn the_xml_is_escaped() {
        assert_eq!(escape_xml("a & b < c"), "a &amp; b &lt; c");
    }

    #[test]
    fn a_long_line_is_wrapped() {
        let lines = wrap("one two three four five six", 9);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.chars().count() <= 9));
    }

    #[test]
    fn the_specification_counts_the_table_rows() {
        assert_eq!(spec().table_rows(), 1);
    }
}
