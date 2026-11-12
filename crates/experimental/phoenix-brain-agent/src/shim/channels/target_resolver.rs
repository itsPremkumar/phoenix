//! The "live world" trait — what a channel-aware surface can answer — and
//! the `oc://` target-grammar resolver the cron delivery bakes from.
//!
//! Tool contexts carry `world: Option<Arc<dyn TargetResolution>>`; cron
//! and CLI surfaces have none, and the tools that need an origin refuse
//! with a clear message instead of guessing.
//!
//! Target grammar (D11 bake law): a cron job row stores only the concrete
//! `telegram:<chat>[:<thread>]` / `discord:<id>` / … form, never a URL and
//! never `here` — the job's delivery must survive the originating session.

use uuid::Uuid;

use crate::shim::db::models::Session;

/// Live channel-surface answers for target resolution.
#[async_trait::async_trait]
pub trait TargetResolution: Send + Sync {
    /// The forum topics known for a Telegram chat — `Ok(None)` when the
    /// chat is not a known forum.
    async fn telegram_chat_topics(
        &self,
        chat_id: i64,
    ) -> Result<Option<Vec<String>>, String>;
}

/// A resolved delivery target: the concrete `deliver_to` grammar string.
pub struct ResolvedTarget {
    deliver_to: String,
}

impl ResolvedTarget {
    /// The concrete grammar string to bake into the job row.
    pub fn deliver_to(&self) -> String {
        self.deliver_to.clone()
    }
}

/// Whether `raw` names a session (`session:<id-or-prefix>` or
/// `oc://session/…`).
pub fn is_session_target(raw: &str) -> bool {
    raw.starts_with("session:") || raw.starts_with("oc://session")
}

/// The id-or-prefix part of a session target.
pub fn extract_session_target(raw: &str) -> Option<&str> {
    raw.strip_prefix("session:")
        .or_else(|| raw.strip_prefix("oc://session/"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Whether `raw` is an `oc://` target URL (as opposed to the legacy
/// channel grammar or a webhook, which pass through untouched).
pub fn is_target_url(raw: &str) -> bool {
    raw.starts_with("oc://")
}

/// Resolve an `oc://` target (or the `here` token) to its concrete form.
///
/// - `here` — the ambient origin stamp IS the target; a headless surface
///   (cron, daemon) has none and refuses loudly.
/// - `oc://session/<id-or-prefix>` — re-resolves against the live session
///   table; a session with a channel binding bakes the binding, a bare
///   session bakes `session:<id>` (the caller then refuses an empty bake).
/// - `oc://telegram/<chat>[/thread]` — Telegram chats must prove they are
///   known (the reverse topic map); a known forum without an explicit
///   thread refuses, because "default topic" is guesswork that silently
///   misposts. Other channels bake their grammar directly.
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
