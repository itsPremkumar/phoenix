use super::error::{Result, ToolError, validate_file_path};
use super::hashline::hash::{format_hashline, hash_line};
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::fs;

const LARGE_FILE_THRESHOLD: u64 = 10 * 1024 * 1024;

const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;

const MAX_LINES: usize = 100_000;

const MAX_LINE_CHARS: usize = 2_000;

const OUTPUT_BUDGET: usize = 128 * 1024;

fn media_tool_redirect(path: &std::path::Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())?;
    let p = path.display();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "heic" | "heif" | "tiff" => {
            Some(format!(
                "'{p}' is an image — reading it as text would be garbage. Call \
                 analyze_image(image='{p}', question='...') to view it with a vision model."
            ))
        }
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "3gp" | "flv" => Some(format!(
            "'{p}' is a video. Call analyze_video(path='{p}', question='...') to view it."
        )),
        "pdf" | "docx" | "doc" | "pptx" | "xlsx" | "xlsb" | "xlsm" | "ods" | "epub" => {
            Some(format!(
                "'{p}' is a document. Call parse_document(path='{p}') to read its text\
             {}.",
                if ext == "pdf" {
                    ", or pdf_to_images then analyze_image for scanned/figure pages"
                } else {
                    ""
                }
            ))
        }
        _ => None,
    }
}

pub struct ReadTool;

#[derive(Debug, Deserialize, Serialize)]
struct ReadInput {
    path: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<usize>,

    #[serde(skip_serializing_if = "Option::is_none")]
    line_count: Option<usize>,

    #[serde(default)]
    hashline: Option<bool>,
}

#[async_trait]
impl Tool for ReadTool {
    fn name(&self) -> &str {
        "read_file"
    }

    fn description(&self) -> &str {
        "Read contents of a file from the filesystem. Can optionally read specific line ranges."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the file to read (absolute or relative to working directory)"
                },
                "start_line": {
                    "type": "integer",
                    "description": "Optional: Starting line number (0-indexed)",
                    "minimum": 0
                },
                "line_count": {
                    "type": "integer",
                    "description": "Optional: Number of lines to read from start_line",
                    "minimum": 1
                },
                "hashline": {
                    "type": "boolean",
                    "description": "Optional: Output lines in HASH|content format, where HASH is the content hash for use with the hashline_edit tool. Use the tag exactly as printed; the tool rejects a wrong width and names the expected length. Default: false."
                }
            },
            "required": ["path"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![ToolCapability::ReadFiles]
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn validate_input(&self, input: &Value) -> Result<()> {
        let _: ReadInput = serde_json::from_value(input.clone())
            .map_err(|e| ToolError::InvalidInput(format!("Invalid input: {}", e)))?;
        Ok(())
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let input: ReadInput = serde_json::from_value(input)?;

        let path = match validate_file_path(&input.path, &context.working_dir()) {
            Ok(p) => p,
            Err(msg) => return Ok(ToolResult::error(msg)),
        };

        if context.is_guest() {
            let root = context.working_dir();
            if !super::scope::path_stays_inside(&root, &path) {
                return Ok(ToolResult::error(format!(
                    "read_file refused: this is a guest turn and {} is outside the working \
                     directory ({}). Guest reads are confined to it.",
                    path.display(),
                    root.display()
                )));
            }
        }

        if let Some(reason) = super::confidential::is_confidential(&path) {
            return Ok(ToolResult::error(format!(
                "read_file refused: {} is confidential ({reason}) and is not readable through \
                 tools (OC-08). Handle it outside the agent if you truly need to.",
                path.display()
            )));
        }

        if let Some(redirect) = media_tool_redirect(&path) {
            return Ok(ToolResult::error(redirect));
        }

        let metadata = fs::metadata(&path).await.map_err(ToolError::Io)?;
        let file_size = metadata.len();

        if file_size > MAX_FILE_SIZE {
            return Ok(ToolResult::error(format!(
                "File too large: {} MB exceeds maximum {} MB. Use start_line and line_count to read portions.",
                file_size / (1024 * 1024),
                MAX_FILE_SIZE / (1024 * 1024)
            )));
        }

        let is_large_file = file_size > LARGE_FILE_THRESHOLD;

        let is_hashline = input.hashline.unwrap_or(false);

        let (output, total_lines, warning, clamped_lines) = if input.start_line.is_some()
            || input.line_count.is_some()
            || is_large_file
        {
            self.read_with_buffer(&path, input.start_line, input.line_count, is_large_file)
                .await?
        } else {
            let raw = fs::read(&path).await.map_err(ToolError::Io)?;
            let (contents, encoding_warning) = decode_file_bytes(&raw);
            let line_count = contents.lines().count();
            let byte_faithful = encoding_warning.is_none();
            let encoding_warning = encoding_warning.map(|w| {
                format!(
                    "{w}. The bytes were transformed, so this read does not unlock a \
                     whole-file overwrite: use edit_file, or pass overwrite_read_confirm \
                     to write_file if replacing the file is intended."
                )
            });
            if byte_faithful {
                super::file_versions::record(context.session_id, &path, &contents);
                super::read_state::mark_fully_read(context.session_id, &path);
            }
            if let Some(slug) = super::seen_skills::skill_slug_from_path(&path) {
                super::seen_skills::mark_seen(context.session_id, &slug);
            }
            if contents.len() > OUTPUT_BUDGET {
                let mut out = String::new();
                let mut emitted = 0usize;
                let mut clamped = 0usize;
                for line in contents.lines() {
                    let (cl, was_clamped) = clamp_line(line);
                    if was_clamped.is_some() {
                        clamped += 1;
                    }
                    let add_len = cl.len() + usize::from(!out.is_empty());
                    if out.len() + add_len > OUTPUT_BUDGET {
                        break;
                    }
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&cl);
                    emitted += 1;
                }
                let warning = format!(
                    "Output truncated at the {} KB output budget. File has {} total lines. Resume with start_line={} (0-indexed). Use start_line and line_count for pagination.",
                    OUTPUT_BUDGET / 1024,
                    line_count,
                    emitted
                );
                let merged = match encoding_warning {
                    Some(w) => format!("{w} {warning}"),
                    None => warning,
                };
                (out, line_count, Some(merged), clamped)
            } else {
                let mut clamped = 0usize;
                let mut out = String::new();
                for line in contents.lines() {
                    let (cl, was_clamped) = clamp_line(line);
                    if was_clamped.is_some() {
                        clamped += 1;
                    }
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&cl);
                }
                (out, line_count, encoding_warning, clamped)
            }
        };

        let output = if output.is_empty() && total_lines == 0 {
            "(file exists and is empty, 0 bytes)".to_string()
        } else {
            output
        };

        let output = if is_hashline {
            let file_start_line = input.start_line.unwrap_or(0) + 1;

            let lines_with_hashes: Vec<(usize, String, &str)> = output
                .lines()
                .enumerate()
                .map(|(i, line)| {
                    let line_num = file_start_line + i;
                    let hash = hash_line(line);
                    (line_num, hash, line)
                })
                .collect();

            let mut hash_to_lines: std::collections::HashMap<&str, Vec<usize>> =
                std::collections::HashMap::new();
            for (line_num, hash, _) in &lines_with_hashes {
                hash_to_lines
                    .entry(hash.as_str())
                    .or_default()
                    .push(*line_num);
            }

            let collision_hashes: std::collections::HashSet<String> = hash_to_lines
                .iter()
                .filter(|(_, lines)| lines.len() > 1)
                .map(|(hash, _)| hash.to_string())
                .collect();

            let mut formatted_lines = Vec::new();
            for (_line_num, hash, line) in lines_with_hashes {
                if collision_hashes.contains(&hash) {
                    formatted_lines.push(format!("COLLISION|{}", line));
                } else {
                    formatted_lines.push(format_hashline(0, &hash, line));
                }
            }

            if !collision_hashes.is_empty() {
                let collision_count = collision_hashes.len();
                formatted_lines.push(String::new());
                formatted_lines.push(format!(
                    "[WARNING: {} line(s) have hash collisions and cannot be edited with hashline_edit. Use the conventional edit_file tool with search/replace instead.]",
                    collision_count
                ));
            }

            formatted_lines.join("\n")
        } else {
            output
        };

        let output_len = output.len();
        let mut result = ToolResult::success(output)
            .with_metadata("path".to_string(), path.display().to_string())
            .with_metadata("bytes".to_string(), output_len.to_string())
            .with_metadata("total_lines".to_string(), total_lines.to_string());

        let warning = if clamped_lines > 0 {
            let clamp_note = if is_hashline {
                format!(
                    "{} line(s) exceeded {} chars and were truncated; their hashes cover only the visible prefix, so do not hashline_edit those lines.",
                    clamped_lines, MAX_LINE_CHARS
                )
            } else {
                format!(
                    "{} line(s) exceeded {} chars and were truncated.",
                    clamped_lines, MAX_LINE_CHARS
                )
            };
            match warning {
                Some(w) => Some(format!("{} {}", w, clamp_note)),
                None => Some(clamp_note),
            }
        } else {
            warning
        };

        if let Some(warn_msg) = warning {
            result = result.with_metadata("warning".to_string(), warn_msg);
        }

        Ok(result)
    }
}

impl ReadTool {
    async fn read_with_buffer(
        &self,
        path: &std::path::Path,
        start_line: Option<usize>,
        line_count: Option<usize>,
        is_large_file: bool,
    ) -> Result<(String, usize, Option<String>, usize)> {
        let file = fs::File::open(path).await.map_err(ToolError::Io)?;
        let (mut lines, decode_note) = Self::line_source(file).await.map_err(ToolError::Io)?;

        let start = start_line.unwrap_or(0);
        let max_lines = line_count.unwrap_or(MAX_LINES).min(MAX_LINES);

        let mut output = String::new();
        let mut current_line = 0;
        let mut lines_read = 0;
        let mut total_lines = 0;
        let mut truncated = false;
        let mut clamped_lines = 0usize;
        let budgeted = start_line.is_none() && line_count.is_none();
        let mut budget_exceeded = false;

        while current_line < start {
            match lines.next_line().await.map_err(ToolError::Io)? {
                Some(_) => {
                    current_line += 1;
                    total_lines += 1;
                }
                None => {
                    return Err(ToolError::InvalidInput(format!(
                        "Start line {} exceeds file length {}",
                        start, current_line
                    )));
                }
            }
        }

        while lines_read < max_lines {
            match lines.next_line().await.map_err(ToolError::Io)? {
                Some(line) => {
                    let (clamped_line, was_clamped) = clamp_line(&line);
                    if was_clamped.is_some() {
                        clamped_lines += 1;
                    }
                    let add_len = clamped_line.len() + usize::from(!output.is_empty());
                    if budgeted && output.len() + add_len > OUTPUT_BUDGET {
                        budget_exceeded = true;
                        total_lines += 1;
                        break;
                    }
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(&clamped_line);
                    lines_read += 1;
                    total_lines += 1;
                }
                None => break,
            }
        }

        if budget_exceeded || (line_count.is_none() && lines_read >= MAX_LINES) {
            truncated = true;
            while lines.next_line().await.map_err(ToolError::Io)?.is_some() {
                total_lines += 1;
            }
        } else {
            while lines.next_line().await.map_err(ToolError::Io)?.is_some() {
                total_lines += 1;
            }
        }

        let warning = if truncated {
            let reason = if budget_exceeded {
                format!(
                    "Output truncated at the {} KB output budget.",
                    OUTPUT_BUDGET / 1024
                )
            } else {
                format!("Output truncated at {} lines.", MAX_LINES)
            };
            Some(format!(
                "{} File has {} total lines. Resume with start_line={} (0-indexed). Use start_line and line_count for pagination.",
                reason,
                total_lines,
                start + lines_read
            ))
        } else if is_large_file && line_count.is_none() {
            Some(format!(
                "Large file ({} lines). Consider using start_line and line_count for better performance.",
                total_lines
            ))
        } else {
            None
        };

        let warning = match (decode_note, warning) {
            (Some(note), Some(w)) => Some(format!("{note} {w}")),
            (Some(note), None) => Some(note),
            (None, w) => w,
        };

        Ok((output, total_lines, warning, clamped_lines))
    }

    async fn line_source(mut file: fs::File) -> std::io::Result<(LineSource, Option<String>)> {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};

        let mut bom = [0u8; 2];
        let mut got = 0usize;
        while got < 2 {
            let n = file.read(&mut bom[got..]).await?;
            if n == 0 {
                break;
            }
            got += n;
        }
        if got == 2 && (bom == [0xFF, 0xFE] || bom == [0xFE, 0xFF]) {
            let le = bom == [0xFF, 0xFE];
            let mut rest = Vec::new();
            file.read_to_end(&mut rest).await?;
            let (text, odd_tail) = decode_utf16_payload(&rest, le);
            let note = utf16_note(le, odd_tail);
            let lines: Vec<String> = text.lines().map(str::to_string).collect();
            Ok((
                LineSource::InMemory {
                    lines: lines.into_iter(),
                },
                Some(note),
            ))
        } else {
            file.seek(std::io::SeekFrom::Start(0)).await?;
            Ok((
                LineSource::LossyBytes {
                    reader: tokio::io::BufReader::new(file),
                    first: true,
                },
                None,
            ))
        }
    }
}

enum LineSource {
    LossyBytes {
        reader: tokio::io::BufReader<fs::File>,
        first: bool,
    },
    InMemory {
        lines: std::vec::IntoIter<String>,
    },
}

impl LineSource {
    async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        match self {
            LineSource::InMemory { lines } => Ok(lines.next()),
            LineSource::LossyBytes { reader, first } => {
                use tokio::io::AsyncBufReadExt;
                let mut buf = Vec::new();
                let n = reader.read_until(b'\n', &mut buf).await?;
                if n == 0 {
                    return Ok(None);
                }
                if *first {
                    *first = false;
                    if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                        buf.drain(0..3);
                    }
                }
                if buf.last() == Some(&b'\n') {
                    buf.pop();
                }
                if buf.last() == Some(&b'\r') {
                    buf.pop();
                }
                Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
            }
        }
    }
}

fn decode_utf16_payload(payload: &[u8], little_endian: bool) -> (String, bool) {
    let (pairs, remainder) = payload.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|c| {
            if little_endian {
                u16::from_le_bytes(*c)
            } else {
                u16::from_be_bytes(*c)
            }
        })
        .collect();
    (String::from_utf16_lossy(&units), !remainder.is_empty())
}

fn utf16_note(little_endian: bool, odd_tail: bool) -> String {
    let mut note = format!(
        "file was UTF-16{} with BOM (typical PowerShell `>` output); decoded to UTF-8",
        if little_endian { "LE" } else { "BE" }
    );
    if odd_tail {
        note.push_str(
            "; it ended on an odd byte, so the file is truncated and a trailing \
             half code unit was dropped",
        );
    }
    note
}

fn decode_file_bytes(raw: &[u8]) -> (String, Option<String>) {
    if raw.starts_with(&[0xFF, 0xFE]) || raw.starts_with(&[0xFE, 0xFF]) {
        let le = raw[0] == 0xFF;
        let (text, odd_tail) = decode_utf16_payload(&raw[2..], le);
        (text, Some(utf16_note(le, odd_tail)))
    } else if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (
            String::from_utf8_lossy(&raw[3..]).into_owned(),
            Some("file had a UTF-8 BOM; stripped".to_string()),
        )
    } else {
        let valid = std::str::from_utf8(raw).is_ok();
        let text = String::from_utf8_lossy(raw).into_owned();
        if valid {
            (text, None)
        } else if raw.contains(&0u8) {
            (
                text,
                Some(
                    "file looks binary (contains NUL bytes) and is not valid UTF-8; decoded \
                     lossily — read_file no longer hard-fails here"
                        .to_string(),
                ),
            )
        } else {
            (
                text,
                Some(
                    "file contains invalid UTF-8; invalid bytes were replaced — read_file \
                     no longer hard-fails here"
                        .to_string(),
                ),
            )
        }
    }
}

fn clamp_line(line: &str) -> (std::borrow::Cow<'_, str>, Option<usize>) {
    if line.len() <= MAX_LINE_CHARS {
        return (std::borrow::Cow::Borrowed(line), None);
    }
    let total_chars = line.chars().count();
    if total_chars <= MAX_LINE_CHARS {
        return (std::borrow::Cow::Borrowed(line), None);
    }
    let byte_cut = line
        .char_indices()
        .nth(MAX_LINE_CHARS)
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    (
        std::borrow::Cow::Owned(format!(
            "{}... [line truncated: {} chars total, showing first {}]",
            &line[..byte_cut],
            total_chars,
            MAX_LINE_CHARS
        )),
        Some(total_chars),
    )
}
