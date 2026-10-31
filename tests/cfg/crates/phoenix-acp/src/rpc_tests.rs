// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-acp\src\rpc.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_parses() {
        let request =
            parse_request(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .expect("parses");
        assert_eq!(request.method, "initialize");
        assert_eq!(request.id, Some(json!(1)));
        assert!(!request.is_notification());
