import io, os

ROOT = r"crates\hosts\phoenix-api\src"
KDIR = r"crates\hosts\phoenix-api-kernel"

def read(p):
    with io.open(p, "r", encoding="utf-8") as f:
        return f.read()

def write(p, s):
    os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
    with io.open(p, "w", encoding="utf-8", newline="") as f:
        f.write(s)

# ---------- 0) sanity: workspace deps exist ----------
wroot = read("Cargo.toml")
for dep in ["phoenix-graph-engine", "phoenix-orchestrator", "phoenix-vitals",
            "phoenix-voice", "phoenix-security", "chrono", "tokio-util",
            "phoenix-memory", "phoenix-channels", "phoenix-bot", "phoenix-scheduler"]:
    assert (dep + " =") in wroot, "workspace dep missing: %s" % dep
print("0) workspace deps verified")

# ---------- 1) kernel Cargo.toml ----------
cargo_toml = """[package]
name = "phoenix-api-kernel"
description = "Shared kernel of the Phoenix HTTP gateway: AppState, auth, ownership, response contract"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
phoenix-agent.workspace = true
phoenix-bot.workspace = true
phoenix-channels.workspace = true
phoenix-config.workspace = true
phoenix-core.workspace = true
phoenix-graph-engine.workspace = true
phoenix-memory.workspace = true
phoenix-models.workspace = true
phoenix-orchestrator.workspace = true
phoenix-plugins.workspace = true
phoenix-scheduler.workspace = true
phoenix-security.workspace = true
phoenix-storage-surrealdb.workspace = true
phoenix-tools.workspace = true
phoenix-vitals.workspace = true
phoenix-voice.workspace = true
axum.workspace = true
chrono.workspace = true
serde_json.workspace = true
tokio.workspace = true
tokio-util.workspace = true
"""
write(os.path.join(KDIR, "Cargo.toml"), cargo_toml)
print("1) kernel Cargo.toml written")

# ---------- 2) move whole module files verbatim (pub(crate) -> pub) ----------
for name in ["auth", "ownership", "background_jobs", "http_security", "workflow_executor"]:
    src = read(os.path.join(ROOT, name + ".rs"))
    src = src.replace("pub(crate) ", "pub ")
    write(os.path.join(KDIR, "src", name + ".rs"), src)
print("2) five module files moved to kernel")

# ---------- 3) extract PeerDiscoveryRuntime block from parity ----------
pdisco = os.path.join(ROOT, "routes", "parity", "peer_discovery.rs")
d = read(pdisco)
p_start = d.index("#[derive(Default)]\npub struct PeerDiscoveryRuntime {")
p_end = d.index("pub(crate) fn start_mdns(state: crate::AppState) {")
pblock = d[p_start:p_end].rstrip("\n")
d = d[:p_start] + "pub use phoenix_api_kernel::{DISCOVERY_PORT, MDNS_SERVICE_TYPE, PeerDiscoveryRuntime};\n\n" + d[p_end:]
for line in ["pub(crate) const DISCOVERY_PORT: u16 = 8743;\n",
             'const MDNS_SERVICE_TYPE: &str = "_alpha._tcp.local.";\n']:
    if line in d:
        d = d.replace(line, "")
pblock = pblock.replace("pub(crate) const DISCOVERY_PORT: u16 = 8743;\n", "")
pblock = pblock.replace('const MDNS_SERVICE_TYPE: &str = "_alpha._tcp.local.";\n', "")
pblock = pblock.replace("pub(crate) ", "pub ")
pblock = pblock.replace("    fn set_error(", "    pub fn set_error(")
pblock = pblock.replace("    fn set_mdns_error(", "    pub fn set_mdns_error(")
write(pdisco, d)
print("3) PeerDiscoveryRuntime extracted; parity file re-exports from kernel")

# ---------- 4) extract kernel regions from phoenix-api lib.rs ----------
lib = os.path.join(ROOT, "lib.rs")
src = read(lib)

a_start = src.index("#[derive(Clone)]\npub struct AppState {")
a_end = src.index("pub fn router(")
region_a = src[a_start:a_end].rstrip("\n")

b_start = src.index("#[derive(Clone, Default)]\npub struct Extras {")
b_end = src.index("pub fn router_with_extras(")
region_b = src[b_start:b_end].rstrip("\n")

c1_start = src.index("pub fn phoenix_error(error: PhoenixError) -> Response {")
c1_end = src.index("async fn require_memory_plugin(")
region_c1 = src[c1_start:c1_end].rstrip("\n")

c2_start = src.index("pub fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {")
c2_end = src.index("#[cfg(test)]\nmod tests {")
region_c2 = src[c2_start:c2_end].rstrip("\n")

region_a = region_a.replace("pub(crate) ", "pub ")
region_a = region_a.replace("routes::voice_session::VoiceTickets", "phoenix_voice::VoiceTickets")
region_a = region_a.replace("routes::a2a::CardRegistry", "CardRegistry")
region_a = region_a.replace("routes::council::CouncilRegistry", "CouncilRegistry")

# splice from the end backwards so earlier indexes stay valid
src = src[:c2_start] + "pub use phoenix_api_kernel::api_error;\n\n" + src[c2_end:]
src = src[:c1_start] + "pub use phoenix_api_kernel::phoenix_error;\n\n" + src[c1_end:]
src = src[:b_start] + "pub use phoenix_api_kernel::{Extras, PluginApiRoutes};\n\n" + src[b_end:]
src = src[:a_start] + "pub use phoenix_api_kernel::{AppState, RequireAuth, ScopedAppState, memory_owner_for_principal};\n\n" + src[a_end:]

src = src.replace("pub mod auth;\npub mod ownership;\npub mod plugin;\npub mod routes;\npub mod server;",
                  "pub use phoenix_api_kernel::{auth, ownership};\npub mod plugin;\npub mod routes;\npub mod server;")
src = src.replace("mod background_jobs;\n", "pub use phoenix_api_kernel::background_jobs;\n")
src = src.replace("mod http_security;\n", "pub use phoenix_api_kernel::http_security;\n")
src = src.replace("pub(crate) mod workflow_executor;\n", "pub use phoenix_api_kernel::workflow_executor;\n")
src = src.replace(
    "pub use routes::parity::peer_discovery::PeerDiscoveryRuntime;",
    "pub use phoenix_api_kernel::PeerDiscoveryRuntime;",
)
src = src.replace("pub use phoenix_api_kernel::api_error;\npub use phoenix_api_kernel::api_error;",
                  "pub use phoenix_api_kernel::api_error;")
write(lib, src)
print("4) phoenix-api lib.rs regions extracted and re-exported")

# ---------- 5) assemble kernel lib.rs ----------
header = """//! `phoenix-api-kernel` - the shared kernel of the Phoenix HTTP gateway.
//!
//! Owns the pieces every route family needs and nothing route-specific:
//! `AppState` (all 60+ fields and accessors), the auth service, ownership
//! helpers, the background-job dispatcher, the workflow executor, the
//! response contract (`api_error` / `phoenix_error`), the plugin-API route
//! seam (`PluginApiRoutes` / `Extras`) and the peer-discovery runtime.
//!
//! Split history: this code lived in `phoenix-api/src/lib.rs` verbatim until
//! the W0 kernel wave (PHOENIX_API_PLUGIN_SPLIT_PLAN.md) moved it here so the
//! route families can become separate crates that depend on the kernel -
//! never on `phoenix-api` itself.

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unreachable_patterns,
    deprecated,
    unused_imports
)]

pub mod auth;
pub mod background_jobs;
pub mod http_security;
pub mod ownership;
pub mod workflow_executor;

use axum::extract::FromRequestParts;
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum::Router;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::PhoenixError;
use phoenix_memory::MemoryService;
use phoenix_models::ModelRouter;
use phoenix_plugins::PluginStatus;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::Store;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::atomic::Ordering;

/// Registries shared with the a2a and council route modules. The aliases
/// moved here with AppState; route modules re-export them at their old paths.
pub type CardRegistry = std::sync::Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;
pub type CouncilRegistry = std::sync::Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;

/// Discovery constants moved with the runtime; the parity module re-exports.
pub const DISCOVERY_PORT: u16 = 8743;
pub const MDNS_SERVICE_TYPE: &str = "_alpha._tcp.local.";

"""

body = "\n\n".join([pblock, region_a, region_b, region_c1, region_c2]) + "\n"
write(os.path.join(KDIR, "src", "lib.rs"), header + body)
print("5) kernel lib.rs assembled")

# ---------- 6) a2a/council aliases re-export from kernel ----------
a2a = os.path.join(ROOT, "routes", "integrations", "a2a.rs")
s = read(a2a)
old = "pub(crate) type CardRegistry = Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;"
assert old in s, "a2a CardRegistry alias not found"
s = s.replace(old, "pub use phoenix_api_kernel::CardRegistry;")
write(a2a, s)

council = os.path.join(ROOT, "routes", "collaboration", "council.rs")
s = read(council)
old = "pub(crate) type CouncilRegistry = Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;"
assert old in s, "council CouncilRegistry alias not found"
s = s.replace(old, "pub use phoenix_api_kernel::CouncilRegistry;")
write(council, s)
print("6) a2a/council aliases re-exported from kernel")

# ---------- 7) manifests ----------
api_cargo = "crates/hosts/phoenix-api/Cargo.toml"
s = read(api_cargo)
if "phoenix-api-kernel" not in s:
    s = s.replace("[dependencies]\n",
                  '[dependencies]\nphoenix-api-kernel = { path = "../phoenix-api-kernel" }\n')
    write(api_cargo, s)
    print("7a) phoenix-api depends on kernel")

w = read("Cargo.toml")
if "phoenix-api-kernel" not in w:
    w = w.replace('"crates/hosts/phoenix-api",',
                  '"crates/hosts/phoenix-api",\n        "crates/hosts/phoenix-api-kernel",')
    write("Cargo.toml", w)
    print("7b) workspace member added")
else:
    print("7b) workspace member already present")
print("DONE - all W0 surgery applied")
