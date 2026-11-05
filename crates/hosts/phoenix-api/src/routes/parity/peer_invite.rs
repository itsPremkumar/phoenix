//! Alpha-compatible connection strings and durable invite replay watermarks.
//!
//! Invitation epochs live in the owner-scoped capability ledger, which is
//! already backed by Phoenix's primary SurrealDB database. Optimistic record
//! versions serialize concurrent mint/consume operations; each accepted change
//! is written with its audit event in the same SurrealDB transaction.

use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use serde_json::{json, Value};
use url::form_urlencoded;

const EPOCHS: &str = "peer_invite_state";
const EPOCH_RECORD: &str = "issuer";
const MAX_INVITE_BYTES: usize = 4096;
const MAX_INVITE_ATTEMPTS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InviteClaims {
    pub agent_id: String,
    pub url: String,
    pub websocket_url: Option<String>,
    pub name: Option<String>,
    pub expires_at: Option<i64>,
    pub epoch: Option<u64>,
    pub pairing_code: Option<String>,
}

pub(super) fn build(claims: &InviteClaims, include_secret: bool) -> Result<String> {
    if include_secret && claims.pairing_code.as_deref().is_none_or(str::is_empty) {
        return Err(PhoenixError::Invalid(
            "a full invite requires a pairing code".into(),
        ));
    }
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.append_pair("v", "1");
    query.append_pair("a", &claims.agent_id);
    query.append_pair("u", &claims.url);
    if let Some(url) = claims
        .websocket_url
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        query.append_pair("w", url);
    }
    if let Some(name) = claims.name.as_deref().filter(|value| !value.is_empty()) {
        query.append_pair("n", name);
    }
    if let Some(expiry) = claims.expires_at {
        query.append_pair("e", &expiry.to_string());
    }
    if include_secret {
        if let Some(epoch) = claims.epoch {
            query.append_pair("ep", &epoch.to_string());
        }
        if let Some(code) = claims.pairing_code.as_deref() {
            query.append_pair("k", code);
        }
    }
    let invite = format!("alpha://connect?{}", query.finish());
    if invite.len() > MAX_INVITE_BYTES {
        return Err(PhoenixError::Invalid(format!(
            "the connection string exceeds the {MAX_INVITE_BYTES}-byte limit"
        )));
    }
    Ok(invite)
}

pub(super) fn parse(input: &str) -> Result<InviteClaims> {
    let input = input.trim();
    let input = if input.starts_with('<') && input.ends_with('>') && input.len() >= 2 {
        input[1..input.len() - 1].trim()
    } else {
        input
    };
    if input.is_empty() || input.len() > MAX_INVITE_BYTES {
        return Err(PhoenixError::Invalid(format!(
            "invite must contain between 1 and {MAX_INVITE_BYTES} bytes"
        )));
    }
    let parsed = url::Url::parse(input).map_err(|error| {
        PhoenixError::Invalid(format!("invite: invalid connection string: {error}"))
    })?;
    if !parsed.scheme().eq_ignore_ascii_case("alpha")
        || !parsed
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("connect"))
        || parsed.path() != ""
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(PhoenixError::Invalid(
            "invite must use the alpha://connect URI form without a path or fragment".into(),
        ));
    }
    let raw_query = parsed.query().unwrap_or_default().as_bytes();
    for (index, byte) in raw_query.iter().enumerate() {
        if *byte == b'%' {
            let valid_hex = |value: Option<&u8>| value.is_some_and(u8::is_ascii_hexdigit);
            if !valid_hex(raw_query.get(index + 1)) || !valid_hex(raw_query.get(index + 2)) {
                return Err(PhoenixError::Invalid(
                    "invite query contains invalid percent encoding".into(),
                ));
            }
        }
    }
    let allowed = ["v", "a", "u", "w", "n", "e", "ep", "k"];
    let mut fields = std::collections::BTreeMap::<String, String>::new();
    for (key, value) in parsed.query_pairs() {
        if !allowed.contains(&key.as_ref()) {
            return Err(PhoenixError::Invalid(format!(
                "invite: unknown field `{key}`"
            )));
        }
        if fields.insert(key.to_string(), value.to_string()).is_some() {
            return Err(PhoenixError::Invalid(format!(
                "invite: field `{key}` appears more than once"
            )));
        }
    }
    if fields.get("v").map(String::as_str) != Some("1") {
        return Err(PhoenixError::Invalid(
            "invite version `v` must be `1`".into(),
        ));
    }
    let agent_id = fields
        .get("a")
        .cloned()
        .filter(|value| {
            (1..=128).contains(&value.len())
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
        })
        .ok_or_else(|| PhoenixError::Invalid("invite agent id `a` is missing or invalid".into()))?;
    let url = fields
        .get("u")
        .cloned()
        .filter(|value| !value.is_empty() && value.len() <= 2048)
        .ok_or_else(|| {
            PhoenixError::Invalid("invite gateway address `u` is missing or invalid".into())
        })?;
    let websocket_url = optional_bounded(&fields, "w", 2048)?;
    let name = optional_bounded(&fields, "n", 120)?;
    let expires_at = optional_positive_i64(&fields, "e")?;
    let epoch = optional_positive_u64(&fields, "ep")?;
    let pairing_code = optional_bounded(&fields, "k", 256)?;
    Ok(InviteClaims {
        agent_id,
        url,
        websocket_url,
        name,
        expires_at,
        epoch,
        pairing_code,
    })
}

fn optional_bounded(
    fields: &std::collections::BTreeMap<String, String>,
    key: &str,
    max: usize,
) -> Result<Option<String>> {
    match fields.get(key) {
        None => Ok(None),
        Some(value) if value.is_empty() => Ok(None),
        Some(value) if value.len() <= max && !value.chars().any(char::is_control) => {
            Ok(Some(value.clone()))
        }
        Some(_) => Err(PhoenixError::Invalid(format!(
            "invite field `{key}` is invalid or exceeds {max} bytes"
        ))),
    }
}

fn optional_positive_i64(
    fields: &std::collections::BTreeMap<String, String>,
    key: &str,
) -> Result<Option<i64>> {
    fields
        .get(key)
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .parse::<i64>()
                .ok()
                .filter(|value| *value > 0)
                .ok_or_else(|| {
                    PhoenixError::Invalid(format!(
                        "invite field `{key}` must be a positive integer"
                    ))
                })
        })
        .transpose()
}

fn optional_positive_u64(
    fields: &std::collections::BTreeMap<String, String>,
    key: &str,
) -> Result<Option<u64>> {
    fields
        .get(key)
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .parse::<u64>()
                .ok()
                .filter(|value| *value > 0)
                .ok_or_else(|| {
                    PhoenixError::Invalid(format!(
                        "invite field `{key}` must be a positive integer"
                    ))
                })
        })
        .transpose()
}

/// Allocate the next strictly increasing issuer epoch using SurrealDB CAS.
pub(super) async fn next_epoch(ledger: &dyn CapabilityLedger) -> Result<u64> {
    for _ in 0..MAX_INVITE_ATTEMPTS {
        let current = ledger.get(EPOCHS, EPOCH_RECORD).await?;
        let (minted, consumed, version) = epoch_state(current.as_ref())?;
        let next = minted
            .max(consumed)
            .checked_add(1)
            .ok_or_else(|| PhoenixError::Storage("peer invite epoch is exhausted".into()))?;
        let body = json!({ "minted_epoch": next, "consumed_epoch": consumed });
        match ledger
            .put_and_append_event(
                EPOCHS,
                EPOCH_RECORD,
                "active",
                body,
                Some(version),
                "peer_invite_epoch_minted",
                json!({ "epoch": next }),
            )
            .await
        {
            Ok(_) => return Ok(next),
            Err(error) if is_version_conflict(&error) => continue,
            Err(error) if version == 0 => {
                if ledger.get(EPOCHS, EPOCH_RECORD).await?.is_some() {
                    continue;
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(PhoenixError::Conflict(
        "could not allocate an invite epoch after concurrent updates".into(),
    ))
}

/// Accept only epochs above the durable watermark; same-epoch concurrent
/// redeemers race through CAS, so exactly one can succeed.
pub(super) async fn consume_epoch(ledger: &dyn CapabilityLedger, epoch: u64) -> Result<bool> {
    if epoch == 0 {
        return Ok(false);
    }
    for _ in 0..MAX_INVITE_ATTEMPTS {
        let current = ledger.get(EPOCHS, EPOCH_RECORD).await?;
        let (minted, consumed, version) = epoch_state(current.as_ref())?;
        if epoch <= consumed {
            return Ok(false);
        }
        let body = json!({ "minted_epoch": minted.max(epoch), "consumed_epoch": epoch });
        match ledger
            .put_and_append_event(
                EPOCHS,
                EPOCH_RECORD,
                "active",
                body,
                Some(version),
                "peer_invite_epoch_consumed",
                json!({ "epoch": epoch }),
            )
            .await
        {
            Ok(_) => return Ok(true),
            Err(error) if is_version_conflict(&error) => continue,
            Err(error) if version == 0 => {
                if ledger.get(EPOCHS, EPOCH_RECORD).await?.is_some() {
                    continue;
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(PhoenixError::Conflict(
        "could not consume the invite epoch after concurrent updates".into(),
    ))
}

pub(super) async fn epoch_was_consumed(ledger: &dyn CapabilityLedger, epoch: u64) -> Result<bool> {
    if epoch == 0 {
        return Ok(false);
    }
    let record = ledger.get(EPOCHS, EPOCH_RECORD).await?;
    let (_, consumed, _) = epoch_state(record.as_ref())?;
    Ok(epoch <= consumed)
}

fn epoch_state(
    record: Option<&phoenix_storage_surrealdb::capability_ledger::LedgerRecord>,
) -> Result<(u64, u64, u64)> {
    let Some(record) = record else {
        return Ok((0, 0, 0));
    };
    let minted = record
        .body
        .get("minted_epoch")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            PhoenixError::Storage("peer invite epoch state has an invalid minted watermark".into())
        })?;
    let consumed = record
        .body
        .get("consumed_epoch")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            PhoenixError::Storage(
                "peer invite epoch state has an invalid consumed watermark".into(),
            )
        })?;
    Ok((minted, consumed, record.version))
}

fn is_version_conflict(error: &PhoenixError) -> bool {
    matches!(error, PhoenixError::Invalid(message) if message.starts_with("version_conflict:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::SurrealRepositories;

    #[test]
    fn full_and_address_only_invites_round_trip_without_leaking_secret() {
        let full = InviteClaims {
            agent_id: "phoenix.local:1".into(),
            url: "https://phoenix.example/api".into(),
            websocket_url: Some("wss://phoenix.example/api/peer-network/ws".into()),
            name: Some("Phoenix & Alpha".into()),
            expires_at: Some(1_800_000_000),
            epoch: Some(7),
            pairing_code: Some("secret-code-0123456789".into()),
        };
        let full_uri = build(&full, true).unwrap();
        let decoded = parse(&full_uri).unwrap();
        assert_eq!(decoded, full);

        let public_uri = build(&full, false).unwrap();
        let public = parse(&public_uri).unwrap();
        assert_eq!(public.epoch, None);
        assert_eq!(public.pairing_code, None);
        assert!(!public_uri.contains("secret-code"));
    }

    #[test]
    fn invite_parser_rejects_duplicate_unknown_and_bad_fields() {
        let base = "alpha://connect?v=1&a=alpha-1&u=https%3A%2F%2Falpha.example";
        assert!(parse(&format!("{base}&a=alpha-2")).is_err());
        assert!(parse(&format!("{base}&future=1")).is_err());
        assert!(parse(&format!("{base}&n=bad%2name")).is_err());
        assert!(parse("alpha://connect?v=2&a=alpha-1&u=https%3A%2F%2Falpha.example").is_err());
    }

    #[tokio::test]
    async fn durable_epoch_watermark_rejects_replay_and_advances_after_remote_epoch() {
        let repositories = SurrealRepositories::open_in_memory("bootstrap")
            .await
            .unwrap();
        let ledger = repositories
            .capability_ledger
            .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER);
        assert_eq!(next_epoch(ledger.as_ref()).await.unwrap(), 1);
        assert!(consume_epoch(ledger.as_ref(), 1).await.unwrap());
        assert!(!consume_epoch(ledger.as_ref(), 1).await.unwrap());
        assert!(consume_epoch(ledger.as_ref(), 9).await.unwrap());
        assert!(!consume_epoch(ledger.as_ref(), 8).await.unwrap());
        assert_eq!(next_epoch(ledger.as_ref()).await.unwrap(), 10);
    }
}
