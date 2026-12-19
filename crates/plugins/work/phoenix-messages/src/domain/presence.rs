use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceState {
    Active,
    Idle,
    Offline,
}

impl PresenceState {
    /// Map a free-form heartbeat status onto the roster states.
    pub fn parse(value: &str) -> Self {
        let value = value.trim().to_ascii_lowercase();
        if value.contains("offline") || value.contains("away") || value.contains("disconnect") {
            Self::Offline
        } else if value.contains("idle") || value.contains("sleep") || value.contains("inactive") {
            Self::Idle
        } else {
            Self::Active
        }
    }
}

/// Words in a heartbeat status that mean the member is busy right now.
const BUSY_STATUS_WORDS: &[&str] = &["busy", "working", "running", "thinking", "in_call"];

/// How many of a room's newest rows the roster scans for each member's last
/// reply.
///
/// The read is the newest page, so any reply found is genuinely the newest
/// for its member; a member without a reply in the window is reported as
/// not-reported (`last_reply = None`), never with a stale older reply.
pub const ROSTER_REPLY_WINDOW: usize = 500;

/// The most recent reply a member admitted in one room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberLastReply {
    pub message_id: String,
    pub content: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberPresence {
    pub bot_name: String,
    pub status: PresenceState,
    pub last_seen_at: DateTime<Utc>,
    pub current_task: Option<String>,
    /// True while the member reports active work: a busy heartbeat status or
    /// a current task note.
    #[serde(default)]
    pub busy: bool,
    /// The member's newest admitted reply in this room, within the read
    /// window. `None` means not reported, not "never replied".
    #[serde(default)]
    pub last_reply: Option<MemberLastReply>,
}

impl MemberPresence {
    pub fn new(bot_name: impl Into<String>) -> Self {
        Self {
            bot_name: bot_name.into(),
            status: PresenceState::Active,
            last_seen_at: Utc::now(),
            current_task: None,
            busy: false,
            last_reply: None,
        }
    }

    /// Apply one stored heartbeat row to this roster entry.
    pub fn apply_heartbeat(&mut self, status: &str, note: Option<&str>, last_seen_at: DateTime<Utc>) {
        let word = status.trim().to_ascii_lowercase();
        self.status = PresenceState::parse(&word);
        self.current_task = note
            .map(str::trim)
            .filter(|note| !note.is_empty())
            .map(str::to_owned);
        self.busy = self.status == PresenceState::Active
            && (self.current_task.is_some()
                || BUSY_STATUS_WORDS
                    .iter()
                    .any(|busy| word.contains(*busy)));
        self.last_seen_at = last_seen_at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_heartbeat_is_busy_and_an_offline_one_is_not() {
        let mut presence = MemberPresence::new("alice");
        presence.apply_heartbeat("busy", Some("reviewing"), Utc::now());
        assert!(presence.busy);
        assert_eq!(presence.status, PresenceState::Active);
        assert_eq!(presence.current_task.as_deref(), Some("reviewing"));

        presence.apply_heartbeat("offline", None, Utc::now());
        assert!(!presence.busy);
        assert_eq!(presence.status, PresenceState::Offline);

        presence.apply_heartbeat("idle", None, Utc::now());
        assert!(!presence.busy);
        assert_eq!(presence.status, PresenceState::Idle);

        presence.apply_heartbeat("online", None, Utc::now());
        assert!(!presence.busy, "online without a task is not busy");
        assert_eq!(presence.status, PresenceState::Active);
    }
}
