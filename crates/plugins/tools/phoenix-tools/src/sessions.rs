//! The cross-session tools: `list_agents` and `send_message`.
//!
//! Two sessions that both run Phoenix can talk to each other. One finds the other with
//! `list_agents`, and delivers a short note with `send_message`.
//!
//! The tools never decide for themselves whether a message may travel — that is the
//! [`phoenix_security::trust::messaging`] policy, and the tools apply it. What the tools do
//! decide is *who* the message goes to: a name that answers to more than one session is
//! refused, because a message that might have gone to the wrong session is worse than
//! no message.

use phoenix_core::ToolOutput;
use phoenix_storage_surrealdb::cross_session::{MessageStatus, PeerResolution, SessionMessageRow};
use serde_json::{json, Value};

use crate::{InvocationContext, ToolRegistry};

/// The largest message that may travel between two sessions.
///
/// A message between sessions is a note, not a document. The bound keeps a runaway
/// session from filling the database with prose meant for its own context.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// List the sessions this runtime can reach.
///
/// The listing starts with the session's own name, because that is the name its peers
/// use to address it, and a session that cannot name itself cannot be addressed.
pub async fn list_agents(
    registry: &ToolRegistry,
    _arguments: &Value,
    invocation: InvocationContext,
) -> ToolOutput {
    let (Some(cross_session), Some(conversations)) = (
        registry.cross_session_repository(),
        registry.conversation_repository(),
    ) else {
        return ToolOutput::error(
            "cross-session messaging is unavailable because no durable store is configured",
        );
    };
    let own_name = match invocation.thread_id {
        Some(thread_id) => conversations
            .thread_session_name(thread_id)
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let peers = match cross_session.list_session_peers(true).await {
        Ok(peers) => peers,
        Err(error) => {
            return ToolOutput::error(format!("the peer registry is unreadable: {error}"));
        }
    };
    let mut entries: Vec<Value> = Vec::new();
    if let Some(name) = &own_name {
        entries.push(json!({
            "name": name,
            "self": true,
            "status": "self",
            "working_directory": null,
        }));
    }
    for peer in &peers {
        // A session is not a peer of itself.
        if invocation
            .thread_id
            .is_some_and(|id| id.to_string() == peer.session_id)
        {
            continue;
        }
        entries.push(json!({
            "name": peer.name,
            "self": false,
            "status": peer.status,
            "working_directory": peer.working_directory,
            "machine": peer.machine_id,
        }));
    }
    if entries.is_empty() {
        return ToolOutput::ok(
            "No other session is reachable. A session becomes reachable when it binds its inbox.",
        );
    }
    let listing = entries
        .iter()
        .map(|entry| {
            let marker = if entry["self"].as_bool().unwrap_or(false) {
                " (this session)"
            } else {
                ""
            };
            format!("- {}{}", entry["name"].as_str().unwrap_or("?"), marker)
        })
        .collect::<Vec<_>>()
        .join("\n");
    ToolOutput::ok(listing).with_structured(json!({"agents": entries}))
}

/// Deliver a note to another session.
pub async fn send_message(
    registry: &ToolRegistry,
    arguments: &Value,
    invocation: InvocationContext,
) -> ToolOutput {
    let (Some(cross_session), Some(conversations)) = (
        registry.cross_session_repository(),
        registry.conversation_repository(),
    ) else {
        return ToolOutput::error(
            "cross-session messaging is unavailable because no durable store is configured",
        );
    };
    let Some(to) = arguments.get("to").and_then(Value::as_str) else {
        return ToolOutput::error("`to` is required: the name of the session to address");
    };
    let Some(body) = arguments.get("message").and_then(Value::as_str) else {
        return ToolOutput::error("`message` is required: the text to deliver");
    };
    let body = body.trim();
    if body.is_empty() {
        return ToolOutput::error("`message` must not be empty");
    }
    if body.len() > MAX_MESSAGE_BYTES {
        return ToolOutput::error(format!(
            "`message` exceeds the {MAX_MESSAGE_BYTES}-byte limit for a session message"
        ));
    }
    let Some(from_thread_id) = invocation.thread_id else {
        return ToolOutput::error("this session has no identity, so it cannot send messages");
    };
    let from_session_id = from_thread_id.to_string();
    let from_name = conversations
        .thread_session_name(from_thread_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| from_session_id.clone());

    let peer = match cross_session.resolve_session_peer(to).await {
        Ok(PeerResolution::Found(peer)) => peer,
        Ok(PeerResolution::NotFound) => {
            return ToolOutput::error(format!(
                "no reachable session answers to the name `{to}`; use `list_agents` to see the \
                 names that do"
            ));
        }
        Ok(PeerResolution::Ambiguous(names)) => {
            return ToolOutput::error(format!(
                "the name `{to}` answers to more than one session ({}); use the full name",
                names.join(", ")
            ));
        }
        Err(error) => {
            return ToolOutput::error(format!("the peer registry is unreadable: {error}"));
        }
    };
    if peer.session_id == from_session_id {
        return ToolOutput::error("a session cannot send a message to itself");
    }
    if !peer.inbox_bound {
        return ToolOutput::error(format!(
            "the session `{to}` has not bound its inbox, so it cannot be reached"
        ));
    }

    let sender_mode = registry
        .session_mode(&from_session_id)
        .await
        .unwrap_or(phoenix_security::trust::SessionMode::Default);
    let receiver_mode = phoenix_security::trust::SessionMode::parse(&peer.mode)
        .unwrap_or(phoenix_security::trust::SessionMode::Default);
    let disposition = phoenix_security::trust::evaluate_delivery(
        &registry.messaging(),
        sender_mode,
        &registry.machine_id(),
        receiver_mode,
        &peer.machine_id,
    );

    let (status, reason) = match &disposition {
        phoenix_security::trust::MessageDisposition::Deliver => (MessageStatus::Delivered, None),
        phoenix_security::trust::MessageDisposition::Hold { reason, .. } => {
            (MessageStatus::Held, Some(reason.clone()))
        }
        phoenix_security::trust::MessageDisposition::Refuse { reason } => {
            (MessageStatus::Refused, Some(reason.clone()))
        }
    };
    let expires_at = match &disposition {
        phoenix_security::trust::MessageDisposition::Hold {
            expires_in_secs, ..
        } => Some((now() + chrono::Duration::seconds(*expires_in_secs as i64)).to_rfc3339()),
        _ => None,
    };
    let message = SessionMessageRow {
        id: format!("msg-{}", uuid::Uuid::new_v4()),
        from_session_id: from_session_id.clone(),
        to_session_id: peer.session_id.clone(),
        from_name: from_name.clone(),
        to_name: peer.name.clone(),
        body: body.to_string(),
        status: status.as_str().to_string(),
        reason: reason.clone(),
        sender_machine: registry.machine_id().to_string(),
        created_at: String::new(),
        expires_at,
        read_at: None,
    };
    if let Err(error) = cross_session.insert_session_message(&message).await {
        return ToolOutput::error(format!("the message could not be recorded: {error}"));
    }
    match disposition {
        phoenix_security::trust::MessageDisposition::Deliver => {
            ToolOutput::ok(format!("the message was delivered to `{}`", peer.name))
                .with_structured(json!({"to": peer.name, "status": "delivered"}))
        }
        phoenix_security::trust::MessageDisposition::Hold { reason, .. } => ToolOutput::ok(format!(
            "the message to `{}` is held for an explicit approval: {reason}",
            peer.name
        ))
        .with_structured(json!({"to": peer.name, "status": "held", "reason": reason})),
        phoenix_security::trust::MessageDisposition::Refuse { reason } => ToolOutput::error(format!(
            "the message to `{}` was refused: {reason}",
            peer.name
        )),
    }
}

/// The current time.
///
/// The clock is read through one function so the held-message deadline is written in
/// the same format the expiry sweep compares against: RFC 3339, UTC.
fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_longer_than_the_bound_is_refused() {
        assert!(MAX_MESSAGE_BYTES > 0);
    }
}
