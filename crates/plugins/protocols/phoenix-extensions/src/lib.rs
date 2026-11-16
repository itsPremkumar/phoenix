pub mod channel;
pub mod identity;
pub mod manifest;

pub use channel::{
    check as check_channel, ChannelError, ChannelSurface, ConnectionSurface, DeliverySurface,
    DeliveryTransport, EgressSurface, IngressSurface, PresentationSurface, ReplySurface,
    ReplyTransport, VerificationRecipe,
};
pub use identity::{CredentialName, ExtensionId, VendorCredential, VendorId};
pub use manifest::{
    admit, Audience, AuthSurface, CredentialSpec, ExtensionManifest, Injection, ManifestError,
    Runtime, SurfaceKind, ToolDeclaration, MANIFEST_VERSION, MAX_CREDENTIALS, MAX_SURFACES,
    MAX_TOOLS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuntimeTrust {
    Remote,
    Sandboxed,
    FirstParty,
}

impl Runtime {
    pub fn trust(&self) -> RuntimeTrust {
        match self {
            Runtime::FirstParty => RuntimeTrust::FirstParty,
            Runtime::Wasm => RuntimeTrust::Sandboxed,
            Runtime::Mcp => RuntimeTrust::Remote,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_trust_order_is_sandboxed_below_first_party() {
        assert!(RuntimeTrust::FirstParty >= RuntimeTrust::Sandboxed);
        assert!(RuntimeTrust::Sandboxed >= RuntimeTrust::Remote);
    }

    #[test]
    fn each_runtime_maps_to_its_trust() {
        assert_eq!(Runtime::FirstParty.trust(), RuntimeTrust::FirstParty);
        assert_eq!(Runtime::Wasm.trust(), RuntimeTrust::Sandboxed);
        assert_eq!(Runtime::Mcp.trust(), RuntimeTrust::Remote);
    }
}
