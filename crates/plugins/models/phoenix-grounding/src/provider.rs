//! Adapter from the grounding model surface to Phoenix's canonical provider
//! contract.
//!
//! [`ProviderGroundingModel`] turns each provider-agnostic
//! [`GroundingModel`] role into exactly one [`Provider::complete`] call: a
//! locating request with an optional observation frame, and a before/after
//! verification prompt. It owns the wire protocol (prompts and strict answer
//! parsing) and nothing else: the desktop control session still owns actions,
//! and the provider only answers text.
//!
//! Answers are untrusted. Each one is bounded, parsed as strict JSON with no
//! unknown fields, and validated against the same candidate rules the service
//! applies; a malformed or out-of-range answer is a typed
//! [`ModelError::InvalidResponse`], never a clamped or guessed value. An
//! unparseable verification answer is never turned into a verdict.

use async_trait::async_trait;
use base64::Engine as _;
use phoenix_desktop_types::{Check, GroundRequest, ModelError, NormPoint, Verdict};
use phoenix_provider_contracts::base::Provider;
use phoenix_provider_contracts::conversation::message::Message;
use phoenix_provider_contracts::errors::ProviderError;
use phoenix_provider_contracts::model::ModelConfig;
use serde::Deserialize;

use crate::model::{GroundingCandidate, GroundingModel, NormRect};

/// Most candidates one grounding answer may carry.
///
/// The service accepts exactly one candidate, so a larger answer can only be
/// ambiguous; the limit keeps a runaway answer bounded before validation.
const MAX_GROUNDING_CANDIDATES: usize = 8;

/// Largest provider answer text accepted, in bytes.
///
/// Answers are short JSON documents; anything larger is refused before parsing
/// so a hostile or runaway provider cannot exhaust memory.
const MAX_RESPONSE_BYTES: usize = 16 * 1024;

/// Largest text accepted for one prompt field (query, expected effect or stop
/// condition), in bytes.
///
/// The field is embedded verbatim in the prompt; a longer one is refused rather
/// than truncated, because truncation could change what is located or verified.
const MAX_PROMPT_FIELD_BYTES: usize = 2 * 1024;

/// System prompt of the locating role.
const GROUND_SYSTEM_PROMPT: &str = "\
You are a desktop grounding model. You locate targets in a screen observation \
and answer with strict JSON only: no prose, no markdown fences, no extra fields. \
Coordinates are normalized to the region of interest the user names: (0, 0) is \
its top-left corner and (1, 1) its bottom-right corner. Report exactly what you \
see and never invent coordinates outside the image.";

/// System prompt of the verification role.
const VERIFY_SYSTEM_PROMPT: &str = "\
You are a desktop verification model. You compare a before and an after screen \
observation of one action and decide whether the expected effect happened. You \
answer with strict JSON only: no prose, no markdown fences, no extra fields. Be \
conservative: answer `uncertain` when the images cannot decide, and never claim \
an effect you cannot see.";

/// A [`GroundingModel`] backed by one Phoenix [`Provider`].
///
/// The provider is called once per role through [`Provider::complete`] with the
/// configured [`ModelConfig`]; the adapter adds the prompt and the strict
/// parsing, nothing else. Both roles use the same configuration, so a caller
/// that wants different models for grounding and verification builds two
/// adapters.
///
/// `model_config.supports_vision` decides whether observation frames are
/// attached as image content; without it the prompt only describes the frame.
#[derive(Debug)]
pub struct ProviderGroundingModel<P> {
    provider: P,
    model_config: ModelConfig,
}

impl<P> ProviderGroundingModel<P>
where
    P: Provider,
{
    /// Create the adapter from a provider and the model configuration sent
    /// with every call.
    #[must_use]
    pub fn new(provider: P, model_config: ModelConfig) -> Self {
        Self {
            provider,
            model_config,
        }
    }

    /// Ask the provider once and return its bounded text answer.
    ///
    /// Only text content blocks are collected; an answer with no text, or one
    /// longer than [`MAX_RESPONSE_BYTES`], is refused before parsing.
    ///
    /// # Errors
    ///
    /// Returns the mapped [`ProviderError`] when the call fails, and
    /// [`ModelError::InvalidResponse`] when the answer is empty or oversized.
    async fn answer(&self, system: &str, messages: &[Message]) -> Result<String, ModelError> {
        let (message, _usage) = self
            .provider
            .complete(&self.model_config, system, messages, &[])
            .await
            .map_err(|error| map_provider_error(&error))?;
        let text = message
            .content
            .iter()
            .filter_map(|block| block.as_text())
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            return Err(ModelError::InvalidResponse(
                "the provider returned no text answer".into(),
            ));
        }
        if text.len() > MAX_RESPONSE_BYTES {
            return Err(ModelError::InvalidResponse(format!(
                "the provider answer is {} bytes; the limit is {MAX_RESPONSE_BYTES}",
                text.len()
            )));
        }
        Ok(text)
    }
}

#[async_trait]
impl<P> GroundingModel for ProviderGroundingModel<P>
where
    P: Provider,
{
    async fn ground(
        &self,
        request: &GroundRequest,
        frame: Option<&[u8]>,
    ) -> Result<Vec<GroundingCandidate>, ModelError> {
        let messages = ground_messages(
            request,
            frame,
            self.model_config.supports_vision == Some(true),
        )?;
        let answer = self.answer(GROUND_SYSTEM_PROMPT, &messages).await?;
        parse_ground_answer(&answer)
    }

    async fn verify(&self, check: &Check) -> Result<Verdict, ModelError> {
        let messages = verify_messages(check, self.model_config.supports_vision == Some(true))?;
        let answer = self.answer(VERIFY_SYSTEM_PROMPT, &messages).await?;
        parse_verify_answer(&answer)
    }
}

/// Build the single user message of a locating request.
///
/// This is the whole wire format of [`GroundingModel::ground`], kept in one
/// place:
///
/// - The text carries the query and the region of interest. Coordinates must be
///   normalized to the region of interest, because the service maps the answer
///   back from that crop and the frame itself is the crop.
/// - The observation frame is attached as one image block only when a frame
///   exists and `supports_vision` is true. Its MIME type is sniffed from the
///   encoded bytes; the raw bytes are never written into the text.
/// - The query is refused, not truncated, when it exceeds
///   [`MAX_PROMPT_FIELD_BYTES`].
///
/// # Errors
///
/// Returns [`ModelError::Config`] for an over-long query or a frame whose
/// encoding is not a recognized image.
fn ground_messages(
    request: &GroundRequest,
    frame: Option<&[u8]>,
    supports_vision: bool,
) -> Result<Vec<Message>, ModelError> {
    check_prompt_field("query", &request.query)?;
    let roi = request.roi;
    let frame_note = match frame {
        Some(_) if supports_vision => {
            "The observation screenshot is attached as an image; it covers exactly the region of interest."
        }
        Some(_) => {
            "An observation screenshot exists but this model cannot accept images; locate from the text alone."
        }
        None => "No observation screenshot is available; locate from the text alone.",
    };
    let text = format!(
        "Locate the target in the observation.\n\
         Query: {query}\n\
         Region of interest in virtual-desktop pixels: x {x}, y {y}, width {width}, height {height}.\n\
         {frame_note}\n\
         Normalize every coordinate to the region of interest: (0, 0) is its top-left corner and (1, 1) its bottom-right corner.\n\
         Answer with a JSON array only, with at most {MAX_GROUNDING_CANDIDATES} objects and no other fields, for example:\n\
         [{{\"point\": {{\"x\": 0.5, \"y\": 0.5}}, \"bounds\": {{\"x\": 0.0, \"y\": 0.0, \"width\": 0.1, \"height\": 0.1}}, \"confidence\": 0.9}}]\n\
         `bounds` may be null. Every number must be finite and inside 0..=1. Return [] when the target is not visible.",
        query = request.query,
        x = roi.x,
        y = roi.y,
        width = roi.width,
        height = roi.height,
    );
    let mut message = Message::user().with_text(text);
    if let Some(frame) = frame.filter(|_| supports_vision) {
        message = message.with_image(
            base64::prelude::BASE64_STANDARD.encode(frame),
            frame_mime_type(frame)?,
        );
    }
    Ok(vec![message])
}

/// Build the single user message of a verification request.
///
/// The text describes the expected effect, the optional stop condition, the
/// optional region of interest and both observation identities; frame bytes
/// are never written into the text. When the frames exist and `supports_vision`
/// is true, the before capture is attached first and the after capture second,
/// in the order the text describes.
///
/// # Errors
///
/// Returns [`ModelError::Config`] for an over-long effect or stop condition, or
/// a frame whose encoding is not a recognized image.
fn verify_messages(check: &Check, supports_vision: bool) -> Result<Vec<Message>, ModelError> {
    check_prompt_field("expected effect", &check.expected_effect)?;
    if let Some(stop_condition) = check.stop_condition.as_deref() {
        check_prompt_field("stop condition", stop_condition)?;
    }
    let roi = check.roi.map_or_else(
        || "the full observation".to_string(),
        |roi| {
            format!(
                "x {}, y {}, width {}, height {}",
                roi.x, roi.y, roi.width, roi.height
            )
        },
    );
    let stop_condition = check.stop_condition.as_deref().unwrap_or("none");
    let before = &check.before;
    let after = &check.after;
    let before_note = frame_note(before.frame.as_deref(), supports_vision);
    let after_note = frame_note(after.frame.as_deref(), supports_vision);
    let text = format!(
        "An action was performed on the desktop. Decide from the before and after observations whether its expected effect happened.\n\
         Expected effect: {effect}\n\
         Stop condition: {stop_condition}\n\
         Region of interest in virtual-desktop pixels: {roi}\n\
         Before observation: id {before_id}, bounds x {before_x}, y {before_y}, width {before_width}, height {before_height}; {before_note}.\n\
         After observation: id {after_id}, bounds x {after_x}, y {after_y}, width {after_width}, height {after_height}; {after_note}.\n\
         Answer with strict JSON only and no prose, exactly one of:\n\
         {{\"verdict\": \"passed\"}}\n\
         {{\"verdict\": \"failed\", \"reason\": \"...\"}}\n\
         {{\"verdict\": \"uncertain\", \"reason\": \"...\"}}\n\
         Use `passed` only when the effect is clearly visible, `failed` when it is clearly absent, and `uncertain` when the evidence cannot decide. A failed or uncertain verdict must carry a non-empty reason.",
        effect = check.expected_effect,
        before_id = before.id.0,
        before_x = before.bounds.x,
        before_y = before.bounds.y,
        before_width = before.bounds.width,
        before_height = before.bounds.height,
        after_id = after.id.0,
        after_x = after.bounds.x,
        after_y = after.bounds.y,
        after_width = after.bounds.width,
        after_height = after.bounds.height,
    );
    let mut message = Message::user().with_text(text);
    if supports_vision {
        for frame in [before.frame.as_deref(), after.frame.as_deref()]
            .into_iter()
            .flatten()
        {
            message = message.with_image(
                base64::prelude::BASE64_STANDARD.encode(frame),
                frame_mime_type(frame)?,
            );
        }
    }
    Ok(vec![message])
}

/// One line describing whether an observation frame is attached.
fn frame_note(frame: Option<&[u8]>, supports_vision: bool) -> &'static str {
    match frame {
        Some(_) if supports_vision => "the screenshot is attached as an image",
        Some(_) => "a screenshot exists but this model cannot accept images",
        None => "no screenshot is available",
    }
}

/// Refuse a prompt field that is too long, rather than truncating it.
fn check_prompt_field(name: &str, value: &str) -> Result<(), ModelError> {
    if value.len() > MAX_PROMPT_FIELD_BYTES {
        return Err(ModelError::Config(format!(
            "the {name} is {} bytes; the prompt field limit is {MAX_PROMPT_FIELD_BYTES}",
            value.len()
        )));
    }
    Ok(())
}

/// MIME type of an encoded observation frame, from its image signature.
///
/// Capture currently encodes BMP, but the signature is what is trusted: PNG,
/// JPEG, GIF and BMP are recognized, and unknown bytes are refused instead of
/// being mislabeled as an image.
fn frame_mime_type(frame: &[u8]) -> Result<&'static str, ModelError> {
    if frame.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Ok("image/png");
    }
    if frame.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok("image/jpeg");
    }
    if frame.starts_with(b"GIF87a") || frame.starts_with(b"GIF89a") {
        return Ok("image/gif");
    }
    if frame.starts_with(b"BM") {
        return Ok("image/bmp");
    }
    Err(ModelError::Config(
        "the observation frame is not a recognized image encoding".into(),
    ))
}

/// One candidate exactly as the provider reported it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCandidate {
    point: WirePoint,
    bounds: Option<WireRect>,
    confidence: f64,
}

/// A normalized point as the provider reported it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePoint {
    x: f64,
    y: f64,
}

/// A normalized rectangle as the provider reported it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl From<WireCandidate> for GroundingCandidate {
    fn from(candidate: WireCandidate) -> Self {
        Self {
            point: NormPoint {
                x: candidate.point.x,
                y: candidate.point.y,
            },
            bounds: candidate.bounds.map(|bounds| NormRect {
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
            }),
            confidence: candidate.confidence,
        }
    }
}

/// Parse one locating answer into validated candidates.
///
/// The answer must be a bare JSON array: no prose, no code fence, no unknown
/// fields. At most [`MAX_GROUNDING_CANDIDATES`] entries are accepted, and each
/// candidate must pass [`GroundingCandidate::validate`] exactly as reported - a
/// non-finite or out-of-range number is refused, never clamped. An empty array
/// is a valid "nothing matched" answer; the service decides whether it is
/// usable.
///
/// # Errors
///
/// Returns [`ModelError::InvalidResponse`] for non-JSON, unknown fields, too
/// many candidates or a candidate that fails validation.
fn parse_ground_answer(answer: &str) -> Result<Vec<GroundingCandidate>, ModelError> {
    let reported: Vec<WireCandidate> = serde_json::from_str(answer).map_err(|error| {
        ModelError::InvalidResponse(format!(
            "the grounding answer is not a strict JSON candidate array: {error}"
        ))
    })?;
    if reported.len() > MAX_GROUNDING_CANDIDATES {
        return Err(ModelError::InvalidResponse(format!(
            "the grounding answer has {} candidates; the limit is {MAX_GROUNDING_CANDIDATES}",
            reported.len()
        )));
    }
    reported
        .into_iter()
        .map(|reported| {
            let candidate = GroundingCandidate::from(reported);
            candidate.validate().map_err(|error| {
                ModelError::InvalidResponse(format!(
                    "the grounding answer has an invalid candidate: {error}"
                ))
            })?;
            Ok(candidate)
        })
        .collect()
}

/// The verdict token a provider reported.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireVerdictKind {
    Passed,
    Failed,
    Uncertain,
}

/// One verification answer exactly as the provider reported it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireVerdict {
    verdict: WireVerdictKind,
    reason: Option<String>,
}

/// Parse one verification answer into a verdict.
///
/// Only the three verdict tokens are accepted, in a strict JSON object with no
/// unknown fields; `failed` and `uncertain` must carry a non-empty reason. A
/// reason on `passed` is ignored because [`Verdict::Passed`] carries none.
/// `uncertain` is returned unchanged - never downgraded to `failed` or upgraded
/// to `passed` - and an unparseable answer is [`ModelError::InvalidResponse`],
/// never a guessed verdict.
///
/// # Errors
///
/// Returns [`ModelError::InvalidResponse`] for non-JSON, an unknown verdict,
/// unknown fields or a missing/blank required reason.
fn parse_verify_answer(answer: &str) -> Result<Verdict, ModelError> {
    let reported: WireVerdict = serde_json::from_str(answer).map_err(|error| {
        ModelError::InvalidResponse(format!(
            "the verification answer is not strict JSON with a `verdict` field: {error}"
        ))
    })?;
    match reported.verdict {
        WireVerdictKind::Passed => Ok(Verdict::Passed),
        WireVerdictKind::Failed => Ok(Verdict::Failed {
            reason: required_reason(reported.reason, "failed")?,
        }),
        WireVerdictKind::Uncertain => Ok(Verdict::Uncertain {
            reason: required_reason(reported.reason, "uncertain")?,
        }),
    }
}

/// Require a non-empty reason for a verdict that must carry one.
fn required_reason(reason: Option<String>, verdict: &str) -> Result<String, ModelError> {
    match reason {
        Some(reason) if !reason.trim().is_empty() => Ok(reason),
        _ => Err(ModelError::InvalidResponse(format!(
            "a `{verdict}` verdict must carry a non-empty reason"
        ))),
    }
}

/// Map one provider failure onto the grounding lane's typed model error.
///
/// The mapping is by cause, not by retry convenience:
///
/// - [`ModelError::Config`]: the provider is not configured, credentials were
///   refused, or the request itself is invalid for the model
///   (`NotConfigured`, `Authentication`, `InvalidValue`, `NotImplemented`,
///   `ContextLengthExceeded`).
/// - [`ModelError::Unavailable`]: the endpoint could not serve the request
///   (`NetworkError`, `RateLimitExceeded`, `ServerError`, `RequestFailed`,
///   `EndpointNotFound`, `CreditsExhausted`).
/// - [`ModelError::InvalidResponse`]: the provider answered with something the
///   adapter cannot collect or use (`ExecutionError`, `UsageError`,
///   `Refusal`).
///
/// The provider's own (already redacted) message is preserved.
fn map_provider_error(error: &ProviderError) -> ModelError {
    let details = error.to_string();
    match error {
        ProviderError::NotConfigured
        | ProviderError::Authentication(_)
        | ProviderError::InvalidValue(_)
        | ProviderError::NotImplemented(_)
        | ProviderError::ContextLengthExceeded(_) => ModelError::Config(details),
        ProviderError::NetworkError(_)
        | ProviderError::RateLimitExceeded { .. }
        | ProviderError::ServerError(_)
        | ProviderError::RequestFailed(_)
        | ProviderError::EndpointNotFound(_)
        | ProviderError::CreditsExhausted { .. } => ModelError::Unavailable(details),
        ProviderError::ExecutionError(_)
        | ProviderError::UsageError(_)
        | ProviderError::Refusal { .. } => ModelError::InvalidResponse(details),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use async_trait::async_trait;
    use base64::Engine as _;
    use phoenix_desktop_types::{
        Check, GroundRequest, ModelError, NormPoint, Observation, ObservationId, Rect, Verdict,
    };
    use phoenix_provider_contracts::base::{MessageStream, Provider};
    use phoenix_provider_contracts::conversation::message::{Message, MessageContentBlock};
    use phoenix_provider_contracts::conversation::token_usage::{ProviderUsage, Usage};
    use phoenix_provider_contracts::errors::ProviderError;
    use phoenix_provider_contracts::model::ModelConfig;
    use rmcp::model::Tool;

    use super::{
        ProviderGroundingModel, MAX_GROUNDING_CANDIDATES, MAX_PROMPT_FIELD_BYTES,
        MAX_RESPONSE_BYTES,
    };
    use crate::model::{GroundingModel, NormRect};

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One recorded provider call.
    #[derive(Clone, Debug, Default)]
    struct RecordedCall {
        system: String,
        messages: Vec<Message>,
    }

    /// A provider that answers from a script and records every call.
    #[derive(Clone, Default)]
    struct ScriptedProvider {
        answers: Arc<Mutex<VecDeque<Result<String, ProviderError>>>>,
        calls: Arc<Mutex<Vec<RecordedCall>>>,
        count: Arc<AtomicUsize>,
    }

    impl ScriptedProvider {
        fn answering(self, answer: Result<&str, ProviderError>) -> Self {
            lock(&self.answers).push_back(answer.map(str::to_string));
            self
        }

        fn calls(&self) -> usize {
            self.count.load(Ordering::SeqCst)
        }

        fn last_call(&self) -> Result<RecordedCall, Box<dyn std::error::Error>> {
            lock(&self.calls)
                .last()
                .cloned()
                .ok_or_else(|| "the provider was not called".into())
        }
    }

    #[async_trait]
    impl Provider for ScriptedProvider {
        fn get_name(&self) -> &'static str {
            "scripted"
        }

        async fn stream(
            &self,
            _model_config: &ModelConfig,
            _system: &str,
            _messages: &[Message],
            _tools: &[Tool],
        ) -> Result<MessageStream, ProviderError> {
            Err(ProviderError::NotImplemented(
                "the scripted provider answers through complete".into(),
            ))
        }

        async fn complete(
            &self,
            _model_config: &ModelConfig,
            system: &str,
            messages: &[Message],
            _tools: &[Tool],
        ) -> Result<(Message, ProviderUsage), ProviderError> {
            self.count.fetch_add(1, Ordering::SeqCst);
            lock(&self.calls).push(RecordedCall {
                system: system.to_string(),
                messages: messages.to_vec(),
            });
            let answer = lock(&self.answers)
                .pop_front()
                .unwrap_or(Err(ProviderError::NotConfigured));
            answer.map(|text| {
                (
                    Message::assistant().with_text(text),
                    ProviderUsage::new("scripted".to_string(), Usage::default()),
                )
            })
        }
    }

    fn model_config(supports_vision: bool) -> ModelConfig {
        ModelConfig::new("scripted-model").with_vision_support(supports_vision)
    }

    fn model(
        provider: ScriptedProvider,
        supports_vision: bool,
    ) -> ProviderGroundingModel<ScriptedProvider> {
        ProviderGroundingModel::new(provider, model_config(supports_vision))
    }

    fn request() -> GroundRequest {
        GroundRequest {
            query: "the submit button".into(),
            roi: Rect {
                x: 10,
                y: 20,
                width: 400,
                height: 200,
            },
        }
    }

    fn observation(id: u64, frame: Option<Vec<u8>>) -> Observation {
        Observation {
            id: ObservationId(id),
            at_ms: 0,
            monitors: Vec::new(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            frame,
            pointer: None,
            active_window: None,
        }
    }

    fn check() -> Check {
        Check {
            expected_effect: "the dialog closes".into(),
            stop_condition: Some("no dialog is visible".into()),
            before: observation(1, Some(frame())),
            after: observation(2, Some(frame())),
            roi: Some(Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            }),
        }
    }

    /// Smallest bytes with a real PNG signature; the adapter only sniffs it.
    fn frame() -> Vec<u8> {
        vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00]
    }

    #[tokio::test]
    async fn a_valid_ground_answer_parses_into_candidates() -> Result<(), Box<dyn std::error::Error>>
    {
        let provider = ScriptedProvider::default().answering(Ok(
            r#"[{"point":{"x":0.25,"y":0.75},"bounds":{"x":0.1,"y":0.2,"width":0.3,"height":0.4},"confidence":0.8},
                {"point":{"x":0.5,"y":0.5},"bounds":null,"confidence":0.5}]"#,
        ));
        let candidates = model(provider.clone(), false)
            .ground(&request(), None)
            .await?;

        assert_eq!(candidates.len(), 2);
        let first = candidates.first().ok_or("the first candidate is missing")?;
        assert_eq!(first.point, NormPoint { x: 0.25, y: 0.75 });
        assert_eq!(
            first.bounds,
            Some(NormRect {
                x: 0.1,
                y: 0.2,
                width: 0.3,
                height: 0.4,
            })
        );
        assert!((first.confidence - 0.8).abs() < f64::EPSILON);
        assert_eq!(
            candidates.get(1).and_then(|candidate| candidate.bounds),
            None
        );
        assert_eq!(provider.calls(), 1, "the provider is called exactly once");
        Ok(())
    }

    #[tokio::test]
    async fn an_empty_ground_answer_is_allowed() -> Result<(), Box<dyn std::error::Error>> {
        let provider = ScriptedProvider::default().answering(Ok("[]"));
        let candidates = model(provider, false).ground(&request(), None).await?;
        assert_eq!(candidates, Vec::new(), "an empty answer is allowed");
        Ok(())
    }

    #[tokio::test]
    async fn malformed_ground_answers_are_typed_errors() -> Result<(), Box<dyn std::error::Error>> {
        let too_many = format!(
            "[{}]",
            (0..=MAX_GROUNDING_CANDIDATES)
                .map(|_| r#"{"point":{"x":0.5,"y":0.5},"confidence":0.5}"#)
                .collect::<Vec<_>>()
                .join(",")
        );
        let cases = [
            ("not json".to_string(), "plain text"),
            (
                r#"{"point":{"x":0.5,"y":0.5},"confidence":0.5}"#.to_string(),
                "an object instead of an array",
            ),
            (
                r#"[{"point":{"x":0.5,"y":0.5},"confidence":0.5,"extra":1}]"#.to_string(),
                "an unknown field",
            ),
            (
                r#"[{"point":{"x":0.5,"y":0.5},"confidence":"high"}]"#.to_string(),
                "a non-numeric confidence",
            ),
            (
                r#"[{"point":{"x":0.5,"y":0.5},"confidence":0.5}] trailing"#.to_string(),
                "trailing text",
            ),
            (too_many, "too many candidates"),
        ];
        for (answer, case) in cases {
            let provider = ScriptedProvider::default().answering(Ok(&answer));
            let result = model(provider, false).ground(&request(), None).await;
            assert!(
                matches!(result, Err(ModelError::InvalidResponse(_))),
                "case `{case}` was not refused: {result:?}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn out_of_range_candidates_are_refused_not_clamped(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            r#"[{"point":{"x":1.5,"y":0.5},"confidence":0.5}]"#,
            r#"[{"point":{"x":0.5,"y":-0.5},"confidence":0.5}]"#,
            r#"[{"point":{"x":0.5,"y":0.5},"bounds":{"x":0.5,"y":0.5,"width":0.75,"height":0.5},"confidence":0.5}]"#,
            r#"[{"point":{"x":0.5,"y":0.5},"confidence":1.5}]"#,
            r#"[{"point":{"x":1e999,"y":0.5},"confidence":0.5}]"#,
            r#"[{"point":{"x":0.5,"y":0.5},"confidence":-1e999}]"#,
        ];
        for answer in cases {
            let provider = ScriptedProvider::default().answering(Ok(answer));
            let result = model(provider, false).ground(&request(), None).await;
            assert!(
                matches!(result, Err(ModelError::InvalidResponse(_))),
                "`{answer}` was not refused: {result:?}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_frame_is_attached_only_when_the_model_supports_images(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let frame = frame();
        let encoded = base64::prelude::BASE64_STANDARD.encode(&frame);

        let vision_provider = ScriptedProvider::default().answering(Ok("[]"));
        model(vision_provider.clone(), true)
            .ground(&request(), Some(&frame))
            .await?;
        let call = vision_provider.last_call()?;
        assert!(
            call.system.contains("grounding model"),
            "the locating role must use its own system prompt: {}",
            call.system
        );
        let message = call
            .messages
            .first()
            .ok_or("the prompt must carry one message")?;
        assert!(
            matches!(message.content.first(), Some(MessageContentBlock::Text(_))),
            "the text must come first: {:?}",
            message.content
        );
        match message.content.get(1) {
            Some(MessageContentBlock::Image(image)) => {
                assert_eq!(image.mime_type, "image/png");
                assert_eq!(image.data, encoded);
            }
            other => return Err(format!("expected an attached image, got {other:?}").into()),
        }
        let text = message.as_concat_text();
        assert!(
            !text.contains(&encoded),
            "the raw frame must never be embedded in the text"
        );

        let text_only_provider = ScriptedProvider::default().answering(Ok("[]"));
        model(text_only_provider.clone(), false)
            .ground(&request(), Some(&frame))
            .await?;
        let call = text_only_provider.last_call()?;
        let message = call
            .messages
            .first()
            .ok_or("the prompt must carry one message")?;
        assert!(message
            .content
            .iter()
            .all(|block| matches!(block, MessageContentBlock::Text(_))));
        assert!(message.as_concat_text().contains("cannot accept images"));

        let no_frame_provider = ScriptedProvider::default().answering(Ok("[]"));
        model(no_frame_provider.clone(), true)
            .ground(&request(), None)
            .await?;
        let call = no_frame_provider.last_call()?;
        let message = call
            .messages
            .first()
            .ok_or("the prompt must carry one message")?;
        assert!(message
            .content
            .iter()
            .all(|block| matches!(block, MessageContentBlock::Text(_))));
        assert!(message
            .as_concat_text()
            .contains("No observation screenshot"));
        Ok(())
    }

    #[tokio::test]
    async fn an_unrecognized_frame_encoding_is_a_config_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let provider = ScriptedProvider::default().answering(Ok("[]"));
        let result = model(provider.clone(), true)
            .ground(&request(), Some(b"not an image"))
            .await;
        assert!(
            matches!(result, Err(ModelError::Config(_))),
            "expected a config error, got {result:?}"
        );
        assert_eq!(provider.calls(), 0, "the provider must not be called");
        Ok(())
    }

    #[tokio::test]
    async fn an_oversized_query_is_refused_without_calling_the_provider(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let oversized = GroundRequest {
            query: "q".repeat(MAX_PROMPT_FIELD_BYTES + 1),
            roi: request().roi,
        };
        let provider = ScriptedProvider::default().answering(Ok("[]"));
        let result = model(provider.clone(), false)
            .ground(&oversized, None)
            .await;
        assert!(
            matches!(result, Err(ModelError::Config(_))),
            "expected a config error, got {result:?}"
        );
        assert_eq!(provider.calls(), 0, "the provider must not be called");
        Ok(())
    }

    #[tokio::test]
    async fn an_oversized_answer_is_refused_before_parsing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let oversized = format!("[]{}", " ".repeat(MAX_RESPONSE_BYTES));
        let provider = ScriptedProvider::default().answering(Ok(&oversized));
        let result = model(provider, false).ground(&request(), None).await;
        assert!(
            matches!(result, Err(ModelError::InvalidResponse(_))),
            "expected an invalid response, got {result:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn verify_verdicts_parse_and_uncertain_keeps_its_reason(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            (r#"{"verdict":"passed"}"#, Verdict::Passed),
            (
                r#"{"verdict":"failed","reason":"the dialog is still open"}"#,
                Verdict::Failed {
                    reason: "the dialog is still open".into(),
                },
            ),
            (
                r#"{"verdict":"uncertain","reason":"the frame is blurry"}"#,
                Verdict::Uncertain {
                    reason: "the frame is blurry".into(),
                },
            ),
        ];
        for (answer, expected) in cases {
            let provider = ScriptedProvider::default().answering(Ok(answer));
            let verdict = model(provider, false).verify(&check()).await?;
            assert_eq!(
                verdict, expected,
                "`{answer}` did not parse to {expected:?}"
            );
        }

        let provider = ScriptedProvider::default().answering(Ok(
            r#"{"verdict":"uncertain","reason":"the frame is blurry"}"#,
        ));
        let verdict = model(provider, false).verify(&check()).await?;
        assert!(
            matches!(&verdict, Verdict::Uncertain { reason } if reason == "the frame is blurry"),
            "uncertain must keep its reason and never be downgraded: {verdict:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn malformed_verify_answers_are_typed_errors() -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            ("maybe", "plain text"),
            (r#"{"verdict":"unsure"}"#, "an unknown verdict"),
            (r#"{"verdict":"failed"}"#, "failed without a reason"),
            (r#"{"verdict":"uncertain"}"#, "uncertain without a reason"),
            (
                r#"{"verdict":"uncertain","reason":"   "}"#,
                "a blank reason",
            ),
            (r#"{"verdict":"passed","extra":true}"#, "an unknown field"),
        ];
        for (answer, case) in cases {
            let provider = ScriptedProvider::default().answering(Ok(answer));
            let result = model(provider, false).verify(&check()).await;
            assert!(
                matches!(result, Err(ModelError::InvalidResponse(_))),
                "case `{case}` was not refused: {result:?}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_verify_prompt_describes_the_effect_without_raw_frame_bytes(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let provider = ScriptedProvider::default().answering(Ok(r#"{"verdict":"passed"}"#));
        model(provider.clone(), true).verify(&check()).await?;
        let call = provider.last_call()?;
        let message = call
            .messages
            .first()
            .ok_or("the prompt must carry one message")?;
        let text = message.as_concat_text();
        assert!(text.contains("the dialog closes"));
        assert!(text.contains("no dialog is visible"));
        assert!(text.contains("x 0, y 0, width 800, height 600"));
        let encoded = base64::prelude::BASE64_STANDARD.encode(frame());
        assert!(
            !text.contains(&encoded),
            "the raw frame must never be embedded in the text"
        );
        let images = message
            .content
            .iter()
            .filter(|block| matches!(block, MessageContentBlock::Image(_)))
            .count();
        assert_eq!(images, 2, "the before and after captures are attached");
        Ok(())
    }

    #[tokio::test]
    async fn provider_errors_map_to_typed_model_errors() -> Result<(), Box<dyn std::error::Error>> {
        let unavailable = ScriptedProvider::default()
            .answering(Err(ProviderError::NetworkError("offline".into())));
        let result = model(unavailable, false).ground(&request(), None).await;
        assert!(
            matches!(&result, Err(ModelError::Unavailable(details)) if details.contains("offline")),
            "expected unavailable, got {result:?}"
        );

        let misconfigured = ScriptedProvider::default()
            .answering(Err(ProviderError::Authentication("bad key".into())));
        let result = model(misconfigured, false).ground(&request(), None).await;
        assert!(
            matches!(&result, Err(ModelError::Config(details)) if details.contains("bad key")),
            "expected config, got {result:?}"
        );

        let broken_answer = ScriptedProvider::default()
            .answering(Err(ProviderError::ExecutionError("bad stream".into())));
        let result = model(broken_answer, false).verify(&check()).await;
        assert!(
            matches!(&result, Err(ModelError::InvalidResponse(details)) if details.contains("bad stream")),
            "expected invalid response, got {result:?}"
        );
        Ok(())
    }
}
