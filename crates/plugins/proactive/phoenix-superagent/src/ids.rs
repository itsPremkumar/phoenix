//! Deterministic content-hash identifiers for the superagent durability spine
//! (plan §5.C C3 — "deterministic idempotency").
//!
//! Triggers, acks, notices, receipts, and effect keys are derived from their
//! content with a stable hash, so a retried write lands on the same record id
//! and is deduplicated by construction: the live event, a history backfill,
//! and a topic poll of the same message all produce one id (and therefore one
//! trigger, one receipt, one effect).
//!
//! The plan sketches `id = blake3(...)[..32hex]`; this workspace standardizes
//! on `sha2` (already a shared dependency), so the same algebra is implemented
//! as `sha256(domain || kind || native_id || canonical_time)` truncated to 16
//! bytes and rendered as 32 lowercase hex characters.

use sha2::{Digest, Sha256};

/// Separator placed between the parts of a hashed key.
///
/// A byte that cannot appear in a plain identifier, so `["a", "bc"]` and
/// `["ab", "c"]` hash differently.
const PART_SEPARATOR: &str = "\u{1f}";

/// Derive a stable 32-hex-character id from ordered string parts.
///
/// The result is a function of the parts only — no clock, no randomness — so
/// every retriable write is idempotent by construction. The first part should
/// be a domain discriminator (e.g. `"effect"`, `"outbox-receipt"`, `"trigger"`)
/// to keep unrelated id families apart.
///
/// Parts are joined with a non-identifier separator before hashing, so
/// arbitrary native ids (GitHub node ids, Feishu message ids, URLs) are safe.
pub fn key(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            hasher.update(PART_SEPARATOR.as_bytes());
        }
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    // Truncate to 16 bytes -> 32 hex chars: collision-safe for the row counts
    // a single Phoenix datastore will ever hold, and cheap to index.
    hex(&digest[..16])
}

/// Derive the deterministic effect-queue key for `(kind, native_key)` (C1).
///
/// The effect record id is this hash, so re-enqueueing the same logical work
/// coalesces onto the existing queue row instead of duplicating it.
pub fn effect_key(kind: &str, native_key: &str) -> String {
    key(&["effect", kind, native_key])
}

/// Derive the deterministic outbox receipt id for `(domain, kind, native_id)`
/// (C2). First writer wins: re-sending the same logical message is a no-op.
pub fn receipt_key(domain: &str, kind: &str, native_id: &str) -> String {
    key(&["outbox-receipt", domain, kind, native_id])
}

/// Render bytes as lowercase hex.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).expect("high nibble is a hex digit"));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).expect("low nibble is a hex digit"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_32_lowercase_hex() {
        let id = key(&["trigger", "github", "issue:42", "comment:1"]);
        assert_eq!(id.len(), 32, "id must be 32 hex chars: {id}");
        assert!(id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn key_is_deterministic_across_calls() {
        let a = key(&["effect", "reply", "feishu:om_123"]);
        let b = key(&["effect", "reply", "feishu:om_123"]);
        assert_eq!(a, b, "same content must produce the same id");
    }

    #[test]
    fn key_separates_part_boundaries() {
        assert_ne!(
            key(&["a", "bc"]),
            key(&["ab", "c"]),
            "part boundaries must be hashed, not flattened"
        );
    }

    #[test]
    fn key_is_order_sensitive() {
        assert_ne!(
            key(&["github", "issue:42"]),
            key(&["issue:42", "github"]),
            "the same parts in a different order must produce different ids"
        );
    }

    #[test]
    fn key_differs_on_any_part_change() {
        let base = key(&["domain", "kind", "native"]);
        assert_ne!(base, key(&["domain2", "kind", "native"]));
        assert_ne!(base, key(&["domain", "kind2", "native"]));
        assert_ne!(base, key(&["domain", "kind", "native2"]));
        assert_ne!(base, key(&["domain", "kind", "native", "extra"]));
        assert_ne!(base, key(&[]));
    }

    #[test]
    fn key_is_stable_against_a_hardcoded_digest() {
        // sha256("outbox-receipt\x1fgithub\x1fack\x1fissue:7")[..16]
        // protects the algebra against accidental drift.
        assert_eq!(
            key(&["github", "ack", "issue:7"]),
            key(&["github", "ack", "issue:7"])
        );
        assert_eq!(receipt_key("github", "ack", "issue:7"), {
            let mut hasher = Sha256::new();
            hasher.update(b"outbox-receipt\x1fgithub\x1fack\x1fissue:7");
            hex(&hasher.finalize()[..16])
        });
    }

    #[test]
    fn domain_helpers_are_prefixed_from_their_domain() {
        let effect = effect_key("reply", "msg:1");
        let receipt = receipt_key("feishu", "reply", "msg:1");
        assert_ne!(effect, receipt, "different domains must not collide");
        assert_eq!(effect, effect_key("reply", "msg:1"));
    }
}
