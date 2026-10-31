// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\office.rs
// original inline module name: multimodal_contract_tests

    use super::{
        ocr_media_type, stt_media_type, supported_tts_engine, valid_http_endpoint,
        valid_image_size, valid_tts_voice,
    };

    #[test]
    fn tts_voice_ids_cannot_become_paths_or_headers() {
        assert!(valid_tts_voice("en_US-ryan"));
        assert!(valid_tts_voice("voice1"));
        assert!(!valid_tts_voice(""));
        assert!(!valid_tts_voice("../voice"));
        assert!(!valid_tts_voice("voice name"));
        assert!(!valid_tts_voice(&"v".repeat(65)));
    }

    #[test]
    fn tts_engine_hint_must_match_a_real_configured_provider_kind() {
        assert!(supported_tts_engine("phoenix_openai_compatible"));
        assert!(supported_tts_engine("openai_compatible"));
        assert!(!supported_tts_engine("kokoro"));
        assert!(!supported_tts_engine("unknown"));
    }

    #[test]
    fn configured_multimodal_endpoints_must_be_absolute_http_urls() {
        assert!(valid_http_endpoint(Some("https://speech.example/v1/audio")));
        assert!(valid_http_endpoint(Some("http://127.0.0.1:8080/transcribe")));
        assert!(!valid_http_endpoint(None));
        assert!(!valid_http_endpoint(Some("file:///tmp/audio")));
        assert!(!valid_http_endpoint(Some("/v1/audio")));
    }

    #[test]
    fn stt_upload_suffixes_have_a_fixed_media_type_allowlist() {
        assert_eq!(stt_media_type("webm"), Some("audio/webm"));
        assert_eq!(stt_media_type("m4a"), Some("audio/mp4"));
        assert_eq!(stt_media_type("exe"), None);
    }

    #[test]
    fn ocr_upload_suffixes_have_a_fixed_media_type_allowlist() {
        assert_eq!(ocr_media_type("png"), Some("image/png"));
        assert_eq!(ocr_media_type("jpeg"), Some("image/jpeg"));
        assert_eq!(ocr_media_type("gif"), Some("image/gif"));
        assert_eq!(ocr_media_type("svg"), None);
    }

    #[test]
    fn image_generation_size_is_bounded_and_unambiguous() {
        assert!(valid_image_size("512x512"));
        assert!(valid_image_size("4096x64"));
        assert!(!valid_image_size("512"));
        assert!(!valid_image_size("1x512"));
        assert!(!valid_image_size("512x50000"));
        assert!(!valid_image_size("512x512/../../secret"));
    }
