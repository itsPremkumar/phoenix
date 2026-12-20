/// Metadata for one stored provider API key.
///
/// Deliberately carries no key material: callers that list keys get identity,
/// state, timestamps and non-reversible hints only (the last four characters
/// and a SHA-256 fingerprint). The secret itself is only reachable through the
/// provider-key repository's dedicated resolve operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderKeyMetadata {
    /// Configured provider id this key authenticates, e.g. `openai`.
    pub provider: String,
    /// Stable name of the key within the provider, e.g. `key-0123456789abcdef`.
    pub name: String,
    /// Lifecycle state of the stored key (`active` while usable).
    pub status: String,
    /// Last four characters of the secret, or `****` for short secrets.
    pub last4: String,
    /// Hex SHA-256 of the secret: comparable without revealing the value.
    pub fingerprint: String,
    /// RFC3339 creation timestamp (kept across rotations of the same name).
    pub created_at: String,
    /// RFC3339 timestamp of the most recent write.
    pub updated_at: String,
}
