// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\auth.rs
// original inline module name: tests

    use super::*;
    use phoenix_identity::Resource;
    use tempfile::tempdir;

    async fn service(allow_registration: bool) -> (AuthService, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("auth.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.allow_registration = allow_registration;
        config.auth.secure_cookies = false;
        let service = AuthService::with_signing_key(store, &config, "test-signing-key").unwrap();
        (service, dir)
    }

    #[tokio::test]
    async fn setup_state_transitions_from_uninitialized() {
        let (service, _dir) = service(false).await;
        assert!(service.needs_setup().await.unwrap());
        service
            .initialize("owner@example.com", "correct horse battery", Some("Owner"))
            .await
            .unwrap();
        assert!(!service.needs_setup().await.unwrap());
        // A second initialize is rejected.
        assert!(service
            .initialize("other@example.com", "correct horse battery", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn login_returns_a_usable_session_token() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();

        let (token, user_id) = service
            .login("owner@example.com", "correct horse battery")
            .await
            .unwrap();
        let principal = service.resolve_session(&token).await.unwrap();
        assert_eq!(principal.id, user_id);
        assert_eq!(principal.kind, PrincipalKind::Session);
        assert!(principal.has_role(Role::Owner));
    }

    #[tokio::test]
    async fn login_rejects_a_wrong_password() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        assert!(service
            .login("owner@example.com", "wrong password here")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn registration_is_disabled_by_default() {
        let (service, _dir) = service(false).await;
        assert!(service
            .register("new@example.com", "correct horse battery", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn registered_account_is_a_viewer_until_promoted() {
        let (service, _dir) = service(true).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let id = service
            .register("new@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let user = service.identity().get_user(id).await.unwrap().unwrap();
        assert_eq!(user.roles, vec!["viewer".to_string()]);
    }

    #[tokio::test]
    async fn personal_access_token_resolves_to_its_owner() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };

        let (token, _) = service
            .create_personal_access_token(&principal, "ci", &["threads:read".into()], None)
            .await
            .unwrap();
        let resolved = service.resolve_bearer(&token).await.unwrap();
        assert_eq!(resolved.id, owner);
        assert_eq!(resolved.kind, PrincipalKind::PersonalAccessToken);
        // The scope narrows what the token may do.
        assert!(service.allows(
            &resolved,
            Permission::new(Resource::Threads, phoenix_identity::Action::Read)
        ));
        assert!(!service.allows(
            &resolved,
            Permission::new(Resource::Tasks, phoenix_identity::Action::Execute)
        ));
    }

    #[tokio::test]
    async fn revoked_token_no_longer_resolves() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };
        let (token, id) = service
            .create_personal_access_token(&principal, "ci", &[], None)
            .await
            .unwrap();
        assert!(service.resolve_bearer(&token).await.is_ok());
        service
            .identity()
            .revoke_personal_access_token(id, owner)
            .await
            .unwrap();
        assert!(service.resolve_bearer(&token).await.is_err());
    }

    #[tokio::test]
    async fn logout_revokes_the_session() {
        let (service, _dir) = service(false).await;
        service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let (token, _) = service
            .login("owner@example.com", "correct horse battery")
            .await
            .unwrap();
        assert!(service.logout(&token).await.unwrap());
        assert!(service.resolve_session(&token).await.is_err());
    }

    #[tokio::test]
    async fn password_change_requires_the_current_password() {
        let (service, _dir) = service(false).await;
        let owner = service
            .initialize("owner@example.com", "correct horse battery", None)
            .await
            .unwrap();
        let principal = Principal {
            id: owner,
            kind: PrincipalKind::Session,
            email: Some("owner@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([Role::Owner]),
            scopes: BTreeSet::new(),
            token_id: None,
        };
        assert!(service
            .change_password(&principal, "not the password", "another good password")
            .await
            .is_err());
        service
            .change_password(&principal, "correct horse battery", "another good password")
            .await
            .unwrap();
        assert!(service
            .login("owner@example.com", "another good password")
            .await
            .is_ok());
    }
