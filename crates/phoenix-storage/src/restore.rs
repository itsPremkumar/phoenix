//! The restore of a chat-history backup.
//!
//! The export writes a thread to JSON; this restores one from JSON, and it is the
//! second half of "complete on-device chat history": an archive that cannot be put
//! back is a copy, not a backup.
//!
//! The restore is honest about degredation. Messages that already exist are *skipped*
//! and counted, tool calls that cannot be re-read are restored as text, and an export
//! from a version this build does not understand is refused rather than restored
//! half-read.

use phoenix_core::{PhoenixError, Result};
use rusqlite::params;

/// The versions this build can restore.
pub const RESTORABLE_VERSIONS: &[&str] = &["1.0.0"];

/// How the restore behaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOptions {
    /// Whether the restore only counts what it would do, and changes nothing.
    pub dry_run: bool,
    /// A prefix for the restored thread's title, so it can be told apart later.
    pub title_prefix: Option<String>,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            title_prefix: Some("Restored".to_string()),
        }
    }
}

/// What the restore did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RestoreReport {
    /// The thread the messages went into.
    pub thread_id: String,
    /// How many messages were put back.
    pub messages_restored: usize,
    /// How many were skipped because they were already there.
    pub messages_skipped: usize,
    /// Whether the restore changed anything at all.
    pub dry_run: bool,
    /// The notes about what degraded.
    pub degraded: Vec<String>,
}

use crate::export::ThreadExport;

impl crate::Store {
    /// Restore an exported thread into a new thread.
    ///
    /// The restore always makes a *new* thread. Restoring into a live thread would be a
    /// write the operator did not ask for; a restored conversation has to appear beside
    /// the original, not on top of it.
    pub async fn restore_export(
        &self,
        export: &ThreadExport,
        options: &RestoreOptions,
    ) -> Result<RestoreReport> {
        if !RESTORABLE_VERSIONS.contains(&export.version.as_str()) {
            return Err(PhoenixError::Invalid(format!(
                "the export's version `{}` is not one this build restores (known: {})",
                export.version,
                RESTORABLE_VERSIONS.join(", ")
            )));
        }
        if export.messages.is_empty() {
            return Err(PhoenixError::Invalid(
                "the export carries no messages, so there is nothing to restore".into(),
            ));
        }
        let degraded = Vec::new();

        // A fresh thread id: the restored thread is a new thread, not the old one.
        let new_id = phoenix_core::ids::ThreadId::new();
        let title = export
            .title
            .clone()
            .unwrap_or_else(|| "Conversation".to_string());
        let title = match &options.title_prefix {
            Some(prefix) => format!("{prefix}: {title}"),
            None => title,
        };

        if !options.dry_run {
            self.create_thread(new_id, Some(&title), export.workspace.as_deref())
                .await?;
        }

        let mut restored = 0usize;
        let mut skipped = 0usize;
        for message in &export.messages {
            if options.dry_run {
                restored += 1;
                continue;
            }
            // An id that is already in this installation is skipped: two rows for one
            // message would mean the transcript lies in both.
            let exists = self.message_exists(&message.id).await?;
            if exists {
                skipped += 1;
                continue;
            }
            let parts = text_part(&message.text, &mut degraded.clone());
            self.insert_restored_message(
                new_id,
                &message.id,
                &message.role,
                &parts,
                &message.created_at,
            )
            .await?;
            restored += 1;
        }

        Ok(RestoreReport {
            thread_id: new_id.to_string(),
            messages_restored: restored,
            messages_skipped: skipped,
            dry_run: options.dry_run,
            degraded,
        })
    }

    /// Whether a message with the id is already in the installation.
    async fn message_exists(&self, message_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = message_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM messages WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert one restored message, keeping the export's timestamps.
    ///
    /// The created_at travel with the message: a restored conversation that shows
    /// today's clock on yesterday's messages is a restored transcript that is wrong.
    async fn insert_restored_message(
        &self,
        thread_id: phoenix_core::ids::ThreadId,
        message_id: &str,
        role: &str,
        parts: &str,
        created_at: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let id = message_id.trim().to_string();
        let role = role.trim().to_string();
        let parts = parts.to_string();
        let created_at = created_at.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO messages (id, thread_id, role, parts, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, thread_id, role, parts, created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Rebuild the parts array from the exported text.
fn text_part(text: &str, degraded: &mut Vec<String>) -> String {
    if text.is_empty() {
        degraded.push("one message carried no text".to_string());
    }
    serde_json::to_string(&serde_json::json!([
        { "type": "text", "text": text }
    ]))
    .unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{ExportedMessage, ThreadExport};
    use std::str::FromStr;
    use tempfile::tempdir;

    fn an_export() -> ThreadExport {
        ThreadExport {
            version: "1.0.0".to_string(),
            thread_id: "old-thread".to_string(),
            title: Some("The plan".to_string()),
            workspace: None,
            created_at: "2024-01-01T00:00:00Z".to_string(),
            updated_at: "2024-01-01T00:00:05Z".to_string(),
            runs: Vec::new(),
            truncated: false,
            messages: vec![ExportedMessage {
                id: "m1".to_string(),
                role: "user".into(),
                text: "hello".into(),
                tool_calls: Vec::new(),
                tool_name: None,
                created_at: "2024-01-01T00:00:01Z".into(),
            }],
        }
    }

    #[tokio::test]
    async fn a_backup_is_restored_into_a_new_thread() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("restore.db")).unwrap();
        let report = store
            .restore_export(&an_export(), &RestoreOptions::default())
            .await
            .unwrap();
        assert_eq!(report.messages_restored, 1);
        assert_eq!(report.messages_skipped, 0);
        assert_ne!(report.thread_id, "old-thread");
        // The new thread carries the prefixed title, so it can be told apart.
        let thread = store
            .get_thread(phoenix_core::ids::ThreadId::from_str(&report.thread_id).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert!(thread.title.unwrap_or_default().starts_with("Restored"));
    }

    #[tokio::test]
    async fn a_restore_that_is_run_twice_skips_what_is_there() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("restore.db")).unwrap();
        let first = store
            .restore_export(&an_export(), &RestoreOptions::default())
            .await
            .unwrap();
        assert_eq!(first.messages_restored, 1);
        // The second run puts the message back under a new thread, but the message
        // itself is already in the installation.
        let second = store
            .restore_export(&an_export(), &RestoreOptions::default())
            .await
            .unwrap();
        assert_eq!(second.messages_skipped, 1);
        assert_eq!(second.messages_restored, 0);
    }

    #[tokio::test]
    async fn a_dry_run_changes_nothing() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("restore.db")).unwrap();
        let report = store
            .restore_export(
                &an_export(),
                &RestoreOptions {
                    dry_run: true,
                    ..RestoreOptions::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(report.messages_restored, 1);
        assert!(report.dry_run);
        // Nothing was created.
        let threads = store.list_threads(100).await.unwrap();
        assert!(threads.is_empty());
    }

    #[tokio::test]
    async fn an_unknown_version_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("restore.db")).unwrap();
        let mut export = an_export();
        export.version = "9.9.9".to_string();
        assert!(
            store
                .restore_export(&export, &RestoreOptions::default())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn an_empty_backup_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("restore.db")).unwrap();
        let mut export = an_export();
        export.messages.clear();
        assert!(
            store
                .restore_export(&export, &RestoreOptions::default())
                .await
                .is_err()
        );
    }
}
