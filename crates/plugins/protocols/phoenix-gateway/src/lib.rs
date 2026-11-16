pub mod adapter;
pub mod pairing;

pub use adapter::{
    ChatInfo, Interaction, OutboundMessage, PlatformAdapter, PlatformError, SendResult,
};
pub use pairing::{
    generate_code, PairedUser, PairingOutcome, PairingPolicy, PairingStore, PendingPairing,
    CODE_ALPHABET,
};
