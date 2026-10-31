// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\workforce.rs
// original inline module name: tests

    use super::*;
    use crate::router;
    use axum::body::{to_bytes, Body};
    use http::Request;
    use phoenix_config::Config;
    use phoenix_models::build_router;
    use phoenix_storage::Store;
    use phoenix_tools::ToolRegistry;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn the_bot_doctor_and_the_template_scanner_report_what_is_wrong() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        // A trusted local host does not enforce a sandbox, so a shell-capable bot is
        // exactly what the doctor must report.
        config.security.process_sandbox = phoenix_core::ProcessSandboxMode::TrustedLocal;
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        // A bot that has recorded nothing is reported by the doctor.
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/bots")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"name":"shell-worker","role":"general","toolsets":["shell_exec"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let bot: Value = serde_json::from_slice(&body).unwrap();
        let bot_id = bot["data"]["id"].as_str().unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/bots/doctor")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let findings = body["data"].as_array().expect("the findings are listed");
        assert!(findings
            .iter()
            .any(|finding| finding["finding"] == "shell_capable_on_the_real_host"));

        // A template that holds a secret is refused at the door, and the refusal names
        // the field rather than repeating the value.
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/bots/template/import")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"name":"leaky","soul":"the key is sk-abcdefghijklmnop"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["imported"], false);
        assert_eq!(body["scan"]["clean"], false);
        let rendered = serde_json::to_string(&body).unwrap();
        assert!(!rendered.contains("abcdefghijklmnop"));

        // The export of a clean bot carries the template.
        let response = app
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}/template"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["exported"], true);
        assert_eq!(body["template"]["name"], "shell-worker");
    }

    fn swarm_test_task(
        id: &str,
        state: &str,
        started_at: Option<&str>,
        ended_at: Option<&str>,
    ) -> SwarmTaskRow {
        SwarmTaskRow {
            task: TaskRow {
                id: id.to_owned(),
                goal_id: "goal".to_owned(),
                parent_id: None,
                title: format!("task {id}"),
                description: None,
                role: None,
                state: state.to_owned(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: "2026-10-29T00:00:00Z".to_owned(),
                updated_at: None,
                started_at: started_at.map(str::to_owned),
                ended_at: ended_at.map(str::to_owned),
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
            },
            assigned_bot: None,
