use crate::shim::db::{
    models::Session,
    repository::{SessionListOptions, SessionRepository, UsageLedgerRepository},
};
use crate::shim::services::ServiceContext;
use anyhow::{Context, Result};
use chrono::Utc;
use uuid::Uuid;

#[derive(Clone)]
pub struct SessionService {
    context: ServiceContext,
}

impl SessionService {
    pub fn new(context: ServiceContext) -> Self {
        Self { context }
    }

    pub fn pool(&self) -> crate::shim::db::Pool {
        self.context.pool()
    }

    pub async fn create_session(&self, title: Option<String>) -> Result<Session> {
        self.create_session_with_provider(title, None, None, None)
            .await
    }

    pub async fn create_session_with_provider(
        &self,
        title: Option<String>,
        provider_name: Option<String>,
        model: Option<String>,
        working_directory: Option<String>,
    ) -> Result<Session> {
        let repo = SessionRepository::new(self.context.pool());

        let session = Session {
            id: Uuid::new_v4(),
            title,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            archived_at: None,
            model,
            provider_name,
            token_count: 0,
            total_cost: 0.0,
            working_directory,
            auto_title_attempted: false,
            project_id: None,
            channel_chat_key: None,
        };

        repo.create(&session)
            .await
            .context("Failed to create session")?;

        tracing::info!("Created new session: {}", session.id);
        Ok(session)
    }

    pub async fn insert_or_resolve_channel_session(
        &self,
        title: Option<String>,
        provider_name: Option<String>,
        model: Option<String>,
        working_directory: Option<String>,
        chat_key: &str,
    ) -> Result<Session> {
        self.insert_or_resolve_channel_session_reported(
            title,
            provider_name,
            model,
            working_directory,
            chat_key,
        )
        .await
        .map(|(session, _)| session)
    }

    pub async fn insert_or_resolve_channel_session_reported(
        &self,
        title: Option<String>,
        provider_name: Option<String>,
        model: Option<String>,
        working_directory: Option<String>,
        chat_key: &str,
    ) -> Result<(Session, bool)> {
        let repo = SessionRepository::new(self.context.pool());

        let session = Session {
            id: Uuid::new_v4(),
            title,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            archived_at: None,
            model,
            provider_name,
            token_count: 0,
            total_cost: 0.0,
            working_directory,
            auto_title_attempted: false,
            project_id: None,
            channel_chat_key: None,
        };

        let (result, created) = repo
            .insert_or_resolve_channel_reported(&session, chat_key)
            .await
            .context("Failed to create channel session")?;

        tracing::info!(
            "{} channel session: {}",
            if created {
                "Created new"
            } else {
                "Resolved existing"
            },
            result.id
        );
        Ok((result, created))
    }

    pub async fn get_session(&self, id: Uuid) -> Result<Option<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        repo.find_by_id(id).await.context("Failed to get session")
    }

    pub async fn get_session_required(&self, id: Uuid) -> Result<Session> {
        self.get_session(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Session not found: {}", id))
    }

    pub async fn list_sessions(&self, options: SessionListOptions) -> Result<Vec<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        repo.list(options).await.context("Failed to list sessions")
    }

    pub async fn update_session(&self, session: &Session) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());

        let mut updated_session = session.clone();
        updated_session.updated_at = Utc::now();

        repo.update(&updated_session)
            .await
            .context("Failed to update session")?;

        tracing::debug!("Updated session: {}", session.id);
        Ok(())
    }

    pub async fn update_session_title(&self, id: Uuid, title: Option<String>) -> Result<()> {
        let mut session = self.get_session_required(id).await?;
        session.title = title;
        session.updated_at = Utc::now();

        let repo = SessionRepository::new(self.context.pool());
        repo.update(&session)
            .await
            .context("Failed to update session title")?;

        tracing::info!("Updated session title: {}", id);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_session_usage(
        &self,
        id: Uuid,
        token_count: i64,
        cost: f64,
        provider: &str,
        model: &str,
        cache_read_tokens: Option<i64>,
        prompt_tokens: Option<i64>,
    ) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());
        repo.update_stats(id, token_count, cost)
            .await
            .context("Failed to update session usage")?;

        let ledger = UsageLedgerRepository::new(self.context.pool());
        if let Err(e) = ledger
            .record(
                &id.to_string(),
                provider,
                model,
                token_count,
                cost,
                cache_read_tokens,
                prompt_tokens,
            )
            .await
        {
            tracing::warn!("Failed to record usage to ledger: {}", e);
        }

        tracing::debug!(
            "Updated session usage: {} (+{} tokens, +${:.4})",
            id,
            token_count,
            cost
        );
        Ok(())
    }

    pub async fn update_session_working_directory(
        &self,
        id: Uuid,
        dir: Option<String>,
    ) -> Result<()> {
        self.context
            .pool()
            .update_session_working_directory(&id.to_string(), dir)
            .await
            .context("Failed to update session working directory")?;
        Ok(())
    }

    pub async fn mark_auto_title_attempted(&self, id: Uuid) -> Result<()> {
        self.context
            .pool()
            .set_auto_title_attempted(&id.to_string(), true)
            .await
            .context("Failed to mark auto_title_attempted")?;
        Ok(())
    }

    pub async fn reset_auto_title_attempted(&self, id: Uuid) -> Result<()> {
        self.context
            .pool()
            .set_auto_title_attempted(&id.to_string(), false)
            .await
            .context("Failed to reset auto_title_attempted")?;
        Ok(())
    }

    pub async fn archive_session(&self, id: Uuid) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());
        repo.archive(id)
            .await
            .context("Failed to archive session")?;

        tracing::info!("Archived session: {}", id);
        Ok(())
    }

    pub async fn unarchive_session(&self, id: Uuid) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());
        repo.unarchive(id)
            .await
            .context("Failed to unarchive session")?;

        tracing::info!("Unarchived session: {}", id);
        Ok(())
    }

    pub async fn delete_session(&self, id: Uuid) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());
        repo.delete(id).await.context("Failed to delete session")?;

        tracing::info!("Deleted session: {}", id);
        Ok(())
    }

    pub async fn count_provider_model_all_sessions(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<usize> {
        SessionRepository::new(self.context.pool())
            .count_provider_model_for_all(provider.to_string(), model.to_string())
            .await
            .context("Failed to count sessions for apply-to-all")
    }

    pub async fn set_provider_model_all_sessions(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<usize> {
        let repo = SessionRepository::new(self.context.pool());
        let updated = repo
            .set_provider_model_for_all(provider.to_string(), model.to_string())
            .await
            .context("Failed to bulk-set provider/model on sessions")?;
        if updated > 0 {
            tracing::info!(
                updated,
                provider,
                model,
                "scope-all (#468): wrote pair, updated_at preserved (#1367)"
            );
        }
        Ok(updated)
    }

    pub async fn find_session_by_title(&self, title: &str) -> Result<Option<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        repo.find_by_title(title).await
    }

    pub async fn find_session_by_channel_chat_key(&self, key: &str) -> Result<Option<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        repo.find_by_channel_chat_key(key).await
    }

    pub async fn find_session_by_title_suffix(&self, suffix: &str) -> Result<Option<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        repo.find_by_title_suffix(suffix).await
    }

    pub async fn release_channel_chat_key(&self, id: Uuid) -> Result<()> {
        let repo = SessionRepository::new(self.context.pool());
        repo.release_channel_chat_key(id)
            .await
            .context("Failed to release session chat key")
    }

    pub async fn get_most_recent_session(&self) -> Result<Option<Session>> {
        let repo = SessionRepository::new(self.context.pool());
        let options = SessionListOptions {
            include_archived: false,
            limit: Some(1),
            offset: 0,
            query: None,
            include_subagents: false,
        };

        let sessions = repo.list(options).await?;
        Ok(sessions.into_iter().next())
    }

    pub async fn count_sessions(&self) -> Result<i64> {
        let repo = SessionRepository::new(self.context.pool());
        repo.count(false).await.context("Failed to count sessions")
    }

    pub async fn count_archived_sessions(&self) -> Result<i64> {
        let repo = SessionRepository::new(self.context.pool());
        repo.count(true)
            .await
            .context("Failed to count archived sessions")
    }

    pub async fn prune_expired_subagent_sessions(&self, ttl_days: u32) -> Result<usize> {
        if ttl_days == 0 {
            return Ok(0);
        }
        let cutoff = Utc::now().timestamp() - (ttl_days as i64) * 86_400;
        let repo = SessionRepository::new(self.context.pool());
        let expired = repo
            .subagent_sessions_older_than(cutoff)
            .await
            .context("Failed to list expired sub-agent sessions")?;
        if expired.is_empty() {
            return Ok(0);
        }

        let mut pruned = 0usize;
        for id in expired {
            let archive = crate::utils::plan_files::archive_dir(id).await;
            crate::utils::plan_files::discard_plan(id).await;
            if archive.exists()
                && let Err(e) = std::fs::remove_dir_all(&archive)
            {
                tracing::warn!(
                    "Failed to remove archived plans for sub-agent session {id} at {}: {e}",
                    archive.display()
                );
            }
            match repo.purge(id).await {
                Ok(()) => pruned += 1,
                Err(e) => tracing::warn!("Failed to purge sub-agent session {id}: {e:#}"),
            }
        }
        if pruned > 0 {
            tracing::info!("Pruned {pruned} sub-agent session(s) older than {ttl_days} day(s)");
        }
        Ok(pruned)
    }
}
