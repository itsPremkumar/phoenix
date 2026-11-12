//! File repository over `brain_file`.

use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::shim::db::models::File;
use crate::shim::db::repository::{encode_time, parse_time};
use crate::shim::db::store::{value, BrainStore};

/// The engine row for one tracked file (string timestamps).
#[derive(SurrealValue)]
struct FileRow {
    record_id: String,
    session_id: String,
    path: String,
    content: String,
    size: i64,
    created_at: String,
    updated_at: String,
}

impl FileRow {
    fn into_model(self) -> File {
        File {
            id: Uuid::parse_str(&self.record_id).unwrap_or_else(|_| Uuid::new_v4()),
            session_id: Uuid::parse_str(&self.session_id).unwrap_or_else(|_| Uuid::new_v4()),
            path: self.path,
            content: self.content,
            size: self.size,
            created_at: parse_time(&self.created_at),
            updated_at: parse_time(&self.updated_at),
        }
    }
}

/// Reads and writes for `brain_file`.
pub struct FileRepository {
    pool: BrainStore,
}

impl FileRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Insert a tracked file.
    pub async fn create(&self, file: &File) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_file', $record_id) CONTENT \
                 { record_id: $record_id, session_id: $session_id, path: $path, \
                 content: $content, size: $size, created_at: $created_at, \
                 updated_at: $updated_at };",
            )
            .bind(("record_id", value(file.id.to_string())))
            .bind(("session_id", value(file.session_id.to_string())))
            .bind(("path", value(file.path.clone())))
            .bind(("content", value(file.content.clone())))
            .bind(("size", value(file.size)))
            .bind(("created_at", value(encode_time(file.created_at))))
            .bind(("updated_at", value(encode_time(file.updated_at))))
            .await
            .map_err(|e| format!("file create failed: {e}"))?
            .check()
            .map_err(|e| format!("file create failed: {e}"))?;
        Ok(())
    }

    /// One tracked file by id, if present.
    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<File>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_file WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("file query failed: {e}"))?
            .check()
            .map_err(|e| format!("file query failed: {e}"))?;
        let rows: Vec<FileRow> = response
            .take(0)
            .map_err(|e| format!("file decode failed: {e}"))?;
        Ok(rows.into_iter().map(FileRow::into_model).next())
    }

    /// Tracked files for a session, newest first.
    pub async fn find_by_session(&self, session_id: Uuid) -> Result<Vec<File>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_file WHERE session_id = $id \
                 ORDER BY updated_at DESC;",
            )
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("file query failed: {e}"))?
            .check()
            .map_err(|e| format!("file query failed: {e}"))?;
        let rows: Vec<FileRow> = response
            .take(0)
            .map_err(|e| format!("file decode failed: {e}"))?;
        Ok(rows.into_iter().map(FileRow::into_model).collect())
    }

    /// The tracked file at an exact path within a session, if present.
    pub async fn find_by_path(
        &self,
        session_id: Uuid,
        path: &str,
    ) -> Result<Option<File>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_file WHERE session_id = $id AND path = $path \
                 LIMIT 1;",
            )
            .bind(("id", value(session_id.to_string())))
            .bind(("path", value(path.to_string())))
            .await
            .map_err(|e| format!("file query failed: {e}"))?
            .check()
            .map_err(|e| format!("file query failed: {e}"))?;
        let rows: Vec<FileRow> = response
            .take(0)
            .map_err(|e| format!("file decode failed: {e}"))?;
        Ok(rows.into_iter().map(FileRow::into_model).next())
    }

    /// Persist every field of the given file.
    pub async fn update(&self, file: &File) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE type::record('brain_file', $record_id) SET \
                 path: $path, content: $content, size: $size, updated_at: $updated_at;",
            )
            .bind(("record_id", value(file.id.to_string())))
            .bind(("path", value(file.path.clone())))
            .bind(("content", value(file.content.clone())))
            .bind(("size", value(file.size)))
            .bind(("updated_at", value(encode_time(file.updated_at))))
            .await
            .map_err(|e| format!("file update failed: {e}"))?
            .check()
            .map_err(|e| format!("file update failed: {e}"))?;
        Ok(())
    }

    /// Delete one tracked file.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_file WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("file delete failed: {e}"))?
            .check()
            .map_err(|e| format!("file delete failed: {e}"))?;
        Ok(())
    }

    /// Delete every tracked file of a session.
    pub async fn delete_by_session(&self, session_id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_file WHERE session_id = $id;")
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("file delete failed: {e}"))?
            .check()
            .map_err(|e| format!("file delete failed: {e}"))?;
        Ok(())
    }

    /// How many files a session tracks.
    pub async fn count_by_session(&self, session_id: Uuid) -> Result<i64, String> {
        #[derive(SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query("SELECT count() AS total FROM brain_file WHERE session_id = $id GROUP ALL;")
            .bind(("id", value(session_id.to_string())))
            .await
            .map_err(|e| format!("file count failed: {e}"))?
            .check()
            .map_err(|e| format!("file count failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("file decode failed: {e}"))?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }
}
