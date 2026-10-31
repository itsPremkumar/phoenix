// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-voice\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_engines_parse_from_their_names() {
        assert_eq!(SttEngine::parse("groq"), Some(SttEngine::Groq));
        assert_eq!(
            SttEngine::parse("local_whisper"),
            Some(SttEngine::LocalWhisper)
        );
        assert_eq!(SttEngine::parse("nonsense"), None);
        assert_eq!(
            TtsEngine::parse("openai"),
            Some(TtsEngine::OpenAiCompatible)
        );
    }

    #[test]
    fn an_engine_has_a_default_base_url_and_model() {
        let config = SttConfig::new(SttEngine::Groq);
        assert_eq!(config.base_url, "https://api.groq.com/openai/v1");
        assert_eq!(config.model, "whisper-large-v3-turbo");
        let synthesis = TtsConfig::new(TtsEngine::OpenAiCompatible);
        assert_eq!(synthesis.voice, "alloy");
    }

    #[tokio::test]
    async fn an_empty_chain_refuses_rather_than_silently_doing_nothing() {
        let chain = SttChain::new();
        assert!(chain.is_empty());
        let error = chain
            .transcribe(&PathBuf::from("audio.wav"))
            .await
            .expect_err("must fail");
        assert!(matches!(error, VoiceError::NotConfigured));
    }

    #[tokio::test]
    async fn a_chain_that_falls_through_reports_every_failure() {
        struct Failing;
        #[async_trait]
        impl Transcriber for Failing {
            fn name(&self) -> &'static str {
                "failing"
            }
            async fn transcribe(
                &self,
                _audio: &PathBuf,
                _config: &SttConfig,
            ) -> Result<String, VoiceError> {
                Err(VoiceError::Engine {
                    engine: "failing".into(),
                    reason: "down".into(),
                })
            }
