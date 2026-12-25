use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use ratatui::layout::Rect;
use serde::Serialize;
use serde_json::Value;

static VISUAL_DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);
static VISUAL_DEBUG_OVERLAY: AtomicBool = AtomicBool::new(false);

const MAX_FRAMES: usize = 100;

static FRAME_BUFFER: OnceLock<Mutex<FrameBuffer>> = OnceLock::new();

fn get_frame_buffer() -> &'static Mutex<FrameBuffer> {
    FRAME_BUFFER.get_or_init(|| Mutex::new(FrameBuffer::new()))
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameCapture {
    pub frame_id: u64,
    pub timestamp: std::time::SystemTime,
    pub terminal_size: (u16, u16),
    pub layout: LayoutCapture,
    pub state: StateSnapshot,
    pub anomalies: Vec<String>,
    pub rendered_text: RenderedText,
    pub image_regions: Vec<ImageRegionCapture>,
    pub render_timing: Option<RenderTimingCapture>,
    pub info_widgets: Option<InfoWidgetCapture>,
    pub render_order: Vec<String>,
    pub mermaid: Option<Value>,
    pub side_panel: Option<Value>,
    pub markdown: Option<Value>,
    pub theme: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LayoutCapture {
    pub use_packed: bool,
    pub estimated_content_height: usize,
    pub messages_area: Option<RectCapture>,
    pub diagram_area: Option<RectCapture>,
    pub status_area: Option<RectCapture>,
    pub queued_area: Option<RectCapture>,
    pub input_area: Option<RectCapture>,
    pub input_lines_raw: usize,
    pub input_lines_wrapped: usize,
    pub margins: Option<MarginsCapture>,
    pub widget_placements: Vec<WidgetPlacementCapture>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct RectCapture {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MarginsCapture {
    pub left_widths: Vec<u16>,
    pub right_widths: Vec<u16>,
    pub centered: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WidgetPlacementCapture {
    pub kind: String,
    pub side: String,
    pub rect: RectCapture,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RenderTimingCapture {
    #[serde(rename = "prepare_ms")]
    pub prepare: f32,
    #[serde(rename = "draw_ms")]
    pub draw: f32,
    #[serde(rename = "total_ms")]
    pub total: f32,
    #[serde(rename = "messages_ms")]
    pub messages: Option<f32>,
    #[serde(rename = "widgets_ms")]
    pub widgets: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct InfoWidgetSummary {
    pub context_total_chars: Option<usize>,
    pub context_limit: Option<usize>,
    pub queue_mode: Option<bool>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub session_count: Option<usize>,
    pub client_count: Option<usize>,
    pub memory_total: Option<usize>,
    pub memory_project: Option<usize>,
    pub memory_global: Option<usize>,
    pub memory_activity: Option<bool>,
    pub swarm_session_count: Option<usize>,
    pub swarm_member_count: Option<usize>,
    pub swarm_subagent_status: Option<String>,
    pub background_running: Option<usize>,
    pub background_tasks: Option<usize>,
    pub usage_available: Option<bool>,
    pub usage_provider: Option<String>,
    pub tokens_per_second: Option<f32>,
    pub auth_method: Option<String>,
    pub upstream_provider: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct InfoWidgetCapture {
    pub summary: InfoWidgetSummary,
    pub placements: Vec<WidgetPlacementCapture>,
}

impl From<Rect> for RectCapture {
    fn from(r: Rect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DiagramStateSnapshot {
    #[serde(rename = "diagram_mode")]
    pub mode: Option<String>,
    #[serde(rename = "diagram_focus")]
    pub focus: bool,
    #[serde(rename = "diagram_index")]
    pub index: usize,
    #[serde(rename = "diagram_count")]
    pub count: usize,
    #[serde(rename = "diagram_scroll_x")]
    pub scroll_x: i32,
    #[serde(rename = "diagram_scroll_y")]
    pub scroll_y: i32,
    #[serde(rename = "diagram_pane_ratio")]
    pub pane_ratio: u8,
    #[serde(rename = "diagram_pane_enabled")]
    pub pane_enabled: bool,
    #[serde(rename = "diagram_pane_position")]
    pub pane_position: Option<String>,
    #[serde(rename = "diagram_zoom")]
    pub zoom: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StateSnapshot {
    pub is_processing: bool,
    pub input_len: usize,
    pub input_preview: String,
    pub cursor_pos: usize,
    pub scroll_offset: usize,
    pub queued_count: usize,
    pub message_count: usize,
    pub streaming_text_len: usize,
    pub has_suggestions: bool,
    pub status: String,
    #[serde(flatten)]
    pub diagram: DiagramStateSnapshot,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RenderedText {
    pub status_line: String,
    pub input_area: String,
    pub input_hint: Option<String>,
    pub queued_messages: Vec<String>,
    pub recent_messages: Vec<MessageCapture>,
    pub streaming_text_preview: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImageRegionCapture {
    pub hash: String,
    pub abs_line_idx: usize,
    pub height: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MessageCapture {
    pub role: String,
    pub content_preview: String,
    pub content_len: usize,
}

struct FrameBuffer {
    frames: VecDeque<FrameCapture>,
    next_frame_id: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct VisualDebugMemoryProfile {
    pub enabled: bool,
    pub overlay_enabled: bool,
    pub frames_in_buffer: usize,
    pub max_frames: usize,
    pub total_frames_captured: u64,
    pub anomalous_frames_in_buffer: usize,
    pub frame_json_estimate_bytes: usize,
}

impl FrameBuffer {
    fn new() -> Self {
        Self {
            frames: VecDeque::with_capacity(MAX_FRAMES),
            next_frame_id: 0,
        }
    }

    fn push(&mut self, mut frame: FrameCapture) {
        frame.frame_id = self.next_frame_id;
        self.next_frame_id += 1;

        if self.frames.len() >= MAX_FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    fn recent(&self, count: usize) -> Vec<&FrameCapture> {
        self.frames.iter().rev().take(count).collect()
    }

    fn frames_with_anomalies(&self) -> Vec<&FrameCapture> {
        self.frames
            .iter()
            .filter(|f| !f.anomalies.is_empty())
            .collect()
    }
}

pub fn enable() {
    VISUAL_DEBUG_ENABLED.store(true, Ordering::SeqCst);
    tracing::info!("Visual debugging enabled");
}

pub fn disable() {
    VISUAL_DEBUG_ENABLED.store(false, Ordering::SeqCst);
}

pub fn set_overlay(enabled: bool) {
    VISUAL_DEBUG_OVERLAY.store(enabled, Ordering::SeqCst);
}

pub fn overlay_enabled() -> bool {
    VISUAL_DEBUG_OVERLAY.load(Ordering::SeqCst)
}

pub fn is_enabled() -> bool {
    VISUAL_DEBUG_ENABLED.load(Ordering::SeqCst)
}

pub fn record_frame(frame: FrameCapture) {
    if !is_enabled() {
        return;
    }

    let mut buffer = get_frame_buffer()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if let Some(last) = buffer.frames.back() {
        let dominated = frame.state == last.state
            && frame.rendered_text == last.rendered_text
            && frame.layout == last.layout
            && frame.info_widgets == last.info_widgets
            && frame.side_panel == last.side_panel
            && frame.anomalies.is_empty();
        if dominated {
            return;
        }
    }

    buffer.push(frame);
}

fn debug_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("phoenix")
        .join("visual-debug.txt")
}

/// Dump captured frames to the visual debug text file.
///
/// # Errors
/// Returns an I/O error if creating parent directories, creating the dump file,
/// or writing frame records fails.
pub fn dump_to_file() -> std::io::Result<PathBuf> {
    let path = debug_path();

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let buffer = get_frame_buffer()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut file = File::create(&path)?;

    writeln!(file, "=== PHOENIX VISUAL DEBUG DUMP ===")?;
    writeln!(file, "Generated: {:?}", std::time::SystemTime::now())?;
    writeln!(file, "Total frames captured: {}", buffer.next_frame_id)?;
    writeln!(file, "Frames in buffer: {}", buffer.frames.len())?;
    writeln!(file)?;

    let anomaly_frames = buffer.frames_with_anomalies();
    if !anomaly_frames.is_empty() {
        writeln!(
            file,
            "=== FRAMES WITH ANOMALIES ({}) ===",
            anomaly_frames.len()
        )?;
        for frame in anomaly_frames {
            write_frame(&mut file, frame)?;
        }
        writeln!(file)?;
    }

    writeln!(file, "=== RECENT FRAMES (last 20) ===")?;
    for frame in buffer.recent(20) {
        write_frame(&mut file, frame)?;
    }

    Ok(path)
}

#[must_use]
pub fn latest_frame() -> Option<FrameCapture> {
    let buffer = get_frame_buffer().lock().ok()?;
    buffer.frames.back().cloned()
}

#[must_use]
pub fn latest_frame_json() -> Option<String> {
    let frame = latest_frame()?;
    serde_json::to_string_pretty(&frame).ok()
}

#[must_use]
pub fn latest_frame_json_normalized() -> Option<String> {
    let frame = latest_frame()?;
    let normalized = normalize_frame(&frame);
    serde_json::to_string_pretty(&normalized).ok()
}

fn estimate_json_bytes<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

pub fn debug_memory_profile() -> VisualDebugMemoryProfile {
    let Ok(buffer) = get_frame_buffer().lock() else {
        return VisualDebugMemoryProfile {
            enabled: is_enabled(),
            overlay_enabled: overlay_enabled(),
            max_frames: MAX_FRAMES,
            ..VisualDebugMemoryProfile::default()
        };
    };

    VisualDebugMemoryProfile {
        enabled: is_enabled(),
        overlay_enabled: overlay_enabled(),
        frames_in_buffer: buffer.frames.len(),
        max_frames: MAX_FRAMES,
        total_frames_captured: buffer.next_frame_id,
        anomalous_frames_in_buffer: buffer
            .frames
            .iter()
            .filter(|f| !f.anomalies.is_empty())
            .count(),
        frame_json_estimate_bytes: buffer.frames.iter().map(estimate_json_bytes).sum(),
    }
}

#[must_use]
pub fn normalize_frame(frame: &FrameCapture) -> Value {
    let json = serde_json::to_value(frame).unwrap_or(Value::Null);
    normalize_json_value(json)
}

fn normalize_json_value(value: Value) -> Value {
    use serde_json::Value;

    match value {
        Value::String(s) => Value::String(normalize_string(&s)),
        Value::Array(arr) => Value::Array(arr.into_iter().map(normalize_json_value).collect()),
        Value::Object(map) => {
            let mut new_map = serde_json::Map::new();
            for (k, v) in map {
                if k == "timestamp" || k == "created_at" || k == "updated_at" {
                    new_map.insert(k, Value::String("<TIMESTAMP>".to_string()));
                } else if k == "frame_id" {
                    new_map.insert(k, v);
                } else {
                    new_map.insert(k, normalize_json_value(v));
                }
            }
            Value::Object(new_map)
        }
        other => other,
    }
}

fn normalize_string(s: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;

    fn compile_regex(pattern: &str) -> Option<Regex> {
        match Regex::new(pattern) {
            Ok(regex) => Some(regex),
            Err(err) => {
                tracing::warn!(
                    "visual_debug: failed to compile normalization regex: {}",
                    err
                );
                None
            }
        }
    }

    static UUID_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static SESSION_ID_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static TIMESTAMP_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static ISO_DATE_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static DURATION_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static PATH_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static ELAPSED_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static TOKENS_RE: OnceLock<Option<Regex>> = OnceLock::new();

    let Some(uuid_re) = UUID_RE
        .get_or_init(|| {
            compile_regex(
                r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}",
            )
        })
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(session_id_re) = SESSION_ID_RE
        .get_or_init(|| compile_regex(r"session_[0-9a-zA-Z_]+"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(timestamp_re) = TIMESTAMP_RE
        .get_or_init(|| compile_regex(r"\d{10,13}"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(iso_date_re) = ISO_DATE_RE
        .get_or_init(|| compile_regex(r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(duration_re) = DURATION_RE
        .get_or_init(|| compile_regex(r"\d+(\.\d+)?s"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(path_re) = PATH_RE
        .get_or_init(|| compile_regex(r"/(?:home|Users)/[^/\s]+"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(elapsed_re) = ELAPSED_RE
        .get_or_init(|| compile_regex(r"\d+m?\d*s"))
        .as_ref()
    else {
        return s.to_string();
    };
    let Some(tokens_re) = TOKENS_RE
        .get_or_init(|| compile_regex(r"\d+[kK]? tokens?"))
        .as_ref()
    else {
        return s.to_string();
    };

    let mut result = s.to_string();

    result = uuid_re.replace_all(&result, "<UUID>").to_string();
    result = session_id_re
        .replace_all(&result, "<SESSION_ID>")
        .to_string();
    result = iso_date_re.replace_all(&result, "<ISO_DATE>").to_string();
    result = elapsed_re.replace_all(&result, "<ELAPSED>").to_string();
    result = tokens_re.replace_all(&result, "<TOKENS>").to_string();
    result = duration_re.replace_all(&result, "<DURATION>").to_string();
    result = path_re.replace_all(&result, "<HOME>").to_string();

    if result.len() < 20 {
        result = timestamp_re.replace_all(&result, "<TIMESTAMP>").to_string();
    }

    result
}

#[must_use]
pub fn frames_equal_normalized(a: &FrameCapture, b: &FrameCapture) -> bool {
    let norm_a = normalize_frame(a);
    let norm_b = normalize_frame(b);
    norm_a == norm_b
}

fn write_frame(file: &mut File, frame: &FrameCapture) -> std::io::Result<()> {
    write_frame_state_and_layout(file, frame)?;
    write_frame_rendered(file, frame)?;
    write_frame_extras(file, frame)?;
    writeln!(file)?;
    Ok(())
}

fn write_frame_state_and_layout(file: &mut File, frame: &FrameCapture) -> std::io::Result<()> {
    writeln!(file, "--- Frame {} ---", frame.frame_id)?;
    writeln!(file, "Time: {:?}", frame.timestamp)?;
    writeln!(
        file,
        "Terminal: {}x{}",
        frame.terminal_size.0, frame.terminal_size.1
    )?;

    writeln!(file, "State:")?;
    writeln!(file, "  is_processing: {}", frame.state.is_processing)?;
    writeln!(file, "  input_len: {}", frame.state.input_len)?;
    writeln!(file, "  input_preview: {:?}", frame.state.input_preview)?;
    writeln!(file, "  cursor_pos: {}", frame.state.cursor_pos)?;
    writeln!(file, "  scroll_offset: {}", frame.state.scroll_offset)?;
    writeln!(file, "  queued_count: {}", frame.state.queued_count)?;
    writeln!(file, "  message_count: {}", frame.state.message_count)?;
    writeln!(
        file,
        "  streaming_text_len: {}",
        frame.state.streaming_text_len
    )?;
    writeln!(file, "  has_suggestions: {}", frame.state.has_suggestions)?;
    writeln!(file, "  status: {}", frame.state.status)?;

    writeln!(file, "Layout:")?;
    writeln!(file, "  use_packed: {}", frame.layout.use_packed)?;
    writeln!(
        file,
        "  estimated_content_height: {}",
        frame.layout.estimated_content_height
    )?;
    for (name, area) in [
        ("messages_area", frame.layout.messages_area),
        ("status_area", frame.layout.status_area),
        ("queued_area", frame.layout.queued_area),
        ("input_area", frame.layout.input_area),
    ] {
        if let Some(r) = area {
            writeln!(
                file,
                "  {name}: ({}, {}) {}x{}",
                r.x, r.y, r.width, r.height
            )?;
        }
    }
    writeln!(
        file,
        "  input_lines: {} raw, {} wrapped",
        frame.layout.input_lines_raw, frame.layout.input_lines_wrapped
    )?;
    if let Some(margins) = &frame.layout.margins {
        writeln!(
            file,
            "  margins: centered={} left_rows={} right_rows={}",
            margins.centered,
            margins.left_widths.len(),
            margins.right_widths.len()
        )?;
    }
    if !frame.layout.widget_placements.is_empty() {
        writeln!(file, "  widget_placements:")?;
        for placement in &frame.layout.widget_placements {
            let r = placement.rect;
            writeln!(
                file,
                "    {} ({}) at ({}, {}) {}x{}",
                placement.kind, placement.side, r.x, r.y, r.width, r.height
            )?;
        }
    }
    Ok(())
}

fn write_frame_rendered(file: &mut File, frame: &FrameCapture) -> std::io::Result<()> {
    writeln!(file, "Rendered:")?;
    writeln!(file, "  status_line: {:?}", frame.rendered_text.status_line)?;
    if let Some(hint) = &frame.rendered_text.input_hint {
        writeln!(file, "  input_hint: {hint:?}")?;
    }
    writeln!(file, "  input_area: {:?}", frame.rendered_text.input_area)?;
    if !frame.rendered_text.queued_messages.is_empty() {
        writeln!(file, "  queued_messages:")?;
        for (i, msg) in frame.rendered_text.queued_messages.iter().enumerate() {
            writeln!(file, "    [{i}]: {msg:?}")?;
        }
    }
    if !frame.rendered_text.recent_messages.is_empty() {
        writeln!(file, "  recent_messages:")?;
        for msg in &frame.rendered_text.recent_messages {
            writeln!(
                file,
                "    [{}] ({} chars): {:?}",
                msg.role, msg.content_len, msg.content_preview
            )?;
        }
    }
    if !frame.rendered_text.streaming_text_preview.is_empty() {
        writeln!(
            file,
            "  streaming_text: {:?}",
            frame.rendered_text.streaming_text_preview
        )?;
    }
    if !frame.image_regions.is_empty() {
        writeln!(file, "  image_regions:")?;
        for region in &frame.image_regions {
            writeln!(
                file,
                "    {} @{} (h={})",
                region.hash, region.abs_line_idx, region.height
            )?;
        }
    }
    Ok(())
}

fn write_frame_extras(file: &mut File, frame: &FrameCapture) -> std::io::Result<()> {
    if let Some(timing) = &frame.render_timing {
        writeln!(
            file,
            "Timing: prepare={:.2}ms draw={:.2}ms total={:.2}ms messages={:?} widgets={:?}",
            timing.prepare, timing.draw, timing.total, timing.messages, timing.widgets
        )?;
    }

    if let Some(info) = &frame.info_widgets {
        writeln!(file, "InfoWidgets:")?;
        writeln!(
            file,
            "  context_chars: {:?}, model: {:?}",
            info.summary.context_total_chars, info.summary.model
        )?;
        writeln!(
            file,
            "  session_count: {:?}, client_count: {:?}, swarm_members: {:?}",
            info.summary.session_count, info.summary.client_count, info.summary.swarm_member_count
        )?;
    }

    if !frame.render_order.is_empty() {
        writeln!(file, "Render order:")?;
        for step in &frame.render_order {
            writeln!(file, "  - {step}")?;
        }
    }

    if let Some(mermaid) = &frame.mermaid {
        writeln!(file, "Mermaid: {mermaid}")?;
    }
    if let Some(side_panel) = &frame.side_panel {
        writeln!(file, "Side panel: {side_panel}")?;
    }
    if let Some(markdown) = &frame.markdown {
        writeln!(file, "Markdown: {markdown}")?;
    }
    if let Some(theme) = &frame.theme {
        writeln!(file, "Theme: {theme}")?;
    }

    if !frame.anomalies.is_empty() {
        writeln!(file, "ANOMALIES:")?;
        for anomaly in &frame.anomalies {
            writeln!(file, "  ⚠ {anomaly}")?;
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct FrameCaptureBuilder {
    pub layout: LayoutCapture,
    pub state: StateSnapshot,
    pub rendered_text: RenderedText,
    pub image_regions: Vec<ImageRegionCapture>,
    pub anomalies: Vec<String>,
    pub render_timing: Option<RenderTimingCapture>,
    pub info_widgets: Option<InfoWidgetCapture>,
    pub render_order: Vec<String>,
    pub mermaid: Option<Value>,
    pub side_panel: Option<Value>,
    pub markdown: Option<Value>,
    pub theme: Option<Value>,
    terminal_size: (u16, u16),
}

impl FrameCaptureBuilder {
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            terminal_size: (width, height),
            ..Default::default()
        }
    }

    pub fn anomaly(&mut self, msg: impl Into<String>) {
        self.anomalies.push(msg.into());
    }

    pub fn check(&mut self, condition: bool, msg: impl Into<String>) {
        if !condition {
            self.anomalies.push(msg.into());
        }
    }

    #[must_use]
    pub fn build(self) -> FrameCapture {
        FrameCapture {
            frame_id: 0,
            timestamp: std::time::SystemTime::now(),
            terminal_size: self.terminal_size,
            layout: self.layout,
            state: self.state,
            anomalies: self.anomalies,
            rendered_text: self.rendered_text,
            image_regions: self.image_regions,
            render_timing: self.render_timing,
            info_widgets: self.info_widgets,
            render_order: self.render_order,
            mermaid: self.mermaid,
            side_panel: self.side_panel,
            markdown: self.markdown,
            theme: self.theme,
        }
    }
}

pub fn check_shift_enter_anomaly(
    builder: &mut FrameCaptureBuilder,
    is_processing: bool,
    input_text: &str,
    hint_shown: bool,
) {
    let should_show = is_processing && !input_text.is_empty();

    if hint_shown != should_show {
        builder.anomaly(format!(
            "alternate-send hint mismatch: shown={}, should_show={} (is_processing={}, input_len={})",
            hint_shown,
            should_show,
            is_processing,
            input_text.len()
        ));
    }

    if input_text.to_lowercase().contains("shift") && input_text.to_lowercase().contains("enter") {
        builder.anomaly(format!(
            "INPUT CONTAINS 'shift'+'enter' - possible hint leak: {input_text:?}"
        ));
    }
}
