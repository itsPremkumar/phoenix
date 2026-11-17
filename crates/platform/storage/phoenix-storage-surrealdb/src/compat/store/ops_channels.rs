// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn append_audit_event(
        &self,
        event: &phoenix_core::AuditEvent,
    ) -> phoenix_core::Result<i64> {
        self.repositories.audit.append(&self.owner_id, event).await
    }

    #[allow(unused_variables)]
    pub async fn list_audit_events(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories.audit.list_after(after, limit, kind).await
    }

    #[allow(unused_variables)]
    pub async fn list_recent_audit_events(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories.audit.list_recent(limit).await
    }

    #[allow(unused_variables)]
    pub async fn latest_audit_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories.audit.latest_cursor().await
    }

    #[allow(unused_variables)]
    pub async fn get_audit_event(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::audit::AuditRow>> {
        self.repositories.audit.get(id).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn mark_board_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.board.mark_board_message_read(id).await
    }

    #[allow(unused_variables)]
    pub async fn get_capability_profile(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityProfileRow>> {
        self.repositories.capabilities.get_profile(bot_name).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn upsert_capability_record(
        &self,
        record: &crate::capability::CapabilityRecordRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.capabilities.upsert_record(record).await
    }

    #[allow(unused_variables)]
    pub async fn list_capability_records(
        &self,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityRecordRow>> {
        self.repositories.capabilities.list_records(bot_name).await
    }

    #[allow(unused_variables)]
    pub async fn insert_capability_composition(
        &self,
        composition: &crate::capability::CapabilityCompositionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .insert_composition(composition)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_capability_compositions(
        &self,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.list_compositions().await
    }

    #[allow(unused_variables)]
    pub async fn get_capability_composition(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.get_composition(name).await
    }

    #[allow(unused_variables)]
    pub async fn bind_channel(
        &self,
        channel: &str,
        chat_id: &str,
        thread_id: phoenix_core::ThreadId,
        principal_id: Option<&str>,
        owner_id: Option<&str>,
        label: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::ChannelBinding> {
        unavailable("bind_channel")
    }

    #[allow(unused_variables)]
    pub async fn channel_binding(
        &self,
        channel: &str,
        chat_id: &str,
    ) -> phoenix_core::Result<Option<crate::channels::ChannelBinding>> {
        unavailable("channel_binding")
    }

    #[allow(unused_variables)]
    pub async fn list_channel_bindings(
        &self,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelBinding>> {
        unavailable("list_channel_bindings")
    }

    #[allow(unused_variables)]
    pub async fn unbind_channel(&self, channel: &str, chat_id: &str) -> phoenix_core::Result<bool> {
        unavailable("unbind_channel")
    }

    #[allow(unused_variables)]
    pub async fn record_channel_message(
        &self,
        channel: &str,
        chat_id: &str,
        direction: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<&str>,
        message_id: Option<&str>,
        body: Option<&str>,
        media_kind: Option<&str>,
        media_ref: Option<&str>,
        idempotency_key: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::ChannelMessage> {
        unavailable("record_channel_message")
    }

    #[allow(unused_variables)]
    pub async fn mark_channel_message_sent(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("mark_channel_message_sent")
    }

    #[allow(unused_variables)]
    pub async fn mark_channel_message_failed(
        &self,
        id: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("mark_channel_message_failed")
    }

    #[allow(unused_variables)]
    pub async fn list_channel_messages(
        &self,
        channel: &str,
        chat_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelMessage>> {
        unavailable("list_channel_messages")
    }

    #[allow(unused_variables)]
    pub async fn due_deliveries(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::OutboxEntry>> {
        unavailable("due_deliveries")
    }

    #[allow(unused_variables)]
    pub async fn finish_delivery(
        &self,
        id: &str,
        success: bool,
        error: Option<&str>,
        retry_in_secs: Option<i64>,
    ) -> phoenix_core::Result<()> {
        unavailable("finish_delivery")
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn company_by_slug(
        &self,
        slug: &str,
    ) -> phoenix_core::Result<Option<crate::companies::CompanyRow>> {
        let companies = self.list_companies(100).await?;
        Ok(companies
            .into_iter()
            .find(|c| c.slug == slug || c.id == slug))
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn hire_employee(
        &self,
        company_id: &str,
        bot_id: &str,
        department_id: Option<&str>,
        role: &str,
    ) -> phoenix_core::Result<crate::companies::CompanyEmployeeRow> {
        let now = chrono::Utc::now().to_rfc3339();
        if let Ok(Some(mut doc)) = self
            .repositories
            .company_os
            .get_company_doc(&self.owner_id, company_id)
            .await
        {
            let emp = crate::company_os::Employment {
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
            doc.employments.retain(|e| e.agent_handle != bot_id);
            doc.employments.push(emp);
            let _ = self.repositories.company_os.save_company_doc(&doc).await;
        }
        Ok(crate::companies::CompanyEmployeeRow {
            id: format!("{company_id}:{bot_id}"),
            company_id: company_id.to_string(),
            bot_id: bot_id.to_string(),
            department_id: department_id.map(str::to_string),
            role: role.to_string(),
            state: "active".to_string(),
            hired_at: now,
        })
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_figures(
        &self,
        company_id: &str,
        basis: Option<crate::companies::MeasurementBasis>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
        Ok(vec![])
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_deliveries(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Vec<crate::contracts::Delivery>> {
        self.repositories.jobs.deliveries(run_id).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn active_estop(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.active_estop(scope).await
    }

    #[allow(unused_variables)]
    pub async fn global_estop(&self) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.global_estop().await
    }

    #[allow(unused_variables)]
    pub async fn is_estopped(&self) -> phoenix_core::Result<bool> {
        self.repositories.estops.is_estopped().await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_estops(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::estop::Estop>> {
        self.repositories.estops.list_estops(limit).await
    }

    #[allow(unused_variables)]
    pub async fn insert_harness_run(
        &self,
        run: &crate::harness::HarnessRunRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_run")
    }

    #[allow(unused_variables)]
    pub async fn get_harness_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::harness::HarnessRunRow>> {
        unavailable("get_harness_run")
    }

    #[allow(unused_variables)]
    pub async fn list_harness_runs(
        &self,
        task_id: Option<&str>,
        mode: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessRunRow>> {
        unavailable("list_harness_runs")
    }

    #[allow(unused_variables)]
    pub async fn insert_harness_selection(
        &self,
        selection: &crate::harness::HarnessSelectionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_selection")
    }

    #[allow(unused_variables)]
    pub async fn list_harness_selections(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessSelectionRow>> {
        unavailable("list_harness_selections")
    }

    #[allow(unused_variables)]
    pub async fn insert_harness_lesson(
        &self,
        lesson: &crate::harness::HarnessLessonRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_lesson")
    }

    #[allow(unused_variables)]
    pub async fn list_harness_lessons(
        &self,
        domain: &str,
        mode: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessLessonRow>> {
        unavailable("list_harness_lessons")
    }

    #[allow(unused_variables)]
    pub async fn insert_notification(
        &self,
        row: &crate::operations::NotificationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .insert_notification(row)
            .await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn read_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.notifications.read_notification(id).await
    }

    #[allow(unused_variables)]
    pub async fn read_all_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .read_all_notifications()
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_unread_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .count_unread_notifications()
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_notification_preferences(
        &self,
    ) -> phoenix_core::Result<Vec<crate::operations::NotificationPreferenceRow>> {
        self.repositories
            .notifications
            .list_notification_preferences()
            .await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_repair_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::repair::RepairAttempt>> {
        self.repositories.repair.list_attempts(loop_id, limit).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn restore_export(
        &self,
        export: &crate::export::ThreadExport,
        options: &crate::restore::RestoreOptions,
    ) -> phoenix_core::Result<crate::restore::RestoreReport> {
        unavailable("restore_export")
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_rsi_predictions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::rsi::RecordedPrediction>> {
        self.repositories
            .operations
            .list_rsi_predictions(limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_usage(
        &self,
        record: &crate::store::UsageRecord,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_usage")
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn usage_totals(
        &self,
        run_id: Option<String>,
    ) -> phoenix_core::Result<crate::store::UsageTotals> {
        self.repositories.usage.usage_totals(run_id).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn export_legacy_war_rooms(
        &self,
    ) -> phoenix_core::Result<(
        Vec<crate::war_rooms::WarRoom>,
        Vec<crate::war_rooms::WarContribution>,
    )> {
        unavailable("export_legacy_war_rooms")
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn get_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::war_rooms::WarRoom>> {
        self.repositories.war_rooms.get_war_room(id).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn close_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories.war_rooms.close_war_room(id).await
    }

#[async_trait::async_trait]
impl crate::AssessmentRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn AssessmentRepository> {
        self.repositories.assessments.scoped_to(owner_id)
    }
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
    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories.audit.list_after(after, limit, kind).await
    }
    async fn list_recent(&self, limit: usize) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories.audit.list_recent(limit).await
    }
    async fn latest_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories.audit.latest_cursor().await
    }
    async fn get(&self, id: &str) -> phoenix_core::Result<Option<crate::AuditRow>> {
        self.repositories.audit.get(id).await
    }
}

#[async_trait::async_trait]
impl crate::CapabilityLedger for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn CapabilityLedger> {
        self.repositories.capability_ledger.scoped_to(owner_id)
    }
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
    async fn delete_company_doc(&self, owner_id: &str, company_id: &str) -> phoenix_core::Result<bool> {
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn NotificationRepository> {
        self.repositories.notifications.scoped_to(owner_id)
    }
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ProviderDiagnosticsRepository> {
        self.repositories.provider_diagnostics.scoped_to(owner_id)
    }
    async fn record(
        &self,
        provider: &str,
        model: &str,
        failure_class: Option<crate::provider_diagnostics::FailureClass>,
        status: Option<i64>,
        latency_ms: i64,
        attempt: i64,
        recovered: bool,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::provider_diagnostics::ProviderDiagnostic> {
        self.repositories
            .provider_diagnostics
            .record(
                provider,
                model,
                failure_class,
                status,
                latency_ms,
                attempt,
                recovered,
                detail,
            )
            .await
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn RoutingRepository> {
        self.repositories.routing.scoped_to(owner_id)
    }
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScopeRepository> {
        self.repositories.scopes.scoped_to(owner_id)
    }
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScorecardRepository> {
        self.repositories.scorecards.scoped_to(owner_id)
    }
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
}

#[async_trait::async_trait]
impl crate::ToolLedgerRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ToolLedgerRepository> {
        self.repositories.tool_ledger.scoped_to(owner_id)
    }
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
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn UsageRepository> {
        self.repositories.usage.scoped_to(owner_id)
    }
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
