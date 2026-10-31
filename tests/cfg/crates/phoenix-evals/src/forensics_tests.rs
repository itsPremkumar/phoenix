// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\forensics.rs
// original inline module name: tests

    use super::*;

    fn evidence() -> Evidence {
        Evidence {
            usage: vec![
                UsageRow {
                    model: "test-model".into(),
                    provider: "mock".into(),
                    input_tokens: 1000,
                    output_tokens: 200,
                    cached_tokens: 50,
                    cost_micros: 30,
                    ok: true,
                    error_kind: None,
                },
                UsageRow {
                    model: "test-model".into(),
                    provider: "mock".into(),
                    input_tokens: 500,
                    output_tokens: 100,
                    cached_tokens: 0,
                    cost_micros: 20,
                    ok: false,
                    error_kind: Some("rate limited".into()),
                },
            ],
            tools: vec![
                ToolCallRow {
                    tool: "fs_read".into(),
                    ok: true,
                    duration_ms: 10,
                },
                ToolCallRow {
                    tool: "shell_exec".into(),
                    ok: false,
                    duration_ms: 500,
                },
            ],
            runs: 10,
            failed_runs: 2,
        }
