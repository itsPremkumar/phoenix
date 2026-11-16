use serde::de::DeserializeOwned;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

type Stamp = Option<(SystemTime, u64)>;

pub struct HotToml<T> {
    path: PathBuf,
    label: &'static str,
    cached: RwLock<Option<(Stamp, Option<Arc<T>>)>>,
}

impl<T: DeserializeOwned> HotToml<T> {
    pub fn new(path: PathBuf, label: &'static str) -> Self {
        Self {
            path,
            label,
            cached: RwLock::new(None),
        }
    }

    pub fn get(&self) -> Option<Arc<T>> {
        let stamp = self.stamp();

        if let Ok(guard) = self.cached.read()
            && let Some((cached_stamp, value)) = guard.as_ref()
            && *cached_stamp == stamp
        {
            return value.clone();
        }

        let loaded = self.load();
        if let Ok(mut guard) = self.cached.write() {
            *guard = Some((stamp, loaded.clone()));
        }
        loaded
    }

    fn stamp(&self) -> Stamp {
        let meta = std::fs::metadata(&self.path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn load(&self) -> Option<Arc<T>> {
        if !self.path.exists() {
            use std::sync::OnceLock;
            static ANNOUNCED: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                OnceLock::new();
            let seen = ANNOUNCED.get_or_init(Default::default);
            let first = seen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(self.label.to_string());
            if first {
                tracing::info!("No {} at {}", self.label, self.path.display());
            } else {
                tracing::debug!("No {} at {}", self.label, self.path.display());
            }
            return None;
        }
        let content = match std::fs::read_to_string(&self.path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("{} read error: {e}", self.label);
                return None;
            }
        };
        match toml::from_str::<T>(&content) {
            Ok(parsed) => Some(Arc::new(parsed)),
            Err(e) => {
                tracing::warn!("{} parse error: {e}", self.label);
                None
            }
        }
    }
}

pub fn safety_path(file: &str) -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".opencrabs/safety").join(file))
}
