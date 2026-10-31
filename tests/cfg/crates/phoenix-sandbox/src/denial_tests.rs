// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\denial.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn classifies_common_denials() {
        let denial = classify_denial("mkdir: cannot create directory: Permission denied", Some(1))
            .expect("denied");
        assert_eq!(denial.reason, "permission_denied");

        let denial = classify_denial("Operation not permitted\n", Some(1)).expect("not permitted");
        assert_eq!(denial.reason, "operation_not_permitted");

        let denial =
            classify_denial("bash: /x: Read-only file system", Some(1)).expect("ro file system");
        assert_eq!(denial.reason, "read_only_file_system");
    }

    #[test]
    fn quick_reject_codes_are_not_denials() {
        assert!(classify_denial("permission denied", Some(127)).is_none());
        assert!(classify_denial("permission denied", Some(2)).is_none());
        assert!(classify_denial("all good", Some(0)).is_none());
    }
