//! Outbound notification adapters for Alpha's binding-code IM providers.
//!
//! Alpha connects Feishu, DingTalk, WeCom, WeChat and Buzz through its
//! browser-side channel service with per-user binding codes. Phoenix covers the
//! server half: each adapter here is registered against the shared
//! [`ChannelManager`](crate::ChannelManager) and delivers notifications through
//! the provider's documented bot API, using credentials the API layer decrypts
//! from the owner-scoped SurrealDB ledger.
//!
//! Three providers have a real outbound transport here:
//!
//! * **Feishu** — a tenant access token from `app_id`/`app_secret`, then the
//!   IM v1 message API;
//! * **DingTalk** — the robot webhook, with optional HMAC-SHA256 timestamp
//!   signing when a secret is configured;
//! * **WeCom** — the group-robot webhook keyed by `bot_secret`.
//!
//! **WeChat and Buzz are lifecycle-only.** Personal WeChat has no official bot
//! delivery API (Alpha bridges it through a browser service Phoenix does not
//! run), and Alpha's Buzz relay protocol is not specified in this repository.
//! Both adapters register, report health from their configuration, and refuse
//! delivery with the reason — a refusal that names the missing transport, never
//! a fabricated receipt.
//!
//! Every adapter sends text only; the media variants of [`OutboundMessage`] are
//! refused until a provider upload path exists. Every HTTP call is bounded by
//! the client timeout, and the body Phoenix ships is bounded like the rest of
//! the channel fleet.

use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::{DeliveryReceipt, OutboundMessage};

/// The longest text body one relay send accepts, matching the channel fleet's
/// message ceiling.
const RELAY_MAX_MESSAGE_CHARS: usize = 4096;

/// A bounded HTTP client for relay sends.
fn relay_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("a relay HTTP client")
}

/// The text one send carries, or the refusal for a media variant.
fn relay_text(message: &OutboundMessage) -> Result<&str, ChannelError> {
    match message {
        OutboundMessage::Text { text } | OutboundMessage::Markdown { text } => {
            if text.chars().count() > RELAY_MAX_MESSAGE_CHARS {
                return Err(ChannelError::TooLarge("relay".to_string()));
            }
            Ok(text)
        }
        OutboundMessage::File { .. }
        | OutboundMessage::Image { .. }
        | OutboundMessage::Voice { .. }
        | OutboundMessage::Actions { .. } => Err(ChannelError::Refused {
            channel: "relay".to_string(),
            reason: "this relay adapter delivers text only; media upload is not implemented"
                .to_string(),
        }),
    }
}

// ---- Feishu ------------------------------------------------------------------

/// The Feishu adapter: a tenant access token, then the IM v1 message API.
pub struct FeishuAdapter {
    client: reqwest::Client,
    app_id: String,
    app_secret: String,
}

impl FeishuAdapter {
    /// Build an adapter from the decrypted `app_id`/`app_secret` pair.
    pub fn new(app_id: impl Into<String>, app_secret: impl Into<String>) -> Self {
        Self {
            client: relay_client(),
            app_id: app_id.into(),
            app_secret: app_secret.into(),
        }
    }

    /// Fetch a tenant access token. Tokens are short-lived and are fetched per
    /// send; the API is explicit that the credential must not be cached across
    /// owners, and one send per token keeps the adapter stateless.
    async fn tenant_token(&self) -> Result<String, ChannelError> {
        let response = self
            .client
            .post("https://open.feishu.cn/open-apis/auth/v3/tenant_access_token/internal")
            .json(&json!({"app_id": self.app_id, "app_secret": self.app_secret}))
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("feishu".to_string(), error.to_string()))?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Unreachable("feishu".to_string(), error.to_string()))?;
        if payload.get("code").and_then(Value::as_i64) != Some(0) {
            return Err(ChannelError::Refused {
                channel: "feishu".to_string(),
                reason: format!(
                    "the tenant token request was refused: {}",
                    payload
                        .get("msg")
                        .and_then(Value::as_str)
                        .unwrap_or("unspecified error")
                ),
            });
        }
        payload
            .get("tenant_access_token")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| ChannelError::Refused {
                channel: "feishu".to_string(),
                reason: "the tenant token response carried no token".to_string(),
            })
    }
}

#[async_trait]
impl ChannelAdapter for FeishuAdapter {
    fn id(&self) -> &'static str {
        "feishu"
    }

    fn display_name(&self) -> &'static str {
        "Feishu"
    }

    async fn health(&self) -> ChannelHealth {
        if self.app_id.trim().is_empty() || self.app_secret.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the Feishu app credentials are not configured".to_string(),
            };
        }
        ChannelHealth::Ok
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let text = relay_text(message)?;
        let token = self.tenant_token().await?;
        let response = self
            .client
            .post("https://open.feishu.cn/open-apis/im/v1/messages?receive_id_type=chat_id")
            .bearer_auth(&token)
            .json(&json!({
                "receive_id": target.chat_id,
                "msg_type": "text",
                "content": json!({"text": text}).to_string(),
            }))
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("feishu".to_string(), error.to_string()))?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Unreachable("feishu".to_string(), error.to_string()))?;
        if payload.get("code").and_then(Value::as_i64) != Some(0) {
            return Err(ChannelError::Refused {
                channel: "feishu".to_string(),
                reason: format!(
                    "the message send was refused: {}",
                    payload
                        .get("msg")
                        .and_then(Value::as_str)
                        .unwrap_or("unspecified error")
                ),
            });
        }
        Ok(DeliveryReceipt {
            message_id: payload
                .pointer("/data/message_id")
                .and_then(Value::as_str)
                .map(str::to_owned),
            timestamp: None,
        })
    }
}

// ---- DingTalk ----------------------------------------------------------------

/// The DingTalk robot adapter: an access-token webhook with optional
/// HMAC-SHA256 timestamp signing.
pub struct DingTalkAdapter {
    client: reqwest::Client,
    access_token: String,
    /// When the robot enforces a signature, this is its secret.
    secret: Option<String>,
}

impl DingTalkAdapter {
    /// Build an adapter from the decrypted `client_id`-scoped robot token and
    /// the optional signing secret.
    pub fn new(access_token: impl Into<String>, secret: Option<String>) -> Self {
        Self {
            client: relay_client(),
            access_token: access_token.into(),
            secret,
        }
    }

    /// The signed webhook URL, when a secret is configured.
    fn webhook_url(&self) -> String {
        let base = format!(
            "https://oapi.dingtalk.com/robot/send?access_token={}",
            self.access_token
        );
        match &self.secret {
            None => base,
            Some(secret) => {
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|since| since.as_millis())
                    .unwrap_or_default();
                let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
                    .expect("an HMAC key accepts any length");
                mac.update(format!("{timestamp}\n{secret}").as_bytes());
                use base64::Engine as _;
                let sign =
                    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
                format!(
                    "{base}&timestamp={timestamp}&sign={}",
                    urlencoding_query(&sign)
                )
            }
        }
    }
}

/// Percent-encode the characters DingTalk's signature parameter cannot carry.
fn urlencoding_query(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

#[async_trait]
impl ChannelAdapter for DingTalkAdapter {
    fn id(&self) -> &'static str {
        "dingtalk"
    }

    fn display_name(&self) -> &'static str {
        "DingTalk"
    }

    async fn health(&self) -> ChannelHealth {
        if self.access_token.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the DingTalk robot access token is not configured".to_string(),
            };
        }
        ChannelHealth::Ok
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let _ = target;
        let text = relay_text(message)?;
        let response = self
            .client
            .post(self.webhook_url())
            .json(&json!({"msgtype": "text", "text": {"content": text}}))
            .send()
            .await
            .map_err(|error| {
                ChannelError::Unreachable("dingtalk".to_string(), error.to_string())
            })?;
        let payload: Value = response.json().await.map_err(|error| {
            ChannelError::Unreachable("dingtalk".to_string(), error.to_string())
        })?;
        if payload.get("errcode").and_then(Value::as_i64) != Some(0) {
            return Err(ChannelError::Refused {
                channel: "dingtalk".to_string(),
                reason: format!(
                    "the robot webhook refused the message: {}",
                    payload
                        .get("errmsg")
                        .and_then(Value::as_str)
                        .unwrap_or("unspecified error")
                ),
            });
        }
        Ok(DeliveryReceipt {
            message_id: None,
            timestamp: None,
        })
    }
}

// ---- WeCom -------------------------------------------------------------------

/// The WeCom group-robot adapter: a keyed webhook send.
pub struct WeComAdapter {
    client: reqwest::Client,
    key: String,
}

impl WeComAdapter {
    /// Build an adapter from the decrypted `bot_secret` webhook key.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            client: relay_client(),
            key: key.into(),
        }
    }
}

#[async_trait]
impl ChannelAdapter for WeComAdapter {
    fn id(&self) -> &'static str {
        "wecom"
    }

    fn display_name(&self) -> &'static str {
        "WeCom"
    }

    async fn health(&self) -> ChannelHealth {
        if self.key.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the WeCom webhook key is not configured".to_string(),
            };
        }
        ChannelHealth::Ok
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let _ = target;
        let text = relay_text(message)?;
        let response = self
            .client
            .post(format!(
                "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key={}",
                self.key
            ))
            .json(&json!({"msgtype": "text", "text": {"content": text}}))
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("wecom".to_string(), error.to_string()))?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Unreachable("wecom".to_string(), error.to_string()))?;
        if payload.get("errcode").and_then(Value::as_i64) != Some(0) {
            return Err(ChannelError::Refused {
                channel: "wecom".to_string(),
                reason: format!(
                    "the webhook refused the message: {}",
                    payload
                        .get("errmsg")
                        .and_then(Value::as_str)
                        .unwrap_or("unspecified error")
                ),
            });
        }
        Ok(DeliveryReceipt {
            message_id: None,
            timestamp: None,
        })
    }
}

// ---- lifecycle-only providers ------------------------------------------------

/// The WeChat adapter. Personal WeChat has no official bot delivery API; Alpha
/// bridges it through a browser service Phoenix does not run, so this adapter
/// reports configuration health and refuses delivery with the reason.
pub struct WeChatAdapter {
    configured: bool,
}

impl WeChatAdapter {
    /// Build the adapter from the presence of a decrypted `bot_token`.
    pub fn new(configured: bool) -> Self {
        Self { configured }
    }
}

#[async_trait]
impl ChannelAdapter for WeChatAdapter {
    fn id(&self) -> &'static str {
        "wechat"
    }

    fn display_name(&self) -> &'static str {
        "WeChat"
    }

    async fn health(&self) -> ChannelHealth {
        if self.configured {
            ChannelHealth::Degraded {
                reason: "credentials are stored but Phoenix has no WeChat delivery transport"
                    .to_string(),
            }
        } else {
            ChannelHealth::Unavailable {
                reason: "the WeChat bot token is not configured".to_string(),
            }
        }
    }

    async fn deliver(
        &self,
        _target: &ChannelTarget,
        _message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        Err(ChannelError::Refused {
            channel: "wechat".to_string(),
            reason: "personal WeChat has no official bot delivery API; Alpha bridges it through a browser service Phoenix does not run".to_string(),
        })
    }
}

/// The Buzz adapter. Alpha's Buzz relay protocol is not specified in this
/// repository, so this adapter reports configuration health and refuses
/// delivery with the reason rather than inventing a wire format.
pub struct BuzzAdapter {
    configured: bool,
}

impl BuzzAdapter {
    /// Build the adapter from the presence of decrypted relay settings.
    pub fn new(configured: bool) -> Self {
        Self { configured }
    }
}

#[async_trait]
impl ChannelAdapter for BuzzAdapter {
    fn id(&self) -> &'static str {
        "buzz"
    }

    fn display_name(&self) -> &'static str {
        "Buzz"
    }

    async fn health(&self) -> ChannelHealth {
        if self.configured {
            ChannelHealth::Degraded {
                reason: "relay settings are stored but the Buzz relay transport is not implemented"
                    .to_string(),
            }
        } else {
            ChannelHealth::Unavailable {
                reason: "the Buzz relay settings are not configured".to_string(),
            }
        }
    }

    async fn deliver(
        &self,
        _target: &ChannelTarget,
        _message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        Err(ChannelError::Refused {
            channel: "buzz".to_string(),
            reason: "the Buzz relay protocol is not implemented in Phoenix; configuration and health are recorded, delivery is refused".to_string(),
        })
    }
}

// ---- tests -------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dingtalk_signature_is_percent_encoded_hmac() {
        let adapter = DingTalkAdapter::new("token", Some("secret".to_string()));
        let url = adapter.webhook_url();
        assert!(
            url.starts_with("https://oapi.dingtalk.com/robot/send?access_token=token&timestamp=")
        );
        // The signature parameter is present, and base64's `+`, `/` and `=`
        // never appear literally: they are percent-encoded for the query.
        let sign = url.split("&sign=").nth(1).unwrap_or_default();
        assert!(!sign.is_empty());
        assert!(!sign.contains('+'), "raw plus in signature: {sign}");
        assert!(
            !sign.contains('/') && !sign.contains('='),
            "raw base64 punctuation in signature: {sign}"
        );
    }

    #[test]
    fn an_unsigned_dingtalk_webhook_has_no_signature_parameter() {
        let adapter = DingTalkAdapter::new("token", None);
        assert_eq!(
            adapter.webhook_url(),
            "https://oapi.dingtalk.com/robot/send?access_token=token"
        );
    }

    #[test]
    fn media_messages_are_refused_before_any_http_call() {
        let error = relay_text(&OutboundMessage::File {
            path: "/tmp/report.pdf".to_string(),
            caption: Some("report".to_string()),
        });
        assert!(error.is_err());
        let text = relay_text(&OutboundMessage::Text {
            text: "hello".to_string(),
        });
        assert_eq!(text.expect("text"), "hello");
    }

    #[test]
    fn oversized_text_is_refused_locally() {
        let long = "x".repeat(RELAY_MAX_MESSAGE_CHARS + 1);
        assert!(relay_text(&OutboundMessage::Text { text: long }).is_err());
    }

    #[test]
    fn lifecycle_only_adapters_refuse_delivery_with_their_reason() {
        let wechat = WeChatAdapter::new(true);
        let error = tokio_block_on(wechat.deliver(
            &ChannelTarget::new("wechat", "chat-1"),
            &OutboundMessage::Text {
                text: "hi".to_string(),
            },
        ));
        assert!(matches!(error, Err(ChannelError::Refused { channel, .. }) if channel == "wechat"));

        let buzz = BuzzAdapter::new(true);
        let error = tokio_block_on(buzz.deliver(
            &ChannelTarget::new("buzz", "chat-1"),
            &OutboundMessage::Text {
                text: "hi".to_string(),
            },
        ));
        assert!(matches!(error, Err(ChannelError::Refused { channel, .. }) if channel == "buzz"));
    }

    #[test]
    fn unconfigured_lifecycle_adapters_report_unavailable_health() {
        let wechat = WeChatAdapter::new(false);
        assert!(matches!(
            tokio_block_on(wechat.health()),
            ChannelHealth::Unavailable { .. }
        ));
        let configured = WeChatAdapter::new(true);
        assert!(matches!(
            tokio_block_on(configured.health()),
            ChannelHealth::Degraded { .. }
        ));
    }

    /// The tests only await adapter calls; a tiny current-thread runtime keeps
    /// them independent of the caller's executor.
    fn tokio_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
            .block_on(future)
    }
}
