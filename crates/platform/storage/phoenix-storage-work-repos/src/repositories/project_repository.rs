use crate::{ProjectRepository, ProjectRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealEngine};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProjectRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    name: String,
    description: Option<String>,
    constitution: String,
    phase: String,
    state: String,
    created_at: String,
    updated_at: Option<String>,
    archived_at: Option<String>,
    company_id: Option<String>,
    folder: Option<String>,
    presentation: Option<String>,
}

impl ProjectRecord {
    fn from_row(row: &ProjectRow, owner_id: &str) -> Self {
        Self {
            id: RecordId::new("phoenix_project", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: owner_id.to_owned(),
            name: row.name.clone(),
            description: row.description.clone(),
            constitution: row.constitution.clone(),
            phase: row.phase.clone(),
            state: row.state.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
            archived_at: row.archived_at.clone(),
            company_id: row.company_id.clone(),
            folder: row.folder.clone(),
            presentation: row.presentation.clone(),
        }
    }

    fn into_row(self) -> ProjectRow {
        ProjectRow {
            id: self.record_id,
            name: self.name,
            description: self.description,
            constitution: self.constitution,
            phase: self.phase,
            state: self.state,
            owner_id: Some(self.owner_id),
            created_at: self.created_at,
            updated_at: self.updated_at,
            archived_at: self.archived_at,
            company_id: self.company_id,
            folder: self.folder,
            presentation: self.presentation,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProjectDomainRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: String,
    sequence: Option<i64>,
    payload: String,
}

impl ProjectDomainRecord {
    /// The content bound into a domain-row write.
    ///
    /// `sequence` is a column of the event table only (0015 defines it there
    /// alone), and the SCHEMAFULL project tables reject any field they do not
    /// declare. An unset sequence must therefore not be serialized at all:
    /// sending it as NONE made every crew and presence write fail while the
    /// caller still answered success.
    fn into_content(self, kind: &str) -> surrealdb::types::Value {
        let mut content = self.into_value();
        if kind != "events" {
            if let surrealdb::types::Value::Object(map) = &mut content {
                map.remove("sequence");
            }
        }
        content
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct ProjectSequenceRecord {
    sequence: i64,
}

#[derive(Clone)]
pub struct SurrealProjectRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealProjectRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        let message = error.to_string();
        if message.to_ascii_lowercase().contains("unique")
            || message.to_ascii_lowercase().contains("already exists")
        {
            PhoenixError::Invalid("a project with that name already exists".into())
        } else {
            PhoenixError::Storage(message)
        }
    }

    async fn get_record(&self, id: &str) -> Result<Option<ProjectRecord>> {
        let rows = self.engine.query_with(
            "SELECT * FROM phoenix_project WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(id)), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next())
    }

    /// Crew and presence rows are keyed per agent, so `put_domain_row` stores
    /// them as `{project_id}:{agent}`. Reads, updates and removals are addressed
    /// by the bare agent id, so every write path must derive the record key the
    /// same way or it silently targets a row that does not exist.
    fn domain_row_id(kind: &str, project_id: &str, id: &str) -> String {
        if matches!(kind, "crew" | "presence") {
            format!("{project_id}:{id}")
        } else {
            id.to_owned()
        }
    }

    /// `put_domain_row` has no separate `id` argument; its stable key comes
    /// from the row itself. Keep that derivation next to the shared helper so
    /// the write path and the update/remove paths cannot drift apart again.
    fn domain_row_id_from_row(
        kind: &str,
        project_id: &str,
        row: &serde_json::Value,
    ) -> Result<String> {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .or_else(|| row.get("agent").and_then(serde_json::Value::as_str))
            .ok_or_else(|| PhoenixError::Invalid("project row requires a stable id".into()))?;
        Ok(Self::domain_row_id(kind, project_id, id))
    }

    fn domain_table(kind: &str) -> Result<&'static str> {
        match kind {
            "decisions" => Ok("phoenix_project_decision"),
            "locks" => Ok("phoenix_project_lock"),
            "lock_requests" => Ok("phoenix_project_lock_request"),
            "handoffs" => Ok("phoenix_project_handoff"),
            "conflicts" => Ok("phoenix_project_conflict"),
            "checkpoints" => Ok("phoenix_project_checkpoint"),
            "claims" => Ok("phoenix_project_claim"),
            "evidence" => Ok("phoenix_project_evidence"),
            "approvals" => Ok("phoenix_project_approval"),
            "crew" => Ok("phoenix_project_crew"),
            "presence" => Ok("phoenix_project_presence"),
            "events" => Ok("phoenix_project_event"),
            "goals" => Ok("phoenix_project_goal"),
            "trajectories" => Ok("phoenix_project_trajectory"),
            _ => Err(PhoenixError::Invalid(format!(
                "unknown project row family: {kind}"
            ))),
        }
    }

    /// One bounded keyset page of domain rows ordered by `record_id`.
    ///
    /// `list_domain_rows` drains it and applies the caller-facing ordering, so
    /// the public order is unchanged while every datastore read is bounded.
    async fn list_domain_rows_page(
        &self,
        kind: &str,
        project_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<ProjectDomainRecord>, Option<String>)> {
        let table = Self::domain_table(kind)?;
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            format!("SELECT * FROM {table} WHERE owner_id = $owner AND project_id = $project");
        let mut bindings = vec![
            ("owner", value(self.owner_id.clone())),
            ("project", value(project_id.to_owned())),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows = self
            .engine
            .query_with::<ProjectDomainRecord>(&statement, bindings)
            .await
            .map_err(Self::storage)?;
        let next_cursor = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next_cursor))
    }
}

#[async_trait]
impl ProjectRepository for SurrealProjectRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        let record = ProjectRecord::from_row(project, &self.owner_id);
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        Ok(self.get_record(id).await?.map(ProjectRecord::into_row))
    }

    async fn upsert_project(&self, project: &ProjectRow) -> Result<()> {
        let record = ProjectRecord::from_row(project, &self.owner_id);
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let rows = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_project WHERE name = $name AND owner_id = $owner LIMIT 1;",
                vec![
                    ("name", value(name)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(ProjectRecord::into_row))
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let limit = limit.min(10_000) as i64;
        let rows = self.engine.query_with(
            "SELECT * FROM phoenix_project WHERE owner_id = $owner ORDER BY created_at ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(ProjectRecord::into_row).collect())
    }

    async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        let Some(mut record) = self.get_record(id).await? else {
            return Ok(false);
        };
        if let Some(value) = name {
            record.name = value.to_owned();
        }
        if let Some(value) = description {
            record.description = Some(value.to_owned());
        }
        if let Some(value) = constitution {
            record.constitution = value.to_owned();
        }
        if let Some(value) = phase {
            record.phase = value.to_owned();
        }
        if let Some(value) = state {
            record.state = value.to_owned();
        }
        record.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(true)
    }

    async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool> {
        let Some(mut record) = self.get_record(id).await? else {
            return Ok(false);
        };
        record.state = if archived { "archived" } else { "active" }.to_owned();
        record.archived_at = archived.then(|| chrono::Utc::now().to_rfc3339());
        record.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(true)
    }

    async fn remove_project(&self, id: &str) -> Result<bool> {
        let owner = self.owner_id.clone();
        let project = id.to_owned();
        let engine = self.engine.clone();
        engine
            .transaction_with_retry(move || {
                let owner = owner.clone();
                let project = project.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query(
                                "DELETE FROM phoenix_project WHERE record_id = $id AND owner_id = $owner RETURN BEFORE;",
                            )
                            .bind(("id", value(project.clone())))
                            .bind(("owner", value(owner.clone())))
                            .await
                            .map_err(|error| {
                                crate::SurrealError::Query(format!(
                                    "cannot delete project: {error}"
                                ))
                            })?
                            .check()
                            .map_err(|error| {
                                crate::SurrealError::Query(format!(
                                    "cannot delete project: {error}"
                                ))
                            })?;
                        let rows: Vec<ProjectRecord> = response.take(0).map_err(|error| {
                            crate::SurrealError::Record(format!(
                                "cannot decode removed project: {error}"
                            ))
                        })?;
                        if rows.is_empty() {
                            return Ok(false);
                        }
                        // The project row and every dependent row live in one
                        // transaction: a failed cascade rolls the project back
                        // instead of leaving a half-deleted aggregate behind.
                        for table in [
                            "phoenix_project_decision",
                            "phoenix_project_lock",
                            "phoenix_project_lock_request",
                            "phoenix_project_handoff",
                            "phoenix_project_conflict",
                            "phoenix_project_checkpoint",
                            "phoenix_project_claim",
                            "phoenix_project_evidence",
                            "phoenix_project_approval",
                            "phoenix_project_crew",
                            "phoenix_project_presence",
                            "phoenix_project_event",
                            "phoenix_project_goal",
                            "phoenix_project_trajectory",
                        ] {
                            let query = format!(
                                "DELETE FROM {table} WHERE owner_id = $owner AND project_id = $project;"
                            );
                            transaction
                                .query(&query)
                                .bind(("owner", value(owner.clone())))
                                .bind(("project", value(project.clone())))
                                .await
                                .map_err(|error| {
                                    crate::SurrealError::Query(format!(
                                        "cannot delete {table} rows: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    crate::SurrealError::Query(format!(
                                        "cannot delete {table} rows: {error}"
                                    ))
                                })?;
                        }
                        Ok(true)
                    })
                }
            })
            .await
            .map_err(Self::storage)
    }
    async fn list_domain_rows(
        &self,
        kind: &str,
        project_id: &str,
    ) -> Result<Vec<serde_json::Value>> {
        if self.get_record(project_id).await?.is_none() {
            return Ok(Vec::new());
        }
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .list_domain_rows_page(kind, project_id, cursor.as_deref(), 500)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut entries = rows
            .into_iter()
            .map(|row| {
                let mut value: serde_json::Value = serde_json::from_str(&row.payload)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if let Some(sequence) = row.sequence {
                    value["seq"] = serde_json::Value::Number(sequence.into());
                }
                Ok((row.sequence, value))
            })
            .collect::<Result<Vec<_>>>()?;
        if kind == "events" {
            entries.sort_by_key(|(sequence, _)| *sequence);
        } else {
            fn stamp(value: &serde_json::Value) -> &str {
                value
                    .get("created_at")
                    .or_else(|| value.get("joined_at"))
                    .or_else(|| value.get("last_seen_at"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
            }
            entries.sort_by(|a, b| stamp(&a.1).cmp(stamp(&b.1)));
        }
        Ok(entries.into_iter().map(|(_, value)| value).collect())
    }

    async fn put_domain_row(&self, kind: &str, mut row: serde_json::Value) -> Result<()> {
        let project_id = row
            .get("project_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if self.get_record(&project_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "project",
                id: project_id,
            });
        }
        let table = Self::domain_table(kind)?;
        let record_id = Self::domain_row_id_from_row(kind, &project_id, &row)?;
        row.as_object_mut().map(|obj| obj.remove("owner_id"));
        let record = ProjectDomainRecord {
            id: RecordId::new(table, record_id.as_str()),
            record_id: record_id.clone(),
            owner_id: self.owner_id.clone(),
            project_id,
            sequence: None,
            payload: serde_json::to_string(&row)
                .map_err(|e| PhoenixError::Storage(e.to_string()))?,
        };
        if kind == "events" {
            let engine = self.engine.clone();
            return engine
                .transaction(move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query(
                                "SELECT sequence FROM phoenix_project_event \
                                 WHERE owner_id = $owner AND project_id = $project \
                                   AND sequence != NONE \
                                 ORDER BY sequence DESC LIMIT 1;",
                            )
                            .bind(("owner", value(record.owner_id.clone())))
                            .bind(("project", value(record.project_id.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let previous: Vec<ProjectSequenceRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let sequence = previous
                            .first()
                            .map(|row| row.sequence.saturating_add(1))
                            .unwrap_or(1);
                        let record = ProjectDomainRecord {
                            sequence: Some(sequence),
                            ..record
                        };
                        transaction
                            .query("CREATE $id CONTENT $record;")
                            .bind(("id", value(record.id.clone())))
                            .bind(("record", value(record)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(())
                    })
                })
                .await
                .map_err(Self::storage);
        }
        let _: Option<ProjectDomainRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record.into_content(kind))
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn update_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
        patch: serde_json::Value,
    ) -> Result<bool> {
        let table = Self::domain_table(kind)?;
        if self.get_record(project_id).await?.is_none() {
            return Ok(false);
        }
        let record_id = Self::domain_row_id(kind, project_id, id);
        let query = format!(
            "SELECT * FROM {table} WHERE owner_id = $owner AND project_id = $project AND record_id = $id LIMIT 1;"
        );
        let Some(mut record) = self
            .engine
            .query_with::<ProjectDomainRecord>(
                &query,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("project", value(project_id)),
                    ("id", value(record_id)),
                ],
            )
            .await
            .map_err(Self::storage)?
            .into_iter()
            .next()
        else {
            return Ok(false);
        };
        let mut payload: serde_json::Value = serde_json::from_str(&record.payload)
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        if let (Some(dst), Some(src)) = (payload.as_object_mut(), patch.as_object()) {
            for (key, value) in src {
                dst.insert(key.clone(), value.clone());
            }
        }
        let now = chrono::Utc::now().to_rfc3339();
        match kind {
            "decisions" => payload["decided_at"] = serde_json::Value::String(now),
            "locks" => payload["released_at"] = serde_json::Value::String(now),
            "lock_requests" => payload["resolved_at"] = serde_json::Value::String(now),
            "handoffs" => payload["accepted_at"] = serde_json::Value::String(now),
            "conflicts" => {
                payload["state"] = serde_json::Value::String("resolved".into());
                payload["resolved_at"] = serde_json::Value::String(now);
            }
            "approvals" => {
                payload["state"] = serde_json::Value::String("resolved".into());
                payload["decided_at"] = serde_json::Value::String(now);
            }
            "goals" => {
                payload["updated_at"] = serde_json::Value::String(now.clone());
                if payload["state"] == "completed" {
                    payload["completed_at"] = serde_json::Value::String(now);
                }
            }
            _ => {}
        }
        record.payload =
            serde_json::to_string(&payload).map_err(|e| PhoenixError::Storage(e.to_string()))?;
        let record_id = record.id.clone();
        let _: Option<ProjectDomainRecord> = self
            .engine
            .db()
            .upsert(record_id)
            .content(record.into_content(kind))
            .await
            .map_err(Self::storage)?;
        Ok(true)
    }

    async fn remove_domain_row(&self, kind: &str, project_id: &str, id: &str) -> Result<bool> {
        if self.get_record(project_id).await?.is_none() {
            return Ok(false);
        }
        let table = Self::domain_table(kind)?;
        let id = Self::domain_row_id(kind, project_id, id);
        let query = format!(
            "DELETE FROM {table} WHERE owner_id = $owner AND project_id = $project AND record_id = $id RETURN BEFORE;"
        );
        let rows = self
            .engine
            .query_with::<ProjectDomainRecord>(
                &query,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("project", value(project_id)),
                    ("id", value(id)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The write path (`put_domain_row`) and the update/remove paths are
    /// addressed by the bare agent id. Prove they derive the same stored key
    /// for both agent-keyed families; a DB-level round trip needs the external
    /// SurrealDB service and is covered by the controller's integration gate.
    #[test]
    fn agent_keyed_put_update_and_remove_share_one_record_id() {
        let project_id = "project-1";
        let agent = "scout";
        for kind in ["crew", "presence"] {
            let row = serde_json::json!({ "project_id": project_id, "agent": agent });
            let put_id = SurrealProjectRepository::domain_row_id_from_row(kind, project_id, &row)
                .expect("agent-keyed row has a stable id");
            let update_id = SurrealProjectRepository::domain_row_id(kind, project_id, agent);
            let remove_id = SurrealProjectRepository::domain_row_id(kind, project_id, agent);
            assert_eq!(put_id, format!("{project_id}:{agent}"));
            assert_eq!(put_id, update_id, "{kind} update key diverges from put");
            assert_eq!(put_id, remove_id, "{kind} remove key diverges from put");
        }
        assert_eq!(
            SurrealProjectRepository::domain_row_id("decisions", project_id, "d1"),
            "d1"
        );
    }

    fn domain_record(sequence: Option<i64>) -> ProjectDomainRecord {
        ProjectDomainRecord {
            id: RecordId::new("phoenix_project_crew", "project-1:scout"),
            record_id: "project-1:scout".into(),
            owner_id: "owner-a".into(),
            project_id: "project-1".into(),
            sequence,
            payload: "{}".into(),
        }
    }

    /// The write content and the read type must agree for every family. The
    /// event-only `sequence` column is absent from the SCHEMAFULL crew and
    /// presence tables, so serializing it as NONE made every such write fail
    /// while the caller still answered success.
    #[test]
    fn non_event_write_content_omits_the_event_only_sequence_column() {
        use surrealdb::types::{SurrealValue, Value};

        for kind in ["crew", "presence", "decisions", "goals"] {
            let content = domain_record(None).into_content(kind);
            let Value::Object(map) = &content else {
                panic!("domain content is an object");
            };
            assert!(
                map.get("sequence").is_none(),
                "{kind} content must not carry the event-only sequence column"
            );
            let read_back = ProjectDomainRecord::from_value(content)
                .expect("the written content is what the read type parses");
            assert_eq!(read_back.record_id, "project-1:scout");
            assert_eq!(read_back.sequence, None);
            assert_eq!(read_back.payload, "{}");
        }

        // The event family keeps its sequence, because that table defines it.
        let content = domain_record(Some(7)).into_content("events");
        let read_back = ProjectDomainRecord::from_value(content)
            .expect("event content stays readable");
        assert_eq!(read_back.sequence, Some(7));
    }

    fn rollback_project(id: &str) -> ProjectRow {
        ProjectRow {
            id: id.to_owned(),
            name: format!("project {id}"),
            description: None,
            constitution: String::new(),
            phase: "active".into(),
            state: "active".into(),
            owner_id: Some("owner-a".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
            company_id: None,
            folder: None,
            presentation: None,
        }
    }

    /// Task 13: the cascade used to swallow every dependent-table error with
    /// `let _ =`, so a failed step left a half-deleted aggregate. Fail one late
    /// cascade step and prove the project and the rows deleted before it are
    /// rolled back together.
    #[tokio::test]
    async fn a_failed_step_rolls_back_the_whole_mutation() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealProjectRepository::new(engine.clone(), "owner-a");
        let project = rollback_project("project-rollback");
        repository.create_project(&project).await.unwrap();
        repository
            .put_domain_row(
                "decisions",
                serde_json::json!({"id": "decision-1", "project_id": project.id}),
            )
            .await
            .unwrap();
        repository
            .put_domain_row(
                "goals",
                serde_json::json!({"id": "goal-1", "project_id": project.id}),
            )
            .await
            .unwrap();

        // `phoenix_project_goal` is deleted after `phoenix_project_decision`
        // (and after the project row itself), so an untransactional cascade
        // would leave those earlier deletes committed.
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_cascade_failure \
                 ON TABLE phoenix_project_goal WHEN $event = 'DELETE' \
                 THEN { THROW 'injected cascade failure'; };",
            )
            .await
            .unwrap();

        let error = repository
            .remove_project(&project.id)
            .await
            .expect_err("the injected cascade failure must not be swallowed");
        assert!(
            error.to_string().contains("injected cascade failure"),
            "the dependent-table error is surfaced, not discarded: {error}"
        );
        assert!(
            repository.get_project(&project.id).await.unwrap().is_some(),
            "the project row is rolled back"
        );
        assert_eq!(
            repository
                .list_domain_rows("decisions", &project.id)
                .await
                .unwrap()
                .len(),
            1,
            "the decision deleted before the failing step is rolled back"
        );
        assert_eq!(
            repository
                .list_domain_rows("goals", &project.id)
                .await
                .unwrap()
                .len(),
            1
        );

        // The injected event stays defined for this isolated database; a second
        // project without dependent rows proves the normal cascade still works.
        let clean = rollback_project("project-clean");
        repository.create_project(&clean).await.unwrap();
        assert!(repository.remove_project(&clean.id).await.unwrap());
        assert!(repository.get_project(&clean.id).await.unwrap().is_none());
    }

    /// Task 13 step 4: two removals of the same project race; the transaction
    /// retry converges so exactly one reports the removal and the aggregate is
    /// gone afterwards.
    #[tokio::test]
    async fn concurrent_removals_of_one_project_converge_on_one_winner() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let first = SurrealProjectRepository::new(engine.clone(), "owner-a");
        let second = SurrealProjectRepository::new(engine, "owner-a");
        let project = rollback_project("project-race");
        first.create_project(&project).await.unwrap();

        let (first_result, second_result) = tokio::join!(
            first.remove_project(&project.id),
            second.remove_project(&project.id)
        );
        let winners = [first_result.unwrap(), second_result.unwrap()]
            .into_iter()
            .filter(|removed| *removed)
            .count();
        assert_eq!(winners, 1, "exactly one removal observes the project");
        assert!(first.get_project(&project.id).await.unwrap().is_none());
    }

    /// Task 10: domain-row reads used to be one unbounded SELECT. 120 rows at
    /// page size 50 must take exactly three bounded pages, every row once, and
    /// the public list keeps its created_at ordering after draining them.
    #[tokio::test]
    async fn domain_rows_are_paged_and_walk_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealProjectRepository::new(engine, "owner-a");
        let project = rollback_project("project-page");
        repository.create_project(&project).await.unwrap();
        for index in 0..120 {
            repository
                .put_domain_row(
                    "decisions",
                    serde_json::json!({
                        "id": format!("decision-{index:03}"),
                        "project_id": project.id,
                        "created_at": format!("2026-01-01T00:00:{:02}Z", index % 60),
                    }),
                )
                .await
                .unwrap();
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = repository
                .list_domain_rows_page("decisions", &project.id, cursor.as_deref(), 50)
                .await
                .unwrap();
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 rows at 50 per page is exactly three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no row is returned by two pages");

        let values = repository
            .list_domain_rows("decisions", &project.id)
            .await
            .unwrap();
        assert_eq!(
            values.len(),
            120,
            "the draining list still returns every row"
        );
        let stamps: Vec<&str> = values
            .iter()
            .filter_map(|value| value.get("created_at").and_then(|stamp| stamp.as_str()))
            .collect();
        let mut sorted = stamps.clone();
        sorted.sort();
        assert_eq!(stamps, sorted, "the public created_at order is preserved");
    }
}
