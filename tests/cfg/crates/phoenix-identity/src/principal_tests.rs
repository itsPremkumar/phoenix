// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-identity\src\principal.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn ids_round_trip_through_strings() {
        let id = UserId::new();
        let text = id.to_string();
        assert!(text.starts_with("usr_"));
        assert_eq!(text.parse::<UserId>().unwrap(), id);
    }

    #[test]
    fn ids_reject_garbage() {
        assert!("not-a-uuid".parse::<UserId>().is_err());
    }

    #[test]
    fn anonymous_principal_has_no_roles() {
        let principal = Principal::anonymous();
        assert!(!principal.is_authenticated());
        assert!(!principal.can_own_resources());
        assert!(principal.roles.is_empty());
    }

    #[test]
    fn service_principal_cannot_own_user_data() {
        let principal = Principal::service();
        assert!(principal.is_authenticated());
        assert!(!principal.can_own_resources());
        assert!(principal.has_role(Role::Owner));
    }
