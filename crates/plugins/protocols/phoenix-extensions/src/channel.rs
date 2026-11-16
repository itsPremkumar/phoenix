use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum ReplyTransport {
    Stream,
    Message,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplySurface {
    pub transport: ReplyTransport,
    #[serde(default)]
    pub max_revision_chars: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum DeliveryTransport {
    Message,
    Push,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySurface {
    pub transport: DeliveryTransport,
    #[serde(default)]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionSurface {
    pub provider: String,
    #[serde(default)]
    pub strategy: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub deep_link_template: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngressSurface {
    pub route_suffix: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default = "default_body_limit")]
    pub body_limit_bytes: u32,
    pub verification: VerificationRecipe,
}

fn default_method() -> String {
    "POST".to_string()
}

fn default_body_limit() -> u32 {
    64 * 1024
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerificationRecipe {
    SharedSecretHeader {
        header: String,
    },
    HmacSignature {
        header: String,
        algorithm: String,
    },
    PathSecret,
    ChannelVerified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressSurface {
    pub scheme: String,
    pub host: String,
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub credential_handle: Option<String>,
    #[serde(default)]
    pub exact_paths: Vec<String>,
    #[serde(default)]
    pub path_prefixes: Vec<String>,
    #[serde(default)]
    pub injection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentationSurface {
    #[serde(default)]
    pub supports_markdown: bool,
    #[serde(default)]
    pub supports_threads: bool,
    #[serde(default)]
    pub can_reply_in_threads: bool,
    #[serde(default)]
    pub command_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSurface {
    pub name: String,
    pub reply: ReplySurface,
    #[serde(default)]
    pub delivery: Option<DeliverySurface>,
    #[serde(default)]
    pub connection: Option<ConnectionSurface>,
    #[serde(default)]
    pub ingress: Option<IngressSurface>,
    #[serde(default)]
    pub egress: Vec<EgressSurface>,
    #[serde(default)]
    pub presentation: Option<PresentationSurface>,
}

impl ChannelSurface {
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
    UnverifiedIngress { channel: String },
    UnboundedEgress { channel: String, host: String },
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

pub fn check(
    channel: &ChannelSurface,
    declared_credentials: &[String],
) -> Result<(), ChannelError> {
    if let Some(ingress) = &channel.ingress {
        if matches!(ingress.verification, VerificationRecipe::ChannelVerified) {
        } else {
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
        let mut channel = ChannelSurface::new("slack.channel");
        channel.reply.transport = ReplyTransport::Stream;
        channel.delivery = Some(DeliverySurface {
            transport: DeliveryTransport::Push,
            target: Some("user-1".to_string()),
        });
        assert!(check(&channel, &[]).is_ok());
    }
}
