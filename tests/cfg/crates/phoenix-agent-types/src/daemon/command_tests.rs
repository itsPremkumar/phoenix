// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\command.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn prompt_family_roundtrip() {
        rt::<DaemonCommand>(
            r#"{"type":"steer","activeSessionId":"s1","message":"m","content":[{"type":"text","text":"x"}],"streamingBehavior":"steer","queueKey":"q","admissionId":"a1"}"#,
        );
        rt::<DaemonCommand>(
            r#"{"type":"cancel_prompt_admission","activeSessionId":"s1","admissionId":"a1","cancelOwned":true}"#,
        );
