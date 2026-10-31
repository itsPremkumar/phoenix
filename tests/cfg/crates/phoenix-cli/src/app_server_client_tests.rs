// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\app_server_client.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_request_is_written_as_one_json_line() {
        let request = Request::new(1, "initialize", json!({}));
        let line = serde_json::to_string(&request).unwrap();
        assert!(!line.contains('\n'));
        let parsed: Request = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed.method, "initialize");
        assert_eq!(parsed.jsonrpc, "2.0");
    }
