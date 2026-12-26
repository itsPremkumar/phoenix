use std::collections::HashMap;

use derive_builder::Builder;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{tools::ToolCall, ReasoningItem, ToolCallBuilder};

#[derive(Clone, Builder, Debug, Serialize, Deserialize, PartialEq)]
#[builder(setter(strip_option, into), build_fn(error = anyhow::Error))]
pub struct ChatCompletionResponse {
    #[builder(private, default = Uuid::new_v4())]
    pub id: Uuid,

    #[builder(default)]
    pub message: Option<String>,

    #[builder(default)]
    pub tool_calls: Option<Vec<ToolCall>>,

    #[builder(default)]
    pub usage: Option<Usage>,

    #[builder(default)]
    pub reasoning: Option<Vec<ReasoningItem>>,

    #[builder(default)]
    pub delta: Option<ChatCompletionResponseDelta>,
}

impl Default for ChatCompletionResponse {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            message: None,
            tool_calls: None,
            delta: None,
            usage: None,
            reasoning: None,
        }
    }
}

#[derive(Clone, Default, Builder, Debug, Serialize, Deserialize, PartialEq)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    #[builder(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<UsageDetails>,
}

impl Usage {
    pub fn builder() -> UsageBuilder {
        UsageBuilder::default()
    }

    pub fn normalized(&self) -> NormalizedUsage {
        let details = self.details.as_ref().map(|details| {
            let input = NormalizedInputUsageDetails {
                cached_tokens: details
                    .input
                    .as_ref()
                    .and_then(|input| input.cached_tokens)
                    .or_else(|| {
                        details
                            .prompt
                            .as_ref()
                            .and_then(|prompt| prompt.cached_tokens)
                    }),
                audio_tokens: details
                    .prompt
                    .as_ref()
                    .and_then(|prompt| prompt.audio_tokens),
            };
            let output = NormalizedOutputUsageDetails {
                reasoning: details
                    .output
                    .as_ref()
                    .and_then(|output| output.reasoning_tokens)
                    .or_else(|| {
                        details
                            .completion
                            .as_ref()
                            .and_then(|completion| completion.reasoning)
                    }),
                audio: details
                    .completion
                    .as_ref()
                    .and_then(|completion| completion.audio),
                accepted_prediction: details
                    .completion
                    .as_ref()
                    .and_then(|completion| completion.accepted_prediction),
                rejected_prediction: details
                    .completion
                    .as_ref()
                    .and_then(|completion| completion.rejected_prediction),
            };

            if input.is_empty() && output.is_empty() {
                None
            } else {
                Some(NormalizedUsageDetails { input, output })
            }
        });

        NormalizedUsage {
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            total_tokens: self.total_tokens,
            details: details.flatten(),
        }
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct UsageDetails {
    #[serde(
        rename = "prompt_tokens_details",
        skip_serializing_if = "Option::is_none"
    )]
    pub prompt: Option<PromptTokensDetails>,
    #[serde(
        rename = "completion_tokens_details",
        skip_serializing_if = "Option::is_none"
    )]
    pub completion: Option<CompletionTokensDetails>,
    #[serde(
        rename = "input_tokens_details",
        skip_serializing_if = "Option::is_none"
    )]
    pub input: Option<InputTokenDetails>,
    #[serde(
        rename = "output_tokens_details",
        skip_serializing_if = "Option::is_none"
    )]
    pub output: Option<OutputTokenDetails>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct NormalizedUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<NormalizedUsageDetails>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct NormalizedUsageDetails {
    pub input: NormalizedInputUsageDetails,
    pub output: NormalizedOutputUsageDetails,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct NormalizedInputUsageDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_tokens: Option<u32>,
}

impl NormalizedInputUsageDetails {
    fn is_empty(&self) -> bool {
        self.cached_tokens.is_none() && self.audio_tokens.is_none()
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct NormalizedOutputUsageDetails {
    #[serde(rename = "reasoning_tokens", skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u32>,
    #[serde(rename = "audio_tokens", skip_serializing_if = "Option::is_none")]
    pub audio: Option<u32>,
    #[serde(
        rename = "accepted_prediction_tokens",
        skip_serializing_if = "Option::is_none"
    )]
    pub accepted_prediction: Option<u32>,
    #[serde(
        rename = "rejected_prediction_tokens",
        skip_serializing_if = "Option::is_none"
    )]
    pub rejected_prediction: Option<u32>,
}

impl NormalizedOutputUsageDetails {
    fn is_empty(&self) -> bool {
        self.reasoning.is_none()
            && self.audio.is_none()
            && self.accepted_prediction.is_none()
            && self.rejected_prediction.is_none()
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct PromptTokensDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u32>,
}

impl PromptTokensDetails {
    pub fn is_empty(&self) -> bool {
        self.audio_tokens.is_none() && self.cached_tokens.is_none()
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct CompletionTokensDetails {
    #[serde(
        rename = "accepted_prediction_tokens",
        skip_serializing_if = "Option::is_none"
    )]
    pub accepted_prediction: Option<u32>,
    #[serde(rename = "audio_tokens", skip_serializing_if = "Option::is_none")]
    pub audio: Option<u32>,
    #[serde(rename = "reasoning_tokens", skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u32>,
    #[serde(
        rename = "rejected_prediction_tokens",
        skip_serializing_if = "Option::is_none"
    )]
    pub rejected_prediction: Option<u32>,
}

impl CompletionTokensDetails {
    pub fn is_empty(&self) -> bool {
        self.accepted_prediction.is_none()
            && self.audio.is_none()
            && self.reasoning.is_none()
            && self.rejected_prediction.is_none()
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct InputTokenDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u32>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct OutputTokenDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u32>,
}

#[cfg(feature = "openai")]
mod openai_usage {
    use super::{
        CompletionTokensDetails, InputTokenDetails, OutputTokenDetails, PromptTokensDetails, Usage,
        UsageDetails,
    };
    use async_openai::types::{
        chat::CompletionUsage, embeddings::EmbeddingUsage, responses::ResponseUsage,
    };

    impl From<&CompletionUsage> for Usage {
        fn from(usage: &CompletionUsage) -> Self {
            let prompt_details = usage.prompt_tokens_details.as_ref().and_then(|details| {
                let details = PromptTokensDetails {
                    audio_tokens: details.audio_tokens,
                    cached_tokens: details.cached_tokens,
                };
                if details.is_empty() {
                    None
                } else {
                    Some(details)
                }
            });
            let completion_details = usage
                .completion_tokens_details
                .as_ref()
                .and_then(|details| {
                    let details = CompletionTokensDetails {
                        accepted_prediction: details.accepted_prediction_tokens,
                        audio: details.audio_tokens,
                        reasoning: details.reasoning_tokens,
                        rejected_prediction: details.rejected_prediction_tokens,
                    };
                    if details.is_empty() {
                        None
                    } else {
                        Some(details)
                    }
                });
            let details = if prompt_details.is_some() || completion_details.is_some() {
                Some(UsageDetails {
                    prompt: prompt_details,
                    completion: completion_details,
                    input: None,
                    output: None,
                })
            } else {
                None
            };

            Usage {
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
                details,
            }
        }
    }

    impl From<&ResponseUsage> for Usage {
        fn from(usage: &ResponseUsage) -> Self {
            Usage {
                prompt_tokens: usage.input_tokens,
                completion_tokens: usage.output_tokens,
                total_tokens: usage.total_tokens,
                details: Some(UsageDetails {
                    prompt: None,
                    completion: None,
                    input: Some(InputTokenDetails {
                        cached_tokens: Some(usage.input_tokens_details.cached_tokens),
                    }),
                    output: Some(OutputTokenDetails {
                        reasoning_tokens: Some(usage.output_tokens_details.reasoning_tokens),
                    }),
                }),
            }
        }
    }

    impl From<&EmbeddingUsage> for Usage {
        fn from(usage: &EmbeddingUsage) -> Self {
            Usage {
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: 0,
                total_tokens: usage.total_tokens,
                details: None,
            }
        }
    }
}

#[derive(Clone, Builder, Debug, Serialize, Deserialize, PartialEq)]
pub struct ChatCompletionResponseDelta {
    #[builder(default)]
    pub message_chunk: Option<String>,

    #[builder(default)]
    pub tool_calls_chunk: Option<HashMap<usize, ToolCallAccum>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolCallAccum {
    pub id: Option<String>,
    pub name: Option<String>,
    pub arguments: Option<String>,
}

impl ChatCompletionResponse {
    pub fn builder() -> ChatCompletionResponseBuilder {
        ChatCompletionResponseBuilder::default()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn tool_calls(&self) -> Option<&[ToolCall]> {
        self.tool_calls.as_deref()
    }

    pub fn append_message_delta(&mut self, message_delta: Option<&str>) -> &mut Self {
        let Some(message_delta) = message_delta else {
            return self;
        };

        if let Some(delta) = &mut self.delta {
            delta.message_chunk = Some(message_delta.to_string());
        } else {
            self.delta = Some(ChatCompletionResponseDelta {
                message_chunk: Some(message_delta.to_string()),
                tool_calls_chunk: None,
            });
        }

        self.message
            .as_mut()
            .map(|m| {
                m.push_str(message_delta);
            })
            .unwrap_or_else(|| {
                self.message = Some(message_delta.to_string());
            });
        self
    }

    pub fn append_tool_call_delta(
        &mut self,
        index: usize,
        id: Option<&str>,
        name: Option<&str>,
        arguments: Option<&str>,
    ) -> &mut Self {
        if let Some(delta) = &mut self.delta {
            let map = delta.tool_calls_chunk.get_or_insert_with(HashMap::new);
            map.entry(index)
                .and_modify(|v| {
                    if v.id.is_none() {
                        v.id = id.map(Into::into);
                    }
                    if v.name.is_none() {
                        v.name = name.map(Into::into);
                    }
                    if let Some(v) = v.arguments.as_mut() {
                        if let Some(arguments) = arguments {
                            v.push_str(arguments);
                        }
                    } else {
                        v.arguments = arguments.map(Into::into);
                    }
                })
                .or_insert(ToolCallAccum {
                    id: id.map(Into::into),
                    name: name.map(Into::into),
                    arguments: arguments.map(Into::into),
                });
        } else {
            self.delta = Some(ChatCompletionResponseDelta {
                message_chunk: None,
                tool_calls_chunk: Some(HashMap::from([(
                    index,
                    ToolCallAccum {
                        id: id.map(Into::into),
                        name: name.map(Into::into),
                        arguments: arguments.map(Into::into),
                    },
                )])),
            });
        }

        self.finalize_tools_from_stream();

        self
    }

    pub fn append_usage_delta(
        &mut self,
        prompt_tokens: u32,
        completion_tokens: u32,
        total_tokens: u32,
    ) -> &mut Self {
        debug_assert_eq!(prompt_tokens + completion_tokens, total_tokens);

        if let Some(usage) = &mut self.usage {
            usage.prompt_tokens += prompt_tokens;
            usage.completion_tokens += completion_tokens;
            usage.total_tokens += total_tokens;
        } else {
            self.usage = Some(Usage {
                prompt_tokens,
                completion_tokens,
                total_tokens,
                details: None,
            });
        }
        self
    }

    fn finalize_tools_from_stream(&mut self) {
        if let Some(values) = self
            .delta
            .as_ref()
            .and_then(|d| d.tool_calls_chunk.as_ref().map(|t| t.values()))
        {
            let maybe_tool_calls = values
                .filter_map(|maybe_tool_call| {
                    ToolCallBuilder::default()
                        .maybe_id(maybe_tool_call.id.clone())
                        .maybe_name(maybe_tool_call.name.clone())
                        .maybe_args(maybe_tool_call.arguments.clone())
                        .build()
                        .ok()
                })
                .collect::<Vec<_>>();

            if !maybe_tool_calls.is_empty() {
                self.tool_calls = Some(maybe_tool_calls);
            }
        }
    }
}

impl ChatCompletionResponseBuilder {
    pub fn maybe_message<T: Into<Option<String>>>(&mut self, message: T) -> &mut Self {
        self.message = Some(message.into());
        self
    }

    pub fn maybe_tool_calls<T: Into<Option<Vec<ToolCall>>>>(&mut self, tool_calls: T) -> &mut Self {
        self.tool_calls = Some(tool_calls.into());
        self
    }
}
