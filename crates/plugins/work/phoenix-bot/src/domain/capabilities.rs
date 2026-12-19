use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownCapability {
    pub name: String,
    /// No rank is recorded for a capability in this build; `None` is
    /// "unknown", which the editor must not read as rank 0.
    pub rank: Option<u32>,
}

/// The capability vocabulary this build actually declares.
///
/// The names are the union of the role presets' capabilities - the same
/// strings a bot profile stores - so the catalog can never drift into a
/// private vocabulary that shares no name with a real grant.
pub fn known_capabilities() -> Vec<KnownCapability> {
    let mut names: Vec<&'static str> = Vec::new();
    for preset in crate::presets::all_role_presets() {
        for capability in preset.capabilities {
            if !names.contains(capability) {
                names.push(capability);
            }
        }
    }
    names
        .into_iter()
        .map(|name| KnownCapability {
            name: name.to_string(),
            rank: None,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclaredScope {
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub mcp_servers: Vec<String>,
    pub memory_scope: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityScope {
    pub bot: String,
    pub bot_id: String,
    /// The grant that was actually measured. Empty when nothing was measured
    /// (`effect` says `not_measured`) - never a copy of the request, which
    /// would read as "every requested capability was admitted".
    pub capabilities: Vec<String>,
    /// What the bot declares it can do: the request, not the grant.
    pub requested_capabilities: Vec<String>,
    /// `None` when no live ceiling was read, so nothing can be said about
    /// which requested grants were admitted. Never a copy of the request.
    pub effective_capabilities: Option<Vec<String>>,
    pub denied_capabilities: Option<Vec<String>>,
    pub demoted_capabilities: Option<Vec<String>>,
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
            effective_capabilities: None,
            denied_capabilities: None,
            demoted_capabilities: None,
            known_capabilities: known_capabilities(),
            toolsets: Vec::new(),
            skills: Vec::new(),
            declared: DeclaredScope {
                toolsets: Vec::new(),
                skills: Vec::new(),
                mcp_servers: Vec::new(),
                memory_scope: "workspace".into(),
                model: None,
            },
            effect: "not_measured".into(),
        }
    }
}
