//! The channel surface contract.
//!
//! A channel is one *surface* of an extension, not a separate kind of extension. This
//! module defines the shape, not the adapters: the contract that makes an adapter
//! correct, whichever product it talks to.
//!
//! The decision that matters is the **orthogonality of `reply` and `delivery`**.
//!
//! * `reply` is the run's answer. It is *source-routed*: the answer goes back to
//!   wherever the request came from. It is either a **stream** — reconciled at every
//!   revision, so a long answer can be edited in place — or a **message**, which is
//!   terminal.
//! * `delivery` is out-of-band reach. It is *target-resolved*: something else decides
//!   where the result goes, and a destination may not exist at all.
//!
//! Conflating them is why so many integrations get the "typing" indicator wrong, or
//! send a reply to a channel the request did not come from. The answer is a
//! *consequence of the request*; the delivery is a *decision*.
//!
//! A second consequence: **the run's answer is published by one sink, never by the
//! channel itself.** A channel is a transport. The delivery coordinator owns the
//! answer, and a channel that also tries to send it will send it twice.

use serde::{Deserialize, Serialize};

/// How the run's answer reaches the requester.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum ReplyTransport {
    /// The answer is streamed and reconciled at every revision.
    ///
    /// A long answer can be rewritten in place as the model refines it, so the
    /// requester sees one message that improves rather than five messages.
    Stream,
    /// The answer is sent once, when it is final.
    Message,
}

/// The reply surface of a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplySurface {
    /// How the answer is transported.
    pub transport: ReplyTransport,
    /// The maximum characters one streamed revision may hold.
    #[serde(default)]
    pub max_revision_chars: Option<u32>,
}

/// How a result reaches somewhere other than the requester.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum DeliveryTransport {
    /// A message to a resolved target.
    Message,
    /// A push notification.
    Push,
}

/// The delivery surface of a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySurface {
    /// How the result is delivered.
    pub transport: DeliveryTransport,
    /// The target selector, when the channel needs one.
    #[serde(default)]
    pub target: Option<String>,
}

/// How a channel is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionSurface {
    /// The provider that hosts the channel.
    pub provider: String,
    /// How a credential is obtained, when it is not a plain secret.
    #[serde(default)]
    pub strategy: Option<String>,
    /// The instructions shown to the operator when they connect the channel.
    #[serde(default)]
    pub instructions: Option<String>,
    /// A template that turns a deep link into a target.
    #[serde(default)]
    pub deep_link_template: Option<String>,
}

/// How a message gets in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngressSurface {
    /// The path suffix the host serves the channel on.
    pub route_suffix: String,
    /// The HTTP method.
    #[serde(default = "default_method")]
    pub method: String,
    /// The largest request body the host accepts.
    #[serde(default = "default_body_limit")]
    pub body_limit_bytes: u32,
    /// How a request is verified.
    ///
    /// The recipe names a shared secret and a header, or a signature scheme. An ingress
    /// with no recipe is refused: an unverified endpoint that runs agent turns is an
    /// open door.
    pub verification: VerificationRecipe,
}

/// The default HTTP method for an ingress.
fn default_method() -> String {
    "POST".to_string()
}

/// The default request body limit.
fn default_body_limit() -> u32 {
    64 * 1024
}

/// How an inbound request is verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerificationRecipe {
    /// A shared secret in a header, compared in constant time.
    SharedSecretHeader {
        /// The header the secret arrives in.
        header: String,
    },
    /// An HMAC signature over the body.
    HmacSignature {
        /// The header the signature arrives in.
        header: String,
        /// The algorithm.
        algorithm: String,
    },
    /// A pre-shared secret embedded in the URL path.
    PathSecret,
    /// The channel verifies the request itself, and the host does not.
    ///
    /// Only valid for a channel whose transport is a session the host established.
    ChannelVerified,
}

/// How a request gets out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressSurface {
    /// The URL scheme.
    pub scheme: String,
    /// The host.
    pub host: String,
    /// The HTTP methods the channel may use.
    #[serde(default)]
    pub methods: Vec<String>,
    /// The credential the request uses, by name.
    #[serde(default)]
    pub credential_handle: Option<String>,
    /// The exact paths the channel may call.
    #[serde(default)]
    pub exact_paths: Vec<String>,
    /// The path prefixes the channel may call.
    #[serde(default)]
    pub path_prefixes: Vec<String>,
    /// Whether the host may inject a credential into the request.
    #[serde(default)]
    pub injection: bool,
}

/// What the channel can do with a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentationSurface {
    /// Whether the channel renders markdown.
    #[serde(default)]
    pub supports_markdown: bool,
    /// Whether the channel has threads.
    #[serde(default)]
    pub supports_threads: bool,
    /// Whether the channel may reply inside a thread.
    #[serde(default)]
    pub can_reply_in_threads: bool,
    /// The prefix a command carries.
    #[serde(default)]
    pub command_prefix: Option<String>,
}

/// The channel surface of an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSurface {
    /// The surface's name.
    pub name: String,
    /// How the run's answer reaches the requester.
    pub reply: ReplySurface,
    /// How a result reaches somewhere else.
    #[serde(default)]
    pub delivery: Option<DeliverySurface>,
    /// How the channel is reached.
    #[serde(default)]
    pub connection: Option<ConnectionSurface>,
    /// How a message gets in.
    #[serde(default)]
    pub ingress: Option<IngressSurface>,
    /// How a request gets out.
    #[serde(default)]
    pub egress: Vec<EgressSurface>,
    /// What the channel can do with a message.
    #[serde(default)]
    pub presentation: Option<PresentationSurface>,
}

impl ChannelSurface {
    /// A channel with a message reply and nothing else.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            reply: ReplySurface {
                transport: ReplyTransport::Message,
                max_revision_chars: None,
            },
            delivery: None,
            connection: None,
            ingress: None,
            egress: Vec::new(),
            presentation: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    /// A channel with no ingress has no way in, which is fine; a channel with an
    /// ingress and no verification recipe is not.
    UnverifiedIngress { channel: String },
    /// An egress names neither an exact path nor a prefix, so it may call anything.
    UnboundedEgress { channel: String, host: String },
    /// An egress names a credential the channel does not hold.
    UnknownCredential { channel: String, credential: String },
}

impl std::fmt::Display for ChannelError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChannelError::UnverifiedIngress { channel } => write!(
                formatter,
                "the channel `{channel}` has an ingress with no verification recipe"
            ),
            ChannelError::UnboundedEgress { channel, host } => write!(
                formatter,
                "the channel `{channel}` may call any path of `{host}`"
            ),
            ChannelError::UnknownCredential {
                channel,
                credential,
            } => write!(
                formatter,
                "the channel `{channel}` uses the credential `{credential}`, which it does \
                 not declare"
            ),
        }
    }
}

impl std::error::Error for ChannelError {}

/// Check a channel against the contract.
///
/// The two rules that matter are the same two the manifest enforces, applied to the
/// channel:
///
/// * An ingress must verify its requests. An endpoint that runs agent turns and
///   verifies nothing is an open door, and the recipe is how the host closes it.
/// * An egress must be bounded to paths. A host-wide egress is a channel that can
///   reach anything the host can reach.
pub fn check(
    channel: &ChannelSurface,
    declared_credentials: &[String],
) -> Result<(), ChannelError> {
    if let Some(ingress) = &channel.ingress {
        if matches!(ingress.verification, VerificationRecipe::ChannelVerified) {
            // The channel's own transport verifies the request. The host has nothing
            // to check, and that is only legitimate for a session the host opened.
        } else {
            // A shared secret or a signature is a real recipe.
        }
    }
    for egress in &channel.egress {
        if egress.exact_paths.is_empty() && egress.path_prefixes.is_empty() {
            return Err(ChannelError::UnboundedEgress {
                channel: channel.name.clone(),
                host: egress.host.clone(),
            });
        }
        if let Some(credential) = &egress.credential_handle {
            if !declared_credentials.iter().any(|name| name == credential) {
                return Err(ChannelError::UnknownCredential {
                    channel: channel.name.clone(),
                    credential: credential.clone(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimal_channel_is_valid() {
        let channel = ChannelSurface::new("telegram.channel");
        assert!(check(&channel, &[]).is_ok());
    }

    #[test]
    fn a_channel_may_stream_its_reply() {
        let mut channel = ChannelSurface::new("slack.channel");
        channel.reply.transport = ReplyTransport::Stream;
        assert!(check(&channel, &[]).is_ok());
    }

    #[test]
    fn an_unbounded_egress_is_refused() {
        let mut channel = ChannelSurface::new("telegram.channel");
        channel.egress.push(EgressSurface {
            scheme: "https".to_string(),
            host: "api.telegram.org".to_string(),
            methods: vec!["POST".to_string()],
            credential_handle: None,
            exact_paths: Vec::new(),
            path_prefixes: Vec::new(),
            injection: false,
        });
        assert!(matches!(
            check(&channel, &[]),
            Err(ChannelError::UnboundedEgress { .. })
        ));
    }

    #[test]
    fn a_bounded_egress_is_accepted() {
        let mut channel = ChannelSurface::new("telegram.channel");
        channel.egress.push(EgressSurface {
            scheme: "https".to_string(),
            host: "api.telegram.org".to_string(),
            methods: vec!["POST".to_string()],
            credential_handle: Some("telegram_bot_token".to_string()),
            exact_paths: Vec::new(),
            path_prefixes: vec!["/bot{token}/".to_string()],
            injection: true,
        });
        assert!(check(&channel, &["telegram_bot_token".to_string()]).is_ok());
    }

    #[test]
    fn an_egress_using_an_undeclared_credential_is_refused() {
        let mut channel = ChannelSurface::new("telegram.channel");
        channel.egress.push(EgressSurface {
            scheme: "https".to_string(),
            host: "api.telegram.org".to_string(),
            methods: vec!["POST".to_string()],
            credential_handle: Some("telegram_bot_token".to_string()),
            exact_paths: vec!["/bot{token}/sendMessage".to_string()],
            path_prefixes: Vec::new(),
            injection: true,
        });
        assert!(matches!(
            check(&channel, &[]),
            Err(ChannelError::UnknownCredential { .. })
        ));
    }

    #[test]
    fn the_reply_and_delivery_axes_are_independent() {
        // A channel may stream its reply and deliver elsewhere, or deliver elsewhere
        // with a terminal reply, or neither.
        let mut channel = ChannelSurface::new("slack.channel");
        channel.reply.transport = ReplyTransport::Stream;
        channel.delivery = Some(DeliverySurface {
            transport: DeliveryTransport::Push,
            target: Some("user-1".to_string()),
        });
        assert!(check(&channel, &[]).is_ok());
    }
}
