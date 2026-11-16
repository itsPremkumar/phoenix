use serde_json::Value;

use crate::keybindings::{format_key_text, KeybindingsManager};
use crate::theme::{Theme, ThemeColor};
use crate::width::truncate_line;
use crate::{Line, Span};

mod diagram;
#[cfg(test)]
mod tests;

use diagram::{
    edge_marker, node_glyph, run_state_color, FactoryEdge, FactoryNodeState, FactoryState,
    FactoryTransition, FactoryUsage,
};

pub const FACTORY_WATCH_TICK_MS: u64 = 2_000;

pub const MILESTONE_TAIL: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct FactoryRunSnapshot {
    pub run_id: String,
    pub spec_id: String,
    pub name: Option<String>,
    pub state: Option<String>,
    pub elapsed_ms: u64,
    pub budget_limit_ms: Option<u64>,
    pub usage: Option<FactoryUsage>,
    pub states: Vec<FactoryState>,
    pub transitions: Vec<FactoryTransition>,
    pub last_fired: Vec<FactoryEdge>,
    pub milestones: Vec<String>,
    pub nodes: std::collections::HashMap<String, FactoryNodeState>,
}

impl FactoryRunSnapshot {
    #[must_use]
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.spec_id.clone())
    }

    #[must_use]
    pub fn signature(&self) -> String {
        let mut parts = vec![self.state.clone().unwrap_or_default()];
        for state in &self.states {
            let node = self.nodes.get(&state.id);
            parts.push(state.id.clone());
            parts.push(node.map_or_else(|| "pending".to_string(), FactoryNodeState::signature));
        }
        for edge in &self.last_fired {
            parts.push(format!("{}->{}", edge.edge_label(), edge.to));
        }
        parts.join("|")
    }

    #[must_use]
    pub fn active_state_ids(&self) -> Vec<String> {
        self.states
            .iter()
            .filter(|state| {
                self.nodes
                    .get(&state.id)
                    .is_some_and(FactoryNodeState::is_active)
            })
            .map(|state| state.id.clone())
            .collect()
    }

    #[must_use]
    pub fn children_in_flight(&self) -> bool {
        self.usage.as_ref().is_some_and(|usage| usage.running > 0)
    }

    #[must_use]
    pub fn is_live(&self) -> bool {
        matches!(
            self.state.as_deref(),
            Some("running" | "stopping" | "paused")
        ) || self.children_in_flight()
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.state.as_deref() == Some("paused")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FactoryRunCounts {
    pub running: usize,
    pub paused: usize,
}

impl FactoryRunCounts {
    #[must_use]
    pub fn of(runs: &[FactoryRunSnapshot]) -> Self {
        let mut counts = Self::default();
        for run in runs.iter().filter(|run| run.is_live()) {
            if run.is_paused() {
                counts.paused += 1;
            } else {
                counts.running += 1;
            }
        }
        counts
    }
}

#[must_use]
pub fn dock_factory_items(runs: &[FactoryRunSnapshot]) -> Vec<String> {
    let mut live: Vec<&FactoryRunSnapshot> = runs.iter().filter(|run| run.is_live()).collect();
    live.sort_by_key(|run| !run.is_paused());
    live.iter()
        .map(|run| match &run.state {
            Some(state) => format!("{} {state}", run.display_name()),
            None => run.display_name(),
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactoryAction {
    Stop,
    Resume,
}

impl FactoryAction {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Stop => "Stop the run",
            Self::Resume => "Resume the run",
        }
    }
}

#[must_use]
pub fn parse_factory_runs(data: &Value) -> Vec<FactoryRunSnapshot> {
    let Some(runs) = data.get("runs").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut parsed: Vec<FactoryRunSnapshot> = runs.iter().filter_map(parse_run).collect();
    parsed.reverse();
    parsed
}

#[must_use]
pub fn factory_reply_lists_runs(data: &Value) -> bool {
    data.get("runs").is_some_and(Value::is_array)
}

#[must_use]
pub fn live_run_count(data: &Value) -> usize {
    parse_factory_runs(data)
        .iter()
        .filter(|run| run.is_live())
        .count()
}

pub const MALFORMED_REPLY_ERROR: &str = "malformed factory reply (no runs list)";

fn opt_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|text| !text.is_empty())
}

fn scrubbed_string(value: Option<&Value>) -> Option<String> {
    opt_string(value).map(|text| crate::menu_panel::scrub_controls(&text))
}

fn get_either<'a>(value: &'a Value, snake: &str, camel: &str) -> Option<&'a Value> {
    value.get(snake).or_else(|| value.get(camel))
}

fn parse_run(run: &Value) -> Option<FactoryRunSnapshot> {
    let run_id = opt_string(get_either(run, "run_id", "runId")).unwrap_or_default();
    let spec_id = scrubbed_string(get_either(run, "spec_id", "specId")).unwrap_or_default();
    if run_id.is_empty() && spec_id.is_empty() {
        return None;
    }
    let machine = run.get("machine")?;
    let states = machine
        .get("states")
        .and_then(Value::as_array)
        .map(|states| states.iter().filter_map(FactoryState::parse).collect())
        .unwrap_or_default();
    let transitions = machine
        .get("transitions")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(FactoryTransition::parse).collect())
        .unwrap_or_default();
    let last_fired = get_either(run, "last_fired", "lastFired")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(FactoryEdge::parse).collect())
        .unwrap_or_default();
    let mut nodes = std::collections::HashMap::new();
    for node in run
        .get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(id), Some(node)) = (
            scrubbed_string(node.get("id")),
            FactoryNodeState::parse(node),
        ) {
            nodes.insert(id, node);
        }
    }
    let milestones = run
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|event| event.get("kind").and_then(Value::as_str) == Some("milestone"))
        .filter_map(|event| scrubbed_string(event.get("milestone")))
        .collect();
    Some(FactoryRunSnapshot {
        run_id,
        spec_id,
        name: scrubbed_string(run.get("name")),
        state: scrubbed_string(run.get("state")),
        elapsed_ms: get_either(run, "elapsed_ms", "elapsedMs")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        budget_limit_ms: run
            .get("budget")
            .and_then(|budget| get_either(budget, "limit_ms", "limitMs"))
            .and_then(Value::as_u64),
        usage: FactoryUsage::parse(run.get("usage")),
        states,
        transitions,
        last_fired,
        milestones,
        nodes,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactoryViewAction {
    None,
    Stop {
        run_id: String,
    },
    Resume {
        run_id: String,
    },
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    Feed,
    Actions {
        run_id: String,
        action: FactoryAction,
    },
}

#[derive(Debug)]
pub struct FactoryView {
    runs: Vec<FactoryRunSnapshot>,
    recent_change: Vec<bool>,
    selected: usize,
    mode: Mode,
    error: Option<String>,
    viewport_rows: usize,
}

impl FactoryView {
    #[must_use]
    pub fn new(runs: Vec<FactoryRunSnapshot>, viewport_rows: usize) -> Self {
        let recent_change = vec![false; runs.len()];
        Self {
            runs,
            recent_change,
            selected: 0,
            mode: Mode::Feed,
            error: None,
            viewport_rows,
        }
    }

    #[must_use]
    pub fn available_actions(run: &FactoryRunSnapshot) -> Vec<FactoryAction> {
        let mut actions = Vec::with_capacity(2);
        if run.run_id.is_empty() {
            return actions;
        }
        if run.is_paused() {
            actions.push(FactoryAction::Resume);
        }
        if run.is_live() {
            actions.push(FactoryAction::Stop);
        }
        actions
    }

    #[must_use]
    pub fn from_reply(data: &Value, viewport_rows: usize) -> Self {
        let mut view = Self::new(parse_factory_runs(data), viewport_rows);
        if !factory_reply_lists_runs(data) {
            view.set_error(Some(MALFORMED_REPLY_ERROR.to_string()));
        }
        view
    }

    pub fn apply_runs(&mut self, runs: Vec<FactoryRunSnapshot>) -> bool {
        let mut changed = false;
        let mut recent_change = Vec::with_capacity(runs.len());
        for run in &runs {
            let is_new = self
                .runs
                .iter()
                .find(|old| old.run_id == run.run_id)
                .is_some_and(|old| old.signature() != run.signature());
            recent_change.push(is_new);
            if is_new {
                changed = true;
            }
        }
        let selected_id = self.runs.get(self.selected).map(|run| run.run_id.clone());
        self.runs = runs;
        self.recent_change = recent_change;
        self.selected = match selected_id {
            Some(selected_id) => self
                .runs
                .iter()
                .position(|run| run.run_id == selected_id)
                .unwrap_or(0),
            None => 0,
        };
        if let Mode::Actions { run_id, action } = self.mode.clone() {
            let offered = self
                .runs
                .iter()
                .find(|run| run.run_id == run_id)
                .map(Self::available_actions)
                .unwrap_or_default();
            match offered.first().copied() {
                None => self.mode = Mode::Feed,
                Some(first) if !offered.contains(&action) => {
                    self.mode = Mode::Actions {
                        run_id,
                        action: first,
                    };
                }
                Some(_) => {}
            }
        }
        changed
    }

    #[must_use]
    pub fn selected_run(&self) -> Option<&FactoryRunSnapshot> {
        self.runs.get(self.selected)
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.error = error.map(|text| crate::menu_panel::scrub_controls(&text));
    }

    #[must_use]
    pub fn handle_key(&mut self, key: &str, kb: &KeybindingsManager) -> FactoryViewAction {
        if key == "ctrl+c" || kb.matches(key, "tui.select.cancel") {
            if self.mode != Mode::Feed {
                self.mode = Mode::Feed;
                return FactoryViewAction::None;
            }
            return FactoryViewAction::Close;
        }
        if kb.matches(key, "tui.select.up") || kb.matches(key, "tui.select.down") {
            let delta: isize = if kb.matches(key, "tui.select.up") {
                -1
            } else {
                1
            };
            self.move_selection(delta);
            return FactoryViewAction::None;
        }
        if kb.matches(key, "tui.select.confirm") {
            return self.confirm_selection();
        }
        if key == "left" {
            if self.mode != Mode::Feed {
                self.mode = Mode::Feed;
                return FactoryViewAction::None;
            }
            return FactoryViewAction::Close;
        }
        if key == "right" {
            return self.confirm_selection();
        }
        FactoryViewAction::None
    }

    fn move_selection(&mut self, delta: isize) {
        match self.mode.clone() {
            Mode::Feed => {
                if self.runs.is_empty() {
                    return;
                }
                let next = (self.selected as isize + delta).clamp(0, self.runs.len() as isize - 1)
                    as usize;
                self.selected = next;
            }
            Mode::Actions { run_id, action } => {
                let Some(run) = self.runs.iter().find(|run| run.run_id == run_id) else {
                    self.mode = Mode::Feed;
                    return;
                };
                let actions = Self::available_actions(run);
                let Some(current) = actions.iter().position(|candidate| *candidate == action)
                else {
                    return;
                };
                let next = (current as isize + delta).clamp(0, actions.len() as isize - 1) as usize;
                self.mode = Mode::Actions {
                    run_id,
                    action: actions[next],
                };
            }
        }
    }

    fn confirm_selection(&mut self) -> FactoryViewAction {
        match self.mode.clone() {
            Mode::Feed => {
                if let Some(run) = self.selected_run() {
                    if let Some(action) = Self::available_actions(run).first().copied() {
                        self.mode = Mode::Actions {
                            run_id: run.run_id.clone(),
                            action,
                        };
                    }
                }
                FactoryViewAction::None
            }
            Mode::Actions { run_id, action } => {
                let offered = self
                    .runs
                    .iter()
                    .find(|run| run.run_id == run_id)
                    .map(Self::available_actions)
                    .unwrap_or_default();
                self.mode = Mode::Feed;
                if offered.contains(&action) {
                    match action {
                        FactoryAction::Stop => FactoryViewAction::Stop { run_id },
                        FactoryAction::Resume => FactoryViewAction::Resume { run_id },
                    }
                } else {
                    FactoryViewAction::None
                }
            }
        }
    }

    #[must_use]
    pub fn render(&self, theme: &Theme, width: usize, kb: &KeybindingsManager) -> Vec<Line> {
        let mut panels: Vec<Line> = Vec::new();
        let mut panel_ranges: Vec<(usize, usize)> = Vec::new();
        if self.runs.is_empty() {
            panels.push(vec![Span::raw("")]);
            panels.push(vec![
                Span::raw("  "),
                theme.fg_span(ThemeColor::Text, "No live factory runs."),
            ]);
            panels.push(vec![
                Span::raw("  "),
                theme.fg_span(
                    ThemeColor::Muted,
                    "Start one from the conversation: await rlm.factory.run('<spec_id>')",
                ),
            ]);
        }
        for (index, run) in self.runs.iter().enumerate() {
            if index > 0 {
                panels.push(vec![Span::raw("")]);
            }
            let panel_start = panels.len();
            self.render_panel(theme, width, run, index, &mut panels);
            panel_ranges.push((panel_start, panels.len()));
        }
        let action_rows = self.action_block(theme);
        let mut chrome_rows = 2 + action_rows.len();
        if self.error.is_some() {
            chrome_rows += 2;
        }
        let focus = match &self.mode {
            Mode::Actions { run_id, .. } => self
                .runs
                .iter()
                .position(|run| &run.run_id == run_id)
                .unwrap_or(self.selected),
            Mode::Feed => self.selected,
        };
        let budget = self.viewport_rows.max(1);
        let panel_budget = budget.saturating_sub(chrome_rows);
        if panels.len() > panel_budget {
            let mut start = 0;
            if let Some((focus_start, _)) = panel_ranges.get(focus) {
                if *focus_start >= panel_budget {
                    start = *focus_start;
                }
            }
            if start > 0 {
                panels.drain(..start);
            }
            panels.truncate(panel_budget);
        }
        let mut rows = panels;
        rows.extend(action_rows);
        if let Some(error) = &self.error {
            rows.push(vec![Span::raw("")]);
            rows.push(vec![
                Span::raw("  "),
                theme.fg_span(ThemeColor::Error, format!("Error: {error}")),
            ]);
        }
        rows.push(vec![Span::raw("")]);
        let hint = match self.mode {
            Mode::Feed => Self::feed_hint(kb),
            Mode::Actions { .. } => Self::actions_hint(kb),
        };
        rows.push(vec![Span::raw("  "), theme.fg_span(ThemeColor::Dim, hint)]);
        if rows.len() > budget {
            rows.drain(..rows.len() - budget);
        }
        rows.into_iter()
            .map(|row| truncate_line(&row, width, ""))
            .collect()
    }

    fn feed_hint(kb: &KeybindingsManager) -> String {
        let key = |binding: &str, fallback: &str| {
            kb.first_key(binding)
                .map_or_else(|| fallback.to_string(), |key| format_key_text(&key))
        };
        format!(
            "{}/{} move \u{b7} {} actions \u{b7} {} close",
            key("tui.select.up", "\u{2191}"),
            key("tui.select.down", "\u{2193}"),
            key("tui.select.confirm", "Enter"),
            key("tui.select.cancel", "Esc"),
        )
    }

    fn actions_hint(kb: &KeybindingsManager) -> String {
        let key = |binding: &str, fallback: &str| {
            kb.first_key(binding)
                .map_or_else(|| fallback.to_string(), |key| format_key_text(&key))
        };
        format!(
            "{}/{} action \u{b7} {} run \u{b7} {} back",
            key("tui.select.up", "\u{2191}"),
            key("tui.select.down", "\u{2193}"),
            key("tui.select.confirm", "Enter"),
            key("tui.select.cancel", "Esc"),
        )
    }

    fn action_block(&self, theme: &Theme) -> Vec<Line> {
        let Mode::Actions { run_id, action } = &self.mode else {
            return Vec::new();
        };
        let Some(run) = self.runs.iter().find(|run| &run.run_id == run_id) else {
            return Vec::new();
        };
        let mut rows = vec![vec![Span::raw("")]];
        let mut header: Line = vec![Span::raw("  ")];
        header.push(theme.fg_span(ThemeColor::ToolTitle, "actions: "));
        header.push(theme.fg_span(ThemeColor::Text, run.display_name()));
        rows.push(header);
        for offered in Self::available_actions(run) {
            let tracked = offered == *action;
            let mut row: Line = vec![Span::raw("  ")];
            row.push(Span::raw(if tracked { "▸ " } else { "  " }));
            row.push(theme.fg_span(
                if tracked {
                    ThemeColor::Text
                } else {
                    ThemeColor::Muted
                },
                offered.label().to_string(),
            ));
            rows.push(row);
        }
        rows
    }

    fn render_panel(
        &self,
        theme: &Theme,
        width: usize,
        run: &FactoryRunSnapshot,
        index: usize,
        rows: &mut Vec<Line>,
    ) {
        let selected = index == self.selected;
        let changed = self.recent_change.get(index).copied().unwrap_or(false);
        let mut header: Line = vec![Span::raw(if selected { "▸ " } else { "  " })];
        header.push(theme.fg_span(ThemeColor::ToolTitle, "factory: "));
        header.push(theme.fg_span(ThemeColor::Text, run.display_name()));
        let state_text = match run.state.as_deref() {
            Some(state) => format!(" — {state}"),
            None => " — not running".to_string(),
        };
        header.push(theme.fg_span(run_state_color(run.state.as_deref()), state_text));
        if changed {
            header.push(theme.fg_span(ThemeColor::Accent, "  ● changed"));
        }
        let running = run
            .usage
            .as_ref()
            .map(|usage| usage.running)
            .unwrap_or_default();
        let stats = vec![
            Span::raw("  "),
            theme.fg_span(ThemeColor::Muted, Self::stats_line(run, running)),
        ];
        rows.push(header);
        rows.push(truncate_line(&stats, width, ""));
        rows.push(vec![Span::raw("")]);
        Self::render_diagram(theme, run, rows);
        if !run.milestones.is_empty() {
            let tail = run
                .milestones
                .iter()
                .rev()
                .take(MILESTONE_TAIL)
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            rows.push(vec![
                Span::raw("  "),
                theme.fg_span(ThemeColor::MdQuote, "milestones: "),
                theme.fg_span(ThemeColor::Muted, tail),
            ]);
        }
    }

    fn stats_line(run: &FactoryRunSnapshot, running: u64) -> String {
        let elapsed = format_duration(run.elapsed_ms);
        let budget = match run.budget_limit_ms {
            Some(limit) => format!("budget {}/{}", elapsed, format_duration(limit)),
            None => format!("elapsed {elapsed}"),
        };
        let mut parts = vec![budget];
        if let Some(usage) = &run.usage {
            parts.push(format!(
                "{}/{} parallel",
                running.min(usage.max_parallel),
                usage.max_parallel
            ));
            parts.push(format!("{} settled", usage.settled));
            parts.push(format!("{} transitions", usage.transitions_fired));
        }
        let queued = run
            .nodes
            .values()
            .map(FactoryNodeState::queued_agents)
            .sum::<u64>();
        parts.push(format!("{running} running · {queued} queued"));
        parts.join(" · ")
    }

    fn render_diagram(theme: &Theme, run: &FactoryRunSnapshot, rows: &mut Vec<Line>) {
        let order: Vec<&str> = run.states.iter().map(|state| state.id.as_str()).collect();
        let position = |id: &str| order.iter().position(|candidate| *candidate == id);
        for state in &run.states {
            let node = run.nodes.get(&state.id);
            let (glyph, color) = match node {
                Some(node) if node.is_active() => ("●", ThemeColor::Accent),
                Some(node) => node_glyph(&node.status),
                None => ("○", ThemeColor::Dim),
            };
            let mut row: Line = vec![
                Span::raw("   "),
                theme.fg_span(color, glyph.to_string()),
                Span::raw(" "),
                theme.fg_span(color, state.id.clone()),
            ];
            if let Some(node) = node {
                let occupancy = node.occupancy_label();
                if !occupancy.is_empty() {
                    row.push(theme.fg_span(color, format!(" ({occupancy})")));
                }
            }
            if let Some(subagent) = &state.subagent {
                row.push(theme.fg_span(ThemeColor::Dim, format!(" ({subagent})")));
            }
            let status_text =
                node.map_or_else(|| "pending".to_string(), |node| node.status_line(state));
            row.push(theme.fg_span(color, format!("  {status_text}")));
            if state.entry {
                row.push(theme.fg_span(ThemeColor::Dim, "  [entry]".to_string()));
            }
            rows.push(row);
            let mut edges: Vec<FactoryTransition> = Vec::new();
            edges.extend(
                run.transitions
                    .iter()
                    .filter(|transition| {
                        transition.from.last().is_some_and(|from| from == &state.id)
                    })
                    .cloned(),
            );
            for edge in &edges {
                let fired = run
                    .last_fired
                    .iter()
                    .any(|candidate| candidate.matches(edge));
                let (marker, marker_color) = edge_marker(edge, &order, position);
                let mut row: Line = vec![Span::raw("   "), Span::raw("│ ")];
                if fired {
                    row.push(theme.fg_span(ThemeColor::Success, "»".to_string()));
                }
                row.push(theme.fg_span(
                    if fired {
                        ThemeColor::Success
                    } else {
                        marker_color
                    },
                    format!("{marker}▶ "),
                ));
                row.push(theme.fg_span(ThemeColor::MdLink, edge.to.clone()));
                if edge.from.len() > 1 {
                    row.push(
                        theme.fg_span(ThemeColor::Dim, format!(" (join: {})", edge.edge_label())),
                    );
                }
                if let Some(guard) = &edge.when {
                    row.push(theme.fg_span(ThemeColor::Dim, format!(" when {guard}")));
                }
                rows.push(row);
            }
        }
    }
}

fn format_duration(ms: u64) -> String {
    let seconds = ms / 1_000;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3_600 {
        format!("{}m{:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h{:02}m", seconds / 3_600, (seconds % 3_600) / 60)
    }
}
