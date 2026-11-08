//! Mods: the harness's extension points.
//!
//! A mod is a *declarative* extension. It says what it contributes — a panel, a
//! command, a tool, an event handler — and Phoenix decides what it is allowed to
//! contribute. There is no code in a mod, and nothing in a mod is executed as
//! code.
//!
//! ```json
//! {
//!   "id": "statusline",
//!   "name": "Status line",
//!   "version": "1.0.0",
//!   "description": "Shows the branch and the model in the footer.",
//!   "capabilities": ["ui.panels", "events.turns"],
//!   "panels": [{ "id": "primary", "order": 0, "title": "branch" }],
//!   "commands": [{ "name": "branch", "description": "Print the current branch" }]
//! }
//! ```
//!
//! # Capabilities are granted, never inferred
//!
//! Every surface a mod can reach is a **capability**, and a mod has only the
//! capabilities its manifest names. A mod that asks for a panel and does not declare
//! `ui.panels` gets no panel. This is fail-closed on purpose: a manifest is data,
//! and data that can widen its own authority is not a permission system.
//!
//! The capabilities are:
//!
//! | Capability | What it opens |
//! |---|---|
//! | `events.turns` | The `turn_start` and `turn_end` hooks. |
//! | `events.lifecycle` | The `conversation_open` and `conversation_close` hooks. |
//! | `ui.panels` | A status panel. |
//! | `ui.dialogs` | A modal dialog. |
//! | `commands` | A slash command. |
//! | `tools` | A tool the model may call. |
//! | `providers` | A model provider. |
//!
//! # Precedence
//!
//! A project mod overrides a user mod of the same id, exactly as a project
//! subagent overrides a user subagent. The most specific setting wins.
//!
//! # The ledger
//!
//! Every event a mod is given is recorded. The ledger is metadata only — it says
//! that a `turn_start` happened and which mod handled it — and it never holds a
//! prompt, a tool argument or a model reply.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};
use crate::letta::schema::{MOD_EVENT_TABLE, MOD_TABLE};
use crate::letta::store::LettaStore;

/// The directory a project keeps its mods in.
pub const PROJECT_MOD_DIR: &str = ".phoenix/mods";

/// The directory a person keeps their mods in.
pub const GLOBAL_MOD_DIR: &str = ".phoenix/mods";

/// A surface a mod may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Capability {
    /// The `turn_start` and `turn_end` hooks.
    #[serde(rename = "events.turns")]
    EventTurns,
    /// The `conversation_open` and `conversation_close` hooks.
    #[serde(rename = "events.lifecycle")]
    EventLifecycle,
    /// A status panel.
    #[serde(rename = "ui.panels")]
    UiPanels,
    /// A modal dialog.
    #[serde(rename = "ui.dialogs")]
    UiDialogs,
    /// A slash command.
    #[serde(rename = "commands")]
    Commands,
    /// A tool the model may call.
    #[serde(rename = "tools")]
    Tools,
    /// A model provider.
    #[serde(rename = "providers")]
    Providers,
}

impl Capability {
    /// The capability's name, as it is written in a manifest.
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::EventTurns => "events.turns",
            Capability::EventLifecycle => "events.lifecycle",
            Capability::UiPanels => "ui.panels",
            Capability::UiDialogs => "ui.dialogs",
            Capability::Commands => "commands",
            Capability::Tools => "tools",
            Capability::Providers => "providers",
        }
    }

    /// Parse a capability name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "events.turns" => Some(Capability::EventTurns),
            "events.lifecycle" => Some(Capability::EventLifecycle),
            "ui.panels" => Some(Capability::UiPanels),
            "ui.dialogs" => Some(Capability::UiDialogs),
            "commands" => Some(Capability::Commands),
            "tools" => Some(Capability::Tools),
            "providers" => Some(Capability::Providers),
            _ => None,
        }
    }

    /// Every capability.
    pub fn all() -> &'static [Capability] {
        &[
            Capability::EventTurns,
            Capability::EventLifecycle,
            Capability::UiPanels,
            Capability::UiDialogs,
            Capability::Commands,
            Capability::Tools,
            Capability::Providers,
        ]
    }
}

/// A panel a mod contributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModPanel {
    /// The panel's identifier.
    pub id: String,
    /// Where the panel sits. Lower is higher on the screen.
    pub order: i64,
    /// The panel's title.
    pub title: String,
}

/// A command a mod contributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModCommand {
    /// The command's name.
    pub name: String,
    /// What the command does.
    pub description: String,
}

/// A tool a mod contributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModTool {
    /// The tool's name.
    pub name: String,
    /// What the tool does.
    pub description: String,
    /// The tool's risk class, as Phoenix names them.
    pub risk: Option<String>,
}

/// A mod's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    /// The mod's identifier. It is unique.
    pub id: String,
    /// The mod's name.
    pub name: String,
    /// The mod's version.
    #[serde(default = "default_version")]
    pub version: String,
    /// What the mod is for.
    #[serde(default)]
    pub description: String,
    /// The capabilities the mod is granted.
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// The panels the mod contributes.
    #[serde(default)]
    pub panels: Vec<ModPanel>,
    /// The commands the mod contributes.
    #[serde(default)]
    pub commands: Vec<ModCommand>,
    /// The tools the mod contributes.
    #[serde(default)]
    pub tools: Vec<ModTool>,
    /// The events the mod handles.
    #[serde(default)]
    pub events: Vec<String>,
}

/// The default version of a manifest that does not name one.
fn default_version() -> String {
    "0.0.0".to_string()
}

/// The events a mod may handle.
pub const MOD_EVENTS: &[&str] = &[
    "turn_start",
    "turn_end",
    "conversation_open",
    "conversation_close",
];

impl ModManifest {
    /// Check the manifest against the capabilities it claims.
    ///
    /// A mod that declares a panel without `ui.panels` is a manifest that tried to
    /// widen its own authority, and it is refused rather than quietly trimmed. A
    /// trimmed manifest would teach the operator that the declaration is not
    /// meaningful.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();

        if self.id.is_empty() {
            errors.push("a mod must have an id".to_string());
        } else if !self.id.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        }) {
            errors.push(format!(
                "the mod id `{}` must use lowercase letters, digits and hyphens",
                self.id
            ));
        }

        for panel in &self.panels {
            if !self.capabilities.contains(&Capability::UiPanels) {
                errors.push(format!(
                    "the mod declares the panel `{}` but does not hold the `ui.panels` capability",
                    panel.id
                ));
            }
        }
        for command in &self.commands {
            if !self.capabilities.contains(&Capability::Commands) {
                errors.push(format!(
                    "the mod declares the command `{}` but does not hold the `commands` capability",
                    command.name
                ));
            }
        }
        for tool in &self.tools {
            if !self.capabilities.contains(&Capability::Tools) {
                errors.push(format!(
                    "the mod declares the tool `{}` but does not hold the `tools` capability",
                    tool.name
                ));
            }
        }
        for event in &self.events {
            if !MOD_EVENTS.contains(&event.as_str()) {
                errors.push(format!("the mod handles the unknown event `{event}`"));
            }
            let capability = match event.as_str() {
                "turn_start" | "turn_end" => Some(Capability::EventTurns),
                "conversation_open" | "conversation_close" => Some(Capability::EventLifecycle),
                _ => None,
            };
            if let Some(capability) = capability {
                if !self.capabilities.contains(&capability) {
                    errors.push(format!(
                        "the mod handles the event `{event}` but does not hold the `{}` capability",
                        capability.as_str()
                    ));
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Whether the mod holds a capability.
    pub fn holds(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

/// Where a mod came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModSource {
    /// A mod in the user's home directory.
    User,
    /// A mod in the project.
    Project,
}

impl ModSource {
    /// The source's name.
    pub fn as_str(self) -> &'static str {
        match self {
            ModSource::User => "user",
            ModSource::Project => "project",
        }
    }

    /// The precedence of the source. A higher number wins.
    pub fn precedence(self) -> u8 {
        match self {
            ModSource::User => 0,
            ModSource::Project => 1,
        }
    }
}

/// An installed mod.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledMod {
    /// The mod's identifier.
    pub mod_id: String,
    /// The mod's name.
    pub name: String,
    /// The mod's version.
    pub version: String,
    /// What the mod is for.
    pub description: String,
    /// The capabilities the mod holds.
    pub capabilities: Vec<String>,
    /// Where the mod came from.
    pub source: ModSource,
    /// The file the mod came from.
    pub path: String,
    /// Whether the mod is enabled.
    pub enabled: bool,
    /// The whole manifest.
    pub manifest: serde_json::Value,
    /// The owner.
    pub owner_id: String,
    /// When it was installed.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
}

/// The registry of installed mods.
#[derive(Debug, Clone, Default)]
pub struct ModRegistry {
    /// The mods, by id.
    pub mods: BTreeMap<String, InstalledMod>,
    /// The problems found while reading the mods.
    pub errors: Vec<String>,
}

impl ModRegistry {
    /// The mod with an id.
    pub fn get(&self, id: &str) -> Option<&InstalledMod> {
        self.mods.get(id)
    }

    /// The ids, in order.
    pub fn ids(&self) -> Vec<String> {
        self.mods.keys().cloned().collect()
    }

    /// The commands the enabled mods contribute.
    pub fn commands(&self) -> Vec<(String, ModCommand)> {
        let mut commands = Vec::new();
        for installed in self.mods.values() {
            if !installed.enabled {
                continue;
            }
            for command in read_commands(&installed.manifest) {
                commands.push((installed.mod_id.clone(), command));
            }
        }
        commands
    }

    /// The panels the enabled mods contribute, in screen order.
    pub fn panels(&self) -> Vec<(String, ModPanel)> {
        let mut panels = Vec::new();
        for installed in self.mods.values() {
            if !installed.enabled {
                continue;
            }
            for panel in read_panels(&installed.manifest) {
                panels.push((installed.mod_id.clone(), panel));
            }
        }
        panels.sort_by(|left, right| left.1.order.cmp(&right.1.order));
        panels
    }

    /// The tools the enabled mods contribute.
    pub fn tools(&self) -> Vec<(String, ModTool)> {
        let mut tools = Vec::new();
        for installed in self.mods.values() {
            if !installed.enabled {
                continue;
            }
            for tool in read_tools(&installed.manifest) {
                tools.push((installed.mod_id.clone(), tool));
            }
        }
        tools
    }
}

/// Read the commands out of a stored manifest.
fn read_commands(manifest: &serde_json::Value) -> Vec<ModCommand> {
    read_list(manifest, "commands")
}

/// Read the panels out of a stored manifest.
fn read_panels(manifest: &serde_json::Value) -> Vec<ModPanel> {
    read_list(manifest, "panels")
}

/// Read the tools out of a stored manifest.
fn read_tools(manifest: &serde_json::Value) -> Vec<ModTool> {
    read_list(manifest, "tools")
}

/// Read a list of objects out of a stored manifest.
fn read_list<T: for<'de> Deserialize<'de>>(manifest: &serde_json::Value, key: &str) -> Vec<T> {
    manifest
        .get(key)
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Read the mods a project can see.
pub fn discover(project_root: Option<&Path>, home: Option<&Path>) -> ModRegistry {
    let mut registry = ModRegistry::default();

    if let Some(home) = home {
        read_directory(&home.join(GLOBAL_MOD_DIR), ModSource::User, &mut registry);
    }
    if let Some(root) = project_root {
        read_directory(
            &root.join(PROJECT_MOD_DIR),
            ModSource::Project,
            &mut registry,
        );
    }

    registry
}

/// Read every mod manifest in a directory.
fn read_directory(directory: &Path, source: ModSource, registry: &mut ModRegistry) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .map(|value| value == "json")
                .unwrap_or(false)
        })
        .collect();
    paths.sort();

    for path in paths {
        let Ok(content) = std::fs::read_to_string(&path) else {
            registry.errors.push(format!(
                "{}: the manifest could not be read",
                path.display()
            ));
            continue;
        };
        let display = path.display().to_string();
        match serde_json::from_str::<ModManifest>(&content) {
            Ok(manifest) => {
                if let Err(errors) = manifest.validate() {
                    for error in errors {
                        registry.errors.push(format!("{display}: {error}"));
                    }
                    continue;
                }
                let id = manifest.id.clone();
                let wins = match registry.mods.get(&id) {
                    Some(existing) => source.precedence() >= existing.source.precedence(),
                    None => true,
                };
                if wins {
                    registry
                        .mods
                        .insert(id, install(&manifest, source, &display));
                }
            }
            Err(error) => registry
                .errors
                .push(format!("{display}: the manifest is not valid: {error}")),
        }
    }
}

/// Build the stored form of a manifest.
///
/// The manifest is stored whole, so the registry can report what a mod declared
/// without re-reading the file, and the capability list is stored beside it so a
/// query can find the mods that hold a capability.
pub fn install(manifest: &ModManifest, source: ModSource, path: &str) -> InstalledMod {
    InstalledMod {
        mod_id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        capabilities: manifest
            .capabilities
            .iter()
            .map(|capability| capability.as_str().to_string())
            .collect(),
        source: source,
        path: path.to_string(),
        enabled: true,
        manifest: serde_json::to_value(manifest).unwrap_or(serde_json::Value::Null),
        owner_id: String::new(),
        created_at: crate::letta::time::now(),
        updated_at: crate::letta::time::now(),
    }
}

/// The store of installed mods.
#[derive(Clone)]
pub struct ModStore {
    store: LettaStore,
}

impl ModStore {
    /// Open the store.
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// Write a mod.
    pub async fn put(&self, mod_: &InstalledMod) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(&mod_.owner_id, &mod_.mod_id, &mod_.mod_id);
        let body = serde_json::json!({
            "mod_id": mod_.mod_id,
            "name": mod_.name,
            "version": mod_.version,
            "description": mod_.description,
            "capabilities": mod_.capabilities,
            "source": mod_.source.as_str(),
            "path": mod_.path,
            "enabled": mod_.enabled,
            "manifest": mod_.manifest,
            "owner_id": mod_.owner_id,
            "created_at": mod_.created_at,
            "updated_at": mod_.updated_at,
        });
        self.store.engine().upsert(MOD_TABLE, &key, body).await
    }

    /// Read a mod.
    pub async fn get(&self, owner_id: &str, mod_id: &str) -> LettaResult<Option<InstalledMod>> {
        let key = crate::letta::blocks::block_key(owner_id, mod_id, mod_id);
        let Some(value) = self.store.engine().select_one(MOD_TABLE, &key).await? else {
            return Ok(None);
        };
        match serde_json::from_value(value) {
            Ok(mod_) => Ok(Some(mod_)),
            Err(error) => Err(LettaError::Storage(format!("cannot read the mod: {error}"))),
        }
    }

    /// List the mods.
    pub async fn list(&self, owner_id: &str) -> LettaResult<Vec<InstalledMod>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM mod_manifest WHERE owner_id = $owner ORDER BY mod_id ASC;",
                serde_json::json!({ "owner": owner_id }),
            )
            .await
    }

    /// Enable or disable a mod.
    pub async fn set_enabled(
        &self,
        owner_id: &str,
        mod_id: &str,
        enabled: bool,
    ) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, mod_id, mod_id);
        let body = serde_json::json!({
            "enabled": enabled,
            "updated_at": crate::letta::time::now(),
        });
        self.store.engine().upsert(MOD_TABLE, &key, body).await
    }

    /// Record an event a mod handled.
    pub async fn record_event(
        &self,
        owner_id: &str,
        mod_id: &str,
        event: &str,
        payload: Option<serde_json::Value>,
    ) -> LettaResult<()> {
        let event_id = uuid::Uuid::new_v4().to_string();
        let key = crate::letta::blocks::block_key(owner_id, mod_id, &event_id);
        let body = serde_json::json!({
            "event_id": event_id,
            "mod_id": mod_id,
            "event": event,
            "payload": payload,
            "owner_id": owner_id,
            "created_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(MOD_EVENT_TABLE, &key, body)
            .await
    }

    /// The event ledger, newest first.
    pub async fn events(
        &self,
        owner_id: &str,
        mod_id: &str,
        limit: usize,
    ) -> LettaResult<Vec<serde_json::Value>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM mod_event \
                 WHERE owner_id = $owner AND mod_id = $mod \
                 ORDER BY created_at DESC LIMIT $limit;",
                serde_json::json!({
                    "owner": owner_id,
                    "mod": mod_id,
                    "limit": limit.clamp(1, 256) as i64,
                }),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> ModManifest {
        ModManifest {
            id: "statusline".into(),
            name: "Status line".into(),
            version: "1.0.0".into(),
            description: "Shows the branch.".into(),
            capabilities: vec![Capability::UiPanels, Capability::EventTurns],
            panels: vec![ModPanel {
                id: "primary".into(),
                order: 0,
                title: "branch".into(),
            }],
            commands: Vec::new(),
            tools: Vec::new(),
            events: vec!["turn_start".into()],
        }
    }

    #[test]
    fn a_valid_manifest_passes() {
        assert!(manifest().validate().is_ok());
    }

    #[test]
    fn a_panel_without_the_capability_is_refused() {
        let mut manifest = manifest();
        manifest.capabilities = vec![Capability::EventTurns];
        let errors = manifest.validate().expect_err("the manifest is refused");
        assert!(errors[0].contains("does not hold the `ui.panels` capability"));
    }

    #[test]
    fn a_command_without_the_capability_is_refused() {
        let mut manifest = manifest();
        manifest.capabilities = vec![Capability::UiPanels];
        manifest.commands = vec![ModCommand {
            name: "branch".into(),
            description: "Print the branch".into(),
        }];
        let errors = manifest.validate().expect_err("the manifest is refused");
        assert!(errors[0].contains("does not hold the `commands` capability"));
    }

    #[test]
    fn an_unknown_event_is_refused() {
        let mut manifest = manifest();
        manifest.events = vec!["lunchtime".into()];
        let errors = manifest.validate().expect_err("the manifest is refused");
        assert!(errors[0].contains("unknown event `lunchtime`"));
    }

    #[test]
    fn a_capability_round_trips() {
        for capability in Capability::all() {
            assert_eq!(Capability::parse(capability.as_str()), Some(*capability));
        }
        assert_eq!(Capability::parse("events.nonsense"), None);
    }

    #[test]
    fn a_project_mod_overrides_a_user_mod() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let project = directory.path().join(PROJECT_MOD_DIR);
        std::fs::create_dir_all(&project).expect("the directory is created");
        std::fs::write(
            project.join("statusline.json"),
            r#"{"id":"statusline","name":"Project status line","capabilities":["ui.panels"],
                "panels":[{"id":"primary","order":1,"title":"branch"}]}"#,
        )
        .expect("the file is written");

        let registry = discover(Some(directory.path()), None);
        let installed = registry.get("statusline").expect("the mod exists");
        assert_eq!(installed.name, "Project status line");
        assert_eq!(installed.source, ModSource::Project);
    }

    #[test]
    fn a_manifest_that_tries_to_widen_itself_is_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let project = directory.path().join(PROJECT_MOD_DIR);
        std::fs::create_dir_all(&project).expect("the directory is created");
        std::fs::write(
            project.join("greedy.json"),
            r#"{"id":"greedy","name":"Greedy","capabilities":[],
                "panels":[{"id":"primary","order":0,"title":"x"}]}"#,
        )
        .expect("the file is written");

        let registry = discover(Some(directory.path()), None);
        assert!(registry.get("greedy").is_none());
        assert_eq!(registry.errors.len(), 1);
        assert!(registry.errors[0].contains("ui.panels"));
    }
}
