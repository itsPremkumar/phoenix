use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use uuid::Uuid;

static SHARED_SESSIONS: LazyLock<Mutex<HashSet<Uuid>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn mark_session_shared(session_id: Uuid) {
    if let Ok(mut g) = SHARED_SESSIONS.lock() {
        g.insert(session_id);
    }
}

pub fn is_session_shared(session_id: Uuid) -> bool {
    SHARED_SESSIONS
        .lock()
        .map(|g| g.contains(&session_id))
        .unwrap_or(false)
}

pub fn is_personal_brain_file(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    const SHARED_SAFE: [&str; 6] = [
        "soul.md",
        "agents.md",
        "code.md",
        "tools.md",
        "security.md",
        "boot.md",
    ];
    !SHARED_SAFE.contains(&lower.as_str())
}
