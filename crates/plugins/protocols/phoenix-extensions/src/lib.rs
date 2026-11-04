//! The extension platform.
//!
//! An extension is a **product identity** that declares *surfaces* — the shapes it
//! provides — and a **runtime**, which is how those surfaces are executed. The two are
//! separate on purpose.
//!
//! The design comes from one hard-won lesson: a taxonomy of *products* does not
//! scale. `kind = "telegram"`, `kind = "slack"`, `kind = "notion"` is a list that
//! needs a new entry for every product, and a list that long is a list where the
//! interesting cases are the exceptions. A taxonomy of *shapes* — a tool, a channel,
//! an auth flow — is short, and every product is a combination of them.
//!
//! So a Telegram bot and a Telegram personal account are two surfaces of **one**
//! extension. Google Drive and Gmail are two extensions under **one** vendor. Slack
//! running as a WASM component and Slack running as first-party code have the **same**
//! manifest shape.
//!
//! What this crate owns is the **contract**: the manifest, the credential
//! declarations, the channel shape, and the admission rules. What it does not own is
//! any adapter — a Telegram adapter would talk to this contract, and would be
//! replaceable without changing anything here.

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

/// The trust a runtime implies.
///
/// A runtime is a statement about *where the code runs*, and that is what trust is
/// derived from. A first-party extension is Phoenix's own code. A WASM component is
/// untrusted code in a sandbox, on the operator's own hardware, with host-mediated
/// capabilities. An MCP server is code that runs somewhere else entirely, and the
/// host only ever sees its declared surface.
///
/// The order is deliberate: a first-party extension may do anything a sandboxed one
/// may, and a sandboxed one may do anything a remote one may. It is not the other way
/// round. The declaration order is the trust order, so the derived `Ord` is the
/// comparison and cannot drift from the prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuntimeTrust {
    /// The code runs somewhere else, and the host only sees its declared surface.
    Remote,
    /// The code runs on the operator's own hardware, in a sandbox, with host-mediated
    /// capabilities.
    Sandboxed,
    /// The code is Phoenix's own.
    FirstParty,
}

impl Runtime {
    /// The trust a runtime implies.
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
        // A first-party extension may do anything a sandboxed one may.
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
