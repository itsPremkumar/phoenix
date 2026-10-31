// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\insights.rs
// original inline module name: tests

    use super::*;

    fn record(provider: &str, model: &str, latency: i64) -> UsageRecord {
        UsageRecord {
            id: format!("u-{provider}-{model}-{latency}"),
            ts: "2026-01-01T00:00:00Z".into(),
            provider: provider.into(),
            model: model.into(),
            run_id: Some("r1".into()),
            input_tokens: 100,
            output_tokens: 20,
            cached: Some(40),
            reasoning: Some(5),
            cost_micros: 1_000,
            latency_ms: latency,
            ok: true,
            error_kind: None,
        }
