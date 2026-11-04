use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

use crate::core::{
    CognitiveTier, Embedder, Lifecycle, MemoryError, MemoryKind, PluginBackend, Retriever, Result,
    Store,
};

/// A registered memory type: its tier plus a type-erased store handle.
#[derive(Clone)]
pub struct MemoryTypeHandle {
    pub kind: MemoryKind,
    pub tier: CognitiveTier,
    pub store: Arc<dyn Any + Send + Sync>,
}

/// The central registry. Plugins register their capabilities here; callers
/// resolve them by trait or by capability token.
pub struct PluginRegistry {
    pub backends: Vec<Arc<dyn PluginBackend>>,
    pub retrievers: Vec<Arc<dyn Retriever>>,
    pub lifecycle: Vec<Arc<dyn Lifecycle>>,
    pub embedders: Vec<Arc<dyn Embedder>>,
    stores: HashMap<MemoryKind, MemoryTypeHandle>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    pub fn new() -> Self {
        PluginRegistry {
            backends: Vec::new(),
            retrievers: Vec::new(),
            lifecycle: Vec::new(),
            embedders: Vec::new(),
            stores: HashMap::new(),
        }
    }

    // ── Backends ───────────────────────────────────────────────────────
    pub fn register_backend(&mut self, b: Arc<dyn PluginBackend>) {
        self.backends.push(b);
    }

    pub fn backend(&self) -> Result<Arc<dyn PluginBackend>> {
        self.backends
            .first()
            .cloned()
            .ok_or_else(|| MemoryError::Plugin("no backend registered".into()))
    }

    // ── Retrievers ─────────────────────────────────────────────────────
    pub fn register_retriever(&mut self, r: Arc<dyn Retriever>) {
        self.retrievers.push(r);
    }

    pub fn retrievers(&self) -> &[Arc<dyn Retriever>] {
        &self.retrievers
    }

    // ── Lifecycle ──────────────────────────────────────────────────────
    pub fn register_lifecycle(&mut self, l: Arc<dyn Lifecycle>) {
        self.lifecycle.push(l);
    }

    pub fn lifecycle(&self) -> &[Arc<dyn Lifecycle>] {
        &self.lifecycle
    }

    // ── Embedders ──────────────────────────────────────────────────────
    pub fn register_embedder(&mut self, e: Arc<dyn Embedder>) {
        self.embedders.push(e);
    }

    pub fn embedder(&self) -> Result<Arc<dyn Embedder>> {
        self.embedders
            .first()
            .cloned()
            .ok_or_else(|| MemoryError::Plugin("no embedder registered".into()))
    }

    // ── Typed stores ───────────────────────────────────────────────────
    /// Register a strongly-typed `Store` for its kind, type-erased for storage.
    pub fn register_store<K, S>(&mut self, store: Arc<S>)
    where
        K: crate::core::MemoryKindMarker,
        S: Store<K> + 'static,
    {
        let handle = MemoryTypeHandle {
            kind: K::kind(),
            tier: K::tier(),
            store: store as Arc<dyn Any + Send + Sync>,
        };
        self.stores.insert(K::kind(), handle);
    }

    /// Retrieve a typed store previously registered for `K`.
    pub fn store<K, S>(&self) -> Result<Arc<S>>
    where
        K: crate::core::MemoryKindMarker,
        S: Store<K> + 'static,
    {
        self.stores
            .get(&K::kind())
            .and_then(|h| h.store.clone().downcast::<S>())
            .ok_or_else(|| MemoryError::Plugin(format!("store for {:?} not registered", K::kind())))
    }

    pub fn registered_kinds(&self) -> Vec<MemoryKind> {
        self.stores.keys().copied().collect()
    }
}
