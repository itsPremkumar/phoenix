// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

impl Store {

    #[allow(unused_variables)]
    pub async fn create_user(
        &self,
        id: phoenix_security::identity::UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_user(id, email, display_name, password_hash, roles)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_user(
        &self,
        id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user(id).await
    }

    #[allow(unused_variables)]
    pub async fn get_user_by_email(
        &self,
        email: &str,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user_by_email(email).await
    }

    #[allow(unused_variables)]
    pub async fn count_users(&self) -> phoenix_core::Result<usize> {
        self.repositories.identity.count_users().await
    }

    #[allow(unused_variables)]
    pub async fn list_users(&self) -> phoenix_core::Result<Vec<crate::identity::UserRow>> {
        self.repositories.identity.list_users().await
    }

    #[allow(unused_variables)]
    pub async fn set_user_password(
        &self,
        id: phoenix_security::identity::UserId,
        password_hash: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_password(id, password_hash)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_user_roles(
        &self,
        id: phoenix_security::identity::UserId,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_roles(id, roles).await
    }

    #[allow(unused_variables)]
    pub async fn set_user_status(
        &self,
        id: phoenix_security::identity::UserId,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_status(id, status).await
    }

    #[allow(unused_variables)]
    pub async fn set_user_display_name(
        &self,
        id: phoenix_security::identity::UserId,
        display_name: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_display_name(id, display_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn touch_user_login(&self, id: phoenix_security::identity::UserId) -> phoenix_core::Result<()> {
        self.repositories.identity.touch_user_login(id).await
    }

    #[allow(unused_variables)]
    pub async fn create_session(
        &self,
        id: phoenix_security::identity::SessionId,
        user_id: phoenix_security::identity::UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_session(id, user_id, token_hash, expires_at, user_agent, ip)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::SessionRow>> {
        self.repositories
            .identity
            .get_session_by_token_hash(token_hash)
            .await
    }

    #[allow(unused_variables)]
    pub async fn revoke_session(
        &self,
        id: phoenix_security::identity::SessionId,
    ) -> phoenix_core::Result<bool> {
        self.repositories.identity.revoke_session(id).await
    }

    #[allow(unused_variables)]
    pub async fn revoke_user_sessions(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .revoke_user_sessions(user_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn purge_expired_sessions(&self, before: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .purge_expired_sessions(before)
            .await
    }

    #[allow(unused_variables)]
    pub async fn create_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_personal_access_token(id, user_id, name, token_hash, scopes, expires_at)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::PersonalAccessTokenRow>> {
        self.repositories
            .identity
            .get_personal_access_token_by_hash(token_hash)
            .await
    }

    #[allow(unused_variables)]
    pub async fn touch_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .touch_personal_access_token(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_personal_access_tokens(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<crate::identity::PersonalAccessTokenSummary>> {
        self.repositories
            .identity
            .list_personal_access_tokens(user_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn revoke_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .identity
            .revoke_personal_access_token(id, user_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .ownership
            .resource_owner(resource, id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn check_ownership(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> phoenix_core::Result<crate::ownership::Ownership> {
        self.repositories
            .ownership
            .check_ownership(resource, id, principal)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        owner: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .ownership
            .set_resource_owner(resource, id, owner)
            .await
    }

    #[allow(unused_variables)]
    pub async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::ownership::OwnedResource, usize)>> {
        self.repositories.identity.claim_legacy_rows(owner).await
    }

    #[allow(unused_variables)]
    pub async fn count_legacy_rows(&self) -> phoenix_core::Result<usize> {
        self.repositories.ownership.count_legacy_rows().await
    }

    #[allow(unused_variables)]
    pub async fn list_owned_ids(
        &self,
        resource: crate::ownership::OwnedResource,
        owner: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .ownership
            .list_owned_ids(resource, owner, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn ensure_local_peer_identity(
        &self,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .ensure_local_peer_identity(name, addresses)
            .await
    }

    #[allow(unused_variables)]
    pub async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .upsert_peer_identity(fingerprint, name, addresses)
            .await
    }

    #[allow(unused_variables)]
    pub async fn peer_identity(
        &self,
        fingerprint: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.peer_identity(fingerprint).await
    }

    #[allow(unused_variables)]
    pub async fn list_peer_identities(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.list_peer_identities(limit).await
    }

    #[allow(unused_variables)]
    pub async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .create_peer_invite(suggested_name, created_by, ttl_secs)
            .await
    }

    #[allow(unused_variables)]
    pub async fn latest_open_peer_invite(
        &self,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.latest_open_peer_invite().await
    }

    #[allow(unused_variables)]
    pub async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite(code, peer_id, peer_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .pair_with_peer(peer_id, scope, hide_from_ui)
            .await
    }

    #[allow(unused_variables)]
    pub async fn peer_pairing(
        &self,
        peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerPairingRow>> {
        self.repositories.peers.peer_pairing(peer_id).await
    }

    #[allow(unused_variables)]
    pub async fn list_peer_pairings(
        &self,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerPairingRow>> {
        self.repositories.peers.list_peer_pairings().await
    }

    #[allow(unused_variables)]
    pub async fn revoke_peer_pairing(&self, peer_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.peers.revoke_peer_pairing(peer_id).await
    }

    #[allow(unused_variables)]
    pub async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::peers::PeerReceiptRow> {
        self.repositories
            .peers
            .record_peer_receipt(message_id, to_peer_id, state, detail)
            .await
    }

    #[allow(unused_variables)]
    pub async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerReceiptRow>> {
        self.repositories
            .peers
            .peer_receipt(message_id, to_peer_id)
            .await
    }

}

#[async_trait::async_trait]
impl crate::IdentityRepository for Store {
    async fn create_user(
        &self,
        id: phoenix_security::identity::UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_user(id, email, display_name, password_hash, roles)
            .await
    }
    async fn get_user(
        &self,
        id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user(id).await
    }
    async fn get_user_by_email(
        &self,
        email: &str,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user_by_email(email).await
    }
    async fn count_users(&self) -> phoenix_core::Result<usize> {
        self.repositories.identity.count_users().await
    }
    async fn list_users(&self) -> phoenix_core::Result<Vec<crate::identity::UserRow>> {
        self.repositories.identity.list_users().await
    }
    async fn set_user_password(
        &self,
        id: phoenix_security::identity::UserId,
        password_hash: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_password(id, password_hash)
            .await
    }
    async fn set_user_roles(
        &self,
        id: phoenix_security::identity::UserId,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_roles(id, roles).await
    }
    async fn set_user_status(
        &self,
        id: phoenix_security::identity::UserId,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_status(id, status).await
    }
    async fn set_user_display_name(
        &self,
        id: phoenix_security::identity::UserId,
        display_name: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_display_name(id, display_name)
            .await
    }
    async fn touch_user_login(&self, id: phoenix_security::identity::UserId) -> phoenix_core::Result<()> {
        self.repositories.identity.touch_user_login(id).await
    }
    async fn create_session(
        &self,
        id: phoenix_security::identity::SessionId,
        user_id: phoenix_security::identity::UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_session(id, user_id, token_hash, expires_at, user_agent, ip)
            .await
    }
    async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::SessionRow>> {
        self.repositories
            .identity
            .get_session_by_token_hash(token_hash)
            .await
    }
    async fn revoke_session(&self, id: phoenix_security::identity::SessionId) -> phoenix_core::Result<bool> {
        self.repositories.identity.revoke_session(id).await
    }
    async fn revoke_user_sessions(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .revoke_user_sessions(user_id)
            .await
    }
    async fn purge_expired_sessions(&self, before: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .purge_expired_sessions(before)
            .await
    }
    async fn create_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_personal_access_token(id, user_id, name, token_hash, scopes, expires_at)
            .await
    }
    async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::PersonalAccessTokenRow>> {
        self.repositories
            .identity
            .get_personal_access_token_by_hash(token_hash)
            .await
    }
    async fn touch_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .touch_personal_access_token(id)
            .await
    }
    async fn list_personal_access_tokens(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<crate::identity::PersonalAccessTokenSummary>> {
        self.repositories
            .identity
            .list_personal_access_tokens(user_id)
            .await
    }
    async fn revoke_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .identity
            .revoke_personal_access_token(id, user_id)
            .await
    }
    async fn kv_get(&self, key: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.identity.kv_get(key).await
    }
    async fn kv_set(&self, key: &str, value: &str) -> phoenix_core::Result<()> {
        self.repositories.identity.kv_set(key, value).await
    }
    async fn kv_del(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.identity.kv_del(key).await
    }
    async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::OwnedResource, usize)>> {
        self.repositories.identity.claim_legacy_rows(owner).await
    }
}

#[async_trait::async_trait]
impl crate::OwnershipRepository for Store {
    async fn resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .ownership
            .resource_owner(resource, id)
            .await
    }
    async fn check_ownership(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> phoenix_core::Result<crate::ownership::Ownership> {
        self.repositories
            .ownership
            .check_ownership(resource, id, principal)
            .await
    }
    async fn set_resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        owner: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .ownership
            .set_resource_owner(resource, id, owner)
            .await
    }
    async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::ownership::OwnedResource, usize)>> {
        self.repositories.ownership.claim_legacy_rows(owner).await
    }
    async fn count_legacy_rows(&self) -> phoenix_core::Result<usize> {
        self.repositories.ownership.count_legacy_rows().await
    }
    async fn list_owned_ids(
        &self,
        resource: crate::ownership::OwnedResource,
        owner: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .ownership
            .list_owned_ids(resource, owner, limit)
            .await
    }
}
