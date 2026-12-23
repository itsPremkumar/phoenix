use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Xlsx,
    Docx,
    Pdf,
}

impl OutputFormat {
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "xlsx" => OutputFormat::Xlsx,
            "docx" => OutputFormat::Docx,
            "pdf" => OutputFormat::Pdf,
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
            OutputFormat::Xlsx => "xlsx",
            OutputFormat::Docx => "docx",
            OutputFormat::Pdf => "pdf",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Section {
    Heading {
        text: String,
    },
    Paragraph {
        text: String,
    },
    Bullets {
        items: Vec<String>,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    PageBreak,
    Image {
        path: String,
        caption: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSpec {
    pub title: String,
    pub sections: Vec<Section>,
    #[serde(default)]
    pub title_level: u8,
    #[serde(default)]
    pub footer: Option<String>,
}

impl DocumentSpec {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            sections: Vec::new(),
            title_level: 1,
            footer: None,
        }
    }

    #[must_use]
    pub fn with(mut self, section: Section) -> Self {
        self.sections.push(section);
        self
    }

    #[must_use]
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

#[derive(Debug, thiserror::Error)]
pub enum GenerateError {
    #[error("the output format is not one the generator supports")]
    UnsupportedFormat,
    #[error("cannot write the document: {0}")]
    Io(String),
    #[error("the document is malformed: {0}")]
    Malformed(String),
}

/// # Errors
///
/// Returns an error when the output format is unsupported or the document
/// cannot be written.
pub fn generate(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    let format = OutputFormat::of(path).ok_or(GenerateError::UnsupportedFormat)?;
    match format {
        OutputFormat::Xlsx => {
            #[cfg(feature = "xlsx-write")]
            {
                write_xlsx(path, spec)
            }
            #[cfg(not(feature = "xlsx-write"))]
            {
                Err(GenerateError::UnsupportedFormat)
            }
        }
        OutputFormat::Docx => write_docx(path, spec),
        OutputFormat::Pdf => write_pdf(path, spec),
    }
}

#[cfg(feature = "xlsx-write")]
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
                        .write_with_format(row, 0, format!("• {item}"), &body_format)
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
                        .write_with_format(
                            row,
                            u16::try_from(column).unwrap_or(u16::MAX),
                            header,
                            &header_format,
                        )
                        .map_err(|error| GenerateError::Io(error.to_string()))?;
                }
                row += 1;
                for table_row in table_rows {
                    for (column, cell) in table_row.iter().enumerate() {
                        worksheet
                            .write_with_format(
                                row,
                                u16::try_from(column).unwrap_or(u16::MAX),
                                cell,
                                &body_format,
                            )
                            .map_err(|error| GenerateError::Io(error.to_string()))?;
                    }
                    row += 1;
                }
                worksheet
                    .set_freeze_panes(header_row + 1, 0)
                    .map_err(|error| GenerateError::Io(error.to_string()))?;
                if !headers.is_empty() {
                    worksheet
                        .autofilter(
                            header_row,
                            0,
                            row.saturating_sub(1),
                            u16::try_from(headers.len())
                                .unwrap_or(u16::MAX)
                                .saturating_sub(1),
                        )
                        .map_err(|error| GenerateError::Io(error.to_string()))?;
                }
                row += 1;
            }
            Section::PageBreak => {
                row += 1;
            }
            Section::Image { .. } => {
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

/// Write a document through a temporary file and rename it into place, so a
/// failure part-way through cannot destroy the document already at `path`.
fn write_atomically(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), GenerateError>,
) -> Result<(), GenerateError> {
    let temporary = temporary_path(path)?;
    if let Err(error) = write(&temporary) {
        remove_temporary(&temporary);
        return Err(error);
    }
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            remove_temporary(&temporary);
            Err(GenerateError::Io(format!(
                "cannot replace {}: {error}",
                path.display()
            )))
        }
    }
}

fn temporary_path(path: &Path) -> Result<std::path::PathBuf, GenerateError> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let name = path.file_name().ok_or_else(|| {
        GenerateError::Io(format!(
            "the output path {} has no file name",
            path.display()
        ))
    })?;
    let stamp = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_nanos(),
        Err(_) => 0,
    };
    Ok(parent.join(format!(
        ".{}.{}.{stamp}.tmp",
        name.to_string_lossy(),
        std::process::id()
    )))
}

fn remove_temporary(path: &Path) {
    if let Err(error) = std::fs::remove_file(path) {
        tracing::warn!(
            path = %path.display(),
            %error,
            "could not remove a temporary document"
        );
    }
}

fn write_docx(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    write_atomically(path, |target| write_docx_to(target, spec))
}

fn write_docx_to(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    use std::io::Write;

    let file = std::fs::File::create(path).map_err(|error| GenerateError::Io(error.to_string()))?;
    let mut archive = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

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

fn paragraph(text: &str, style: &str) -> String {
    format!(
        "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        escape_xml(text)
    )
}

fn table(headers: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::from("<w:tbl>");
    if !headers.is_empty() {
        out.push_str("<w:tr>");
        for header in headers {
            let cell = format!(
                "<w:tc><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                escape_xml(header)
            );
            out.push_str(&cell);
        }
        out.push_str("</w:tr>");
    }
    for row in rows {
        out.push_str("<w:tr>");
        for cell in row {
            let cell = format!(
                "<w:tc><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                escape_xml(cell)
            );
            out.push_str(&cell);
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_pdf(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
    let pages = layout_pdf(spec);
    let mut objects: Vec<String> = Vec::new();

    let font_object = 3;
    let first_page_object = 4;

    objects.push(String::new());
    objects.push(String::new());
    objects.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    );

    for (index, page) in pages.iter().enumerate() {
        // Objects alternate page, content stream: page i is object 4 + 2i and
        // its stream is object 5 + 2i.
        let content_object = first_page_object + index * 2 + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 {font_object} 0 R >> >> /Contents {content_object} 0 R >>"
        ));
        let mut stream = String::from("BT\n");
        for (y, size, text) in &page.lines {
            stream.push_str("/F1 ");
            let size_line = format!("{size} Tf\n");
            stream.push_str(&size_line);
            let position_line = format!("1 0 0 1 50 {y} Tm\n");
            stream.push_str(&position_line);
            let text_line = format!("({}) Tj\n", escape_pdf_text(text));
            stream.push_str(&text_line);
        }
        stream.push_str("ET\n");
        let object = format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len());
        objects.push(object);
    }

    if let Some(catalog) = objects.get_mut(0) {
        *catalog = "<< /Type /Catalog /Pages 2 0 R >>".to_string();
    }
    let kids: Vec<String> = (0..pages.len())
        .map(|index| format!("{} 0 R", first_page_object + index * 2))
        .collect();
    if let Some(page_tree) = objects.get_mut(1) {
        *page_tree = format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            kids.join(" ")
        );
    }

    let mut body = String::from("%PDF-1.4\n");
    let mut offsets: Vec<usize> = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(body.len());
        let entry = format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        body.push_str(&entry);
    }
    let xref_offset = body.len();
    let xref_header = format!("xref\n0 {}\n", objects.len() + 1);
    body.push_str(&xref_header);
    body.push_str("0000000000 65535 f \n");
    for offset in &offsets {
        let entry = format!("{offset:010} 00000 n \n");
        body.push_str(&entry);
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        objects.len() + 1
    );
    body.push_str(&trailer);

    write_atomically(path, |target| {
        std::fs::write(target, &body).map_err(|error| GenerateError::Io(error.to_string()))
    })
}

#[derive(Default)]
struct PdfPage {
    lines: Vec<(i32, i32, String)>,
}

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

struct PdfLayout {
    pages: Vec<PdfPage>,
    current: PdfPage,
    cursor: i32,
    bottom: i32,
    top: i32,
}

impl PdfLayout {
    fn place(&mut self, text: &str, size: i32) {
        if self.cursor < self.bottom {
            self.page_break();
        }
        self.current
            .lines
            .push((self.cursor, size, text.to_string()));
        self.cursor -= size.saturating_mul(3).div_euclid(2);
    }

    fn page_break(&mut self) {
        self.pages.push(std::mem::take(&mut self.current));
        self.cursor = self.top;
    }

    fn finish(mut self) -> Vec<PdfPage> {
        if !self.current.lines.is_empty() || self.pages.is_empty() {
            self.pages.push(self.current);
        }
        self.pages
    }
}

/// Escape text for a PDF literal string.
///
/// The PDF font is a standard font with `WinAnsiEncoding`, a single-byte
/// encoding, so UTF-8 text would render as mojibake. Characters outside ASCII
/// are replaced with `?` rather than written as multi-byte sequences.
fn escape_pdf_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '(' => escaped.push_str("\\("),
            ')' => escaped.push_str("\\)"),
            '\r' => {}
            '\n' => escaped.push('\n'),
            ' '..='~' => escaped.push(character),
            _ => escaped.push('?'),
        }
    }
    escaped
}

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

    #[cfg(feature = "xlsx-write")]
    #[test]
    fn a_spreadsheet_is_written_and_is_a_zip() {
        let path = temp_path("out.xlsx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "an xlsx is a zip");
        drop(std::fs::remove_file(&path));
    }

    #[test]
    fn a_word_document_is_written_and_is_a_zip() {
        let path = temp_path("out.docx");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"PK"), "a docx is a zip");
        drop(std::fs::remove_file(&path));
    }

    #[test]
    fn a_pdf_is_written_and_has_a_header() {
        let path = temp_path("out.pdf");
        generate(&path, &spec()).expect("written");
        let bytes = std::fs::read(&path).expect("read back");
        assert!(bytes.starts_with(b"%PDF"), "a pdf starts with its magic");
        drop(std::fs::remove_file(&path));
    }

    #[test]
    fn every_pdf_contents_reference_points_at_a_stream() -> Result<(), Box<dyn std::error::Error>> {
        let path = temp_path("refs.pdf");
        let multi_page = DocumentSpec::new("Two pages")
            .with(Section::Paragraph {
                text: "the first page".into(),
            })
            .with(Section::PageBreak)
            .with(Section::Paragraph {
                text: "the second page".into(),
            });
        generate(&path, &multi_page)?;
        let body = std::fs::read_to_string(&path)?;

        let mut checked = 0;
        for (start, _) in body.match_indices("/Contents ") {
            let after = &body[start + "/Contents ".len()..];
            let Some(number) = after.split_whitespace().next() else {
                return Err("a contents reference must name an object".into());
            };
            assert!(
                after[number.len()..].trim_start().starts_with("0 R"),
                "the contents reference is an indirect reference"
            );
            let marker = format!("\n{number} 0 obj\n");
            let Some(object) = body
                .find(marker.as_str())
                .map(|found| &body[found + marker.len()..])
            else {
                return Err(format!("dangling /Contents {number} 0 R").into());
            };
            let Some(end) = object.find("endobj") else {
                return Err(format!("object {number} is not terminated").into());
            };
            assert!(
                object[..end].contains("stream"),
                "/Contents must reference a content stream"
            );
            checked += 1;
        }
        assert!(checked >= 2, "a two-page document has two content streams");
        std::fs::remove_file(&path)?;
        Ok(())
    }

    #[test]
    fn a_failed_write_leaves_the_previous_document_untouched(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let path = temp_path("atomic.pdf");
        std::fs::write(&path, b"previous")?;
        let result = write_atomically(&path, |target| {
            std::fs::write(target, b"partial")
                .map_err(|error| GenerateError::Io(error.to_string()))?;
            Err(GenerateError::Malformed("simulated failure".into()))
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path)?, b"previous".to_vec());
        let parent = path.parent().ok_or("the path has no parent")?;
        let mut leftovers = 0;
        for entry in std::fs::read_dir(parent)? {
            entry?;
            leftovers += 1;
        }
        assert_eq!(leftovers, 1, "no temporary file is left behind");
        std::fs::remove_file(&path)?;
        Ok(())
    }

    #[test]
    fn a_successful_write_replaces_the_document() -> Result<(), Box<dyn std::error::Error>> {
        let path = temp_path("atomic.txt");
        std::fs::write(&path, b"old")?;
        write_atomically(&path, |target| {
            std::fs::write(target, b"new").map_err(|error| GenerateError::Io(error.to_string()))
        })?;
        assert_eq!(std::fs::read(&path)?, b"new".to_vec());
        std::fs::remove_file(&path)?;
        Ok(())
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
    fn pdf_text_is_escaped_and_stays_single_byte() {
        assert_eq!(escape_pdf_text("a(b)\\c"), "a\\(b\\)\\\\c");
        let escaped = escape_pdf_text("café — naïve");
        assert_eq!(escaped, "caf? ? na?ve");
        assert!(
            escaped.is_ascii(),
            "WinAnsi text must not carry multi-byte UTF-8"
        );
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
