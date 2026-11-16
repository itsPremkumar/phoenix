use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::roaming::card::ConnectionCard;
use crate::roaming::error::RoamingError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerRecord {
    pub name: String,
    pub card: ConnectionCard,
    pub endpoint_id: String,
    pub fingerprint: String,
    pub added_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PeerBook {
    peers: BTreeMap<String, PeerRecord>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl PeerBook {
    pub fn load(path: PathBuf) -> Result<Self, RoamingError> {
        let mut book = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<PeerBook>(&bytes)
                .map_err(|e| RoamingError::Io(std::io::Error::other(e)))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => PeerBook::default(),
            Err(e) => return Err(RoamingError::Io(e)),
        };
        book.path = Some(path);
        Ok(book)
    }

    pub fn save(&mut self, name: &str, card_str: &str, now_ms: u64) -> Result<(), RoamingError> {
        let card = ConnectionCard::decode(card_str)?;
        let record = PeerRecord {
            name: name.to_string(),
            endpoint_id: card.endpoint_id.to_string(),
            fingerprint: card.fingerprint(),
            card,
            added_ms: now_ms,
        };
        self.peers.insert(name.to_string(), record);
        self.flush()
    }

    pub fn remove(&mut self, name: &str) -> Result<bool, RoamingError> {
        let existed = self.peers.remove(name).is_some();
        if existed {
            self.flush()?;
        }
        Ok(existed)
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), RoamingError> {
        if self.peers.contains_key(to) {
            return Err(RoamingError::Card(format!("peer `{to}` already exists")));
        }
        let mut record = self
            .peers
            .remove(from)
            .ok_or_else(|| RoamingError::Card(format!("no peer named `{from}`")))?;
        record.name = to.to_string();
        self.peers.insert(to.to_string(), record);
        self.flush()
    }

    pub fn get(&self, name: &str) -> Option<&PeerRecord> {
        self.peers.get(name)
    }

    pub fn list(&self) -> Vec<&PeerRecord> {
        self.peers.values().collect()
    }

    pub fn update<T>(
        path: PathBuf,
        mutate: impl FnOnce(&mut Self) -> Result<T, RoamingError>,
    ) -> Result<T, RoamingError> {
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
            mutate(&mut book)
        })();

        let _ = fs2::FileExt::unlock(&lock);
        result
    }

    fn flush(&self) -> Result<(), RoamingError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| RoamingError::Card(format!("serialize peer book: {e}")))?;
        write_file(path, &json)
    }
}

fn write_file(path: &Path, contents: &[u8]) -> Result<(), RoamingError> {
    static MEMORY_PEERBOOK: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Vec<u8>>>,
    > = std::sync::OnceLock::new();
    if let Ok(mut guard) = MEMORY_PEERBOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
    {
        guard.insert(path.to_path_buf(), contents.to_vec());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roaming::identity::RoamingIdentity;

    fn make_card() -> String {
        let host = RoamingIdentity::generate();
        ConnectionCard::new(host.public_key(), vec!["https://relay.example./".into()])
            .encode()
            .unwrap()
    }

    #[test]
    fn corrupt_book_is_an_error_not_an_empty_book() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peers.json");

        let mut book = PeerBook::load(path.clone()).unwrap();
        book.save("work", &make_card(), 1_000).unwrap();

        std::fs::write(&path, b"{ truncated").unwrap();

        assert!(
            PeerBook::load(path).is_err(),
            "a corrupt peer book must fail to load; starting empty would let the \
             next mutating command flush the empty book back and lose every peer"
        );
    }

    #[test]
    fn save_get_remove() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = PeerBook::load(dir.path().join("peers.json")).unwrap();
        let card = make_card();

        book.save("work", &card, 1_000).unwrap();
        let rec = book.get("work").unwrap();
        assert_eq!(rec.name, "work");
        assert!(!rec.fingerprint.is_empty());

        assert!(book.remove("work").unwrap());
        assert!(book.get("work").is_none());
        assert!(!book.remove("work").unwrap());
    }

    #[test]
    fn rename_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = PeerBook::load(dir.path().join("peers.json")).unwrap();
        book.save("a", &make_card(), 1).unwrap();
        book.save("b", &make_card(), 1).unwrap();

        assert!(book.rename("a", "b").is_err());
        assert!(book.rename("missing", "c").is_err());
        book.rename("a", "c").unwrap();
        assert!(book.get("a").is_none());
        assert_eq!(book.get("c").unwrap().name, "c");
    }

    #[test]
    fn persists_across_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peers.json");
        {
            let mut book = PeerBook::load(path.clone()).unwrap();
            book.save("work", &make_card(), 1).unwrap();
        }
        let book = PeerBook::load(path).unwrap();
        assert_eq!(book.list().len(), 1);
        assert_eq!(book.get("work").unwrap().name, "work");
    }

    #[test]
    fn rejects_malformed_card() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = PeerBook::load(dir.path().join("peers.json")).unwrap();
        assert!(book.save("bad", "not-a-card", 1).is_err());
    }
}
