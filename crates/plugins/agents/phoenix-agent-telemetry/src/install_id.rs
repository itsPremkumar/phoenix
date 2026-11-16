use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const STATE_FILE: &str = "telemetry.json";
const STATE_VERSION: u64 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct State {
    version: u64,
    #[serde(rename = "installationId")]
    installation_id: String,
}

pub trait InstallIdStore: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, id: &str) -> Result<()>;
}

static INSTALL_ID_STORE: std::sync::OnceLock<std::sync::Arc<dyn InstallIdStore>> =
    std::sync::OnceLock::new();
static MEMORY_INSTALL_ID: std::sync::OnceLock<std::sync::Mutex<Option<String>>> =
    std::sync::OnceLock::new();

pub fn set_install_id_store(store: std::sync::Arc<dyn InstallIdStore>) {
    let _ = INSTALL_ID_STORE.set(store);
}

fn memory_install_id() -> &'static std::sync::Mutex<Option<String>> {
    MEMORY_INSTALL_ID.get_or_init(|| std::sync::Mutex::new(None))
}

pub fn install_id(_agent_dir: &Path) -> Result<String> {
    if let Some(store) = INSTALL_ID_STORE.get() {
        if let Some(existing) = store.get() {
            return Ok(existing);
        }
        let id = uuid::Uuid::new_v4().to_string();
        store.set(&id)?;
        return Ok(id);
    }
    let mut guard = memory_install_id()
        .lock()
        .map_err(|e| anyhow::anyhow!("install_id mutex poisoned: {e}"))?;
    if let Some(existing) = guard.as_ref() {
        return Ok(existing.clone());
    }
    let id = uuid::Uuid::new_v4().to_string();
    *guard = Some(id.clone());
    Ok(id)
}

#[must_use]
pub fn existing_install_id(_agent_dir: &Path) -> Option<String> {
    if let Some(store) = INSTALL_ID_STORE.get() {
        return store.get();
    }
    memory_install_id().lock().ok().and_then(|g| g.clone())
}

fn read_install_id(path: &Path) -> Result<Option<String>> {
    let mut file = match open_state_nonblocking(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("open {}", path.display())),
    };
    let mut bytes = Vec::new();
    match std::io::Read::read_to_end(&mut file, &mut bytes) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("read {}", path.display())),
    }
    let state: Option<State> = serde_json::from_slice(&bytes).ok();
    let valid = state
        .filter(|s| s.version == STATE_VERSION && is_uuid(&s.installation_id))
        .map(|s| s.installation_id);
    Ok(valid)
}

#[cfg(unix)]
fn open_state_nonblocking(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(
            rustix::fs::OFlags::NONBLOCK
                .bits()
                .try_into()
                .expect("O_NONBLOCK fits the open flags"),
        )
        .open(path)
}

#[cfg(not(unix))]
fn open_state_nonblocking(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).open(path)
}

enum Publish {
    Won,
    Lost,
}

fn publish_exclusive(path: &Path, payload: &[u8]) -> Result<Publish> {
    let tmp = unique_sibling(path);
    let linked = create_exclusive(&tmp, payload).and_then(|()| std::fs::hard_link(&tmp, path));
    match linked {
        Ok(()) => {
            remove_quietly(&tmp);
            Ok(Publish::Won)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            remove_quietly(&tmp);
            Ok(Publish::Lost)
        }
        Err(_) => {
            remove_quietly(&tmp);
            match create_exclusive(path, payload) {
                Ok(()) => Ok(Publish::Won),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(Publish::Lost),
                Err(err) => Err(err).with_context(|| format!("create {}", path.display())),
            }
        }
    }
}

fn replace_invalid_state(path: &Path, payload: &[u8]) -> Result<()> {
    let tmp = unique_sibling(path);
    if let Err(err) = create_exclusive(&tmp, payload) {
        remove_quietly(&tmp);
        return Err(err).with_context(|| format!("create {}", tmp.display()));
    }
    let renamed = crate::rename_onto(&tmp, path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()));
    if renamed.is_err() {
        remove_quietly(&tmp);
    }
    renamed
}

fn unique_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    path.with_file_name(name)
}

fn remove_quietly(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn create_exclusive(path: &Path, payload: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(payload)
}

fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let positions: [usize; 4] = [8, 13, 18, 23];
    if positions.iter().any(|&p| bytes[p] != b'-') {
        return false;
    }
    let hex_at = |i: usize| -> bool { bytes[i].is_ascii_hexdigit() };
    if (0..36)
        .filter(|&i| !positions.contains(&i))
        .any(|i| !hex_at(i))
    {
        return false;
    }
    let version = value.as_bytes()[14];
    if !version.is_ascii_hexdigit() || version == b'0' || version == b'9' {
        return false;
    }
    let variant = value.as_bytes()[19].to_ascii_lowercase();
    matches!(variant, b'8' | b'9' | b'a' | b'b')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_fifo_on_the_state_path_reads_as_no_id() {
        let dir = tempfile::tempdir().expect("temp dir");
        let agent_dir = dir.path().join("agent");
        std::fs::create_dir_all(&agent_dir).expect("agent dir");
        let fifo = agent_dir.join(STATE_FILE);
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo");
        assert!(status.success(), "mkfifo created the fifo");
        assert_eq!(existing_install_id(&agent_dir), None);
    }

    #[test]
    fn uuid_validation() {
        assert!(is_uuid("0197d0a0-8f5c-7f2a-b0e3-2d7e0d2b3b1a"));
        assert!(is_uuid("550e8400-e29b-41d4-a716-446655440000"));
        assert!(is_uuid("550E8400-E29B-11D4-A716-446655440000"));
        assert!(!is_uuid("550e8400-e29b-01d4-a716-446655440000"));
        assert!(!is_uuid("550e8400-e29b-91d4-a716-446655440000"));
        assert!(!is_uuid("550e8400-e29b-41d4-c716-446655440000"));
        assert!(!is_uuid("550e8400e29b41d4a716446655440000"));
        assert!(!is_uuid(""));
        assert!(!is_uuid("not-a-uuid-at-all-not-a-uuid-aaaaaaaaaa"));
    }

    #[test]
    fn creates_and_rereads() {
        let dir = tempfile::tempdir().unwrap();
        let first = install_id(dir.path()).unwrap();
        let second = install_id(dir.path()).unwrap();
        assert_eq!(first, second);
        let path = dir.path().join(STATE_FILE);
        let state: State = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(state.version, 1);
        assert_eq!(state.installation_id, first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "created state must stay private");
        }
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, [STATE_FILE]);
    }

    #[test]
    fn replaces_invalid_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        let bad = State {
            version: STATE_VERSION,
            installation_id: "garbage".into(),
        };
        std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
        let id = install_id(dir.path()).unwrap();
        let state: State = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(state.installation_id, id);
        assert!(is_uuid(&id));
    }

    #[test]
    fn rejects_wrong_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        let future = State {
            version: 2,
            installation_id: "550e8400-e29b-41d4-a716-446655440000".into(),
        };
        std::fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
        let id = install_id(dir.path()).unwrap();
        assert_ne!(id, "550e8400-e29b-41d4-a716-446655440000");
    }

    #[test]
    fn concurrent_create_converges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let ids: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let ids = &ids;
                let path = path.clone();
                scope.spawn(move || {
                    let id = install_id(&path).unwrap();
                    ids.lock().unwrap().push(id);
                });
            }
        });
        let ids = ids.into_inner().unwrap();
        assert!(ids.iter().all(|id| id == &ids[0]));
    }

    #[test]
    fn concurrent_create_stress_converges() {
        const ROUNDS: usize = 64;
        const THREADS: usize = 16;
        for round in 0..ROUNDS {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().to_path_buf();
            let start = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
            let ids: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
            std::thread::scope(|scope| {
                for _ in 0..THREADS {
                    let ids = &ids;
                    let path = path.clone();
                    let start = start.clone();
                    scope.spawn(move || {
                        start.wait();
                        let id = install_id(&path).unwrap();
                        ids.lock().unwrap().push(id);
                    });
                }
            });
            let ids = ids.into_inner().unwrap();
            assert_eq!(ids.len(), THREADS, "every caller must return an id");
            let distinct: std::collections::HashSet<&String> = ids.iter().collect();
            assert_eq!(
                distinct.len(),
                1,
                "round {round} diverged across {THREADS} callers: {ids:?}"
            );
            let state: State =
                serde_json::from_slice(&std::fs::read(path.join(STATE_FILE)).unwrap()).unwrap();
            assert_eq!(state.installation_id, ids[0], "durable state must match");
        }
    }
}
