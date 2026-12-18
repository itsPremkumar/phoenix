//! Integration tests for the SSE decoder over recorded stream fixtures.

use ui_api::models::ChatEvent;
use ui_api::sse::{SseDecoder, SseError};

#[test]
fn parses_recorded_stream() -> Result<(), SseError> {
    let mut decoder = SseDecoder::new();
    let frames = decoder.push(include_str!("../../../tests/fixtures/sse/chat_stream.txt"))?;
    let events = frames
        .iter()
        .map(ChatEvent::from_frame)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::Delta { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::ToolCall(_)))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::Reasoning { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::Done { .. }))
    );
    let answer: String = events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Delta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(answer, "Hello");
    Ok(())
}

#[test]
fn chunk_boundaries_do_not_change_the_result() -> Result<(), SseError> {
    let source = include_str!("../../../tests/fixtures/sse/chat_stream.txt");
    let mut decoder = SseDecoder::new();
    let mut frames = Vec::new();
    for chunk in source.as_bytes().chunks(7) {
        let text = std::str::from_utf8(chunk).map_err(|error| SseError::Utf8 {
            message: error.to_string(),
        })?;
        frames.extend(decoder.push(text)?);
    }
    assert_eq!(frames, SseDecoder::new().push(source)?);
    Ok(())
}

#[test]
fn error_frame_becomes_error_event() -> Result<(), SseError> {
    let mut decoder = SseDecoder::new();
    let frames = decoder.push(include_str!("../../../tests/fixtures/sse/chat_error.txt"))?;
    let events = frames
        .iter()
        .map(ChatEvent::from_frame)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::Error { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ChatEvent::Delta { text } if text == "Partial answer"))
    );
    Ok(())
}
