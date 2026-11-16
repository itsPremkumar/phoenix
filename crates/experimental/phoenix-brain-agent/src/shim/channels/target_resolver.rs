use uuid::Uuid;

use crate::shim::db::models::Session;

#[async_trait::async_trait]
pub trait TargetResolution: Send + Sync {
    async fn telegram_chat_topics(
        &self,
        chat_id: i64,
    ) -> Result<Option<Vec<String>>, String>;
}

pub struct ResolvedTarget {
    deliver_to: String,
}

impl ResolvedTarget {
    pub fn deliver_to(&self) -> String {
        self.deliver_to.clone()
    }
}

pub fn is_session_target(raw: &str) -> bool {
    raw.starts_with("session:") || raw.starts_with("oc://session")
}

pub fn extract_session_target(raw: &str) -> Option<&str> {
    raw.strip_prefix("session:")
        .or_else(|| raw.strip_prefix("oc://session/"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn is_target_url(raw: &str) -> bool {
    raw.starts_with("oc://")
}

pub async fn resolve_target(
    raw: &str,
    origin: Option<&String>,
    world: &(dyn TargetResolution + Send + Sync),
    sessions: &[Session],
) -> Result<ResolvedTarget, String> {
    if raw == "here" {
        let Some(origin) = origin else {
            return Err("'here' needs an originating surface (no origin target on this \
                 one) — pass a concrete target like 'telegram:<chat>[:<thread>]'"
                .to_string());
        };
        return Ok(ResolvedTarget { deliver_to: origin.clone() });
    }

    if let Some(rest) = raw.strip_prefix("oc://") {
        let mut parts = rest.split('/');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("session"), Some(id), None, None) => {
                let session = if let Ok(uuid) = Uuid::parse_str(id) {
                    sessions.iter().find(|s| s.id == uuid)
                } else {
                    sessions
                        .iter()
                        .find(|s| s.id.to_string().starts_with(id))
                };
                match session {
                    Some(session) => {
                        let binding = session
                            .channel_chat_key
                            .clone()
                            .or_else(|| session.title.clone())
                            .unwrap_or_default();
                        if binding.is_empty() {
                            return Ok(ResolvedTarget {
                                deliver_to: format!("session:{}", session.id),
                            });
                        }
                        return Ok(ResolvedTarget { deliver_to: binding });
                    }
                    None => return Err(format!("no session matches '{id}'")),
                }
            }
            (Some(channel), Some(id), thread, None) => {
                let channel = channel.to_lowercase();
                if channel != "telegram" {
                    let deliver_to = match thread {
                        Some(thread) => format!("{channel}:{id}:{thread}"),
                        None => format!("{channel}:{id}"),
                    };
                    return Ok(ResolvedTarget { deliver_to });
                }
                let Ok(chat_id) = id.parse::<i64>() else {
                    return Err(format!("telegram chat id '{id}' is not numeric"));
                };
                let topics = world.telegram_chat_topics(chat_id).await?;
                match (topics, thread) {
                    (Some(topics), Some(thread)) => Ok(ResolvedTarget {
                        deliver_to: format!("telegram:{chat_id}:{thread}"),
                    }),
                    (Some(topics), None) => Err(format!(
                        "'{raw}' is a forum with {} topics — pass an explicit thread",
                        topics.len()
                    )),
                    (None, Some(thread)) => Ok(ResolvedTarget {
                        deliver_to: format!("telegram:{chat_id}:{thread}"),
                    }),
                    (None, None) => Ok(ResolvedTarget {
                        deliver_to: format!("telegram:{chat_id}"),
                    }),
                }
            }
            _ => return Err(format!("unrecognized target URL '{raw}'")),
        }
    } else {
        Err(format!(
            "'{raw}' is neither a session target nor a target URL — use \
             'session:<id>', 'here', or 'oc://<channel>/<id>[:/<thread>]'"
        ))
    }
}
