// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-acp\src\protocol.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_text_block_round_trips() {
        let block = ContentBlock::Text { text: "hi".into() };
        let json = serde_json::to_value(&block).expect("serializes");
        assert_eq!(json["type"], "text");
        assert_eq!(json["text"], "hi");
        let back: ContentBlock = serde_json::from_value(json).expect("parses");
        assert_eq!(block, back);
    }

    #[test]
    fn an_image_block_uses_the_camel_case_mime_type() {
        let block = ContentBlock::Image {
            data: "AAAA".into(),
            mime_type: "image/png".into(),
            uri: None,
        };
        let json = serde_json::to_value(&block).expect("serializes");
        assert_eq!(json["mimeType"], "image/png");
    }

    #[test]
    fn a_session_update_is_tagged() {
        let update = SessionUpdate::AgentMessageChunk {
            content: ContentBlock::Text { text: "x".into() },
        };
        let json = serde_json::to_value(&update).expect("serializes");
        assert_eq!(json["sessionUpdate"], "agent_message_chunk");
