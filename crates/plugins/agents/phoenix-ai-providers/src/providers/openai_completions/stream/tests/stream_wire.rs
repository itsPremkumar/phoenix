use super::*;

use crate::providers::stream_test_support::{request_head_from_capture, serve_sse_capturing_head};
use crate::test_support::wire_header_values;

fn tier_sse() -> String {
    format!("{TIERED_CONTENT_CHUNK}{USAGE_CHUNK}{DONE}")
}

async fn stream_capture_head(
    model: Value,
    headers: Option<HashMap<String, String>>,
) -> anyhow::Result<String> {
    let (addr, head_rx, server) = serve_sse_capturing_head(tier_sse(), true).await?;
    let mut model = model;
    model["baseUrl"] = json!(format!("http://{addr}"));
    let model: Model = serde_json::from_value(model)?;
    let options = OpenAICompletionsOptions::from_base(StreamOptions {
        api_key: Some("test".into()),
        headers,
        ..Default::default()
    });
    let mut reader = stream_openai_completions(
        &model,
        &Context {
            system_prompt: None,
            messages: vec![],
            tools: None,
        },
        Some(&options),
    );
    loop {
        let Some(event) = reader.next_event().await else {
            anyhow::bail!("stream ended before a terminal event");
        };
        if let AssistantMessageEvent::Done { .. } = event {
            break;
        }
        if let AssistantMessageEvent::Error { error, .. } = event {
            anyhow::bail!("stream failed: {:?}", error.error_message);
        }
    }
    server.await??;
    Ok(request_head_from_capture(head_rx.await?))
}

#[tokio::test]
async fn wire_carries_one_content_type_application_json() -> anyhow::Result<()> {
    let head = stream_capture_head(completions_model("gpt-5.5", "openai", 1.0, 1.0), None).await?;
    assert_eq!(
        wire_header_values(&head, "content-type"),
        vec!["application/json"],
        "the wire head: {head}"
    );
    Ok(())
}

#[tokio::test]
async fn wire_caller_content_type_override_wins() -> anyhow::Result<()> {
    let headers = HashMap::from([(
        "Content-Type".to_string(),
        "application/vnd.api+json".to_string(),
    )]);
    let head = stream_capture_head(
        completions_model("gpt-5.5", "openai", 1.0, 1.0),
        Some(headers),
    )
    .await?;
    assert_eq!(
        wire_header_values(&head, "content-type"),
        vec!["application/vnd.api+json"],
        "the wire head: {head}"
    );
    Ok(())
}
