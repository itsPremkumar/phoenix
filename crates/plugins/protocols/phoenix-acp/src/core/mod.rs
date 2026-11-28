//! Additive protocol core: one union method table and one card-view factory.
//!
//! Master plan §8.4.  This module does **not** wire a new server or router; it
//! only owns the vocabulary both transports share, so the stdio and HTTP
//! handlers can migrate onto it one profile at a time.

use serde_json::{Value, json};

/// The 19 methods advertised by the ACP stdio transport.
pub const ACP_METHODS: &[&str] = crate::protocol::SUPPORTED_METHODS;

/// Extra methods that exist on one transport but are missing from the 19-method
/// advertisement (`session/set_model`) or are only ever sent by the agent
/// (`ping`).
pub const EXTRA_METHODS: &[&str] = &["session/set_model", "ping"];

/// Outbound-only methods the agent pushes to the client.
pub const OUTBOUND_METHODS: &[&str] = &[
    crate::protocol::method::SESSION_UPDATE,
    crate::protocol::method::SESSION_REQUEST_PERMISSION,
    crate::protocol::method::ELICITATION_CREATE,
];

/// Union of all inbound and outbound methods across both wire profiles.
///
/// `elicitation/create` appears in the ACP 19 and in the outbound list; the
/// table below keeps it once, so the union has 23 distinct members.
pub const UNION_METHODS: &[&str] = &[
    crate::protocol::method::INITIALIZE,
    crate::protocol::method::AUTHENTICATE,
    crate::protocol::method::SESSION_NEW,
    crate::protocol::method::SESSION_LOAD,
    crate::protocol::method::SESSION_LIST,
    crate::protocol::method::SESSION_DELETE,
    crate::protocol::method::SESSION_FORK,
    crate::protocol::method::SESSION_CLOSE,
    crate::protocol::method::SESSION_PROMPT,
    crate::protocol::method::SESSION_CANCEL,
    crate::protocol::method::SESSION_SET_MODE,
    "session/set_model",
    crate::protocol::method::FS_READ_TEXT_FILE,
    crate::protocol::method::FS_WRITE_TEXT_FILE,
    crate::protocol::method::TERMINAL_CREATE,
    crate::protocol::method::TERMINAL_OUTPUT,
    crate::protocol::method::TERMINAL_WAIT_FOR_EXIT,
    crate::protocol::method::TERMINAL_KILL,
    crate::protocol::method::TERMINAL_RELEASE,
    crate::protocol::method::ELICITATION_CREATE,
    "ping",
    crate::protocol::method::SESSION_UPDATE,
    crate::protocol::method::SESSION_REQUEST_PERMISSION,
];

pub const UNION_METHOD_COUNT: usize = 23;

/// Which direction a union method travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodRole {
    Inbound,
    Outbound,
}

#[must_use]
pub fn method_role(method: &str) -> Option<MethodRole> {
    if !UNION_METHODS.contains(&method) {
        return None;
    }
    Some(if OUTBOUND_METHODS.contains(&method) {
        MethodRole::Outbound
    } else {
        MethodRole::Inbound
    })
}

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

    /// Refusal code preserved per profile: `-32003` (ACP) vs `-32000` (A2A).
    #[must_use]
    pub const fn refused_code(self) -> i32 {
        match self {
            Self::AcpStdio => crate::error::code::REQUEST_REFUSED,
            Self::A2aHttp => -32000,
        }
    }

    /// The method list this profile advertises.
    #[must_use]
    pub const fn advertised_methods(self) -> &'static [&'static str] {
        match self {
            Self::AcpStdio => crate::protocol::SUPPORTED_METHODS,
            Self::A2aHttp => &[
                "initialize",
                "ping",
                "session/new",
                "session/prompt",
                "session/cancel",
                "session/set_mode",
                "session/set_model",
                "session/list",
            ],
        }
    }
}

/// Minimal owner of the shared method table. Dispatch stays in the existing
/// server/router until a later phase; this type is the migration seam.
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
}

/// The four wire card shapes plus the ACP initialize result, as factories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentCardView {
    /// ACP `initialize` result — numeric `protocolVersion`, `agentInfo`.
    AcpInitialize,
    /// Canonical A2A v1.0 card — `supportedInterfaces[].protocolVersion` is
    /// the **string** `"1.0"` and there is no top-level `protocolVersion`.
    A2aCard,
    /// `phoenix-a2a` `/card` wrapper — numeric `protocolVersion` in the card.
    A2aWrapped,
    /// `phoenix-a2a` `/capabilities` payload.
    A2aCapabilities,
    /// Alpha peer discovery card (`application/alpha-peer-card+json`).
    AlphaPeerCard,
}

const A2A_URL: &str = "http://localhost:7421/";

impl AgentCardView {
    /// Materializes the shape as a JSON value with its original key casing and
    /// number/string types.
    #[must_use]
    pub fn to_value(self) -> Value {
        match self {
            Self::AcpInitialize => self.acp_initialize(),
            Self::A2aCard => self.a2a_card(),
            Self::A2aWrapped => self.a2a_wrapped(),
            Self::A2aCapabilities => self.a2a_capabilities(),
            Self::AlphaPeerCard => self.alpha_peer_card(),
        }
    }

    #[must_use]
    pub fn acp_initialize(self) -> Value {
        let response = crate::protocol::InitializeResponse {
            protocol_version: crate::protocol::PROTOCOL_VERSION,
            agent_capabilities: crate::protocol::AgentCapabilities {
                load_session: Some(true),
                session_capabilities: Some(crate::protocol::SessionCapabilities {
                    list: Some(json!({})),
                    delete: Some(json!({})),
                    close: Some(json!({})),
                }),
                prompt_capabilities: Some(crate::protocol::PromptCapabilities {
                    image: Some(true),
                    audio: Some(false),
                    embedded_context: Some(true),
                }),
            },
            auth_methods: vec![crate::protocol::AuthMethod {
                id: "phoenix-provider".into(),
                name: "Configure a provider".into(),
                description: Some("Phoenix uses the provider configured in phoenix.toml.".into()),
            }],
            agent_info: crate::protocol::Implementation {
                name: crate::protocol::AGENT_NAME.to_string(),
                version: Some(phoenix_core::VERSION.to_string()),
                title: None,
            },
        };
        serde_json::to_value(response).unwrap_or(Value::Null)
    }

    #[must_use]
    pub fn a2a_card(self) -> Value {
        json!({
            "name": "phoenix",
            "description": "Phoenix collaborative agent",
            "url": A2A_URL,
            "version": "1.0.0",
            "provider": {"organization": "Phoenix", "url": A2A_URL},
            "supportedInterfaces": [{
                "url": A2A_URL,
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0"
            }],
            "capabilities": {
                "streaming": true,
                "pushNotifications": false,
                "stateTransitionHistory": false,
                "extendedAgentCard": false
            },
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
            "skills": []
        })
    }

    /// The `phoenix-a2a` `AgentCard` shape nested under `/card`.
    #[must_use]
    pub fn a2a_wrapped(self) -> Value {
        json!({
            "status": "active",
            "card": {
                "name": "phoenix",
                "protocolVersion": crate::protocol::PROTOCOL_VERSION,
                "agentCapabilities": self.a2a_agent_capabilities(),
                "modes": [{
                    "id": "code",
                    "name": "Code",
                    "description": "Read, change and verify code in the workspace."
                }],
                "models": []
            }
        })
    }

    #[must_use]
    pub fn a2a_capabilities(self) -> Value {
        json!({
            "protocol_version": crate::protocol::PROTOCOL_VERSION,
            "jsonrpc": "2.0",
            "capabilities": self.a2a_agent_capabilities()
        })
    }

    #[must_use]
    pub fn alpha_peer_card(self) -> Value {
        json!({
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "card_type": "application/alpha-peer-card+json",
            "agent_id": "",
            "name": "phoenix",
            "description": "",
            "version": "unknown",
            "url": "",
            "websocket_url": "",
            "preferred_transport": "HTTP",
            "capabilities": [],
            "skills": [],
            "supports": [],
            "pairing_required": true,
            "issued_at": Value::Null,
            "source": "",
            "trust": "discovered"
        })
    }

    fn a2a_agent_capabilities(self) -> Value {
        json!({
            "loadSession": true,
            "resumeSession": true,
            "forkSession": true,
            "planUpdates": true,
            "promptCapabilities": ["text"]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn union_table_has_all_inbound_and_outbound_methods() {
        assert_eq!(UNION_METHODS.len(), UNION_METHOD_COUNT);
        let mut seen = std::collections::HashSet::new();
        for method in UNION_METHODS {
            assert!(seen.insert(*method), "duplicate method {method}");
        }
        for method in [
            "initialize",
            "session/set_mode",
            "session/set_model",
            "ping",
            "session/update",
            "session/request_permission",
            "elicitation/create",
            "terminal/release",
        ] {
            assert!(UNION_METHODS.contains(&method), "missing {method}");
        }
        assert_eq!(ACP_METHODS.len(), 19);
        assert_eq!(method_role("ping"), Some(MethodRole::Inbound));
        assert_eq!(method_role("session/update"), Some(MethodRole::Outbound));
        assert_eq!(method_role("session/nope"), None);
    }

    #[test]
    fn wire_profiles_keep_their_error_codes_and_advertised_methods() {
        assert_eq!(WireProfile::AcpStdio.refused_code(), -32003);
        assert_eq!(WireProfile::A2aHttp.refused_code(), -32000);
        let core = AcpCore::new(WireProfile::AcpStdio);
        assert!(core.advertises("fs/read_text_file"));
        assert!(!core.advertises("ping"));
        assert_eq!(core.methods().len(), UNION_METHOD_COUNT);
        assert!(AcpCore::new(WireProfile::A2aHttp).advertises("ping"));
    }

    #[test]
    fn acp_initialize_uses_a_numeric_protocol_version() {
        let value = AgentCardView::AcpInitialize.to_value();
        assert_eq!(
            keys(&value),
            vec![
                "agentCapabilities",
                "agentInfo",
                "authMethods",
                "protocolVersion"
            ]
        );
        assert_eq!(value["protocolVersion"], json!(1));
        assert!(value["protocolVersion"].is_u64());
        assert_eq!(value["agentInfo"]["name"], json!("phoenix"));
        assert_eq!(
            value["agentCapabilities"]["sessionCapabilities"]["list"],
            json!({})
        );
    }

    #[test]
    fn a2a_card_uses_a_string_protocol_version_in_supported_interfaces() {
        let value = AgentCardView::A2aCard.to_value();
        assert_eq!(
            keys(&value),
            vec![
                "capabilities",
                "defaultInputModes",
                "defaultOutputModes",
                "description",
                "name",
                "provider",
                "skills",
                "supportedInterfaces",
                "url",
                "version"
            ]
        );
        assert!(value.get("protocolVersion").is_none());
        assert!(value.get("preferredTransport").is_none());
        assert_eq!(
            value["supportedInterfaces"][0]["protocolVersion"],
            json!("1.0")
        );
        assert_eq!(
            value["supportedInterfaces"][0]["protocolBinding"],
            json!("JSONRPC")
        );
        assert_eq!(value["capabilities"]["extendedAgentCard"], json!(false));
    }

    #[test]
    fn a2a_wrapped_and_capabilities_keep_router_key_sets() {
        let wrapped = AgentCardView::A2aWrapped.to_value();
        assert_eq!(keys(&wrapped), vec!["card", "status"]);
        assert_eq!(wrapped["status"], json!("active"));
        assert_eq!(wrapped["card"]["name"], json!("phoenix"));
        assert_eq!(wrapped["card"]["protocolVersion"], json!(1));
        assert!(wrapped["card"]["protocolVersion"].is_u64());

        let capabilities = AgentCardView::A2aCapabilities.to_value();
        assert_eq!(
            keys(&capabilities),
            vec!["capabilities", "jsonrpc", "protocol_version"]
        );
        assert_eq!(capabilities["protocol_version"], json!(1));
        assert_eq!(capabilities["jsonrpc"], json!("2.0"));
    }

    #[test]
    fn alpha_peer_card_keeps_the_discovery_shape() {
        let value = AgentCardView::AlphaPeerCard.to_value();
        assert_eq!(
            keys(&value),
            vec![
                "agent_id",
                "capabilities",
                "card_type",
                "description",
                "issued_at",
                "name",
                "pairing_required",
                "preferred_transport",
                "protocol",
                "protocol_version",
                "skills",
                "source",
                "supports",
                "trust",
                "url",
                "version",
                "websocket_url"
            ]
        );
        assert_eq!(
            value["card_type"],
            json!("application/alpha-peer-card+json")
        );
        assert_eq!(value["protocol_version"], json!("1.0"));
        assert_eq!(value["pairing_required"], json!(true));
        assert_eq!(value["trust"], json!("discovered"));
    }

    #[test]
    fn to_value_dispatches_to_the_named_factories() {
        assert_eq!(
            AgentCardView::AcpInitialize.to_value(),
            AgentCardView::AcpInitialize.acp_initialize()
        );
        assert_eq!(
            AgentCardView::A2aCard.to_value(),
            AgentCardView::A2aCard.a2a_card()
        );
        assert_eq!(
            AgentCardView::A2aWrapped.to_value(),
            AgentCardView::A2aWrapped.a2a_wrapped()
        );
        assert_eq!(
            AgentCardView::A2aCapabilities.to_value(),
            AgentCardView::A2aCapabilities.a2a_capabilities()
        );
        assert_eq!(
            AgentCardView::AlphaPeerCard.to_value(),
            AgentCardView::AlphaPeerCard.alpha_peer_card()
        );
    }
}
