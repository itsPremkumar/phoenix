use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const SPILL_DIR: &str = ".phoenix/spill";

pub const SPILL_MARKER: &str = "[output truncated";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpillWindow {
    pub head: usize,
    pub tail: usize,
}

impl Default for SpillWindow {
    fn default() -> Self {
        Self {
            head: 4 * 1024,
            tail: 4 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spill {
    pub path: String,
    pub total_bytes: usize,
    pub kept_bytes: usize,
    pub spilled_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpillResult {
    pub window: String,
    pub spill: Option<Spill>,
}

pub fn spill(
    root: &Path,
    run_id: &str,
    call_id: &str,
    content: &str,
    budget: usize,
    window: SpillWindow,
) -> Result<SpillResult, std::io::Error> {
    if content.len() <= budget {
        return Ok(SpillResult {
            window: content.to_string(),
            spill: None,
        });
    }
    let head = window.head.min(budget / 2);
    let tail = window.tail.min(budget.saturating_sub(head));
    let head_end = floor_boundary(content, head);
    let tail_start = ceil_boundary(content, content.len().saturating_sub(tail));
    let omitted = content[head_end..tail_start].to_string();

    let relative = PathBuf::from(SPILL_DIR)
        .join(run_id)
        .join(format!("{call_id}.txt"));
    let absolute = root.join(&relative);
    if let Some(parent) = absolute.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&absolute, &omitted)?;

    let marker = format!(
        "\n\n[output truncated: {} bytes omitted; the full output is at {}]\n\n",
        omitted.len(),
        relative.display().to_string().replace('\\', "/")
    );
    let kept = format!(
        "{}{}{}",
        &content[..head_end],
        marker,
        &content[tail_start..]
    );
    let kept_bytes = kept.len();
    Ok(SpillResult {
        window: kept,
        spill: Some(Spill {
            path: relative.to_string_lossy().replace('\\', "/"),
            total_bytes: content.len(),
            kept_bytes,
            spilled_bytes: omitted.len(),
        }),
    })
}

fn floor_boundary(content: &str, index: usize) -> usize {
    let mut index = index.min(content.len());
    while index > 0 && !content.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(content: &str, index: usize) -> usize {
    let mut index = index.min(content.len());
    while index < content.len() && !content.is_char_boundary(index) {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_result_is_returned_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run",
            "call",
            "small",
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert_eq!(result.window, "small");
        assert!(result.spill.is_none());
    }

    #[test]
    fn a_large_result_is_spilled_and_the_window_keeps_both_ends() {
        let dir = tempfile::tempdir().unwrap();
        let content = format!("START{}{}END", "x".repeat(20_000), "");
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert!(result.window.starts_with("START"));
        assert!(result.window.ends_with("END"));
        assert!(result.window.contains("[output truncated"));
        let spill = result.spill.expect("the output should have been spilled");
        assert_eq!(spill.total_bytes, content.len());
        assert!(spill.spilled_bytes > 0);
    }

    #[test]
    fn the_spilled_bytes_are_recoverable_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let content = format!("START{}END", "y".repeat(9_000));
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let spill = result.spill.unwrap();
        let written = std::fs::read_to_string(dir.path().join(&spill.path)).unwrap();
        assert_eq!(written.len(), spill.spilled_bytes);
        assert!(!written.contains("START"));
        assert!(!written.contains("END"));
    }

    #[test]
    fn the_spill_path_is_inside_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"z".repeat(10_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let spill = result.spill.unwrap();
        assert!(spill.path.starts_with(SPILL_DIR));
        assert!(!spill.path.contains(".."));
    }

    #[test]
    fn the_window_never_exceeds_the_budget_by_much() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"q".repeat(50_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert!(result.window.len() < 1024 + 200);
    }

    #[test]
    fn a_multibyte_result_is_cut_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let content = "é".repeat(10_000);
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert!(result.window.is_char_boundary(result.window.len()));
        assert!(result.spill.is_some());
    }

    #[test]
    fn two_calls_write_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let first = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"a".repeat(9_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let second = spill(
            dir.path(),
            "run-1",
            "call-2",
            &"b".repeat(9_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert_ne!(first.spill.unwrap().path, second.spill.unwrap().path);
    }
}
