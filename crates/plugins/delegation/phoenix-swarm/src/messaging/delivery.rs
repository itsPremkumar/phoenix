use std::sync::Arc;

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::error::{Result, SwarmError};
use crate::types::*;

pub fn sign_message(secret: &str, msg: &PeerMessage) -> String {
    let body = serde_json::to_string(&msg.body).unwrap_or_default();
    let mut mac = match Hmac::<Sha256>::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return String::new(),
    };
    mac.update(msg.id.as_bytes());
    mac.update(msg.from_worker.as_bytes());
    mac.update(body.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn verify_message(secret: &str, msg: &PeerMessage) -> bool {
    let expected = sign_message(secret, msg);
    match &msg.signature {
        Some(sig) => expected.as_bytes().ct_eq(sig.as_bytes()).into(),
        None => false,
    }
}

pub fn is_alive(msg: &PeerMessage, now: &str) -> bool {
    match &msg.expires_at {
        Some(exp) => now < exp.as_str(),
        None => true,
    }
}

pub fn direct(from: &str, to_worker: &str, text: &str, now: &str) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Worker(to_worker.to_string()),
        PeerMessageBody::Direct {
            text: text.to_string(),
        },
    )
}

pub fn topic(from: &str, topic: &str, text: &str, now: &str) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Topic(topic.to_string()),
        PeerMessageBody::Topic {
            topic: topic.to_string(),
            text: text.to_string(),
        },
    )
}

pub fn task_handoff(
    from: &str,
    to_worker: &str,
    task_id: &str,
    payload: serde_json::Value,
    context: serde_json::Value,
    now: &str,
) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Worker(to_worker.to_string()),
        PeerMessageBody::TaskHandoff {
            task_id: task_id.to_string(),
            payload,
            context,
        },
    )
}

pub fn blocker(
    from: &str,
    to_worker: &str,
    task_id: &str,
    blocking_on: Vec<String>,
    detail: &str,
    now: &str,
) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Worker(to_worker.to_string()),
        PeerMessageBody::Blocker {
            task_id: task_id.to_string(),
            blocking_on,
            detail: detail.to_string(),
        },
    )
}

pub fn artifact(
    from: &str,
    to_worker: &str,
    artifact_id: &str,
    name: &str,
    mime: &str,
    size_bytes: u64,
    locator: &str,
    now: &str,
) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Worker(to_worker.to_string()),
        PeerMessageBody::Artifact {
            artifact_id: artifact_id.to_string(),
            name: name.to_string(),
            mime: mime.to_string(),
            size_bytes,
            locator: locator.to_string(),
        },
    )
}

pub fn verification(
    from: &str,
    to_worker: &str,
    claim: &str,
    evidence: serde_json::Value,
    verdict: Verdict,
    now: &str,
) -> PeerMessage {
    base(from, now).with_target(
        MessageTarget::Worker(to_worker.to_string()),
        PeerMessageBody::Verification {
            claim: claim.to_string(),
            evidence,
            verdict,
        },
    )
}

fn base(from: &str, now: &str) -> PeerMessage {
    let _ = now;
    PeerMessage {
        id: format!("msg:{}", Uuid::new_v4()),
        correlation_id: None,
        from_worker: from.to_string(),
        target: MessageTarget::Worker(from.to_string()),
        body: PeerMessageBody::Direct {
            text: String::new(),
        },
        ttl_secs: None,
        created_at: now.to_string(),
        expires_at: None,
        acked: false,
        acked_at: None,
        payload_size: 0,
        signature: None,
    }
}

trait WithTarget {
    fn with_target(self, target: MessageTarget, body: PeerMessageBody) -> PeerMessage;
}

impl WithTarget for PeerMessage {
    fn with_target(mut self, target: MessageTarget, body: PeerMessageBody) -> PeerMessage {
        self.target = target;
        self.body = body;
        self
    }
}

#[allow(unused_imports)]
use Arc as _ArcAlias;

#[allow(dead_code)]
fn _assert_error(_e: SwarmError) {}
