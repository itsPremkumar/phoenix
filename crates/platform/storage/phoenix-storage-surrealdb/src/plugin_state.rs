use std::sync::Arc;

use phoenix_plugins::{PluginStateStore, RegistryError, RegistryState};
use tokio::runtime::Handle;

use crate::SurrealUnificationRepository;

/// The canonical plugin state store, backed by the SurrealDB unification
/// repository.
///
/// Activations, grants and settings live in the database, so the server, the
/// standalone CLI and the tests all read and write one state. This is the only
/// Surreal-backed [`PluginStateStore`]: file-backed state remains available
/// only as an explicit [`phoenix_plugins::FilePluginStateStore`] for tests and
/// throwaway registries, never as a silent fallback.
///
/// The synchronous trait methods bridge into the async repository with
/// `block_in_place`, so callers must be on a multi-threaded Tokio runtime.
#[derive(Debug)]
pub struct SurrealPluginStateStore {
    unification: Arc<SurrealUnificationRepository>,
    owner_id: String,
    handle: Handle,
}

impl SurrealPluginStateStore {
    pub fn new(
        unification: Arc<SurrealUnificationRepository>,
        owner_id: impl Into<String>,
        handle: Handle,
    ) -> Self {
        Self {
            unification,
            owner_id: owner_id.into(),
            handle,
        }
    }
}

impl PluginStateStore for SurrealPluginStateStore {
    fn load(&self) -> Result<RegistryState, RegistryError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let rows =
            tokio::task::block_in_place(|| self.handle.block_on(repo.list_plugin_states(&owner)))
                .map_err(|error| RegistryError::Io(error.to_string()))?;
        let mut state = RegistryState::default();
        for row in rows {
            let Some(config) = row.config_json else {
                continue;
            };
            let parsed = serde_json::from_str(&config).map_err(|error| {
                RegistryError::Corrupt(format!(
                    "the stored state of plugin `{}` is not valid JSON: {error}",
                    row.plugin_id
                ))
            })?;
            state.plugins.insert(row.plugin_id, parsed);
        }
        Ok(state)
    }

    fn save(&self, state: &RegistryState) -> Result<(), RegistryError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let mut entries = Vec::with_capacity(state.plugins.len());
        for (id, activation) in &state.plugins {
            let encoded = serde_json::to_string(activation)
                .map_err(|error| RegistryError::Corrupt(error.to_string()))?;
            entries.push((id.clone(), activation.enabled, encoded));
        }
        tokio::task::block_in_place(|| {
            self.handle.block_on(async move {
                for (id, enabled, encoded) in entries {
                    repo.upsert_plugin_state(&owner, &id, enabled, Some(&encoded))
                        .await
                        .map_err(|error| RegistryError::Io(error.to_string()))?;
                }
                Ok(())
            })
        })
    }
}
