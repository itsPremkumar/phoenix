use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use phoenix_apply_patch::AppliedPatch;
use phoenix_core::ToolOutput;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{ApprovalState, InvocationContext, Origin, ToolRegistry};

pub type HandlerFuture<'a> = Pin<Box<dyn Future<Output = ToolOutput> + Send + 'a>>;

pub struct HandlerRequest<'a> {
    pub registry: &'a ToolRegistry,
    pub name: &'a str,
    pub arguments: &'a Value,
    pub patch_delta: &'a mut Option<AppliedPatch>,
    pub approval: ApprovalState,
    pub invocation: InvocationContext,
    pub cancellation: CancellationToken,
    pub origin: Origin,
    pub environment_overrides: BTreeMap<String, String>,
    pub process_start_only: bool,
}

pub trait ToolHandler: Send + Sync {
    fn names(&self) -> &'static [&'static str];
    fn call<'a>(&self, request: HandlerRequest<'a>) -> HandlerFuture<'a>;
}

macro_rules! dispatch_handler {
    (args $method:ident, $request:ident) => {
        $request.registry.$method($request.arguments).await
    };
    (args_sync $method:ident, $request:ident) => {
        $request.registry.$method($request.arguments)
    };
    (invocation $method:ident, $request:ident) => {
        $request
            .registry
            .$method($request.arguments, $request.invocation)
            .await
    };
    (custom $body:ident, $request:ident) => {
        $body($request).await
    };
}

macro_rules! builtin_handlers {
    (
        $(
            $(#[$meta:meta])*
            $struct_name:ident => [$($tool:expr),+ $(,)?] => $kind:ident $target:ident
        ),* $(,)?
    ) => {
        $(
            $(#[$meta])*
            struct $struct_name;

            $(#[$meta])*
            impl ToolHandler for $struct_name {
                fn names(&self) -> &'static [&'static str] {
                    const NAMES: &'static [&'static str] = &[$($tool),+];
                    NAMES
                }

                fn call<'a>(&self, request: HandlerRequest<'a>) -> HandlerFuture<'a> {
                    Box::pin(async move { dispatch_handler!($kind $target, request) })
                }
            }
        )*

        fn all() -> Vec<Box<dyn ToolHandler>> {
            vec![
                $(
                    $(#[$meta])*
                    boxed_handler($struct_name),
                )*
            ]
        }
    };
}

fn boxed_handler(handler: impl ToolHandler + 'static) -> Box<dyn ToolHandler> {
    Box::new(handler)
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

async fn utility(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        name,
        arguments,
        ..
    } = request;
    crate::utility::execute(name, arguments, registry.jail())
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

async fn request_permissions(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        arguments,
        approval,
        ..
    } = request;
    crate::execute_request_permissions(arguments, approval)
}

async fn process_manage(request: HandlerRequest<'_>) -> ToolOutput {
    let HandlerRequest {
        registry,
        arguments,
        ..
    } = request;
    crate::process::execute(registry, arguments).await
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

#[cfg(feature = "code-mode")]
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

builtin_handlers! {
    FsRead => ["fs_read", "fs_list_dir"] => custom read_files,
    FsWrite => ["fs_write"] => invocation execute_fs_write,
    FsMkdir => ["fs_mkdir"] => args execute_fs_mkdir,
    FsCopy => ["fs_copy"] => args execute_fs_copy,
    ApplyPatch => ["apply_patch"] => custom apply_patch,
    Skill => ["skill"] => args execute_skill,
    FsFind => ["fs_find"] => args execute_fs_find,
    FsGrep => ["fs_grep"] => args execute_fs_grep,
    ViewImage => ["view_image"] => args execute_view_image,
    UpdatePlan => ["update_plan"] => args execute_update_plan,
    MemoryRead => ["memory_read"] => args execute_memory_read,
    MemorySearch => ["memory_search"] => args execute_memory_search,
    MemoryTree => ["memory_tree"] => args execute_memory_tree,
    MemoryWrite => ["memory_write"] => args execute_memory_write,
    MemoryForget => ["memory_forget"] => args execute_memory_forget,
    MemoryOutcome => ["memory_outcome"] => args execute_memory_outcome,
    MemoryBelief => ["memory_belief"] => args execute_memory_belief,
    MemoryExperience => ["memory_experience"] => args execute_memory_experience,
    MemoryConsequence => ["memory_consequence"] => args execute_memory_consequence,
    MemoryPreference => ["memory_preference"] => args execute_memory_preference,
    SessionSearch => ["session_search"] => args execute_session_search,
    ListAgents => ["list_agents"] => custom list_agents,
    SendMessage => ["send_message"] => custom send_message,
    CronjobManage => ["cronjob_manage"] => invocation execute_cronjob_manage,
    WebSearch => ["web_search"] => args execute_web_search,
    WebExtract => ["web_extract"] => args execute_web_extract,
    WebCrawl => ["web_crawl"] => args execute_web_crawl,
    WebArchive => ["web_archive"] => args execute_web_archive,
    WebSources => ["web_sources"] => args execute_web_sources,
    WebBrowse => ["web_browse"] => args execute_web_browse,
    ImageGenerate => ["image_generate"] => args execute_image_generate,
    #[cfg(feature = "multimodal")]
    VisionAnalyze => [crate::vision::VISION_TOOL] => args execute_vision_analyze,
    #[cfg(feature = "multimodal")]
    TextToSpeech => [crate::audio::TTS_TOOL] => args execute_text_to_speech,
    #[cfg(feature = "multimodal")]
    TranscribeAudio => [crate::audio::STT_TOOL] => args execute_transcribe_audio,
    Browser => [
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
    ] => custom browser,
    Utility => [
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
    ] => custom utility,
    #[cfg(feature = "computer")]
    ComputerObserve => ["computer_observe"] => args execute_computer_observe,
    #[cfg(feature = "computer")]
    ComputerAct => ["computer_act"] => args execute_computer_act,
    DeepResearch => ["deep_research"] => args execute_deep_research,
    Checkpoint => ["checkpoint"] => args execute_checkpoint,
    CodeIndex => ["code_index"] => args execute_code_index,
    ExecuteCode => [crate::code_exec::EXECUTE_CODE_TOOL] => args execute_code,
    Capability => ["capability"] => args execute_capability,
    Mixture => ["mixture"] => args execute_mixture,
    Council => ["council"] => args execute_council,
    ShellExec => ["shell_exec"] => invocation execute_shell,
    ExecCommand => ["exec_command"] => custom exec_command,
    WriteStdin => ["write_stdin"] => args execute_write_stdin,
    RequestPermissions => ["request_permissions"] => custom request_permissions,
    ProcessManage => [crate::process::PROCESS_MANAGE_TOOL] => custom process_manage,
    ToolSearch => [crate::tool_search::TOOL_SEARCH_NAME] => args_sync execute_tool_search,
    ToolDescribe => [crate::tool_search::TOOL_DESCRIBE_NAME] => args_sync execute_tool_describe,
    ToolCall => [crate::tool_search::TOOL_CALL_NAME] => custom tool_call,
    #[cfg(feature = "code-mode")]
    CodeMode => [crate::code_mode::CODE_MODE_TOOL] => custom code_mode,
}

pub fn builtin_handler(name: &str) -> Option<&'static dyn ToolHandler> {
    static TABLE: OnceLock<Vec<(&'static str, &'static dyn ToolHandler)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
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
    use phoenix_plugin_sdk::PhoenixTool;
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
        const EXCLUDED: &[&str] = &[
            "computer_use",
            "manage_connections",
            "browser_vault",
            "browser_exec",
        ];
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
