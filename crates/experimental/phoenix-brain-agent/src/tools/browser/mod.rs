mod act;
mod click;
mod close;
mod content;
mod eval;
pub(crate) mod events;
mod find;
pub(crate) mod manager;
mod navigate;
mod screenshot;
pub(crate) mod shadow;
mod type_text;
mod wait;

pub use act::BrowserActTool;
pub use click::BrowserClickTool;
pub use close::BrowserCloseTool;
pub use content::BrowserContentTool;
pub use eval::BrowserEvalTool;
pub use find::BrowserFindTool;

#[cfg(test)]
pub(crate) use act::{Act, build_pre_flight_js, format_prefix_report, parse_actions};

#[cfg(test)]
pub(crate) use eval::cap_eval_output;

#[cfg(test)]
pub(crate) use find::build_find_js;

#[cfg(test)]
pub(crate) use find::build_inventory_js;
#[cfg(test)]
pub(crate) use find::inventory_header;

pub use manager::{BrowserManager, CloseOutcome};
pub use navigate::BrowserNavigateTool;
pub use screenshot::BrowserScreenshotTool;
#[cfg(test)]
pub(crate) use shadow::{MAX_ROOTS, MAX_WALK_NODES, deep_helpers_js, with_deep_helpers};
pub use type_text::BrowserTypeTool;
pub use wait::BrowserWaitTool;

#[cfg(all(target_os = "macos", test))]
pub(crate) use manager::parse_ls_handlers;

#[cfg(all(target_os = "macos", test))]
pub(crate) use manager::id_matches_default;

#[cfg(all(target_os = "linux", test))]
pub(crate) use manager::parse_xdg_default_browser;

#[cfg(all(target_os = "windows", test))]
pub(crate) use manager::parse_windows_reg_prog_id;

#[cfg(test)]
pub(crate) use manager::{LOCK_FILES, clean_stale_locks, wait_for_profile_unlock};

#[cfg(test)]
pub(crate) use manager::handler_is_dead;

#[cfg(test)]
pub(crate) use manager::STEALTH_JS;
