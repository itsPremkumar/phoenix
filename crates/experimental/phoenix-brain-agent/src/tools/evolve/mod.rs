mod archive;
mod binary_health;
pub(crate) mod bounded_child;
pub(crate) mod homebrew;
pub(crate) mod release_check;
pub(crate) mod restart_status;
pub(crate) mod systemd;
mod tool;
pub(crate) mod verify;
mod via_binary_download;
mod via_cargo_install;

pub use release_check::{check_for_update, is_newer};
pub use tool::EvolveTool;
