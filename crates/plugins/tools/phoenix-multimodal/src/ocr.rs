use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rten::Model;
use serde_json::{json, Value};

#[path = "ocr_models.rs"]
pub mod ocr_models;

pub use ocr_models::{resolve_ocr_models, OcrModelFiles};

const MAX_ENGINE_OUTPUT_BYTES: usize = 1024 * 1024;

/// Stable identifier of the local OCR engine in capability rows and headers.
pub const LOCAL_ENGINE: &str = "ocrs";
/// The local engine is the first OCR tier: it runs fully on this machine.
pub const LOCAL_TIER: &str = "T0";

/// Typed failures of the local OCR engine and its model resolution.
#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("the OCR model file is missing: {path}")]
    ModelMissing { path: PathBuf },
    #[error("the image is not a valid image: {reason}")]
    ImageInvalid { reason: String },
    #[error("the local OCR engine could not start: {reason}")]
    EngineInit { reason: String },
    #[error("the local OCR engine failed: {reason}")]
    Inference { reason: String },
    #[error("local OCR is not configured: {detail}")]
    NotConfigured { detail: String },
    #[error("local OCR is not supported on this platform: {platform}")]
    Unsupported { platform: String },
}

/// One recognized line of text and the recognizer's confidence in it.
///
/// The local `ocrs` engine does not produce a recognition score and reports
/// `0.0`; a scoring engine can fill the field in without a shape change.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
}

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
    Exhausted {
        rows: Vec<Value>,
    },
    NotInstalled {
        rows: Vec<Value>,
    },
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

/// Whether the local OCR engine can run on the host this code was built for.
fn platform_supports_local_ocr() -> bool {
    cfg!(any(windows, target_os = "linux", target_os = "macos"))
}

/// Reject empty bytes before the decoder runs, so a blank upload is reported
/// as the typed image error rather than an opaque engine failure.
fn validate_image_bytes(image: &[u8]) -> Result<(), OcrError> {
    if image.is_empty() {
        return Err(OcrError::ImageInvalid {
            reason: "the image upload is empty".to_string(),
        });
    }
    Ok(())
}

/// The typed local-OCR settings the hosts pass from `tools.*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalOcrSettings {
    pub enabled: bool,
    pub models_dir: Option<PathBuf>,
    pub threads: i32,
}

impl LocalOcrSettings {
    /// Normalize the configured directory: a blank value means unset, never `.`.
    pub fn new(enabled: bool, models_dir: Option<&str>, threads: i32) -> Self {
        let models_dir = models_dir
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from);
        Self {
            enabled,
            models_dir,
            threads: threads.max(1),
        }
    }

    /// Resolve the model files when local OCR is enabled.
    ///
    /// `Ok(None)` means the operator did not enable it. Enabled without a
    /// model directory is a typed error, never a silent fallback.
    pub fn resolve(&self) -> Result<Option<OcrModelFiles>, OcrError> {
        if !self.enabled {
            return Ok(None);
        }
        let dir = self
            .models_dir
            .as_deref()
            .ok_or_else(|| OcrError::NotConfigured {
                detail: "tools.ocr_local is true but tools.ocr_models_dir is not set".to_string(),
            })?;
        resolve_ocr_models(dir).map(Some)
    }
}

/// The OCR capability row for the local engine.
pub fn local_capability_row(available: bool, detail: &str) -> Value {
    json!({
        "kind": "ocr",
        "capability": "ocr",
        "tier": LOCAL_TIER,
        "engine": LOCAL_ENGINE,
        "status": if available { "available" } else { "not_configured" },
        "requests": true,
        "executor": if available { "local_ocrs" } else { "unconfigured" },
        "detail": detail,
    })
}

/// One OCR pipeline per model directory and configured thread count.
type EngineCache = Mutex<BTreeMap<(PathBuf, i32), Arc<LocalOcrEngine>>>;

/// Process-wide engine cache. The engine is `Send + Sync`, so concurrent OCR
/// requests share one set of models instead of each loading them.
static LOCAL_ENGINES: OnceLock<EngineCache> = OnceLock::new();

/// Return the shared engine for these model files, building it on first use.
pub fn shared_engine(files: &OcrModelFiles, threads: i32) -> Result<Arc<LocalOcrEngine>, OcrError> {
    let cache = LOCAL_ENGINES.get_or_init(|| Mutex::new(BTreeMap::new()));
    let key = (files.directory().to_path_buf(), threads.max(1));
    let mut engines = cache.lock().map_err(|_| OcrError::EngineInit {
        reason: "the OCR engine cache lock is poisoned".to_string(),
    })?;
    if let Some(engine) = engines.get(&key) {
        return Ok(Arc::clone(engine));
    }
    let engine = Arc::new(LocalOcrEngine::new(files, key.1)?);
    engines.insert(key, Arc::clone(&engine));
    Ok(engine)
}

/// A local OCR pipeline built from operator-supplied ONNX model files.
///
/// RTen 0.28 loads ONNX through its default `onnx_format` feature; the
/// deprecated `rten_format` feature is deliberately not enabled.
pub struct LocalOcrEngine {
    engine: OcrEngine,
}

impl std::fmt::Debug for LocalOcrEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The engine holds model weights with no inspectable state.
        f.debug_struct("LocalOcrEngine").finish_non_exhaustive()
    }
}

impl LocalOcrEngine {
    /// Build the detector/recognizer pipeline.
    ///
    /// Every model file is checked before RTen sees it, so a missing file is a
    /// [`OcrError::ModelMissing`] naming the path rather than an opaque load
    /// error. The files are the official ONNX exports (`det.onnx`,
    /// `rec.onnx`) from the ocrs-models bucket. `_threads` only keys the shared-engine cache: RTen runs on a
    /// process-wide thread pool (`RTEN_NUM_THREADS`) and `ocrs` exposes no
    /// per-engine thread setting.
    pub fn new(files: &OcrModelFiles, _threads: i32) -> Result<Self, OcrError> {
        if !platform_supports_local_ocr() {
            return Err(OcrError::Unsupported {
                platform: std::env::consts::OS.to_string(),
            });
        }
        files.validate()?;
        let detection_model =
            Model::load_file(&files.det).map_err(|error| OcrError::EngineInit {
                reason: format!("{}: {error}", files.det.display()),
            })?;
        let recognition_model =
            Model::load_file(&files.rec).map_err(|error| OcrError::EngineInit {
                reason: format!("{}: {error}", files.rec.display()),
            })?;
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(detection_model),
            recognition_model: Some(recognition_model),
            ..OcrEngineParams::default()
        })
        .map_err(|error| OcrError::EngineInit {
            reason: error.to_string(),
        })?;
        Ok(Self { engine })
    }

    /// Recognize every text line in an encoded image.
    pub fn recognize(&self, image: &[u8]) -> Result<Vec<OcrLine>, OcrError> {
        validate_image_bytes(image)?;
        let decoded = image::load_from_memory(image)
            .map_err(|error| OcrError::ImageInvalid {
                reason: error.to_string(),
            })?
            .into_rgb8();
        let source =
            ImageSource::from_bytes(decoded.as_raw(), decoded.dimensions()).map_err(|error| {
                OcrError::ImageInvalid {
                    reason: error.to_string(),
                }
            })?;
        let input = self.engine.prepare_input(source).map_err(inference_error)?;
        let words = self.engine.detect_words(&input).map_err(inference_error)?;
        let lines = self.engine.find_text_lines(&input, &words);
        let recognized = self
            .engine
            .recognize_text(&input, &lines)
            .map_err(inference_error)?;
        Ok(recognized
            .into_iter()
            .flatten()
            .filter_map(|line| {
                let text = line.to_string().trim().to_string();
                if text.is_empty() {
                    return None;
                }
                Some(OcrLine {
                    text,
                    confidence: 0.0,
                })
            })
            .collect())
    }
}

fn inference_error(error: ocrs::OcrError) -> OcrError {
    OcrError::Inference {
        reason: error.to_string(),
    }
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

    #[test]
    fn blank_image_bytes_are_a_typed_image_error() {
        let error = validate_image_bytes(b"").expect_err("blank bytes are not an image");
        assert!(matches!(error, OcrError::ImageInvalid { .. }));
    }

    #[test]
    fn a_missing_recognizer_model_is_a_typed_model_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(ocr_models::DET_MODEL_FILE), b"det").expect("write det");
        let files = OcrModelFiles {
            det: dir.path().join(ocr_models::DET_MODEL_FILE),
            rec: dir.path().join(ocr_models::REC_MODEL_FILE),
        };

        let error = LocalOcrEngine::new(&files, 1).expect_err("a missing model must fail closed");
        assert!(
            matches!(&error, OcrError::ModelMissing { path } if path.ends_with(ocr_models::REC_MODEL_FILE)),
            "{error:?}"
        );
    }

    #[test]
    fn the_local_ocr_capability_row_names_the_engine_and_tier() {
        let available = local_capability_row(true, "models resolve");
        assert_eq!(available["engine"], LOCAL_ENGINE);
        assert_eq!(available["tier"], LOCAL_TIER);
        assert_eq!(available["status"], "available");

        let missing = local_capability_row(false, "no models");
        assert_eq!(missing["engine"], LOCAL_ENGINE);
        assert_eq!(missing["tier"], LOCAL_TIER);
        assert_eq!(missing["status"], "not_configured");
    }

    #[test]
    fn the_local_ocr_settings_resolve_only_when_enabled_and_configured() {
        let dir = tempfile::tempdir().expect("temp dir");
        for name in [ocr_models::DET_MODEL_FILE, ocr_models::REC_MODEL_FILE] {
            std::fs::write(dir.path().join(name), b"model").expect("write model");
        }
        let dir_text = dir.path().display().to_string();

        let disabled = LocalOcrSettings::new(false, Some(&dir_text), 2);
        assert!(matches!(disabled.resolve(), Ok(None)));

        let missing_dir = LocalOcrSettings::new(true, None, 2);
        assert!(matches!(
            missing_dir.resolve(),
            Err(OcrError::NotConfigured { .. })
        ));

        let enabled = LocalOcrSettings::new(true, Some(&dir_text), 2);
        let files = enabled
            .resolve()
            .expect("models resolve")
            .expect("enabled resolves models");
        assert_eq!(files.directory(), dir.path());
    }

    #[test]
    fn the_engine_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LocalOcrEngine>();
    }
}
