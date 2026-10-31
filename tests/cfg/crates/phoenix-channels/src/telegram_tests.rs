// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\telegram.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_update_becomes_an_inbound_message() {
        let adapter = TelegramAdapter::new("token");
        let update = json!({
            "update_id": 1,
            "message": {
                "message_id": 42,
                "from": {"id": 7, "username": "someone"},
                "chat": {"id": -100, "type": "group"},
                "text": "hello there"
            }
