//! SurrealDB Repository Implementation for Phoenix Superagent.

use chrono::Utc;
use phoenix_storage_surrealdb::SurrealEngine;
use serde_json::Value;
use std::sync::Arc;

use crate::domain::{
    model::{Assignment, AssignmentReport, OutboxItem, Source, Thread, Ticket, Trigger},
    policy::Policy,
    stage::TicketStage,
};

pub type SuperagentResult<T> = Result<T, String>;

fn parse_rows<T: serde::de::DeserializeOwned>(
    values: Vec<surrealdb::types::Value>,
) -> SuperagentResult<Vec<T>> {
    let mut results = Vec::with_capacity(values.len());
    for val in values {
        // The SDK's total `Value -> JSON` conversion: record ids and datetimes
        // become plain strings. (`serde_json::to_value(&val)` would instead
        // produce the SDK's internally-tagged enum shape, which no domain
        // struct deserializes from.)
        let mut json_val = val.into_json_value();
        // Record ids decode as `table:key`; the domain structs carry the bare
        // key. Table names never contain `:`, so stripping up to the first
        // colon restores the key the writer used (keys may themselves contain
        // colons, e.g. `issue:42`).
        if let Some(id) = json_val.get_mut("id") {
            if let serde_json::Value::String(id) = id {
                if let Some(pos) = id.find(':') {
                    let mut key = id[pos + 1..].to_string();
                    // The SDK renders escaped record keys wrapped in
                    // backticks (hyphenated UUID keys and keys containing
                    // `:` both come back as `table:`key``); the writers used
                    // the bare key, so unwrap it. (`⟨...⟩` is the other
                    // SurrealDB escaping form — handled the same way.)
                    for (open, close) in [('`', '`'), ('\u{27E8}', '\u{27E9}')] {
                        if key.starts_with(open) && key.ends_with(close) && key.len() >= 2 {
                            key = key[1..key.len() - 1].to_string();
                        }
                    }
                    *id = key;
                }
            }
        }
        let item: T = serde_json::from_value(json_val).map_err(|e| e.to_string())?;
        results.push(item);
    }
    Ok(results)
}

#[derive(Clone)]
pub struct SuperagentRepository {
    engine: Arc<SurrealEngine>,
}

impl SuperagentRepository {
    pub fn new(engine: Arc<SurrealEngine>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    /// Initializes tables and indexes idempotently.
    pub async fn initialize_schema(&self) -> SuperagentResult<()> {
        self.engine
            .execute(super::schema::SUPERAGENT_SURREAL_SCHEMA)
            .await
            .map_err(|e| format!("failed to initialize superagent schema: {e}"))
    }

    // ------------------------------------------------------------------------
    // Sources
    // ------------------------------------------------------------------------

    pub async fn upsert_source(&self, source: &Source) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_source:`{}` CONTENT {}",
            source.id,
            serde_json::to_string(source).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to upsert source: {e}"))
    }

    pub async fn get_source(&self, id: &str) -> SuperagentResult<Option<Source>> {
        let stmt = format!("SELECT * FROM superagent_source:`{}` LIMIT 1;", id);
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let sources: Vec<Source> = parse_rows(rows)?;
        Ok(sources.into_iter().next())
    }

    pub async fn list_sources(&self) -> SuperagentResult<Vec<Source>> {
        let stmt = "SELECT * FROM superagent_source ORDER BY name ASC;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Threads
    // ------------------------------------------------------------------------

    pub async fn get_or_create_thread(
        &self,
        source_id: &str,
        external_id: &str,
        title: Option<String>,
    ) -> SuperagentResult<Thread> {
        let check_stmt = format!(
            "SELECT * FROM superagent_thread WHERE source_id = '{}' AND external_id = '{}' LIMIT 1;",
            source_id, external_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&check_stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let existing: Vec<Thread> = parse_rows(rows)?;
        if let Some(th) = existing.into_iter().next() {
            return Ok(th);
        }

        let new_id = uuid::Uuid::new_v4().to_string();
        let thread = Thread {
            id: new_id.clone(),
            source_id: source_id.to_string(),
            external_id: external_id.to_string(),
            title,
            eval_in_progress: false,
            last_trigger_at: Utc::now(),
        };

        let insert_stmt = format!(
            "UPSERT superagent_thread:`{}` CONTENT {};",
            new_id,
            serde_json::to_string(&thread).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&insert_stmt)
            .await
            .map_err(|e| e.to_string())?;
        Ok(thread)
    }

    pub async fn update_thread_eval_flag(
        &self,
        thread_id: &str,
        eval_in_progress: bool,
    ) -> SuperagentResult<()> {
        // `last_trigger_at` is an RFC 3339 string column (the JSON writers
        // cannot produce SurrealDB datetimes), and SurrealDB only coerces a
        // `time::now()` datetime into a string column on CREATE — an UPDATE
        // of an existing row rejects it — so the timestamp is rendered here.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_thread:`{}` SET eval_in_progress = {}, last_trigger_at = '{}';",
            thread_id, eval_in_progress, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Triggers
    // ------------------------------------------------------------------------

    pub async fn insert_trigger(&self, trigger: &Trigger) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_trigger:`{}` CONTENT {};",
            trigger.id,
            serde_json::to_string(trigger).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn trigger_exists(
        &self,
        thread_id: &str,
        external_event_id: &str,
    ) -> SuperagentResult<bool> {
        let stmt = format!(
            "SELECT count() FROM superagent_trigger WHERE thread_id = '{}' AND external_event_id = '{}' GROUP ALL;",
            thread_id, external_event_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).unwrap_or_default();
        #[derive(serde::Deserialize)]
        struct CountRow {
            count: usize,
        }
        let parsed: Vec<CountRow> = parse_rows(rows).unwrap_or_default();
        Ok(parsed.first().map(|r| r.count > 0).unwrap_or(false))
    }

    // ------------------------------------------------------------------------
    // Subscriptions
    // ------------------------------------------------------------------------

    pub async fn add_subscription(
        &self,
        ticket_id: &str,
        thread_id: &str,
        context_only: bool,
    ) -> SuperagentResult<()> {
        let sub_id = format!("{}_{}", ticket_id, thread_id);
        let stmt = format!(
            "UPSERT superagent_subscription:`{}` CONTENT {{ ticket_id: '{}', thread_id: '{}', context_only: {}, created_at: time::now() }};",
            sub_id, ticket_id, thread_id, context_only
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_subscribed_tickets_for_thread(
        &self,
        thread_id: &str,
    ) -> SuperagentResult<Vec<String>> {
        let stmt = format!(
            "SELECT ticket_id FROM superagent_subscription WHERE thread_id = '{}';",
            thread_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        #[derive(serde::Deserialize)]
        struct SubRow {
            ticket_id: String,
        }
        let parsed: Vec<SubRow> = parse_rows(rows).map_err(|e| e.to_string())?;
        Ok(parsed.into_iter().map(|r| r.ticket_id).collect())
    }

    // ------------------------------------------------------------------------
    // Tickets
    // ------------------------------------------------------------------------

    pub async fn create_ticket(&self, ticket: &Ticket) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_ticket:`{}` CONTENT {};",
            ticket.id,
            serde_json::to_string(ticket).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_ticket(&self, id: &str) -> SuperagentResult<Option<Ticket>> {
        let stmt = format!("SELECT * FROM superagent_ticket:`{}` LIMIT 1;", id);
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let tickets: Vec<Ticket> = parse_rows(rows)?;
        Ok(tickets.into_iter().next())
    }

    pub async fn get_ticket_by_slug(&self, slug: &str) -> SuperagentResult<Option<Ticket>> {
        let stmt = format!(
            "SELECT * FROM superagent_ticket WHERE short_slug = '{}' LIMIT 1;",
            slug
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let tickets: Vec<Ticket> = parse_rows(rows)?;
        Ok(tickets.into_iter().next())
    }

    pub async fn update_ticket_stage(
        &self,
        ticket_id: &str,
        stage: TicketStage,
    ) -> SuperagentResult<()> {
        let stage_str = serde_json::to_string(&stage).unwrap_or_else(|_| "\"queued\"".into());
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET stage = {}, updated_at = '{}';",
            ticket_id, stage_str, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn update_ticket_report(
        &self,
        ticket_id: &str,
        report: AssignmentReport,
    ) -> SuperagentResult<()> {
        let report_json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET latest_report = {}, updated_at = '{}';",
            ticket_id, report_json, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn end_ticket(&self, ticket_id: &str, reason: &str) -> SuperagentResult<()> {
        // `ended_at`/`updated_at` are RFC 3339 string columns; datetimes are
        // only coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET ended_at = '{}', end_reason = '{}', updated_at = '{}';",
            ticket_id,
            now,
            reason.replace('\'', "''"),
            now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn list_open_tickets(&self) -> SuperagentResult<Vec<Ticket>> {
        let stmt =
            "SELECT * FROM superagent_ticket WHERE ended_at IS NONE ORDER BY created_at DESC;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Assignments
    // ------------------------------------------------------------------------

    pub async fn create_assignment(&self, assignment: &Assignment) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_assignment:`{}` CONTENT {};",
            assignment.id,
            serde_json::to_string(assignment).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_active_assignment_for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<Assignment>> {
        let stmt = format!(
            "SELECT * FROM superagent_assignment WHERE ticket_id = '{}' AND status != 'ended' LIMIT 1;",
            ticket_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let assignments: Vec<Assignment> = parse_rows(rows)?;
        Ok(assignments.into_iter().next())
    }

    pub async fn end_assignment(
        &self,
        assignment_id: &str,
        report: Option<AssignmentReport>,
    ) -> SuperagentResult<()> {
        let report_clause = if let Some(rep) = report {
            format!(
                ", latest_report = {}",
                serde_json::to_string(&rep).unwrap_or_default()
            )
        } else {
            String::new()
        };

        // `completed_at` is an RFC 3339 string column; datetimes are only
        // coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_assignment:`{}` SET status = 'ended', completed_at = '{}' {};",
            assignment_id, now, report_clause
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Outbox
    // ------------------------------------------------------------------------

    pub async fn enqueue_outbox(&self, item: &OutboxItem) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_outbox:`{}` CONTENT {};",
            item.id,
            serde_json::to_string(item).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn fetch_due_outbox(&self, limit: usize) -> SuperagentResult<Vec<OutboxItem>> {
        // `next_attempt_at` is stored as an RFC 3339 string (the writer sends
        // chrono JSON), so it is cast back to a datetime for the due
        // comparison. Receipt rows (which always set `status`) are not legacy
        // outbox items and are excluded so the decode below stays total.
        let stmt = format!(
            "SELECT * FROM superagent_outbox WHERE delivered_at IS NONE AND status IS NONE \
             AND <datetime>next_attempt_at <= time::now() LIMIT {};",
            limit
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    pub async fn mark_outbox_delivered(
        &self,
        id: &str,
        receipt: Option<Value>,
    ) -> SuperagentResult<()> {
        let receipt_clause = if let Some(r) = receipt {
            format!(
                ", receipt = {}",
                serde_json::to_string(&r).unwrap_or_default()
            )
        } else {
            String::new()
        };
        // `delivered_at` is an RFC 3339 string column; datetimes are only
        // coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_outbox:`{}` SET delivered_at = '{}' {};",
            id, now, receipt_clause
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn mark_outbox_failure(
        &self,
        id: &str,
        attempts: u32,
        next_attempt_seconds: u64,
        error: &str,
    ) -> SuperagentResult<()> {
        // `next_attempt_at` is an RFC 3339 string column; the backoff delay
        // is computed here instead of `time::now() + Ns` (datetimes are only
        // coerced into string columns on CREATE, not on UPDATE).
        let next_attempt = (Utc::now() + chrono::Duration::seconds(next_attempt_seconds as i64))
            .to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_outbox:`{}` SET attempts = {}, next_attempt_at = '{}', last_error = '{}';",
            id,
            attempts,
            next_attempt,
            error.replace('\'', "''")
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Policy
    // ------------------------------------------------------------------------

    pub async fn get_active_policy(&self) -> SuperagentResult<Option<Policy>> {
        let stmt = "SELECT * FROM superagent_policy WHERE is_active = true ORDER BY created_at DESC LIMIT 1;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let policies: Vec<Policy> = parse_rows(rows)?;
        Ok(policies.into_iter().next())
    }

    pub async fn save_policy(&self, policy: &Policy) -> SuperagentResult<()> {
        let deactivate_stmt = "UPDATE superagent_policy SET is_active = false;";
        let _ = self.engine.execute(deactivate_stmt).await;

        let insert_stmt = format!(
            "CREATE superagent_policy CONTENT {};",
            serde_json::to_string(policy).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&insert_stmt)
            .await
            .map_err(|e| e.to_string())
    }
}
