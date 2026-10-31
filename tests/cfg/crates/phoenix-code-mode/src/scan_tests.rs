// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-code-mode\src\scan.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_named_call_is_read() {
        let scan = scan_script(
            r#"async function run() { return await tools.call("fs_read", { path: "a" }); }"#,
        );
        assert!(scan.names("fs_read"));
        assert!(!scan.dynamic_calls);
        assert_eq!(scan.call_count, 1);
