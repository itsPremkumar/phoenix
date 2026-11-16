use super::failure_window;
use super::types::*;
use crate::provider::Provider;
use crate::tools::ToolRegistry;
use crate::shim::services::ServiceContext;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

pub(super) const RECENT_PATHS_CAP: usize = 12;

type ManualSwitchPin = (u64, Arc<dyn Provider>, String);

#[derive(Clone)]
pub struct BrainRebuild {
    inner: Arc<BrainRebuildInner>,
}

struct BrainRebuildInner {
    loader: crate::prompt_builder::BrainLoader,
    runtime_info: Option<crate::prompt_builder::RuntimeInfo>,
    core: bool,
    lazy_tools: bool,
    headless: std::sync::Arc<std::sync::atomic::AtomicBool>,
    live_cwd: Option<Arc<std::sync::RwLock<std::path::PathBuf>>>,
    cache: std::sync::RwLock<BrainCache>,
}

struct BrainCache {
    mtime: std::time::SystemTime,
    cwd: Option<std::path::PathBuf>,
    dir_mtime: Option<std::time::SystemTime>,
    rendered: String,
}

impl BrainRebuild {
    pub fn new(
        loader: crate::prompt_builder::BrainLoader,
        runtime_info: Option<crate::prompt_builder::RuntimeInfo>,
        core: bool,
        lazy_tools: bool,
        seed: String,
        live_cwd: Option<Arc<std::sync::RwLock<std::path::PathBuf>>>,
        headless: bool,
    ) -> Self {
        let mtime = loader.brain_files_mtime();
        let cwd = live_cwd
            .as_ref()
            .and_then(|h| h.read().ok().map(|p| p.clone()));
        let dir_mtime = cwd
            .as_deref()
            .and_then(crate::directives::directives_mtime);
        Self {
            inner: Arc::new(BrainRebuildInner {
                loader,
                runtime_info,
                core,
                lazy_tools,
                headless: Arc::new(std::sync::atomic::AtomicBool::new(headless)),
                live_cwd,
                cache: std::sync::RwLock::new(BrainCache {
                    mtime,
                    cwd,
                    dir_mtime,
                    rendered: seed,
                }),
            }),
        }
    }

    pub fn set_headless(&mut self, headless: bool) {
        self.inner
            .headless
            .store(headless, std::sync::atomic::Ordering::SeqCst);
        let mut cache = self.inner.cache.write().expect("brain cache lock poisoned");
        cache.mtime = std::time::SystemTime::UNIX_EPOCH;
    }

    pub fn render(&self) -> String {
        let i = &self.inner;
        let latest = i.loader.brain_files_mtime();
        let cwd = i
            .live_cwd
            .as_ref()
            .and_then(|h| h.read().ok().map(|p| p.clone()));
        let dir_mtime = cwd
            .as_deref()
            .and_then(crate::directives::directives_mtime);
        {
            let cache = i.cache.read().expect("brain cache lock poisoned");
            if latest <= cache.mtime && cwd == cache.cwd && dir_mtime <= cache.dir_mtime {
                return cache.rendered.clone();
            }
        }
        let runtime_info = self.effective_runtime_info(cwd.as_deref());
        let mut brain = if i.core {
            i.loader.build_core_brain(runtime_info.as_ref())
        } else {
            i.loader.build_system_brain(runtime_info.as_ref())
        };
        if i.lazy_tools {
            brain.push_str(&crate::tools::catalog::tool_access_prompt(
                i.headless.load(std::sync::atomic::Ordering::SeqCst),
            ));
        }
        let mut cache = i.cache.write().expect("brain cache lock poisoned");
        *cache = BrainCache {
            mtime: latest,
            cwd,
            dir_mtime,
            rendered: brain.clone(),
        };
        brain
    }

    fn effective_runtime_info(
        &self,
        cwd: Option<&std::path::Path>,
    ) -> Option<crate::prompt_builder::RuntimeInfo> {
        match (self.inner.runtime_info.clone(), cwd) {
            (Some(mut ri), Some(path)) => {
                ri.working_directory = Some(crate::tools::error::collapse_home(path));
                Some(ri)
            }
            (other, _) => other,
        }
    }
}

pub struct AgentService {
    pub(super) provider: std::sync::RwLock<Arc<dyn Provider>>,

    pub(super) session_providers: std::sync::RwLock<HashMap<Uuid, Arc<dyn Provider>>>,

    pub(super) guest_sessions: std::sync::RwLock<std::collections::HashSet<Uuid>>,

    pub(super) session_models: std::sync::RwLock<HashMap<Uuid, String>>,

    pub(super) manual_switch: std::sync::RwLock<HashMap<Uuid, ManualSwitchPin>>,

    pub(super) plan_mode_swap:
        std::sync::RwLock<HashMap<Uuid, super::plan_mode_provider::PlanModeSwap>>,

    pub(super) session_context_limits: std::sync::RwLock<HashMap<Uuid, u32>>,

    pub(super) session_primary_failure_streak:
        std::sync::RwLock<HashMap<Uuid, Vec<std::time::Instant>>>,

    pub(super) active_skills: std::sync::RwLock<HashMap<Uuid, HashSet<String>>>,

    pub(super) session_pressure_warned: std::sync::RwLock<HashMap<Uuid, bool>>,
    pub(super) last_compaction_elapsed: std::sync::RwLock<HashMap<Uuid, std::time::Duration>>,

    pub(super) background_compaction: bool,
    pub(super) pending_compactions:
        std::sync::Mutex<HashMap<Uuid, super::compaction::PendingCompaction>>,

    pub(super) session_outgoing_text_ring:
        std::sync::RwLock<HashMap<Uuid, super::announcement_loop::OutgoingTextRing>>,

    pub(super) tool_health_cache:
        std::sync::Arc<std::sync::RwLock<super::feedback::ToolHealthCache>>,

    pub(super) context: ServiceContext,

    pub(super) tool_registry: Arc<ToolRegistry>,

    pub(crate) max_tool_iterations: usize,

    pub(super) default_system_brain: Option<String>,

    pub(super) brain_rebuild: Option<BrainRebuild>,

    pub(super) auto_approve_tools: bool,
    pub(super) audit_recording: bool,
    pub(super) claude_turn_tasks: std::sync::Mutex<super::background_tasks::ClaudeTurnTasks>,

    pub(super) headless: bool,

    pub(super) silent_compaction: bool,

    pub(super) lazy_tools: bool,

    pub(super) max_concurrent: usize,

    pub(super) context_limit: u32,

    pub(super) max_tokens: u32,

    pub(super) approval_callback: Option<ApprovalCallback>,

    pub(super) progress_callback: Option<ProgressCallback>,

    pub(super) message_queue_callback: Option<MessageQueueCallback>,

    pub(super) message_enqueue_callback: Option<super::types::MessageEnqueueCallback>,

    pub(super) background_manager:
        Option<std::sync::Arc<super::background_tasks::BackgroundTaskManager>>,

    pub(super) sudo_callback: Option<SudoCallback>,

    pub(super) ssh_callback: Option<SshPasswordCallback>,

    pub(super) working_directory: Arc<std::sync::RwLock<std::path::PathBuf>>,

    pub(super) session_working_dirs:
        std::sync::RwLock<HashMap<Uuid, Arc<std::sync::RwLock<std::path::PathBuf>>>>,

    pub(super) brain_path: Option<std::path::PathBuf>,

    pub(super) session_updated_tx:
        Option<tokio::sync::mpsc::UnboundedSender<super::types::ChannelSessionEvent>>,

    pub(super) fallback_providers: std::sync::RwLock<Vec<Arc<dyn Provider>>>,

    pub(super) subagent_manager: Option<Arc<crate::tools::subagent::SubAgentManager>>,

    pub(super) channel_manager: Option<Arc<crate::channels::ChannelManager>>,

    pub(super) plan_session_override: Option<Uuid>,

    pub(super) plan_gate_exempt: bool,
}

impl AgentService {
    pub async fn new(
        provider: Arc<dyn Provider>,
        context: ServiceContext,
        config: &crate::config::Config,
    ) -> Self {
        Self {
            provider: std::sync::RwLock::new(provider),
            session_providers: std::sync::RwLock::new(HashMap::new()),
            guest_sessions: std::sync::RwLock::new(std::collections::HashSet::new()),
            session_models: std::sync::RwLock::new(HashMap::new()),
            manual_switch: std::sync::RwLock::new(HashMap::new()),
            plan_mode_swap: std::sync::RwLock::new(HashMap::new()),
            session_context_limits: std::sync::RwLock::new(HashMap::new()),
            session_primary_failure_streak: std::sync::RwLock::new(HashMap::new()),
            active_skills: {
                crate::tools::seen_skills::hydrate_from_db();
                std::sync::RwLock::new(HashMap::new())
            },
            session_pressure_warned: std::sync::RwLock::new(HashMap::new()),
            last_compaction_elapsed: std::sync::RwLock::new(HashMap::new()),
            session_outgoing_text_ring: std::sync::RwLock::new(HashMap::new()),
            tool_health_cache: std::sync::Arc::new(std::sync::RwLock::new(
                super::feedback::ToolHealthCache::default(),
            )),
            context,
            tool_registry: {
                let mut registry = ToolRegistry::new();
                registry.set_skill_gate_enabled(config.agent.skill_glob_gate);
                registry.set_plan_gate_after_tool_calls(config.agent.plan_gate_after_tool_calls);
                Arc::new(registry)
            },
            max_tool_iterations: 0,
            default_system_brain: None,
            brain_rebuild: None,
            auto_approve_tools: crate::utils::approval::policy_auto_approves(
                &config.agent.approval_policy,
            ),
            audit_recording: config.features.audit_recording,
            claude_turn_tasks: std::sync::Mutex::default(),
            headless: false,
            silent_compaction: config.agent.silent_compaction,
            background_compaction: config.agent.background_compaction,
            pending_compactions: std::sync::Mutex::new(HashMap::new()),
            lazy_tools: config.agent.lazy_tools,
            max_concurrent: (config.agent.max_concurrent as usize).max(1),
            context_limit: config.agent.context_limit,
            max_tokens: config.agent.max_tokens,
            approval_callback: None,
            progress_callback: None,
            message_queue_callback: None,
            message_enqueue_callback: None,
            background_manager: None,
            sudo_callback: None,
            ssh_callback: None,
            session_working_dirs: std::sync::RwLock::new(HashMap::new()),
            working_directory: Arc::new(std::sync::RwLock::new(crate::utils::cwd::launch_cwd())),
            brain_path: None,
            session_updated_tx: None,
            fallback_providers: std::sync::RwLock::new(
                Self::build_fallback_providers(config).await,
            ),
            subagent_manager: None,
            channel_manager: None,
            plan_session_override: None,
            plan_gate_exempt: false,
        }
    }

    pub async fn new_for_test(provider: Arc<dyn Provider>, context: ServiceContext) -> Self {
        let mut config = crate::config::Config::default();
        config.agent.approval_policy = "ask".to_string();
        Self::new(provider, context, &config).await
    }

    #[doc(hidden)]
    pub fn set_fallback_providers_for_test(&self, providers: Vec<Arc<dyn Provider>>) {
        *self
            .fallback_providers
            .write()
            .expect("fallback_providers lock poisoned") = providers;
    }

    pub fn fallback_chain_snapshot(&self) -> Vec<Arc<dyn Provider>> {
        self.fallback_providers
            .read()
            .expect("fallback_providers lock poisoned")
            .clone()
    }

    pub async fn reload_fallback_providers(&self, config: &crate::config::Config) {
        let rebuilt = Self::build_fallback_providers(config).await;
        let names: Vec<String> = rebuilt.iter().map(|p| p.name().to_string()).collect();
        match self.fallback_providers.write() {
            Ok(mut slot) => {
                let previous: Vec<String> = slot.iter().map(|p| p.name().to_string()).collect();
                *slot = rebuilt;
                if previous == names {
                    tracing::debug!(
                        "ConfigWatcher: fallback chain unchanged ([{}])",
                        names.join(", ")
                    );
                } else {
                    tracing::info!(
                        "ConfigWatcher: fallback chain reloaded — [{}] (was [{}])",
                        names.join(", "),
                        previous.join(", ")
                    );
                }
            }
            Err(e) => tracing::warn!(
                "ConfigWatcher: fallback chain NOT reloaded, lock poisoned: {e} — \
                 the running chain stays [{}]",
                names.join(", ")
            ),
        }
    }

    pub fn context(&self) -> &ServiceContext {
        &self.context
    }

    pub fn context_limit(&self) -> u32 {
        self.provider()
            .configured_context_window()
            .unwrap_or(self.context_limit)
    }

    pub fn audit_recording_enabled(&self) -> bool {
        self.audit_recording
    }

    pub fn context_limit_for_session(&self, session_id: Uuid) -> u32 {
        if let Ok(map) = self.session_context_limits.read()
            && let Some(&cw) = map.get(&session_id)
        {
            return cw;
        }
        if let Some(cw) = self
            .provider_for_session(session_id)
            .configured_context_window()
        {
            return cw;
        }
        self.context_limit()
    }

    pub fn max_tokens(&self) -> u32 {
        self.max_tokens
    }

    pub(super) fn request_max_tokens_for_session(&self, session_id: Uuid) -> u32 {
        super::request_budget::bounded_output_tokens(
            self.max_tokens,
            self.context_limit_for_session(session_id),
        )
    }

    pub fn tool_registry(&self) -> &Arc<ToolRegistry> {
        &self.tool_registry
    }

    pub fn progress_callback(&self) -> &Option<ProgressCallback> {
        &self.progress_callback
    }

    pub fn message_queue_callback(&self) -> &Option<MessageQueueCallback> {
        &self.message_queue_callback
    }

    pub fn sudo_callback(&self) -> &Option<SudoCallback> {
        &self.sudo_callback
    }

    pub fn ssh_callback(&self) -> &Option<SshPasswordCallback> {
        &self.ssh_callback
    }

    pub fn working_directory(&self) -> &Arc<std::sync::RwLock<std::path::PathBuf>> {
        &self.working_directory
    }

    pub fn brain_path(&self) -> &Option<std::path::PathBuf> {
        &self.brain_path
    }

    pub fn with_system_brain(mut self, prompt: String) -> Self {
        self.default_system_brain = Some(prompt);
        self
    }

    pub fn with_brain_rebuild(
        mut self,
        loader: crate::prompt_builder::BrainLoader,
        runtime_info: Option<crate::prompt_builder::RuntimeInfo>,
        core: bool,
        lazy_tools: bool,
    ) -> Self {
        let seed = self.default_system_brain.clone().unwrap_or_default();
        let live_cwd = Some(Arc::clone(&self.working_directory));
        let headless = self.headless;
        self.brain_rebuild = Some(BrainRebuild::new(
            loader,
            runtime_info,
            core,
            lazy_tools,
            seed,
            live_cwd,
            headless,
        ));
        self
    }

    pub fn with_brain_rebuild_handle(mut self, handle: BrainRebuild) -> Self {
        self.brain_rebuild = Some(handle);
        self
    }

    pub fn brain_rebuild(&self) -> Option<BrainRebuild> {
        self.brain_rebuild.clone()
    }

    pub fn brain_workspace_path(&self) -> Option<std::path::PathBuf> {
        self.brain_rebuild
            .as_ref()
            .map(|r| r.inner.loader.workspace_path().to_path_buf())
    }

    pub(super) fn live_system_brain(&self) -> Option<String> {
        match &self.brain_rebuild {
            Some(rebuild) => Some(rebuild.render()),
            None => self.default_system_brain.clone(),
        }
    }

    pub(super) fn live_system_brain_for_session(&self, session_id: Uuid) -> Option<String> {
        let brain = self.live_system_brain()?;
        let model = self.provider_model_for_session(session_id);
        let provider = self.provider_name_for_session(session_id);
        let brain = crate::prompt_builder::override_runtime_model_provider(
            &brain, &model, &provider,
        );
        let wd = crate::tools::error::collapse_home(
            &self.get_working_directory_for_session(session_id),
        );
        let brain = crate::prompt_builder::override_runtime_working_directory(&brain, &wd);
        let brain = if self.headless {
            crate::prompt_builder::strip_followup_suggestions(&brain)
        } else {
            brain
        };
        #[cfg(feature = "telegram")]
        let telegram_bound = self.channel_manager.as_ref().is_some_and(|mgr| {
            !matches!(
                mgr.telegram().channel_ownership_of(session_id),
                super::session_routes::ChannelOwnership::Unknown
            )
        });
        #[cfg(not(feature = "telegram"))]
        let telegram_bound = false;
        let channel_bound = super::session_routes::session_is_channel_bound(session_id);
        let brain = crate::prompt_builder::inject_channel_capabilities(
            &brain,
            telegram_bound,
            channel_bound,
        );
        Some(brain)
    }

    pub fn with_max_tool_iterations(mut self, max: usize) -> Self {
        self.max_tool_iterations = max;
        self
    }

    pub fn with_tool_registry(mut self, registry: Arc<ToolRegistry>) -> Self {
        self.tool_registry = registry;
        self
    }

    pub fn auto_approves_tools(&self) -> bool {
        self.auto_approve_tools
    }

    pub fn with_auto_approve_tools(mut self, auto_approve: bool) -> Self {
        self.auto_approve_tools |= auto_approve;
        self
    }

    pub fn with_headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        if let Some(rebuild) = self.brain_rebuild.as_mut() {
            rebuild.set_headless(headless);
        }
        self
    }

    pub fn with_approval_callback(mut self, callback: Option<ApprovalCallback>) -> Self {
        self.approval_callback = callback;
        self
    }

    pub fn with_progress_callback(mut self, callback: Option<ProgressCallback>) -> Self {
        self.progress_callback = callback;
        self
    }

    pub fn with_message_queue_callback(mut self, callback: Option<MessageQueueCallback>) -> Self {
        self.message_queue_callback = callback;
        self
    }

    pub fn with_message_enqueue_callback(
        mut self,
        callback: Option<super::types::MessageEnqueueCallback>,
    ) -> Self {
        self.background_manager = callback
            .clone()
            .map(|_cb| std::sync::Arc::new(super::background_tasks::BackgroundTaskManager::new()));
        self.message_enqueue_callback = callback;
        self
    }

    pub fn with_existing_background_manager(
        mut self,
        manager: Option<std::sync::Arc<super::background_tasks::BackgroundTaskManager>>,
        enqueue: Option<super::types::MessageEnqueueCallback>,
    ) -> Self {
        self.background_manager = manager;
        self.message_enqueue_callback = enqueue;
        self
    }

    pub fn background_manager(
        &self,
    ) -> Option<std::sync::Arc<super::background_tasks::BackgroundTaskManager>> {
        self.background_manager.clone()
    }

    pub fn message_enqueue_callback(&self) -> Option<super::types::MessageEnqueueCallback> {
        self.message_enqueue_callback.clone()
    }

    pub fn enqueue_session_message(
        &self,
        session_id: Uuid,
        message: super::types::QueuedUserMessage,
    ) -> bool {
        match self.message_enqueue_callback.as_ref() {
            Some(cb) => {
                cb(session_id, message);
                true
            }
            None => {
                tracing::warn!(
                    "enqueue_session_message: no enqueue callback wired for this surface; \
                     dropping resume for session {session_id}"
                );
                false
            }
        }
    }

    pub fn with_sudo_callback(mut self, callback: Option<SudoCallback>) -> Self {
        self.sudo_callback = callback;
        self
    }

    pub fn with_ssh_callback(mut self, callback: Option<SshPasswordCallback>) -> Self {
        self.ssh_callback = callback;
        self
    }

    pub fn with_subagent_manager(
        mut self,
        manager: Arc<crate::tools::subagent::SubAgentManager>,
    ) -> Self {
        self.subagent_manager = Some(manager);
        self
    }

    pub fn with_channel_manager(mut self, manager: Arc<crate::channels::ChannelManager>) -> Self {
        self.channel_manager = Some(manager);
        self
    }

    pub fn channel_manager(&self) -> Option<Arc<crate::channels::ChannelManager>> {
        self.channel_manager.clone()
    }

    pub fn subagent_manager(&self) -> Option<Arc<crate::tools::subagent::SubAgentManager>> {
        self.subagent_manager.clone()
    }

    pub fn plan_gate_exempt(&self) -> bool {
        self.plan_gate_exempt
    }

    pub fn headless(&self) -> bool {
        self.headless
    }

    pub fn with_plan_session_override(mut self, plan_session: Option<Uuid>) -> Self {
        self.plan_session_override = plan_session;
        self
    }

    pub fn with_plan_gate_exempt(mut self, exempt: bool) -> Self {
        self.plan_gate_exempt = exempt;
        self
    }

    pub fn with_working_directory(self, working_directory: std::path::PathBuf) -> Self {
        *self
            .working_directory
            .write()
            .expect("working_directory lock poisoned") = working_directory;
        self
    }

    pub fn get_working_directory(&self) -> std::path::PathBuf {
        self.working_directory
            .read()
            .expect("working_directory lock poisoned")
            .clone()
    }

    pub fn set_working_directory(&self, path: std::path::PathBuf) {
        *self
            .working_directory
            .write()
            .expect("working_directory lock poisoned") = path;
    }

    pub fn shared_working_directory(&self) -> Arc<std::sync::RwLock<std::path::PathBuf>> {
        Arc::clone(&self.working_directory)
    }

    pub fn working_dir_handle_for_session(
        &self,
        session_id: Uuid,
    ) -> Arc<std::sync::RwLock<std::path::PathBuf>> {
        if let Some(handle) = self
            .session_working_dirs
            .read()
            .expect("session_working_dirs lock poisoned")
            .get(&session_id)
        {
            return Arc::clone(handle);
        }
        let seed = self.get_working_directory();
        let mut map = self
            .session_working_dirs
            .write()
            .expect("session_working_dirs lock poisoned");
        Arc::clone(
            map.entry(session_id)
                .or_insert_with(|| Arc::new(std::sync::RwLock::new(seed))),
        )
    }

    pub fn peek_working_directory_for_session(
        &self,
        session_id: Uuid,
    ) -> Option<std::path::PathBuf> {
        self.session_working_dirs
            .read()
            .expect("session_working_dirs lock poisoned")
            .get(&session_id)
            .map(|handle| {
                handle
                    .read()
                    .expect("session working_directory lock poisoned")
                    .clone()
            })
    }

    pub fn get_working_directory_for_session(&self, session_id: Uuid) -> std::path::PathBuf {
        self.peek_working_directory_for_session(session_id)
            .unwrap_or_else(|| self.get_working_directory())
    }

    pub fn set_working_directory_for_session(&self, session_id: Uuid, path: std::path::PathBuf) {
        *self
            .working_dir_handle_for_session(session_id)
            .write()
            .expect("session working_directory lock poisoned") = path.clone();
        self.set_working_directory(path);
    }

    pub fn session_working_dir_unset(&self, session_id: Uuid) -> bool {
        !self
            .session_working_dirs
            .read()
            .expect("session_working_dirs lock poisoned")
            .contains_key(&session_id)
    }

    pub(crate) async fn restore_persisted_working_directory(&self, session_id: Uuid) {
        if !self.session_working_dir_unset(session_id) {
            return;
        }
        let persisted = crate::services::SessionService::new(self.context.clone())
            .get_session(session_id)
            .await;
        match persisted {
            Ok(Some(session)) => {
                if let Some(dir) =
                    super::session_cwd::restorable_cwd(session.working_directory.as_deref())
                {
                    tracing::info!(
                        "Restored session {} working directory: {}",
                        session_id,
                        dir.display()
                    );
                    self.set_session_only_working_directory(session_id, dir);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(
                error = %e,
                "failed to load session {session_id} for working-directory restore"
            ),
        }
    }

    pub fn set_session_only_working_directory(&self, session_id: Uuid, path: std::path::PathBuf) {
        *self
            .working_dir_handle_for_session(session_id)
            .write()
            .expect("session working_directory lock poisoned") = path;
    }

    pub fn with_brain_path(mut self, brain_path: std::path::PathBuf) -> Self {
        self.brain_path = Some(brain_path);
        self
    }

    pub fn with_session_updated_tx(
        mut self,
        tx: tokio::sync::mpsc::UnboundedSender<super::types::ChannelSessionEvent>,
    ) -> Self {
        self.session_updated_tx = Some(tx);
        self
    }

    pub fn session_updated_tx(
        &self,
    ) -> Option<tokio::sync::mpsc::UnboundedSender<super::types::ChannelSessionEvent>> {
        self.session_updated_tx.clone()
    }

    pub fn provider_name(&self) -> String {
        let p = self.provider.read().expect("provider lock poisoned");
        p.active_subprovider_name()
            .unwrap_or_else(|| p.name().to_string())
    }

    pub fn system_brain(&self) -> Option<&String> {
        self.default_system_brain.as_ref()
    }

    pub fn base_context_tokens_raw(&self) -> u32 {
        use crate::tokenizer::count_tokens;
        let system_tokens = self
            .default_system_brain
            .as_deref()
            .map(count_tokens)
            .unwrap_or(0);
        let tool_tokens = self.actual_tool_schema_tokens();
        (system_tokens + tool_tokens) as u32
    }

    pub fn base_context_tokens(&self) -> u32 {
        0
    }

    pub fn provider_model(&self) -> String {
        let p = self.provider.read().expect("provider lock poisoned");
        p.active_subprovider_model()
            .unwrap_or_else(|| p.default_model().to_string())
    }

    pub fn supported_models(&self) -> Vec<String> {
        self.provider
            .read()
            .expect("provider lock poisoned")
            .supported_models()
    }

    pub async fn fetch_models(&self) -> Vec<String> {
        let provider = self
            .provider
            .read()
            .expect("provider lock poisoned")
            .clone();
        provider.fetch_models().await
    }

    pub fn provider(&self) -> Arc<dyn Provider> {
        self.provider
            .read()
            .expect("provider lock poisoned")
            .clone()
    }

    pub fn swap_provider(&self, new_provider: Arc<dyn Provider>) {
        *self.provider.write().expect("provider lock poisoned") = new_provider;
    }

    pub fn provider_for_session(&self, session_id: Uuid) -> Arc<dyn Provider> {
        if let Ok(map) = self.session_providers.read()
            && let Some(p) = map.get(&session_id)
        {
            return p.clone();
        }
        self.provider
            .read()
            .expect("provider lock poisoned")
            .clone()
    }

    pub fn mark_guest_session(&self, session_id: Uuid) {
        self.guest_sessions
            .write()
            .expect("guest session lock poisoned")
            .insert(session_id);
    }

    pub fn is_guest_session(&self, session_id: Uuid) -> bool {
        self.guest_sessions
            .read()
            .map(|set| set.contains(&session_id))
            .unwrap_or(false)
    }

    pub(crate) async fn apply_plan_mode_provider(&self, session_id: Uuid) {
        let state = crate::utils::plan_files::plan_mode_state(session_id).await;
        let config = match crate::config::Config::load() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(
                    "Could not load config to resolve plan-mode provider for session {session_id}: {e}"
                );
                return;
            }
        };
        let desired = super::plan_mode_provider::normalized_override_for(state, &config);

        let current_provider = self.provider_for_session(session_id);
        let current_name = current_provider.name().to_string();
        let current_model = self.provider_model_for_session(session_id);

        let Some(over) = desired else {
            self.restore_from_plan_mode(session_id, &config, &current_name, &current_model)
                .await;
            return;
        };

        let target_name = over
            .provider
            .clone()
            .unwrap_or_else(|| current_name.clone());

        if target_name == current_name {
            let Some(target_model) = over.model.clone() else {
                return;
            };
            if target_model == current_model {
                return;
            }
            self.record_plan_mode_swap(
                session_id,
                &current_name,
                &current_model,
                &target_name,
                &target_model,
            );
            self.set_session_model(session_id, target_model.clone());
            tracing::info!(
                "Plan-mode routing ({state:?}) for session {session_id}: model {current_model} -> {target_model} on {current_name}"
            );
            return;
        }

        let provider =
            match crate::provider::create_provider_by_name(&config, &target_name).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        "Plan-mode provider '{target_name}' failed to create ({e:#}) for session \
                         {session_id} — staying on '{current_name}'"
                    );
                    return;
                }
            };
        let target_model = over
            .model
            .clone()
            .unwrap_or_else(|| provider.default_model().to_string());
        self.record_plan_mode_swap(
            session_id,
            &current_name,
            &current_model,
            &target_name,
            &target_model,
        );
        self.swap_provider_for_session(session_id, provider, target_model.clone());
        tracing::info!(
            "Plan-mode routing ({state:?}) for session {session_id}: {current_name}/{current_model} \
             -> {target_name}/{target_model}"
        );
    }

    fn record_plan_mode_swap(
        &self,
        session_id: Uuid,
        original_provider: &str,
        original_model: &str,
        applied_provider: &str,
        applied_model: &str,
    ) {
        if let Ok(mut map) = self.plan_mode_swap.write() {
            map.entry(session_id)
                .and_modify(|s| {
                    s.applied_provider = applied_provider.to_string();
                    s.applied_model = applied_model.to_string();
                })
                .or_insert_with(|| super::plan_mode_provider::PlanModeSwap {
                    original_provider: original_provider.to_string(),
                    original_model: original_model.to_string(),
                    applied_provider: applied_provider.to_string(),
                    applied_model: applied_model.to_string(),
                });
        }
    }

    async fn restore_from_plan_mode(
        &self,
        session_id: Uuid,
        config: &crate::config::Config,
        current_name: &str,
        current_model: &str,
    ) {
        let Some(swap) = self
            .plan_mode_swap
            .write()
            .ok()
            .and_then(|mut m| m.remove(&session_id))
        else {
            return;
        };
        if !swap.still_applied(current_name, current_model) {
            tracing::info!(
                "Plan-mode routing ended for session {session_id}: provider is now \
                 {current_name}/{current_model}, not the {}/{} that was installed — \
                 leaving the current pick in place",
                swap.applied_provider,
                swap.applied_model
            );
            return;
        }
        match crate::provider::create_provider_by_name(config, &swap.original_provider).await
        {
            Ok(provider) => {
                self.swap_provider_for_session(session_id, provider, swap.original_model.clone());
                tracing::info!(
                    "Plan-mode routing ended for session {session_id}: restored {}/{}",
                    swap.original_provider,
                    swap.original_model
                );
            }
            Err(e) => {
                tracing::warn!(
                    "Plan-mode routing ended for session {session_id} but the original provider \
                     '{}' could not be rebuilt ({e:#}) — session stays on {current_name}",
                    swap.original_provider
                );
            }
        }
    }

    pub async fn ensure_session_provider_restored(
        &self,
        session_id: Uuid,
        saved_provider: Option<&str>,
        saved_model: Option<&str>,
    ) {
        let Some(saved) = saved_provider else {
            return;
        };
        if self
            .session_providers
            .read()
            .map(|m| m.contains_key(&session_id))
            .unwrap_or(false)
        {
            return;
        }
        if saved == self.provider_name() {
            return;
        }
        let config = match crate::config::Config::load() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(
                    "Could not load config to restore provider '{saved}' for session {session_id}: {e}"
                );
                return;
            }
        };
        match crate::provider::create_provider_by_name(&config, saved).await {
            Ok(provider) => {
                let model = saved_model
                    .map(str::to_string)
                    .unwrap_or_else(|| provider.default_model().to_string());
                self.swap_provider_for_session(session_id, provider, model);
                tracing::info!(
                    "Restored saved provider '{saved}' for session {session_id} before turn (#704)"
                );
            }
            Err(e) => {
                tracing::warn!(
                    "Could not restore saved provider '{saved}' for session {session_id}: {e} — \
                     turn will use the current provider"
                );
            }
        }
    }

    pub fn swap_provider_for_session(
        &self,
        session_id: Uuid,
        new_provider: Arc<dyn Provider>,
        model: impl Into<String>,
    ) {
        let model = model.into();
        let context_window = new_provider.configured_context_window();
        let stored: Arc<dyn Provider> = if new_provider.is_fallback_chain() {
            new_provider
        } else {
            let new_name = new_provider.name().to_string();
            let chain: Vec<Arc<dyn Provider>> = self
                .fallback_chain_snapshot()
                .into_iter()
                .filter(|p| p.name() != new_name)
                .collect();
            if chain.is_empty() {
                new_provider
            } else {
                Arc::new(crate::provider::FallbackProvider::new(
                    new_provider,
                    chain,
                ))
            }
        };

        self.session_providers
            .write()
            .expect("session_providers lock poisoned")
            .insert(session_id, stored);

        if let Some(cw) = context_window {
            self.session_context_limits
                .write()
                .expect("session_context_limits lock poisoned")
                .insert(session_id, cw);
        }
        if let Ok(mut map) = self.session_models.write() {
            map.insert(session_id, model);
        }
    }

    pub fn remove_session_provider(&self, session_id: Uuid) {
        self.session_providers
            .write()
            .expect("session_providers lock poisoned")
            .remove(&session_id);
        self.session_context_limits
            .write()
            .expect("session_context_limits lock poisoned")
            .remove(&session_id);
        self.session_primary_failure_streak
            .write()
            .expect("session_primary_failure_streak lock poisoned")
            .remove(&session_id);
        self.active_skills
            .write()
            .expect("active_skills lock poisoned")
            .remove(&session_id);
    }

    pub fn bump_primary_failure_streak(&self, session_id: Uuid) -> u32 {
        self.record_primary_failure_at(session_id, std::time::Instant::now())
    }

    pub fn record_primary_failure_at(&self, session_id: Uuid, at: std::time::Instant) -> u32 {
        let mut map = self
            .session_primary_failure_streak
            .write()
            .expect("session_primary_failure_streak lock poisoned");
        failure_window::record(
            map.entry(session_id).or_default(),
            at,
            failure_window::STICKY_FALLBACK_WINDOW,
        )
    }

    pub fn peek_primary_failure_streak(&self, session_id: Uuid) -> u32 {
        self.peek_primary_failure_streak_at(session_id, std::time::Instant::now())
    }

    pub fn peek_primary_failure_streak_at(&self, session_id: Uuid, at: std::time::Instant) -> u32 {
        self.session_primary_failure_streak
            .read()
            .expect("session_primary_failure_streak lock poisoned")
            .get(&session_id)
            .map(|failures| {
                failure_window::count(failures, at, failure_window::STICKY_FALLBACK_WINDOW)
            })
            .unwrap_or(0)
    }

    pub fn session_provider_snapshot(&self) -> Vec<(Uuid, Arc<dyn Provider>)> {
        let map = self
            .session_providers
            .read()
            .expect("session_providers lock poisoned");
        map.iter().map(|(k, v)| (*k, v.clone())).collect()
    }

    pub fn session_model_snapshot(&self) -> Vec<(Uuid, String)> {
        let map = self
            .session_models
            .read()
            .expect("session_models lock poisoned");
        map.iter().map(|(k, v)| (*k, v.clone())).collect()
    }

    pub fn session_working_dir_snapshot(&self) -> Vec<(Uuid, std::path::PathBuf)> {
        let map = self
            .session_working_dirs
            .read()
            .expect("session_working_dirs lock poisoned");
        map.iter()
            .map(|(k, v)| {
                (
                    *k,
                    v.read()
                        .expect("session working_directory lock poisoned")
                        .clone(),
                )
            })
            .collect()
    }

    pub fn provider_name_for_session(&self, session_id: Uuid) -> String {
        let p = self.provider_for_session(session_id);
        p.active_subprovider_name()
            .unwrap_or_else(|| p.name().to_string())
    }

    pub fn configured_provider_name_for_session(&self, session_id: Uuid) -> String {
        self.provider_for_session(session_id).name().to_string()
    }

    pub fn provider_model_for_session(&self, session_id: Uuid) -> String {
        if let Ok(map) = self.session_models.read()
            && let Some(m) = map.get(&session_id)
        {
            return m.clone();
        }
        let p = self.provider_for_session(session_id);
        p.active_subprovider_model()
            .unwrap_or_else(|| p.default_model().to_string())
    }

    pub async fn origin_target_for_session(
        &self,
        session_id: Uuid,
    ) -> Option<Arc<crate::tools::OriginTarget>> {
        use crate::tools::OriginTarget;
        let mgr = self.channel_manager.as_ref()?;
        #[cfg(feature = "telegram")]
        if let Some((chat_id, topic)) = mgr.telegram().session_binding(session_id).await {
            return Some(Arc::new(OriginTarget {
                channel: "telegram",
                chat_id: chat_id.to_string(),
                thread: topic,
            }));
        }
        #[cfg(feature = "discord")]
        if let Some(ch) = mgr.discord().session_channel(session_id).await {
            return Some(Arc::new(OriginTarget {
                channel: "discord",
                chat_id: ch.to_string(),
                thread: None,
            }));
        }
        #[cfg(feature = "slack")]
        if let Some(ch) = mgr.slack().session_channel(session_id).await {
            return Some(Arc::new(OriginTarget {
                channel: "slack",
                chat_id: ch,
                thread: None,
            }));
        }
        #[cfg(feature = "whatsapp")]
        if let Some(jid) = mgr.whatsapp().session_jid(session_id).await {
            return Some(Arc::new(OriginTarget {
                channel: "whatsapp",
                chat_id: jid,
                thread: None,
            }));
        }
        None
    }

    pub fn set_session_model(&self, session_id: Uuid, model: String) {
        if let Ok(mut map) = self.session_models.write() {
            map.insert(session_id, model);
        }
    }

    pub fn clear_session_model(&self, session_id: Uuid) {
        if let Ok(mut map) = self.session_models.write() {
            map.remove(&session_id);
        }
    }

    pub fn mark_manual_switch(&self, session_id: Uuid, model: String) {
        let provider = self.provider_for_session(session_id);
        let next = self.manual_switch_epoch(session_id).wrapping_add(1);
        if let Ok(mut map) = self.manual_switch.write() {
            map.insert(session_id, (next, provider, model));
        }
    }

    pub fn manual_switch_epoch(&self, session_id: Uuid) -> u64 {
        self.manual_switch
            .read()
            .ok()
            .and_then(|m| m.get(&session_id).map(|(e, _, _)| *e))
            .unwrap_or(0)
    }

    pub fn restore_manual_switch_if_changed(
        &self,
        session_id: Uuid,
        since_epoch: u64,
    ) -> Option<String> {
        let pin = {
            let map = self.manual_switch.read().ok()?;
            let (epoch, provider, model) = map.get(&session_id)?;
            if *epoch == since_epoch {
                return None;
            }
            (provider.clone(), model.clone())
        };
        let (provider, model) = pin;
        self.swap_provider_for_session(session_id, provider, model.clone());
        Some(model)
    }

    pub(crate) fn persist_sticky_pair(
        &self,
        session_id: Uuid,
        provider_name: String,
        model: String,
    ) {
        tracing::debug!(
            "persist_sticky_pair[{}]: fallback to {}/{} — not persisting (transient rescue, \
             user's session pick stays authoritative; tool_loop guards against cross-provider leaks)",
            session_id,
            provider_name,
            model
        );
    }

    pub fn context_window_for_model(&self, _model: &str) -> u32 {
        self.context_limit()
    }

    pub fn record_recent_path(
        &self,
        working_directory: &std::path::Path,
        raw_path: &std::path::Path,
    ) {
        let wd_collapsed = crate::tools::error::collapse_home(working_directory);
        let path_collapsed = crate::tools::error::collapse_home(raw_path);
        if wd_collapsed.is_empty() || path_collapsed.is_empty() {
            return;
        }
        let pool = self.context.pool();
        tokio::spawn(async move {
            let repo = crate::db::repository::RecentPathsRepository::new(pool);
            if let Err(e) = repo.record(&wd_collapsed, &path_collapsed).await {
                tracing::debug!("recent_paths write failed: {e}");
            }
        });
    }

    pub async fn recent_paths_for_dir(&self, working_directory: &std::path::Path) -> Vec<String> {
        let wd_collapsed = crate::tools::error::collapse_home(working_directory);
        if wd_collapsed.is_empty() {
            return Vec::new();
        }
        let repo = crate::db::repository::RecentPathsRepository::new(self.context.pool());
        match repo.top_for_dir(&wd_collapsed, RECENT_PATHS_CAP).await {
            Ok(paths) => paths,
            Err(e) => {
                tracing::debug!("recent_paths read failed: {e}");
                Vec::new()
            }
        }
    }

    async fn build_fallback_providers(config: &crate::config::Config) -> Vec<Arc<dyn Provider>> {
        if let Some(fallback) = &config.providers.fallback
            && fallback.enabled
        {
            let chain = crate::provider::factory::fallback_chain(fallback);
            let mut providers = Vec::new();
            let mut skipped: Vec<String> = Vec::new();
            for name in &chain {
                match crate::provider::factory::create_provider_by_name(config, name).await {
                    Ok(p) => {
                        tracing::info!("AgentService: fallback provider '{}' ready", name);
                        providers.push(p);
                    }
                    Err(e) => {
                        tracing::warn!("AgentService: fallback provider '{}' skipped: {}", name, e);
                        skipped.push(name.clone());
                    }
                }
            }
            tracing::info!(
                "AgentService: fallback chain built — {} ready, {} skipped (chain: [{}], skipped: [{}])",
                providers.len(),
                skipped.len(),
                chain.join(", "),
                skipped.join(", "),
            );
            providers
        } else {
            Vec::new()
        }
    }

    pub fn has_fallback_provider(&self) -> bool {
        !self
            .fallback_providers
            .read()
            .expect("fallback_providers lock poisoned")
            .is_empty()
    }

    pub fn try_get_fallback_provider(&self) -> Option<Arc<dyn Provider>> {
        let active_name = self
            .provider
            .read()
            .ok()
            .map(|p| p.name().to_string())
            .unwrap_or_default();
        self.fallback_chain_snapshot()
            .into_iter()
            .find(|p| p.name() != active_name)
    }

    pub fn register_active_skill(&self, session_id: Uuid, skill_name: &str) {
        crate::tools::seen_skills::mark_seen(session_id, skill_name);
        let mut map = self
            .active_skills
            .write()
            .expect("active_skills lock poisoned");
        map.entry(session_id)
            .or_default()
            .insert(skill_name.to_string());
    }

    pub fn active_skills_for_session(&self, session_id: Uuid) -> HashSet<String> {
        self.active_skills
            .read()
            .expect("active_skills lock poisoned")
            .get(&session_id)
            .cloned()
            .unwrap_or_default()
    }
}
