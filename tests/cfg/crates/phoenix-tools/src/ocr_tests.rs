// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\ocr.rs
// original inline module name: tests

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
            // Only tesseract is reachable through the transport; the rapidocr
            // skip row is structural.
            Err(EngineFailure::NotInstalled(
                "the OCR binary \"tesseract\" is not installed or not on PATH".to_string(),
            ))
        });
        match outcome {
            LocalOcrOutcome::NotInstalled { rows } => {
                assert_eq!(rows.len(), 3, "rapidocr skip + tesseract skip + (none) fallback");
                assert_eq!(rows[0]["engine"], "rapidocr");
                assert_eq!(rows[0]["error"], "not_installed");
            }
            other => panic!("expected not-installed, got {other:?}"),
        }
        assert_eq!(*calls.borrow(), 1, "rapidocr never reaches the transport");
