//! Session bounds: what one observation may carry and how long a session lives.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::ComputerUseSettings;

/// The largest request the plugin writes to the child's stdin.
pub const MAX_REQUEST_BYTES: usize = 128 * 1024;
/// Per-node byte budget used to size the bounded response envelope.
pub const TREE_NODE_BUDGET_BYTES: usize = 2 * 1024;
/// Room for protocol fields around the tree and screenshot in one response.
pub const RESPONSE_OVERHEAD_BYTES: usize = 64 * 1024;
/// Two spaces of indentation per accessibility-tree level.
pub const TREE_INDENT_PER_LEVEL: usize = 2;

/// The bounds one session applies to observations and requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub max_screenshot_bytes: usize,
    pub max_tree_nodes: usize,
    pub max_tree_depth: usize,
    pub per_action_deadline: Duration,
    pub session_idle_timeout: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_screenshot_bytes: crate::DEFAULT_MAX_SCREENSHOT_BYTES,
            max_tree_nodes: crate::DEFAULT_MAX_TREE_NODES,
            max_tree_depth: crate::DEFAULT_MAX_TREE_DEPTH,
            per_action_deadline: Duration::from_millis(crate::DEFAULT_PER_ACTION_DEADLINE_MS),
            session_idle_timeout: Some(Duration::from_secs(crate::DEFAULT_SESSION_IDLE_TIMEOUT_S)),
        }
    }
}

impl Limits {
    #[must_use]
    pub fn from_settings(settings: &ComputerUseSettings) -> Self {
        Self {
            max_screenshot_bytes: settings.max_screenshot_bytes,
            max_tree_nodes: settings.max_tree_nodes,
            max_tree_depth: settings.max_tree_depth,
            per_action_deadline: Duration::from_millis(settings.per_action_deadline_ms),
            session_idle_timeout: (settings.session_idle_timeout_s > 0)
                .then(|| Duration::from_secs(settings.session_idle_timeout_s)),
        }
    }

    /// The largest single response line read from the driver: the screenshot
    /// bound (base64 expands by 4/3), the tree node budget, and protocol room.
    #[must_use]
    pub fn max_response_bytes(&self) -> usize {
        self.max_screenshot_bytes
            .saturating_mul(4)
            .div_ceil(3)
            .saturating_add(self.max_tree_nodes.saturating_mul(TREE_NODE_BUDGET_BYTES))
            .saturating_add(RESPONSE_OVERHEAD_BYTES)
    }

    /// The deadline in milliseconds, for error messages.
    #[must_use]
    pub fn deadline_ms(&self) -> u64 {
        u64::try_from(self.per_action_deadline.as_millis()).unwrap_or(u64::MAX)
    }
}

/// A text field that records whether a bound cut it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedText {
    pub text: String,
    pub truncated: bool,
    /// Element lines kept.
    pub nodes: usize,
    /// Deepest element level seen before bounding.
    pub max_depth: usize,
}

impl BoundedText {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            truncated: false,
            nodes: 0,
            max_depth: 0,
        }
    }
}

/// A screenshot kept as base64 with its measured sizes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screenshot {
    pub png_base64: String,
    /// Base64 characters received.
    pub encoded_bytes: usize,
    /// Decoded PNG bytes, estimated from the base64 length.
    pub decoded_bytes: usize,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub capture_source: Option<String>,
}

/// Whether a tree line is an element line: `[index] Role ...`.
fn is_tree_node(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with('[') && trimmed.contains(']')
}

/// The element level of one tree line: two spaces of indentation per level.
fn line_depth(line: &str) -> usize {
    let spaces = line.len().saturating_sub(line.trim_start().len());
    // Integer division by the fixed indent; a shift keeps it exact and avoids
    // a runtime division.
    spaces >> 1
}

/// Bound an accessibility tree by node count and depth, marking truncation.
#[must_use]
pub fn bound_tree(tree: &str, max_nodes: usize, max_depth: usize) -> BoundedText {
    let mut kept: Vec<&str> = Vec::new();
    let mut nodes = 0usize;
    let mut dropped = 0usize;
    let mut depth_seen = 0usize;
    for line in tree.lines() {
        let depth = line_depth(line);
        let is_node = is_tree_node(line);
        if is_node {
            depth_seen = depth_seen.max(depth);
        }
        let over_nodes = is_node && nodes >= max_nodes;
        let over_depth = is_node && depth >= max_depth;
        if over_nodes || over_depth {
            if is_node {
                dropped = dropped.saturating_add(1);
            }
            continue;
        }
        if is_node {
            nodes = nodes.saturating_add(1);
        }
        kept.push(line);
    }
    let mut text = kept.join("\n");
    if !kept.is_empty() && tree.ends_with('\n') {
        text.push('\n');
    }
    let truncated = dropped > 0;
    if truncated {
        let marker = format!(
            "\n[tree truncated: {dropped} nodes omitted (limits: {max_nodes} nodes, depth {max_depth})]\n"
        );
        text = format!("{text}{marker}");
    }
    BoundedText {
        text,
        truncated,
        nodes,
        max_depth: depth_seen,
    }
}

/// The decoded byte count of standard base64, without decoding it.
fn decoded_base64_bytes(encoded: &str) -> usize {
    let padding = encoded
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'=')
        .count();
    encoded
        .len()
        .div_euclid(4)
        .saturating_mul(3)
        .saturating_sub(padding)
}

/// Keep a screenshot only when its decoded size fits the bound.
///
/// A PNG cut at an arbitrary byte is not a valid image, so an oversized
/// screenshot is omitted with a note instead of being truncated.
#[must_use]
pub fn bound_screenshot(
    data: Option<&str>,
    width: Option<u32>,
    height: Option<u32>,
    capture_source: Option<&str>,
    max_bytes: usize,
) -> (Option<Screenshot>, Option<String>) {
    let Some(data) = data.filter(|data| !data.is_empty()) else {
        return (None, None);
    };
    let decoded_bytes = decoded_base64_bytes(data);
    if decoded_bytes > max_bytes {
        return (
            None,
            Some(format!(
                "screenshot omitted: {decoded_bytes} bytes exceeds max_screenshot_bytes ({max_bytes})"
            )),
        );
    }
    (
        Some(Screenshot {
            png_base64: data.to_owned(),
            encoded_bytes: data.len(),
            decoded_bytes,
            width,
            height,
            capture_source: capture_source.map(str::to_owned),
        }),
        None,
    )
}

/// Element indices whose tree lines look like password or secure fields.
///
/// This is defense in depth: the driver refuses secure fields itself. The
/// matcher is deliberately conservative and errs towards marking a field.
#[must_use]
pub fn secure_elements(tree: &str) -> BTreeSet<u64> {
    let mut secure = BTreeSet::new();
    for line in tree.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('[') else {
            continue;
        };
        let Some((index, description)) = rest.split_once(']') else {
            continue;
        };
        let Ok(index) = index.trim().parse::<u64>() else {
            continue;
        };
        if looks_secure(description) {
            secure.insert(index);
        }
    }
    secure
}

fn looks_secure(description: &str) -> bool {
    let lower = description.to_ascii_lowercase();
    SECURE_MARKERS.iter().any(|marker| lower.contains(marker))
        || lower.split_whitespace().any(|token| token == "secure")
}

/// Substrings that identify a password or secure field in one tree line.
const SECURE_MARKERS: &[&str] = &[
    "passwordfield",
    "securetextfield",
    "axsecure",
    "password text",
    "ispassword",
    "protected=true",
    "value=<secure>",
    "value=\"<secure>\"",
];

/// The idle clock of one session.
#[derive(Debug, Clone)]
pub struct SessionClock {
    timeout: Option<Duration>,
    last_activity: Instant,
}

impl SessionClock {
    #[must_use]
    pub fn new(timeout: Option<Duration>, now: Instant) -> Self {
        Self {
            timeout,
            last_activity: now,
        }
    }

    #[must_use]
    pub fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    #[must_use]
    pub fn is_expired(&self, now: Instant) -> bool {
        self.timeout
            .is_some_and(|timeout| now.saturating_duration_since(self.last_activity) >= timeout)
    }

    pub fn record(&mut self, now: Instant) {
        self.last_activity = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_follow_the_settings() {
        let settings = ComputerUseSettings {
            max_screenshot_bytes: 2048,
            max_tree_nodes: 7,
            max_tree_depth: 3,
            per_action_deadline_ms: 250,
            session_idle_timeout_s: 0,
            ..ComputerUseSettings::default()
        };
        let limits = Limits::from_settings(&settings);
        assert_eq!(limits.max_screenshot_bytes, 2048);
        assert_eq!(limits.max_tree_nodes, 7);
        assert_eq!(limits.max_tree_depth, 3);
        assert_eq!(limits.per_action_deadline, Duration::from_millis(250));
        assert_eq!(limits.deadline_ms(), 250);
        assert_eq!(limits.session_idle_timeout, None, "zero disables expiry");
    }

    #[test]
    fn the_response_bound_covers_the_screenshot_and_the_tree() {
        let limits = Limits::default();
        assert!(limits.max_response_bytes() > limits.max_screenshot_bytes);
        assert!(limits.max_response_bytes() > limits.max_tree_nodes);
    }

    #[test]
    fn a_tree_over_the_node_limit_is_truncated_with_a_marker() {
        use std::fmt::Write as _;
        let mut tree = String::new();
        for index in 0..20 {
            writeln!(tree, "[{index}] Pane value=\"\"").unwrap();
        }
        let bounded = bound_tree(&tree, 5, 99);
        assert!(bounded.truncated);
        assert_eq!(bounded.nodes, 5);
        assert!(bounded.text.contains("tree truncated"));
        assert!(bounded.text.contains("[4] Pane"));
        assert!(!bounded.text.contains("[5] Pane"));
    }

    #[test]
    fn a_tree_over_the_depth_limit_drops_deeper_nodes_with_a_marker() {
        let tree = "[0] Window\n  [1] Pane\n    [2] Pane\n      [3] Button\n";
        let bounded = bound_tree(tree, 100, 3);
        assert!(bounded.truncated);
        assert!(bounded.text.contains("[2] Pane"));
        assert!(!bounded.text.contains("[3] Button"));
        assert_eq!(bounded.max_depth, 3);
    }

    #[test]
    fn a_tree_within_the_limits_is_returned_unchanged() {
        let tree = "[0] Window\n  [1] Pane\n";
        let bounded = bound_tree(tree, 100, 100);
        assert!(!bounded.truncated);
        assert_eq!(bounded.text, tree);
        assert_eq!(bounded.nodes, 2);
    }

    #[test]
    fn an_oversized_screenshot_is_omitted_with_a_note() {
        let data = "A".repeat(4000);
        let (shot, note) = bound_screenshot(Some(&data), Some(10), Some(10), Some("xcap"), 1024);
        assert!(shot.is_none());
        assert!(note.unwrap().contains("max_screenshot_bytes"));

        let (shot, note) = bound_screenshot(Some(&data), Some(10), Some(10), Some("xcap"), 4096);
        let shot = shot.unwrap();
        assert_eq!(shot.decoded_bytes, 3000);
        assert_eq!(shot.width, Some(10));
        assert!(note.is_none());

        assert_eq!(bound_screenshot(None, None, None, None, 10), (None, None));
    }

    #[test]
    fn secure_elements_marks_password_nodes_only() {
        let tree = "[0] Window \"Login\"\n  [1] Edit \"Password\" value=\"<secure>\"\n  [2] Edit \"Search\" value=\"\"\n  [3] Button \"Submit\"\n";
        let secure = secure_elements(tree);
        assert!(secure.contains(&1));
        assert!(!secure.contains(&2));
        assert!(!secure.contains(&3));
    }

    #[test]
    fn the_session_clock_expires_only_after_the_timeout() {
        let base = Instant::now();
        let mut clock = SessionClock::new(Some(Duration::from_secs(10)), base);
        assert!(!clock.is_expired(base + Duration::from_secs(9)));
        assert!(clock.is_expired(base + Duration::from_secs(10)));
        clock.record(base + Duration::from_secs(5));
        assert!(!clock.is_expired(base + Duration::from_secs(14)));
        assert!(clock.is_expired(base + Duration::from_secs(15)));
    }

    #[test]
    fn a_session_without_a_timeout_never_expires() {
        let base = Instant::now();
        let clock = SessionClock::new(None, base);
        assert!(!clock.is_expired(base + Duration::from_secs(1_000_000)));
    }
}
