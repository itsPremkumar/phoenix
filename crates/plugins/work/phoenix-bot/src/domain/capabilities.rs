//! Bot capability scope, declared toolsets, skills, and MCP bindings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownCapability {
    pub name: String,
    pub rank: u32,
}

/// The capabilities the fleet knows about.
///
/// The list lives here, once. It used to be written out twice — once in the
/// default scope and once in the service that builds it — and the two copies
/// were the reason a panel could show a capability the service had never heard
/// of.
pub fn known_capabilities() -> Vec<KnownCapability> {
    vec![
        KnownCapability {
            name: "search".into(),
            rank: 1,
        },
        KnownCapability {
            name: "summarise".into(),
            rank: 1,
        },
        KnownCapability {
            name: "write".into(),
            rank: 2,
        },
        KnownCapability {
            name: "test".into(),
            rank: 2,
        },
        KnownCapability {
            name: "review".into(),
            rank: 3,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclaredScope {
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub memory_scope: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityScope {
    pub bot: String,
    pub bot_id: String,
    pub capabilities: Vec<String>,
    pub requested_capabilities: Vec<String>,
    pub effective_capabilities: Vec<String>,
    pub denied_capabilities: Vec<String>,
    pub demoted_capabilities: Vec<String>,
    pub known_capabilities: Vec<KnownCapability>,
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub declared: DeclaredScope,
    pub effect: String,
}

impl Default for CapabilityScope {
    fn default() -> Self {
        Self {
            bot: String::new(),
            bot_id: String::new(),
            capabilities: Vec::new(),
            requested_capabilities: Vec::new(),
            effective_capabilities: Vec::new(),
            denied_capabilities: Vec::new(),
            demoted_capabilities: Vec::new(),
            known_capabilities: known_capabilities(),
            toolsets: Vec::new(),
            skills: Vec::new(),
            declared: DeclaredScope {
                toolsets: Vec::new(),
                skills: Vec::new(),
                mcp_servers: Vec::new(),
                memory_scope: "workspace".into(),
                model: String::new(),
            },
            effect: "narrow".into(),
        }
    }
}
