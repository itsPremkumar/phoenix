// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\multimodal_voice.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn pcm_wav_has_correct_mono_pcm16_header() {
        let wav = pcm_wav(16_000, &[0, 0, 1, 0]).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4);
    }

    #[test]
    fn energy_detector_uses_pcm16_amplitude_without_overflow() {
        assert_eq!(pcm_rms(&[0, 0, 0, 0]), 0);
        assert_eq!(pcm_rms(&[0xff, 0x7f, 0x01, 0x80]), 32_767);
    }

    #[test]
    fn malformed_pcm_is_rejected_before_provider_calls() {
        assert!(pcm_wav(16_000, &[]).is_err());
        assert!(pcm_wav(16_000, &[1]).is_err());
        assert!(decode_pcm("not base64", 128).is_err());
    }
