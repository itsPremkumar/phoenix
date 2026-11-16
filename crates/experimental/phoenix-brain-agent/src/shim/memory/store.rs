use super::db::Store;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

static STORES: LazyLock<Mutex<HashMap<PathBuf, &'static Mutex<Store>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn get_store() -> Result<&'static Mutex<Store>, String> {
    let db_path = memory_dir().join("brain.surrealdb");

    {
        let map = STORES
            .lock()
            .map_err(|e| format!("Store registry lock poisoned: {e}"))?;
        if let Some(store) = map.get(&db_path) {
            return Ok(*store);
        }
    }

    let store = open_store(&db_path)?;

    let mut map = STORES
        .lock()
        .map_err(|e| format!("Store registry lock poisoned: {e}"))?;
    Ok(map.entry(db_path).or_insert(store))
}

fn open_store(db_path: &Path) -> Result<&'static Mutex<Store>, String> {
    let store = build_store(db_path)?;
    Ok(Box::leak(Box::new(Mutex::new(store))))
}

fn build_store(db_path: &Path) -> Result<Store, String> {
    {
        let db_path = db_path.to_path_buf();

        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create memory dir: {e}"))?;
        }

        let store =
            Store::open(&db_path).map_err(|e| format!("Failed to open memory store: {e}"))?;

        if super::vector_enabled() {
            let dims = super::embedding_dimensions();
            store
                .ensure_vector_table(dims)
                .map_err(|e| format!("Failed to create vector table: {e}"))?;
            tracing::info!("Vector table created with {dims} dimensions");
        }

        #[cfg(feature = "code-graph")]
        {
            store
                .ensure_symbol_tables()
                .map_err(|e| format!("Failed to create symbol tables: {e}"))?;
            tracing::info!("Symbol graph tables created (code-graph feature)");
        }

        tracing::info!(
            "Memory store ready at {} (vector: {}, code-graph: {})",
            db_path.display(),
            if super::vector_enabled() {
                "enabled"
            } else {
                "disabled"
            },
            if cfg!(feature = "code-graph") {
                "enabled"
            } else {
                "disabled"
            }
        );
        Ok(store)
    }
}

pub(crate) fn memory_dir() -> PathBuf {
    crate::config::opencrabs_home().join("memory")
}

pub(crate) fn clear_skipped_placeholders() -> Result<usize, String> {
    let store = get_store()?;
    let locked = store
        .lock()
        .map_err(|e| format!("Store registry lock poisoned: {e}"))?;
    locked.clear_skipped_placeholders()
}
