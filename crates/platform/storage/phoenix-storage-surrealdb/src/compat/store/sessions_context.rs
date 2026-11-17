// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::AssistantCompatRow> {
        self.repositories
            .assistants
            .create_assistant(model, name, instructions)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_assistants(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.list_assistants(limit).await
    }

    #[allow(unused_variables)]
    pub async fn get_assistant(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.get_assistant(compat_id).await
    }

    #[allow(unused_variables)]
    pub async fn delete_assistant(&self, compat_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .assistants
            .delete_assistant(compat_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn open_compat_thread(
        &self,
        assistant_id: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::CompatThreadRow> {
        self.repositories
            .assistants
            .open_compat_thread(assistant_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_compat_thread(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .get_compat_thread(compat_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_compat_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .list_compat_threads(limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> phoenix_core::Result<(String, String)> {
        self.repositories
            .assistants
            .add_compat_message(thread_id, role, text)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String, String)>> {
        self.repositories
            .assistants
            .list_compat_messages(thread_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> phoenix_core::Result<crate::assistants::CompatRunRow> {
        self.repositories
            .assistants
            .open_compat_run(thread_id, assistant_id, input)
            .await
    }

    #[allow(unused_variables)]
    pub async fn compat_run_state(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<(crate::assistants::CompatRunRow, String)>> {
        self.repositories
            .assistants
            .compat_run_state(compat_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_compat_runs(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatRunRow>> {
        self.repositories
            .assistants
            .list_compat_runs(thread_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn enqueue_delivery(
        &self,
        channel: &str,
        chat_id: &str,
        payload: &str,
        idempotency_key: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::OutboxEntry> {
        unavailable("enqueue_delivery")
    }

    #[allow(unused_variables)]
    pub async fn next_context_window_seq(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .next_context_window_seq(thread_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_context_window(
        &self,
        window: &crate::context_windows::ContextWindowRow,
        messages: &[crate::context_windows::ContextWindowMessageRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .context_windows
            .insert_context_window(window, messages)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .list_context_windows(thread_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_context_window(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window_at(thread_id, seq)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowMessageRow>> {
        self.repositories
            .context_windows
            .list_context_window_messages(window_id, offset, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_context_window_messages(
        &self,
        window_id: &str,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_context_window_messages(window_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<(Vec<crate::context_windows::ContextWindowHit>, &'static str)> {
        self.repositories
            .context_windows
            .search_context_window_messages(thread_id, query, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn register_session_peer(
        &self,
        peer: &crate::cross_session::SessionPeerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .register_session_peer(peer)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_session_peers(
        &self,
        only_bound: bool,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionPeerRow>> {
        self.repositories
            .cross_session
            .list_session_peers(only_bound)
            .await
    }

    #[allow(unused_variables)]
    pub async fn resolve_session_peer(
        &self,
        name: &str,
    ) -> phoenix_core::Result<crate::cross_session::PeerResolution> {
        self.repositories
            .cross_session
            .resolve_session_peer(name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn touch_session_peer(&self, name: &str, status: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .touch_session_peer(name, status)
            .await
    }

    #[allow(unused_variables)]
    pub async fn unregister_session_peer(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .unregister_session_peer(name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn reap_stale_session_peers(&self, older_than: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .reap_stale_session_peers(older_than)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_session_message(
        &self,
        message: &crate::cross_session::SessionMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .insert_session_message(message)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_session_messages(to_session_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_unread_session_messages(to_session_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_session_message_status(
        &self,
        id: &str,
        status: crate::cross_session::MessageStatus,
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .set_session_message_status(id, status, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn mark_session_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .mark_session_message_read(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn expire_held_session_messages(&self, now: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .expire_held_session_messages(now)
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_held_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .cross_session
            .count_held_session_messages(to_session_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn begin_side_effect(
        &self,
        run_id: Option<phoenix_core::RunId>,
        thread_id: Option<phoenix_core::ThreadId>,
        call_id: Option<&str>,
        tool: &str,
        level: &str,
        arguments: &str,
    ) -> phoenix_core::Result<crate::effects::SideEffect> {
        self.repositories
            .effects
            .begin(run_id, thread_id, call_id, tool, level, arguments)
            .await
    }

    #[allow(unused_variables)]
    pub async fn account_side_effect(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.effects.account(id).await
    }

    #[allow(unused_variables)]
    pub async fn mark_run_effects_unknown(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<i64> {
        self.repositories.effects.mark_run_unknown(run_id).await
    }

    #[allow(unused_variables)]
    pub async fn reconcile_side_effect(
        &self,
        id: &str,
        verdict: crate::effects::EffectVerdict,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::effects::SideEffect>> {
        self.repositories.effects.reconcile(id, verdict, note).await
    }

    #[allow(unused_variables)]
    pub async fn get_side_effect(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::effects::SideEffect>> {
        self.repositories.effects.get(id).await
    }

    #[allow(unused_variables)]
    pub async fn list_run_side_effects(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::effects::SideEffect>> {
        self.repositories.effects.list_run(run_id, limit).await
    }

    #[allow(unused_variables)]
    pub async fn list_unaccounted_side_effects(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::effects::SideEffect>> {
        self.repositories.effects.unaccounted(limit).await
    }

    #[allow(unused_variables)]
    pub async fn side_effect_summary(&self) -> phoenix_core::Result<crate::effects::EffectSummary> {
        self.repositories.effects.summary().await
    }

    #[allow(unused_variables)]
    pub async fn enqueue_mod_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModHold> {
        self.repositories
            .mods
            .enqueue_hold(command, arguments, rule_id, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn queue_message(
        &self,
        thread_id: phoenix_core::ThreadId,
        content: &str,
    ) -> phoenix_core::Result<crate::queue::QueuedMessage> {
        self.repositories
            .conversations
            .queue_message(thread_id, content)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_queued_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::queue::QueuedMessage>> {
        self.repositories
            .conversations
            .list_queued_messages(thread_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn take_queued_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::queue::QueuedMessage>> {
        self.repositories
            .conversations
            .take_queued_messages(thread_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn search_sessions(
        &self,
        request: &crate::search::SearchQuery,
    ) -> phoenix_core::Result<crate::search::SearchResults> {
        self.repositories
            .session_search
            .search_sessions(request)
            .await
    }

    #[allow(unused_variables)]
    pub async fn search_sessions_for_owner(
        &self,
        request: &crate::search::SearchQuery,
        owner_id: &str,
    ) -> phoenix_core::Result<crate::search::SearchResults> {
        unavailable("search_sessions_for_owner")
    }

    #[allow(unused_variables)]
    pub async fn rebuild_session_index(&self) -> phoenix_core::Result<usize> {
        unavailable("rebuild_session_index")
    }

#[async_trait::async_trait]
impl crate::AssistantRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn AssistantRepository> {
        self.repositories.assistants.scoped_to(owner_id)
    }
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::AssistantCompatRow> {
        self.repositories
            .assistants
            .create_assistant(model, name, instructions)
            .await
    }
    async fn list_assistants(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.list_assistants(limit).await
    }
    async fn get_assistant(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.get_assistant(compat_id).await
    }
    async fn delete_assistant(&self, compat_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .assistants
            .delete_assistant(compat_id)
            .await
    }
    async fn open_compat_thread(
        &self,
        assistant_id: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::CompatThreadRow> {
        self.repositories
            .assistants
            .open_compat_thread(assistant_id)
            .await
    }
    async fn get_compat_thread(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .get_compat_thread(compat_id)
            .await
    }
    async fn list_compat_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .list_compat_threads(limit)
            .await
    }
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> phoenix_core::Result<(String, String)> {
        self.repositories
            .assistants
            .add_compat_message(thread_id, role, text)
            .await
    }
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String, String)>> {
        self.repositories
            .assistants
            .list_compat_messages(thread_id, limit)
            .await
    }
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> phoenix_core::Result<crate::assistants::CompatRunRow> {
        self.repositories
            .assistants
            .open_compat_run(thread_id, assistant_id, input)
            .await
    }
    async fn list_compat_runs(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatRunRow>> {
        self.repositories
            .assistants
            .list_compat_runs(thread_id, limit)
            .await
    }
    async fn compat_run_state(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<(crate::assistants::CompatRunRow, String)>> {
        self.repositories
            .assistants
            .compat_run_state(compat_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ContextWindowRepository for Store {
    async fn next_context_window_seq(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .next_context_window_seq(thread_id)
            .await
    }
    async fn count_thread_messages(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_thread_messages(thread_id)
            .await
    }
    async fn insert_context_window(
        &self,
        window: &crate::context_windows::ContextWindowRow,
        messages: &[crate::context_windows::ContextWindowMessageRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .context_windows
            .insert_context_window(window, messages)
            .await
    }
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .list_context_windows(thread_id, limit)
            .await
    }
    async fn get_context_window(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window(id)
            .await
    }
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window_at(thread_id, seq)
            .await
    }
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowMessageRow>> {
        self.repositories
            .context_windows
            .list_context_window_messages(window_id, offset, limit)
            .await
    }
    async fn count_context_window_messages(&self, window_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_context_window_messages(window_id)
            .await
    }
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<(Vec<crate::context_windows::ContextWindowHit>, &'static str)> {
        self.repositories
            .context_windows
            .search_context_window_messages(thread_id, query, limit)
            .await
    }
    async fn prune_context_windows(
        &self,
        thread_id: &str,
        keep: usize,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .context_windows
            .prune_context_windows(thread_id, keep)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ConversationRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ConversationRepository> {
        self.repositories.conversations.scoped_to(owner_id)
    }
    async fn create_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .create_thread(id, title, workspace)
            .await
    }
    async fn get_thread(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<crate::ThreadRow>> {
        self.repositories.conversations.get_thread(id).await
    }
    async fn set_thread_bot(
        &self,
        id: phoenix_core::ThreadId,
        bot_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_bot(id, bot_id)
            .await
    }
    async fn list_threads(&self, limit: usize) -> phoenix_core::Result<Vec<crate::ThreadRow>> {
        self.repositories.conversations.list_threads(limit).await
    }
    async fn list_threads_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ThreadRow>> {
        self.repositories
            .conversations
            .list_threads_page(offset, limit)
            .await
    }
    async fn thread_mode(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<String> {
        self.repositories.conversations.thread_mode(id).await
    }
    async fn set_thread_mode(
        &self,
        id: phoenix_core::ThreadId,
        mode: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_mode(id, mode)
            .await
    }
    async fn thread_session_name(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .conversations
            .thread_session_name(id)
            .await
    }
    async fn set_thread_session_name(
        &self,
        id: phoenix_core::ThreadId,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_session_name(id, name)
            .await
    }
    async fn update_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .update_thread(id, title, workspace)
            .await
    }
    async fn fork_thread(
        &self,
        source: phoenix_core::ThreadId,
        new_id: phoenix_core::ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .fork_thread(source, new_id, name, at_message_id)
            .await
    }
    async fn delete_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        self.repositories.conversations.delete_thread(id).await
    }
    async fn insert_message(&self, message: &crate::MessageRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_message(message)
            .await
    }
    async fn list_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_messages(id, limit)
            .await
    }
    async fn list_recent_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_recent_messages(id, limit)
            .await
    }
    async fn list_run_messages(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_run_messages(run_id, limit)
            .await
    }
    async fn list_thread_state(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::ThreadStateRow>> {
        self.repositories.conversations.list_thread_state(id).await
    }
    async fn set_thread_state(
        &self,
        id: phoenix_core::ThreadId,
        key: &str,
        value: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .set_thread_state(id, key, value)
            .await
    }
    async fn list_thread_history(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ThreadHistoryRow>> {
        self.repositories
            .conversations
            .list_thread_history(id, limit)
            .await
    }
    async fn append_thread_history(
        &self,
        row: &crate::ThreadHistoryRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .conversations
            .append_thread_history(row)
            .await
    }
    async fn insert_thread_branch(&self, row: &crate::ThreadBranchRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_branch(row)
            .await
    }
    async fn insert_thread_artifact(
        &self,
        row: &crate::ThreadArtifactRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_artifact(row)
            .await
    }
    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadArtifactRow>> {
        self.repositories
            .conversations
            .list_thread_artifacts(thread_id, run_id)
            .await
    }
    async fn insert_thread_feedback(
        &self,
        row: &crate::ThreadFeedbackRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_feedback(row)
            .await
    }
    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadFeedbackRow>> {
        self.repositories
            .conversations
            .list_thread_feedback(thread_id, run_id)
            .await
    }
    async fn delete_thread_feedback(
        &self,
        thread_id: &str,
        feedback_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_feedback(thread_id, feedback_id)
            .await
    }
    async fn insert_thread_upload(&self, row: &crate::ThreadUploadRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_upload(row)
            .await
    }
    async fn list_thread_uploads(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadUploadRow>> {
        self.repositories
            .conversations
            .list_thread_uploads(thread_id)
            .await
    }
    async fn delete_thread_upload(
        &self,
        thread_id: &str,
        filename: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_upload(thread_id, filename)
            .await
    }
    async fn insert_thread_agent_message(
        &self,
        row: &crate::ThreadAgentMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_agent_message(row)
            .await
    }
    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadAgentMessageRow>> {
        self.repositories
            .conversations
            .list_thread_agent_messages(thread_id, agent)
            .await
    }
    async fn list_thread_suggestions(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadSuggestionRow>> {
        self.repositories
            .conversations
            .list_thread_suggestions(thread_id)
            .await
    }
    async fn insert_thread_scheduled_task(
        &self,
        row: &crate::ThreadScheduledTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_scheduled_task(row)
            .await
    }
    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadScheduledTaskRow>> {
        self.repositories
            .conversations
            .list_thread_scheduled_tasks(thread_id)
            .await
    }
    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .upsert_thread_agent_roster(thread_id, agent_name, role, status)
            .await
    }
    async fn list_thread_agent_roster(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadAgentRosterRow>> {
        self.repositories
            .conversations
            .list_thread_agent_roster(thread_id)
            .await
    }
    async fn queue_message(
        &self,
        id: phoenix_core::ThreadId,
        content: &str,
    ) -> phoenix_core::Result<crate::QueuedMessage> {
        self.repositories
            .conversations
            .queue_message(id, content)
            .await
    }
    async fn list_queued_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::QueuedMessage>> {
        self.repositories
            .conversations
            .list_queued_messages(id, limit)
            .await
    }
    async fn take_queued_messages(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::QueuedMessage>> {
        self.repositories
            .conversations
            .take_queued_messages(id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CrossSessionRepository for Store {
    fn supports_transcript_receipts(&self) -> bool {
        self.repositories
            .cross_session
            .supports_transcript_receipts()
    }

    async fn consume_session_message_into_history(
        &self,
        input_id: &str,
        message: &crate::MessageRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .consume_session_message_into_history(input_id, message)
            .await
    }

    async fn session_input_receipt(
        &self,
        input_id: &str,
    ) -> phoenix_core::Result<Option<crate::SessionInputReceipt>> {
        self.repositories
            .cross_session
            .session_input_receipt(input_id)
            .await
    }

    fn scoped_to(&self, _owner_id: &str) -> std::sync::Arc<dyn CrossSessionRepository> {
        self.repositories.cross_session.scoped_to(_owner_id)
    }
    async fn register_session_peer(
        &self,
        peer: &crate::cross_session::SessionPeerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .register_session_peer(peer)
            .await
    }
    async fn list_session_peers(
        &self,
        only_bound: bool,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionPeerRow>> {
        self.repositories
            .cross_session
            .list_session_peers(only_bound)
            .await
    }
    async fn resolve_session_peer(
        &self,
        name: &str,
    ) -> phoenix_core::Result<crate::cross_session::PeerResolution> {
        self.repositories
            .cross_session
            .resolve_session_peer(name)
            .await
    }
    async fn touch_session_peer(&self, name: &str, status: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .touch_session_peer(name, status)
            .await
    }
    async fn unregister_session_peer(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .unregister_session_peer(name)
            .await
    }
    async fn reap_stale_session_peers(&self, older_than: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .reap_stale_session_peers(older_than)
            .await
    }
    async fn insert_session_message(
        &self,
        message: &crate::cross_session::SessionMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .insert_session_message(message)
            .await
    }
    async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_session_messages(to_session_id, limit)
            .await
    }
    async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_unread_session_messages(to_session_id)
            .await
    }
    async fn set_session_message_status(
        &self,
        id: &str,
        status: crate::cross_session::MessageStatus,
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .set_session_message_status(id, status, reason)
            .await
    }
    async fn mark_session_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .mark_session_message_read(id)
            .await
    }
    async fn expire_held_session_messages(&self, now: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .expire_held_session_messages(now)
            .await
    }
    async fn count_held_session_messages(&self, to_session_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .cross_session
            .count_held_session_messages(to_session_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::PeerRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn PeerRepository> {
        self.repositories.peers.scoped_to(owner_id)
    }
    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .upsert_peer_identity(fingerprint, name, addresses)
            .await
    }
    async fn peer_identity(
        &self,
        fingerprint: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.peer_identity(fingerprint).await
    }
    async fn ensure_local_peer_identity(
        &self,
        _name: &str,
        _addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .ensure_local_peer_identity(_name, _addresses)
            .await
    }
    async fn list_peer_identities(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.list_peer_identities(limit).await
    }
    async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .create_peer_invite(suggested_name, created_by, ttl_secs)
            .await
    }
    async fn latest_open_peer_invite(
        &self,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.latest_open_peer_invite().await
    }
    async fn peer_invite_by_code(
        &self,
        code: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.peer_invite_by_code(code).await
    }
    async fn rotate_peer_invite(
        &self,
        _suggested_name: &str,
        _created_by: Option<&str>,
        _ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .rotate_peer_invite(_suggested_name, _created_by, _ttl_secs)
            .await
    }
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite(code, peer_id, peer_name)
            .await
    }
    async fn accept_peer_invite_with_identity(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        inbound_token: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite_with_identity(code, peer_id, peer_name, addresses, inbound_token)
            .await
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .pair_with_peer(peer_id, scope, hide_from_ui)
            .await
    }
    async fn establish_outbound_pairing(
        &self,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        scope: &str,
        hide_from_ui: bool,
        bearer: &str,
        conversation_owner: &str,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .establish_outbound_pairing(
                peer_id,
                peer_name,
                addresses,
                scope,
                hide_from_ui,
                bearer,
                conversation_owner,
            )
            .await
    }
    async fn peer_pairing(
        &self,
        peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerPairingRow>> {
        self.repositories.peers.peer_pairing(peer_id).await
    }
    async fn list_peer_pairings(&self) -> phoenix_core::Result<Vec<crate::peers::PeerPairingRow>> {
        self.repositories.peers.list_peer_pairings().await
    }
    async fn revoke_peer_pairing(&self, peer_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.peers.revoke_peer_pairing(peer_id).await
    }
    async fn bind_peer_inbound_token(
        &self,
        _peer_id: &str,
        _token: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .peers
            .bind_peer_inbound_token(_peer_id, _token)
            .await
    }
    async fn peer_for_inbound_token(&self, _token: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.peers.peer_for_inbound_token(_token).await
    }
    async fn peer_outbound_token(&self, _peer_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.peers.peer_outbound_token(_peer_id).await
    }
    async fn peer_conversation_owner(
        &self,
        _peer_id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .peers
            .peer_conversation_owner(_peer_id)
            .await
    }
    async fn bind_peer_conversation_owner(
        &self,
        _peer_id: &str,
        _owner_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .peers
            .bind_peer_conversation_owner(_peer_id, _owner_id)
            .await
    }
    async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::peers::PeerReceiptRow> {
        self.repositories
            .peers
            .record_peer_receipt(message_id, to_peer_id, state, detail)
            .await
    }
    async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerReceiptRow>> {
        self.repositories
            .peers
            .peer_receipt(message_id, to_peer_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::SessionSearchRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SessionSearchRepository> {
        self.repositories.session_search.scoped_to(owner_id)
    }
    async fn search_sessions(
        &self,
        request: &crate::SearchQuery,
    ) -> phoenix_core::Result<crate::SearchResults> {
        self.repositories
            .session_search
            .search_sessions(request)
            .await
    }
}

#[async_trait::async_trait]
impl crate::SessionSnapshotRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SessionSnapshotRepository> {
        self.repositories.session_snapshots.scoped_to(owner_id)
    }
    async fn save_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        version: i64,
        state: &str,
    ) -> phoenix_core::Result<crate::session_snapshot::SessionSnapshot> {
        self.repositories
            .session_snapshots
            .save_snapshot(session_id, goal_id, version, state)
            .await
    }
    async fn current_snapshot(
        &self,
        session_id: &str,
    ) -> phoenix_core::Result<Option<crate::session_snapshot::SessionSnapshot>> {
        self.repositories
            .session_snapshots
            .current_snapshot(session_id)
            .await
    }
    async fn list_snapshots(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::session_snapshot::SessionSnapshot>> {
        self.repositories
            .session_snapshots
            .list_snapshots(session_id, limit)
            .await
    }
    async fn record_import(
        &self,
        adapter: &str,
        external_id: Option<&str>,
        normalized_state: &str,
        findings: &[String],
    ) -> phoenix_core::Result<crate::session_snapshot::ImportRecord> {
        self.repositories
            .session_snapshots
            .record_import(adapter, external_id, normalized_state, findings)
            .await
    }
    async fn resolve_import(
        &self,
        import_id: &str,
        decision: &str,
    ) -> phoenix_core::Result<crate::session_snapshot::ImportRecord> {
        self.repositories
            .session_snapshots
            .resolve_import(import_id, decision)
            .await
    }
}
