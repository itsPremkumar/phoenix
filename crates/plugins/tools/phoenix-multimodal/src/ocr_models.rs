//! Model-file resolution for the local OCR engine.
//!
//! The operator installs the detector and recognizer models under
//! `tools.ocr_models_dir`; this module is the single place that turns that
//! directory into typed paths. It never downloads and never guesses another
//! location: a missing file is a typed error that names the path.
//!
//! RULING (2026-12-20): the ONNX Runtime coexistence gate ruled out OAR-OCR
//! next to sherpa-onnx's statically linked ONNX Runtime, so the engine is
//! `ocrs` (RTen runtime). The layout is `<dir>/det.onnx` + `<dir>/rec.onnx`,
//! the official ONNX exports published in the ocrs-models S3 bucket.

use std::path::{Path, PathBuf};

use crate::ocr::OcrError;

/// The text-detection model file name.
pub const DET_MODEL_FILE: &str = "det.onnx";
/// The text-recognition model file name.
pub const REC_MODEL_FILE: &str = "rec.onnx";

/// Resolved model files for one local OCR engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrModelFiles {
    pub det: PathBuf,
    pub rec: PathBuf,
}

impl OcrModelFiles {
    /// The model directory the files were resolved from.
    pub fn directory(&self) -> &Path {
        self.det.parent().unwrap_or_else(|| Path::new(""))
    }

    /// Check that every resolved file still exists.
    pub fn validate(&self) -> Result<(), OcrError> {
        for path in [&self.det, &self.rec] {
            if !path.is_file() {
                return Err(OcrError::ModelMissing { path: path.clone() });
            }
        }
        Ok(())
    }
}

/// Resolve `det.onnx` and `rec.onnx` under `dir`.
pub fn resolve_ocr_models(dir: &Path) -> Result<OcrModelFiles, OcrError> {
    let files = OcrModelFiles {
        det: dir.join(DET_MODEL_FILE),
        rec: dir.join(REC_MODEL_FILE),
    };
    files.validate()?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_detector_model_names_the_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(REC_MODEL_FILE), b"rec").expect("write rec");

        let error = resolve_ocr_models(dir.path()).expect_err("must fail closed");
        let message = error.to_string();
        assert!(message.contains(DET_MODEL_FILE), "{message}");
        assert!(
            message.contains(&dir.path().display().to_string()),
            "the error must name the full path: {message}"
        );
    }

    #[test]
    fn a_missing_recognizer_model_names_the_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(DET_MODEL_FILE), b"det").expect("write det");

        let error = resolve_ocr_models(dir.path()).expect_err("must fail closed");
        let message = error.to_string();
        assert!(message.contains(REC_MODEL_FILE), "{message}");
    }

    #[test]
    fn a_complete_model_dir_resolves_every_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        for name in [DET_MODEL_FILE, REC_MODEL_FILE] {
            std::fs::write(dir.path().join(name), b"model").expect("write model");
        }

        let files = resolve_ocr_models(dir.path()).expect("complete dir resolves");
        assert_eq!(files.det, dir.path().join(DET_MODEL_FILE));
        assert_eq!(files.rec, dir.path().join(REC_MODEL_FILE));
        assert_eq!(files.directory(), dir.path());
    }
}
