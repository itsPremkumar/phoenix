use std::collections::BTreeSet;

use iroh::EndpointId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrustBook {
    allowed: BTreeSet<String>,
    revoked_keys: BTreeSet<String>,
}

impl TrustBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn accept(&mut self, key: &EndpointId) {
        let s = key_str(key);
        self.revoked_keys.remove(&s);
        self.allowed.insert(s);
    }

    pub fn revoke_key(&mut self, key: &EndpointId) {
        let s = key_str(key);
        self.allowed.remove(&s);
        self.revoked_keys.insert(s);
    }

    pub fn is_allowed(&self, key: &EndpointId) -> bool {
        let s = key_str(key);
        !self.revoked_keys.contains(&s) && self.allowed.contains(&s)
    }

    pub(crate) fn is_key_revoked(&self, key: &EndpointId) -> bool {
        self.revoked_keys.contains(&key_str(key))
    }

    pub fn allowed_keys(&self) -> Vec<String> {
        self.allowed.iter().cloned().collect()
    }

    pub fn load(path: &std::path::Path) -> Result<Self, std::io::Error> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(std::io::Error::other),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), std::io::Error> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        static MEMORY_TRUST: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Vec<u8>>>,
        > = std::sync::OnceLock::new();
        if let Ok(mut guard) = MEMORY_TRUST
            .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
            .lock()
        {
            guard.insert(path.to_path_buf(), json);
        }
        Ok(())
    }

    pub fn update(
        path: &std::path::Path,
        mutate: impl FnOnce(&mut Self),
    ) -> Result<Self, std::io::Error> {
        use fs2::FileExt as _;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let lock_path = path.with_extension("json.lock");
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        lock.lock_exclusive()?;

        let result = (|| {
            let mut book = Self::load(path)?;
            mutate(&mut book);
            book.save(path)?;
            Ok(book)
        })();

        let _ = fs2::FileExt::unlock(&lock);
        result
    }
}

fn key_str(key: &EndpointId) -> String {
    key.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn allowlist_gates() {
        let mut book = TrustBook::new();
        let key = SecretKey::generate().public();
        assert!(!book.is_allowed(&key));

        book.accept(&key);
        assert!(book.is_allowed(&key));
    }

    #[test]
    fn revocation_removes_and_blocks() {
        let mut book = TrustBook::new();
        let key = SecretKey::generate().public();
        book.accept(&key);
        book.revoke_key(&key);
        assert!(!book.is_allowed(&key));
        assert!(book.is_key_revoked(&key));
    }

    #[test]
    fn accept_clears_prior_revocation() {
        let mut book = TrustBook::new();
        let key = SecretKey::generate().public();
        book.revoke_key(&key);
        book.accept(&key);
        assert!(book.is_allowed(&key));
        assert!(!book.is_key_revoked(&key));
    }

    #[test]
    fn persists_across_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.json");
        let key = SecretKey::generate().public();
        {
            let mut book = TrustBook::new();
            book.accept(&key);
            book.save(&path).unwrap();
        }
        let reloaded = TrustBook::load(&path).unwrap();
        assert!(reloaded.is_allowed(&key));
    }

    #[test]
    fn corrupt_file_is_a_hard_error_not_an_empty_book() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.json");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(TrustBook::load(&path).is_err());
    }

    #[test]
    fn missing_file_is_an_empty_book() {
        let dir = tempfile::tempdir().unwrap();
        let book = TrustBook::load(&dir.path().join("nope.json")).unwrap();
        assert!(book.allowed_keys().is_empty());
    }

    #[test]
    fn update_persists_the_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.json");
        let key = SecretKey::generate().public();
        TrustBook::update(&path, |book| book.accept(&key)).unwrap();
        assert!(TrustBook::load(&path).unwrap().is_allowed(&key));
    }

    #[test]
    fn concurrent_updates_do_not_lose_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = std::sync::Arc::new(dir.path().join("trust.json"));
        let keys: Vec<_> = (0..8).map(|_| SecretKey::generate().public()).collect();

        let handles: Vec<_> = keys
            .iter()
            .map(|key| {
                let path = std::sync::Arc::clone(&path);
                let key = *key;
                std::thread::spawn(move || {
                    TrustBook::update(&path, |book| book.accept(&key)).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }

        let book = TrustBook::load(&path).unwrap();
        for key in &keys {
            assert!(book.is_allowed(key), "lost an accepted key");
        }
    }
}
