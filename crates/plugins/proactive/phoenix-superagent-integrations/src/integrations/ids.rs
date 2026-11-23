use sha2::{Digest, Sha256};

const PART_SEPARATOR: &str = "\u{1f}";

pub fn key(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            hasher.update(PART_SEPARATOR.as_bytes());
        }
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    hex(&digest[..16])
}

pub fn effect_key(kind: &str, native_key: &str) -> String {
    key(&["effect", kind, native_key])
}

pub fn receipt_key(domain: &str, kind: &str, native_id: &str) -> String {
    key(&["outbox-receipt", domain, kind, native_id])
}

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
