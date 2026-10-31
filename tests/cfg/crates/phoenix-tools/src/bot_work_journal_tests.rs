// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\bot_work_journal.rs
// original inline module name: tests

    use super::{apply_blocker_lifecycle, content_terms, stable_entry_id, PRIVATE_REASONING_PATTERN, SECRET_PATTERN};
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn journal_policy_rejects_credentials_and_hidden_reasoning() {
        assert!(SECRET_PATTERN.is_match("token=abcd1234"));
        assert!(PRIVATE_REASONING_PATTERN.is_match("chain of thought: private"));
        assert!(!SECRET_PATTERN.is_match("token was refreshed"));
    }

    #[test]
    fn blocker_closes_on_exact_completion_or_evidenced_outcome() {
        let now = Utc::now();
        let mut blockers = vec![json!({"bot":"coder","title":"publish the release","opened_at":now.to_rfc3339(),"opened_day":"2026-10-29","closed_at":null})];
        apply_blocker_lifecycle(&mut blockers, &json!({"completed":"publish the release","state":"done"}), &now);
        assert!(!blockers[0]["closed_at"].is_null());

        let mut blockers = vec![json!({"bot":"coder","title":"publish the release","opened_at":now.to_rfc3339(),"opened_day":"2026-10-29","closed_at":null})];
        apply_blocker_lifecycle(&mut blockers, &json!({"outcome":"published the release","state":"done"}), &now);
        assert!(!blockers[0]["closed_at"].is_null());
    }

    #[test]
    fn journal_entry_ids_are_stable_and_terms_drop_common_words() {
        assert_eq!(stable_entry_id("bot", "thread", "run", "call"), stable_entry_id("bot", "thread", "run", "call"));
        assert_ne!(stable_entry_id("bot", "thread", "run", "call"), stable_entry_id("other", "thread", "run", "call"));
        assert_ne!(stable_entry_id("bot", "thread", "run", "call"), stable_entry_id("bot", "other-thread", "run", "call"));
        let terms = content_terms("publish the release");
        assert!(terms.contains("publish"));
        assert!(terms.contains("release"));
        assert_eq!(terms.len(), 2);
    }
