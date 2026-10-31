// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-identity\src\permission.rs
// original inline module name: tests

    use super::*;
    use crate::principal::UserId;

    fn principal_with(roles: &[Role]) -> Principal {
        Principal {
            id: UserId::new(),
            kind: crate::principal::PrincipalKind::Session,
            email: Some("a@b.c".into()),
            display_name: None,
            roles: roles.iter().copied().collect(),
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[test]
    fn anonymous_is_denied_everything() {
        let policy = RbacPolicy::default_policy();
        assert!(!policy.allows(
            &Principal::anonymous(),
            Permission::new(Resource::Threads, Action::Read)
        ));
    }

    #[test]
    fn owner_may_administer_users() {
        let policy = RbacPolicy::default_policy();
        let owner = principal_with(&[Role::Owner]);
        assert!(policy.allows(&owner, Permission::new(Resource::Users, Action::Admin)));
    }

    #[test]
    fn operator_may_run_tasks_but_not_administer_users() {
        let policy = RbacPolicy::default_policy();
        let operator = principal_with(&[Role::Operator]);
        assert!(policy.allows(&operator, Permission::new(Resource::Tasks, Action::Execute)));
        assert!(!policy.allows(&operator, Permission::new(Resource::Users, Action::Admin)));
        assert!(!policy.allows(
            &operator,
            Permission::new(Resource::Settings, Action::Write)
        ));
    }

    #[test]
    fn run_cancellation_is_a_distinct_operator_permission() {
        let policy = RbacPolicy::default_policy();
        let operator = principal_with(&[Role::Operator]);
        let cancel = "runs:cancel".parse::<Permission>().unwrap();
        assert_eq!(cancel, Permission::new(Resource::Runs, Action::Cancel));
        assert!(policy.allows(&operator, cancel));
    }

    #[test]
    fn viewer_is_read_only() {
        let policy = RbacPolicy::default_policy();
        let viewer = principal_with(&[Role::Viewer]);
        assert!(policy.allows(&viewer, Permission::new(Resource::Threads, Action::Read)));
        assert!(!policy.allows(&viewer, Permission::new(Resource::Threads, Action::Write)));
    }

    #[test]
    fn unknown_role_is_rejected_at_compile_time() {
        let mut grants = BTreeMap::new();
        grants.insert("wizard".to_string(), vec!["threads:read".to_string()]);
        let error = RbacPolicy::from_config(&grants).unwrap_err();
        assert!(matches!(error, AuthzError::UnknownName(_)));
    }

    #[test]
    fn unknown_permission_is_rejected_at_compile_time() {
        let mut grants = BTreeMap::new();
        grants.insert("viewer".to_string(), vec!["teapots:read".to_string()]);
        assert!(RbacPolicy::from_config(&grants).is_err());
    }

    #[test]
    fn scope_can_only_narrow() {
        let policy = RbacPolicy::default_policy();
        let mut principal = principal_with(&[Role::Operator]);
        principal.scopes.insert("threads:read".to_string());
        assert!(policy.allows(&principal, Permission::new(Resource::Threads, Action::Read)));
        assert!(!policy.allows(
            &principal,
            Permission::new(Resource::Tasks, Action::Execute)
        ));
    }

    #[test]
    fn wildcard_permission_parses() {
        let mut grants = BTreeMap::new();
        grants.insert("operator".to_string(), vec!["threads:*".to_string()]);
        let policy = RbacPolicy::from_config(&grants).unwrap();
        let operator = principal_with(&[Role::Operator]);
        assert!(policy.allows(
            &operator,
            Permission::new(Resource::Threads, Action::Delete)
        ));
        assert!(!policy.allows(&operator, Permission::new(Resource::Tasks, Action::Read)));
    }
