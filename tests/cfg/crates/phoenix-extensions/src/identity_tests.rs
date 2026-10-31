// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-extensions\src\identity.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_three_identities_are_distinct_types() {
        // The compiler refuses to mix them, which is the point of the newtypes.
        let extension = ExtensionId::new("telegram");
        let vendor = VendorId::new("telegram");
        let credential = CredentialName::new("telegram_bot_token");
        assert_eq!(extension.as_str(), "telegram");
        assert_eq!(vendor.as_str(), "telegram");
        assert_eq!(credential.as_str(), "telegram_bot_token");
    }

    #[test]
    fn a_vendor_credential_binds_both_halves() {
        let bound = VendorCredential {
            vendor: VendorId::new("google"),
            name: CredentialName::new("google_oauth_token"),
        };
        assert_eq!(bound.vendor.as_str(), "google");
        assert_eq!(bound.name.as_str(), "google_oauth_token");
    }
