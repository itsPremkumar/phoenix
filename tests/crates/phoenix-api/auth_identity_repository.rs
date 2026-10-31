use std::collections::BTreeSet;
use std::sync::Arc;

use phoenix_api::auth::AuthService;
use phoenix_config::Config;
use phoenix_identity::{Principal, PrincipalKind, Role};
use phoenix_storage::{IdentityRepository, Store};
use tempfile::tempdir;

#[tokio::test]
async fn personal_access_token_resolution_uses_the_injected_identity_repository() {
    let identity_dir = tempdir().unwrap();
    let identity = Store::new(&identity_dir.path().join("identity.db")).unwrap();

    let mut config = Config::default();
    config.auth.enabled = true;
    config.auth.allow_registration = false;
    let service = AuthService::with_repository_and_signing_key(
        &config,
        Arc::new(identity.clone()) as Arc<dyn IdentityRepository>,
        "repository-test-signing-key",
    )
    .unwrap();

    let user_id = service
        .initialize("owner@example.com", "correct horse battery", None)
        .await
        .unwrap();
    let principal = Principal {
        id: user_id,
        kind: PrincipalKind::Session,
        email: Some("owner@example.com".into()),
        display_name: None,
        roles: BTreeSet::from([Role::Owner]),
        scopes: BTreeSet::new(),
        token_id: None,
    };
    let (token, _) = service
        .create_personal_access_token(&principal, "test", &["threads:read".into()], None)
        .await
        .unwrap();

    let resolved = service.resolve_bearer(&token).await.unwrap();
    assert_eq!(resolved.id, user_id);
    assert_eq!(resolved.kind, PrincipalKind::PersonalAccessToken);
    assert_eq!(resolved.scopes, BTreeSet::from(["threads:read".into()]));
}
