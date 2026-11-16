use super::hash::{HASH_ALPHABET, HASH_LEN, hash_all_lines};
use super::types::{HashRef, HashlineEditInput, HashlineEditOp, ResolvedEdit, ResolvedOp};
use crate::tools::brain_file_safety;
use crate::tools::edit::build_edit_diff;
use crate::tools::error::{Result, ToolError, validate_file_path};
use crate::tools::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use async_trait::async_trait;
use serde_json::Value;
use tokio::fs;

pub struct HashlineEditTool;

#[async_trait]
impl Tool for HashlineEditTool {
    fn name(&self) -> &str {
        "hashline_edit"
    }

    fn write_target(
        &self,
        input: &Value,
        working_directory: &std::path::Path,
    ) -> Option<std::path::PathBuf> {
        crate::tools::r#trait::write_target_from_path_arg(input, working_directory)
    }

    fn description(&self) -> &str {
        "Edit a file using hash-anchored line references. Each line is identified by the \
         content hash read_file prints with hashline=true. Reference lines by hash alone (e.g. \
         'VKQMZP' or '#VKQMZP'); legacy 'LINE#HASH' format is accepted but the line number is ignored. \
         Stale hashes are rejected before any changes are applied. Supports batch edits (multiple \
         operations in one call)."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the file to edit"
                },
                "edits": {
                    "type": "array",
                    "description": "Array of edit operations to apply atomically",
                    "items": {
                        "type": "object",
                        "properties": {
                            "op": {
                                "type": "string",
                                "enum": ["replace", "append", "prepend"],
                                "description": "Edit operation type"
                            },
                            "pos": {
                                "type": "string",
                                "description": "Anchor: the content hash from hashline read (e.g. 'VKQMZP' or '#VKQMZP'), taken from before the `|` on the line. Legacy 'LINE#HASH' accepted; line number ignored. Required for replace, optional for append/prepend."
                            },
                            "end": {
                                "type": "string",
                                "description": "End hash for range replace (inclusive, same format as pos). Omit to replace a single line."
                            },
                            "lines": {
                                "type": "string",
                                "description": "Replacement or insertion text. Use \\n for multi-line content."
                            }
                        },
                        "required": ["op", "lines"]
                    },
                    "minItems": 1
                }
            },
            "required": ["path", "edits"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![
            ToolCapability::ReadFiles,
            ToolCapability::WriteFiles,
            ToolCapability::SystemModification,
        ]
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn validate_input(&self, input: &Value) -> Result<()> {
        let _: HashlineEditInput = serde_json::from_value(input.clone())
            .map_err(|e| ToolError::InvalidInput(format!("Invalid input: {}", e)))?;
        Ok(())
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let input: HashlineEditInput = serde_json::from_value(input)?;

        let path = match validate_file_path(&input.path, &context.working_dir()) {
            Ok(p) => p,
            Err(msg) => return Ok(ToolResult::error(msg)),
        };

        if brain_file_safety::is_protected_path(&path) {
            return Ok(ToolResult::error(format!(
                "Refusing to edit protected brain file '{}' with hashline_edit. \
                 Use the `write_opencrabs_file` tool instead.",
                path.display()
            )));
        }

        let write_lock = crate::tools::path_lock::acquire(&path);
        let contended = write_lock.as_ref().is_some_and(|l| !l.is_held());

        let content = fs::read_to_string(&path).await.map_err(ToolError::Io)?;
        let original_lines: Vec<&str> = content.lines().collect();
        let total_lines = original_lines.len();

        let line_hashes = hash_all_lines(&content);

        let mut hash_to_lines: std::collections::HashMap<&str, Vec<usize>> =
            std::collections::HashMap::new();
        for (num, hash) in &line_hashes {
            hash_to_lines.entry(hash.as_str()).or_default().push(*num);
        }

        let mut resolved = Vec::with_capacity(input.edits.len());
        for (i, edit) in input.edits.iter().enumerate() {
            match resolve_edit(edit, i, &hash_to_lines, total_lines)? {
                Ok(resolved_edit) => resolved.push(resolved_edit),
                Err(error_msg) => {
                    let error_msg = if error_msg.contains("Invalid hash ref") {
                        format!(
                            "{error_msg}\n\n{}",
                            ref_examples(&line_hashes, &original_lines)
                        )
                    } else {
                        error_msg
                    };
                    return Ok(ToolResult::error(error_msg));
                }
            }
        }

        resolved.sort_by(|a, b| {
            let line_a = edit_sort_line(a);
            let line_b = edit_sort_line(b);
            line_b.cmp(&line_a)
        });

        if let Some(overlap_err) = detect_overlaps(&resolved) {
            return Ok(ToolResult::error(overlap_err));
        }

        let mut result_lines: Vec<String> = original_lines.iter().map(|s| s.to_string()).collect();

        for edit in &resolved {
            apply_edit(&mut result_lines, edit);
        }

        let eol = crate::tools::line_ops::dominant_eol(&content);
        let new_content = result_lines.join(eol);

        let new_content = if content.ends_with('\n') && !new_content.ends_with('\n') {
            format!("{}{}", new_content, eol)
        } else {
            new_content
        };

        fs::write(&path, &new_content)
            .await
            .map_err(ToolError::Io)?;
        drop(write_lock);

        crate::tools::file_versions::record(context.session_id, &path, &new_content);
        crate::tools::read_state::mark_fully_read(context.session_id, &path);

        if let Some(ref sc) = context.service_context {
            let fs = crate::services::FileService::new(sc.clone());
            let _ = fs
                .get_or_create_file(context.session_id, path.clone(), None)
                .await;
        }

        let lines_before = original_lines.len();
        let lines_after = new_content.lines().count();
        let diff = build_edit_diff(&content, &new_content);

        let mut output = format!(
            "Successfully edited {} (hashline). Lines: {} → {}\n",
            path.display(),
            lines_before,
            lines_after
        );
        output.push_str(&diff);
        if contended {
            output.push_str(&crate::tools::path_lock::contention_notice(&path));
        }

        Ok(ToolResult::success(output))
    }
}

fn resolve_edit(
    edit: &HashlineEditOp,
    index: usize,
    hash_to_lines: &std::collections::HashMap<&str, Vec<usize>>,
    total_lines: usize,
) -> Result<std::result::Result<ResolvedEdit, String>> {
    match edit {
        HashlineEditOp::Replace { pos, end, lines } => {
            let pos_ref = match HashRef::parse(pos) {
                Ok(r) => r,
                Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
            };

            let start_line = match validate_hash(&pos_ref, hash_to_lines, total_lines) {
                Ok(line) => line,
                Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
            };

            let end_line = if let Some(end_str) = end {
                let end_ref = match HashRef::parse(end_str) {
                    Ok(r) => r,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                };
                let end_line = match validate_hash(&end_ref, hash_to_lines, total_lines) {
                    Ok(line) => line,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                };
                if end_line < start_line {
                    return Ok(Err(format!(
                        "Edit #{}: end line ({}) must be >= start line ({})",
                        index + 1,
                        end_line,
                        start_line
                    )));
                }
                end_line
            } else {
                start_line
            };

            let new_lines = strip_hashline_prefixes(lines);

            Ok(Ok(ResolvedEdit {
                op: ResolvedOp::Replace {
                    start_line,
                    end_line,
                    new_lines,
                },
                index,
            }))
        }

        HashlineEditOp::Append { pos, lines } => {
            let after_line = if let Some(pos_str) = pos {
                let pos_ref = match HashRef::parse(pos_str) {
                    Ok(r) => r,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                };
                match validate_hash(&pos_ref, hash_to_lines, total_lines) {
                    Ok(line) => line,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                }
            } else {
                total_lines
            };

            let new_lines = strip_hashline_prefixes(lines);

            Ok(Ok(ResolvedEdit {
                op: ResolvedOp::Append {
                    after_line,
                    new_lines,
                },
                index,
            }))
        }

        HashlineEditOp::Prepend { pos, lines } => {
            let before_line = if let Some(pos_str) = pos {
                let pos_ref = match HashRef::parse(pos_str) {
                    Ok(r) => r,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                };
                match validate_hash(&pos_ref, hash_to_lines, total_lines) {
                    Ok(line) => line,
                    Err(e) => return Ok(Err(format!("Edit #{}: {}", index + 1, e))),
                }
            } else {
                1
            };

            let new_lines = strip_hashline_prefixes(lines);

            Ok(Ok(ResolvedEdit {
                op: ResolvedOp::Prepend {
                    before_line,
                    new_lines,
                },
                index,
            }))
        }
    }
}

fn ref_examples(line_hashes: &[(usize, String)], lines: &[&str]) -> String {
    let mut out =
        String::from("Hash refs look like this, taken from `read_file` with hashline=true:\n");
    let mut shown = 0;
    for (num, hash) in line_hashes {
        if shown == 3 {
            break;
        }
        let Some(content) = lines.get(num.saturating_sub(1)) else {
            continue;
        };
        if content.trim().is_empty() {
            continue;
        }
        let mut sample: String = content.chars().take(60).collect();
        if content.chars().count() > 60 {
            sample.push_str("...");
        }
        out.push_str(&format!(
            "  {}\n",
            super::hash::format_hashline(*num, hash, &sample)
        ));
        shown += 1;
    }
    if shown == 0 {
        out.push_str("  (this file has no non-blank lines to sample)\n");
    }
    out.push_str("Use the tag before the `|`, not the source line.");
    out
}

fn validate_hash(
    href: &HashRef,
    hash_to_lines: &std::collections::HashMap<&str, Vec<usize>>,
    _total_lines: usize,
) -> std::result::Result<usize, String> {
    match hash_to_lines.get(href.hash.as_str()) {
        None => Err(format!(
            "Hash #{} not found in file. The file may have changed since your last read. \
             Re-read with hashline=true to get updated references.",
            href.hash
        )),
        Some(lines_with_hash) if lines_with_hash.len() > 1 => {
            let line_list: Vec<String> = lines_with_hash.iter().map(|l| l.to_string()).collect();
            Err(format!(
                "Hash collision: #{} appears on {} lines ({}). \
                 This hash is ambiguous and cannot safely identify a single line. \
                 Use the `edit_file` tool with search/replace instead of hashline_edit.",
                href.hash,
                lines_with_hash.len(),
                line_list.join(", ")
            ))
        }
        Some(lines_with_hash) => {
            Ok(lines_with_hash[0])
        }
    }
}

fn edit_sort_line(edit: &ResolvedEdit) -> usize {
    match &edit.op {
        ResolvedOp::Replace { start_line, .. } => *start_line,
        ResolvedOp::Append { after_line, .. } => *after_line,
        ResolvedOp::Prepend { before_line, .. } => *before_line,
    }
}

fn detect_overlaps(edits: &[ResolvedEdit]) -> Option<String> {
    let mut ranges: Vec<(usize, usize, usize)> = edits
        .iter()
        .map(|e| {
            let (start, end) = match &e.op {
                ResolvedOp::Replace {
                    start_line,
                    end_line,
                    ..
                } => (*start_line, *end_line),
                ResolvedOp::Append { after_line, .. } => (*after_line + 1, *after_line + 1),
                ResolvedOp::Prepend { before_line, .. } => (*before_line, *before_line),
            };
            (start, end, e.index + 1)
        })
        .collect();

    ranges.sort_by_key(|r| r.0);

    for i in 0..ranges.len().saturating_sub(1) {
        let (_, end_a, idx_a) = ranges[i];
        let (start_b, _, idx_b) = ranges[i + 1];
        if end_a >= start_b {
            return Some(format!(
                "Overlapping edits: edit #{} (ending at line {}) overlaps with edit #{} (starting at line {}). \
                 Adjust the ranges so they don't overlap.",
                idx_a, end_a, idx_b, start_b
            ));
        }
    }

    None
}

fn apply_edit(lines: &mut Vec<String>, edit: &ResolvedEdit) {
    match &edit.op {
        ResolvedOp::Replace {
            start_line,
            end_line,
            new_lines,
        } => {
            let start_idx = start_line - 1;
            let end_idx = *end_line;

            let start_idx = start_idx.min(lines.len());
            let end_idx = end_idx.min(lines.len());

            lines.drain(start_idx..end_idx);

            for (i, new_line) in new_lines.iter().enumerate() {
                lines.insert(start_idx + i, new_line.clone());
            }
        }

        ResolvedOp::Append {
            after_line,
            new_lines,
        } => {
            let insert_idx = (*after_line).min(lines.len());
            for (i, new_line) in new_lines.iter().enumerate() {
                lines.insert(insert_idx + i, new_line.clone());
            }
        }

        ResolvedOp::Prepend {
            before_line,
            new_lines,
        } => {
            let insert_idx = (before_line - 1).min(lines.len());
            for (i, new_line) in new_lines.iter().enumerate() {
                lines.insert(insert_idx + i, new_line.clone());
            }
        }
    }
}

fn strip_hashline_prefixes(text: &str) -> Vec<String> {
    text.lines().map(strip_one_hashline_prefix).collect()
}

fn is_hash_tag(tag: &str) -> bool {
    tag.len() == HASH_LEN && tag.bytes().all(|b| HASH_ALPHABET.contains(&b))
}

fn strip_one_hashline_prefix(line: &str) -> String {
    if let Some(rest) = line.strip_prefix("COLLISION|") {
        return rest.to_string();
    }
    let Some(pipe) = line.find('|') else {
        return line.to_string();
    };
    let (tag, after) = (&line[..pipe], &line[pipe + 1..]);
    if is_hash_tag(tag) {
        return after.to_string();
    }
    if let Some(hash_pos) = tag.find('#') {
        let (num, hash) = (&tag[..hash_pos], &tag[hash_pos + 1..]);
        if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) && is_hash_tag(hash) {
            return after.to_string();
        }
    }
    line.to_string()
}
