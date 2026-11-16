use super::provider_registry::ProviderRegistryConfig;
use super::wire_dialect::WireDialect;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) static FIRST_LOAD_STATUS: std::sync::OnceLock<ConfigLoadStatus> =
    std::sync::OnceLock::new();

static CONFIG_TYPO_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub static CONFIG_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub provider_registry: ProviderRegistryConfig,

    #[serde(default)]
    pub database: DatabaseConfig,

    #[serde(default)]
    pub logging: LoggingConfig,

    #[serde(default)]
    pub debug: DebugConfig,

    #[serde(default)]
    pub providers: ProviderConfigs,

    #[serde(default)]
    pub channels: ChannelsConfig,

    #[serde(default)]
    pub agent: AgentConfig,

    #[serde(default)]
    pub daemon: DaemonConfig,

    #[serde(default, alias = "gateway")]
    pub a2a: A2aConfig,

    #[serde(default)]
    pub image: ImageConfig,

    #[serde(default)]
    pub cron: CronConfig,

    #[serde(default)]
    pub memory: MemoryConfig,

    #[serde(default)]
    pub decisions: DecisionsConfig,

    #[serde(default)]
    pub brain: BrainConfig,

    #[serde(default)]
    pub browser: BrowserConfig,

    #[serde(default)]
    pub doctor: DoctorConfig,

    #[serde(default)]
    pub tui: TuiConfig,

    #[serde(default)]
    pub features: FeaturesConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeaturesConfig {
    #[serde(default)]
    pub audit_recording: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TuiConfig {
    #[serde(default)]
    pub theme: Option<String>,
}

fn deser_caps_compat<'de, D>(d: D) -> std::result::Result<BTreeMap<String, usize>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;

    let value: toml::Value = toml::Value::deserialize(d)?;
    let mut result = BTreeMap::new();
    if let Some(table) = value.as_table() {
        flatten_caps_table(table, String::new(), &mut result);
    }
    Ok(result)
}

fn flatten_caps_table(
    table: &toml::map::Map<String, toml::Value>,
    prefix: String,
    out: &mut BTreeMap<String, usize>,
) {
    for (key, value) in table {
        let full_key = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{}.{}", prefix, key)
        };
        if let Some(n) = value.as_integer() {
            out.insert(full_key, n as usize);
        } else if let Some(sub_table) = value.as_table() {
            flatten_caps_table(sub_table, full_key, out);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrainConfig {
    #[serde(default = "default_strip_empty_sections")]
    pub strip_empty_sections: bool,

    #[serde(default, deserialize_with = "deser_caps_compat")]
    pub caps: std::collections::BTreeMap<String, usize>,

    #[serde(default = "default_brain_file_cap")]
    pub default_cap: usize,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct DoctorConfig {
    #[serde(default = "default_true")]
    pub auto_fix: bool,
}

impl Default for DoctorConfig {
    fn default() -> Self {
        Self { auto_fix: true }
    }
}

fn default_true() -> bool {
    true
}

fn default_strip_empty_sections() -> bool {
    true
}

fn default_brain_file_cap() -> usize {
    500
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            strip_empty_sections: default_strip_empty_sections(),
            caps: std::collections::BTreeMap::new(),
            default_cap: default_brain_file_cap(),
        }
    }
}

impl BrainConfig {
    pub fn cap_for(&self, filename: &str) -> usize {
        self.caps.get(filename).copied().unwrap_or(self.default_cap)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BrowserConfig {
    #[serde(default)]
    pub cdp_endpoint: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DaemonConfig {
    #[serde(default)]
    pub health_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A2aConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default = "default_a2a_bind")]
    pub bind: String,

    #[serde(default = "default_a2a_port")]
    pub port: u16,

    #[serde(default)]
    pub allowed_origins: Vec<String>,

    #[serde(default)]
    pub advertise_url: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,
}

fn default_a2a_bind() -> String {
    "127.0.0.1".to_string()
}

fn default_a2a_port() -> u16 {
    18790
}

impl Default for A2aConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: default_a2a_bind(),
            port: default_a2a_port(),
            allowed_origins: vec![],
            advertise_url: None,
            api_key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChannelsConfig {
    #[serde(default)]
    pub telegram: TelegramConfig,
    #[serde(default)]
    pub discord: DiscordConfig,
    #[serde(default)]
    pub whatsapp: WhatsAppConfig,
    #[serde(default)]
    pub slack: SlackConfig,
    #[serde(default)]
    pub trello: TrelloConfig,
    #[serde(default)]
    pub signal: SignalConfig,
    #[serde(default)]
    pub google_chat: GoogleChatConfig,
    #[serde(default)]
    pub imessage: IMessageConfig,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RespondTo {
    All,
    DmOnly,
    #[default]
    Mention,
    Auto,
}

fn deser_users_compat<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Int(i64),
        Str(String),
    }
    Vec::<NumOrStr>::deserialize(d).map(|v| {
        v.into_iter()
            .map(|x| match x {
                NumOrStr::Int(n) => n.to_string(),
                NumOrStr::Str(s) => s,
            })
            .collect()
    })
}

fn deser_opt_text_compat<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Scalar {
        Str(String),
        Int(i64),
        Float(f64),
        Bool(bool),
    }
    Ok(Option::<Scalar>::deserialize(d)?.map(|s| match s {
        Scalar::Str(s) => s,
        Scalar::Int(n) => n.to_string(),
        Scalar::Float(f) => f.to_string(),
        Scalar::Bool(b) => b.to_string(),
    }))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelegramUserbotConfig {
    #[serde(default)]
    pub enabled: bool,
    pub api_id: Option<i64>,
    pub api_hash: Option<String>,
    pub phone: Option<String>,
    pub session_path: Option<String>,
    #[serde(default)]
    pub allowed_chats: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    #[serde(default)]
    pub userbot: TelegramUserbotConfig,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub allowed_channels: Vec<String>,
    #[serde(default)]
    pub respond_to: RespondTo,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
    #[serde(default)]
    pub guest_queries: bool,
    #[serde(default = "default_true")]
    pub rich_messages: bool,
    #[serde(default = "default_true")]
    pub mermaid_render: bool,
    #[serde(default)]
    pub inline_markdown_documents: bool,
    #[serde(default = "default_true")]
    pub silence_group_start: bool,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub bot_owner: Vec<String>,
    #[serde(default)]
    pub rate_limiter: RateLimiterConfig,
    #[serde(default)]
    pub groups: std::collections::HashMap<String, TelegramGroupConfig>,
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            userbot: TelegramUserbotConfig::default(),
            enabled: false,
            token: None,
            allowed_users: Vec::new(),
            allowed_channels: Vec::new(),
            respond_to: RespondTo::default(),
            session_idle_hours: None,
            guest_queries: false,
            rich_messages: true,
            inline_markdown_documents: false,
            mermaid_render: true,
            silence_group_start: true,
            bot_owner: Vec::new(),
            rate_limiter: RateLimiterConfig::default(),
            groups: std::collections::HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelegramGroupConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "deser_opt_text_compat")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub respond_to: Option<RespondTo>,
    #[serde(default)]
    pub open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimiterConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_typing_min_interval_secs")]
    pub typing_min_interval_secs: u64,
    #[serde(default = "default_typing_burst")]
    pub typing_burst: u32,
    #[serde(default = "default_typing_max_hold_secs")]
    pub typing_max_hold_secs: u64,
    #[serde(default = "default_edits_per_minute")]
    pub edits_per_minute: u32,
    #[serde(default = "default_edit_burst")]
    pub edit_burst: u32,
    #[serde(default = "default_send_min_interval_millis")]
    pub send_min_interval_millis: u64,
    #[serde(default = "default_sends_ceiling_per_minute")]
    pub sends_ceiling_per_minute: u32,
    #[serde(default = "default_sends_burst")]
    pub sends_burst: u32,
    #[serde(default = "default_rich_per_minute")]
    pub rich_per_minute: u32,
    #[serde(default = "default_rich_burst")]
    pub rich_burst: u32,
    #[serde(default = "default_spacing_floor_ms")]
    pub spacing_floor_ms: u64,
    #[serde(default = "default_summary_log_secs")]
    pub summary_log_secs: u64,
}

impl Default for RateLimiterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            typing_min_interval_secs: default_typing_min_interval_secs(),
            typing_burst: default_typing_burst(),
            typing_max_hold_secs: default_typing_max_hold_secs(),
            edits_per_minute: default_edits_per_minute(),
            edit_burst: default_edit_burst(),
            send_min_interval_millis: default_send_min_interval_millis(),
            sends_ceiling_per_minute: default_sends_ceiling_per_minute(),
            sends_burst: default_sends_burst(),
            rich_per_minute: default_rich_per_minute(),
            rich_burst: default_rich_burst(),
            spacing_floor_ms: default_spacing_floor_ms(),
            summary_log_secs: default_summary_log_secs(),
        }
    }
}

fn default_typing_min_interval_secs() -> u64 {
    3
}

fn default_typing_burst() -> u32 {
    8
}

fn default_typing_max_hold_secs() -> u64 {
    30
}

fn default_edits_per_minute() -> u32 {
    18
}

fn default_edit_burst() -> u32 {
    10
}

fn default_send_min_interval_millis() -> u64 {
    1000
}

fn default_sends_ceiling_per_minute() -> u32 {
    18
}

fn default_sends_burst() -> u32 {
    5
}

fn default_rich_per_minute() -> u32 {
    18
}

fn default_rich_burst() -> u32 {
    10
}

fn default_spacing_floor_ms() -> u64 {
    1000
}

fn default_summary_log_secs() -> u64 {
    300
}

impl TelegramConfig {
    pub fn is_owner(&self, user_id: &str) -> bool {
        crate::config::owner::is_owner(&self.allowed_users, &self.bot_owner, user_id)
    }

    pub fn retains_history(&self, chat_id: &str, sender_id: &str) -> bool {
        self.groups.contains_key(chat_id)
            || Self::id_in(&self.allowed_users, sender_id)
            || self.is_owner(sender_id)
    }

    pub fn group_has_user(&self, chat_id: &str, user_id: &str) -> bool {
        self.groups
            .get(chat_id)
            .is_some_and(|g| Self::id_in(&g.allowed_users, user_id.trim_start_matches('+')))
    }

    fn id_in(list: &[String], uid: &str) -> bool {
        list.iter().any(|u| u.trim_start_matches('+') == uid)
    }

    fn is_admin_or_owner(&self, uid: &str) -> bool {
        Self::id_in(&self.allowed_users, uid) || Self::id_in(&self.bot_owner, uid)
    }

    pub fn user_allowed(&self, user_id: &str, chat_id: &str, is_dm: bool) -> bool {
        let uid = user_id.trim_start_matches('+');
        if self.allowed_users.is_empty() && self.bot_owner.is_empty() {
            return false;
        }
        if self.is_admin_or_owner(uid) {
            return true;
        }
        if is_dm {
            return false;
        }
        self.groups
            .get(chat_id)
            .is_some_and(|g| g.open || Self::id_in(&g.allowed_users, uid))
    }

    pub fn guest_allowed(&self, user_id: &str, caller_chat_id: Option<&str>) -> bool {
        if !self.guest_queries {
            return false;
        }
        let uid = user_id.trim_start_matches('+');
        if self.is_admin_or_owner(uid) {
            return true;
        }
        caller_chat_id.is_some_and(|chat| self.group_has_user(chat, uid))
    }

    pub fn respond_to_for(&self, chat_id: &str) -> RespondTo {
        self.groups
            .get(chat_id)
            .and_then(|g| g.respond_to)
            .unwrap_or(self.respond_to)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscordConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub allowed_channels: Vec<String>,

    #[serde(default)]
    pub allowed_roles: Vec<String>,

    #[serde(default = "default_component_ttl_hours")]
    pub component_ttl_hours: f64,
    #[serde(default)]
    pub respond_to: RespondTo,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub bot_owner: Vec<String>,
    #[serde(default = "default_true")]
    pub trace_narration: bool,
    #[serde(default)]
    pub auto_thread_min_chars: usize,
    #[serde(default)]
    pub bang_new_thread: bool,
    #[serde(default)]
    pub channels: std::collections::HashMap<String, DiscordChannelConfig>,
    #[serde(default)]
    pub governor: DiscordGovernorConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordGovernorConfig {
    pub enabled: bool,
    pub writes_per_minute: u32,
    pub burst: u32,
    pub chrome_min_spacing_ms: u64,
    pub pause_secs: u64,
}

impl Default for DiscordGovernorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            writes_per_minute: 40,
            burst: 12,
            chrome_min_spacing_ms: 1000,
            pause_secs: 5,
        }
    }
}

impl Default for DiscordConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            token: None,
            allowed_users: Vec::new(),
            allowed_channels: Vec::new(),
            allowed_roles: Vec::new(),
            component_ttl_hours: default_component_ttl_hours(),
            respond_to: RespondTo::default(),
            session_idle_hours: None,
            bot_owner: Vec::new(),
            trace_narration: default_true(),
            auto_thread_min_chars: 0,
            bang_new_thread: false,
            governor: DiscordGovernorConfig::default(),
            channels: std::collections::HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiscordChannelConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub respond_to: Option<RespondTo>,
    #[serde(default)]
    pub open: bool,
}

impl DiscordConfig {
    pub fn is_owner(&self, user_id: &str) -> bool {
        crate::config::owner::is_owner(&self.allowed_users, &self.bot_owner, user_id)
    }

    pub fn respond_to_for(&self, channel_id: &str, parent_id: Option<&str>) -> RespondTo {
        self.channel_field(channel_id, parent_id, |c| c.respond_to)
            .unwrap_or(self.respond_to)
    }

    pub fn has_channel_block(&self, channel_id: &str, parent_id: Option<&str>) -> bool {
        self.channels.contains_key(channel_id)
            || parent_id.is_some_and(|p| self.channels.contains_key(p))
    }

    pub fn channel_open(&self, channel_id: &str, parent_id: Option<&str>) -> bool {
        self.channel_field(channel_id, parent_id, |c| c.open.then_some(true))
            .unwrap_or(false)
    }

    fn channel_field<T>(
        &self,
        channel_id: &str,
        parent_id: Option<&str>,
        pick: impl Fn(&DiscordChannelConfig) -> Option<T>,
    ) -> Option<T> {
        let own = self.channels.get(channel_id).and_then(&pick);
        own.or_else(|| {
            parent_id
                .filter(|p| *p != channel_id)
                .and_then(|p| self.channels.get(p))
                .and_then(&pick)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SlackConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub app_token: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub allowed_channels: Vec<String>,
    #[serde(default)]
    pub respond_to: RespondTo,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub bot_owner: Vec<String>,
    #[serde(default)]
    pub governor: SlackGovernorConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SlackGovernorConfig {
    pub enabled: bool,
    pub writes_per_minute: u32,
    pub burst: u32,
    pub chrome_min_spacing_ms: u64,
    pub pause_secs: u64,
}

impl Default for SlackGovernorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            writes_per_minute: 50,
            burst: 10,
            chrome_min_spacing_ms: 1000,
            pause_secs: 5,
        }
    }
}

impl SlackConfig {
    pub fn is_owner(&self, user_id: &str) -> bool {
        crate::config::owner::is_owner(&self.allowed_users, &self.bot_owner, user_id)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WaResponsePolicy {
    #[default]
    Auto,
    OwnerOnly,
    Allowlist,
    Open,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WhatsAppConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_phones: Vec<String>,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub bot_owner: Vec<String>,
    #[serde(default)]
    pub response_policy: WaResponsePolicy,
    #[serde(default)]
    pub rate_limit: WaRateLimitConfig,
    #[serde(default)]
    pub broadcast: WaBroadcastConfig,
    #[serde(default)]
    pub interactive_buttons: bool,
    #[serde(default)]
    pub ephemeral_ttl: Option<u32>,
    #[serde(default)]
    pub history_import_chats: Vec<String>,
    #[serde(default)]
    pub newsletters: Vec<String>,
}

impl WhatsAppConfig {
    pub fn is_owner(&self, user_id: &str) -> bool {
        crate::config::owner::is_owner(&self.allowed_phones, &self.bot_owner, user_id)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WaBroadcastConfig {
    pub allowed_targets: Vec<String>,
    pub min_delay_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WaRateLimitConfig {
    pub messages_per_minute: u32,
    pub daily_cap: u32,
}

impl Default for WaRateLimitConfig {
    fn default() -> Self {
        Self {
            messages_per_minute: 30,
            daily_cap: 800,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrelloConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub app_token: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default, alias = "allowed_channels")]
    pub board_ids: Vec<String>,
    #[serde(default)]
    pub poll_interval_secs: Option<u64>,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub bot_owner: Vec<String>,
}

impl TrelloConfig {
    pub fn is_owner(&self, user_id: &str) -> bool {
        crate::config::owner::is_owner(&self.allowed_users, &self.bot_owner, user_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SignalConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_phones: Vec<String>,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GoogleChatConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default, deserialize_with = "deser_users_compat")]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IMessageConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_phones: Vec<String>,
    #[serde(default)]
    pub session_idle_hours: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SttMode {
    #[default]
    Api,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TtsMode {
    #[default]
    Api,
    Local,
}

#[derive(Debug, Clone)]
pub struct VoiceConfig {
    pub stt_enabled: bool,
    pub stt_mode: SttMode,
    pub local_stt_model: String,
    pub stt_base_url: Option<String>,
    pub stt_model: Option<String>,
    pub stt_api_key: Option<String>,
    pub tts_enabled: bool,
    pub tts_mode: TtsMode,
    pub tts_voice: String,
    pub tts_model: String,
    pub tts_base_url: Option<String>,
    pub tts_api_key: Option<String>,
    pub local_tts_voice: String,
    pub stt_provider: Option<ProviderConfig>,
    pub tts_provider: Option<ProviderConfig>,
    pub voicebox_stt_enabled: bool,
    pub voicebox_stt_base_url: String,
    pub voicebox_tts_enabled: bool,
    pub voicebox_tts_base_url: String,
    pub voicebox_tts_profile_id: String,
    pub voicebox_tts_engine: String,
    pub stt_fallback_chain: Vec<String>,
    pub tts_fallback_chain: Vec<String>,
}

fn default_local_stt_model() -> String {
    "local-tiny".to_string()
}
fn default_tts_voice() -> String {
    "echo".to_string()
}
fn default_tts_model() -> String {
    "gpt-4o-mini-tts".to_string()
}
fn default_local_tts_voice() -> String {
    "ryan".to_string()
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            stt_enabled: false,
            stt_mode: SttMode::default(),
            local_stt_model: default_local_stt_model(),
            stt_base_url: None,
            stt_model: None,
            stt_api_key: None,
            tts_enabled: false,
            tts_mode: TtsMode::default(),
            tts_voice: default_tts_voice(),
            tts_model: default_tts_model(),
            tts_base_url: None,
            tts_api_key: None,
            local_tts_voice: default_local_tts_voice(),
            stt_provider: None,
            tts_provider: None,
            voicebox_stt_enabled: false,
            voicebox_stt_base_url: default_voicebox_url(),
            voicebox_tts_enabled: false,
            voicebox_tts_base_url: default_voicebox_url(),
            voicebox_tts_profile_id: String::new(),
            voicebox_tts_engine: String::new(),
            stt_fallback_chain: Vec::new(),
            tts_fallback_chain: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ImageConfig {
    #[serde(default)]
    pub generation: ImageGenerationConfig,
    #[serde(default)]
    pub vision: ImageVisionConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageGenerationConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_image_model")]
    pub model: String,
    #[serde(skip, default)]
    pub api_key: Option<String>,
}

impl Default for ImageGenerationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            model: default_image_model(),
            api_key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageVisionConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_image_model")]
    pub model: String,
    #[serde(skip, default)]
    pub api_key: Option<String>,
}

impl Default for ImageVisionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            model: default_image_model(),
            api_key: None,
        }
    }
}

pub fn default_image_model() -> String {
    "gemini-3.1-flash-image-preview".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default = "default_approval_policy")]
    pub approval_policy: String,

    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: u32,

    #[serde(default = "default_context_limit")]
    pub context_limit: u32,

    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,

    #[serde(default)]
    pub subagent_provider: Option<String>,

    #[serde(default)]
    pub subagent_model: Option<String>,

    #[serde(default)]
    pub plan_provider: Option<String>,

    #[serde(default)]
    pub plan_model: Option<String>,

    #[serde(default)]
    pub execute_provider: Option<String>,

    #[serde(default)]
    pub execute_model: Option<String>,

    #[serde(default = "default_plan_isolated_execution")]
    pub plan_isolated_execution: bool,
    #[serde(default = "default_plan_auto_start")]
    pub plan_auto_start: bool,

    #[serde(default = "default_plan_reminder_max_age_hours")]
    pub plan_reminder_max_age_hours: u64,

    #[serde(default = "default_plan_require_approval")]
    pub plan_require_approval: bool,

    #[serde(default)]
    pub plan_worker_allow_nested: bool,

    #[serde(default)]
    pub plan_worker_allow_write: bool,

    #[serde(default = "default_auto_update")]
    pub auto_update: bool,

    #[serde(default = "default_evolve_allow_root")]
    pub evolve_allow_root: bool,

    #[serde(default = "default_subagent_session_ttl_days")]
    pub subagent_session_ttl_days: u32,

    #[serde(default)]
    pub self_improvement_provider: Option<String>,

    #[serde(default)]
    pub rsi_enabled: Option<bool>,

    #[serde(default)]
    pub self_improvement_model: Option<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eval_providers: Vec<String>,

    #[serde(default)]
    pub default_provider: Option<String>,

    #[serde(default)]
    pub default_model: Option<String>,

    #[serde(default)]
    pub silent_compaction: bool,

    #[serde(default)]
    pub compaction_notice: bool,

    #[serde(default = "default_background_compaction")]
    pub background_compaction: bool,

    #[serde(default = "default_skill_glob_gate")]
    pub skill_glob_gate: bool,

    #[serde(default = "default_plan_gate_after_tool_calls")]
    pub plan_gate_after_tool_calls: usize,

    #[serde(default = "default_lazy_tools")]
    pub lazy_tools: bool,

    #[serde(default = "default_redact_sensitive_data")]
    pub redact_sensitive_data: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redact_group: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redact_dm: Option<bool>,

    #[serde(default = "default_debug_logs")]
    pub debug_logs: bool,

    #[serde(default = "default_thinking_loop_timeout_secs")]
    pub thinking_loop_timeout_secs: u64,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_idle_timeout_secs: Option<u64>,

    #[serde(default = "default_time_marker_interval_secs")]
    pub time_marker_interval_secs: u64,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_max_turns: Option<u32>,

    #[serde(default)]
    pub session_notify_enabled: bool,
}

impl AgentConfig {
    pub fn redact_for(&self, is_dm: bool) -> bool {
        if is_dm {
            self.redact_dm.unwrap_or(false)
        } else {
            self.redact_group.unwrap_or(self.redact_sensitive_data)
        }
    }
}

fn default_background_compaction() -> bool {
    true
}

fn default_skill_glob_gate() -> bool {
    true
}

fn default_plan_gate_after_tool_calls() -> usize {
    12
}

fn default_lazy_tools() -> bool {
    true
}

fn default_redact_sensitive_data() -> bool {
    true
}

fn default_debug_logs() -> bool {
    false
}

fn default_thinking_loop_timeout_secs() -> u64 {
    600
}

fn default_time_marker_interval_secs() -> u64 {
    crate::brain::agent::service::tool_loop::DEFAULT_TIME_MARKER_INTERVAL_SECS
}

fn default_approval_policy() -> String {
    "auto-always".to_string()
}

fn default_component_ttl_hours() -> f64 {
    24.0
}

fn default_max_concurrent() -> u32 {
    4
}

fn default_context_limit() -> u32 {
    200_000
}

fn default_max_tokens() -> u32 {
    65536
}

fn default_evolve_allow_root() -> bool {
    true
}

fn default_auto_update() -> bool {
    true
}

fn default_plan_isolated_execution() -> bool {
    false
}

fn default_plan_auto_start() -> bool {
    false
}

fn default_plan_reminder_max_age_hours() -> u64 {
    24
}

fn default_plan_require_approval() -> bool {
    true
}

fn default_subagent_session_ttl_days() -> u32 {
    7
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            approval_policy: default_approval_policy(),
            max_concurrent: default_max_concurrent(),
            context_limit: default_context_limit(),
            max_tokens: default_max_tokens(),
            subagent_provider: None,
            subagent_model: None,
            plan_provider: None,
            plan_model: None,
            execute_provider: None,
            execute_model: None,
            plan_isolated_execution: default_plan_isolated_execution(),
            plan_auto_start: default_plan_auto_start(),
            plan_reminder_max_age_hours: default_plan_reminder_max_age_hours(),
            plan_require_approval: default_plan_require_approval(),
            plan_worker_allow_nested: false,
            plan_worker_allow_write: false,
            auto_update: default_auto_update(),
            evolve_allow_root: default_evolve_allow_root(),
            session_notify_enabled: false,
            subagent_session_ttl_days: default_subagent_session_ttl_days(),
            self_improvement_provider: None,
            rsi_enabled: None,
            self_improvement_model: None,
            eval_providers: Vec::new(),
            default_provider: None,
            default_model: None,
            silent_compaction: false,
            compaction_notice: false,
            background_compaction: default_background_compaction(),
            skill_glob_gate: default_skill_glob_gate(),
            plan_gate_after_tool_calls: default_plan_gate_after_tool_calls(),
            lazy_tools: default_lazy_tools(),
            redact_sensitive_data: default_redact_sensitive_data(),
            redact_group: None,
            redact_dm: None,
            debug_logs: default_debug_logs(),
            thinking_loop_timeout_secs: default_thinking_loop_timeout_secs(),
            timeout_secs: None,
            stream_idle_timeout_secs: None,
            time_marker_interval_secs: default_time_marker_interval_secs(),
            goal_max_turns: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CronConfig {
    #[serde(default)]
    pub default_provider: Option<String>,

    #[serde(default)]
    pub default_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionTierConfig {
    #[serde(default)]
    pub policy_version: String,

    #[serde(default)]
    pub mode: DecisionMode,

    #[serde(default)]
    pub ttl_hours: Option<i64>,

    #[serde(default)]
    pub margin_floor: f64,

    #[serde(default)]
    pub similarity: bool,
}

impl Default for DecisionTierConfig {
    fn default() -> Self {
        Self {
            policy_version: String::new(),
            mode: DecisionMode::default(),
            ttl_hours: None,
            margin_floor: 0.0,
            similarity: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DecisionMode {
    #[default]
    Shadow,
    Live,
    Off,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DecisionsConfig {
    #[serde(default)]
    pub tiers: std::collections::BTreeMap<String, DecisionTierConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EmbeddingConfig {
    #[serde(default)]
    pub url: Option<String>,

    #[serde(default)]
    pub model: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,

    #[serde(default)]
    pub dimensions: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryConfig {
    #[serde(default = "default_vector_enabled")]
    pub vector_enabled: bool,

    #[serde(default)]
    pub embedding: Option<EmbeddingConfig>,

    #[serde(default)]
    pub extra_paths: Vec<ExtraPath>,

    #[serde(default = "default_external_excludes")]
    pub exclude: Vec<String>,

    #[serde(default)]
    pub external_allowed_in_shared: bool,

    #[serde(default)]
    pub internal_allowed_in_shared: bool,

    #[serde(default = "default_sweep_interval_secs")]
    pub sweep_interval_secs: u64,

    #[serde(default = "default_backfill_interval_secs")]
    pub backfill_interval_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExtraPath {
    Simple(String),
    WithPattern {
        path: String,
        #[serde(default = "default_extra_pattern")]
        pattern: String,
    },
}

impl ExtraPath {
    pub fn path(&self) -> &str {
        match self {
            ExtraPath::Simple(p) | ExtraPath::WithPattern { path: p, .. } => p,
        }
    }

    pub fn pattern(&self) -> &str {
        match self {
            ExtraPath::Simple(_) => "**/*.md",
            ExtraPath::WithPattern { pattern, .. } => pattern,
        }
    }
}

fn default_extra_pattern() -> String {
    "**/*.md".to_string()
}

const fn default_sweep_interval_secs() -> u64 {
    300
}

fn default_external_excludes() -> Vec<String> {
    vec![
        ".git".to_string(),
        "node_modules".to_string(),
        "target".to_string(),
        "dist".to_string(),
        "build".to_string(),
        "vendor".to_string(),
        "__pycache__".to_string(),
        ".env*".to_string(),
        "*.key".to_string(),
        "*.pem".to_string(),
        ".ssh/**".to_string(),
        "*credential*".to_string(),
    ]
}

const fn default_vector_enabled() -> bool {
    false
}

const fn default_backfill_interval_secs() -> u64 {
    300
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            vector_enabled: default_vector_enabled(),
            embedding: None,
            extra_paths: Vec::new(),
            exclude: default_external_excludes(),
            external_allowed_in_shared: false,
            internal_allowed_in_shared: false,
            sweep_interval_secs: default_sweep_interval_secs(),
            backfill_interval_secs: default_backfill_interval_secs(),
        }
    }
}

impl MemoryConfig {
    fn is_vps() -> bool {
        #[cfg(target_os = "linux")]
        {
            if let Ok(product) = std::fs::read_to_string("/sys/class/dmi/id/product_name") {
                let product = product.to_lowercase();
                let cloud_vendors = [
                    "droplet",
                    "digitalocean",
                    "ec2",
                    "amazon",
                    "gce",
                    "google compute",
                    "kvm",
                    "vultr",
                    "linode",
                    "akamai",
                    "azure",
                    "hyper-v",
                    "oracle",
                    "oci",
                ];
                for vendor in &cloud_vendors {
                    if product.contains(vendor) {
                        return true;
                    }
                }
            }
            if let Ok(cgroup) = std::fs::read_to_string("/proc/1/cgroup")
                && (cgroup.contains("docker")
                    || cgroup.contains("containerd")
                    || cgroup.contains("kubepods"))
            {
                return true;
            }

            if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
                for line in meminfo.lines() {
                    if line.starts_with("MemTotal:") {
                        if let Some(kb_str) = line.split_whitespace().nth(1)
                            && let Ok(kb) = kb_str.parse::<u64>()
                            && {
                                let gb = kb / 1_048_576;
                                gb < 2
                            }
                        {
                            return true;
                        }
                        break;
                    }
                }
            }

            let has_display =
                std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok();
            if !has_display {
                return true;
            }
        }

        #[cfg(not(target_os = "linux"))]
        {
        }

        false
    }

    pub fn auto_apply_vps_defaults() -> bool {
        if !Self::is_vps() {
            return false;
        }

        let config_path = opencrabs_home().join("config.toml");
        if let Ok(content) = std::fs::read_to_string(&config_path) {
            if content.contains("[memory]") {
                return false;
            }
        }

        tracing::info!(
            "VPS/cloud detected — disabling vector embeddings for memory search (FTS-only mode)"
        );

        let append = "\n# Auto-configured: VPS/cloud detected\n\
                      # Local vector embeddings disabled to save RAM (~2.9GB).\n\
                      # FTS5 keyword search still works. WIP: OpenAI-compatible\n\
                      # embedding through API coming soon.\n\
                      [memory]\n\
                      vector_enabled = false\n";

        let _ = std::fs::OpenOptions::new()
            .append(true)
            .open(&config_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, append.as_bytes()));

        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DebugConfig {
    #[serde(default)]
    pub debug_lsp: bool,

    #[serde(default)]
    pub profiling: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderConfigs {
    #[serde(default)]
    pub anthropic: Option<ProviderConfig>,

    #[serde(default)]
    pub openai: Option<ProviderConfig>,

    #[serde(default)]
    pub openrouter: Option<ProviderConfig>,

    #[serde(default)]
    pub minimax: Option<ProviderConfig>,

    #[serde(default, alias = "zhipu")]
    pub zai: Option<ProviderConfig>,

    #[serde(default)]
    pub moonshot: Option<ProviderConfig>,

    #[serde(default)]
    pub xiaomi: Option<ProviderConfig>,

    #[serde(default)]
    pub opencrabs: Option<ProviderConfig>,

    #[serde(default, deserialize_with = "deserialize_custom_providers")]
    pub custom: Option<BTreeMap<String, ProviderConfig>>,

    #[serde(default)]
    pub github: Option<ProviderConfig>,

    #[serde(default)]
    pub gemini: Option<ProviderConfig>,

    #[serde(default)]
    pub claude_cli: Option<ProviderConfig>,

    #[serde(default)]
    pub opencode_cli: Option<ProviderConfig>,

    #[serde(default)]
    pub codex_cli: Option<ProviderConfig>,
    #[serde(default)]
    pub command_code_cli: Option<ProviderConfig>,

    #[serde(default)]
    pub codex: Option<ProviderConfig>,

    #[serde(default)]
    pub opencode: Option<ProviderConfig>,

    #[serde(default)]
    pub qwen: Option<ProviderConfig>,

    #[serde(default)]
    pub ollama: Option<ProviderConfig>,

    #[serde(default)]
    pub bedrock: Option<ProviderConfig>,

    #[serde(default)]
    pub vertex: Option<ProviderConfig>,

    #[serde(default)]
    pub stt: Option<SttProviders>,

    #[serde(default)]
    pub tts: Option<TtsProviders>,

    #[serde(default)]
    pub web_search: Option<WebSearchProviders>,

    #[serde(default)]
    pub image: Option<ImageProviders>,

    #[serde(default)]
    pub fallback: Option<FallbackProviderConfig>,
}

impl ProviderConfigs {
    pub fn active_custom(&self) -> Option<(&str, &ProviderConfig)> {
        self.custom
            .as_ref()?
            .iter()
            .find(|(_, cfg)| cfg.enabled && Self::custom_is_configured(cfg))
            .map(|(name, cfg)| (name.as_str(), cfg))
    }

    fn custom_is_configured(cfg: &ProviderConfig) -> bool {
        cfg.base_url.as_ref().is_some_and(|u| !u.trim().is_empty())
    }

    pub fn custom_by_name(&self, name: &str) -> Option<&ProviderConfig> {
        let normalized = normalize_toml_key(name);
        self.custom.as_ref()?.get(&normalized)
    }

    pub(crate) fn provider_registry(
        &self,
    ) -> [(&'static str, &'static str, bool, Option<&ProviderConfig>); 20] {
        [
            ("xiaomi", "Xiaomi", true, self.xiaomi.as_ref()),
            ("claude-cli", "Claude CLI", false, self.claude_cli.as_ref()),
            (
                "opencode-cli",
                "OpenCode CLI",
                false,
                self.opencode_cli.as_ref(),
            ),
            ("codex-cli", "Codex CLI", false, self.codex_cli.as_ref()),
            (
                "command-code-cli",
                "Command Code CLI",
                false,
                self.command_code_cli.as_ref(),
            ),
            ("codex", "Codex OAuth", false, self.codex.as_ref()),
            ("opencode", "OpenCode", false, self.opencode.as_ref()),
            ("qwen", "Qwen", true, self.qwen.as_ref()),
            ("minimax", "Minimax", true, self.minimax.as_ref()),
            ("zai", "z.ai", true, self.zai.as_ref()),
            ("moonshot", "Moonshot AI", true, self.moonshot.as_ref()),
            ("openrouter", "OpenRouter", true, self.openrouter.as_ref()),
            ("anthropic", "Anthropic", true, self.anthropic.as_ref()),
            ("openai", "OpenAI", true, self.openai.as_ref()),
            ("github", "GitHub Copilot", true, self.github.as_ref()),
            ("gemini", "Google Gemini", true, self.gemini.as_ref()),
            ("ollama", "Ollama", false, self.ollama.as_ref()),
            ("bedrock", "AWS Bedrock", true, self.bedrock.as_ref()),
            ("vertex", "Google Vertex", true, self.vertex.as_ref()),
            ("opencrabs", "OpenCrabs", true, self.opencrabs.as_ref()),
        ]
    }

    pub fn is_declared(&self, name: &str) -> bool {
        let bare = name.strip_prefix("custom:").unwrap_or(name);
        if self
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(bare) || m.contains_key(&normalize_toml_key(bare)))
        {
            return true;
        }
        let Some(canonical) = crate::utils::providers::find_provider_meta(name).map(|m| m.id)
        else {
            return false;
        };
        self.provider_registry()
            .iter()
            .any(|(id, _, _, cfg)| *id == canonical && cfg.is_some())
    }

    pub fn is_healthy(&self, name: &str) -> bool {
        let bare = name.strip_prefix("custom:").unwrap_or(name);
        if let Some(customs) = self.custom.as_ref()
            && let Some(cfg) = customs
                .get(bare)
                .or_else(|| customs.get(&normalize_toml_key(bare)))
        {
            return cfg.enabled
                && cfg
                    .api_key
                    .as_deref()
                    .is_some_and(crate::config::stored_key::is_real_key);
        }
        let Some(canonical) = crate::utils::providers::find_provider_meta(name).map(|m| m.id)
        else {
            return false;
        };
        self.provider_registry()
            .iter()
            .any(|(id, _, requires_key, cfg)| {
                *id == canonical
                    && cfg.is_some_and(|c| c.enabled && (!requires_key || c.api_key.is_some()))
            })
    }

    pub fn active_provider_and_model(&self) -> (String, String) {
        for (id, _display, requires_api_key, cfg) in self.provider_registry() {
            if let Some(c) = cfg
                && c.enabled
                && (!requires_api_key || c.api_key.is_some())
            {
                let model = c
                    .default_model
                    .clone()
                    .unwrap_or_else(|| "(default)".to_string());
                return (id.to_string(), model);
            }
        }
        if let Some((name, cfg)) = self.active_custom() {
            let model = cfg
                .default_model
                .clone()
                .unwrap_or_else(|| "(default)".to_string());
            return (format!("custom:{}", name), model);
        }
        ("none".to_string(), "none".to_string())
    }
}

fn deserialize_custom_providers<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<BTreeMap<String, ProviderConfig>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de;

    let value: Option<toml::Value> = Option::deserialize(deserializer)?;
    let Some(value) = value else {
        return Ok(None);
    };

    let table = match value.as_table() {
        Some(t) => t,
        None => return Ok(None),
    };

    let flat_keys = ["enabled", "api_key", "base_url", "default_model", "models"];
    let has_flat = flat_keys.iter().any(|k| table.contains_key(*k));
    let has_named = table.values().any(|v| v.is_table());

    if has_flat && has_named {
        let mut map = BTreeMap::new();
        let mut flat_table = toml::map::Map::new();
        for key in &flat_keys {
            if let Some(v) = table.get(*key) {
                flat_table.insert(key.to_string(), v.clone());
            }
        }
        let default_cfg: ProviderConfig = toml::Value::Table(flat_table)
            .try_into()
            .map_err(de::Error::custom)?;
        map.insert("default".to_string(), default_cfg);
        for (name, val) in table {
            if flat_keys.contains(&name.as_str()) {
                continue;
            }
            if val.is_table() {
                let cfg: ProviderConfig = val.clone().try_into().map_err(de::Error::custom)?;
                map.insert(normalize_toml_key(name), cfg);
            }
        }
        Ok(Some(map))
    } else if has_flat {
        let config: ProviderConfig = toml::Value::Table(table.clone())
            .try_into()
            .map_err(de::Error::custom)?;
        let mut map = BTreeMap::new();
        map.insert("default".to_string(), config);
        Ok(Some(map))
    } else {
        let raw: BTreeMap<String, ProviderConfig> = toml::Value::Table(table.clone())
            .try_into()
            .map_err(de::Error::custom)?;
        let map: BTreeMap<String, ProviderConfig> = raw
            .into_iter()
            .map(|(k, v)| (normalize_toml_key(&k), v))
            .collect();
        Ok(if map.is_empty() { None } else { Some(map) })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FallbackProviderConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vision: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generation: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SttProviders {
    #[serde(default)]
    pub groq: Option<ProviderConfig>,

    #[serde(default)]
    pub local: Option<LocalSttConfig>,

    #[serde(default)]
    pub openai_compatible: Option<OpenaiCompatibleSttConfig>,

    #[serde(default)]
    pub voicebox: Option<VoiceboxSttConfig>,

    #[serde(default)]
    pub fallback_chain: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpenaiCompatibleSttConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceboxSttConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_voicebox_url")]
    pub base_url: String,
}

impl Default for VoiceboxSttConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_voicebox_url(),
        }
    }
}

fn default_voicebox_url() -> String {
    "http://localhost:8000".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSttConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default = "default_local_stt_model")]
    pub model: String,
}

impl Default for LocalSttConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            model: default_local_stt_model(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TtsProviders {
    #[serde(default)]
    pub openai: Option<ProviderConfig>,

    #[serde(default)]
    pub local: Option<LocalTtsConfig>,

    #[serde(default)]
    pub openai_compatible: Option<OpenaiCompatibleTtsConfig>,

    #[serde(default)]
    pub voicebox: Option<VoiceboxTtsConfig>,

    #[serde(default)]
    pub fallback_chain: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpenaiCompatibleTtsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceboxTtsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_voicebox_url")]
    pub base_url: String,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub engine: String,
}

impl Default for VoiceboxTtsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_voicebox_url(),
            profile_id: String::new(),
            engine: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalTtsConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default = "default_local_tts_voice")]
    pub voice: String,
}

impl Default for LocalTtsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            voice: default_local_tts_voice(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WebSearchProviders {
    #[serde(default)]
    pub exa: Option<ProviderConfig>,

    #[serde(default)]
    pub brave: Option<ProviderConfig>,

    #[serde(default)]
    pub serper: Option<ProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ImageProviders {
    #[serde(default)]
    pub gemini: Option<ProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderConfig {
    #[serde(default = "default_enabled")]
    pub enabled: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,

    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub force_default: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision_model: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision_max_tokens: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_model: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub stt_model: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts_model: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint_type: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire_dialect: Option<WireDialect>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_thinking: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_enabled: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_ttl: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_idle_timeout_secs: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_loop_timeout_secs: Option<u64>,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_db_path")]
    pub path: PathBuf,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            path: default_db_path(),
        }
    }
}

fn default_db_path() -> PathBuf {
    opencrabs_home().join("opencrabs.db")
}

fn expand_tilde(p: &Path) -> PathBuf {
    if let Ok(rest) = p.strip_prefix("~") {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(rest)
    } else {
        p.to_path_buf()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    #[serde(default = "default_log_level")]
    pub level: String,

    #[serde(default)]
    pub file: Option<PathBuf>,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            file: None,
        }
    }
}

fn default_log_level() -> String {
    "info".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider_registry: ProviderRegistryConfig::default(),
            database: DatabaseConfig {
                path: default_db_path(),
            },
            logging: LoggingConfig {
                level: default_log_level(),
                file: None,
            },
            debug: DebugConfig::default(),
            tui: TuiConfig::default(),
            providers: ProviderConfigs::default(),
            channels: ChannelsConfig::default(),
            agent: AgentConfig::default(),
            daemon: DaemonConfig::default(),
            a2a: A2aConfig::default(),
            image: ImageConfig::default(),
            cron: CronConfig::default(),
            memory: MemoryConfig::default(),
            decisions: DecisionsConfig::default(),
            brain: BrainConfig::default(),
            browser: BrowserConfig::default(),
            doctor: DoctorConfig::default(),
            features: FeaturesConfig::default(),
        }
    }
}

pub(crate) mod io;
pub use io::*;
pub(crate) use io::{load_keys_from_file, merge_channel_keys};
mod loader;
pub use loader::*;
mod voice_port;
