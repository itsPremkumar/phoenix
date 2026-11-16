use crate::shim::config::Config;

const STT_ENGINES: [&str; 4] = ["groq", "local", "openai_compatible", "voicebox"];
const TTS_ENGINES: [&str; 4] = ["openai", "local", "openai_compatible", "voicebox"];

fn stt_enabled(config: &Config, engine: &str) -> bool {
    let Some(stt) = config.providers.stt.as_ref() else {
        return false;
    };
    match engine {
        "groq" => stt.groq.as_ref().is_some_and(|g| g.enabled),
        "local" => stt.local.as_ref().is_some_and(|l| l.enabled),
        "openai_compatible" => stt.openai_compatible.as_ref().is_some_and(|c| c.enabled),
        "voicebox" => stt.voicebox.as_ref().is_some_and(|v| v.enabled),
        _ => false,
    }
}

fn tts_enabled(config: &Config, engine: &str) -> bool {
    let Some(tts) = config.providers.tts.as_ref() else {
        return false;
    };
    match engine {
        "openai" => tts.openai.as_ref().is_some_and(|o| o.enabled),
        "local" => tts.local.as_ref().is_some_and(|l| l.enabled),
        "openai_compatible" => tts.openai_compatible.as_ref().is_some_and(|c| c.enabled),
        "voicebox" => tts.voicebox.as_ref().is_some_and(|v| v.enabled),
        _ => false,
    }
}

pub fn voice_flags_switched_off(prev: &Config, next: &Config) -> Vec<String> {
    let mut off = Vec::new();
    for engine in STT_ENGINES {
        if stt_enabled(prev, engine) && !stt_enabled(next, engine) {
            off.push(format!("providers.stt.{engine}.enabled"));
        }
    }
    for engine in TTS_ENGINES {
        if tts_enabled(prev, engine) && !tts_enabled(next, engine) {
            off.push(format!("providers.tts.{engine}.enabled"));
        }
    }
    off
}
