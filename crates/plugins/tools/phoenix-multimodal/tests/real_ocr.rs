//! Real-model integration: runs only when `PHOENIX_OCR_MODELS_DIR` points at
//! a directory holding the ocrs ONNX models (`det.onnx`, `rec.onnx`).
//! Without models it prints `UNRUN` and returns; it is never counted as passed.
//!
//! RULING (2026-12-20): the ONNX Runtime coexistence gate ruled out OAR-OCR
//! next to sherpa-onnx's static ONNX Runtime, so this engine is `ocrs`. The
//! models are the official ONNX exports from the ocrs-models bucket
//! (`https://ocrs-models.s3-accelerate.amazonaws.com/`), installed by
//! `powershell/ocr/Install-OcrModels.ps1`.

use std::path::Path;
use std::time::Instant;

use base64::Engine;

use phoenix_multimodal::ocr::ocr_models::{DET_MODEL_FILE, REC_MODEL_FILE};
use phoenix_multimodal::ocr::{resolve_ocr_models, LocalOcrEngine};

/// A 320x100 white page with black bold "HELLO", a valid RGB PNG embedded so
/// the test needs no extra fixture file. The chunk CRCs are valid and the
/// `image` crate decodes it (asserted by `the_fixture_is_a_valid_png`).
const HELLO_PNG_BASE64: &str = "\
iVBORw0KGgoAAAANSUhEUgAAAUAAAABkCAIAAAB4uH5pAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAP3SURBVHhe7d3hUepqFIbR04xd0IQ10IIt2IEdUIEV0IAN2IANWIBnc9l3Jhk/QBC9eblr/STJhmF8/AhI/PMBxBIwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBMwBBPwjXt/f39+fn54eLi/v/8zV7fU7ZvN5u3trfcmzZUDfnp66p+OibqxN5/SB8z1trnhHV2sh068vLz0ton6ie/Nl/qhsUN1X9Vn38cp9Rhq/z6SHALe6aET0QHXqvv4+NjTz1GPxGqcRcA7PXQiN+AqcLVa9eiLbLfbnsXiCXinh06EBlz19tDvqdPmnsiyCXinh04kBlyvnL+59k7VQ+25LJiAd3roRGLAx9+yqrPiaZOvr6+1zNZd9+aR+o3Qe7NUNxXw1+/opLiAh5P3Kt0jKdYZb+/3Sf1G6J1YKgGPxQV8d3fX4+a+cjZbq3Hv/Yk3pRdOwGNZAR9aRWvt7T1OOdSwRXjhBDyWFfB6ve5ZE7Umn3USO3xKizPhJRPwWFbAPWju3I+CKtQ+cs5HSksm4LGggIczywUr53Al9yp6yQQ8FhTw8Km4bOZms+njJ1arVW9meQQ8FhTw8M+ev/721dShxbw3szy/EfA39ei5a93RoXiCAq7De9DEZb/LDp0Gex9rsQR8mwHXHfXmM/XxcxdP46cJWMAzffycgBdLwAKe6ePnBLxYAhbwTB8/J+DFErCAZ/r4OQEv1m8EXDf25lP6gLneNvfNOzopPeDLnopD1wPwLvRiCXgsKODh14B9Dvw/IeCxoICHT8Vlfz51xVH8DgGPBQV8aNm84Ku8wyvy+FvoJRPwWFDApQfNnftsHDoB9m2kJRPwWFbAw28RlbPefLrKEH6ZgMeyAq5FsmfNVZO9xymHrunh9fPCCXgsK+By6JpYXynwyDWx6gH3TiySgMfiAj5ycclah4+8DB5+B3jv6ws4/5WbCvhinxMalnaZnviPHxq7d+gkdu/x03WhK91D6/aeS1Iun4B3biPgWmav+J8Z/IekCALeuY2Ay5Gz2bP46CiFgHduJuBSr3u/uQ6rN4iAd24p4FKvpYcXyjqpnodaw3sKCQS8c2MB79VSPPyew1A9AxbeRFcOmKWp1Xi73daCXIl2rP+qW9br9Waz8W5zLgFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDMAFDrI+Pvz/rOB1i2LFzAAAAAElFTkSuQmCC";

#[test]
fn the_fixture_is_a_valid_png() {
    use image::GenericImageView;

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(HELLO_PNG_BASE64)
        .expect("fixture base64 decodes");
    let decoded = image::load_from_memory(&bytes).expect("fixture decodes as an image");
    assert_eq!(decoded.dimensions(), (320, 100));
}

#[test]
fn reads_a_known_word_from_the_committed_fixture() {
    let Some(root) = std::env::var_os("PHOENIX_OCR_MODELS_DIR") else {
        eprintln!("UNRUN: PHOENIX_OCR_MODELS_DIR is not set");
        return;
    };
    let root = Path::new(&root);
    let files = match resolve_ocr_models(root) {
        Ok(files) => files,
        Err(error) => {
            let any_model_present = [DET_MODEL_FILE, REC_MODEL_FILE]
                .iter()
                .any(|name| root.join(name).is_file());
            assert!(
                !any_model_present,
                "PHOENIX_OCR_MODELS_DIR holds an incomplete ocrs model set: {error}"
            );
            eprintln!("UNRUN: PHOENIX_OCR_MODELS_DIR does not hold ocrs models: {error}");
            return;
        }
    };
    let load_started = Instant::now();
    let engine = LocalOcrEngine::new(&files, 4).expect("engine builds");
    let load_ms = load_started.elapsed().as_millis();
    let image = base64::engine::general_purpose::STANDARD
        .decode(HELLO_PNG_BASE64)
        .expect("fixture decodes");

    let infer_started = Instant::now();
    let lines = engine.recognize(&image).expect("recognize");
    let infer_ms = infer_started.elapsed().as_millis();
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    eprintln!(
        "model load {load_ms} ms; 320x100 page {infer_ms} ms; {} lines: {text}",
        lines.len()
    );
    assert!(
        text.to_uppercase().contains("HELLO"),
        "expected HELLO, got {text:?}"
    );
}
