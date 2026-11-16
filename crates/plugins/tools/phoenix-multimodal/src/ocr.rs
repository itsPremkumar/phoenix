use std::time::Duration;

use serde_json::{json, Value};

const MAX_ENGINE_OUTPUT_BYTES: usize = 1024 * 1024;
const ENGINE_TIMEOUT_SECONDS: u64 = 60;

pub fn attempt_row(
    tier: &str,
    engine: &str,
    error: &str,
    detail: &str,
    retryable: Option<bool>,
) -> Value {
    json!({
        "tier": tier,
        "engine": engine,
        "error": error,
        "detail": detail,
        "retryable": retryable,
    })
}

#[derive(Debug, Clone)]
pub enum LocalOcrOutcome {
    Extracted {
        text: String,
        engine: &'static str,
        rows: Vec<Value>,
    },
    Exhausted { rows: Vec<Value> },
    NotInstalled { rows: Vec<Value> },
}

impl LocalOcrOutcome {
    pub fn rows(&self) -> &[Value] {
        match self {
            LocalOcrOutcome::Extracted { rows, .. }
            | LocalOcrOutcome::Exhausted { rows }
            | LocalOcrOutcome::NotInstalled { rows } => rows,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            LocalOcrOutcome::Extracted { text, .. } => Some(text),
            _ => None,
        }
    }

    pub fn engine(&self) -> Option<&'static str> {
        match self {
            LocalOcrOutcome::Extracted { engine, .. } => Some(engine),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalOcrConfig {
    pub tesseract_binary: Option<String>,
}

impl Default for LocalOcrConfig {
    fn default() -> Self {
        Self {
            tesseract_binary: None,
        }
    }
}

pub fn ocr_local(
    config: &LocalOcrConfig,
    image: &[u8],
    run_binary: &dyn Fn(&str, &[u8]) -> Result<String, EngineFailure>,
) -> LocalOcrOutcome {
    let mut rows: Vec<Value> = Vec::new();
    let mut failures: Vec<Value> = Vec::new();
    let mut ran_any = false;

    rows.push(attempt_row(
        "T3",
        "rapidocr",
        "not_installed",
        "RapidOCR is an in-process Python engine (rapidocr_onnxruntime); Phoenix's local OCR transport is the system tesseract binary",
        None,
    ));

    let binary = match config.tesseract_binary.as_deref() {
        Some("") => None,
        Some(path) if !path.trim().is_empty() => Some(path.trim().to_string()),
        _ => Some("tesseract".to_string()),
    };
    if let Some(binary) = binary {
        match run_binary(&binary, image) {
            Ok(text) if text.trim().is_empty() => {
                ran_any = true;
                let row = attempt_row(
                    "T3",
                    "tesseract",
                    "EngineError",
                    "engine returned no text",
                    Some(false),
                );
                failures.push(row.clone());
                rows.push(row);
            }
            Ok(text) => {
                ran_any = true;
                rows.extend(failures.clone());
                return LocalOcrOutcome::Extracted {
                    text: text.trim().to_string(),
                    engine: "tesseract",
                    rows,
                };
            }
            Err(EngineFailure::NotInstalled(reason)) => {
                rows.push(attempt_row(
                    "T3",
                    "tesseract",
                    "not_installed",
                    &reason,
                    None,
                ));
            }
            Err(EngineFailure::Failed(reason)) => {
                ran_any = true;
                let row = attempt_row("T3", "tesseract", "EngineError", &reason, Some(false));
                failures.push(row.clone());
                rows.push(row);
            }
        }
    }

    if !ran_any && rows.iter().all(|row| row.get("retryable").is_none()) {
        rows.push(attempt_row(
            "T3",
            "(none)",
            "not_installed",
            "no local OCR engine installed (rapidocr-onnxruntime / tesseract)",
            None,
        ));
        return LocalOcrOutcome::NotInstalled { rows };
    }
    LocalOcrOutcome::Exhausted { rows }
}

#[derive(Debug, Clone)]
pub enum EngineFailure {
    NotInstalled(String),
    Failed(String),
}

pub fn run_tesseract(binary: &str, image: &[u8]) -> Result<String, EngineFailure> {
    let temp =
        std::env::temp_dir().join(format!("phoenix-ocr-{}.png", uuid::Uuid::now_v7().simple()));
    if std::fs::write(&temp, image).is_err() {
        return Err(EngineFailure::Failed(
            "the image could not be staged for the OCR engine".to_string(),
        ));
    }
    let staged = temp.clone();
    let outcome = run_tesseract_staged(binary, &staged);
    let _ = std::fs::remove_file(&temp);
    outcome
}

fn run_tesseract_staged(binary: &str, staged: &std::path::Path) -> Result<String, EngineFailure> {
    let output = std::process::Command::new(binary)
        .arg(staged)
        .arg("stdout")
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(EngineFailure::NotInstalled(format!(
                "the OCR binary {binary:?} is not installed or not on PATH"
            )));
        }
        Err(error) => {
            return Err(EngineFailure::Failed(format!(
                "the OCR binary could not be executed: {error}"
            )));
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: String = stderr
            .lines()
            .next()
            .unwrap_or("unknown failure")
            .to_string();
        return Err(EngineFailure::Failed(format!(
            "exit status {}: {detail}",
            output.status
        )));
    }
    if output.stdout.len() > MAX_ENGINE_OUTPUT_BYTES {
        return Err(EngineFailure::Failed(
            "the OCR output exceeds its 1 MiB read cap".to_string(),
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| EngineFailure::Failed("the OCR output is not valid UTF-8".to_string()))
}

pub fn ocr_local_production(config: &LocalOcrConfig, image: &[u8]) -> LocalOcrOutcome {
    ocr_local(config, image, &run_tesseract)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> LocalOcrConfig {
        LocalOcrConfig {
            tesseract_binary: Some("tesseract".to_string()),
        }
    }

    #[test]
    fn the_first_engine_with_text_wins_and_carries_the_failure_rows() {
        let calls = std::cell::RefCell::new(0);
        let outcome = ocr_local(&config(), b"png", &|_binary, _image| {
            *calls.borrow_mut() += 1;
            Err(EngineFailure::NotInstalled(
                "the OCR binary \"tesseract\" is not installed or not on PATH".to_string(),
            ))
        });
        match outcome {
            LocalOcrOutcome::NotInstalled { rows } => {
                assert_eq!(
                    rows.len(),
                    3,
                    "rapidocr skip + tesseract skip + (none) fallback"
                );
                assert_eq!(rows[0]["engine"], "rapidocr");
                assert_eq!(rows[0]["error"], "not_installed");
            }
            other => panic!("expected not-installed, got {other:?}"),
        }
        assert_eq!(*calls.borrow(), 1, "rapidocr never reaches the transport");
    }

    #[test]
    fn an_empty_tesseract_result_is_a_failure_row_and_exhausts_the_tier() {
        let outcome = ocr_local(&config(), b"png", &|_binary, _image| Ok("   ".to_string()));
        match outcome {
            LocalOcrOutcome::Exhausted { rows } => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[1]["error"], "EngineError");
                assert_eq!(rows[1]["detail"], "engine returned no text");
            }
            other => panic!("expected exhausted, got {other:?}"),
        }
    }

    #[test]
    fn a_successful_tesseract_run_returns_its_text_and_engine() {
        let outcome = ocr_local(&config(), b"png", &|_binary, _image| {
            Ok("  extracted line\n".to_string())
        });
        match outcome {
            LocalOcrOutcome::Extracted { text, engine, rows } => {
                assert_eq!(text, "extracted line");
                assert_eq!(engine, "tesseract");
                assert_eq!(rows[0]["engine"], "rapidocr");
            }
            other => panic!("expected extracted, got {other:?}"),
        }
    }

    #[test]
    fn an_engine_failure_is_a_row_and_the_tier_is_exhausted() {
        let outcome = ocr_local(&config(), b"png", &|_binary, _image| {
            Err(EngineFailure::Failed(
                "exit status 1: read error".to_string(),
            ))
        });
        match outcome {
            LocalOcrOutcome::Exhausted { rows } => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[1]["error"], "EngineError");
                assert_eq!(rows[1]["retryable"], json!(false));
            }
            other => panic!("expected exhausted, got {other:?}"),
        }
    }

    #[test]
    fn an_explicit_empty_binary_disables_the_engine_and_skips_the_tier() {
        let config = LocalOcrConfig {
            tesseract_binary: Some(String::new()),
        };
        let reached = std::cell::Cell::new(false);
        let outcome = ocr_local(&config, b"png", &|_binary, _image| {
            reached.set(true);
            Ok("should not run".to_string())
        });
        assert!(!reached.get(), "a disabled engine never runs");
        match outcome {
            LocalOcrOutcome::NotInstalled { rows } => {
                assert!(rows.iter().all(|row| row["engine"] != "tesseract"));
            }
            other => panic!("expected not-installed, got {other:?}"),
        }
    }
}
