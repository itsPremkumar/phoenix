use etcetera::AppStrategyArgs;
#[cfg(any(
    feature = "autovisualiser",
    feature = "computer-controller",
    feature = "memory-server",
    feature = "tutorial-server"
))]
use rmcp::{ServerHandler, ServiceExt};
use std::collections::HashMap;
use std::sync::LazyLock;

pub static APP_STRATEGY: LazyLock<AppStrategyArgs> = LazyLock::new(|| AppStrategyArgs {
    top_level_domain: "Block".to_string(),
    author: "Block".to_string(),
    app_name: "phoenix".to_string(),
});

#[cfg(feature = "autovisualiser")]
pub mod autovisualiser;
#[cfg(feature = "computer-controller")]
pub mod computercontroller;
#[cfg(feature = "computer-controller")]
pub mod desktop;
#[cfg(any(
    feature = "autovisualiser",
    feature = "computer-controller",
    feature = "memory-server",
    feature = "tutorial-server"
))]
pub mod mcp_server_runner;
#[cfg(feature = "memory-server")]
mod memory;
#[cfg(feature = "memory-server")]
pub mod memory_substrate;
#[cfg(all(target_os = "macos", feature = "computer-controller"))]
pub mod peekaboo;
#[cfg(feature = "computer-controller")]
pub mod subprocess;
#[cfg(feature = "tutorial-server")]
pub mod tutorial;

#[cfg(feature = "autovisualiser")]
pub use autovisualiser::AutoVisualiserRouter;
#[cfg(feature = "computer-controller")]
pub use computercontroller::ComputerControllerServer;
#[cfg(feature = "computer-controller")]
pub use desktop::DesktopServer;
#[cfg(feature = "memory-server")]
pub use memory::MemoryServer;
#[cfg(feature = "memory-server")]
pub use memory_substrate::SubstrateMemoryServer;
#[cfg(feature = "tutorial-server")]
pub use tutorial::TutorialServer;

pub type SpawnServerFn = fn(tokio::io::DuplexStream, tokio::io::DuplexStream);

#[cfg(feature = "computer-controller")]
pub(crate) fn list_tools_for_router<S: Send + Sync + 'static>(
    router: &rmcp::handler::server::router::tool::ToolRouter<S>,
    request: Option<&rmcp::model::PaginatedRequestParams>,
    context: &rmcp::service::RequestContext<rmcp::RoleServer>,
) -> Result<rmcp::model::ListToolsResult, rmcp::ErrorData> {
    rmcp::handler::server::common::reject_cursor(request)?;
    let supports_cache_hints = context
        .protocol_version()
        .is_some_and(|version| version >= rmcp::model::ProtocolVersion::V_2026_07_28);
    Ok(rmcp::model::ListToolsResult {
        result_type: Some(rmcp::model::ResultType::COMPLETE),
        tools: router.list_all(),
        meta: None,
        next_cursor: None,
        ttl_ms: supports_cache_hints.then_some(0),
        cache_scope: supports_cache_hints.then_some(rmcp::model::CacheScope::Public),
    })
}

#[cfg(any(
    feature = "autovisualiser",
    feature = "computer-controller",
    feature = "memory-server",
    feature = "tutorial-server"
))]
fn spawn_and_serve<S>(
    name: &'static str,
    server: S,
    transport: (tokio::io::DuplexStream, tokio::io::DuplexStream),
) where
    S: ServerHandler + Send + 'static,
{
    tokio::spawn(async move {
        match server.serve(transport).await {
            Ok(running) => {
                if let Err(error) = running.waiting().await {
                    tracing::debug!(builtin = name, %error, "the built-in MCP server task ended with an error");
                }
            }
            Err(e) => tracing::error!(builtin = name, error = %e, "server error"),
        }
    });
}

#[cfg(any(
    feature = "autovisualiser",
    feature = "computer-controller",
    feature = "memory-server",
    feature = "tutorial-server"
))]
macro_rules! builtin {
    ($name:ident, $server_ty:ty) => {{
        fn spawn(r: tokio::io::DuplexStream, w: tokio::io::DuplexStream) {
            spawn_and_serve(stringify!($name), <$server_ty>::new(), (r, w));
        }
        let spawn: SpawnServerFn = spawn;
        (stringify!($name), spawn)
    }};
}

pub static BUILTIN_EXTENSIONS: LazyLock<HashMap<&'static str, SpawnServerFn>> =
    LazyLock::new(|| {
        [
            #[cfg(feature = "autovisualiser")]
            builtin!(autovisualiser, AutoVisualiserRouter),
            #[cfg(feature = "computer-controller")]
            builtin!(computercontroller, ComputerControllerServer),
            #[cfg(feature = "computer-controller")]
            builtin!(desktop, DesktopServer),
            #[cfg(feature = "memory-server")]
            builtin!(memory, MemoryServer),
            #[cfg(feature = "memory-server")]
            builtin!(memory_substrate, SubstrateMemoryServer),
            #[cfg(feature = "tutorial-server")]
            builtin!(tutorial, TutorialServer),
        ]
        .into_iter()
        .collect::<HashMap<&'static str, SpawnServerFn>>()
    });
