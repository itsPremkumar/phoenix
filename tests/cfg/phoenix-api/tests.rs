    use super::{
        batch_submission_digest, batch_submission_digest_with_profile,
        batch_submission_matches, configured_batch_concurrency, effective_live_window,
        cancel_pending_item, effective_requested_concurrency, export_filename, keyed_batch_id,
        live_batch_item_ids, public_batch_item, public_batch_summary, reset_failed_item_for_retry,
        recover_expired_lease, retryable_worker_error, set_acceptance_outcome,
        evaluate_auto_test_receipt, evaluate_batch_acceptance_records,
        total_acceptance_bytes, valid_acceptance_criteria,
        truncate_chars, valid_batch_limit, valid_item_page, CreateBatchItem,
    };
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use serde_json::{json, Value};
    use std::collections::HashSet;

    #[test]
    fn batch_list_limit_matches_alpha_bounds() {
        assert!(!valid_batch_limit(0));
        assert!(valid_batch_limit(1));
        assert!(valid_batch_limit(20));
        assert!(valid_batch_limit(100));
        assert!(!valid_batch_limit(101));
    }

    #[test]
    fn batch_item_pagination_rejects_out_of_range_values() {
        assert!(valid_item_page(1));
        assert!(valid_item_page(500));
        assert!(!valid_item_page(0));
        assert!(!valid_item_page(501));
    }

    #[test]
    fn batch_concurrency_uses_configured_ceiling_and_allows_only_lower_overrides() {
        assert_eq!(configured_batch_concurrency(4, None), Ok(4));
        assert_eq!(configured_batch_concurrency(4, Some(2)), Ok(2));
        assert_eq!(configured_batch_concurrency(4, Some(0)), Err(4));
        assert_eq!(configured_batch_concurrency(4, Some(5)), Err(4));
        assert_eq!(configured_batch_concurrency(128, None), Ok(100));
    }

    #[test]
    fn batch_live_window_is_bounded_and_advances_past_terminal_items() {
        assert_eq!(effective_live_window(None, 150), Ok(100));
        assert_eq!(effective_live_window(Some(2), 3), Ok(2));
        assert_eq!(effective_live_window(Some(4), 3), Err(3));
        assert_eq!(effective_live_window(Some(0), 3), Err(3));

        let items = vec![
            json!({"id":"one", "status":"succeeded"}),
            json!({"id":"two", "status":"pending"}),
            json!({"id":"three", "status":"running"}),
            json!({"id":"four", "status":"pending"}),
        ];
        assert_eq!(
            live_batch_item_ids(&items, 2),
            HashSet::from(["two".to_owned(), "three".to_owned()])
        );
        let after_completion = vec![
            json!({"id":"one", "status":"succeeded"}),
            json!({"id":"two", "status":"succeeded"}),
            json!({"id":"three", "status":"pending"}),
            json!({"id":"four", "status":"pending"}),
        ];
        assert_eq!(
            live_batch_item_ids(&after_completion, 2),
            HashSet::from(["three".to_owned(), "four".to_owned()])
        );
    }

    #[test]
    fn phoenix_and_alpha_concurrency_names_resolve_without_conflicts() {
        assert_eq!(effective_requested_concurrency(None, None), Ok(None));
        assert_eq!(effective_requested_concurrency(Some(2), None), Ok(Some(2)));
        assert_eq!(effective_requested_concurrency(None, Some(3)), Ok(Some(3)));
        assert_eq!(effective_requested_concurrency(Some(3), Some(3)), Ok(Some(3)));
        assert_eq!(effective_requested_concurrency(Some(2), Some(3)), Err(()));
    }

    #[test]
    fn acceptance_criteria_are_validated_and_reported_separately_from_execution() {
        assert!(valid_acceptance_criteria(&[]));
        assert!(valid_acceptance_criteria(&["file:report.md exists".into()]));
        assert!(!valid_acceptance_criteria(&["  ".into()]));
        assert!(!valid_acceptance_criteria(&["same".into(), "same".into()]));

        let mut item = json!({
            "acceptance_criteria": ["file:report.md exists"],
            "acceptance": {"status": "pending"}
        });
        set_acceptance_outcome(
            &mut item,
            "unverified",
            "No evidence evaluator is configured.",
        );
        assert_eq!(item["acceptance"]["status"], "unverified");
        assert_eq!(item["acceptance"]["evaluated_at"], Value::Null);
    }

    fn readback_evidence(read_text: &str, fail_read: bool) -> (Vec<phoenix_storage::MessageRow>, Vec<phoenix_storage::EventRow>) {
        use phoenix_core::{ContentPart, ToolCall};
        use phoenix_storage::{EventRow, MessageRow};

        let calls = vec![
            ToolCall {
                id: "write-1".into(),
                name: "fs_write".into(),
                arguments: json!({"path":"report.txt", "content":"hello"}),
            },
            ToolCall {
                id: "read-1".into(),
                name: "fs_read".into(),
                arguments: json!({"path":"report.txt"}),
            },
        ];
        let messages = vec![
            MessageRow {
                id: "assistant-1".into(), thread_id: "thread-1".into(), role: "assistant".into(),
                parts: "[]".into(), tool_calls: Some(serde_json::to_string(&calls).unwrap()),
                tool_call_id: None, name: None, created_at: "2026-01-01T00:00:00Z".into(), run_id: Some("run-1".into()),
            },
            MessageRow {
                id: "write-result".into(), thread_id: "thread-1".into(), role: "tool".into(),
                parts: serde_json::to_string(&[ContentPart::text("written")]).unwrap(), tool_calls: None,
                tool_call_id: Some("write-1".into()), name: Some("fs_write".into()),
                created_at: "2026-01-01T00:00:01Z".into(), run_id: Some("run-1".into()),
            },
            MessageRow {
                id: "read-result".into(), thread_id: "thread-1".into(), role: "tool".into(),
                parts: serde_json::to_string(&[ContentPart::text(read_text)]).unwrap(), tool_calls: None,
                tool_call_id: Some("read-1".into()), name: Some("fs_read".into()),
                created_at: "2026-01-01T00:00:02Z".into(), run_id: Some("run-1".into()),
            },
        ];
        let event = |seq, kind: &str, call_id: &str, tool_name: &str, is_error: Option<bool>| EventRow {
            id: format!("event-{seq}"), run_id: "run-1".into(), seq, kind: kind.into(),
            severity: "info".into(), message: "tool event".into(),
            payload: json!({"call_id":call_id,"tool_name":tool_name,"is_error":is_error,"truncated":false}).to_string(),
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let events = vec![
            event(1, "tool.requested", "write-1", "fs_write", None),
            event(2, "tool.completed", "write-1", "fs_write", Some(false)),
            event(3, "tool.requested", "read-1", "fs_read", None),
            event(4, if fail_read { "tool.failed" } else { "tool.completed" }, "read-1", "fs_read", Some(fail_read)),
        ];
        (messages, events)
    }

    #[test]
    fn acceptance_evaluator_requires_correlated_successful_exact_readback() {
        let (messages, events) = readback_evidence("hello", false);
        let result = evaluate_batch_acceptance_records(
            &["Read file exactly `hello`"],
            &messages,
            &events,
        ).unwrap();
        assert_eq!(result["status"], "met");
        assert_eq!(result["criteria"][0]["evidence_kind"], "exact_text_readback");

        let (messages, events) = readback_evidence("different", false);
        let result = evaluate_batch_acceptance_records(
            &["Read file exactly `hello`"],
            &messages,
            &events,
        ).unwrap();
        assert_eq!(result["status"], "not_met");

        let (messages, events) = readback_evidence("hello", false);
        let result = evaluate_batch_acceptance_records(
            &["File artifact at `report.txt` exists and is non-empty."],
            &messages,
            &events,
        )
        .unwrap();
        assert_eq!(result["status"], "met");
        assert_eq!(result["criteria"][0]["evidence_kind"], "artifact_digest");

        let (messages, events) = readback_evidence("", false);
        let result = evaluate_batch_acceptance_records(
            &["File artifact at `report.txt` exists and is non-empty."],
            &messages,
            &events,
        )
        .unwrap();
        assert_eq!(result["status"], "not_met");
    }

    #[test]
    fn acceptance_evaluator_never_promotes_unverified_or_failed_evidence() {
        let (messages, events) = readback_evidence("hello", true);
        assert!(evaluate_batch_acceptance_records(
            &["Read file exactly `hello`"],
            &messages,
            &events,
        ).is_none());

        let (messages, events) = readback_evidence("hello", false);
        assert!(evaluate_batch_acceptance_records(
            &["The implementation is production ready"],
            &messages,
            &events,
        ).is_none());
    }

    #[test]
    fn auto_test_acceptance_requires_latest_correlated_complete_receipt() {
        use phoenix_core::ToolCall;
        use std::collections::HashMap;

        let make_evidence = |arguments: Value, receipt: Value| {
            let calls = HashMap::from([(
                "test-1".to_owned(),
                ToolCall {
                    id: "test-1".into(),
                    name: "auto_test_and_repair".into(),
                    arguments,
                },
            )]);
            let requests = HashMap::from([("test-1".to_owned(), ("auto_test_and_repair".into(), 4))]);
            let completions = HashMap::from([("test-1".to_owned(), (true, false, 6))]);
            let results = HashMap::from([("test-1".to_owned(), ("auto_test_and_repair".into(), receipt.to_string()))]);
            (calls, requests, completions, results)
        };
        let passing = json!({
            "status":"passed", "execution":"argv", "ecosystem":"rust_cargo",
            "command":["cargo","test"], "exit_code":0, "failure_count":0,
            "timed_out":false, "truncated":false
        });
        let evidence = make_evidence(json!({"timeout_seconds":60}), passing.clone());
        assert_eq!(
            evaluate_auto_test_receipt(&evidence.0, &evidence.1, &evidence.2, &evidence.3)
                .unwrap()
                .0,
            true
        );

        let custom_command = make_evidence(json!({"test_command":"cargo test"}), passing);
        assert!(evaluate_auto_test_receipt(
            &custom_command.0,
            &custom_command.1,
            &custom_command.2,
            &custom_command.3,
        )
        .is_none());

        let truncated = make_evidence(
            json!({}),
            json!({
                "status":"passed", "execution":"argv", "ecosystem":"rust_cargo",
                "command":["cargo","test"], "exit_code":0, "failure_count":0,
                "timed_out":false, "truncated":true
            }),
        );
        assert!(evaluate_auto_test_receipt(
            &truncated.0,
            &truncated.1,
            &truncated.2,
            &truncated.3,
        )
        .is_none());
    }

    #[test]
    fn aggregate_acceptance_payload_size_is_bounded() {
        let items = [
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["a".repeat(128 * 1024)],
            },
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["b".repeat(128 * 1024)],
            },
            CreateBatchItem {
                key: None,
                label: None,
                prompt: "task".into(),
                acceptance_criteria: vec!["c".into()],
            },
        ];
        assert_eq!(total_acceptance_bytes(&items), 256 * 1024 + 1);
    }

    #[test]
    fn batch_responses_bound_results_and_keep_prompts_out_of_public_item_views() {
        assert_eq!(truncate_chars("Phoenix 🚀", 8), ("Phoenix ".into(), true));
        assert_eq!(truncate_chars("short", 10), ("short".into(), false));

        let full_batch = json!({
            "id": "batch-a",
            "items": [{"id":"item-a", "prompt":"private task", "result":"a long result", "status":"succeeded"}]
        });
        let summary = public_batch_summary(full_batch);
        assert_eq!(summary["id"], "batch-a");
        assert!(summary.get("items").is_none());
        assert_eq!(summary["total_items"], 1);
        assert_eq!(summary["counts"]["succeeded"], 1);
        assert_eq!(summary["counts"]["pending"], 0);

        let item = json!({
            "id": "item-a",
            "prompt": "private task",
            "result": "0123456789",
            "status": "succeeded"
        });
        let compact = public_batch_item(item.clone(), false, 4, 8);
        assert!(compact.get("prompt").is_none());
        assert!(compact.get("result").is_none());
        assert_eq!(compact["result_preview"], "0123");
        assert_eq!(compact["result_truncated"], true);

        let detailed = public_batch_item(item, true, 4, 8);
        assert_eq!(detailed["result"], "01234567");
        assert_eq!(detailed["result_truncated"], true);
        assert!(detailed.get("prompt").is_none());
    }

    #[test]
    fn keyed_batch_submissions_are_stable_owner_thread_scoped_and_payload_sensitive() {
        let id = keyed_batch_id("owner-a", "thread-a", "run:tool-call");
        assert_eq!(
            id,
            keyed_batch_id("owner-a", "thread-a", "run:tool-call")
        );
        assert_ne!(id, keyed_batch_id("owner-b", "thread-a", "run:tool-call"));
        assert_ne!(id, keyed_batch_id("owner-a", "thread-b", "run:tool-call"));

        let items = [CreateBatchItem {
            key: Some("source-review".into()),
            label: Some("read source".into()),
            prompt: "inspect this file".into(),
            acceptance_criteria: vec!["file:report.md exists".into()],
        }];
        let original = batch_submission_digest("thread-a", "review", None, None, &items).unwrap();
        assert_eq!(
            original,
            batch_submission_digest("thread-a", "review", None, None, &items).unwrap()
        );
        assert_ne!(
            original,
            batch_submission_digest("thread-a", "review", Some(1), None, &items).unwrap()
        );
        assert_ne!(
            original,
            batch_submission_digest("thread-a", "review", None, Some(1), &items).unwrap()
        );
    }

    #[test]
    fn batch_submission_fingerprint_covers_named_profile_and_preserves_legacy_retries() {
        let items = [CreateBatchItem {
            key: Some("item-1".into()),
            label: None,
            prompt: "inspect the change".into(),
            acceptance_criteria: vec![],
        }];
        let (review, legacy_review) = batch_submission_digest_with_profile(
            "thread-a", "review", None, None, Some("reviewer"), &items,
        ).unwrap();
        let (research, _) = batch_submission_digest_with_profile(
            "thread-a", "review", None, None, Some("researcher"), &items,
        ).unwrap();
        let (without_profile, legacy_without_profile) = batch_submission_digest_with_profile(
            "thread-a", "review", None, None, None, &items,
        ).unwrap();

        assert_ne!(review, research);
        assert_eq!(legacy_review, legacy_without_profile);
        assert_eq!(without_profile, legacy_without_profile);
    }

    #[test]
    fn batch_submission_replay_matches_legacy_fingerprint_only_for_same_profile() {
        let items = [CreateBatchItem {
            key: Some("item-1".into()),
            label: None,
            prompt: "inspect the change".into(),
            acceptance_criteria: vec![],
        }];
        let (current, legacy) = batch_submission_digest_with_profile(
            "thread-a", "review", None, None, Some("reviewer"), &items,
        ).unwrap();
        let existing = super::LedgerRecord {
            collection: "thread_subagent_batch".into(),
            record_id: "batch-a".into(),
            owner_id: "owner-a".into(),
            state: "queued".into(),
            version: 1,
            body: json!({"submission_digest":legacy,"subagent_type":"reviewer"}),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };

        assert!(batch_submission_matches(
            &existing, &current, &legacy, Some("reviewer")
        ));
        assert!(!batch_submission_matches(
            &existing, &current, &legacy, Some("researcher")
        ));
    }

    #[test]
    fn result_filename_uses_batch_id_only_for_safe_header_characters() {
        assert_eq!(
            export_filename("batch_123-abc"),
            "batch_123-abc-results.jsonl"
        );
        assert_eq!(export_filename("bad\"\r\nvalue"), "batch-results.jsonl");
    }

    #[test]
    fn manual_retry_resets_attempt_budget_and_retains_previous_attempt_details() {
        let mut item = json!({
            "status": "failed",
            "attempt_count": 3,
            "key": "analysis",
            "run_id": "run-old",
            "child_thread_id": "thread-old",
            "error": "provider failed",
            "result": "partial output",
            "acceptance": {"status": "not_met"},
            "started_at": 10.0,
            "leased_at": 9.0,
            "ended_at": 11.0,
        });

        assert!(reset_failed_item_for_retry(&mut item));
        assert_eq!(item["status"], "pending");
        assert_eq!(item["attempt_count"], 0);
        assert_eq!(item["run_id"], Value::Null);
        assert_eq!(item["child_thread_id"], Value::Null);
        assert_eq!(item["leased_at"], Value::Null);
        assert_eq!(item["attempts"][0]["run_id"], "run-old");
        assert_eq!(item["attempts"][0]["error"], "provider failed");
        assert_eq!(item["attempts"][0]["result"], "partial output");
        assert_eq!(item["attempts"][0]["acceptance"]["status"], "not_met");
        assert_eq!(item["attempts"][0]["key"], "analysis");
    }

    #[test]
    fn expired_pre_admission_lease_is_requeued_with_attempt_history() {
        let mut item = json!({
            "status": "leased",
            "attempt_count": 1,
            "key": "analysis",
            "run_id": "run-not-created",
            "child_thread_id": "thread-orphaned",
            "leased_at": 10.0,
            "started_at": 10.0,
            "acceptance_criteria": ["report exists"],
            "acceptance": {"status": "pending"}
        });

        assert_eq!(recover_expired_lease(&mut item, 3, 20.0), "requeued");
        assert_eq!(item["status"], "pending");
        assert_eq!(item["attempt_count"], 1);
        assert_eq!(item["run_id"], Value::Null);
        assert_eq!(item["child_thread_id"], Value::Null);
        assert_eq!(item["attempts"][0]["outcome"], "lease_expired_requeued");
        assert_eq!(item["attempts"][0]["run_id"], "run-not-created");
        assert_eq!(item["acceptance"]["status"], "pending");
    }

    #[test]
    fn expired_pre_admission_lease_fails_after_configured_attempt_limit() {
        let mut item = json!({
            "status": "leased",
            "attempt_count": 2,
            "key": "analysis",
            "run_id": "run-not-created",
            "child_thread_id": "thread-orphaned",
            "leased_at": 10.0,
            "acceptance_criteria": ["report exists"],
            "acceptance": {"status": "pending"}
        });

        assert_eq!(recover_expired_lease(&mut item, 2, 20.0), "exhausted");
        assert_eq!(item["status"], "failed");
        assert_eq!(item["attempts"][0]["outcome"], "lease_expired_exhausted");
        assert_eq!(item["acceptance"]["status"], "not_evaluated");
    }

    #[test]
    fn cancelling_pending_items_closes_acceptance_as_not_evaluated() {
        let mut item = json!({
            "status": "pending",
            "acceptance_criteria": ["file:report.md exists"],
            "acceptance": {"status": "pending"}
        });
        cancel_pending_item(&mut item, 12.5);
        assert_eq!(item["status"], "cancelled");
        assert_eq!(item["ended_at"], 12.5);
        assert_eq!(item["acceptance"]["status"], "not_evaluated");
    }

    #[test]
    fn batch_worker_retries_transient_errors_but_stops_for_permanent_ones() {
        assert!(retryable_worker_error(
            &StatusCode::SERVICE_UNAVAILABLE.into_response()
        ));
        assert!(retryable_worker_error(&StatusCode::CONFLICT.into_response()));
        assert!(!retryable_worker_error(&StatusCode::NOT_FOUND.into_response()));
        assert!(!retryable_worker_error(&StatusCode::FORBIDDEN.into_response()));
    }
}
