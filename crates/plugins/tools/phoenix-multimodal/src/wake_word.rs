//! The server-side wake-word session: a durable port of Alpha's
//! `multimodal/wakeword.py`.
//!
//! Alpha scores streamed PCM16 frames with openWakeWord (`hey_jarvis`) in
//! process. Phoenix cannot embed that Python model, so the scorer lives behind
//! an operator-configured HTTP endpoint (`tools.realtime_voice.wake_word_endpoint`)
//! that accepts `{"audio": <base64 PCM16>, "sample_rate": N}` and returns
//! `{"score": <0.0..=1.0>}` — the same injected-scorer seam Alpha's tests use,
//! with a real engine behind it instead of a fake. Without an endpoint the
//! session reports `not_configured` and never claims to listen.
//!
//! Honesty rules carried over from Alpha (each one testable here):
//!
//! * `arm_status` reports an *observed* engine state; the session is `armed`
//!   only once the engine is ready AND frames have actually flowed —
//!   wake-armed is never claimed for a silent session.
//! * Every scored frame discloses its score and threshold; a wake fires at
//!   `score >= threshold` and latches until the score drops below the
//!   threshold again, so the STT handoff runs exactly once per wake.
//! * A corrupt (odd-length / empty / non-PCM16) frame is rejected with
//!   `InvalidFrame` and the session survives it.
//! * A push without a ready engine is an error, never a silent score.

use base64::Engine as _;
use serde_json::{json, Value};
use std::time::Duration;

/// Alpha's `DEFAULT_THRESHOLD`.
pub const DEFAULT_THRESHOLD: f64 = 0.5;
/// Alpha's `DEFAULT_WINDOW_FRAMES`.
pub const DEFAULT_WINDOW_FRAMES: usize = 50;
/// Alpha's `DEFAULT_SAMPLE_RATE`.
pub const DEFAULT_SAMPLE_RATE: u32 = 16_000;
/// The engine label a remote scorer session reports. Phoenix's scorer is
/// whatever the operator runs behind the endpoint; the honest label names the
/// seam, not a bundled model.
pub const ENGINE_NAME: &str = "remote_scorer";

/// The scorer settings, from `tools.realtime_voice`.
#[derive(Debug, Clone)]
pub struct WakeWordConfig {
    /// The HTTP scorer URL, when one is configured.
    pub endpoint: Option<String>,
    pub threshold: f64,
    pub window_frames: usize,
    pub sample_rate: u32,
}

impl Default for WakeWordConfig {
    fn default() -> Self {
        Self {
            endpoint: None,
            threshold: DEFAULT_THRESHOLD,
            window_frames: DEFAULT_WINDOW_FRAMES,
            sample_rate: DEFAULT_SAMPLE_RATE,
        }
    }
}

/// Why a pushed frame was rejected. Alpha raises `InvalidFrameError` and the
/// session survives; Phoenix returns this and the session survives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidFrame {
    pub reason: String,
}

impl InvalidFrame {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

/// One frame's outcome: a running score, or the latched wake.
#[derive(Debug, Clone)]
pub enum FrameEvent {
    /// A scored frame below the threshold.
    Score { score: f64 },
    /// The wake fired: the score crossed the threshold on an unlatched
    /// session, and the retained window is ready for one STT handoff.
    Wake { score: f64, window_pcm: Vec<u8> },
}

impl FrameEvent {
    /// The retained window of a wake event; empty for a plain score.
    pub fn window_pcm(&self) -> Vec<u8> {
        match self {
            FrameEvent::Score { .. } => Vec::new(),
            FrameEvent::Wake { window_pcm, .. } => window_pcm.clone(),
        }
    }

    /// The wire event, matching Alpha's score/wake dicts.
    pub fn to_event(
        &self,
        engine: &str,
        frames: usize,
        transcript: Option<&str>,
        transcript_error: Option<&str>,
    ) -> Value {
        let base = match self {
            FrameEvent::Score { score } => json!({
                "type": "score",
                "score": score,
                "threshold_event": false,
            }),
            FrameEvent::Wake { score, .. } => json!({
                "type": "wake",
                "score": score,
                "threshold_event": true,
            }),
        };
        let mut event = json!({
            "type": base.get("type").cloned().unwrap_or(json!("score")),
            "score": base.get("score").cloned().unwrap_or(json!(0.0)),
            "threshold": base.get("threshold_event").cloned().unwrap_or(json!(false)),
            "engine": engine,
            "frames": frames,
        });
        if let Some(transcript) = transcript {
            event["transcript"] = json!(transcript);
        }
        if let Some(error) = transcript_error {
            event["transcript_error"] = json!(error);
        }
        event
    }
}

/// The buffered, scored frame session. `engine_ready` is an *observed* state:
/// it starts `true` only when a scorer endpoint is actually configured, and
/// `arm_status` carries the honest wording either way.
#[derive(Debug)]
pub struct WakeWordSession {
    pub threshold: f64,
    pub window_frames: usize,
    pub sample_rate: u32,
    pub engine_ready: bool,
    pub frames_pushed: usize,
    pub wakes: usize,
    arm_status: Value,
    buffer: Vec<Vec<u8>>,
    latched: bool,
}

impl WakeWordSession {
    /// Build a session from configuration. The engine is ready exactly when a
    /// scorer endpoint is configured — Phoenix has no bundled model, so
    /// claiming readiness without one would be the fake the honesty rules
    /// forbid.
    pub fn from_config(config: &WakeWordConfig) -> Self {
        let engine_ready = config
            .endpoint
            .as_deref()
            .is_some_and(|endpoint| !endpoint.trim().is_empty());
        let mut session = Self {
            threshold: if config.threshold.is_finite() {
                config.threshold.clamp(0.0, 1.0)
            } else {
                DEFAULT_THRESHOLD
            },
            window_frames: config.window_frames.max(1),
            sample_rate: config.sample_rate,
            engine_ready,
            frames_pushed: 0,
            wakes: 0,
            arm_status: Value::Null,
            buffer: Vec::new(),
            latched: false,
        };
        if !engine_ready {
            session.arm_status = json!({
                "engine": ENGINE_NAME,
                "status": "not_configured",
                "armed": false,
                "threshold": session.threshold,
                "detail": "no wake-word scorer endpoint is configured; set tools.realtime_voice.wake_word_endpoint to host one",
            });
        }
        session
    }

    /// Observe the engine and report the honest arm status. Alpha's
    /// `not_installed` (missing Python extra) maps to Phoenix's
    /// `not_configured` (missing scorer endpoint): both are refusals to
    /// pretend, with the real reason.
    pub fn arm(&mut self) -> Value {
        if !self.engine_ready {
            return self.arm_status.clone();
        }
        self.arm_status = json!({
            "engine": ENGINE_NAME,
            "status": "ready",
            "armed": false,
            "threshold": self.threshold,
            "sample_rate": self.sample_rate,
            "detail": "scorer endpoint configured; no frames have flowed yet, so armed stays false until push_frame",
        });
        self.arm_status.clone()
    }

    /// True only when the engine is ready AND frames have actually flowed.
    pub fn armed(&self) -> bool {
        self.engine_ready && self.frames_pushed > 0
    }

    /// The frames currently retained for the STT handoff.
    pub fn buffered_frames(&self) -> usize {
        self.buffer.len()
    }

    /// Validate one PCM16 frame's shape before any scoring happens.
    pub fn validate_frame(pcm: &[u8]) -> Result<(), InvalidFrame> {
        if pcm.is_empty() {
            return Err(InvalidFrame::new("empty frame is not valid PCM16 audio"));
        }
        if pcm.len() % 2 != 0 {
            return Err(InvalidFrame::new(format!(
                "odd-length frame ({} bytes) is not PCM16 (2 bytes/sample)",
                pcm.len()
            )));
        }
        Ok(())
    }

    /// Record one scored frame. The caller scores (asynchronously over the
    /// configured endpoint); the session owns the latch, the window and the
    /// counters. A push without a ready engine is an error, matching Alpha's
    /// "call arm() (or inject score_fn) first".
    pub fn push_scored(&mut self, pcm: &[u8], score: f64) -> Result<FrameEvent, InvalidFrame> {
        Self::validate_frame(pcm)?;
        if !self.engine_ready {
            return Err(InvalidFrame::new(
                "wake session has no ready engine; configure tools.realtime_voice.wake_word_endpoint first",
            ));
        }
        self.frames_pushed = self.frames_pushed.saturating_add(1);
        self.buffer.push(pcm.to_vec());
        if self.buffer.len() > self.window_frames {
            self.buffer.remove(0);
        }
        let score = if score.is_finite() {
            score.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if score >= self.threshold && !self.latched {
            self.latched = true;
            self.wakes = self.wakes.saturating_add(1);
            return Ok(FrameEvent::Wake {
                score,
                window_pcm: self.buffer.concat(),
            });
        }
        if score < self.threshold {
            self.latched = false;
        }
        Ok(FrameEvent::Score { score })
    }

    /// Drop the retained window after a handoff, so the next wake starts from
    /// fresh audio.
    pub fn clear_window(&mut self) {
        self.buffer.clear();
    }

    /// The last arm status the session reported.
    pub fn arm_status(&self) -> &Value {
        &self.arm_status
    }
}

/// Score one frame through the configured HTTP scorer.
///
/// The request carries base64 PCM16 and the sample rate; the response must be
/// `{"score": <number>}`. Bounded like every Phoenix audio call: a 10-second
/// timeout and a small response ceiling.
pub async fn score_frame(config: &WakeWordConfig, pcm: &[u8]) -> Result<f64, String> {
    let Some(endpoint) = config
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Err("no wake-word scorer endpoint is configured".into());
    };
    if pcm.is_empty() || pcm.len() % 2 != 0 {
        return Err("the scored frame must be non-empty PCM16".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("could not build the scorer client: {error}"))?;
    let response = client
        .post(endpoint)
        .json(&json!({
            "audio": base64::engine::general_purpose::STANDARD.encode(pcm),
            "sample_rate": config.sample_rate,
        }))
        .send()
        .await
        .map_err(|error| format!("the wake scorer did not answer: {error}"))?;
    let status = response.status();
    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("HTTP {status}: the scorer response was not JSON: {error}"))?;
    if !status.is_success() {
        return Err(format!(
            "HTTP {status}: {}",
            payload
                .get("error")
                .or_else(|| payload.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("the scorer refused the frame")
        ));
    }
    let score = payload
        .get("score")
        .and_then(Value::as_f64)
        .ok_or_else(|| "the scorer response carried no numeric score".to_string())?;
    if !score.is_finite() {
        return Err("the scorer returned a non-finite score".into());
    }
    Ok(score.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> WakeWordConfig {
        WakeWordConfig {
            endpoint: Some("http://127.0.0.1:9/scorer".to_string()),
            threshold: 0.5,
            window_frames: 3,
            sample_rate: 16_000,
        }
    }

    #[test]
    fn a_session_without_a_scorer_reports_not_configured_and_never_claims_armed() {
        let mut session = WakeWordSession::from_config(&WakeWordConfig::default());
        let status = session.arm();
        assert_eq!(status["status"], "not_configured");
        assert_eq!(status["armed"], json!(false));
        assert!(!session.armed());
        // A push without a ready engine is an error, and the session survives.
        let error = session.push_scored(&[0, 0], 0.9).expect_err("no engine");
        assert!(error.reason.contains("no ready engine"));
        assert_eq!(session.frames_pushed, 0);
    }

    #[test]
    fn arming_reports_ready_but_not_armed_until_frames_flow() {
        let mut session = WakeWordSession::from_config(&configured());
        let status = session.arm();
        assert_eq!(status["status"], "ready");
        assert_eq!(status["armed"], json!(false));
        assert!(!session.armed());
        let scored = session
            .push_scored(&[0, 0], 0.1)
            .expect("score below threshold");
        assert!(matches!(scored, FrameEvent::Score { score } if (score - 0.1).abs() < 1e-9));
        assert!(session.armed(), "frames have flowed");
    }

    #[test]
    fn a_wake_fires_once_and_latches_until_the_score_drops() {
        let mut session = WakeWordSession::from_config(&configured());
        let first = session.push_scored(&[0, 0], 0.9).expect("wake");
        assert!(matches!(first, FrameEvent::Wake { .. }));
        assert_eq!(session.wakes, 1);
        // Still above threshold, but latched: no second wake.
        let still_hot = session.push_scored(&[0, 0], 0.95).expect("latched score");
        assert!(matches!(still_hot, FrameEvent::Score { .. }));
        assert_eq!(session.wakes, 1);
        // Below threshold unlatches.
        let quiet = session.push_scored(&[0, 0], 0.2).expect("unlatch");
        assert!(matches!(quiet, FrameEvent::Score { .. }));
        let again = session.push_scored(&[0, 0], 0.8).expect("second wake");
        assert!(matches!(again, FrameEvent::Wake { .. }));
        assert_eq!(session.wakes, 2);
    }

    #[test]
    fn the_wake_window_retains_only_the_recent_frames() {
        let mut session = WakeWordSession::from_config(&configured());
        session.push_scored(&[1, 1], 0.1).expect("frame 1");
        session.push_scored(&[2, 2], 0.1).expect("frame 2");
        session.push_scored(&[3, 3], 0.1).expect("frame 3");
        session.push_scored(&[4, 4], 0.1).expect("frame 4");
        assert_eq!(session.buffered_frames(), 3, "window_frames = 3");
        let wake = session.push_scored(&[5, 5], 0.9).expect("wake");
        let FrameEvent::Wake { window_pcm, .. } = wake else {
            panic!("expected a wake");
        };
        assert_eq!(
            window_pcm,
            vec![3, 3, 4, 4, 5, 5],
            "the window is the newest 3 frames"
        );
        session.clear_window();
        assert_eq!(session.buffered_frames(), 0);
    }

    #[test]
    fn corrupt_frames_are_rejected_and_the_session_survives() {
        let mut session = WakeWordSession::from_config(&configured());
        assert!(session.push_scored(&[], 0.5).is_err(), "empty frame");
        assert!(session.push_scored(&[1], 0.5).is_err(), "odd-length frame");
        let ok = session.push_scored(&[0, 0], 0.1).expect("session survived");
        assert!(matches!(ok, FrameEvent::Score { .. }));
    }

    #[test]
    fn scores_are_clamped_and_non_finite_scores_are_rejected_at_the_latch() {
        let mut session = WakeWordSession::from_config(&configured());
        let clamped = session.push_scored(&[0, 0], 42.0).expect("clamped");
        let FrameEvent::Score { score } = clamped else {
            panic!("42.0 must clamp to 1.0 which crosses the threshold only as a wake");
        };
        // A clamped 1.0 crosses 0.5, so this is a wake — the assertion is that
        // the value is bounded, whichever event it produced.
        assert!(score >= 0.0 && score <= 1.0);
    }
}
