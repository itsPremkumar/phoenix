use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use crate::error::{SubagentError, SubagentResult};

pub trait Named {
    fn name(&self) -> &str;
}

pub struct TypedRegistry<T: Named + Send + Sync> {
    kind: &'static str,
    entries: RwLock<BTreeMap<String, Arc<T>>>,
}

impl<T: Named + Send + Sync> Default for TypedRegistry<T> {
    fn default() -> Self {
        Self {
            kind: "contribution",
            entries: RwLock::new(BTreeMap::new()),
        }
    }
}

impl<T: Named + Send + Sync> TypedRegistry<T> {
    pub fn new(kind: &'static str) -> Self {
        Self {
            kind,
            entries: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn kind(&self) -> &'static str {
        self.kind
    }

    pub fn register(&self, item: Arc<T>) {
        let key = normalize(item.name());
        self.entries
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key, item);
    }

    pub fn register_plugin(&self, item: Arc<T>) -> SubagentResult<String> {
        let key = normalize(item.name());
        if key.is_empty() {
            return Err(SubagentError::NotRegistered {
                kind: self.kind,
                name: item.name().to_string(),
                reason: "the contribution name is blank".into(),
            });
        }
        let mut entries = self
            .entries
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if entries.contains_key(&key) {
            return Err(SubagentError::Other(format!(
                "{} contribution '{}' is already registered",
                self.kind, key
            )));
        }
        entries.insert(key.clone(), item);
        Ok(key)
    }

    pub fn unregister_plugin(&self, name: &str, expected: &Arc<T>) -> bool {
        let key = normalize(name);
        let mut entries = self
            .entries
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let is_owner = entries
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, expected));
        if is_owner {
            entries.remove(&key);
        }
        is_owner
    }

    pub fn get(&self, name: &str) -> Option<Arc<T>> {
        let key = normalize(name);
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .cloned()
    }

    pub fn require(&self, name: &str) -> SubagentResult<Arc<T>> {
        self.get(name).ok_or_else(|| SubagentError::NotRegistered {
            kind: self.kind,
            name: name.trim().to_lowercase(),
            reason: format!(
                "no enabled {} contribution provides it; check the configured plugins",
                self.kind
            ),
        })
    }

    pub fn list(&self) -> Vec<Arc<T>> {
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .cloned()
            .collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn normalize(name: &str) -> String {
    name.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Widget(String);

    impl Named for Widget {
        fn name(&self) -> &str {
            &self.0
        }
    }

    #[test]
    fn lookups_normalize_case_and_trim() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("preset");
        registry.register(Arc::new(Widget("Deep-Research".into())));
        assert!(registry.get("  deep-research ").is_some());
        assert!(registry.get("DEEP-RESEARCH").is_some());
        assert!(registry.get("other").is_none());
        assert_eq!(registry.names(), vec!["deep-research".to_string()]);
    }

    #[test]
    fn plugin_registration_refuses_duplicates_and_shuts_down_safely() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("role");
        let first = Arc::new(Widget("reviewer".into()));
        let key = registry.register_plugin(first.clone()).unwrap();
        assert_eq!(key, "reviewer");

        let duplicate = Arc::new(Widget("reviewer".into()));
        let error = registry
            .register_plugin(duplicate)
            .expect_err("a duplicate name is refused");
        assert!(error.to_string().contains("already registered"), "{error}");

        let impostor = Arc::new(Widget("reviewer".into()));
        registry.register(impostor);
        assert!(!registry.unregister_plugin("reviewer", &first));
        assert!(registry.get("reviewer").is_some(), "the impostor stays");

        registry.register(first.clone());
        assert!(registry.unregister_plugin("reviewer", &first));
        assert!(registry.get("reviewer").is_none());
    }

    #[test]
    fn require_fails_closed_with_the_family_and_fix() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("strategy");
        let error = registry
            .require("swarm_dag")
            .expect_err("nothing is registered");
        match error {
            SubagentError::NotRegistered { kind, name, reason } => {
                assert_eq!(kind, "strategy");
                assert_eq!(name, "swarm_dag");
                assert!(reason.contains("no enabled strategy"), "{reason}");
            }
            other => panic!("expected NotRegistered, got {other}"),
        }
    }

    #[test]
    fn listing_is_sorted_and_counted() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("preset");
        assert!(registry.is_empty());
        registry.register(Arc::new(Widget("zeta".into())));
        registry.register(Arc::new(Widget("alpha".into())));
        let names = registry.list();
        assert_eq!(names[0].name(), "alpha");
        assert_eq!(names[1].name(), "zeta");
        assert_eq!(registry.len(), 2);
    }
}
