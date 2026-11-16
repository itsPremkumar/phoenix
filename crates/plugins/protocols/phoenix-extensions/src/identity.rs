use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtensionId(String);

impl ExtensionId {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VendorCredential {
    pub vendor: VendorId,
    pub name: CredentialName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_identities_are_distinct_types() {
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
