use surrealdb::types::SurrealValue;

use uuid::Uuid;

#[derive(Clone, Default)]
pub struct TelegramView;

impl TelegramView {
    pub fn channel_ownership_of(
        &self,
        _session_id: Uuid,
    ) -> crate::agent::service::session_routes::ChannelOwnership {
        crate::agent::service::session_routes::ChannelOwnership::Unknown
    }
}

pub fn markdown_to_telegram_html(text: &str) -> String {
    let mut html = String::with_capacity(text.len() + 16);
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            html.push_str(if fence { "<pre>" } else { "</pre>\n" });
            continue;
        }
        let escaped = line
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        if fence {
            html.push_str(&escaped);
            html.push('\n');
            continue;
        }
        let mut out = escaped
            .replace("**", "\u{1}")
            .replace('*', "<i>")
            .replace('\u{1}', "</i>");
        let mut coded = String::with_capacity(out.len());
        let mut in_code = false;
        for segment in out.split('`') {
            if in_code {
                coded.push_str("<code>");
                coded.push_str(&segment);
                coded.push_str("</code>");
            } else {
                coded.push_str(&segment);
            }
            in_code = !in_code;
        }
        out = coded;
        html.push_str(&out);
        html.push('\n');
    }
    html.trim_end().to_string()
}

pub fn should_send_native_rich(text: &str) -> bool {
    text.contains("```")
        || text.lines().any(|l| l.trim_start().starts_with('#'))
        || text.contains("|---")
}

pub async fn record_topic_created(
    _scope: Option<String>,
    chat_id: i64,
    topic_id: i64,
    name: &str,
    _general: bool,
) -> Result<(), String> {
    crate::db::global_pool()
        .db()
        .query("CREATE brain_telegram_chat_topics CONTENT { chat_id: $chat_id, topic_id: $topic_id, name: $name, created_at: $now };")
        .bind(("chat_id", surrealdb::types::Value::from_t(chat_id.to_string())))
        .bind(("topic_id", surrealdb::types::Value::from_t(topic_id)))
        .bind(("name", surrealdb::types::Value::from_t(name.to_string())))
        .bind(("now", surrealdb::types::Value::from_t(chrono::Utc::now().to_rfc3339())))
        .await
        .map_err(|e| format!("topic record failed: {e}"))?
        .check()
        .map_err(|e| format!("topic record failed: {e}"))?;
    Ok(())
}

pub async fn chat_topics(chat_id: i64) -> Result<Option<Vec<String>>, String> {
    #[derive(surrealdb::types::SurrealValue)]
    struct TopicRow {
        name: String,
    }
    let mut response = crate::db::global_pool()
        .db()
        .query(
            "SELECT name FROM brain_telegram_chat_topics WHERE chat_id = $chat_id;",
        )
        .bind(("chat_id", surrealdb::types::Value::from_t(chat_id.to_string())))
        .await
        .map_err(|e| format!("topic lookup failed: {e}"))?
        .check()
        .map_err(|e| format!("topic lookup failed: {e}"))?;
    let rows: Vec<TopicRow> = response
        .take(0)
        .map_err(|e| format!("topic decode failed: {e}"))?;
    if rows.is_empty() {
        return Ok(None);
    }
    Ok(Some(rows.into_iter().map(|r| r.name).collect()))
}

pub mod rich {
    pub use super::should_send_native_rich as should_send_native_rich_inner;

    pub fn should_render_mermaid(text: &str) -> bool {
        text.contains("```mermaid")
    }

    pub fn unified_mermaid_rules() -> String {
        "Mermaid rules: fence diagrams with ```mermaid; one diagram per fence; \
         node ids are alphanumerics; label text in quotes; no unbalanced \
         parentheses inside labels; prefer `flowchart TD`."
        .to_string()
    }

    pub async fn preflight_parse_errors(text: &str) -> Vec<String> {
        let mut errors = Vec::new();
        let mut fences = 0;
        let mut current_empty = true;
        for line in text.lines() {
            if line.trim_start().starts_with("```mermaid") {
                fences += 1;
                current_empty = true;
                continue;
            }
            if line.trim_start() == "```" && fences > 0 {
                if current_empty {
                    errors.push(format!("mermaid block {fences} is empty"));
                }
                continue;
            }
            if fences > 0 && !line.trim().is_empty() {
                current_empty = false;
            }
        }
        if fences % 2 == 1 {
            errors.push("unbalanced ```mermaid fence".to_string());
        }
        errors
    }

    pub fn format_mermaid_error(context: &str, errors: &[String]) -> String {
        let mut out = format!("Mermaid in {context} failed pre-flight:\n");
        for error in errors {
            out.push_str(&format!("- {error}\n"));
        }
        out.push_str("Fix the diagram syntax and resend.");
        out
    }

    pub mod api {
        #[allow(clippy::too_many_arguments)]
        pub async fn edit_rich_markdown(
            api_url: &str,
            token: &str,
            chat_id: i64,
            message_id: i32,
            text: &str,
            thread: Option<i64>,
            surface: &str,
            kind: &str,
        ) -> Result<serde_json::Value, String> {
            let _ = (surface, kind);
            let url = format!("{api_url}/bot{token}/editMessageText");
            let mut body = serde_json::json!({
                "chat_id": chat_id,
                "message_id": message_id,
                "text": super::super::markdown_to_telegram_html(text),
                "parse_mode": "HTML",
            });
            if let Some(thread) = thread {
                body["message_thread_id"] = serde_json::json!(thread);
            }
            let client = reqwest::Client::new();
            let response = client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("telegram edit failed: {e}"))?;
            let status = response.status();
            let value: serde_json::Value = response
                .json()
                .await
                .map_err(|e| format!("telegram edit decode failed: {e}"))?;
            if !status.is_success() || value.get("ok").and_then(|ok| ok.as_bool()) != Some(true)
            {
                return Err(format!("telegram edit refused: {value}"));
            }
            Ok(value)
        }
    }
}

pub mod session_resolve;
