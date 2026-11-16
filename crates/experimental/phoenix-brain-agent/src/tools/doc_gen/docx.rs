use docx_rs::{
    AbstractNumbering, Docx, Footer, Header, IndentLevel, Level, LevelJc, LevelText, NumberFormat,
    Numbering, NumberingId, PageOrientationType, Paragraph, Pic, Run, Shading, Start, Style,
    StyleType, Table, TableCell, TableRow,
};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum BlockSpec {
    Heading {
        text: String,
        #[serde(default = "default_heading_level")]
        level: u8,
    },
    Paragraph {
        text: String,
        #[serde(default)]
        bold: bool,
    },
    List {
        items: Vec<String>,
        #[serde(default)]
        ordered: bool,
    },
    Table {
        rows: Vec<Vec<Value>>,
        #[serde(default = "default_true")]
        header_bold: bool,
    },
    Image {
        path: String,
        #[serde(default)]
        width_mm: Option<f64>,
        #[serde(default)]
        caption: Option<String>,
    },
}

pub(crate) fn load_image(
    path: &str,
) -> Result<(Vec<u8>, u32, u32), Box<dyn std::error::Error + Send + Sync>> {
    let expanded = crate::tools::error::expand_tilde(path);
    let bytes =
        std::fs::read(&expanded).map_err(|e| format!("image not readable at {path}: {e}"))?;
    let (w, h) = image::image_dimensions(&expanded)
        .map_err(|e| format!("not a decodable PNG/JPEG at {path}: {e}"))?;
    if w == 0 || h == 0 {
        return Err(format!("image at {path} has zero dimensions").into());
    }
    Ok((bytes, w, h))
}

pub(crate) fn scaled_mm(
    px_w: u32,
    px_h: u32,
    width_mm: Option<f64>,
    max_width_mm: f64,
) -> (f64, f64) {
    let natural_w_mm = px_w as f64 * 25.4 / 96.0;
    let w = width_mm.unwrap_or(natural_w_mm).clamp(10.0, max_width_mm);
    let h = w * px_h as f64 / px_w as f64;
    (w, h)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct DocxPageSize {
    pub width_mm: f32,
    pub height_mm: f32,
}

#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct DocxStyle {
    pub accent_color: Option<String>,
    pub page_header: Option<String>,
    pub page_footer: Option<String>,
    pub table_header_fill: Option<String>,
    #[serde(default)]
    pub zebra_rows: bool,
    pub orientation: Option<String>,
    pub page_size: Option<DocxPageSize>,
}

const MM_TO_TWIPS: f64 = 1440.0 / 25.4;
const WORD_MARGIN_MM: f64 = 25.4;

fn effective_body_width_mm(style: &DocxStyle) -> f64 {
    if let Some(ref ps) = style.page_size {
        return (ps.width_mm as f64 - 2.0 * WORD_MARGIN_MM).max(50.0);
    }
    match style.orientation.as_deref() {
        Some("landscape") => 297.0 - 2.0 * WORD_MARGIN_MM,
        _ => 160.0,
    }
}

fn word_hex(hex: &str) -> Option<String> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(h.to_uppercase())
    } else {
        None
    }
}

fn default_heading_level() -> u8 {
    1
}

fn default_true() -> bool {
    true
}

const BULLET_NUM_ID: usize = 10;
const ORDERED_NUM_ID: usize = 11;

fn heading_style(level: u8) -> (&'static str, &'static str, usize) {
    match level {
        1 => ("Heading1", "Heading 1", 48),
        2 => ("Heading2", "Heading 2", 36),
        _ => ("Heading3", "Heading 3", 28),
    }
}

fn cell_text(cell: &Value) -> String {
    match cell {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub(crate) fn write_document(
    path: &Path,
    blocks: &[BlockSpec],
    style: &DocxStyle,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let mut docx = Docx::new();

    if let Some(ref ps) = style.page_size {
        let w_twips = (ps.width_mm as f64 * MM_TO_TWIPS) as u32;
        let h_twips = (ps.height_mm as f64 * MM_TO_TWIPS) as u32;
        docx = docx.page_size(w_twips, h_twips);
    } else if style.orientation.as_deref() == Some("landscape") {
        let a4_w = (210.0_f64 * MM_TO_TWIPS) as u32;
        let a4_h = (297.0_f64 * MM_TO_TWIPS) as u32;
        docx = docx
            .page_size(a4_h, a4_w)
            .page_orient(PageOrientationType::Landscape);
    }

    let accent = style.accent_color.as_deref().and_then(word_hex);
    let header_fill = style.table_header_fill.as_deref().and_then(word_hex);

    for level in 1..=3u8 {
        let (id, name, size) = heading_style(level);
        let mut st = Style::new(id, StyleType::Paragraph)
            .name(name)
            .size(size)
            .bold();
        if let Some(ref color) = accent {
            st = st.color(color.clone());
        }
        docx = docx.add_style(st);
    }

    if let Some(text) = style.page_header.as_deref() {
        docx = docx.header(
            Header::new().add_paragraph(Paragraph::new().add_run(Run::new().add_text(text))),
        );
    }
    if let Some(text) = style.page_footer.as_deref() {
        docx = docx.footer(
            Footer::new().add_paragraph(Paragraph::new().add_run(Run::new().add_text(text))),
        );
    }
    docx = docx
        .add_abstract_numbering(AbstractNumbering::new(BULLET_NUM_ID).add_level(Level::new(
            0,
            Start::new(1),
            NumberFormat::new("bullet"),
            LevelText::new("•"),
            LevelJc::new("left"),
        )))
        .add_numbering(Numbering::new(BULLET_NUM_ID, BULLET_NUM_ID))
        .add_abstract_numbering(AbstractNumbering::new(ORDERED_NUM_ID).add_level(Level::new(
            0,
            Start::new(1),
            NumberFormat::new("decimal"),
            LevelText::new("%1."),
            LevelJc::new("left"),
        )))
        .add_numbering(Numbering::new(ORDERED_NUM_ID, ORDERED_NUM_ID));

    let (mut headings, mut paragraphs, mut lists, mut tables, mut images) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for block in blocks {
        match block {
            BlockSpec::Heading { text, level } => {
                let (style_id, _, _) = heading_style((*level).clamp(1, 3));
                docx = docx.add_paragraph(
                    Paragraph::new()
                        .add_run(Run::new().add_text(text))
                        .style(style_id),
                );
                headings += 1;
            }
            BlockSpec::Paragraph { text, bold } => {
                let mut run = Run::new().add_text(text);
                if *bold {
                    run = run.bold();
                }
                docx = docx.add_paragraph(Paragraph::new().add_run(run));
                paragraphs += 1;
            }
            BlockSpec::List { items, ordered } => {
                let num_id = if *ordered {
                    ORDERED_NUM_ID
                } else {
                    BULLET_NUM_ID
                };
                for item in items {
                    docx = docx.add_paragraph(
                        Paragraph::new()
                            .add_run(Run::new().add_text(item))
                            .numbering(NumberingId::new(num_id), IndentLevel::new(0)),
                    );
                }
                lists += 1;
            }
            BlockSpec::Image {
                path,
                width_mm,
                caption,
            } => {
                let (bytes, px_w, px_h) = super::docx::load_image(path)?;
                let body_w = effective_body_width_mm(style);
                let (w_mm, h_mm) = scaled_mm(px_w, px_h, *width_mm, body_w);
                let emu = |mm: f64| (mm * 36_000.0) as u32;
                let pic = Pic::new(&bytes).size(emu(w_mm), emu(h_mm));
                docx = docx.add_paragraph(Paragraph::new().add_run(Run::new().add_image(pic)));
                if let Some(cap) = caption.as_deref() {
                    docx = docx.add_paragraph(
                        Paragraph::new().add_run(Run::new().add_text(cap).italic().size(18)),
                    );
                }
                images += 1;
            }
            BlockSpec::Table { rows, header_bold } => {
                let table_rows: Vec<TableRow> = rows
                    .iter()
                    .enumerate()
                    .map(|(r, row)| {
                        let is_header = *header_bold && r == 0;
                        let data_idx = if *header_bold { r.wrapping_sub(1) } else { r };
                        let zebra = style.zebra_rows && !is_header && data_idx % 2 == 1;
                        let cells: Vec<TableCell> = row
                            .iter()
                            .map(|cell| {
                                let mut run = Run::new().add_text(cell_text(cell));
                                if is_header {
                                    run = run.bold();
                                }
                                let mut tc =
                                    TableCell::new().add_paragraph(Paragraph::new().add_run(run));
                                if is_header && let Some(ref fill) = header_fill {
                                    tc = tc.shading(Shading::new().fill(fill.clone()));
                                } else if zebra {
                                    tc = tc.shading(Shading::new().fill("F2F2F2"));
                                }
                                tc
                            })
                            .collect();
                        TableRow::new(cells)
                    })
                    .collect();
                docx = docx.add_table(Table::new(table_rows));
                tables += 1;
            }
        }
    }

    let file = std::fs::File::create(path)?;
    docx.build().pack(file)?;
    Ok(format!(
        "{} heading(s), {} paragraph(s), {} list(s), {} table(s), {} image(s)",
        headings, paragraphs, lists, tables, images
    ))
}
