mod card;
mod directory;
mod error;
mod frame;
mod handshake;
mod identity;
mod node;
mod peerbook;
mod relay;
mod trust;

pub use card::ConnectionCard;
pub use directory::{Direction, Directory, PeerEntry};
#[doc(inline)]
pub use iroh::EndpointId;

pub fn parse_endpoint_id(s: &str) -> Result<EndpointId, RoamingError> {
    s.parse()
        .map_err(|e| RoamingError::Identity(format!("invalid endpoint id `{s}`: {e}")))
}
pub use error::RoamingError;
pub use identity::{default_key_path, RoamingIdentity};
pub use node::{
    AcpStreamServer, RoamingClientStream, RoamingConfig, RoamingNode, ROAMING_ACP_ALPN,
};
pub use peerbook::{PeerBook, PeerRecord};
pub use relay::{RelayEntry, RelaySettings};
pub use trust::TrustBook;
