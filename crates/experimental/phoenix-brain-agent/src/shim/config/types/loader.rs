use super::*;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigLoadStatus {
    pub autofixed: bool,
    pub recovered: bool,
    pub recovery_reason: Option<String>,
}

impl ConfigLoadStatus {
    fn clean() -> Self {
        Self::default()
    }
}

impl Config {
    pub fn voice_config(&self) -> VoiceConfig {
        let stt = self.providers.stt.as_ref();
        let tts = self.providers.tts.as_ref();

        let provider_stt = crate::brain::provider::factory::active_provider_stt(self);
        let provider_tts = crate::brain::provider::factory::active_provider_tts(self);

        let groq_enabled = stt.and_then(|s| s.groq.as_ref()).is_some_and(|g| g.enabled);
        let local_stt_enabled = stt
            .and_then(|s| s.local.as_ref())
            .is_some_and(|l| l.enabled);
        let openai_compatible_stt_enabled = stt
            .and_then(|s| s.openai_compatible.as_ref())
            .is_some_and(|c| c.enabled);
        let voicebox_stt_enabled = stt
            .and_then(|s| s.voicebox.as_ref())
            .is_some_and(|v| v.enabled);

        let stt_enabled = groq_enabled
            || local_stt_enabled
            || openai_compatible_stt_enabled
            || voicebox_stt_enabled
            || provider_stt.is_some();
        let stt_mode = if local_stt_enabled {
            SttMode::Local
        } else {
            SttMode::Api
        };
        let local_stt_model = stt
            .and_then(|s| s.local.as_ref())
            .map(|l| l.model.clone())
            .unwrap_or_else(default_local_stt_model);
        let stt_compat = stt
            .and_then(|s| s.openai_compatible.as_ref())
            .filter(|c| c.enabled);
        let stt_base_url = provider_stt
            .as_ref()
            .map(|(_, url, _)| url.clone())
            .or_else(|| stt_compat.and_then(|c| c.base_url.clone()));
        let stt_model = provider_stt
            .as_ref()
            .map(|(_, _, m)| m.clone())
            .or_else(|| stt_compat.and_then(|c| c.model.clone()))
            .or_else(|| Some("whisper-large-v3-turbo".to_string()));
        let stt_api_key = provider_stt
            .as_ref()
            .map(|(key, _, _)| key.clone())
            .filter(|k| !k.is_empty())
            .or_else(|| stt_compat.and_then(|c| c.api_key.clone()))
            .or_else(|| {
                stt.and_then(|s| s.groq.as_ref())
                    .filter(|g| g.enabled)
                    .and_then(|g| g.api_key.clone())
            });

        let openai_tts_enabled = tts
            .and_then(|t| t.openai.as_ref())
            .is_some_and(|o| o.enabled);
        let local_tts_enabled = tts
            .and_then(|t| t.local.as_ref())
            .is_some_and(|l| l.enabled);
        let openai_compatible_tts_enabled = tts
            .and_then(|t| t.openai_compatible.as_ref())
            .is_some_and(|c| c.enabled);
        let voicebox_tts_enabled = tts
            .and_then(|t| t.voicebox.as_ref())
            .is_some_and(|v| v.enabled);

        let tts_enabled = openai_tts_enabled
            || local_tts_enabled
            || openai_compatible_tts_enabled
            || voicebox_tts_enabled
            || provider_tts.is_some();
        let tts_mode = if local_tts_enabled {
            TtsMode::Local
        } else {
            TtsMode::Api
        };
        let tts_voice = tts
            .and_then(|t| t.openai.as_ref())
            .and_then(|o| o.voice.clone())
            .or_else(|| {
                tts.and_then(|t| t.openai_compatible.as_ref())
                    .and_then(|c| c.voice.clone())
            })
            .unwrap_or_else(default_tts_voice);
        let tts_model = provider_tts
            .as_ref()
            .map(|(_, _, m)| m.clone())
            .or_else(|| {
                tts.and_then(|t| t.openai.as_ref())
                    .and_then(|o| o.model.clone().or_else(|| o.default_model.clone()))
            })
            .or_else(|| {
                tts.and_then(|t| t.openai_compatible.as_ref())
                    .and_then(|c| c.model.clone())
            })
            .unwrap_or_else(default_tts_model);
        let tts_compat = tts
            .and_then(|t| t.openai_compatible.as_ref())
            .filter(|c| c.enabled);
        let tts_base_url = provider_tts
            .as_ref()
            .map(|(_, url, _)| url.clone())
            .or_else(|| tts_compat.and_then(|c| c.base_url.clone()));
        let tts_api_key = provider_tts
            .as_ref()
            .map(|(key, _, _)| key.clone())
            .filter(|k| !k.is_empty())
            .or_else(|| tts_compat.and_then(|c| c.api_key.clone()))
            .or_else(|| {
                tts.and_then(|t| t.openai.as_ref())
                    .filter(|o| o.enabled)
                    .and_then(|o| o.api_key.clone())
            });
        let local_tts_voice = tts
            .and_then(|t| t.local.as_ref())
            .map(|l| l.voice.clone())
            .unwrap_or_else(default_local_tts_voice);

        let voicebox_stt_base_url = stt
            .and_then(|s| s.voicebox.as_ref())
            .map(|v| v.base_url.clone())
            .unwrap_or_else(default_voicebox_url);
        let voicebox_tts_base_url = tts
            .and_then(|t| t.voicebox.as_ref())
            .map(|v| v.base_url.clone())
            .unwrap_or_else(default_voicebox_url);
        let voicebox_tts_profile_id = tts
            .and_then(|t| t.voicebox.as_ref())
            .map(|v| v.profile_id.clone())
            .unwrap_or_default();
        let voicebox_tts_engine = tts
            .and_then(|t| t.voicebox.as_ref())
            .map(|v| v.engine.clone())
            .unwrap_or_default();

        let stt_provider = stt.and_then(|s| s.groq.clone()).filter(|g| g.enabled);
        let tts_provider = tts.and_then(|t| t.openai.clone()).filter(|o| o.enabled);

        let stt_fallback_chain = stt
            .and_then(|s| s.fallback_chain.clone())
            .unwrap_or_default();

        let tts_fallback_chain = tts
            .and_then(|t| t.fallback_chain.clone())
            .unwrap_or_default();

        VoiceConfig {
            stt_enabled,
            stt_mode,
            local_stt_model,
            stt_base_url,
            stt_model,
            stt_api_key,
            tts_enabled,
            tts_mode,
            tts_voice,
            tts_model,
            tts_base_url,
            tts_api_key,
            local_tts_voice,
            stt_provider,
            tts_provider,
            voicebox_stt_enabled,
            voicebox_stt_base_url,
            voicebox_tts_enabled,
            voicebox_tts_base_url,
            voicebox_tts_profile_id,
            voicebox_tts_engine,
            stt_fallback_chain,
            tts_fallback_chain,
        }
    }

    pub fn load() -> Result<Self> {
        Self::load_with_status().map(|(config, _)| config)
    }

    pub fn load_with_status() -> Result<(Self, ConfigLoadStatus)> {
        let loaded = match Self::load_inner() {
            Ok(config) => Ok((config, ConfigLoadStatus::clean())),
            Err(e) => {
                tracing::error!("Config load failed: {e:#} — attempting auto-repair");
                if let Some(fixed) = Self::try_autofix_configs() {
                    Ok((
                        fixed,
                        ConfigLoadStatus {
                            autofixed: true,
                            ..ConfigLoadStatus::clean()
                        },
                    ))
                } else {
                    tracing::error!("Auto-repair did not resolve it — trying last-known-good");
                    match load_last_good_config() {
                        Some(good) => Ok((
                            good,
                            ConfigLoadStatus {
                                recovered: true,
                                recovery_reason: Some(format!("{e:#}")),
                                ..ConfigLoadStatus::clean()
                            },
                        )),
                        None => Err(e),
                    }
                }
            }
        };

        if let Ok((_, ref status)) = loaded {
            crate::config::types::FIRST_LOAD_STATUS.get_or_init(|| status.clone());
        }

        loaded
    }

    pub fn first_load_status() -> ConfigLoadStatus {
        crate::config::types::FIRST_LOAD_STATUS
            .get()
            .cloned()
            .unwrap_or_default()
    }

    fn try_autofix_configs() -> Option<Self> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = Self::system_config_path() {
            candidates.push(p);
        }
        candidates.push(Self::local_config_path());

        let repaired_any = {
            let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            crate::config::repair::autofix_config_files(&candidates)
        };
        if !repaired_any {
            return None;
        }
        match Self::load_inner() {
            Ok(cfg) => Some(cfg),
            Err(e) => {
                tracing::error!("Auto-fix wrote repairs but config still fails to load: {e}");
                None
            }
        }
    }

    pub fn migrate_config_files() {
        if let Some(ref path) = Self::system_config_path() {
            Self::migrate_if_needed(path);
        }
    }

    fn load_inner() -> Result<Self> {
        tracing::trace!("Loading configuration...");

        let mut config = Self::default();

        if let Some(system_config_path) = Self::system_config_path()
            && system_config_path.exists()
        {
            tracing::trace!("Loading system config from: {:?}", system_config_path);
            config = Self::merge_from_file(config, &system_config_path)?;
        }

        let local_config_path = Self::local_config_path();
        if local_config_path.exists() {
            tracing::trace!("Loading local config from: {:?}", local_config_path);
            config = Self::merge_from_file(config, &local_config_path)?;
        }

        match load_keys_from_file() {
            Err(e) => {
                tracing::error!("Failed to load keys.toml: {:#}", e);

                let keys_good = opencrabs_home().join("keys.last_good.toml");
                if keys_good.exists() {
                    match fs::read_to_string(&keys_good)
                        .context("reading keys.last_good.toml")
                        .and_then(|content| {
                            toml::from_str::<KeysFile>(&content)
                                .context("parsing keys.last_good.toml")
                        }) {
                        Ok(keys) => {
                            tracing::warn!(
                                "Recovered API keys from keys.last_good.toml — \
                                 fix or delete keys.toml to clear this warning"
                            );
                            config.providers =
                                merge_provider_keys(config.providers, keys.providers);
                            config.channels = merge_channel_keys(config.channels, keys.channels);
                            if let Some(a2a_keys) = keys.a2a
                                && let Some(key) = a2a_keys.api_key
                                && !key.is_empty()
                            {
                                config.a2a.api_key = Some(key);
                            }
                        }
                        Err(e2) => {
                            tracing::error!(
                                "keys.last_good.toml also failed: {:#} — no API keys loaded",
                                e2
                            );
                        }
                    }
                } else {
                    tracing::error!("No keys.last_good.toml backup — no API keys loaded");
                }
            }
            Ok(keys) => {
                config.providers = merge_provider_keys(config.providers, keys.providers);
                config.channels = merge_channel_keys(config.channels, keys.channels);
                if let Some(a2a_keys) = keys.a2a
                    && let Some(key) = a2a_keys.api_key
                    && !key.is_empty()
                {
                    config.a2a.api_key = Some(key);
                }
                let image_key = config
                    .providers
                    .image
                    .as_ref()
                    .and_then(|img| img.gemini.as_ref())
                    .and_then(|g| g.api_key.as_ref())
                    .filter(|k| !k.is_empty())
                    .cloned()
                    .or_else(|| {
                        keys.image
                            .and_then(|img| img.api_key)
                            .filter(|k| !k.is_empty())
                    });
                if let Some(key) = image_key {
                    config.image.generation.api_key = Some(key.clone());
                    config.image.vision.api_key = Some(key);
                }
            }
        }

        config = Self::apply_env_overrides(config)?;

        config.database.path = expand_tilde(&config.database.path);

        if let Some(path) = Self::system_config_path()
            && path.exists()
        {
            Self::warn_unknown_keys(&path);
        }

        tracing::trace!("Configuration loaded successfully");
        Ok(config)
    }

    fn warn_unknown_keys(path: &Path) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static CHECKED: AtomicBool = AtomicBool::new(false);
        if CHECKED.swap(true, Ordering::Relaxed) {
            return;
        }

        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(unknown) = crate::config::sections::unknown_config_paths(&raw) else {
            return;
        };
        if !unknown.is_empty() {
            tracing::warn!(
                "Unknown keys in config.toml (possible typos or stale entries): {}",
                unknown.join(", ")
            );
            CONFIG_TYPO_WARNINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(unknown);
        }
    }

    pub fn take_typo_warnings() -> Vec<String> {
        CONFIG_TYPO_WARNINGS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect()
    }

    pub fn load_from_path<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();
        tracing::debug!("Loading configuration from custom path: {:?}", path);

        let mut config = Self::default();

        if path.exists() {
            config = Self::merge_from_file(config, path)?;
        } else {
            anyhow::bail!("Config file not found: {:?}", path);
        }

        config = Self::apply_env_overrides(config)?;

        config.database.path = expand_tilde(&config.database.path);

        tracing::debug!("Configuration loaded successfully from custom path");
        Ok(config)
    }

    pub(crate) fn migrate_if_needed(path: &Path) {
        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        match crate::config::alias_merge::migrate_file(path) {
            Ok(renamed) if !renamed.is_empty() => {
                tracing::info!(
                    "Config migration: renamed section(s) {} to their current names in {}",
                    renamed.join(", "),
                    path.display()
                );
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(
                    "Config migration: could not rename legacy section(s) in {}: {e}",
                    path.display()
                );
            }
        }

        let Ok(content) = fs::read_to_string(path) else {
            return;
        };

        let mut doc: toml::Value = match toml::from_str(&content) {
            Ok(v) => v,
            Err(_) => return,
        };
        let mut changed = false;

        if let Some(trello) = doc
            .get_mut("channels")
            .and_then(|c| c.get_mut("trello"))
            .and_then(|t| t.as_table_mut())
            && let Some(val) = trello.remove("allowed_channels")
            && !trello.contains_key("board_ids")
        {
            trello.insert("board_ids".to_string(), val);
            changed = true;
        }

        let mut voice_migrated = false;
        if let Some(voice) = doc.get("voice").and_then(|v| v.as_table()).cloned() {
            voice_migrated = true;
            let root = doc.as_table_mut().unwrap();

            if !root.contains_key("providers") {
                root.insert(
                    "providers".to_string(),
                    toml::Value::Table(toml::map::Map::new()),
                );
            }
            let providers = root.get_mut("providers").unwrap().as_table_mut().unwrap();
            if !providers.contains_key("stt") {
                providers.insert("stt".to_string(), toml::Value::Table(toml::map::Map::new()));
            }
            if !providers.contains_key("tts") {
                providers.insert("tts".to_string(), toml::Value::Table(toml::map::Map::new()));
            }
            let stt_enabled = voice
                .get("stt_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let stt_mode = voice
                .get("stt_mode")
                .and_then(|v| v.as_str())
                .unwrap_or("api")
                .to_string();
            if stt_enabled {
                let stt = providers.get_mut("stt").unwrap().as_table_mut().unwrap();
                let engine = if stt_mode == "local" { "local" } else { "groq" };
                if !stt.contains_key(engine) {
                    stt.insert(
                        engine.to_string(),
                        toml::Value::Table(toml::map::Map::new()),
                    );
                }
                let table = stt.get_mut(engine).unwrap().as_table_mut().unwrap();
                table.insert("enabled".to_string(), toml::Value::Boolean(true));
                if engine == "local"
                    && let Some(model) = voice.get("local_stt_model")
                {
                    table.entry("model").or_insert(model.clone());
                }
            }

            let tts_enabled = voice
                .get("tts_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let tts_mode = voice
                .get("tts_mode")
                .and_then(|v| v.as_str())
                .unwrap_or("api")
                .to_string();
            if tts_enabled {
                let tts = providers.get_mut("tts").unwrap().as_table_mut().unwrap();
                let engine = if tts_mode == "local" {
                    "local"
                } else {
                    "openai"
                };
                if !tts.contains_key(engine) {
                    tts.insert(
                        engine.to_string(),
                        toml::Value::Table(toml::map::Map::new()),
                    );
                }
                let table = tts.get_mut(engine).unwrap().as_table_mut().unwrap();
                table.insert("enabled".to_string(), toml::Value::Boolean(true));
                if engine == "local" {
                    if let Some(voice_name) = voice.get("local_tts_voice") {
                        table.entry("voice").or_insert(voice_name.clone());
                    }
                } else {
                    if let Some(v) = voice.get("tts_voice") {
                        table.entry("voice").or_insert(v.clone());
                    }
                    if let Some(m) = voice.get("tts_model") {
                        table.entry("model").or_insert(m.clone());
                    }
                }
            }

            root.remove("voice");
            changed = true;
        }

        for (channel, list_key) in Self::OWNER_SEED_CHANNELS {
            if Self::owner_seed_needed(&doc, channel, list_key) {
                changed = true;
            }
        }

        if !changed {
            let content = fs::read_to_string(path).unwrap_or_default();
            let has_subagent =
                content.contains("subagent_provider") || content.contains("subagent_model");
            if !has_subagent && let Ok(injected) = inject_subagent_defaults(&content) {
                match crate::config::types::io::atomic_write(path, &injected) {
                    Ok(()) => {
                        tracing::info!("Config migrated: injected subagent defaults into [agent]")
                    }
                    Err(e) => tracing::warn!(
                        "Config migration: failed to write injected defaults to {}: {e}",
                        path.display()
                    ),
                }
            }
            let content = fs::read_to_string(path).unwrap_or_default();
            if !content.contains("plan_provider")
                && !content.contains("execute_provider")
                && let Ok(injected) = inject_plan_mode_defaults(&content)
                && let Err(e) = crate::config::types::io::atomic_write(path, &injected)
            {
                tracing::warn!("Config migration: failed to inject plan-mode defaults: {e}");
            }
            return;
        }

        let Ok(mut edit_doc) = content.parse::<toml_edit::DocumentMut>() else {
            tracing::warn!(
                "Config migration: failed to parse config.toml for format-preserving write"
            );
            return;
        };

        if let Some(trello) = edit_doc
            .get_mut("channels")
            .and_then(|c| c.as_table_mut())
            .and_then(|c| c.get_mut("trello"))
            .and_then(|t| t.as_table_mut())
            && let Some(val) = trello.remove("allowed_channels")
            && trello.get("board_ids").is_none()
        {
            trello.insert("board_ids", val);
        }
        edit_doc.as_table_mut().remove("voice");
        if voice_migrated {
            super::voice_port::port_voice_providers(&doc, &mut edit_doc);
        }

        for (channel, list_key) in Self::OWNER_SEED_CHANNELS {
            Self::seed_bot_owner_edit(&mut edit_doc, channel, list_key);
        }

        Self::backup_config(path, 7);
        if crate::config::types::io::atomic_write(path, &edit_doc.to_string()).is_ok() {
            tracing::info!(
                "Config migrated: rewrote {} (structural changes written)",
                path.display()
            );
        }

        let updated_content = fs::read_to_string(path).unwrap_or_default();
        let has_subagent = updated_content.contains("subagent_provider")
            || updated_content.contains("subagent_model");
        if !has_subagent
            && let Ok(injected) = inject_subagent_defaults(&updated_content)
            && let Err(e) = crate::config::types::io::atomic_write(path, &injected)
        {
            tracing::warn!("Config migration: failed to inject subagent defaults: {e}");
        }

        let updated_content = fs::read_to_string(path).unwrap_or_default();
        if !updated_content.contains("plan_provider")
            && !updated_content.contains("execute_provider")
            && let Ok(injected) = inject_plan_mode_defaults(&updated_content)
            && let Err(e) = crate::config::types::io::atomic_write(path, &injected)
        {
            tracing::warn!("Config migration: failed to inject plan-mode defaults: {e}");
        }
    }

    const OWNER_SEED_CHANNELS: &'static [(&'static str, &'static str)] = &[
        ("telegram", "allowed_users"),
        ("discord", "allowed_users"),
        ("slack", "allowed_users"),
        ("trello", "allowed_users"),
        ("whatsapp", "allowed_phones"),
    ];

    fn owner_seed_needed(doc: &toml::Value, channel: &str, list_key: &str) -> bool {
        let Some(t) = doc
            .get("channels")
            .and_then(|c| c.get(channel))
            .and_then(|t| t.as_table())
        else {
            return false;
        };
        let has_owner = t
            .get("bot_owner")
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        let has_first = t
            .get(list_key)
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        !has_owner && has_first
    }

    pub(crate) const OWNER_SEED_PLACEHOLDERS: &[&str] = &[
        "+15551234567",
        "123456789012345",
        "123456789",
        "U12345678",
        "222333444",
        "555666777",
    ];

    fn seed_bot_owner_edit(doc: &mut toml_edit::DocumentMut, channel: &str, list_key: &str) {
        let Some(t) = doc
            .get_mut("channels")
            .and_then(|c| c.as_table_mut())
            .and_then(|c| c.get_mut(channel))
            .and_then(|t| t.as_table_mut())
        else {
            return;
        };
        if !t.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
            return;
        }
        let has_owner = t
            .get("bot_owner")
            .and_then(|v| v.as_array())
            .is_some_and(|a| !a.is_empty());
        if has_owner {
            return;
        }
        let Some(first) = t
            .get(list_key)
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(0))
        else {
            return;
        };
        let mut owner = toml_edit::Array::new();
        let shown: String;
        if let Some(s) = first.as_str() {
            shown = s.to_string();
            owner.push(s);
        } else if let Some(i) = first.as_integer() {
            shown = i.to_string();
            owner.push(i);
        } else {
            return;
        }
        if Self::OWNER_SEED_PLACEHOLDERS.contains(&shown.as_str()) {
            tracing::warn!(
                "channels.{channel}: not seeding bot_owner from {shown}, that is a \
                 documentation placeholder from config.toml.example. Set \
                 channels.{channel}.bot_owner yourself, or clear {list_key} and let \
                 the first user to talk become the owner."
            );
            return;
        }
        tracing::info!(
            "channels.{channel}: seeded bot_owner = [{shown}] from the first \
             {list_key} entry (no bot_owner was set)"
        );
        t.insert("bot_owner", toml_edit::value(owner));
    }

    pub fn system_config_path() -> Option<PathBuf> {
        Some(opencrabs_home().join("config.toml"))
    }

    pub(crate) fn local_config_path() -> PathBuf {
        PathBuf::from("./opencrabs.toml")
    }

    fn merge_from_file(base: Self, path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {:?}", path))?;

        let mut doc: toml::Value = toml::from_str(&contents)
            .with_context(|| format!("Failed to parse config file: {:?}", path))?;
        let folded = crate::config::alias_merge::fold_legacy_sections(&mut doc);
        if !folded.is_empty() {
            tracing::info!(
                "Config: folded legacy section(s) {} into their current names — \
                 both spellings configure one feature",
                folded.join(", ")
            );
        }
        let file_config: Self = doc
            .try_into()
            .with_context(|| format!("Failed to parse config file: {:?}", path))?;

        Ok(Self::merge(base, file_config))
    }

    fn merge(_base: Self, overlay: Self) -> Self {
        Self {
            provider_registry: overlay.provider_registry,
            database: overlay.database,
            logging: overlay.logging,
            debug: overlay.debug,
            decisions: overlay.decisions,
            providers: overlay.providers,
            channels: overlay.channels,
            agent: overlay.agent,
            daemon: overlay.daemon,
            a2a: overlay.a2a,
            image: overlay.image,
            cron: overlay.cron,
            doctor: overlay.doctor,
            memory: overlay.memory,
            brain: overlay.brain,
            browser: overlay.browser,
            tui: overlay.tui,
            features: overlay.features,
        }
    }

    fn apply_env_overrides(mut config: Self) -> Result<Self> {
        if let Ok(db_path) = std::env::var("OPENCRABS_DB_PATH") {
            config.database.path = PathBuf::from(db_path);
        }

        if let Ok(log_level) = std::env::var("OPENCRABS_LOG_LEVEL") {
            config.logging.level = log_level;
        }

        if let Ok(log_file) = std::env::var("OPENCRABS_LOG_FILE") {
            config.logging.file = Some(PathBuf::from(log_file));
        }

        if let Ok(debug_lsp) = std::env::var("OPENCRABS_DEBUG_LSP") {
            config.debug.debug_lsp = debug_lsp.parse().unwrap_or(false);
        }

        if let Ok(profiling) = std::env::var("OPENCRABS_PROFILING") {
            config.debug.profiling = profiling.parse().unwrap_or(false);
        }

        if let Ok(enabled) = std::env::var("OPENCRABS_PROVIDER_REGISTRY_ENABLED") {
            config.provider_registry.enabled = enabled.parse().unwrap_or(false);
        }

        if let Ok(base_url) = std::env::var("OPENCRABS_PROVIDER_REGISTRY_URL") {
            config.provider_registry.base_url = base_url;
        }

        if let Ok(auto_update) = std::env::var("OPENCRABS_PROVIDER_REGISTRY_AUTO_UPDATE") {
            config.provider_registry.auto_update = auto_update.parse().unwrap_or(true);
        }

        Ok(config)
    }

    pub fn reload() -> Result<Self> {
        tracing::info!("Reloading configuration from disk");
        Self::load()
    }

    pub fn write_key(section: &str, key: &str, value: &str) -> Result<String> {
        let value = value.trim();

        let parsed: toml_edit::Item = if value.starts_with('[') || value.starts_with('{') {
            match serde_json::from_str::<serde_json::Value>(value) {
                Ok(json) => toml_edit::Item::Value(json_to_toml_value(&json)?),
                Err(_) => toml_edit::value(value),
            }
        } else if let Ok(v) = value.parse::<i64>() {
            toml_edit::value(v)
        } else if let Ok(v) = value.parse::<f64>() {
            toml_edit::value(v)
        } else if let Ok(v) = value.parse::<bool>() {
            toml_edit::value(v)
        } else {
            toml_edit::value(value)
        };

        let written = parsed.to_string();
        Self::write_item(section, key, parsed)?;
        Ok(written)
    }

    pub fn write_key_string(section: &str, key: &str, value: &str) -> Result<()> {
        Self::write_item(section, key, toml_edit::value(value.trim()))
    }

    fn write_item(section: &str, key: &str, parsed: toml_edit::Item) -> Result<()> {
        use toml_edit::DocumentMut;

        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let path =
            Self::system_config_path().unwrap_or_else(|| opencrabs_home().join("config.toml"));

        crate::config::seed::ensure_config_seeded();

        if let Err(e) = crate::config::alias_merge::migrate_file(&path) {
            tracing::warn!(
                "alias_merge: pre-write migration failed for {}: {e}",
                path.display()
            );
        }

        let mut doc: DocumentMut = if path.exists() {
            fs::read_to_string(&path)?.parse()?
        } else {
            DocumentMut::new()
        };

        let parts: Vec<String> = section
            .split('.')
            .enumerate()
            .map(|(i, p)| {
                if i >= 2 && section.starts_with("providers.custom") {
                    normalize_toml_key(p)
                } else {
                    p.to_string()
                }
            })
            .collect();

        let mut current = doc.as_table_mut();
        for part in &parts {
            if current.get(part.as_str()).is_none() {
                current.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
            }
            current = current
                .get_mut(part.as_str())
                .context("section not found after insert")?
                .as_table_mut()
                .with_context(|| format!("'{}' is not a table", part))?;
        }

        current.insert(key, parsed);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let serialized = doc.to_string();
        if let Err(e) =
            crate::config::guard::parses(crate::config::guard::ProtectedFile::Config, &serialized)
        {
            tracing::error!(
                target: "config_guard",
                "Denied config.toml write [{section}].{key}: would break parsing: {e}"
            );
            anyhow::bail!(
                "config write denied: setting [{section}].{key} would make config.toml invalid \
                 ({e}). The file was NOT changed."
            );
        }

        let doc_path_owned = parts.join(".");
        let doc_path = if doc_path_owned.is_empty() {
            section
        } else {
            doc_path_owned.as_str()
        };
        if let Err(e) = crate::config::sections::write_guard(doc_path, key, &serialized) {
            tracing::error!(
                target: "config_guard",
                "Denied config.toml write [{section}].{key}: {e}"
            );
            anyhow::bail!("config write denied: {e}");
        }

        Self::backup_config(&path, 7);

        crate::config::types::io::atomic_write(&path, &serialized)?;
        tracing::info!("Wrote config key [{section}].{key}");
        Ok(())
    }

    pub fn write_keys_key(section: &str, key: &str, value: &str) -> Result<()> {
        use toml_edit::DocumentMut;

        let value = value.trim();
        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let path = opencrabs_home().join("keys.toml");

        crate::config::seed::ensure_keys_seeded();

        if let Err(e) = crate::config::alias_merge::migrate_file(&path) {
            tracing::warn!(
                "alias_merge: pre-write keys migration failed for {}: {e}",
                path.display()
            );
        }

        let mut doc: DocumentMut = if path.exists() {
            fs::read_to_string(&path)?.parse()?
        } else {
            DocumentMut::new()
        };

        let parts: Vec<String> = section.split('.').map(|p| p.to_string()).collect();

        let mut current = doc.as_table_mut();
        for part in &parts {
            if current.get(part.as_str()).is_none() {
                current.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
            }
            current = current
                .get_mut(part.as_str())
                .context("section not found after insert")?
                .as_table_mut()
                .with_context(|| format!("'{}' is not a table", part))?;
        }

        let parsed: toml_edit::Item = toml_edit::value(value);

        current.insert(key, parsed);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let serialized = doc.to_string();
        if let Err(e) =
            crate::config::guard::parses(crate::config::guard::ProtectedFile::Keys, &serialized)
        {
            tracing::error!(
                target: "config_guard",
                "Denied keys.toml write [{section}].{key}: would break parsing: {e}"
            );
            anyhow::bail!(
                "keys write denied: setting [{section}].{key} would make keys.toml invalid ({e}). \
                 The file was NOT changed."
            );
        }

        Self::backup_config(&path, 7);

        crate::config::types::io::atomic_write(&path, &serialized)?;
        tracing::info!("Wrote keys.toml key [{section}].{key}");
        Ok(())
    }

    pub fn remove_secret_section(section: &str) -> Result<()> {
        use toml_edit::DocumentMut;

        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let path = opencrabs_home().join("keys.toml");
        if !path.exists() {
            return Ok(());
        }

        let mut doc: DocumentMut = fs::read_to_string(&path)?.parse()?;

        let parts: Vec<&str> = section.split('.').collect();
        if parts.is_empty() {
            return Ok(());
        }

        let parent_parts = &parts[..parts.len() - 1];
        let leaf = parts[parts.len() - 1];

        let mut current = doc.as_table_mut();
        for part in parent_parts {
            match current.get_mut(part) {
                Some(v) if v.is_table() => {
                    current = v.as_table_mut().unwrap();
                }
                _ => return Ok(()),
            }
        }

        if current.remove(leaf).is_some() {
            tracing::info!("Removed keys.toml section [{section}]");
            Self::backup_config(&path, 7);
            crate::config::types::io::atomic_write(&path, &doc.to_string())?;
        }
        Ok(())
    }

    pub fn remove_section(section: &str) -> Result<()> {
        use toml_edit::DocumentMut;

        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let path =
            Self::system_config_path().unwrap_or_else(|| opencrabs_home().join("config.toml"));
        if !path.exists() {
            return Ok(());
        }

        let mut doc: DocumentMut = fs::read_to_string(&path)?.parse()?;

        let parts: Vec<&str> = section.split('.').collect();
        if parts.is_empty() {
            return Ok(());
        }

        let parent_parts = &parts[..parts.len() - 1];
        let leaf = parts[parts.len() - 1];

        let mut current = doc.as_table_mut();
        for part in parent_parts {
            match current.get_mut(part) {
                Some(v) if v.is_table() => {
                    current = v.as_table_mut().unwrap();
                }
                _ => return Ok(()),
            }
        }

        current.remove(leaf);
        tracing::info!("Removed config section [{section}]");

        Self::backup_config(&path, 7);
        crate::config::types::io::atomic_write(&path, &doc.to_string())?;
        Ok(())
    }

    pub fn rename_section(from: &str, to: &str) -> Result<bool> {
        use toml_edit::DocumentMut;

        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let path =
            Self::system_config_path().unwrap_or_else(|| opencrabs_home().join("config.toml"));
        if !path.exists() {
            return Ok(false);
        }
        let mut doc: DocumentMut = fs::read_to_string(&path)?.parse()?;

        let from_parts: Vec<&str> = from.split('.').collect();
        let to_parts: Vec<&str> = to.split('.').collect();
        let (Some(from_leaf), Some(to_leaf)) = (from_parts.last(), to_parts.last()) else {
            return Ok(false);
        };

        let Some(parent) = Self::descend_mut(doc.as_table_mut(), &from_parts) else {
            return Ok(false);
        };
        let Some(item) = parent.get(from_leaf).cloned() else {
            return Ok(false);
        };

        let Some(dest) = Self::descend_mut(doc.as_table_mut(), &to_parts) else {
            return Ok(false);
        };
        if dest.contains_key(to_leaf) {
            tracing::info!("Not moving [{from}] to [{to}]: destination already exists");
            return Ok(false);
        }
        dest.insert(to_leaf, item);

        if let Some(parent) = Self::descend_mut(doc.as_table_mut(), &from_parts) {
            parent.remove(from_leaf);
        }
        tracing::info!("Moved config section [{from}] to [{to}]");

        Self::backup_config(&path, 7);
        crate::config::types::io::atomic_write(&path, &doc.to_string())?;
        Ok(true)
    }

    fn descend_mut<'a>(
        root: &'a mut toml_edit::Table,
        parts: &[&str],
    ) -> Option<&'a mut toml_edit::Table> {
        let mut current = root;
        for part in &parts[..parts.len().saturating_sub(1)] {
            current = current.get_mut(part)?.as_table_mut()?;
        }
        Some(current)
    }

    pub fn cleanup_empty_custom_providers() {
        if let Ok(config) = Self::load()
            && let Some(customs) = &config.providers.custom
        {
            for (name, cfg) in customs {
                let is_empty_name = name.is_empty();
                let has_url = cfg.base_url.as_ref().is_some_and(|u| !u.is_empty());
                let has_model = cfg.default_model.as_ref().is_some_and(|m| !m.is_empty());
                if is_empty_name || (!has_url && !has_model) {
                    let section = format!("providers.custom.{}", name);
                    if let Err(e) = Self::remove_section(&section) {
                        tracing::warn!("Failed to remove empty custom provider '{}': {}", name, e);
                    }
                }
            }
        }

        Self::cleanup_keys_custom_providers();
    }

    pub(crate) fn cleanup_keys_custom_providers() {
        use toml_edit::DocumentMut;

        let keys_file = keys_path();
        if !keys_file.exists() {
            return;
        }
        let Ok(content) = std::fs::read_to_string(&keys_file) else {
            return;
        };
        let Ok(mut doc) = content.parse::<DocumentMut>() else {
            return;
        };

        let custom_table = match doc
            .as_table_mut()
            .get_mut("providers")
            .and_then(|t| t.as_table_mut())
            .and_then(|t| t.get_mut("custom"))
            .and_then(|t| t.as_table_mut())
        {
            Some(t) => t,
            None => return,
        };

        let Some(config_names) = raw_config_custom_provider_names() else {
            tracing::warn!(
                "config.toml unreadable or unparseable — skipping ghost-key cleanup; \
                 keys.toml left untouched"
            );
            return;
        };

        let remove: Vec<String> = custom_table
            .iter()
            .map(|(k, _)| k.to_string())
            .filter(|k| k.is_empty() || !config_names.contains(k))
            .collect();

        if remove.is_empty() {
            return;
        }

        for key in &remove {
            custom_table.remove(key);
            tracing::info!("Removed ghost key from keys.toml: providers.custom.{}", key);
        }

        daily_backup(&keys_file, 7);
        if let Err(e) = crate::config::types::io::atomic_write(&keys_file, &doc.to_string()) {
            tracing::warn!("Failed to clean ghost keys from keys.toml: {e}");
        }
    }

    pub fn write_array(section: &str, key: &str, values: &[String]) -> Result<()> {
        use toml_edit::DocumentMut;

        let path =
            Self::system_config_path().unwrap_or_else(|| opencrabs_home().join("config.toml"));

        let mut doc: DocumentMut = if path.exists() {
            fs::read_to_string(&path)?.parse()?
        } else {
            DocumentMut::new()
        };

        let parts: Vec<&str> = section.split('.').collect();
        let mut current = doc.as_table_mut();

        for part in &parts {
            if current.get(part).is_none() {
                current.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
            }
            current = current
                .get_mut(part)
                .context("section not found after insert")?
                .as_table_mut()
                .with_context(|| format!("'{}' is not a table", part))?;
        }

        let mut arr = toml_edit::Array::new();
        for v in values {
            arr.push(v.as_str());
        }
        current.insert(key, toml_edit::value(arr));

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = doc.to_string();
        if let Err(e) =
            crate::config::guard::parses(crate::config::guard::ProtectedFile::Config, &serialized)
        {
            tracing::error!(
                target: "config_guard",
                "Denied config.toml array write [{section}].{key}: would break parsing: {e}"
            );
            anyhow::bail!(
                "config write denied: setting [{section}].{key} would make config.toml invalid \
                 ({e}). The file was NOT changed."
            );
        }
        Self::backup_config(&path, 7);
        crate::config::types::io::atomic_write(&path, &serialized)?;
        tracing::info!(
            "Wrote config array [{section}].{key} ({} items)",
            values.len()
        );
        Ok(())
    }

    pub fn has_any_api_key(&self) -> bool {
        let has_anthropic = self
            .providers
            .anthropic
            .as_ref()
            .is_some_and(|p| p.api_key.is_some());
        let has_openai = self
            .providers
            .openai
            .as_ref()
            .is_some_and(|p| p.api_key.is_some());
        let has_gemini = self
            .providers
            .gemini
            .as_ref()
            .is_some_and(|p| p.api_key.is_some());

        has_anthropic || has_openai || has_gemini
    }

    pub fn validate(&self) -> Result<()> {
        tracing::debug!("Validating configuration...");

        if let Some(parent) = self.database.path.parent()
            && !parent.exists()
        {
            tracing::warn!(
                "Database parent directory does not exist, will be created: {:?}",
                parent
            );
        }

        let valid_levels = ["trace", "debug", "info", "warn", "error"];
        if !valid_levels.contains(&self.logging.level.as_str()) {
            anyhow::bail!(
                "Invalid log level: {}. Must be one of: {:?}",
                self.logging.level,
                valid_levels
            );
        }

        if self.provider_registry.enabled && self.provider_registry.base_url.is_empty() {
            anyhow::bail!("provider registry is enabled but base_url is empty");
        }

        for (tier_id, tier) in &self.decisions.tiers {
            if tier.policy_version.trim().is_empty() {
                anyhow::bail!(
                    "decisions.tiers.{tier_id}: policy_version is required \
                     (bump it whenever the tier's decision semantics change)"
                );
            }
            if tier.similarity {
                anyhow::bail!(
                    "decisions.tiers.{tier_id}: similarity reuse is not implemented (#1648 L2); \
                     set similarity = false"
                );
            }
            if let Some(ttl) = tier.ttl_hours
                && ttl <= 0
            {
                anyhow::bail!(
                    "decisions.tiers.{tier_id}: ttl_hours must be positive when set (got {ttl})"
                );
            }
        }

        tracing::debug!("Configuration validation passed");
        Ok(())
    }

    fn backup_config(path: &Path, max_days: usize) {
        daily_backup(path, max_days);
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let _guard = CONFIG_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let toml_string =
            toml::to_string_pretty(self).context("Failed to serialize config to TOML")?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create config directory: {:?}", parent))?;
        }

        Self::backup_config(path, 7);

        crate::config::types::io::atomic_write(path, &toml_string)
            .with_context(|| format!("Failed to write config file: {:?}", path))?;

        tracing::info!("Configuration saved to: {:?}", path);
        Ok(())
    }
}

fn inject_subagent_defaults(content: &str) -> Result<String> {
    let comment_block = "\n# Sub-agent routing — override the parent session's provider for\n# spawned agents, team members, and background workers.\n# subagent_provider = \"anthropic\"    # e.g. openrouter, minimax, or a [providers.custom.<name>] name such as ollama\n# subagent_model = \"claude-sonnet-4-6\"  # only used when subagent_provider is set\n";
    inject_into_agent_section(content, comment_block)
}

fn inject_plan_mode_defaults(content: &str) -> Result<String> {
    let comment_block = "\n# Plan-mode routing: run /plan and /execute on their own provider+model.\n# Drafting applies between /plan and approval; executing applies from\n# approval until the plan is 100% complete, then the session returns to\n# its own pair. Unset (the default) changes nothing.\n# plan_provider = \"anthropic\"          # omit to keep the session's provider\n# plan_model = \"claude-opus-4-6\"       # alone, swaps the model only\n# execute_provider = \"openrouter\"\n# execute_model = \"qwen3.8-max\"\n";
    inject_into_agent_section(content, comment_block)
}

fn inject_into_agent_section(content: &str, comment_block: &str) -> Result<String> {
    let marker = "[agent]";
    let agent_pos = content
        .find(marker)
        .ok_or_else(|| anyhow::anyhow!("No [agent] section found"))?;

    let section_start = agent_pos + marker.len();

    let rest = &content[section_start..];
    let next_section = rest.find("\n[");
    let section_end = if let Some(pos) = next_section {
        section_start + pos
    } else {
        content.len()
    };

    let mut out = String::with_capacity(content.len() + comment_block.len());
    out.push_str(&content[..section_end]);
    let before = &content[..section_end];
    let ends_with_blank = before.ends_with("\n\n");
    if !ends_with_blank {
        out.push('\n');
    }
    out.push_str(comment_block);
    out.push_str(&content[section_end..]);
    Ok(out)
}

fn json_to_toml_value(json: &serde_json::Value) -> Result<toml_edit::Value> {
    use serde_json::Value as J;
    let v = match json {
        J::Null => {
            anyhow::bail!("null is not representable in TOML — the value was NOT written");
        }
        J::String(s) => toml_edit::Value::from(s.clone()),
        J::Number(n) => {
            if let Some(i) = n.as_i64() {
                toml_edit::Value::from(i)
            } else if let Some(f) = n.as_f64() {
                toml_edit::Value::from(f)
            } else {
                anyhow::bail!(
                    "number `{n}` is not representable as a TOML integer or float — \
                     the value was NOT written"
                );
            }
        }
        J::Bool(b) => toml_edit::Value::from(*b),
        J::Array(items) => {
            let mut arr = toml_edit::Array::new();
            let mut family: Option<&'static str> = None;
            for item in items {
                let value = json_to_toml_value(item)?;
                let fam = toml_family(&value);
                if let Some(prev) = family {
                    if prev != fam {
                        anyhow::bail!(
                            "array mixes types `{prev}` and `{fam}` — TOML arrays must be \
                             homogeneous (#87). The value was NOT written."
                        );
                    }
                } else {
                    family = Some(fam);
                }
                arr.push(value);
            }
            toml_edit::Value::from(arr)
        }
        J::Object(map) => {
            let mut tbl = toml_edit::InlineTable::new();
            for (k, v) in map {
                tbl.insert(k.clone(), json_to_toml_value(v)?);
            }
            toml_edit::Value::from(tbl)
        }
    };
    Ok(v)
}

fn toml_family(v: &toml_edit::Value) -> &'static str {
    match v {
        toml_edit::Value::Integer(_) | toml_edit::Value::Float(_) => "number",
        toml_edit::Value::String(_) => "string",
        toml_edit::Value::Boolean(_) => "boolean",
        toml_edit::Value::Array(_) => "array",
        toml_edit::Value::InlineTable(_) => "table",
        toml_edit::Value::Datetime(_) => "datetime",
    }
}

#[allow(clippy::items_after_test_module)]
pub fn resolve_provider_from_config(config: &Config) -> (&str, &str) {
    for (_id, display, requires_api_key, cfg) in config.providers.provider_registry() {
        if let Some(c) = cfg
            && c.enabled
            && (!requires_api_key || c.api_key.is_some())
        {
            let model = c.default_model.as_deref().unwrap_or("(default)");
            return (display, model);
        }
    }
    if let Some((name, cfg)) = config.providers.active_custom() {
        let model = cfg.default_model.as_deref().unwrap_or("default");
        return (name, model);
    }
    ("Not configured", "N/A")
}
