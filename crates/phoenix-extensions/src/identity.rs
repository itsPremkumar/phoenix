//! Extension identity.
//!
//! Three identities, and the confusion between them is the source of most extension
//! bugs:
//!
//! * The **extension id** is the product identity. `telegram` is the extension. It is
//!   what the operator installs, what the user sees, and what the manifest is named.
//! * The **vendor id** is the credential authority. `google` backs `gmail`, `drive` and
//!   `calendar` with one set of credentials.
//! * The **credential name** is the backend secret identity. `google_oauth_token` is
//!   the name of the secret itself.
//!
//! A Telegram bot and a Telegram personal account are two *surfaces* of one extension
//! id. They are not two extensions, and they do not have separate vendor identities.
//! Google Drive and Gmail are two extensions under one vendor.
//!
//! The types are newtypes rather than strings so the compiler refuses to pass one
//! where the other is expected. That is a whole class of bug that a string cannot
//! catch.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The product identity of an extension.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtensionId(String);

impl ExtensionId {
    /// The extension's identifier.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExtensionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The credential authority behind one or more extensions.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VendorId(String);

impl VendorId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VendorId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The name of a backend secret.
///
/// This is the identity of the *secret*, not of the extension that uses it. Several
/// extensions share one credential, and one extension may hold several.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CredentialName(String);

impl CredentialName {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CredentialName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A credential bound to a vendor, so the binding cannot be lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VendorCredential {
    /// The credential authority.
    pub vendor: VendorId,
    /// The secret's name.
    pub name: CredentialName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_identities_are_distinct_types() {
        // The compiler refuses to mix them, which is the point of the newtypes.
        let extension = ExtensionId::new("telegram");
        let vendor = VendorId::new("telegram");
        let credential = CredentialName::new("telegram_bot_token");
        assert_eq!(extension.as_str(), "telegram");
        assert_eq!(vendor.as_str(), "telegram");
        assert_eq!(credential.as_str(), "telegram_bot_token");
    }

    #[test]
    fn a_vendor_credential_binds_both_halves() {
        let bound = VendorCredential {
            vendor: VendorId::new("google"),
            name: CredentialName::new("google_oauth_token"),
        };
        assert_eq!(bound.vendor.as_str(), "google");
        assert_eq!(bound.name.as_str(), "google_oauth_token");
    }
}
