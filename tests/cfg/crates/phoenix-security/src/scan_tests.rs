// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\scan.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_finding_names_the_field_and_never_the_value() {
        let value = json!({"bot": {"soul": "the key is sk-abcdefghijklmnop"}});
        let findings = scan_json(&value);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].field, "bot.soul");
        assert_eq!(findings[0].kind, "an API key");
        let report = serde_json::to_string(&findings[0].to_json()).unwrap();
        assert!(!report.contains("abcdefghijklmnop"));
