use chrono::{Duration, Utc};
use phoenix_security::identity::{Principal, Role};
use phoenix_security::identity::{SessionId, TokenId, UserId};
use phoenix_storage_surrealdb::{
    IdentityRepository, OwnedResource, Ownership, OwnershipRepository,
};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealIdentityRepository};

#[tokio::test]
async fn identity_accounts_sessions_tokens_and_signing_key_round_trip() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let repo = SurrealIdentityRepository::new(engine);
    let user = UserId::new();
    repo.create_user(
        user,
        "Alpha@Example.com",
        Some("Alpha"),
        "argon-hash",
        &["owner".into()],
    )
    .await
    .expect("create user");
    assert_eq!(repo.count_users().await.expect("count users"), 1);
    assert_eq!(
        repo.get_user_by_email("alpha@example.com")
            .await
            .expect("find user")
            .unwrap()
            .id,
        user
    );

    let session = SessionId::new();
    repo.create_session(
        session,
        user,
        "session-hash",
        &(Utc::now() + Duration::hours(1)).to_rfc3339(),
        Some("test"),
        None,
    )
    .await
    .expect("create session");
    assert_eq!(
        repo.get_session_by_token_hash("session-hash")
            .await
            .expect("lookup session")
            .unwrap()
            .id,
        session
    );
    assert!(repo.revoke_session(session).await.expect("revoke session"));
    assert!(repo
        .get_session_by_token_hash("session-hash")
        .await
        .expect("revoked session lookup")
        .is_none());

    let token = TokenId::new();
    repo.create_personal_access_token(
        token,
        user,
        "automation",
        "pat-hash",
        &["memory:read".into()],
        None,
    )
    .await
    .expect("create PAT");
    assert_eq!(
        repo.get_personal_access_token_by_hash("pat-hash")
            .await
            .expect("lookup PAT")
            .unwrap()
            .id,
        token
    );
    assert!(repo
        .revoke_personal_access_token(token, user)
        .await
        .expect("revoke PAT"));

    repo.kv_set("auth.signing_key", "stable-key")
        .await
        .expect("persist key");
    assert_eq!(
        repo.kv_get("auth.signing_key")
            .await
            .expect("read key")
            .as_deref(),
        Some("stable-key")
    );
}

#[tokio::test]
async fn ownership_checks_and_claims_use_native_surreal_records() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open SurrealDB");
    let repo = SurrealIdentityRepository::new(engine.clone());
    engine.query::<serde_json::Value>("CREATE memory_item CONTENT { record_id: 'memory-1', memory_type: 'semantic', content: 'owned memory', created_at: time::now(), updated_at: time::now() }").await.expect("create legacy memory");
    let owner = UserId::new();
    let principal = Principal::user(
        owner,
        "owner@example.com",
        [Role::Owner].into_iter().collect(),
    );
    assert_eq!(
        repo.check_ownership(OwnedResource::Memories, "memory-1", &principal)
            .await
            .unwrap(),
        Ownership::Owned
    );
    let claims = OwnershipRepository::claim_legacy_rows(&repo, owner)
        .await
        .unwrap();
    assert!(claims.contains(&(OwnedResource::Memories, 1)));
    assert_eq!(
        repo.check_ownership(OwnedResource::Memories, "memory-1", &principal)
            .await
            .unwrap(),
        Ownership::Owned
    );
    let other = Principal::user(
        UserId::new(),
        "other@example.com",
        [Role::Owner].into_iter().collect(),
    );
    assert_eq!(
        repo.check_ownership(OwnedResource::Memories, "memory-1", &other)
            .await
            .unwrap(),
        Ownership::Foreign
    );
    assert_eq!(
        repo.check_ownership(OwnedResource::Memories, "missing", &principal)
            .await
            .unwrap(),
        Ownership::Missing
    );
    assert!(repo
        .list_owned_ids(OwnedResource::Memories, &owner.to_string(), 10)
        .await
        .unwrap()
        .contains(&"memory-1".to_owned()));
}
