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
