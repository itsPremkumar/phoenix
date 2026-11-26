use base64::Engine;
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::roaming::error::RoamingError;

const CARD_VERSION: u32 = 1;
const CARD_SCHEME: &str = "phoenix+roam://";

const MAX_CARD_TEXT_BYTES: usize = 8 * 1024;
const MAX_RELAY_URLS: usize = 16;
const MAX_RELAY_URL_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionCard {
    pub version: u32,
    pub endpoint_id: EndpointId,
    pub relay_urls: Vec<String>,
}

impl ConnectionCard {
    pub fn new(endpoint_id: EndpointId, relay_urls: Vec<String>) -> Self {
        Self {
            version: CARD_VERSION,
            endpoint_id,
            relay_urls,
        }
    }

    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.endpoint_id.as_bytes());
        digest[..16]
            .chunks(2)
            .map(|pair| format!("{:02x}{:02x}", pair[0], pair[1]))
            .collect::<Vec<_>>()
            .join("-")
    }

    pub fn encode(&self) -> Result<String, RoamingError> {
        let json = serde_json::to_vec(self)
            .map_err(|e| RoamingError::Card(format!("encode card: {e}")))?;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json);
        Ok(format!("{CARD_SCHEME}{b64}"))
    }

    pub fn decode(text: &str) -> Result<Self, RoamingError> {
        let text = text.trim();
        if text.len() > MAX_CARD_TEXT_BYTES {
            return Err(RoamingError::Card("card too large".into()));
        }
        let b64 = text
            .strip_prefix(CARD_SCHEME)
            .ok_or_else(|| RoamingError::Card(format!("missing {CARD_SCHEME} scheme")))?;
        let json = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(b64)
            .map_err(|e| RoamingError::Card(format!("bad base64: {e}")))?;
        let card: ConnectionCard = serde_json::from_slice(&json)
            .map_err(|e| RoamingError::Card(format!("bad card: {e}")))?;
        if card.version != CARD_VERSION {
            return Err(RoamingError::Card(format!(
                "unsupported card version {}",
                card.version
            )));
        }
        if card.relay_urls.len() > MAX_RELAY_URLS {
            return Err(RoamingError::Card("too many relay urls".into()));
        }
        for url in &card.relay_urls {
            if url.len() > MAX_RELAY_URL_BYTES {
                return Err(RoamingError::Card("relay url too long".into()));
            }
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(RoamingError::Card(format!(
                    "relay url must be http(s): {url}"
                )));
            }
        }
        Ok(card)
    }

    pub(crate) fn endpoint_addr(&self) -> Result<EndpointAddr, RoamingError> {
        let mut addr = EndpointAddr::new(self.endpoint_id);
        for url in &self.relay_urls {
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(RoamingError::Card(format!(
                    "relay url must be http(s): {url}"
                )));
            }
            let parsed = url
                .parse()
                .map_err(|_| RoamingError::Card(format!("bad relay url {url}")))?;
            addr.addrs.insert(TransportAddr::Relay(parsed));
        }
        Ok(addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn round_trips() {
        let id = SecretKey::generate().public();
        let card = ConnectionCard::new(id, vec!["https://relay.example./".to_string()]);
        let encoded = card.encode().unwrap();
        assert!(encoded.starts_with(CARD_SCHEME));
        let decoded = ConnectionCard::decode(&encoded).unwrap();
        assert_eq!(card, decoded);
    }

    #[test]
    fn fingerprint_is_stable_and_grouped() {
        let id = SecretKey::generate().public();
        let card = ConnectionCard::new(id, vec![]);
        let fp = card.fingerprint();
        assert_eq!(fp, card.fingerprint());
        assert_eq!(fp.len(), 39);
        assert_eq!(fp.matches('-').count(), 7);
    }

    #[test]
    fn rejects_foreign_scheme() {
        assert!(ConnectionCard::decode("https://example./abc").is_err());
    }

    fn encode_raw(json: &serde_json::Value) -> String {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(json).unwrap());
        format!("{CARD_SCHEME}{b64}")
    }

    #[test]
    fn decode_enforces_bounds_and_version() {
        let id = SecretKey::generate().public().to_string();

        let bad_version = encode_raw(&serde_json::json!({
            "version": 2, "endpoint_id": id, "relay_urls": []
        }));
        assert!(ConnectionCard::decode(&bad_version).is_err());

        let bad_scheme = encode_raw(&serde_json::json!({
            "version": 1, "endpoint_id": id, "relay_urls": ["file:///etc/passwd"]
        }));
        assert!(ConnectionCard::decode(&bad_scheme).is_err());

        let urls: Vec<String> = (0..MAX_RELAY_URLS + 1)
            .map(|i| format!("https://r{i}.example/"))
            .collect();
        let too_many = encode_raw(&serde_json::json!({
            "version": 1, "endpoint_id": id, "relay_urls": urls
        }));
        assert!(ConnectionCard::decode(&too_many).is_err());

        let long_url = format!("https://{}.example/", "x".repeat(MAX_RELAY_URL_BYTES));
        let too_long = encode_raw(&serde_json::json!({
            "version": 1, "endpoint_id": id, "relay_urls": [long_url]
        }));
        assert!(ConnectionCard::decode(&too_long).is_err());

        let huge = format!("{CARD_SCHEME}{}", "A".repeat(MAX_CARD_TEXT_BYTES + 1));
        assert!(ConnectionCard::decode(&huge).is_err());

        let missing = encode_raw(&serde_json::json!({ "version": 1 }));
        assert!(ConnectionCard::decode(&missing).is_err());
    }

    #[test]
    fn endpoint_addr_rejects_non_http_relay() {
        let id = SecretKey::generate().public();
        let bad = ConnectionCard::new(id, vec!["file:///etc/passwd".to_string()]);
        assert!(bad.endpoint_addr().is_err());
        let ok = ConnectionCard::new(id, vec!["https://relay.example./".to_string()]);
        assert!(ok.endpoint_addr().is_ok());
    }
}
