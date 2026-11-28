//! Source-local mirror of `phoenix_acp::core::AcpCore` (W3).
//!
//! `phoenix-a2a` does NOT currently depend on `phoenix-acp`, and that Cargo
//! edge lives outside the W3 source scope. This module keeps the exact public
//! shape of the canonical facade so the HTTP transport can be flag-gated now;
//! once the edge is added, `use crate::core::{...}` below can become
//! `use phoenix_acp::core::{...}` with no call-site changes.

/// Marker for the transport supplying the wire framing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireProfile {
    /// `phoenix-acp` stdio JSON-RPC lines.
    AcpStdio,
    /// `phoenix-a2a` HTTP plugin router.
    A2aHttp,
}

impl WireProfile {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AcpStdio => "acp-stdio",
            Self::A2aHttp => "a2a-http",
        }
    }

    /// `-32003` for ACP, `-32000` for A2A.
    #[must_use]
    pub const fn refused_code(self) -> i32 {
        match self {
            Self::AcpStdio => -32003,
            Self::A2aHttp => -32000,
        }
    }

    /// ACP advertises 19 methods; A2A advertises its nine plus `ping`.
    #[must_use]
    pub const fn advertised_methods(self) -> &'static [&'static str] {
        match self {
            Self::AcpStdio => &[
                "initialize",
                "authenticate",
                "session/new",
                "session/load",
                "session/list",
                "session/delete",
                "session/fork",
                "session/close",
                "session/prompt",
                "session/cancel",
                "session/set_mode",
                "fs/read_text_file",
                "fs/write_text_file",
                "terminal/create",
                "terminal/output",
                "terminal/wait_for_exit",
                "terminal/kill",
                "terminal/release",
                "elicitation/create",
            ],
            Self::A2aHttp => &[
                "initialize",
                "authenticate",
                "session/new",
                "session/load",
                "session/prompt",
                "session/cancel",
                "session/set_mode",
                "session/set_model",
                "session/list",
                "ping",
            ],
        }
    }
}

/// Runtime flag plumbing, mirroring `phoenix_acp::core::flags`.
pub mod flags {
    use std::sync::atomic::{AtomicI8, Ordering};

    use super::WireProfile;

    pub const ACP_USE_CORE_ENV: &str = "PHOENIX_PROTOCOLS_ACP_USE_CORE";
    pub const A2A_USE_CORE_ENV: &str = "PHOENIX_COLLABORATION_A2A_USE_CORE";

    static ACP_OVERRIDE: AtomicI8 = AtomicI8::new(-1);
    static A2A_OVERRIDE: AtomicI8 = AtomicI8::new(-1);

    fn slot(profile: WireProfile) -> &'static AtomicI8 {
        match profile {
            WireProfile::AcpStdio => &ACP_OVERRIDE,
            WireProfile::A2aHttp => &A2A_OVERRIDE,
        }
    }

    fn env_name(profile: WireProfile) -> &'static str {
        match profile {
            WireProfile::AcpStdio => ACP_USE_CORE_ENV,
            WireProfile::A2aHttp => A2A_USE_CORE_ENV,
        }
    }

    pub fn set_use_core(profile: WireProfile, enabled: bool) {
        slot(profile).store(i8::from(enabled), Ordering::SeqCst);
    }

    pub fn clear_use_core(profile: WireProfile) {
        slot(profile).store(-1, Ordering::SeqCst);
    }

    #[must_use]
    pub fn use_core(profile: WireProfile) -> bool {
        match slot(profile).load(Ordering::SeqCst) {
            1 => true,
            0 => false,
            _ => std::env::var(env_name(profile))
                .ok()
                .as_deref()
                .is_some_and(|value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                }),
        }
    }

    #[must_use]
    pub fn from_settings(settings: &serde_json::Value, profile: WireProfile) -> Option<bool> {
        let dotted = match profile {
            WireProfile::AcpStdio => "protocols.acp.use_core",
            WireProfile::A2aHttp => "collaboration.a2a.use_core",
        };
        let pointer = format!("/{}", dotted.replace('.', '/'));
        settings
            .pointer(&pointer)
            .or_else(|| settings.get(dotted))
            .or_else(|| settings.get("use_core"))
            .and_then(serde_json::Value::as_bool)
    }
}

/// The method family a profile-selected dispatch must execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreRoute {
    Initialize,
    Authenticate,
    SessionNew,
    SessionLoad,
    SessionList,
    SessionDelete,
    SessionFork,
    SessionClose,
    SessionSetMode,
    SessionSetModel,
    SessionPrompt,
    SessionCancel,
    FsRead,
    FsWrite,
    TerminalUnsupported,
    ElicitationOutbound,
    Ping,
    Unknown,
}

impl CoreRoute {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Authenticate => "authenticate",
            Self::SessionNew => "session/new",
            Self::SessionLoad => "session/load",
            Self::SessionList => "session/list",
            Self::SessionDelete => "session/delete",
            Self::SessionFork => "session/fork",
            Self::SessionClose => "session/close",
            Self::SessionSetMode => "session/set_mode",
            Self::SessionSetModel => "session/set_model",
            Self::SessionPrompt => "session/prompt",
            Self::SessionCancel => "session/cancel",
            Self::FsRead => "fs/read_text_file",
            Self::FsWrite => "fs/write_text_file",
            Self::TerminalUnsupported => "terminal/unsupported",
            Self::ElicitationOutbound => "elicitation/outbound",
            Self::Ping => "ping",
            Self::Unknown => "unknown",
        }
    }
}

/// The 19 ACP methods plus `session/set_model`, `ping`, and the three
/// outbound-only methods; 23 distinct members, as in the canonical core.
pub const UNION_METHODS: &[&str] = &[
    "initialize",
    "authenticate",
    "session/new",
    "session/load",
    "session/list",
    "session/delete",
    "session/fork",
    "session/close",
    "session/prompt",
    "session/cancel",
    "session/set_mode",
    "session/set_model",
    "fs/read_text_file",
    "fs/write_text_file",
    "terminal/create",
    "terminal/output",
    "terminal/wait_for_exit",
    "terminal/kill",
    "terminal/release",
    "elicitation/create",
    "ping",
    "session/update",
    "session/request_permission",
];

pub const UNION_METHOD_COUNT: usize = 23;

/// Owner of the shared method table and per-profile policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcpCore {
    profile: WireProfile,
    methods: &'static [&'static str],
}

impl AcpCore {
    #[must_use]
    pub const fn new(profile: WireProfile) -> Self {
        Self {
            profile,
            methods: UNION_METHODS,
        }
    }

    #[must_use]
    pub const fn profile(self) -> WireProfile {
        self.profile
    }

    #[must_use]
    pub const fn methods(self) -> &'static [&'static str] {
        self.methods
    }

    #[must_use]
    pub fn advertises(self, method: &str) -> bool {
        self.profile.advertised_methods().contains(&method)
    }

    #[must_use]
    pub const fn refused_code(self) -> i32 {
        self.profile.refused_code()
    }

    #[must_use]
    pub fn use_core(self) -> bool {
        flags::use_core(self.profile)
    }

    #[must_use]
    pub fn route(self, method: &str) -> CoreRoute {
        if !self.methods.contains(&method) {
            return CoreRoute::Unknown;
        }
        match method {
            "initialize" => CoreRoute::Initialize,
            "authenticate" => CoreRoute::Authenticate,
            "session/new" => CoreRoute::SessionNew,
            "session/load" => CoreRoute::SessionLoad,
            "session/list" => CoreRoute::SessionList,
            "session/delete" => CoreRoute::SessionDelete,
            "session/fork" => CoreRoute::SessionFork,
            "session/close" => CoreRoute::SessionClose,
            "session/set_mode" => CoreRoute::SessionSetMode,
            "session/set_model" => CoreRoute::SessionSetModel,
            "session/prompt" => CoreRoute::SessionPrompt,
            "session/cancel" => CoreRoute::SessionCancel,
            "fs/read_text_file" => CoreRoute::FsRead,
            "fs/write_text_file" => CoreRoute::FsWrite,
            "terminal/create"
            | "terminal/output"
            | "terminal/wait_for_exit"
            | "terminal/kill"
            | "terminal/release" => CoreRoute::TerminalUnsupported,
            "elicitation/create" => CoreRoute::ElicitationOutbound,
            "ping" => CoreRoute::Ping,
            "session/update" | "session/request_permission" => CoreRoute::Unknown,
            _ => CoreRoute::Unknown,
        }
    }

    #[must_use]
    pub fn accepts_inbound(self, method: &str) -> bool {
        match self.route(method) {
            CoreRoute::Unknown => false,
            CoreRoute::Ping => self.profile == WireProfile::A2aHttp,
            _ => self.advertises(method),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_keeps_the_same_union_and_profile_policy() {
        assert_eq!(UNION_METHODS.len(), UNION_METHOD_COUNT);
        let core = AcpCore::new(WireProfile::A2aHttp);
        assert_eq!(core.refused_code(), -32000);
        assert_eq!(AcpCore::new(WireProfile::AcpStdio).refused_code(), -32003);
        assert!(core.advertises("ping"));
        assert!(core.advertises("session/set_mode"));
        assert!(!core.advertises("terminal/create"));
        assert_eq!(core.route("session/set_mode").as_str(), "session/set_mode");
        assert_eq!(core.route("ping").as_str(), "ping");
        assert_eq!(core.route("nope").as_str(), "unknown");
    }

    #[test]
    fn mirror_agrees_with_the_canonical_acp_golden() {
        let canonical: serde_json::Value = serde_json::from_str(include_str!(
            "../../phoenix-acp/src/core/golden/methods_a2a_http.json"
        ))
        .expect("canonical golden JSON parses");
        let core = AcpCore::new(WireProfile::A2aHttp);
        for (method, contract) in canonical.as_object().expect("an object") {
            assert_eq!(
                core.route(method).as_str(),
                contract["route"].as_str().expect("a route"),
                "route for {method}"
            );
            assert_eq!(
                core.accepts_inbound(method),
                contract["inbound"].as_bool().expect("a bool"),
                "inbound acceptance for {method}"
            );
        }
    }

    #[test]
    fn flag_is_legacy_unless_explicitly_enabled() {
        let profile = WireProfile::A2aHttp;
        flags::clear_use_core(profile);
        flags::set_use_core(profile, true);
        assert!(AcpCore::new(profile).use_core());
        flags::set_use_core(profile, false);
        assert!(!AcpCore::new(profile).use_core());
        flags::clear_use_core(profile);
    }
}
