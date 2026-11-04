//! Helper macros so a memory-type plugin is ~5 lines of boilerplate.

/// Implements `MemoryPlugin` for a zero-sized plugin struct given a manifest
/// builder and a registration closure.
///
/// ```ignore
/// struct EpisodicPlugin;
/// impl_memory_plugin!(EpisodicPlugin,
///     PluginManifest::new("memory.episodic", "1.0.0")
///         .with_capability(cap::MEMORY_EP),
///     |reg| { reg.register_store::<EpisodicKind, EpisodicStore>(Arc::new(EpisodicStore::new())); }
/// );
/// ```
#[macro_export]
macro_rules! impl_memory_plugin {
    ($ty:ty, $manifest:expr, $register:expr) => {
        impl $crate::core::MemoryPlugin for $ty {
            fn manifest(&self) -> $crate::plugin::PluginManifest {
                $manifest
            }
            fn register(self, registry: &mut $crate::plugin::PluginRegistry) {
                let f: fn(&mut $crate::plugin::PluginRegistry) = $register;
                f(registry);
            }
        }
    };
}

/// Convenience: build a typed `MemoryRecord` with sensible defaults.
#[macro_export]
macro_rules! memory_record {
    ($id:expr, $kind:expr, $tier:expr, $owner:expr, $scope:expr, $value:expr) => {{
        use $crate::core::{MemoryRecord, Provenance, TriTemporal, Timestamp, LifecycleState, Confidence};
        MemoryRecord {
            id: $id.to_string(),
            owner: $owner.to_string(),
            scope: $scope.to_string(),
            kind: $kind,
            tier: $tier,
            value: $value,
            provenance: Provenance::default(),
            temporal: TriTemporal {
                observed_at: Timestamp::now(),
                known_at: Timestamp::now(),
                valid_from: Timestamp::now(),
                valid_to: None,
            },
            confidence: 1.0 as Confidence,
            state: LifecycleState::Active,
            revision: 0,
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
            embedding_status: $crate::core::EmbeddingStatus::Pending,
        }
    }};
}
