//! Structural UI diagnostics computed from a semantic node tree.
//!
//! A diagnostic is a cheap, deterministic check that an agent can act on
//! without looking at pixels. Each check is gated by
//! [`DiagnosticCode`]s enabled in `[verification] diagnostic_codes`, so a
//! project can turn noisy checks off without changing code.

use egui::Rect;
use serde::{Deserialize, Serialize};
use ui_core::config::VerificationConfig;
use ui_design::tokens::{ColorTokens, Rgb, TokenSet};

use crate::harness::TreeNode;

/// Minimum contrast ratio between text and its background.
///
/// This is WCAG 2.1 AA for normal text. `[verification]` has no contrast
/// field yet, so the value lives here as a named constant rather than being
/// duplicated at call sites.
pub const CONTRAST_RATIO_MIN: f64 = 4.5;

/// Slack in logical pixels before a rectangle counts as overflowing.
const RECT_EPSILON: f32 = 0.5;

/// Roles that accept user input and therefore need a name, a visible rect
/// and no overlap with their peers.
///
/// Structural controls such as scroll bars and splitters are left out: they
/// are identified by role alone and intentionally overlay content.
const INTERACTIVE_ROLES: [&str; 32] = [
    "Button",
    "CheckBox",
    "ColorWell",
    "ComboBox",
    "DateInput",
    "DateTimeInput",
    "DefaultButton",
    "DisclosureTriangle",
    "EditableComboBox",
    "EmailInput",
    "Link",
    "ListBoxOption",
    "MenuItem",
    "MenuItemCheckBox",
    "MenuItemRadio",
    "MenuListOption",
    "MonthInput",
    "MultilineTextInput",
    "NumberInput",
    "PasswordInput",
    "PhoneNumberInput",
    "RadioButton",
    "SearchInput",
    "Slider",
    "SpinButton",
    "Switch",
    "Tab",
    "TextInput",
    "TimeInput",
    "TreeItem",
    "UrlInput",
    "WeekInput",
];

/// Roles that render text and therefore can be clipped by their parent.
const TEXT_ROLES: [&str; 13] = [
    "Blockquote",
    "Caption",
    "Code",
    "Definition",
    "Emphasis",
    "Heading",
    "Label",
    "ListMarker",
    "Mark",
    "Paragraph",
    "Strong",
    "Term",
    "TextRun",
];

/// One class of finding a diagnostic pass can report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode {
    /// Two interactive nodes occupy the same pixels.
    Overlap,
    /// A text node extends outside the rect of its parent.
    ClippedText,
    /// An interactive or text node has no area.
    ZeroSize,
    /// The same node id appears more than once.
    DuplicateId,
    /// An interactive node has no accessible name.
    UnnamedControl,
    /// A foreground/background token pair is below [`CONTRAST_RATIO_MIN`].
    Contrast,
    /// An interactive node lies outside the viewport.
    OffScreen,
}

impl DiagnosticCode {
    /// Every code, in reporting order.
    pub const ALL: [Self; 7] = [
        Self::Overlap,
        Self::ClippedText,
        Self::ZeroSize,
        Self::DuplicateId,
        Self::UnnamedControl,
        Self::Contrast,
        Self::OffScreen,
    ];

    /// The `snake_case` name used in `[verification] diagnostic_codes`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overlap => "overlap",
            Self::ClippedText => "clipped_text",
            Self::ZeroSize => "zero_size",
            Self::DuplicateId => "duplicate_id",
            Self::UnnamedControl => "unnamed_control",
            Self::Contrast => "contrast",
            Self::OffScreen => "off_screen",
        }
    }

    /// Parses a configured name; unknown names are ignored.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == name)
    }
}

/// One finding, tied to the node that caused it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Code that produced the finding.
    pub code: DiagnosticCode,
    /// Id of the offending node (or a palette pair id for contrast).
    pub node_id: String,
    /// Human-readable explanation.
    pub message: String,
    /// Rect of the offending node; [`Rect::ZERO`] for palette findings.
    pub rect: Rect,
}

/// Resolves the configured diagnostic names into codes.
///
/// Names that are not known are skipped, matching the permissive parsing of
/// the rest of the configuration.
#[must_use]
pub fn enabled_codes(config: &VerificationConfig) -> Vec<DiagnosticCode> {
    config
        .diagnostic_codes
        .iter()
        .filter_map(|name| DiagnosticCode::from_name(name))
        .collect()
}

/// Runs every enabled diagnostic over `tree`.
#[must_use]
pub fn diagnose(tree: &TreeNode, tokens: &TokenSet, enabled: &[DiagnosticCode]) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if enabled.contains(&DiagnosticCode::Overlap) {
        overlapping_controls(tree, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::ClippedText) {
        clipped_text(tree, None, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::ZeroSize) {
        zero_sized_nodes(tree, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::DuplicateId) {
        duplicate_ids(tree, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::UnnamedControl) {
        unnamed_controls(tree, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::Contrast) {
        low_contrast_tokens(&tokens.color, &mut diagnostics);
    }
    if enabled.contains(&DiagnosticCode::OffScreen) {
        off_screen_controls(tree, tree.rect, &mut diagnostics);
    }
    diagnostics
}

/// Appends one diagnostic.
fn report(
    diagnostics: &mut Vec<Diagnostic>,
    code: DiagnosticCode,
    node_id: &str,
    message: String,
    rect: Rect,
) {
    diagnostics.push(Diagnostic {
        code,
        node_id: node_id.to_owned(),
        message,
        rect,
    });
}

/// Whether `role` accepts user input.
fn is_interactive(role: &str) -> bool {
    INTERACTIVE_ROLES.contains(&role)
}

/// Whether `role` renders text.
fn is_text(role: &str) -> bool {
    TEXT_ROLES.contains(&role)
}

/// Whether a rect has a positive width and height.
fn has_area(rect: Rect) -> bool {
    rect.width() > 0.0 && rect.height() > 0.0
}

/// One interactive node plus the ids of its ancestors.
struct Control<'a> {
    node: &'a TreeNode,
    ancestors: Vec<&'a str>,
}

/// Collects interactive nodes in pre-order.
fn collect_controls<'a>(
    node: &'a TreeNode,
    ancestors: &mut Vec<&'a str>,
    controls: &mut Vec<Control<'a>>,
) {
    if is_interactive(&node.role) {
        controls.push(Control {
            node,
            ancestors: ancestors.clone(),
        });
    }
    ancestors.push(&node.id);
    for child in &node.children {
        collect_controls(child, ancestors, controls);
    }
    ancestors.pop();
}

/// Reports interactive nodes whose rects overlap without being nested.
fn overlapping_controls(tree: &TreeNode, diagnostics: &mut Vec<Diagnostic>) {
    let mut controls = Vec::new();
    collect_controls(tree, &mut Vec::new(), &mut controls);
    for (index, first) in controls.iter().enumerate() {
        for second in controls.iter().skip(index + 1) {
            let nested = second.ancestors.contains(&first.node.id.as_str())
                || first.ancestors.contains(&second.node.id.as_str());
            if nested {
                continue;
            }
            let area = intersection_area(first.node.rect, second.node.rect);
            if area > 0.0 {
                report(
                    diagnostics,
                    DiagnosticCode::Overlap,
                    &second.node.id,
                    format!(
                        "`{}` overlaps `{}` by {area:.1} square px",
                        second.node.role, first.node.id
                    ),
                    second.node.rect,
                );
            }
        }
    }
}

/// Area shared by two rects, or zero when they only touch.
fn intersection_area(first: Rect, second: Rect) -> f32 {
    let left = first.min.x.max(second.min.x);
    let top = first.min.y.max(second.min.y);
    let right = first.max.x.min(second.max.x);
    let bottom = first.max.y.min(second.max.y);
    if right <= left || bottom <= top {
        return 0.0;
    }
    (right - left) * (bottom - top)
}

/// How far `inner` extends past `outer` on its worst side.
fn rect_overflow(inner: Rect, outer: Rect) -> f32 {
    let left = outer.min.x - inner.min.x;
    let top = outer.min.y - inner.min.y;
    let right = inner.max.x - outer.max.x;
    let bottom = inner.max.y - outer.max.y;
    left.max(top).max(right).max(bottom).max(0.0)
}

/// Reports text nodes that do not fit inside their parent.
fn clipped_text(node: &TreeNode, parent: Option<&TreeNode>, diagnostics: &mut Vec<Diagnostic>) {
    if let Some(parent) = parent
        && is_text(&node.role)
        && has_area(parent.rect)
    {
        let overflow = rect_overflow(node.rect, parent.rect);
        if overflow > RECT_EPSILON {
            report(
                diagnostics,
                DiagnosticCode::ClippedText,
                &node.id,
                format!(
                    "`{}` text extends {overflow:.1} px outside parent `{}`",
                    node.role, parent.id
                ),
                node.rect,
            );
        }
    }
    for child in &node.children {
        clipped_text(child, Some(node), diagnostics);
    }
}

/// Reports interactive and text nodes without area.
fn zero_sized_nodes(node: &TreeNode, diagnostics: &mut Vec<Diagnostic>) {
    if (is_interactive(&node.role) || is_text(&node.role)) && !has_area(node.rect) {
        report(
            diagnostics,
            DiagnosticCode::ZeroSize,
            &node.id,
            format!(
                "`{}` has no area: {}x{}",
                node.role,
                node.rect.width(),
                node.rect.height()
            ),
            node.rect,
        );
    }
    for child in &node.children {
        zero_sized_nodes(child, diagnostics);
    }
}

/// Reports ids that occur more than once in the tree.
fn duplicate_ids(node: &TreeNode, diagnostics: &mut Vec<Diagnostic>) {
    let mut seen = std::collections::HashMap::new();
    collect_duplicate_ids(node, &mut seen, diagnostics);
}

/// Counts ids in pre-order, reporting every repeat.
fn collect_duplicate_ids<'a>(
    node: &'a TreeNode,
    seen: &mut std::collections::HashMap<&'a str, usize>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let count = seen.entry(node.id.as_str()).or_insert(0);
    *count += 1;
    if *count > 1 {
        let occurrences = *count;
        report(
            diagnostics,
            DiagnosticCode::DuplicateId,
            &node.id,
            format!("id occurs {occurrences} times"),
            node.rect,
        );
    }
    for child in &node.children {
        collect_duplicate_ids(child, seen, diagnostics);
    }
}

/// Reports interactive nodes without an accessible name.
fn unnamed_controls(node: &TreeNode, diagnostics: &mut Vec<Diagnostic>) {
    if is_interactive(&node.role) && !has_name(node) {
        report(
            diagnostics,
            DiagnosticCode::UnnamedControl,
            &node.id,
            format!("`{}` control has no accessible name", node.role),
            node.rect,
        );
    }
    for child in &node.children {
        unnamed_controls(child, diagnostics);
    }
}

/// Whether a node exposes a non-empty accessible name.
fn has_name(node: &TreeNode) -> bool {
    node.label
        .as_deref()
        .is_some_and(|label| !label.trim().is_empty())
}

/// Reports interactive nodes that fall outside the viewport.
///
/// The root rect is the viewport; nodes that merely touch its edge count as
/// visible.
fn off_screen_controls(node: &TreeNode, viewport: Rect, diagnostics: &mut Vec<Diagnostic>) {
    if is_interactive(&node.role)
        && has_area(node.rect)
        && has_area(viewport)
        && !node.rect.intersects(viewport)
    {
        report(
            diagnostics,
            DiagnosticCode::OffScreen,
            &node.id,
            format!(
                "`{}` at [{}, {}, {}, {}] lies outside the viewport [{}, {}, {}, {}]",
                node.role,
                node.rect.min.x,
                node.rect.min.y,
                node.rect.width(),
                node.rect.height(),
                viewport.min.x,
                viewport.min.y,
                viewport.width(),
                viewport.height()
            ),
            node.rect,
        );
    }
    for child in &node.children {
        off_screen_controls(child, viewport, diagnostics);
    }
}

/// Checks the theme's text/background token pairs for WCAG AA contrast.
///
/// The semantic tree carries no colors, so contrast is a palette check: one
/// finding per token pair that cannot be used together for normal text.
fn low_contrast_tokens(color: &ColorTokens, diagnostics: &mut Vec<Diagnostic>) {
    let pairs = [
        ("text_primary", color.text_primary, "surface", color.surface),
        (
            "text_primary",
            color.text_primary,
            "surface_raised",
            color.surface_raised,
        ),
        ("text_muted", color.text_muted, "surface", color.surface),
        ("accent_text", color.accent_text, "accent", color.accent),
    ];
    for (foreground_name, foreground, background_name, background) in pairs {
        let ratio = contrast_ratio(foreground, background);
        if ratio < CONTRAST_RATIO_MIN {
            report(
                diagnostics,
                DiagnosticCode::Contrast,
                &format!("palette:{foreground_name}/{background_name}"),
                format!(
                    "contrast {ratio:.2} between {foreground_name} and {background_name} is below {CONTRAST_RATIO_MIN}"
                ),
                Rect::ZERO,
            );
        }
    }
}

/// WCAG relative luminance of a color.
fn relative_luminance(color: Rgb) -> f64 {
    let red = linear_channel(color.r);
    let green = linear_channel(color.g);
    let blue = linear_channel(color.b);
    0.2126_f64.mul_add(red, 0.7152_f64.mul_add(green, 0.0722 * blue))
}

/// Converts one sRGB channel to linear light.
fn linear_channel(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG contrast ratio between two colors, from 1 to 21.
fn contrast_ratio(first: Rgb, second: Rgb) -> f64 {
    let first = relative_luminance(first);
    let second = relative_luminance(second);
    let (lighter, darker) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}
