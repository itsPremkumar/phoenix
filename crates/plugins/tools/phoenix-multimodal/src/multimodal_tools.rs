//! The voice and browser tools.
//!
//! Both are *opt-in*: they reach outside the process, and a workspace that has not
//! asked for them should not see them advertised.

use std::path::PathBuf;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

/// The catalog entry for the transcriber.
pub fn transcribe_spec() -> ToolSpec {
    ToolSpec::new(
        "transcribe_audio",
        "Transcribe a voice note into text. The audio is sent to the configured speech-to-text \
         engine, or to the next engine in the chain when the first one is down. Use this \
         when a message arrives as audio and you need what was said.",
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The audio file to transcribe, inside the workspace."
                },
                "language": {
                    "type": "string",
                    "description": "An optional language hint, for example `en`."
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
        RiskLevel::External,
    )
    .with_timeout_ms(120_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["voice"])
}

/// The catalog entry for the synthesiser.
pub fn synthesize_spec() -> ToolSpec {
    ToolSpec::new(
        "synthesize_speech",
        "Turn text into a voice note. The audio is written inside the workspace, ready to be \
         sent to a person. The output is normalised to OGG/Opus whatever produced it, so a \
         channel receives one format.",
        json!({
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "What to say; at most 4096 characters."
                },
                "path": {
                    "type": "string",
                    "description": "Where to write the audio, inside the workspace. The extension chooses the format."
                }
            },
            "required": ["text", "path"],
            "additionalProperties": false
        }),
        RiskLevel::External,
    )
    .with_timeout_ms(120_000)
    .with_max_output_bytes(8 * 1024)
    .with_categories(&["voice"])
}

/// The catalog entry for the browser.
pub fn browser_spec() -> ToolSpec {
    ToolSpec::new(
        "browser",
        "Drive a real browser: `navigate` to a URL, `content` to read the page, `click` and \
         `type` to interact with it, `find` to locate elements, `screenshot` to capture the \
         page, `evaluate` to run JavaScript, and `wait_for` to pause until an element \
         appears. The browser is a Chromium one, started with a fresh profile so it holds no \
         credentials of the operator's.",
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["navigate", "content", "click", "type", "find", "screenshot", "evaluate", "wait_for", "pages"]
                },
                "url": {"type": "string", "description": "The URL to navigate to."},
                "selector": {"type": "string", "description": "The CSS selector of the element to act on."},
                "text": {"type": "string", "description": "The text to type, or the JavaScript to run."},
                "timeout_ms": {"type": "integer", "minimum": 1, "maximum": 120000, "description": "How long to wait for an element."},
                "path": {"type": "string", "description": "Where to write a screenshot, inside the workspace."}
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        RiskLevel::External,
    )
    .with_timeout_ms(120_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["browser", "web"])
}

/// Transcribe an audio file.
pub async fn execute_transcribe(chain: &phoenix_voice::SttChain, audio: &PathBuf) -> ToolOutput {
    match chain.transcribe(audio).await {
        Ok(text) => {
            let structured = json!({"text": text, "path": audio.display().to_string()});
            ToolOutput::ok(text).with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Synthesise speech into a file.
pub async fn execute_synthesize(
    chain: &phoenix_voice::TtsChain,
    text: &str,
    output: &PathBuf,
) -> ToolOutput {
    match chain.synthesize(text, output).await {
        Ok(()) => {
            let bytes = std::fs::metadata(output)
                .map(|meta| meta.len())
                .unwrap_or(0);
            let structured = json!({
                "path": output.display().to_string(),
                "bytes": bytes,
            });
            ToolOutput::ok(format!(
                "Wrote {} bytes of speech to {}.",
                bytes,
                output.display()
            ))
            .with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Drive the browser.
pub async fn execute_browser(browser: &phoenix_browser::Browser, arguments: &Value) -> ToolOutput {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let pages = match browser.pages().await {
        Ok(pages) => pages,
        Err(error) => return ToolOutput::error(error.to_string()),
    };
    let target_id = match pages.first() {
        Some(page) => page.target_id.clone(),
        None => {
            return ToolOutput::error(
                "the browser has no page open; start a browser and open a tab first",
            )
        }
    };

    match action {
        "pages" => {
            let structured = json!({
                "pages": pages.iter().map(|page| json!({
                    "id": page.target_id,
                    "url": page.url,
                    "title": page.title,
                })).collect::<Vec<_>>(),
                "count": pages.len(),
            });
            ToolOutput::ok(
                pages
                    .iter()
                    .map(|page| format!("{}  {}", page.url, page.title))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
            .with_structured(structured)
        }
        "navigate" => {
            let Some(url) = arguments.get("url").and_then(Value::as_str) else {
                return ToolOutput::error("`url` is required to navigate");
            };
            match browser.navigate(&target_id, url).await {
                Ok(url) => {
                    let structured = json!({"url": url});
                    ToolOutput::ok(format!("Navigated to {url}.")).with_structured(structured)
                }
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        "content" => match browser.content(&target_id).await {
            Ok(text) => {
                let structured = json!({"text": text});
                ToolOutput::ok(text).with_structured(structured)
            }
            Err(error) => ToolOutput::error(error.to_string()),
        },
        "click" => {
            let Some(selector) = arguments.get("selector").and_then(Value::as_str) else {
                return ToolOutput::error("`selector` is required to click");
            };
            match browser.click(&target_id, selector).await {
                Ok(true) => {
                    let structured = json!({"selector": selector, "clicked": true});
                    ToolOutput::ok(format!("Clicked {selector}.")).with_structured(structured)
                }
                Ok(false) => ToolOutput::error(format!("no element matches {selector:?}")),
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        "type" => {
            let Some(selector) = arguments.get("selector").and_then(Value::as_str) else {
                return ToolOutput::error("`selector` is required to type");
            };
            let Some(text) = arguments.get("text").and_then(Value::as_str) else {
                return ToolOutput::error("`text` is required to type");
            };
            match browser.type_text(&target_id, selector, text).await {
                Ok(true) => {
                    let structured = json!({"selector": selector, "typed": true});
                    ToolOutput::ok(format!("Typed into {selector}.")).with_structured(structured)
                }
                Ok(false) => ToolOutput::error(format!("no element matches {selector:?}")),
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        "find" => {
            let Some(selector) = arguments.get("selector").and_then(Value::as_str) else {
                return ToolOutput::error("`selector` is required to find");
            };
            match browser.find(&target_id, selector).await {
                Ok(found) => {
                    let structured = json!({"selector": selector, "matches": found});
                    ToolOutput::ok(
                        found
                            .iter()
                            .map(|text| text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                    .with_structured(structured)
                }
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        "screenshot" => match browser.screenshot(&target_id).await {
            Ok(bytes) => {
                use base64::Engine;
                let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let structured = json!({
                    "bytes": bytes.len(),
                    "data_base64": encoded,
                });
                ToolOutput::ok(format!("Captured a {} byte screenshot.", bytes.len()))
                    .with_structured(structured)
            }
            Err(error) => ToolOutput::error(error.to_string()),
        },
        "evaluate" => {
            let Some(expression) = arguments.get("text").and_then(Value::as_str) else {
                return ToolOutput::error("`text` is required to evaluate");
            };
            match browser.evaluate(&target_id, expression).await {
                Ok(value) => {
                    let structured = json!({"result": value});
                    ToolOutput::ok(value.to_string()).with_structured(structured)
                }
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        "wait_for" => {
            let Some(selector) = arguments.get("selector").and_then(Value::as_str) else {
                return ToolOutput::error("`selector` is required to wait for");
            };
            let timeout = arguments
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(10_000);
            match browser.wait_for(&target_id, selector, timeout).await {
                Ok(true) => {
                    let structured = json!({"selector": selector, "found": true});
                    ToolOutput::ok(format!("{selector} appeared.")).with_structured(structured)
                }
                Ok(false) => {
                    ToolOutput::error(format!("{selector:?} did not appear within {timeout} ms"))
                }
                Err(error) => ToolOutput::error(error.to_string()),
            }
        }
        other => ToolOutput::error(format!(
            "unknown action {other:?}; use navigate, content, click, type, find, screenshot, \
             evaluate, wait_for or pages"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_are_advertised_with_a_bounded_risk() {
        for spec in [transcribe_spec(), synthesize_spec(), browser_spec()] {
            assert!(spec.risk >= RiskLevel::External);
            assert!(spec.timeout_ms > 0);
        }
    }
}
