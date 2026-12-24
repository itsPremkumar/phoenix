//! Canonical public keys of the plugins this host composes.
//!
//! A plugin's ID, service key and route namespace are its public surface. The
//! composition root is the one place that resolves all of them through
//! `PluginHost`, so the keys are spelled out here rather than being inferred
//! from a plugin crate's internals. Keeping a single table means a surface
//! change is visible at the host boundary and can be checked in one place
//! (see the `surface_keys_match_plugin_manifests` test in `lib.rs`).
//!
//! Nothing here introduces a new endpoint, port or owner: every value is an
//! already-published key of a plugin that this composition mounts.

use phoenix_config::Config;
use phoenix_plugins::PluginStatus;

pub(crate) const AUDIT_PLUGIN_ID: &str = "phoenix.observability.audit";
pub(crate) const AUDIT_SERVICE: &str = "phoenix.audit.recorder";

pub(crate) const BOT_MODE_REGISTRY_PLUGIN_ID: &str = "phoenix.bots.mode_registry";
pub(crate) const BOT_MODE_REGISTRY_SERVICE: &str = "phoenix.bots.mode_registry";

pub(crate) const DECISIONS_PLUGIN_ID: &str = "phoenix.decisions";
pub(crate) const DECISIONS_SERVICE: &str = "phoenix.decisions.cache.service";

#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_NATIVE_PLUGIN_ID: &str = "phoenix.desktop.native";
#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_CONTROL_PLUGIN_ID: &str = "phoenix.desktop.control";
#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_GROUNDING_PLUGIN_ID: &str = "phoenix.grounding";
#[cfg(feature = "desktop")]
pub(crate) const COMPUTER_USE_PLUGIN_ID: &str = "phoenix.computer_use.core";
#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_DRIVER_SERVICE: &str = "phoenix.desktop.driver";
#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_CONTROL_SERVICE: &str = "phoenix.desktop.control";
#[cfg(feature = "desktop")]
pub(crate) const DESKTOP_GROUNDING_SERVICE: &str = "phoenix.grounding";
#[cfg(feature = "desktop")]
pub(crate) const COMPUTER_USE_PLUGIN_ROUTE: &str = "/api/plugins/phoenix.computer_use.core/v1";

pub(crate) const DELEGATION_REGISTRY_PLUGIN_ID: &str = "phoenix.subagents.provider_registry";
pub(crate) const DELEGATION_REGISTRY_SERVICE: &str = "phoenix.subagents.provider_registry";

pub(crate) const FILESYSTEM_PLUGIN_ID: &str = "phoenix.tools.filesystem";

pub(crate) const GOALS_PLUGIN_ID: &str = "phoenix.goals.core";
pub(crate) const GOALS_PLUGIN_ROUTE: &str = "/api/plugins/phoenix.goals.core/v1";

pub(crate) const LETTA_PLUGIN_ID: &str = "phoenix.memory.stateful_agent";
pub(crate) const LETTA_SERVICE: &str = "phoenix.letta.service";

pub(crate) const LINK_PLUGIN_ID: &str = "phoenix.link";

pub(crate) const SESSION_FORMAT_PLUGIN_ID: &str = "phoenix.session.format";
pub(crate) const SESSION_FORMAT_SERVICE: &str = "session.format";

pub(crate) const SUBAGENT_EXTENSION_REGISTRY_PLUGIN_ID: &str =
    "phoenix.subagents.extension_registry";
pub(crate) const SUBAGENT_EXTENSION_REGISTRY_SERVICE: &str = "phoenix.subagents.extension_registry";

pub(crate) const SUBAGENT_STORE_PLUGIN_ID: &str = "phoenix.subagents.storage.surreal";
pub(crate) const SUBAGENT_RUN_STORE_SERVICE: &str = "phoenix.subagents.run_store";
pub(crate) const SUBAGENT_EVENT_SINK_SERVICE: &str = "phoenix.subagents.event_sink";

/// (plugin id, public key, key kind, always-required)
pub(crate) const SURFACE: &[(&str, &str, &str, bool)] = &[
    (AUDIT_PLUGIN_ID, AUDIT_SERVICE, "service", true),
    (
        BOT_MODE_REGISTRY_PLUGIN_ID,
        BOT_MODE_REGISTRY_SERVICE,
        "service",
        true,
    ),
    (DECISIONS_PLUGIN_ID, DECISIONS_SERVICE, "service", false),
    #[cfg(feature = "desktop")]
    (
        DESKTOP_NATIVE_PLUGIN_ID,
        DESKTOP_DRIVER_SERVICE,
        "service",
        false,
    ),
    #[cfg(feature = "desktop")]
    (
        DESKTOP_CONTROL_PLUGIN_ID,
        DESKTOP_CONTROL_SERVICE,
        "service",
        false,
    ),
    #[cfg(feature = "desktop")]
    (
        DESKTOP_GROUNDING_PLUGIN_ID,
        DESKTOP_GROUNDING_SERVICE,
        "service",
        false,
    ),
    #[cfg(feature = "desktop")]
    (
        COMPUTER_USE_PLUGIN_ID,
        COMPUTER_USE_PLUGIN_ROUTE,
        "route",
        false,
    ),
    (
        DELEGATION_REGISTRY_PLUGIN_ID,
        DELEGATION_REGISTRY_SERVICE,
        "service",
        true,
    ),
    (
        FILESYSTEM_PLUGIN_ID,
        FILESYSTEM_PLUGIN_ID,
        "plugin_id",
        false,
    ),
    (GOALS_PLUGIN_ID, GOALS_PLUGIN_ROUTE, "route", false),
    (LETTA_PLUGIN_ID, LETTA_SERVICE, "service", false),
    (LINK_PLUGIN_ID, LINK_PLUGIN_ID, "plugin_id", false),
    (
        SESSION_FORMAT_PLUGIN_ID,
        SESSION_FORMAT_SERVICE,
        "service",
        false,
    ),
    (
        SUBAGENT_EXTENSION_REGISTRY_PLUGIN_ID,
        SUBAGENT_EXTENSION_REGISTRY_SERVICE,
        "service",
        true,
    ),
    (
        SUBAGENT_STORE_PLUGIN_ID,
        SUBAGENT_RUN_STORE_SERVICE,
        "service",
        false,
    ),
    (
        SUBAGENT_STORE_PLUGIN_ID,
        SUBAGENT_EVENT_SINK_SERVICE,
        "service",
        false,
    ),
];

/// Emit the mounted state of every composed plugin's public key.
///
/// This runs once after `mount_composition`. It is a real consumer of the keys:
/// a plugin with no HTTP route of its own (the audit recorder, the registries,
/// the filesystem tool plugin) still has an observable startup surface, and an
/// operator can tell from one log line whether an enabled surface is mounted.
/// Optional surfaces are config-driven: an operator-disabled plugin is reported
/// as disabled rather than treated as a mount failure.
pub(crate) fn report_composed_surface(statuses: &[PluginStatus], config: &Config) {
    for (id, key, kind, always_required) in SURFACE {
        let configured = config.plugins.get(*id);
        let enabled = configured.is_none_or(|activation| activation.enabled);
        let mounted = statuses
            .iter()
            .any(|status| status.id == *id && status.failure_reason.is_none());
        if *always_required && enabled && !mounted {
            tracing::warn!(
                plugin = *id,
                key = *key,
                kind = *kind,
                "a required composed plugin surface is not mounted"
            );
        } else {
            tracing::info!(
                plugin = *id,
                key = *key,
                kind = *kind,
                enabled,
                mounted,
                "composed plugin public key"
            );
        }
    }
}
