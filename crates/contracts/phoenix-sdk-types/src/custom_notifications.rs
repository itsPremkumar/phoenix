use crate::custom_requests::CustomMethodSchema;
use agent_client_protocol::{JsonRpcMessage, JsonRpcNotification};
use schemars::{JsonSchema, SchemaGenerator};
use serde::{Deserialize, Serialize};

/// Deprecated Goose-named wire notification; use [`PhoenixSessionNotification`].
#[deprecated(note = "use PhoenixSessionNotification")]
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcNotification)]
#[notification(method = "_goose/unstable/session/update")]
#[serde(rename_all = "camelCase")]
pub struct GooseSessionNotification {
    pub session_id: String,
    pub update: PhoenixSessionUpdate,
}

/// Phoenix-named session update notification (`_phoenix/unstable/session/update`).
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcNotification)]
#[notification(method = "_phoenix/unstable/session/update")]
#[serde(rename_all = "camelCase")]
pub struct PhoenixSessionNotification {
    pub session_id: String,
    pub update: PhoenixSessionUpdate,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "sessionUpdate", rename_all = "snake_case")]
#[schemars(extend("discriminator" = {
    "propertyName": "sessionUpdate",
    "mapping": {
        "usage_update": "#/$defs/SessionUsageUpdate",
        "status_message": "#/$defs/StatusMessageUpdate",
        "message_usage": "#/$defs/MessageUsageUpdate",
        "live_voice_interaction_ended": "#/$defs/LiveVoiceInteractionEndedUpdate"
    }
}))]
pub enum PhoenixSessionUpdate {
    UsageUpdate(SessionUsageUpdate),
    StatusMessage(StatusMessageUpdate),
    MessageUsage(MessageUsageUpdate),
    LiveVoiceInteractionEnded(LiveVoiceInteractionEndedUpdate),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveVoiceInteractionEndedUpdate {
    pub interaction_id: String,
    pub outcome: LiveVoiceInteractionOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LiveVoiceInteractionOutcome {
    Stopped,
    Failed,
}

/// Deprecated Goose-named device-code notification; use [`PhoenixProviderDeviceCodeNotification`].
#[deprecated(note = "use PhoenixProviderDeviceCodeNotification")]
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcNotification)]
#[notification(method = "_goose/unstable/providers/authentication/device-code")]
#[serde(rename_all = "camelCase")]
pub struct ProviderDeviceCodeNotification {
    pub provider_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
}

/// Phoenix-named device-code notification (`_phoenix/unstable/providers/authentication/device-code`).
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcNotification)]
#[notification(method = "_phoenix/unstable/providers/authentication/device-code")]
#[serde(rename_all = "camelCase")]
pub struct PhoenixProviderDeviceCodeNotification {
    pub provider_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
}

/// Backwards-compatible alias for the former Goose name.
#[deprecated(note = "use PhoenixSessionUpdate")]
pub type GooseSessionUpdate = PhoenixSessionUpdate;

impl Default for PhoenixSessionUpdate {
    fn default() -> Self {
        PhoenixSessionUpdate::UsageUpdate(SessionUsageUpdate::default())
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsageUpdate {
    pub used: u64,
    pub context_limit: u64,
    pub accumulated_input_tokens: u64,
    pub accumulated_output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accumulated_cost: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageUsageUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub usage: MessageUsageData,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageUsageData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_source: Option<CostSourceData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_first_token_ms: Option<u64>,
    #[serde(default)]
    pub is_compaction: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CostSourceData {
    ProviderReported,
    Estimated,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatusMessageUpdate {
    pub status: StatusMessage,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StatusMessage {
    #[serde(rename_all = "camelCase")]
    Notice { message: String },
    #[serde(rename_all = "camelCase")]
    Progress { message: String },
}

fn notification_schema<T>(generator: &mut SchemaGenerator) -> CustomMethodSchema
where
    T: Default + JsonRpcMessage + JsonSchema,
{
    let dummy = T::default();
    let type_name = std::any::type_name::<T>()
        .rsplit("::")
        .next()
        .unwrap_or(std::any::type_name::<T>())
        .to_string();
    CustomMethodSchema {
        method: dummy.method().to_string(),
        params_schema: Some(generator.subschema_for::<T>()),
        params_type_name: Some(type_name),
        response_schema: None,
        response_type_name: None,
    }
}

#[allow(deprecated)]
pub fn custom_notification_schemas(generator: &mut SchemaGenerator) -> Vec<CustomMethodSchema> {
    vec![
        // Old Goose wire methods are kept for compatibility.
        notification_schema::<GooseSessionNotification>(generator),
        notification_schema::<ProviderDeviceCodeNotification>(generator),
        notification_schema::<PhoenixSessionNotification>(generator),
        notification_schema::<PhoenixProviderDeviceCodeNotification>(generator),
    ]
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_message_serializes_to_expected_wire_shape() {
        let notification = GooseSessionNotification {
            session_id: "s1".to_string(),
            update: GooseSessionUpdate::StatusMessage(StatusMessageUpdate {
                status: StatusMessage::Notice {
                    message: "Compaction complete".to_string(),
                },
            }),
        };

        let value = serde_json::to_value(notification).unwrap();

        assert_eq!(
            value,
            json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "status_message",
                    "status": {
                        "type": "notice",
                        "message": "Compaction complete"
                    }
                }
            })
        );
    }

    #[test]
    fn live_voice_interaction_ended_serializes_to_expected_wire_shape() {
        let notification = GooseSessionNotification {
            session_id: "s1".to_string(),
            update: GooseSessionUpdate::LiveVoiceInteractionEnded(
                LiveVoiceInteractionEndedUpdate {
                    interaction_id: "live_opaque".to_string(),
                    outcome: LiveVoiceInteractionOutcome::Failed,
                },
            ),
        };

        let value = serde_json::to_value(notification).unwrap();

        assert_eq!(
            value,
            json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "live_voice_interaction_ended",
                    "interactionId": "live_opaque",
                    "outcome": "failed"
                }
            })
        );
    }

    #[test]
    fn message_usage_serializes_to_expected_wire_shape() {
        let notification = GooseSessionNotification {
            session_id: "s1".to_string(),
            update: GooseSessionUpdate::MessageUsage(MessageUsageUpdate {
                message_id: Some("m1".to_string()),
                usage: MessageUsageData {
                    input_tokens: Some(1200),
                    output_tokens: Some(340),
                    total_tokens: Some(1540),
                    cache_read_tokens: Some(1000),
                    cache_write_tokens: None,
                    cost: Some(0.0123),
                    cost_source: Some(CostSourceData::Estimated),
                    elapsed_ms: Some(4200),
                    time_to_first_token_ms: Some(840),
                    is_compaction: false,
                },
            }),
        };

        let value = serde_json::to_value(notification).unwrap();

        assert_eq!(
            value,
            json!({
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "message_usage",
                    "messageId": "m1",
                    "usage": {
                        "inputTokens": 1200,
                        "outputTokens": 340,
                        "totalTokens": 1540,
                        "cacheReadTokens": 1000,
                        "cost": 0.0123,
                        "costSource": "estimated",
                        "elapsedMs": 4200,
                        "timeToFirstTokenMs": 840,
                        "isCompaction": false
                    }
                }
            })
        );
    }

    #[test]
    fn phoenix_notifications_use_phoenix_method_strings() {
        use agent_client_protocol::JsonRpcMessage;

        assert_eq!(
            PhoenixSessionNotification::default().method(),
            "_phoenix/unstable/session/update"
        );
        assert_eq!(
            PhoenixProviderDeviceCodeNotification::default().method(),
            "_phoenix/unstable/providers/authentication/device-code"
        );
    }
}
