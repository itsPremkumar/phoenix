//! The peer network.
//!
//! Peers are other Phoenix installations. Two installations may do four things, and the
//! tables here record exactly those four and nothing more:
//!
//! * **Identify.** Every installation has a durable identifier — the fingerprint of its
//!   signing key — and a name the operator chose.
//! * **Discover.** An installation advertises the addresses it can be reached on.
//!   Discovery is advertisement, not proof of reachability.
//! * **Pair.** An invite is produced locally, carried to the peer (its payload is what
//!   a QR code would render), and accepted once. A pairing carries the scope the peer
//!   may read.
//! * **Receipt.** A message handed to a peer gets a receipt: sent, delivered, read or
//!   failed, and why when it failed.
//!
//! The transport is honest about itself. Until a real libp2p adapter is wired, every
//! identity reports `transport_state = "unavailable"`, and a caller that asks whether a
//! peer is reachable is told no, not yes-quietly.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};

/// The transport reports itself unavailable until a real adapter is wired.
pub const TRANSPORT_STATE: &str = "unavailable";

/// Stable SurrealDB owner for the one peer network attached to a local installation.
/// SQLite stores peers at installation scope, so authenticated account changes must
/// not create a separate view of the same installation's network.
pub const NETWORK_OWNER: &str = "__phoenix_network__";

/// The pairing scopes, from narrowest to widest.
pub const SCOPE_REPORTS: &str = "reports";
pub const SCOPE_TRANSCRIPT: &str = "transcript";
pub const SCOPE_FULL: &str = "full";

const IDENTITY_COLUMNS: &str = "id, name, addresses, transport_state, created_at, updated_at";
const INVITE_COLUMNS: &str =
    "id, code, suggested_name, state, expires_at, created_by, created_at, accepted_by, accepted_at";
const PAIRING_COLUMNS: &str = "peer_id, state, scope, hide_from_ui, paired_at, revoked_at";
const RECEIPT_COLUMNS: &str = "id, message_id, to_peer_id, state, detail, created_at, updated_at";

/// A peer identity.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PeerIdentityRow {
    pub id: String,
    /// Stable protocol identity for this installation's local card. Remote
    /// peer rows leave it unset; it is distinct from the storage record ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub name: String,
    pub addresses: String,
    pub transport_state: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// An invite.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PeerInviteRow {
    pub id: String,
    pub code: String,
    pub suggested_name: String,
    pub state: String,
    pub expires_at: String,
    pub created_by: Option<String>,
    pub created_at: String,
    pub accepted_by: Option<String>,
    pub accepted_at: Option<String>,
}

/// A pairing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PeerPairingRow {
    pub peer_id: String,
    pub state: String,
    pub scope: String,
    pub hide_from_ui: bool,
    pub paired_at: String,
    pub revoked_at: Option<String>,
}

/// A delivery receipt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PeerReceiptRow {
    pub id: String,
    pub message_id: String,
    pub to_peer_id: String,
    pub state: String,
    pub detail: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

fn identity_row(row: &Row<'_>) -> rusqlite::Result<PeerIdentityRow> {
    Ok(PeerIdentityRow {
        id: row.get(0)?,
        agent_id: None,
        name: row.get(1)?,
        addresses: row.get(2)?,
        transport_state: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn invite_row(row: &Row<'_>) -> rusqlite::Result<PeerInviteRow> {
    Ok(PeerInviteRow {
        id: row.get(0)?,
        code: row.get(1)?,
        suggested_name: row.get(2)?,
        state: row.get(3)?,
        expires_at: row.get(4)?,
        created_by: row.get(5)?,
        created_at: row.get(6)?,
        accepted_by: row.get(7)?,
        accepted_at: row.get(8)?,
    })
}

fn pairing_row(row: &Row<'_>) -> rusqlite::Result<PeerPairingRow> {
    Ok(PeerPairingRow {
        peer_id: row.get(0)?,
        state: row.get(1)?,
        scope: row.get(2)?,
        hide_from_ui: row.get::<_, i64>(3)? != 0,
        paired_at: row.get(4)?,
        revoked_at: row.get(5)?,
    })
}

fn receipt_row(row: &Row<'_>) -> rusqlite::Result<PeerReceiptRow> {
    Ok(PeerReceiptRow {
        id: row.get(0)?,
        message_id: row.get(1)?,
        to_peer_id: row.get(2)?,
        state: row.get(3)?,
        detail: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

/// Whether a scope is one a pairing may carry.
pub fn scope_valid(value: &str) -> bool {
    matches!(value, SCOPE_REPORTS | SCOPE_TRANSCRIPT | SCOPE_FULL)
}

impl crate::Store {
    /// Persist the installation's fixed local peer identifier while allowing
    /// the operator to update only its advertised addresses.
    pub async fn ensure_local_peer_identity(
        &self,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        const LOCAL_ID: &str = "__phoenix_local_installation__";
        if name.trim().is_empty() || name.trim().len() > 120 {
            return Err(PhoenixError::Invalid(
                "the local peer name must contain between 1 and 120 bytes".into(),
            ));
        }
        match self.peer_identity(LOCAL_ID).await? {
            Some(identity) => {
                self.upsert_identity_row(LOCAL_ID, &identity.name, addresses).await?;
            }
            None => {
                self.upsert_identity_row(LOCAL_ID, name.trim(), addresses).await?;
            }
        }
        self.peer_identity(LOCAL_ID)
            .await?
            .ok_or_else(|| PhoenixError::Internal("local peer identity disappeared after upsert".into()))
    }

    /// Record this installation's identity.
    ///
    /// The identifier is the caller's fingerprint; the store records it durably and
    /// reports the transport as unavailable, whatever the caller claims, because honest
    /// transport state comes from the transport, not from the caller.
    pub async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        if fingerprint.trim().is_empty() || name.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "an identity needs a fingerprint and a name".into(),
            ));
        }
        let _ = self
            .upsert_identity_row(fingerprint.trim(), name.trim(), addresses)
            .await?;
        self.peer_identity(fingerprint.trim())
            .await?
            .ok_or_else(|| {
                PhoenixError::Internal("the identity was written and cannot be read".into())
            })
    }

    async fn upsert_identity_row(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let fingerprint = fingerprint.to_string();
        let name = name.to_string();
        let addresses_json = serde_json::to_string(addresses).unwrap_or_else(|_| "[]".to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "INSERT INTO peer_identities (id, name, addresses, transport_state, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, datetime('now'), datetime('now'))
                         ON CONFLICT (id) DO UPDATE SET name = excluded.name, addresses = excluded.addresses, updated_at = datetime('now')",
                        params![fingerprint, name, addresses_json, TRANSPORT_STATE],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The local identity, if one is recorded.
    pub async fn peer_identity(&self, fingerprint: &str) -> Result<Option<PeerIdentityRow>> {
        let pool = self.pool.clone();
        let fingerprint = fingerprint.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {IDENTITY_COLUMNS} FROM peer_identities WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![fingerprint], identity_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The discovered peers: every identity the store knows about.
    pub async fn list_peer_identities(&self, limit: usize) -> Result<Vec<PeerIdentityRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {IDENTITY_COLUMNS} FROM peer_identities WHERE id != '' ORDER BY created_at DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.max(1) as i64], identity_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Produce an invite.
    ///
    /// The code is the single-use secret the peer needs; it is not a hash, because
    /// hashing it would stop the peer from being able to use it.
    pub async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> Result<PeerInviteRow> {
        if !(1..=86_400).contains(&ttl_secs) {
            return Err(PhoenixError::Invalid("peer invite TTL must be between 1 and 86400 seconds".into()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let code = format!("phx-peer-1:{}", uuid::Uuid::new_v4().simple());
        let expires = chrono::Utc::now() + chrono::Duration::seconds(ttl_secs);
        let row = PeerInviteRow {
            id: id.clone(),
            code: code.clone(),
            suggested_name: suggested_name.trim().to_string(),
            state: "open".into(),
            expires_at: expires.to_rfc3339(),
            created_by: created_by.map(str::to_string),
            created_at: chrono::Utc::now().to_rfc3339(),
            accepted_by: None,
            accepted_at: None,
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO peer_invites (id, code, suggested_name, state, expires_at, created_by, created_at, accepted_by, accepted_at) VALUES (?1, ?2, ?3, 'open', ?4, ?5, ?6, NULL, NULL)",
                    params![stored.id, stored.code, stored.suggested_name, stored.expires_at, stored.created_by, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// Load the newest currently usable invitation without changing its state.
    pub async fn latest_open_peer_invite(&self) -> Result<Option<PeerInviteRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {INVITE_COLUMNS} FROM peer_invites WHERE state = 'open' ORDER BY created_at DESC LIMIT 1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let invite = statement
                    .query_row([], invite_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(invite.filter(|invite| {
                    chrono::DateTime::parse_from_rfc3339(&invite.expires_at)
                        .is_ok_and(|expires| expires > chrono::Utc::now())
                }))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Accept an invite.
    ///
    /// An invite is accepted exactly once, and only while it is open and not expired.
    /// Accepting it records the peer's identity and creates the pairing, so the two
    /// installations are now related in the store's own terms.
    pub async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        let pool = self.pool.clone();
        let code = code.trim().to_string();
        let peer_id = peer_id.trim().to_string();
        let peer_name = peer_name.trim().to_string();
        let (invite_id, expires_at) = tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                // The read on this connection, with its types named: the probe and
                // the acceptance must agree on what is read before either acts.
                let row: Option<(String, String)> = conn
                    .query_row(
                        "SELECT id, expires_at FROM peer_invites WHERE code = ?1 AND state = 'open'",
                        params![code],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                row.ok_or_else(|| PhoenixError::NotFound { entity: "invite", id: code.clone() })
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;

        // The invite must not be expired.
        let parsed = chrono::DateTime::parse_from_rfc3339(&expires_at).map_err(|error| {
            PhoenixError::Internal(format!("the invite's expiry is not a time: {error}"))
        })?;
        if parsed < chrono::Utc::now() {
            let pool = self.pool.clone();
            let invite_id = invite_id.clone();
            tokio::task::spawn_blocking(move || {
                pool.with_conn(|conn| {
                    conn.execute(
                        "UPDATE peer_invites SET state = 'expired' WHERE id = ?1 AND state = 'open'",
                        params![invite_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
                })
            })
            .await
            .map_err(|error| PhoenixError::Internal(error.to_string()))??;
            return Err(PhoenixError::Invalid("the invite has expired".into()));
        }

        // The identity and the pairing.
        self.peer_ident(peer_id.clone(), peer_name).await?;
        let pairing = self
            .pair_with_peer(&peer_id, SCOPE_TRANSCRIPT, false)
            .await?;

        // Mark the invite accepted, single-use.
        let pool = self.pool.clone();
        let accepted_id = invite_id.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE peer_invites SET state = 'accepted', accepted_at = datetime('now') WHERE id = ?1 AND state = 'open'",
                        params![accepted_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::Invalid("the invite was already taken".into()));
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;

        let fresh = self.peer_invite_accepted(&invite_id).await?.unwrap();
        Ok((fresh, pairing))
    }

    async fn peer_invite_accepted(&self, invite_id: &str) -> Result<Option<PeerInviteRow>> {
        let pool = self.pool.clone();
        let invite_id = invite_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {INVITE_COLUMNS} FROM peer_invites WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![invite_id], invite_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a remote identity without pairing with it.
    async fn peer_ident(&self, peer_id: String, peer_name: String) -> Result<()> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT OR IGNORE INTO peer_identities (id, name, addresses, transport_state, created_at, updated_at) VALUES (?1, ?2, '[]', ?3, datetime('now'), datetime('now'))",
                    params![peer_id, peer_name, TRANSPORT_STATE],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Pair with a peer.
    ///
    /// Re-pairing updates the pair's scope: the states are pending → paired → revoked,
    /// in that order, and a move backwards from `paired` to `pending` is not a thing
    /// this store can express truthfully, so it is refused.
    pub async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow> {
        if !scope_valid(scope) {
            return Err(PhoenixError::Invalid(format!(
                "a pairing's scope must be one of `reports`, `transcript`, `full`"
            )));
        }
        if peer_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a pairing needs the peer".into()));
        }
        let existing = self.peer_pairing(peer_id).await?;
        if let Some(pairing) = &existing {
            if pairing.state == "revoked" {
                return Err(PhoenixError::Invalid(
                    "a revoked peer must be deleted before it can be paired again".into(),
                ));
            }
        }
        // The pairing hangs off an identity: a peer that was never introduced
        // cannot be paired, and the refusal names why instead of leaving the
        // refusal to a database constraint no one can read.
        if self.peer_identity(peer_id.trim()).await?.is_none() {
            return Err(PhoenixError::Invalid(format!(
                "the peer `{}` is not known; the peer must be introduced before it is paired",
                peer_id.trim()
            )));
        }
        let pool = self.pool.clone();
        let peer_id = peer_id.trim().to_string();
        let scope = scope.to_string();
        let hide = i64::from(hide_from_ui);
        // A clone for the read-back: the write took the id into the closure above.
        let read_back = peer_id.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO peer_pairings (peer_id, state, scope, hide_from_ui, paired_at, revoked_at) VALUES (?1, 'paired', ?2, ?3, datetime('now'), NULL)
                     ON CONFLICT (peer_id) DO UPDATE SET state = 'paired', scope = excluded.scope, hide_from_ui = excluded.hide_from_ui, revoked_at = NULL",
                    params![peer_id, scope, hide],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        self.peer_pairing(read_back.trim()).await?.ok_or_else(|| {
            PhoenixError::Internal("the pairing was written and cannot be read".into())
        })
    }

    /// The pairing with a peer.
    pub async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>> {
        let pool = self.pool.clone();
        let peer_id = peer_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {PAIRING_COLUMNS} FROM peer_pairings WHERE peer_id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![peer_id], pairing_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The live pairings.
    pub async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {PAIRING_COLUMNS} FROM peer_pairings WHERE state = 'paired' ORDER BY paired_at ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], pairing_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Revoke a pairing.
    pub async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let peer_id = peer_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE peer_pairings SET state = 'revoked', revoked_at = datetime('now') WHERE peer_id = ?1 AND state = 'paired'",
                        params![peer_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a receipt for a message handed to a peer.
    pub async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> Result<PeerReceiptRow> {
        if !matches!(state, "sent" | "delivered" | "read" | "failed") {
            return Err(PhoenixError::Invalid(format!(
                "a receipt is one of sent, delivered, read, failed, not `{state}`"
            )));
        }
        let existing = self.peer_receipt(message_id, to_peer_id).await?;
        let mut row = match existing {
            Some(row) => row,
            None => PeerReceiptRow {
                id: uuid::Uuid::new_v4().to_string(),
                message_id: message_id.trim().to_string(),
                to_peer_id: to_peer_id.trim().to_string(),
                state: "sent".into(),
                detail: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
            },
        };
        row.state = state.to_string();
        row.detail = detail.map(str::to_string);
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO peer_receipts (id, message_id, to_peer_id, state, detail, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (message_id, to_peer_id) DO UPDATE SET state = excluded.state, detail = excluded.detail, updated_at = excluded.updated_at",
                    params![stored.id, stored.message_id, stored.to_peer_id, stored.state, stored.detail, stored.created_at, stored.updated_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The receipt for one message and one peer.
    pub async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> Result<Option<PeerReceiptRow>> {
        let pool = self.pool.clone();
        let message_id = message_id.trim().to_string();
        let to_peer_id = to_peer_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {RECEIPT_COLUMNS} FROM peer_receipts WHERE message_id = ?1 AND to_peer_id = ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![message_id, to_peer_id], receipt_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    async fn store() -> crate::Store {
        let dir = tempdir().unwrap();
        crate::Store::new(&dir.path().join("peers.db")).unwrap()
    }

    #[tokio::test]
    async fn the_transport_reports_itself_honestly() {
        assert_eq!(TRANSPORT_STATE, "unavailable");
        let store = store().await;
        let identity = store
            .upsert_peer_identity("fp-1", "home", &[])
            .await
            .unwrap();
        assert_eq!(identity.transport_state, "unavailable");
    }

    #[tokio::test]
    async fn an_invite_is_created_open_and_accepted_once() {
        let store = store().await;
        let invite = store
            .create_peer_invite("neighbour", None, 3_600)
            .await
            .unwrap();
        assert_eq!(invite.state, "open");
        assert!(invite.code.starts_with("phx-peer-1:"));

        let (_, pairing) = store
            .accept_peer_invite(&invite.code, "remote-fp", "neighbour")
            .await
            .unwrap();
        assert_eq!(pairing.state, "paired");

        // A second acceptance of the same code is refused.
        assert!(store
            .accept_peer_invite(&invite.code, "remote-fp-2", "neighbour")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn an_expired_invite_is_refused() {
        let store = store().await;
        let invite = store
            .create_peer_invite("neighbour", None, 3_600)
            .await
            .unwrap();
        // Expire the invite by hand — the clock is part of the test.
        let pool = store.pool.clone();
        pool.with_conn(|conn| {
            conn.execute(
                "UPDATE peer_invites SET expires_at = '2000-01-01T00:00:00Z' WHERE code = ?1",
                params![invite.code],
            )
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
            Ok(())
        })
        .unwrap();
        assert!(store
            .accept_peer_invite(&invite.code, "remote-fp", "neighbour")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_pairing_covers_three_scopes_and_revokes() {
        let store = store().await;
        // A pairing hangs off an identity, so the peer is introduced first.
        store
            .upsert_peer_identity("fp-x", "neighbour", &[])
            .await
            .unwrap();
        for scope in ["reports", "transcript", "full"] {
            store.pair_with_peer("fp-x", scope, false).await.unwrap();
            let pairing = store.peer_pairing("fp-x").await.unwrap().unwrap();
            assert_eq!(pairing.scope, scope);
        }
        assert!(!scope_valid("everything"));
        assert!(store.revoke_peer_pairing("fp-x").await.unwrap());
        let revoked = store.peer_pairing("fp-x").await.unwrap().unwrap();
        assert_eq!(revoked.state, "revoked");
        // A revoked pairing is not re-paired; it is deleted first.
        assert!(store
            .pair_with_peer("fp-x", SCOPE_FULL, false)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_receipt_moves_between_states_and_records_why_it_failed() {
        let store = store().await;
        // A receipt hangs off a pairing, and a pairing hangs off an identity.
        store
            .upsert_peer_identity("fp-1", "neighbour", &[])
            .await
            .unwrap();
        store
            .pair_with_peer("fp-1", SCOPE_REPORTS, false)
            .await
            .unwrap();
        let receipt = store
            .record_peer_receipt("m1", "fp-1", "sent", None)
            .await
            .unwrap();
        assert_eq!(receipt.state, "sent");
        let receipt = store
            .record_peer_receipt("m1", "fp-1", "failed", Some("the peer vanished"))
            .await
            .unwrap();
        assert_eq!(receipt.state, "failed");
        assert_eq!(receipt.detail.as_deref(), Some("the peer vanished"));
        // A receipt whose state is not one of the four is refused.
        assert!(store
            .record_peer_receipt("m1", "fp-1", "eaten", None)
            .await
            .is_err());
    }
}
