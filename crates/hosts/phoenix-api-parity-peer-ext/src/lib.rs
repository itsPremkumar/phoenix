#![forbid(unsafe_code)]
//! Peer network/discovery routes moved from phoenix-api.

pub use phoenix_api_kernel::*;
pub use phoenix_api_parity_peer::{
    peer_delivery, peer_discovery_support, peer_github, peer_invite, peer_pairing_throttle,
};
pub use phoenix_api_shared_helpers::parity_helpers::*;

pub mod routes {
    pub use phoenix_api_kernel::parity_helpers as parity;
    pub use phoenix_api_kernel::{api_error_json, iso_now, require_ledger};
    pub use phoenix_api_shared_helpers::require_workflows_read;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod peer_discovery;
pub mod peer_network;
