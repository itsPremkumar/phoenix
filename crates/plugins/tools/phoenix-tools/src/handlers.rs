//! The built-in tool handler table.
//!
//! Hermes dispatches a model function call through a table of handlers
//! (`model_tools.py:handle_function_call`). Phoenix does the same: every built-in tool is a
//! [`ToolHandler`], and the registry looks the handler up by name instead of matching one
//! long arm per tool.
//!
//! A handler is stateless: it receives the registry and the call, and returns the output.
//! The registry stays the owner of policy, approval, timeouts and output bounds, so a
//! handler can only decide *what* the tool does, never *whether* it may run.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use phoenix_apply_patch::AppliedPatch;
use phoenix_core::ToolOutput;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{ApprovalState, InvocationContext, Origin, ToolRegistry};

/// The future a handler returns.
pub type HandlerFuture<'a> = Pin<Box<dyn Future<Output = ToolOutput> + Send + 'a>>;

/// Everything a handler needs besides the tool arguments.
pub struct HandlerRequest<'a> {
    /// The registry that owns the tool. The handler reads its jail, store and services
    /// from here.
    pub registry: &'a ToolRegistry,
    /// The name the model asked for. A handler may serve more than one name.
    pub name: &'a str,
    /// The arguments the model supplied.
    pub arguments: &'a Value,
    /// The committed patch delta a write handler may fill in.
    pub patch_delta: &'a mut Option<AppliedPatch>,
    /// The approval state the call carried.
    pub approval: ApprovalState,
    /// The thread and run the call belongs to.
    pub invocation: InvocationContext,
    /// Cancelling this token stops the call.
    ///
    /// A handler that reaches other tools passes a child of it on, so that cancelling the
    /// outer call stops the inner ones too.
    pub cancellation: CancellationToken,
    /// Where the call came from. It decides how the capability is gated.
    pub origin: Origin,
    /// Trusted request-scoped process variables, kept out of model arguments and transcripts.
    pub environment_overrides: BTreeMap<String, String>,
    /// Whether this trusted call should return the process ID immediately.
    pub process_start_only: bool,
}

/// One built-in tool implementation.
pub trait ToolHandler: Send + Sync {
    /// The tool names this handler serves.
    fn names(&self) -> &'static [&'static str];
    /// Run the tool.
    fn call<'a>(&self, request: HandlerRequest<'a>) -> HandlerFuture<'a>;
}

/// Define a handler for one or more tool names, backed by a body function.
macro_rules! builtin_handler {
    ($struct_name:ident, [$($tool:expr),+ $(,)?], $body:path) => {
        struct $struct_name;

        impl ToolHandler for $struct_name {
            fn names(&self) -> &'static [&'static str] {
                const NAMES: &'static [&'static str] = &[$($tool),+];
                NAMES
            }

            fn call<'a>(&self, request: HandlerRequest<'a>) -> HandlerFuture<'a> {
                Box::pin(async move { $body(request).await })
            }
        }

        impl $struct_name {
            fn instance() -> Box<dyn ToolHandler> {
                Box::new($struct_name)
            }
        }
    };
}

async fn read_files(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        name,
        arguments,
        ..
    } = request;
    registry.execute_fs_read(name, arguments).await
}

async fn write_file(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        ..
    } = request;
    registry.execute_fs_write(arguments, invocation).await
}

async fn make_directory(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_fs_mkdir(arguments).await
}

async fn copy_path(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_fs_copy(arguments).await
}

async fn apply_patch(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        patch_delta,
        invocation,
        ..
    } = request;
    registry
        .execute_apply_patch(arguments, patch_delta, invocation)
        .await
}

async fn load_skill(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_skill(arguments).await
}

async fn find_files(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_fs_find(arguments).await
}

async fn grep_files(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_fs_grep(arguments).await
}

async fn view_image(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_view_image(arguments).await
}

async fn update_plan(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_update_plan(arguments).await
}

async fn memory_read(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_read(arguments).await
}

async fn memory_write(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_write(arguments).await
}

async fn memory_search(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_search(arguments).await
}

async fn memory_tree(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_tree(arguments).await
}

async fn memory_forget(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_forget(arguments).await
}

async fn memory_outcome(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_outcome(arguments).await
}

async fn memory_belief(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_belief(arguments).await
}

async fn memory_experience(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_experience(arguments).await
}

async fn memory_consequence(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_consequence(arguments).await
}

async fn memory_preference(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_memory_preference(arguments).await
}

async fn session_search(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_session_search(arguments).await
}

async fn list_agents(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        ..
    } = request;
    crate::sessions::list_agents(registry, arguments, invocation).await
}

async fn send_message(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        ..
    } = request;
    crate::sessions::send_message(registry, arguments, invocation).await
}

async fn cronjob_manage(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        ..
    } = request;
    registry.execute_cronjob_manage(arguments, invocation).await
}

async fn web_search(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_search(arguments).await
}

async fn web_extract(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_extract(arguments).await
}

async fn web_crawl(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_crawl(arguments).await
}

async fn web_archive(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_archive(arguments).await
}

async fn web_sources(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_sources(arguments).await
}

async fn web_browse(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_web_browse(arguments).await
}

async fn image_generate(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_image_generate(arguments).await
}

async fn vision_analyze(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_vision_analyze(arguments).await
}

async fn text_to_speech(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_text_to_speech(arguments).await
}

async fn transcribe_audio(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_transcribe_audio(arguments).await
}

async fn browser(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        name,
        arguments,
        invocation,
        ..
    } = request;
    match crate::browser::action_for(name) {
        Some(action) => {
            registry
                .execute_browser(action, arguments, invocation)
                .await
        }
        None => ToolOutput::error(format!("`{name}` is not a browser tool")),
    }
}

async fn computer_observe(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_computer_observe(arguments).await
}

async fn computer_act(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_computer_act(arguments).await
}

async fn utility(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        name,
        arguments,
        ..
    } = request;
    crate::utility::execute(name, arguments, registry.jail())
}

async fn deep_research(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_deep_research(arguments).await
}

async fn checkpoint(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_checkpoint(arguments).await
}

async fn code_index(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_code_index(arguments).await
}

async fn execute_code(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_code(arguments).await
}

async fn capability(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_capability(arguments).await
}

async fn mixture(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_mixture(arguments).await
}

async fn council(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_council(arguments).await
}

async fn shell_exec(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        ..
    } = request;
    registry.execute_shell(arguments, invocation).await
}

async fn exec_command(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        invocation,
        environment_overrides,
        process_start_only,
        ..
    } = request;
    registry
        .execute_exec_command(
            arguments,
            invocation,
            environment_overrides,
            process_start_only,
        )
        .await
}

async fn write_stdin(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_write_stdin(arguments).await
}

async fn request_permissions(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest { arguments, .. } = request;
    crate::execute_request_permissions(arguments)
}

async fn process_manage(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    crate::process::execute(registry, arguments).await
}

async fn tool_search(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_tool_search(arguments)
}

async fn tool_describe(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    registry.execute_tool_describe(arguments)
}

async fn tool_call(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        approval,
        ..
    } = request;
    registry.execute_tool_call(arguments, approval).await
}

async fn code_mode(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        approval,
        invocation,
        cancellation,
        origin,
        ..
    } = request;
    registry
        .execute_code_mode(arguments, approval, cancellation, origin, invocation)
        .await
}

builtin_handler!(FsRead, ["fs_read", "fs_list_dir"], read_files);
builtin_handler!(FsWrite, ["fs_write"], write_file);
builtin_handler!(FsMkdir, ["fs_mkdir"], make_directory);
builtin_handler!(FsCopy, ["fs_copy"], copy_path);
builtin_handler!(ApplyPatch, ["apply_patch"], apply_patch);
builtin_handler!(Skill, ["skill"], load_skill);
builtin_handler!(FsFind, ["fs_find"], find_files);
builtin_handler!(FsGrep, ["fs_grep"], grep_files);
builtin_handler!(ViewImage, ["view_image"], view_image);
builtin_handler!(UpdatePlan, ["update_plan"], update_plan);
builtin_handler!(MemoryRead, ["memory_read"], memory_read);
builtin_handler!(MemorySearch, ["memory_search"], memory_search);
builtin_handler!(MemoryTree, ["memory_tree"], memory_tree);
builtin_handler!(MemoryWrite, ["memory_write"], memory_write);
builtin_handler!(MemoryForget, ["memory_forget"], memory_forget);
builtin_handler!(MemoryOutcome, ["memory_outcome"], memory_outcome);
builtin_handler!(MemoryBelief, ["memory_belief"], memory_belief);
builtin_handler!(MemoryExperience, ["memory_experience"], memory_experience);
builtin_handler!(
    MemoryConsequence,
    ["memory_consequence"],
    memory_consequence
);
builtin_handler!(MemoryPreference, ["memory_preference"], memory_preference);
builtin_handler!(SessionSearch, ["session_search"], session_search);
builtin_handler!(ListAgents, ["list_agents"], list_agents);
builtin_handler!(SendMessage, ["send_message"], send_message);
builtin_handler!(CronjobManage, ["cronjob_manage"], cronjob_manage);
builtin_handler!(WebSearch, ["web_search"], web_search);
builtin_handler!(WebExtract, ["web_extract"], web_extract);
builtin_handler!(WebCrawl, ["web_crawl"], web_crawl);
builtin_handler!(WebArchive, ["web_archive"], web_archive);
builtin_handler!(WebSources, ["web_sources"], web_sources);
builtin_handler!(WebBrowse, ["web_browse"], web_browse);
builtin_handler!(ImageGenerate, ["image_generate"], image_generate);
builtin_handler!(VisionAnalyze, [crate::vision::VISION_TOOL], vision_analyze);
builtin_handler!(TextToSpeech, [crate::audio::TTS_TOOL], text_to_speech);
builtin_handler!(TranscribeAudio, [crate::audio::STT_TOOL], transcribe_audio);
builtin_handler!(
    Browser,
    [
        crate::browser::NAVIGATE_TOOL,
        crate::browser::CLICK_TOOL,
        crate::browser::TYPE_TOOL,
        crate::browser::EXTRACT_TOOL,
        crate::browser::SCREENSHOT_TOOL,
        crate::browser::HISTORY_TOOL,
        crate::browser::CLOSE_TOOL,
        crate::browser::SNAPSHOT_TOOL,
        crate::browser::SCROLL_TOOL,
        crate::browser::BACK_TOOL,
        crate::browser::PRESS_TOOL,
        crate::browser::IMAGES_TOOL,
        crate::browser::CONSOLE_TOOL,
        crate::browser::DIALOG_TOOL,
        crate::browser::CDP_TOOL,
    ],
    browser
);
builtin_handler!(
    Utility,
    [
        crate::utility::FS_STAT_TOOL,
        crate::utility::FS_MOVE_TOOL,
        crate::utility::FS_DELETE_TOOL,
        crate::utility::FS_CHECKSUM_TOOL,
        crate::utility::BASE64_TOOL,
        crate::utility::HASH_TOOL,
        crate::utility::JSON_QUERY_TOOL,
        crate::utility::REGEX_TOOL,
        crate::utility::TIME_TOOL,
        crate::utility::UUID_TOOL,
        crate::utility::URL_TOOL,
    ],
    utility
);
builtin_handler!(DeepResearch, ["deep_research"], deep_research);
builtin_handler!(ComputerObserve, ["computer_observe"], computer_observe);
builtin_handler!(ComputerAct, ["computer_act"], computer_act);
builtin_handler!(Checkpoint, ["checkpoint"], checkpoint);
builtin_handler!(CodeIndex, ["code_index"], code_index);
builtin_handler!(
    ExecuteCode,
    [crate::code_exec::EXECUTE_CODE_TOOL],
    execute_code
);
builtin_handler!(Capability, ["capability"], capability);
builtin_handler!(Mixture, ["mixture"], mixture);
builtin_handler!(Council, ["council"], council);
builtin_handler!(ShellExec, ["shell_exec"], shell_exec);
builtin_handler!(ExecCommand, ["exec_command"], exec_command);
builtin_handler!(WriteStdin, ["write_stdin"], write_stdin);
builtin_handler!(
    RequestPermissions,
    ["request_permissions"],
    request_permissions
);
builtin_handler!(
    ProcessManage,
    [crate::process::PROCESS_MANAGE_TOOL],
    process_manage
);
builtin_handler!(
    ToolSearch,
    [crate::tool_search::TOOL_SEARCH_NAME],
    tool_search
);
builtin_handler!(
    ToolDescribe,
    [crate::tool_search::TOOL_DESCRIBE_NAME],
    tool_describe
);
builtin_handler!(ToolCall, [crate::tool_search::TOOL_CALL_NAME], tool_call);
builtin_handler!(CodeMode, [crate::code_mode::CODE_MODE_TOOL], code_mode);

/// Every built-in handler, in table order.
fn all() -> Vec<Box<dyn ToolHandler>> {
    vec![
        FsRead::instance(),
        FsWrite::instance(),
        FsMkdir::instance(),
        FsCopy::instance(),
        ApplyPatch::instance(),
        Skill::instance(),
        FsFind::instance(),
        FsGrep::instance(),
        ViewImage::instance(),
        UpdatePlan::instance(),
        MemoryRead::instance(),
        MemorySearch::instance(),
        MemoryTree::instance(),
        MemoryWrite::instance(),
        MemoryForget::instance(),
        MemoryOutcome::instance(),
        MemoryBelief::instance(),
        MemoryExperience::instance(),
        MemoryConsequence::instance(),
        MemoryPreference::instance(),
        SessionSearch::instance(),
        ListAgents::instance(),
        SendMessage::instance(),
        CronjobManage::instance(),
        WebSearch::instance(),
        WebExtract::instance(),
        WebCrawl::instance(),
        WebArchive::instance(),
        WebSources::instance(),
        WebBrowse::instance(),
        ImageGenerate::instance(),
        VisionAnalyze::instance(),
        TextToSpeech::instance(),
        TranscribeAudio::instance(),
        Browser::instance(),
        Utility::instance(),
        DeepResearch::instance(),
        Checkpoint::instance(),
        CodeIndex::instance(),
        ExecuteCode::instance(),
        Capability::instance(),
        Mixture::instance(),
        Council::instance(),
        ShellExec::instance(),
        ExecCommand::instance(),
        WriteStdin::instance(),
        RequestPermissions::instance(),
        ProcessManage::instance(),
        ToolSearch::instance(),
        ToolDescribe::instance(),
        ToolCall::instance(),
        CodeMode::instance(),
    ]
}

/// The handler for a built-in tool name, if there is one.
///
/// The table is built once. A name that is not in it is either a plugin, an MCP tool or
/// an external plugin tool, which the registry resolves by prefix.
pub fn builtin_handler(name: &str) -> Option<&'static dyn ToolHandler> {
    static TABLE: OnceLock<Vec<(&'static str, &'static dyn ToolHandler)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        // The handlers are stateless, so the table can live for the life of the process.
        let handlers: &'static [Box<dyn ToolHandler>] = Box::leak(all().into_boxed_slice());
        let mut entries = Vec::new();
        for handler in handlers {
            for tool in handler.names() {
                entries.push((*tool, &**handler));
            }
        }
        entries
    });
    table
        .iter()
        .find(|(tool, _)| *tool == name)
        .map(|(_, handler)| *handler)
}

/// Every tool name the built-in table serves, sorted.
pub fn builtin_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = all()
        .iter()
        .flat_map(|handler| handler.names().iter().copied())
        .collect();
    names.sort_unstable();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_plugins::PhoenixTool;
    use std::collections::BTreeSet;

    #[test]
    fn the_table_serves_every_builtin_name_once() {
        let names = builtin_names();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "a tool name is served twice");
        assert!(unique.contains("fs_read"));
        assert!(unique.contains("apply_patch"));
        assert!(unique.contains("tool_call"));
    }

    #[test]
    fn an_unknown_name_has_no_handler() {
        assert!(builtin_handler("not_a_tool").is_none());
        assert!(builtin_handler("fs_read").is_some());
    }

    #[test]
    fn every_advertised_workspace_tool_has_a_handler() {
        let dir = tempfile::tempdir().unwrap();
        let registry = crate::ToolRegistry::new(&[dir.path().to_path_buf()], false, &[]).unwrap();
        let advertised: Vec<String> = registry
            .specs()
            .iter()
            .map(|spec| spec.name.clone())
            .collect();
        assert!(!advertised.is_empty());
        for name in &advertised {
            assert!(
                builtin_handler(name).is_some(),
                "the advertised tool `{name}` has no handler"
            );
        }
    }

    #[test]
    fn the_catalogue_covers_the_upstream_core_list() {
        // The upstream core list is `toolsets.py::_HERMES_CORE_TOOLS` at 0b10b9f8: 51
        // names. Every one of them is served here, except the four that are deliberately
        // excluded (they need a desktop session, third-party credentials, a
        // site-credential vault, or arbitrary script in the page) and `clarify`, which the
        // agent owns because it parks the run for the operator's answer.
        const EXCLUDED: &[&str] = &[
            "computer_use",
            "manage_connections",
            "browser_vault",
            "browser_exec",
        ];
        // The agent owns these two: they are not tool-registry entries.
        const AGENT_OWNED: &[&str] = &["clarify", "delegate_task"];
        let upstream = [
            "web_search",
            "web_extract",
            "terminal",
            "process_manage",
            "read_file",
            "write_file",
            "patch",
            "search_files",
            "vision_analyze",
            "image_generate",
            "skills_list",
            "skill_view",
            "skill_manage",
            "browser_navigate",
            "browser_snapshot",
            "browser_click",
            "browser_type",
            "browser_scroll",
            "browser_back",
            "browser_press",
            "browser_get_images",
            "browser_vision",
            "browser_console",
            "browser_cdp",
            "browser_dialog",
            "text_to_speech",
            "todo_list",
            "memory",
            "session_search",
            "clarify",
            "execute_code",
            "delegate_task",
            "cronjob_manage",
            "kanban_show",
            "kanban_list",
            "kanban_complete",
            "kanban_block",
            "kanban_request_review",
            "kanban_request_changes",
            "kanban_heartbeat",
            "kanban_comment",
            "kanban_create",
            "kanban_link",
            "kanban_unblock",
            "kanban_attach",
            "kanban_attach_url",
            "kanban_attachments",
            "browser_vault",
            "browser_exec",
            "computer_use",
            "manage_connections",
        ];
        assert_eq!(
            upstream.len(),
            51,
            "the upstream core list changed; re-audit the exclusions"
        );
        // The upstream names that Phoenix renames map onto a Phoenix tool.
        let renamed: &[(&str, &str)] = &[
            ("terminal", "shell_exec"),
            ("process_manage", "process_manage"),
            ("read_file", "fs_read"),
            ("write_file", "fs_write"),
            ("patch", "apply_patch"),
            ("search_files", "fs_grep"),
            ("skills_list", "skill"),
            ("skill_view", "skill"),
            ("skill_manage", "skill"),
            ("todo_list", "update_plan"),
            ("memory", "memory_read"),
            ("browser_vision", "browser_screenshot"),
            ("kanban_show", "kanban_show"),
            ("kanban_list", "kanban_list"),
            ("kanban_complete", "kanban_request_review"),
            ("kanban_block", "kanban_block"),
            ("kanban_request_review", "kanban_request_review"),
            ("kanban_request_changes", "kanban_request_changes"),
            ("kanban_heartbeat", "kanban_heartbeat"),
            ("kanban_comment", "kanban_comment"),
            ("kanban_create", "kanban_create"),
            ("kanban_link", "kanban_link"),
            ("kanban_unblock", "kanban_unblock"),
            ("kanban_attach", "kanban_attach"),
            ("kanban_attach_url", "kanban_attach_url"),
            ("kanban_attachments", "kanban_attachments"),
        ];
        // The board tools are plugin tools: they need the store, which the built-in table
        // does not own. They are served by the plugin registry instead.
        let dir = tempfile::tempdir().unwrap();
        let store = phoenix_storage_surrealdb::Store::new(&dir.path().join("audit.db")).unwrap();
        let board: std::collections::BTreeSet<String> = crate::kanban::KanbanTool::all(store)
            .iter()
            .map(|tool| tool.spec().name.clone())
            .collect();
        let served = |phoenix_name: &str| -> bool {
            builtin_handler(phoenix_name).is_some() || board.contains(phoenix_name)
        };
        for (upstream_name, phoenix_name) in renamed {
            assert!(
                served(phoenix_name),
                "the upstream tool `{upstream_name}` has no Phoenix tool"
            );
        }
        for name in upstream {
            if renamed
                .iter()
                .any(|(upstream_name, _)| **upstream_name == *name)
                || AGENT_OWNED.contains(&name)
                || EXCLUDED.contains(&name)
            {
                continue;
            }
            assert!(served(name), "the upstream tool `{name}` has no handler");
        }
        // `clarify` and `delegate_task` belong to the agent, not to the tool registry: the
        // first parks the run for the operator's answer, the second dispatches a child run.
        for name in AGENT_OWNED {
            assert!(
                builtin_handler(name).is_none() && !board.contains(*name),
                "`{name}` belongs to the agent, not the registry"
            );
        }
        for name in EXCLUDED {
            assert!(
                builtin_handler(name).is_none() && !board.contains(*name),
                "`{name}` is excluded on purpose and must not be served"
            );
        }
    }
}
