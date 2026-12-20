// Fragment of the compat Store facade (split from store.rs; public API unchanged).
use super::*;

#[async_trait::async_trait]
impl crate::DesktopRepository for Store {
    forward_scoped_to!(desktop, DesktopRepository);

    async fn start_session(
        &self,
        session_id: &str,
        platform: &str,
        backend: &str,
        model_roles: &serde_json::Value,
    ) -> phoenix_core::Result<crate::desktop::DesktopSessionRow> {
        self.repositories
            .desktop
            .start_session(session_id, platform, backend, model_roles)
            .await
    }

    async fn session(
        &self,
        session_id: &str,
    ) -> phoenix_core::Result<Option<crate::desktop::DesktopSessionRow>> {
        self.repositories.desktop.session(session_id).await
    }

    async fn update_session_status(
        &self,
        session_id: &str,
        status: &str,
    ) -> phoenix_core::Result<crate::desktop::DesktopSessionRow> {
        self.repositories
            .desktop
            .update_session_status(session_id, status)
            .await
    }

    async fn end_session(
        &self,
        session_id: &str,
    ) -> phoenix_core::Result<crate::desktop::DesktopSessionRow> {
        self.repositories.desktop.end_session(session_id).await
    }

    async fn list_sessions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::desktop::DesktopSessionRow>> {
        self.repositories.desktop.list_sessions(limit).await
    }

    async fn record_observation(
        &self,
        session_id: &str,
        observation_id: i64,
        bounds: &serde_json::Value,
        monitors: &serde_json::Value,
        window: Option<&str>,
        artifact_ref: Option<&str>,
    ) -> phoenix_core::Result<crate::desktop::DesktopObservationRow> {
        self.repositories
            .desktop
            .record_observation(
                session_id,
                observation_id,
                bounds,
                monitors,
                window,
                artifact_ref,
            )
            .await
    }

    async fn list_observations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::desktop::DesktopObservationRow>> {
        self.repositories
            .desktop
            .list_observations(session_id, limit)
            .await
    }

    async fn record_action(
        &self,
        session_id: &str,
        observation_id: i64,
        action: &serde_json::Value,
        target: Option<&serde_json::Value>,
        outcome: &str,
        latency_ms: Option<i64>,
    ) -> phoenix_core::Result<crate::desktop::DesktopActionRow> {
        self.repositories
            .desktop
            .record_action(
                session_id,
                observation_id,
                action,
                target,
                outcome,
                latency_ms,
            )
            .await
    }

    async fn list_actions(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::desktop::DesktopActionRow>> {
        self.repositories
            .desktop
            .list_actions(session_id, limit)
            .await
    }

    async fn request_approval(
        &self,
        session_id: &str,
        review_id: i64,
        summary: &str,
        principal: &str,
    ) -> phoenix_core::Result<crate::desktop::DesktopApprovalRow> {
        self.repositories
            .desktop
            .request_approval(session_id, review_id, summary, principal)
            .await
    }

    async fn decide_approval(
        &self,
        session_id: &str,
        review_id: i64,
        decision: &str,
        principal: &str,
    ) -> phoenix_core::Result<crate::desktop::DesktopApprovalRow> {
        self.repositories
            .desktop
            .decide_approval(session_id, review_id, decision, principal)
            .await
    }

    async fn approval(
        &self,
        session_id: &str,
        review_id: i64,
    ) -> phoenix_core::Result<Option<crate::desktop::DesktopApprovalRow>> {
        self.repositories
            .desktop
            .approval(session_id, review_id)
            .await
    }

    async fn list_approvals(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::desktop::DesktopApprovalRow>> {
        self.repositories
            .desktop
            .list_approvals(session_id, limit)
            .await
    }

    async fn record_annotation(
        &self,
        session_id: &str,
        shapes: &serde_json::Value,
    ) -> phoenix_core::Result<crate::desktop::DesktopAnnotationRow> {
        self.repositories
            .desktop
            .record_annotation(session_id, shapes)
            .await
    }

    async fn list_annotations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::desktop::DesktopAnnotationRow>> {
        self.repositories
            .desktop
            .list_annotations(session_id, limit)
            .await
    }
}
