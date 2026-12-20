// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use phoenix_core::PhoenixError;
use sha2::Digest;

// Channel compatibility rows live in the owner-scoped capability ledger. These
// names are deliberately different from the parity REST ledger collections
// (`channel_runtime`, `channel_connection`, `channel_binding_state`), which
// record provider credentials and binding-code handshakes rather than chat
// bindings, message history and delivery attempts.
const CHANNEL_BINDINGS_COLLECTION: &str = "channel_bindings";
const CHANNEL_MESSAGES_COLLECTION: &str = "channel_messages";
const CHANNEL_OUTBOX_COLLECTION: &str = "channel_outbox";

// `CapabilityLedger::list` clamps every scan to MAX_LIST_LIMIT (500) rows.
const CHANNEL_LEDGER_SCAN_LIMIT: usize = 500;

// Ledger record ids must be stable, ASCII-safe and bounded in length. A
// length-prefixed SHA-256 over the business key gives an injective-enough id
// for arbitrary channel/chat identifiers without embedding them verbatim.
fn channel_ledger_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    format!("{prefix}-{}", hex::encode(hasher.finalize()))
}

fn channel_now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn channel_body_string(body: &serde_json::Value, key: &str) -> String {
    body.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn channel_body_optional_string(body: &serde_json::Value, key: &str) -> Option<String> {
    body.get(key)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn channel_body_bool(body: &serde_json::Value, key: &str, default: bool) -> bool {
    body.get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default)
}

fn channel_body_i64(body: &serde_json::Value, key: &str) -> i64 {
    body.get(key)
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
}

fn binding_from_body(body: &serde_json::Value) -> crate::channels::ChannelBinding {
    crate::channels::ChannelBinding {
        channel: channel_body_string(body, "channel"),
        chat_id: channel_body_string(body, "chat_id"),
        thread_id: channel_body_string(body, "thread_id"),
        principal_id: channel_body_optional_string(body, "principal_id"),
        owner_id: channel_body_optional_string(body, "owner_id"),
        label: channel_body_optional_string(body, "label"),
        active: channel_body_bool(body, "active", true),
        created_at: channel_body_string(body, "created_at"),
        updated_at: channel_body_string(body, "updated_at"),
    }
}

fn message_from_body(body: &serde_json::Value) -> crate::channels::ChannelMessage {
    crate::channels::ChannelMessage {
        id: channel_body_string(body, "id"),
        channel: channel_body_string(body, "channel"),
        chat_id: channel_body_string(body, "chat_id"),
        direction: channel_body_string(body, "direction"),
        thread_id: channel_body_optional_string(body, "thread_id"),
        run_id: channel_body_optional_string(body, "run_id"),
        message_id: channel_body_optional_string(body, "message_id"),
        body: channel_body_optional_string(body, "body"),
        media_kind: channel_body_optional_string(body, "media_kind"),
        media_ref: channel_body_optional_string(body, "media_ref"),
        status: channel_body_string(body, "status"),
        error: channel_body_optional_string(body, "error"),
        idempotency_key: channel_body_optional_string(body, "idempotency_key"),
        created_at: channel_body_string(body, "created_at"),
        sent_at: channel_body_optional_string(body, "sent_at"),
    }
}

fn outbox_from_body(body: &serde_json::Value) -> crate::channels::OutboxEntry {
    crate::channels::OutboxEntry {
        id: channel_body_string(body, "id"),
        channel: channel_body_string(body, "channel"),
        chat_id: channel_body_string(body, "chat_id"),
        payload: channel_body_string(body, "payload"),
        attempts: channel_body_i64(body, "attempts"),
        next_attempt_at: channel_body_optional_string(body, "next_attempt_at"),
        status: channel_body_string(body, "status"),
        error: channel_body_optional_string(body, "error"),
        idempotency_key: channel_body_optional_string(body, "idempotency_key"),
        created_at: channel_body_string(body, "created_at"),
        updated_at: channel_body_string(body, "updated_at"),
    }
}

fn delivery_is_due(entry: &crate::channels::OutboxEntry, now: i64) -> bool {
    if !matches!(entry.status.as_str(), "pending" | "queued" | "retry") {
        return false;
    }
    match entry.next_attempt_at.as_deref() {
        None => true,
        Some(raw) => chrono::DateTime::parse_from_rfc3339(raw)
            .map(|at| at.timestamp() <= now)
            .unwrap_or(true),
    }
}

/// One channel message to record in the owner-scoped channel ledger.
#[derive(Debug, Clone)]
pub struct ChannelMessageDraft<'a> {
    pub channel: &'a str,
    pub chat_id: &'a str,
    pub direction: &'a str,
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<&'a str>,
    pub message_id: Option<&'a str>,
    pub body: Option<&'a str>,
    pub media_kind: Option<&'a str>,
    pub media_ref: Option<&'a str>,
    pub idempotency_key: Option<&'a str>,
}

impl Store {
    pub async fn append_audit_event(
        &self,
        event: &phoenix_core::AuditEvent,
    ) -> phoenix_core::Result<i64> {
        self.repositories.audit.append(&self.owner_id, event).await
    }

    // S-07: the store is scoped to one owner, so every audit read must pass
    // that owner to the typed repository. An unscoped read can jump the global
    // seq cursor into another tenant's rows.
    pub async fn list_audit_events(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories
            .audit
            .list_after_for_owner(&self.owner_id, after, limit, kind)
            .await
    }

    pub async fn list_recent_audit_events(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories
            .audit
            .list_recent_for_owner(&self.owner_id, limit)
            .await
    }

    pub async fn latest_audit_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories
            .audit
            .latest_cursor_for_owner(&self.owner_id)
            .await
    }

    pub async fn get_audit_event(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::audit::AuditRow>> {
        self.repositories
            .audit
            .get_for_owner(&self.owner_id, id)
            .await
    }

    /// Owner-scoped audit reads. Prefer these in multi-owner deployments.
    pub async fn list_audit_events_for_owner(
        &self,
        owner_id: &str,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories
            .audit
            .list_after_for_owner(owner_id, after, limit, kind)
            .await
    }

    pub async fn list_recent_audit_events_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories
            .audit
            .list_recent_for_owner(owner_id, limit)
            .await
    }

    pub async fn latest_audit_cursor_for_owner(&self, owner_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .audit
            .latest_cursor_for_owner(owner_id)
            .await
    }

    pub async fn get_audit_event_for_owner(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::audit::AuditRow>> {
        self.repositories.audit.get_for_owner(owner_id, id).await
    }

    pub async fn post_board_message(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        task_id: Option<phoenix_core::TaskId>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> phoenix_core::Result<crate::board::BoardMessage> {
        self.repositories
            .board
            .post_board_message(
                thread_id.as_ref().map(|id| id.to_string()).as_deref(),
                task_id.as_ref().map(|id| id.to_string()).as_deref(),
                topic,
                from_agent,
                content,
            )
            .await
    }

    pub async fn list_board_messages(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        task_id: Option<phoenix_core::TaskId>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::board::BoardMessage>> {
        self.repositories
            .board
            .list_board_messages(
                thread_id.as_ref().map(|id| id.to_string()).as_deref(),
                task_id.as_ref().map(|id| id.to_string()).as_deref(),
                limit,
            )
            .await
    }

    pub async fn mark_board_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.board.mark_board_message_read(id).await
    }

    pub async fn get_capability_profile(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityProfileRow>> {
        self.repositories.capabilities.get_profile(bot_name).await
    }

    pub async fn set_capability_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .set_profile(bot_name, capabilities, calibration)
            .await
    }

    pub async fn upsert_capability_record(
        &self,
        record: &crate::capability::CapabilityRecordRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.capabilities.upsert_record(record).await
    }

    pub async fn list_capability_records(
        &self,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityRecordRow>> {
        self.repositories.capabilities.list_records(bot_name).await
    }

    pub async fn insert_capability_composition(
        &self,
        composition: &crate::capability::CapabilityCompositionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .insert_composition(composition)
            .await
    }

    pub async fn list_capability_compositions(
        &self,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.list_compositions().await
    }

    pub async fn get_capability_composition(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.get_composition(name).await
    }

    pub async fn bind_channel(
        &self,
        channel: &str,
        chat_id: &str,
        thread_id: phoenix_core::ThreadId,
        principal_id: Option<&str>,
        _owner_id: Option<&str>,
        label: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::ChannelBinding> {
        self.repositories
            .conversations
            .get_thread(thread_id)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            })?;
        let ledger = &self.repositories.capability_ledger;
        let id = channel_ledger_id("chanbind", &[channel, chat_id]);
        let now = channel_now();
        let existing = ledger.get(CHANNEL_BINDINGS_COLLECTION, &id).await?;
        if let Some(record) = existing.as_ref() {
            let prior = binding_from_body(&record.body);
            if prior.channel != channel || prior.chat_id != chat_id {
                return Err(PhoenixError::Invalid(format!(
                    "channel binding key collides for `{channel}` / `{chat_id}`"
                )));
            }
        }
        let created_at = existing
            .as_ref()
            .and_then(|record| channel_body_optional_string(&record.body, "created_at"))
            .unwrap_or_else(|| now.clone());
        let owner = self.owner_id.clone();
        let body = serde_json::json!({
            "channel": channel,
            "chat_id": chat_id,
            "thread_id": thread_id,
            "principal_id": principal_id,
            "owner_id": owner,
            "label": label,
            "active": true,
            "created_at": created_at,
            "updated_at": now,
        });
        let version = existing.as_ref().map(|record| record.version);
        let record = ledger
            .put(CHANNEL_BINDINGS_COLLECTION, &id, "active", body, version)
            .await?;
        Ok(binding_from_body(&record.body))
    }

    pub async fn channel_binding(
        &self,
        channel: &str,
        chat_id: &str,
    ) -> phoenix_core::Result<Option<crate::channels::ChannelBinding>> {
        let id = channel_ledger_id("chanbind", &[channel, chat_id]);
        let Some(record) = self
            .repositories
            .capability_ledger
            .get(CHANNEL_BINDINGS_COLLECTION, &id)
            .await?
        else {
            return Ok(None);
        };
        let binding = binding_from_body(&record.body);
        if binding.channel != channel || binding.chat_id != chat_id {
            return Ok(None);
        }
        Ok(Some(binding))
    }

    pub async fn list_channel_bindings(
        &self,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelBinding>> {
        let records = self
            .repositories
            .capability_ledger
            .list(CHANNEL_BINDINGS_COLLECTION, None, CHANNEL_LEDGER_SCAN_LIMIT)
            .await?;
        let mut bindings: Vec<crate::channels::ChannelBinding> = records
            .into_iter()
            .map(|record| binding_from_body(&record.body))
            .collect();
        bindings.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        Ok(bindings)
    }

    pub async fn unbind_channel(&self, channel: &str, chat_id: &str) -> phoenix_core::Result<bool> {
        let ledger = &self.repositories.capability_ledger;
        let id = channel_ledger_id("chanbind", &[channel, chat_id]);
        let Some(record) = ledger.get(CHANNEL_BINDINGS_COLLECTION, &id).await? else {
            return Ok(false);
        };
        let binding = binding_from_body(&record.body);
        if binding.channel != channel || binding.chat_id != chat_id {
            return Ok(false);
        }
        ledger.delete(CHANNEL_BINDINGS_COLLECTION, &id).await
    }

    pub async fn record_channel_message(
        &self,
        draft: ChannelMessageDraft<'_>,
    ) -> phoenix_core::Result<crate::channels::ChannelMessage> {
        let ChannelMessageDraft {
            channel,
            chat_id,
            direction,
            thread_id,
            run_id,
            message_id,
            body,
            media_kind,
            media_ref,
            idempotency_key,
        } = draft;
        let ledger = &self.repositories.capability_ledger;
        let id = match idempotency_key {
            Some(key) if !key.trim().is_empty() => {
                channel_ledger_id("chanmsg", &[channel, chat_id, key])
            }
            _ => channel_ledger_id(
                "chanmsg",
                &[channel, chat_id, uuid::Uuid::new_v4().to_string().as_str()],
            ),
        };
        if let Some(existing) = ledger.get(CHANNEL_MESSAGES_COLLECTION, &id).await? {
            let row = message_from_body(&existing.body);
            if row.channel == channel && row.chat_id == chat_id {
                return Ok(row);
            }
        }
        let now = channel_now();
        let body = serde_json::json!({
            "id": id,
            "channel": channel,
            "chat_id": chat_id,
            "direction": direction,
            "thread_id": thread_id.map(|id| id.to_string()),
            "run_id": run_id,
            "message_id": message_id,
            "body": body,
            "media_kind": media_kind,
            "media_ref": media_ref,
            "status": "recorded",
            "error": serde_json::Value::Null,
            "idempotency_key": idempotency_key,
            "created_at": now,
            "sent_at": serde_json::Value::Null,
        });
        let state = if direction.trim().is_empty() {
            "recorded"
        } else {
            direction
        };
        let record = ledger
            .put(CHANNEL_MESSAGES_COLLECTION, &id, state, body, None)
            .await?;
        Ok(message_from_body(&record.body))
    }

    pub async fn mark_channel_message_sent(&self, id: &str) -> phoenix_core::Result<bool> {
        let ledger = &self.repositories.capability_ledger;
        let Some(existing) = ledger.get(CHANNEL_MESSAGES_COLLECTION, id).await? else {
            return Ok(false);
        };
        let now = channel_now();
        let mut body = existing.body;
        body["status"] = serde_json::json!("sent");
        body["sent_at"] = serde_json::json!(now);
        body["error"] = serde_json::Value::Null;
        body["updated_at"] = serde_json::json!(now);
        ledger
            .put(
                CHANNEL_MESSAGES_COLLECTION,
                id,
                "sent",
                body,
                Some(existing.version),
            )
            .await?;
        Ok(true)
    }

    pub async fn mark_channel_message_failed(
        &self,
        id: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        let ledger = &self.repositories.capability_ledger;
        let Some(existing) = ledger.get(CHANNEL_MESSAGES_COLLECTION, id).await? else {
            return Ok(false);
        };
        let now = channel_now();
        let mut body = existing.body;
        body["status"] = serde_json::json!("failed");
        body["error"] = serde_json::json!(error);
        body["updated_at"] = serde_json::json!(now);
        ledger
            .put(
                CHANNEL_MESSAGES_COLLECTION,
                id,
                "failed",
                body,
                Some(existing.version),
            )
            .await?;
        Ok(true)
    }

    pub async fn list_channel_messages(
        &self,
        channel: &str,
        chat_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelMessage>> {
        let records = self
            .repositories
            .capability_ledger
            .list(CHANNEL_MESSAGES_COLLECTION, None, CHANNEL_LEDGER_SCAN_LIMIT)
            .await?;
        let mut messages: Vec<crate::channels::ChannelMessage> = records
            .into_iter()
            .map(|record| message_from_body(&record.body))
            .filter(|message| message.channel == channel && message.chat_id == chat_id)
            .collect();
        messages.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        messages.truncate(limit);
        Ok(messages)
    }

    pub async fn due_deliveries(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::OutboxEntry>> {
        let records = self
            .repositories
            .capability_ledger
            .list(CHANNEL_OUTBOX_COLLECTION, None, CHANNEL_LEDGER_SCAN_LIMIT)
            .await?;
        let now = chrono::Utc::now().timestamp();
        let mut entries: Vec<crate::channels::OutboxEntry> = records
            .into_iter()
            .map(|record| outbox_from_body(&record.body))
            .filter(|entry| delivery_is_due(entry, now))
            .collect();
        entries.sort_by(|left, right| {
            left.next_attempt_at
                .cmp(&right.next_attempt_at)
                .then_with(|| left.created_at.cmp(&right.created_at))
        });
        entries.truncate(limit);
        Ok(entries)
    }

    pub async fn finish_delivery(
        &self,
        id: &str,
        success: bool,
        error: Option<&str>,
        retry_in_secs: Option<i64>,
    ) -> phoenix_core::Result<()> {
        let ledger = &self.repositories.capability_ledger;
        let Some(existing) = ledger.get(CHANNEL_OUTBOX_COLLECTION, id).await? else {
            return Err(PhoenixError::NotFound {
                entity: "channel delivery",
                id: id.to_owned(),
            });
        };
        let now = channel_now();
        let attempts = channel_body_i64(&existing.body, "attempts").saturating_add(1);
        let mut body = existing.body;
        if success {
            body["status"] = serde_json::json!("sent");
            body["error"] = serde_json::Value::Null;
            body["next_attempt_at"] = serde_json::Value::Null;
            body["sent_at"] = serde_json::json!(now);
        } else {
            body["error"] = serde_json::json!(error);
            match retry_in_secs {
                Some(secs) if secs > 0 => {
                    body["status"] = serde_json::json!("retry");
                    body["next_attempt_at"] = serde_json::json!((chrono::Utc::now()
                        + chrono::Duration::seconds(secs))
                    .to_rfc3339());
                }
                _ => {
                    body["status"] = serde_json::json!("failed");
                    body["next_attempt_at"] = serde_json::Value::Null;
                }
            }
        }
        body["attempts"] = serde_json::json!(attempts);
        body["updated_at"] = serde_json::json!(now);
        let state = channel_body_string(&body, "status");
        ledger
            .put(
                CHANNEL_OUTBOX_COLLECTION,
                id,
                &state,
                body,
                Some(existing.version),
            )
            .await?;
        Ok(())
    }

    pub async fn create_company(
        &self,
        name: &str,
        charter: &str,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::companies::CompanyRow> {
        let owner = owner_id.unwrap_or(&self.owner_id);
        let id = format!(
            "co-{}",
            &uuid::Uuid::new_v4().to_string().replace('-', "")[..12]
        );
        let now = chrono::Utc::now().to_rfc3339();
        let doc = crate::company_os::CompanyDoc::from_legacy_row(
            &id, owner, name, charter, "active", &now,
        );
        self.repositories.company_os.save_company_doc(&doc).await?;
        Ok(crate::companies::CompanyRow {
            id: doc.company_id.clone(),
            name: doc.name.clone(),
            slug: doc.company_id.clone(),
            charter: serde_json::to_string(&doc.charter).unwrap_or_default(),
            state: doc.state,
            owner_id: Some(doc.owner_id),
            created_at: now.clone(),
            updated_at: Some(now),
            archived_at: None,
        })
    }

    pub async fn company_by_slug(
        &self,
        slug: &str,
    ) -> phoenix_core::Result<Option<crate::companies::CompanyRow>> {
        let companies = self.list_companies(100).await?;
        Ok(companies
            .into_iter()
            .find(|c| c.slug == slug || c.id == slug))
    }

    pub async fn list_companies(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyRow>> {
        let ids = self
            .repositories
            .company_os
            .list_company_ids(&self.owner_id)
            .await
            .unwrap_or_default();
        let mut rows = Vec::new();
        for id in ids.into_iter().take(limit) {
            if let Ok(Some(doc)) = self
                .repositories
                .company_os
                .get_company_doc(&self.owner_id, &id)
                .await
            {
                rows.push(crate::companies::CompanyRow {
                    id: doc.company_id.clone(),
                    name: doc.name.clone(),
                    slug: doc.company_id.clone(),
                    charter: serde_json::to_string(&doc.charter).unwrap_or_default(),
                    state: doc.state,
                    owner_id: Some(doc.owner_id),
                    created_at: chrono::DateTime::from_timestamp(doc.created_at as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                    updated_at: Some(
                        chrono::DateTime::from_timestamp(doc.updated_at as i64, 0)
                            .map(|dt| dt.to_rfc3339())
                            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                    ),
                    archived_at: None,
                });
            }
        }
        Ok(rows)
    }

    /// Atomically read, mutate, and persist one company document.
    ///
    /// The mutation is a payload compare-and-swap in the Company OS
    /// repository and is re-applied when a concurrent writer wins, so `apply`
    /// must be a pure function of the document it is given: it may run more
    /// than once.
    pub async fn mutate_company_doc<T, F>(
        &self,
        owner_id: &str,
        company_id: &str,
        apply: F,
    ) -> phoenix_core::Result<(crate::company_os::CompanyDoc, T)>
    where
        F: FnMut(&mut crate::company_os::CompanyDoc) -> phoenix_core::Result<T>,
    {
        crate::SurrealCompanyOsRepository::new(self.repositories.engine.clone())
            .mutate_company_doc(owner_id, company_id, apply)
            .await
    }

    pub async fn hire_employee(
        &self,
        company_id: &str,
        bot_id: &str,
        department_id: Option<&str>,
        role: &str,
    ) -> phoenix_core::Result<crate::companies::CompanyEmployeeRow> {
        let employment = crate::company_os::Employment {
            employment_id: format!("{company_id}:{bot_id}"),
            agent_handle: bot_id.to_string(),
            employment_type: "full_time".to_string(),
            status: "active".to_string(),
            role_id: Some(role.to_string()),
            unit_id: department_id.map(str::to_string),
            reports_to_handle: None,
            hired_at: crate::company_os::now_ts(),
            backup_agent_handle: None,
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: None,
            performance_basis: "unmeasured".to_string(),
            notes: String::new(),
        };
        // A hire races other hires and the company loop: the compare-and-swap
        // mutation retries instead of overwriting, and its error is propagated
        // so an employee is never reported active unless it was stored.
        let (document, ()) = self
            .mutate_company_doc(&self.owner_id, company_id, |doc| {
                doc.employments
                    .retain(|existing| existing.agent_handle != bot_id);
                doc.employments.push(employment.clone());
                Ok(())
            })
            .await?;
        let stored = document.employment(bot_id).ok_or_else(|| {
            PhoenixError::Storage(format!(
                "the hire of '{bot_id}' is missing from the stored company document"
            ))
        })?;
        Ok(crate::companies::CompanyEmployeeRow {
            id: stored.employment_id.clone(),
            company_id: document.company_id.clone(),
            bot_id: stored.agent_handle.clone(),
            department_id: stored.unit_id.clone(),
            role: stored
                .role_id
                .clone()
                .unwrap_or_else(|| "specialist".to_string()),
            state: stored.status.clone(),
            hired_at: chrono::DateTime::from_timestamp(stored.hired_at as i64, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        })
    }

    pub async fn list_employees(
        &self,
        company_id: &str,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyEmployeeRow>> {
        if let Ok(Some(doc)) = self
            .repositories
            .company_os
            .get_company_doc(&self.owner_id, company_id)
            .await
        {
            let rows = doc
                .employments
                .into_iter()
                .map(|e| crate::companies::CompanyEmployeeRow {
                    id: e.employment_id.clone(),
                    company_id: company_id.to_string(),
                    bot_id: e.agent_handle.clone(),
                    department_id: e.unit_id.clone(),
                    role: e.role_id.unwrap_or_else(|| "specialist".into()),
                    state: e.status,
                    hired_at: chrono::DateTime::from_timestamp(e.hired_at as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                })
                .collect();
            return Ok(rows);
        }
        Ok(vec![])
    }

    pub async fn record_figure(
        &self,
        company_id: &str,
        metric: &str,
        basis: crate::companies::MeasurementBasis,
        value: i64,
        unit: &str,
        recorded_by: &str,
    ) -> phoenix_core::Result<crate::companies::CompanyFigureRow> {
        let id = format!("{company_id}:{metric}");
        let row = crate::companies::CompanyFigureRow {
            id,
            company_id: company_id.to_string(),
            metric: metric.to_string(),
            basis: basis.as_str().to_string(),
            value,
            unit: unit.to_string(),
            recorded_by: recorded_by.to_string(),
            recorded_at: chrono::Utc::now().to_rfc3339(),
        };
        Ok(row)
    }

    pub async fn list_figures(
        &self,
        _company_id: &str,
        _basis: Option<crate::companies::MeasurementBasis>,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
        Ok(vec![])
    }

    pub async fn record_delivery(
        &self,
        run_id: phoenix_core::RunId,
        kind: &str,
        target: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<(crate::contracts::Delivery, bool)> {
        self.repositories
            .jobs
            .record_delivery(run_id, kind, target, detail)
            .await
    }

    pub async fn list_deliveries(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Vec<crate::contracts::Delivery>> {
        self.repositories.jobs.deliveries(run_id).await
    }

    pub async fn raise_estop(
        &self,
        scope: &str,
        reason: &str,
        raised_by: &str,
    ) -> phoenix_core::Result<crate::estop::Estop> {
        self.repositories
            .estops
            .raise_estop(scope, reason, raised_by)
            .await
    }

    pub async fn active_estop(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.active_estop(scope).await
    }

    pub async fn global_estop(&self) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.global_estop().await
    }

    pub async fn is_estopped(&self) -> phoenix_core::Result<bool> {
        self.repositories.estops.is_estopped().await
    }

    pub async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories
            .estops
            .clear_estop(id, cleared_by, note)
            .await
    }

    pub async fn list_estops(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::estop::Estop>> {
        self.repositories.estops.list_estops(limit).await
    }

    pub async fn insert_harness_run(
        &self,
        _run: &crate::harness::HarnessRunRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_run")
    }

    pub async fn get_harness_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::harness::HarnessRunRow>> {
        // No typed harness repository is injected in this composition. An
        // absent run is a normal answer; returning Unavailable made the
        // Harness Lab "Runs" panel 500 on mount.
        let _ = id;
        Ok(None)
    }

    pub async fn list_harness_runs(
        &self,
        _task_id: Option<&str>,
        _mode: Option<&str>,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessRunRow>> {
        Ok(Vec::new())
    }

    pub async fn insert_harness_selection(
        &self,
        _selection: &crate::harness::HarnessSelectionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_selection")
    }

    pub async fn list_harness_selections(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessSelectionRow>> {
        let _ = run_id;
        Ok(Vec::new())
    }

    pub async fn insert_harness_lesson(
        &self,
        _lesson: &crate::harness::HarnessLessonRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_lesson")
    }

    pub async fn list_harness_lessons(
        &self,
        domain: &str,
        mode: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessLessonRow>> {
        let _ = (domain, mode);
        Ok(Vec::new())
    }

    pub async fn insert_notification(
        &self,
        row: &crate::operations::NotificationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .insert_notification(row)
            .await
    }

    pub async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::operations::NotificationRow>> {
        self.repositories
            .notifications
            .list_notifications(state, limit)
            .await
    }

    pub async fn read_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.notifications.read_notification(id).await
    }

    pub async fn read_all_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .read_all_notifications()
            .await
    }

    pub async fn count_unread_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .count_unread_notifications()
            .await
    }

    pub async fn list_notification_preferences(
        &self,
    ) -> phoenix_core::Result<Vec<crate::operations::NotificationPreferenceRow>> {
        self.repositories
            .notifications
            .list_notification_preferences()
            .await
    }

    pub async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .set_notification_preference(kind, enabled, channel)
            .await
    }

    pub async fn record_repair_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> phoenix_core::Result<crate::repair::RepairAttempt> {
        self.repositories
            .repair
            .record_attempt(loop_id, iteration, command, outcome, failure_class, detail)
            .await
    }

    pub async fn list_repair_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::repair::RepairAttempt>> {
        self.repositories.repair.list_attempts(loop_id, limit).await
    }

    pub async fn open_repair_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> phoenix_core::Result<crate::repair::RepairHandoff> {
        self.repositories
            .repair
            .open_handoff(loop_id, reason, summary, attempts)
            .await
    }

    pub async fn list_repair_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::repair::RepairHandoff>> {
        self.repositories
            .repair
            .list_handoffs(state_filter, limit)
            .await
    }

    pub async fn resolve_repair_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<Option<crate::repair::RepairHandoff>> {
        self.repositories
            .repair
            .resolve_handoff(id, owner_id, resolution)
            .await
    }

    fn restore_version_error(
        export: &crate::export::ThreadExport,
    ) -> Option<phoenix_core::PhoenixError> {
        if crate::restore::RESTORABLE_VERSIONS.contains(&export.version.as_str()) {
            None
        } else {
            Some(phoenix_core::PhoenixError::Invalid(format!(
                "export version `{}` is not one this build restores",
                export.version
            )))
        }
    }

    fn restore_degraded_notes(
        export: &crate::export::ThreadExport,
        options: &crate::restore::RestoreOptions,
    ) -> Vec<String> {
        let mut notes = Vec::new();
        if export.truncated {
            notes.push(
                "source export was truncated; only the recorded messages can be restored"
                    .to_string(),
            );
        }
        if !export.runs.is_empty() {
            notes.push(format!(
                "{} exported run record(s) are only partially restorable: run state, \
                 counters, error details and timestamps are not written by this endpoint",
                export.runs.len()
            ));
        }
        if options.dry_run {
            notes.push(format!(
                "dry run: no records were written; {} message(s) would be imported",
                export.messages.len()
            ));
        }
        notes
    }

    fn restore_dry_run_report(
        export: &crate::export::ThreadExport,
        options: &crate::restore::RestoreOptions,
    ) -> crate::restore::RestoreReport {
        crate::restore::RestoreReport {
            thread_id: export.thread_id.clone(),
            messages_restored: 0,
            messages_skipped: export.messages.len(),
            dry_run: true,
            degraded: Self::restore_degraded_notes(export, options),
        }
    }

    pub async fn restore_export(
        &self,
        export: &crate::export::ThreadExport,
        options: &crate::restore::RestoreOptions,
    ) -> phoenix_core::Result<crate::restore::RestoreReport> {
        if let Some(error) = Self::restore_version_error(export) {
            return Err(error);
        }
        let degraded = Self::restore_degraded_notes(export, options);
        if options.dry_run {
            return Ok(Self::restore_dry_run_report(export, options));
        }
        let mut prepared = export.clone();
        if let Some(prefix) = options.title_prefix.as_deref() {
            let original = prepared
                .title
                .clone()
                .unwrap_or_else(|| export.thread_id.clone());
            prepared.title = Some(format!("{prefix} {original}"));
        }
        let report = crate::support::export::import_thread_from_repository(
            &*self.repositories.conversations,
            &*self.repositories.runs,
            &prepared,
        )
        .await?;
        let mut degraded = degraded;
        degraded.extend(report.degraded);
        Ok(crate::restore::RestoreReport {
            thread_id: report.thread_id.to_string(),
            messages_restored: report.messages_restored,
            messages_skipped: export
                .messages
                .len()
                .saturating_sub(report.messages_restored),
            dry_run: false,
            degraded,
        })
    }

    pub async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<crate::rsi::RecordedPrediction> {
        self.repositories
            .operations
            .record_rsi_prediction(predicted, run_id)
            .await
    }

    pub async fn resolve_rsi_prediction(
        &self,
        id: &str,
        outcome: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_rsi_prediction(id, outcome)
            .await
    }

    pub async fn list_rsi_predictions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::rsi::RecordedPrediction>> {
        self.repositories
            .operations
            .list_rsi_predictions(limit)
            .await
    }

    pub async fn insert_usage(
        &self,
        _record: &crate::store::UsageRecord,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_usage")
    }

    pub async fn apply_provider_usage(
        &self,
        record: &crate::store::UsageRecord,
        steps: u64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .usage
            .apply_provider_usage(record, steps)
            .await
    }

    pub async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::UsageRecord>> {
        self.repositories
            .usage
            .list_usage_records(run_id, limit)
            .await
    }

    pub async fn usage_totals(
        &self,
        run_id: Option<String>,
    ) -> phoenix_core::Result<crate::store::UsageTotals> {
        self.repositories.usage.usage_totals(run_id).await
    }

    pub async fn usage_by_model(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> phoenix_core::Result<Vec<crate::usage::ModelUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, 1)
            .await
            .map(|dashboard| dashboard.by_model)
    }

    pub async fn usage_by_day(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> phoenix_core::Result<Vec<crate::usage::DailyUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, 1)
            .await
            .map(|dashboard| dashboard.by_day)
    }

    pub async fn session_usage(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::usage::SessionUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, limit)
            .await
            .map(|dashboard| dashboard.sessions)
    }

    pub async fn export_legacy_war_rooms(
        &self,
    ) -> phoenix_core::Result<(
        Vec<crate::war_rooms::WarRoom>,
        Vec<crate::war_rooms::WarContribution>,
    )> {
        unavailable("export_legacy_war_rooms")
    }

    pub async fn create_war_room(
        &self,
        question: &str,
        policy: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories
            .war_rooms
            .create_war_room(question, policy)
            .await
    }

    pub async fn get_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::war_rooms::WarRoom>> {
        self.repositories.war_rooms.get_war_room(id).await
    }

    pub async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarRoom>> {
        self.repositories
            .war_rooms
            .list_war_rooms(state_filter, limit)
            .await
    }

    pub async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarContribution>> {
        self.repositories
            .war_rooms
            .list_war_contributions(room_id, limit)
            .await
    }

    pub async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> phoenix_core::Result<(
        crate::war_rooms::WarContribution,
        Option<crate::war_rooms::WarRoom>,
        bool,
    )> {
        self.repositories
            .war_rooms
            .add_war_contribution(room_id, author, stance, body)
            .await
    }

    pub async fn close_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories.war_rooms.close_war_room(id).await
    }
}

#[async_trait::async_trait]
impl crate::AssessmentRepository for Store {
    forward_scoped_to!(assessments, AssessmentRepository);
    async fn upsert_assessment(
        &self,
        goal_id: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        stop_rule: &str,
    ) -> phoenix_core::Result<crate::assessment::Assessment> {
        self.repositories
            .assessments
            .upsert_assessment(goal_id, metric, direction, baseline, target, stop_rule)
            .await
    }
    async fn get_assessment(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::assessment::Assessment>> {
        self.repositories.assessments.get_assessment(goal_id).await
    }
    async fn record_iteration(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
    ) -> phoenix_core::Result<crate::assessment::AssessmentIteration> {
        self.repositories
            .assessments
            .record_iteration(goal_id, baseline, target, evidence, action, measured)
            .await
    }
    async fn mark_converged(
        &self,
        goal_id: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::assessment::Assessment> {
        self.repositories
            .assessments
            .mark_converged(goal_id, reason)
            .await
    }
    async fn list_iterations(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assessment::AssessmentIteration>> {
        self.repositories
            .assessments
            .list_iterations(goal_id, limit)
            .await
    }
    async fn recover_state(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::assessment::Assessment>> {
        self.repositories.assessments.recover_state(goal_id).await
    }
}

#[async_trait::async_trait]
impl crate::AuditReadRepository for Store {
    async fn append(
        &self,
        owner_id: &str,
        event: &phoenix_core::AuditEvent,
    ) -> phoenix_core::Result<i64> {
        self.repositories.audit.append(owner_id, event).await
    }
    // S-07: the trait's legacy (unscoped) methods are served from the store's
    // owner so a caller holding a scoped `Store` cannot read another tenant.
    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories
            .audit
            .list_after_for_owner(&self.owner_id, after, limit, kind)
            .await
    }
    async fn list_recent(&self, limit: usize) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories
            .audit
            .list_recent_for_owner(&self.owner_id, limit)
            .await
    }
    async fn latest_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories
            .audit
            .latest_cursor_for_owner(&self.owner_id)
            .await
    }
    async fn get(&self, id: &str) -> phoenix_core::Result<Option<crate::AuditRow>> {
        self.repositories
            .audit
            .get_for_owner(&self.owner_id, id)
            .await
    }
    async fn list_after_for_owner(
        &self,
        owner_id: &str,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories
            .audit
            .list_after_for_owner(owner_id, after, limit, kind)
            .await
    }
    async fn list_recent_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories
            .audit
            .list_recent_for_owner(owner_id, limit)
            .await
    }
    async fn latest_cursor_for_owner(&self, owner_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .audit
            .latest_cursor_for_owner(owner_id)
            .await
    }
    async fn get_for_owner(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::AuditRow>> {
        self.repositories.audit.get_for_owner(owner_id, id).await
    }
}

#[async_trait::async_trait]
impl crate::CapabilityLedger for Store {
    forward_scoped_to!(capability_ledger, CapabilityLedger);
    async fn put(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: serde_json::Value,
        expected_version: Option<u64>,
    ) -> phoenix_core::Result<crate::capability_ledger::LedgerRecord> {
        self.repositories
            .capability_ledger
            .put(collection, record_id, state, body, expected_version)
            .await
    }
    async fn put_and_append_event(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: serde_json::Value,
        expected_version: Option<u64>,
        event_kind: &str,
        event_body: serde_json::Value,
    ) -> phoenix_core::Result<(
        crate::capability_ledger::LedgerRecord,
        crate::capability_ledger::LedgerEvent,
    )> {
        self.repositories
            .capability_ledger
            .put_and_append_event(
                collection,
                record_id,
                state,
                body,
                expected_version,
                event_kind,
                event_body,
            )
            .await
    }
    async fn get(
        &self,
        collection: &str,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .get(collection, record_id)
            .await
    }
    async fn list(
        &self,
        collection: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list(collection, state, limit)
            .await
    }
    async fn list_all_owners_for_recovery(
        &self,
        _collection: &str,
        _state: &str,
        _offset: usize,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list_all_owners_for_recovery(_collection, _state, _offset, _limit)
            .await
    }
    async fn list_by_thread_id(
        &self,
        collection: &str,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list_by_thread_id(collection, thread_id, limit)
            .await
    }
    async fn delete(&self, collection: &str, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .capability_ledger
            .delete(collection, record_id)
            .await
    }
    async fn append_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: serde_json::Value,
    ) -> phoenix_core::Result<crate::capability_ledger::LedgerEvent> {
        self.repositories
            .capability_ledger
            .append_event(collection, record_id, kind, body)
            .await
    }
    async fn events(
        &self,
        collection: &str,
        record_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerEvent>> {
        self.repositories
            .capability_ledger
            .events(collection, record_id, after_seq, limit)
            .await
    }
    async fn record_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: serde_json::Value,
    ) -> phoenix_core::Result<crate::capability_ledger::RecordWithEvents> {
        self.repositories
            .capability_ledger
            .record_event(collection, record_id, kind, body)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CapabilityRepository for Store {
    async fn get_profile(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::CapabilityProfileRow>> {
        self.repositories.capabilities.get_profile(bot_name).await
    }
    async fn set_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .set_profile(bot_name, capabilities, calibration)
            .await
    }
    async fn upsert_record(&self, record: &crate::CapabilityRecordRow) -> phoenix_core::Result<()> {
        self.repositories.capabilities.upsert_record(record).await
    }
    async fn list_records(
        &self,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::CapabilityRecordRow>> {
        self.repositories.capabilities.list_records(bot_name).await
    }
    async fn insert_composition(
        &self,
        composition: &crate::CapabilityCompositionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .insert_composition(composition)
            .await
    }
    async fn list_compositions(
        &self,
    ) -> phoenix_core::Result<Vec<crate::CapabilityCompositionRow>> {
        self.repositories.capabilities.list_compositions().await
    }
    async fn get_composition(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::CapabilityCompositionRow>> {
        self.repositories.capabilities.get_composition(name).await
    }
}

#[async_trait::async_trait]
impl crate::CompanyOsRepository for Store {
    async fn get_company_doc(
        &self,
        owner_id: &str,
        company_id: &str,
    ) -> phoenix_core::Result<Option<crate::company_os::CompanyDoc>> {
        self.repositories
            .company_os
            .get_company_doc(owner_id, company_id)
            .await
    }
    async fn list_company_ids(&self, owner_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .company_os
            .list_company_ids(owner_id)
            .await
    }
    async fn save_company_doc(
        &self,
        doc: &crate::company_os::CompanyDoc,
    ) -> phoenix_core::Result<()> {
        self.repositories.company_os.save_company_doc(doc).await
    }
    async fn delete_company_doc(
        &self,
        owner_id: &str,
        company_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .company_os
            .delete_company_doc(owner_id, company_id)
            .await
    }
    async fn append_company_tick(
        &self,
        owner_id: &str,
        tick: &crate::company_os::TickRecord,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .company_os
            .append_company_tick(owner_id, tick)
            .await
    }
    async fn list_company_ticks(
        &self,
        owner_id: &str,
        company_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::company_os::TickRecord>> {
        self.repositories
            .company_os
            .list_company_ticks(owner_id, company_id, limit)
            .await
    }
    async fn append_company_figure(
        &self,
        owner_id: &str,
        figure: &crate::companies::CompanyFigureRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .company_os
            .append_company_figure(owner_id, figure)
            .await
    }
    async fn list_company_figures(
        &self,
        owner_id: &str,
        company_id: &str,
        basis: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
        self.repositories
            .company_os
            .list_company_figures(owner_id, company_id, basis, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::EstopRepository for Store {
    async fn raise_estop(
        &self,
        scope: &str,
        reason: &str,
        raised_by: &str,
    ) -> phoenix_core::Result<crate::estop::Estop> {
        self.repositories
            .estops
            .raise_estop(scope, reason, raised_by)
            .await
    }
    async fn active_estop(&self, scope: &str) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.active_estop(scope).await
    }
    async fn global_estop(&self) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.global_estop().await
    }
    async fn is_estopped(&self) -> phoenix_core::Result<bool> {
        self.repositories.estops.is_estopped().await
    }
    async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories
            .estops
            .clear_estop(id, cleared_by, note)
            .await
    }
    async fn list_estops(&self, limit: usize) -> phoenix_core::Result<Vec<crate::estop::Estop>> {
        self.repositories.estops.list_estops(limit).await
    }
}

#[async_trait::async_trait]
impl crate::NotificationRepository for Store {
    forward_scoped_to!(notifications, NotificationRepository);
    async fn insert_notification(&self, row: &crate::NotificationRow) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .insert_notification(row)
            .await
    }
    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::NotificationRow>> {
        self.repositories
            .notifications
            .list_notifications(state, limit)
            .await
    }
    async fn read_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.notifications.read_notification(id).await
    }
    async fn delete_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .notifications
            .delete_notification(id)
            .await
    }
    async fn read_all_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .read_all_notifications()
            .await
    }
    async fn count_unread_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .count_unread_notifications()
            .await
    }
    async fn list_notification_preferences(
        &self,
    ) -> phoenix_core::Result<Vec<crate::NotificationPreferenceRow>> {
        self.repositories
            .notifications
            .list_notification_preferences()
            .await
    }
    async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .set_notification_preference(kind, enabled, channel)
            .await
    }
}

#[async_trait::async_trait]
impl crate::OperationsRepository for Store {
    async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BenchmarkResultRow>> {
        self.repositories
            .operations
            .list_benchmark_results(suite, limit)
            .await
    }
    async fn insert_benchmark_result(
        &self,
        row: &crate::BenchmarkResultRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_benchmark_result(row)
            .await
    }
    async fn list_credential_requests(
        &self,
    ) -> phoenix_core::Result<Vec<crate::CredentialRequestRow>> {
        self.repositories
            .operations
            .list_credential_requests()
            .await
    }
    async fn insert_credential_request(
        &self,
        row: &crate::CredentialRequestRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_credential_request(row)
            .await
    }
    async fn resolve_credential_request(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_credential_request(id, state)
            .await
    }
    async fn list_rsi_predictions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RecordedPrediction>> {
        self.repositories
            .operations
            .list_rsi_predictions(limit)
            .await
    }
    async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<crate::RecordedPrediction> {
        self.repositories
            .operations
            .record_rsi_prediction(predicted, run_id)
            .await
    }
    async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_rsi_prediction(id, outcome)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ProviderDiagnosticsRepository for Store {
    forward_scoped_to!(provider_diagnostics, ProviderDiagnosticsRepository);
    async fn record(
        &self,
        entry: crate::ProviderDiagnosticEntry<'_>,
    ) -> phoenix_core::Result<crate::provider_diagnostics::ProviderDiagnostic> {
        self.repositories.provider_diagnostics.record(entry).await
    }
    async fn set_route(
        &self,
        capability: &str,
        providers: &[String],
        max_attempts: i64,
    ) -> phoenix_core::Result<crate::provider_diagnostics::ProviderRoute> {
        self.repositories
            .provider_diagnostics
            .set_route(capability, providers, max_attempts)
            .await
    }
    async fn get_route(
        &self,
        capability: &str,
    ) -> phoenix_core::Result<Option<crate::provider_diagnostics::ProviderRoute>> {
        self.repositories
            .provider_diagnostics
            .get_route(capability)
            .await
    }
    async fn next_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: crate::provider_diagnostics::FailureClass,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .provider_diagnostics
            .next_provider(capability, failed_provider, failure_class)
            .await
    }
    async fn recent(
        &self,
        provider: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::provider_diagnostics::ProviderDiagnostic>> {
        self.repositories
            .provider_diagnostics
            .recent(provider, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RepairRepository for Store {
    async fn record_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> phoenix_core::Result<crate::RepairAttempt> {
        self.repositories
            .repair
            .record_attempt(loop_id, iteration, command, outcome, failure_class, detail)
            .await
    }
    async fn list_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RepairAttempt>> {
        self.repositories.repair.list_attempts(loop_id, limit).await
    }
    async fn open_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> phoenix_core::Result<crate::RepairHandoff> {
        self.repositories
            .repair
            .open_handoff(loop_id, reason, summary, attempts)
            .await
    }
    async fn list_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RepairHandoff>> {
        self.repositories
            .repair
            .list_handoffs(state_filter, limit)
            .await
    }
    async fn resolve_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<Option<crate::RepairHandoff>> {
        self.repositories
            .repair
            .resolve_handoff(id, owner_id, resolution)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RoutingRepository for Store {
    forward_scoped_to!(routing, RoutingRepository);
    async fn record_routing_decision(
        &self,
        decision: crate::RoutingDecision,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .routing
            .record_routing_decision(decision)
            .await
    }
    async fn list_routing_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RoutingDecisionRow>> {
        self.repositories
            .routing
            .list_routing_decisions(limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ScopeRepository for Store {
    forward_scoped_to!(scopes, ScopeRepository);
    async fn grant(
        &self,
        scope_id: &str,
        kind: &str,
        target: &str,
        access: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::scope::ScopeGrant> {
        self.repositories
            .scopes
            .grant(scope_id, kind, target, access, note)
            .await
    }
    async fn revoke(&self, grant_id: &str) -> phoenix_core::Result<()> {
        self.repositories.scopes.revoke(grant_id).await
    }
    async fn list_grants(
        &self,
        scope_id: &str,
    ) -> phoenix_core::Result<Vec<crate::scope::ScopeGrant>> {
        self.repositories.scopes.list_grants(scope_id).await
    }
    async fn check_path(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<crate::scope::ScopeGrant, crate::scope::ScopeViolation> {
        self.repositories
            .scopes
            .check_path(scope_id, path, access)
            .await
    }
    async fn check_external(
        &self,
        scope_id: &str,
        target: &str,
        access: &str,
    ) -> std::result::Result<crate::scope::ScopeGrant, crate::scope::ScopeViolation> {
        self.repositories
            .scopes
            .check_external(scope_id, target, access)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ScorecardRepository for Store {
    forward_scoped_to!(scorecards, ScorecardRepository);
    async fn record_scorecard(
        &self,
        scorecard: &crate::scorecard_repository::TurnScorecard,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .scorecards
            .record_scorecard(scorecard)
            .await
    }
    async fn list_thread_scorecards(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scorecard_repository::TurnScorecard>> {
        self.repositories
            .scorecards
            .list_thread_scorecards(thread_id, limit)
            .await
    }
    async fn recent_scorecards(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scorecard_repository::TurnScorecard>> {
        self.repositories.scorecards.recent_scorecards(limit).await
    }
    async fn average_scores(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<crate::scorecard_repository::ScorecardAverages> {
        self.repositories.scorecards.average_scores(limit).await
    }
}

#[async_trait::async_trait]
impl crate::StorageHealthRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> std::sync::Arc<dyn StorageHealthRepository> {
        self.repositories.health.scoped_to(_owner_id)
    }
    async fn health_check(&self) -> phoenix_core::Result<()> {
        self.repositories.health.health_check().await
    }
    async fn health_check_with_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .health
            .health_check_with_timeout(timeout)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ToolLedgerRepository for Store {
    forward_scoped_to!(tool_ledger, ToolLedgerRepository);
    async fn begin_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .tool_ledger
            .begin_tool_invocation(run_id, call_id, tool, args_digest, retry_safe)
            .await
    }
    async fn finish_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        status: crate::tool_ledger::ToolInvocationStatus,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tool_ledger
            .finish_tool_invocation(run_id, call_id, status)
            .await
    }
    async fn find_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .find_indeterminate_invocation(run_id, tool, args_digest)
            .await
    }
    async fn latest_invocation_for_digest(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .latest_invocation_for_digest(run_id, tool, args_digest)
            .await
    }
    async fn mark_pending_tool_invocations_indeterminate(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate()
            .await
    }
    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate_for_run(run_id)
            .await
    }
    async fn list_tool_invocations(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .list_tool_invocations(run_id)
            .await
    }
    async fn reconcile_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<crate::tool_ledger::ToolEffectReconciliation> {
        self.repositories
            .tool_ledger
            .reconcile_indeterminate_invocation(
                run_id,
                call_id,
                disposition,
                reviewer,
                reason,
                evidence,
            )
            .await
    }
    async fn list_tool_effect_reconciliations(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolEffectReconciliation>> {
        self.repositories
            .tool_ledger
            .list_tool_effect_reconciliations(run_id, call_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::UsageRepository for Store {
    forward_scoped_to!(usage, UsageRepository);
    async fn apply_provider_usage(
        &self,
        record: &crate::UsageRecord,
        steps: u64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .usage
            .apply_provider_usage(record, steps)
            .await
    }
    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::UsageRecord>> {
        self.repositories
            .usage
            .list_usage_records(run_id, limit)
            .await
    }
    async fn usage_totals(
        &self,
        run_id: Option<String>,
    ) -> phoenix_core::Result<crate::UsageTotals> {
        self.repositories.usage.usage_totals(run_id).await
    }
    async fn dashboard(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
        session_limit: usize,
    ) -> phoenix_core::Result<crate::usage_repository::UsageDashboardData> {
        self.repositories
            .usage
            .dashboard(since, session_limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WarRoomRepository for Store {
    async fn create_war_room(
        &self,
        question: &str,
        policy: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories
            .war_rooms
            .create_war_room(question, policy)
            .await
    }
    async fn get_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::war_rooms::WarRoom>> {
        self.repositories.war_rooms.get_war_room(id).await
    }
    async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarRoom>> {
        self.repositories
            .war_rooms
            .list_war_rooms(state_filter, limit)
            .await
    }
    async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarContribution>> {
        self.repositories
            .war_rooms
            .list_war_contributions(room_id, limit)
            .await
    }
    async fn count_war_stances(
        &self,
        room_ids: &[String],
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarStanceCount>> {
        self.repositories
            .war_rooms
            .count_war_stances(room_ids)
            .await
    }
    async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> phoenix_core::Result<(
        crate::war_rooms::WarContribution,
        Option<crate::war_rooms::WarRoom>,
        bool,
    )> {
        self.repositories
            .war_rooms
            .add_war_contribution(room_id, author, stance, body)
            .await
    }
    async fn close_war_room(&self, id: &str) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories.war_rooms.close_war_room(id).await
    }
    async fn delete_war_room(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.war_rooms.delete_war_room(id).await
    }
    async fn import_legacy(
        &self,
        rooms: &[crate::war_rooms::WarRoom],
        contributions: &[crate::war_rooms::WarContribution],
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .war_rooms
            .import_legacy(rooms, contributions)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AuditReadRepository;
    use async_trait::async_trait;
    use phoenix_core::{AuditEvent, AuditKind, AuditOutcome};
    use std::sync::Arc;

    fn audit_event(action: &str, source: &str) -> AuditEvent {
        AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Started,
            action,
            source,
            0,
        )
        .with_summary(action)
    }

    fn sample_export() -> crate::export::ThreadExport {
        crate::export::ThreadExport {
            version: "1.0.0".to_string(),
            thread_id: "thr_source".to_string(),
            title: Some("Source thread".to_string()),
            workspace: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            messages: vec![crate::export::ExportedMessage {
                id: "msg_1".to_string(),
                role: "user".to_string(),
                text: "hello".to_string(),
                tool_calls: Vec::new(),
                tool_name: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            runs: Vec::new(),
            truncated: false,
        }
    }

    #[test]
    fn restore_export_accepts_only_restorable_versions() {
        assert!(Store::restore_version_error(&sample_export()).is_none());
        let mut unsupported = sample_export();
        unsupported.version = "9.9.9".to_string();
        let error = Store::restore_version_error(&unsupported).expect("unsupported version");
        assert!(error.to_string().contains("not one this build restores"));
    }

    #[test]
    fn restore_export_dry_run_report_states_no_writes() {
        let report = Store::restore_dry_run_report(
            &sample_export(),
            &crate::restore::RestoreOptions {
                dry_run: true,
                title_prefix: None,
            },
        );
        assert!(report.dry_run);
        assert_eq!(report.messages_restored, 0);
        assert_eq!(report.messages_skipped, 1);
        assert!(report
            .degraded
            .iter()
            .any(|note| note.contains("no records were written")));
    }

    #[test]
    fn restore_export_notes_truncated_source_exports() {
        let mut export = sample_export();
        export.truncated = true;
        let notes = Store::restore_degraded_notes(
            &export,
            &crate::restore::RestoreOptions {
                dry_run: false,
                title_prefix: None,
            },
        );
        assert!(notes.iter().any(|note| note.contains("truncated")));
    }

    /// A company repository whose document read and save can each be made to
    /// fail, so the hire path's error propagation is pinned at both steps.
    struct ProbeCompanyOs {
        doc: crate::company_os::CompanyDoc,
        read_error: Option<&'static str>,
        save_error: Option<&'static str>,
    }

    #[async_trait]
    impl crate::CompanyOsRepository for ProbeCompanyOs {
        async fn get_company_doc(
            &self,
            _owner_id: &str,
            _company_id: &str,
        ) -> phoenix_core::Result<Option<crate::company_os::CompanyDoc>> {
            match self.read_error {
                Some(message) => Err(phoenix_core::PhoenixError::Storage(message.into())),
                None => Ok(Some(self.doc.clone())),
            }
        }

        async fn list_company_ids(&self, _owner_id: &str) -> phoenix_core::Result<Vec<String>> {
            Ok(Vec::new())
        }

        async fn save_company_doc(
            &self,
            _doc: &crate::company_os::CompanyDoc,
        ) -> phoenix_core::Result<()> {
            match self.save_error {
                Some(message) => Err(phoenix_core::PhoenixError::Storage(message.into())),
                None => Ok(()),
            }
        }

        async fn delete_company_doc(
            &self,
            _owner_id: &str,
            _company_id: &str,
        ) -> phoenix_core::Result<bool> {
            Ok(false)
        }

        async fn append_company_tick(
            &self,
            _owner_id: &str,
            _tick: &crate::company_os::TickRecord,
        ) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Unavailable(
                "company ticks are not part of this probe".into(),
            ))
        }

        async fn list_company_ticks(
            &self,
            _owner_id: &str,
            _company_id: &str,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<crate::company_os::TickRecord>> {
            Ok(Vec::new())
        }

        async fn append_company_figure(
            &self,
            _owner_id: &str,
            _figure: &crate::companies::CompanyFigureRow,
        ) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Unavailable(
                "company figures are not part of this probe".into(),
            ))
        }

        async fn list_company_figures(
            &self,
            _owner_id: &str,
            _company_id: &str,
            _basis: Option<&str>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn a_failed_company_doc_save_is_returned_to_the_caller() {
        let repositories = crate::SurrealRepositories::open_isolated("g3-company-doc")
            .await
            .expect("isolated repositories");
        let mut contracts = repositories.storage_contracts();
        let doc: crate::company_os::CompanyDoc = serde_json::from_value(serde_json::json!({
            "company_id": "co-g3",
            "owner_id": "g3-company-doc",
            "name": "G3 probe",
        }))
        .expect("sample company document");
        contracts.company_os = Arc::new(ProbeCompanyOs {
            doc,
            read_error: None,
            save_error: Some("injected company doc save failure"),
        });
        let store = Store::from_repositories_for_owner(contracts, "g3-company-doc");

        let error = store
            .hire_employee("co-g3", "bot-g3", None, "engineer")
            .await
            .expect_err("a hire whose company-doc save failed must not report success");
        assert!(
            error
                .to_string()
                .contains("injected company doc save failure"),
            "{error}"
        );
    }

    /// A failed company-document read is a real storage error, not "company
    /// missing": the hire must return it instead of silently succeeding.
    #[tokio::test]
    async fn a_failed_company_doc_read_is_returned_to_the_caller() {
        let repositories = crate::SurrealRepositories::open_isolated("g3-company-read")
            .await
            .expect("isolated repositories");
        let mut contracts = repositories.storage_contracts();
        let doc: crate::company_os::CompanyDoc = serde_json::from_value(serde_json::json!({
            "company_id": "co-g3",
            "owner_id": "g3-company-read",
            "name": "G3 probe",
        }))
        .expect("sample company document");
        contracts.company_os = Arc::new(ProbeCompanyOs {
            doc,
            read_error: Some("injected company doc read failure"),
            save_error: None,
        });
        let store = Store::from_repositories_for_owner(contracts, "g3-company-read");

        let error = store
            .hire_employee("co-g3", "bot-g3", None, "engineer")
            .await
            .expect_err("a hire whose company-doc read failed must not report success");
        assert!(
            error
                .to_string()
                .contains("injected company doc read failure"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn facade_audit_reads_are_scoped_to_the_store_owner() {
        let store = Store::new(std::path::Path::new(":memory:")).expect("in-memory store");
        let owner_a = store.scoped_to("owner-a");
        let owner_b = store.scoped_to("owner-b");
        let event_a = audit_event("a.action", "source-a");
        let event_b = audit_event("b.action", "source-b");
        owner_a
            .append_audit_event(&event_a)
            .await
            .expect("append owner-a event");
        owner_b
            .append_audit_event(&event_b)
            .await
            .expect("append owner-b event");

        let recent_a = owner_a
            .list_recent_audit_events(10)
            .await
            .expect("owner-a recent events");
        assert_eq!(recent_a.len(), 1);
        assert_eq!(recent_a[0].source_id, "source-a");
        let recent_b = owner_b
            .list_recent_audit_events(10)
            .await
            .expect("owner-b recent events");
        assert_eq!(recent_b.len(), 1);
        assert_eq!(recent_b[0].source_id, "source-b");

        let paged = owner_a
            .list_audit_events(0, 10, None)
            .await
            .expect("owner-a paged events");
        assert_eq!(paged.len(), 1);
        assert_eq!(paged[0].id, event_a.id);
        // The global cursor advanced to 2; the owner-scoped cursor must stop
        // at owner-a's own last row instead of jumping into owner-b's seq.
        assert_eq!(
            owner_a.latest_audit_cursor().await.expect("owner-a cursor"),
            paged[0].seq
        );

        assert!(owner_a
            .get_audit_event(&event_b.id)
            .await
            .expect("owner-a get other owner's event")
            .is_none());
        assert!(owner_b
            .get_audit_event(&event_a.id)
            .await
            .expect("owner-b get other owner's event")
            .is_none());
        assert!(owner_a
            .get_audit_event(&event_a.id)
            .await
            .expect("owner-a get own event")
            .is_some());
    }

    async fn company_store() -> Store {
        Store::new(std::path::Path::new(":memory:")).expect("the isolated store opens")
    }

    // A multi-thread runtime is required by `Store::new`: on a current-thread
    // runtime it opens the engine on a temporary runtime that is dropped
    // before the connection can be used.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hire_into_a_missing_company_is_reported_not_faked() {
        let store = company_store().await;
        let error = store
            .hire_employee("co-missing", "coder", None, "engineer")
            .await
            .expect_err("hiring into a missing company cannot succeed");
        assert!(
            error.to_string().to_lowercase().contains("not found"),
            "{error}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_hires_keep_both_employees() {
        let store = company_store().await;
        let company = store
            .create_company("Concurrent", "Two hires at once", None)
            .await
            .expect("the company is created");
        let (left, right) = tokio::join!(
            store.hire_employee(&company.id, "alpha", None, "engineer"),
            store.hire_employee(&company.id, "beta", None, "engineer"),
        );
        left.expect("the first hire is stored");
        right.expect("the second hire is stored");
        let employees = store
            .list_employees(&company.id)
            .await
            .expect("the workforce is readable");
        let handles: Vec<&str> = employees.iter().map(|row| row.bot_id.as_str()).collect();
        assert!(handles.contains(&"alpha"), "{handles:?}");
        assert!(handles.contains(&"beta"), "{handles:?}");
    }

    #[tokio::test]
    async fn legacy_audit_repository_trait_reads_use_the_store_owner() {
        let store = Store::new(std::path::Path::new(":memory:")).expect("in-memory store");
        let owner_a = store.scoped_to("owner-a");
        let owner_b = store.scoped_to("owner-b");
        let event_a = audit_event("a.action", "source-a");
        let event_b = audit_event("b.action", "source-b");
        owner_a
            .append_audit_event(&event_a)
            .await
            .expect("append a");
        owner_b
            .append_audit_event(&event_b)
            .await
            .expect("append b");

        let rows = AuditReadRepository::list_after(&owner_b, 0, 10, None)
            .await
            .expect("trait list_after");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, event_b.id);
        assert_eq!(
            AuditReadRepository::list_recent(&owner_b, 10)
                .await
                .expect("trait list_recent")
                .len(),
            1
        );
        assert_eq!(
            AuditReadRepository::latest_cursor(&owner_b)
                .await
                .expect("trait latest_cursor"),
            rows[0].seq
        );
        assert!(AuditReadRepository::get(&owner_b, &event_a.id)
            .await
            .expect("trait get")
            .is_none());
    }
}
