// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\ids.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn round_trips_with_prefix() {
        let id = RunId::new();
        let rendered = id.to_string();
        assert!(rendered.starts_with("run_"));
        let parsed: RunId = rendered.parse().unwrap();
        assert_eq!(id, parsed);
    }

    #[test]
    fn accepts_bare_uuid() {
        let uuid = Uuid::now_v7();
        let parsed: TaskId = uuid.to_string().parse().unwrap();
        assert_eq!(parsed.as_uuid(), uuid);
    }

    #[test]
    fn rejects_garbage() {
        let err = "not-a-uuid".parse::<GoalId>().unwrap_err();
        assert_eq!(err.kind, "goal");
    }

    #[test]
    fn serializes_as_prefixed_string() {
        let id = ThreadId::new();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{}\"", id));
        let back: ThreadId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, back);
    }

    #[test]
    fn ids_are_time_ordered() {
        let a = MessageId::new();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = MessageId::new();
        assert!(a < b, "uuid v7 identifiers must sort by creation time");
    }
