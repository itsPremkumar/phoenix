//! The brief: the scheduled digest that carries everything that did not deserve
//! its own card.
//!
//! The brief is Claude Duet's morning brief in Phoenix's terms, with one addition
//! the card-first flow cannot do: it is also where **deferred** signals go. The
//! policy gate does not throw anything away — what it defers lands in the signal
//! buffer, and the brief is the buffer's reader. A quiet installation therefore
//! still gets one message a day that accounts for everything the engine saw, and
//! a busy one gets its noise folded into a summary instead of a pile of cards.

use crate::item::ProactiveItem;
use crate::watch::WatchRule;
use serde::{Deserialize, Serialize};

/// Which brief this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BriefKind {
    /// The morning brief: what happened overnight and what waits now.
    Morning,
    /// The evening brief: what the day produced and what is still open.
    Evening,
    /// An on-demand brief, asked for by the operator or an item's action.
    OnDemand,
    /// The sleep-time consolidation brief: what the engine folded, pruned and
    /// learned while nobody was watching (the Letta sleep-time pattern).
    Consolidation,
}

impl BriefKind {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            BriefKind::Morning => "morning",
            BriefKind::Evening => "evening",
            BriefKind::OnDemand => "on_demand",
            BriefKind::Consolidation => "consolidation",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<BriefKind> {
        match value {
            "morning" => Some(BriefKind::Morning),
            "evening" => Some(BriefKind::Evening),
            "on_demand" => Some(BriefKind::OnDemand),
            "consolidation" => Some(BriefKind::Consolidation),
            _ => None,
        }
    }
}

/// The assembled inputs of one brief.
#[derive(Debug, Clone, Default)]
pub struct BriefInputs {
    /// Items still waiting for a decision, oldest first.
    pub pending: Vec<ProactiveItem>,
    /// The deferred signals waiting in the buffer, oldest first, as
    /// `(kind, signature, summary)` triples.
    pub buffered: Vec<(String, String, String)>,
    /// The watches currently enabled, with their last-fired times.
    pub watches: Vec<WatchRule>,
    /// Runs failed in the last 24 hours.
    pub failed_runs_24h: u64,
    /// Runs completed in the last 24 hours.
    pub completed_runs_24h: u64,
    /// Approvals waiting right now.
    pub pending_approvals: u64,
    /// The number of decisions the sensitivity model has recorded.
    pub decisions_recorded: u32,
    /// What the insight store believes, one line per insight, strongest first.
    pub insights: Vec<String>,
    /// Routines the miner is confident enough to offer as automations.
    pub routine_offers: Vec<String>,
}

/// The rendered brief.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brief {
    /// Which brief this is.
    pub kind: BriefKind,
    /// The rendered Markdown.
    pub text: String,
    /// How many signals the buffer carried in.
    pub buffered_count: usize,
    /// How many open items it lists.
    pub pending_count: usize,
    /// When it was rendered.
    pub rendered_at: String,
}

/// Render the brief.
///
/// The rendering is deterministic — the same inputs give the same text — so a brief
/// can be tested, diffed and audited. The order is fixed: what waits first, what
/// happened second, what is being watched third, what has been learned last.
pub fn render(kind: BriefKind, inputs: &BriefInputs, now: chrono::DateTime<chrono::Utc>) -> Brief {
    let mut sections: Vec<String> = Vec::new();

    let header = match kind {
        BriefKind::Morning => "Phoenix morning brief",
        BriefKind::Evening => "Phoenix evening brief",
        BriefKind::OnDemand => "Phoenix brief",
        BriefKind::Consolidation => "Phoenix consolidation brief",
    };
    let mut top = format!("## {header}\n\n_{now}_\n");
    if inputs.pending_approvals > 0 {
        top.push_str(&format!(
            "\n**{} approval{} waiting** — runs are parked until they are answered.\n",
            inputs.pending_approvals,
            if inputs.pending_approvals == 1 {
                ""
            } else {
                "s"
            }
        ));
    }
    sections.push(top);

    if !inputs.pending.is_empty() {
        let mut section = format!("### Waiting on you ({})\n", inputs.pending.len());
        for item in inputs.pending.iter().take(10) {
            section.push_str(&format!("- **{}** — {}\n", item.title, item.body));
        }
        if inputs.pending.len() > 10 {
            section.push_str(&format!("- …and {} more\n", inputs.pending.len() - 10));
        }
        sections.push(section);
    }

    if !inputs.buffered.is_empty() {
        let mut section = format!(
            "### Not worth a card, kept for this brief ({})\n",
            inputs.buffered.len()
        );
        let mut seen: Vec<&str> = Vec::new();
        for (kind, _signature, summary) in inputs.buffered.iter().take(20) {
            if seen.contains(&kind.as_str()) {
                continue;
            }
            seen.push(kind.as_str());
            let count = inputs.buffered.iter().filter(|(k, _, _)| k == kind).count();
            section.push_str(&format!("- `{kind}` × {count} — latest: {summary}\n"));
        }
        sections.push(section);
    }

    let mut section = String::from("### Last 24 hours\n");
    section.push_str(&format!(
        "- runs: {} completed, {} failed\n",
        inputs.completed_runs_24h, inputs.failed_runs_24h
    ));
    if inputs.failed_runs_24h > 0 {
        let total = inputs.completed_runs_24h + inputs.failed_runs_24h;
        if total > 0 {
            section.push_str(&format!(
                "- failure rate: {:.0}%\n",
                100.0 * f64::from(inputs.failed_runs_24h as u32) / f64::from(total as u32)
            ));
        }
    }
    sections.push(section);

    let enabled: Vec<&WatchRule> = inputs.watches.iter().filter(|rule| rule.enabled).collect();
    if !enabled.is_empty() {
        let mut section = String::from("### Watches\n");
        for rule in enabled.iter().take(10) {
            let last = rule.last_triggered_at.as_deref().unwrap_or("never fired");
            section.push_str(&format!(
                "- **{}** — {} (last: {last})\n",
                rule.name, rule.description
            ));
        }
        sections.push(section);
    }

    if !inputs.insights.is_empty() {
        let mut section = format!(
            "### What the engine has learned ({})\n",
            inputs.insights.len()
        );
        for insight in inputs.insights.iter().take(5) {
            section.push_str(&format!("- {insight}\n"));
        }
        sections.push(section);
    }

    if !inputs.routine_offers.is_empty() {
        let mut section = String::from("### Worth automating?\n");
        for offer in inputs.routine_offers.iter().take(5) {
            section.push_str(&format!("- {offer}\n"));
        }
        sections.push(section);
    }

    if inputs.decisions_recorded > 0 {
        sections.push(format!(
            "### Learning\n- {} decision{} recorded; the gate is adapting to them.\n",
            inputs.decisions_recorded,
            if inputs.decisions_recorded == 1 {
                ""
            } else {
                "s"
            }
        ));
    }

    Brief {
        kind,
        text: sections.join("\n"),
        buffered_count: inputs.buffered.len(),
        pending_count: inputs.pending.len(),
        rendered_at: now.to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemStatus;

    fn item(title: &str) -> ProactiveItem {
        ProactiveItem {
            id: "item-1".into(),
            owner_id: None,
            kind: "run_failed".into(),
            severity: "notable".into(),
            tier: "safe".into(),
            signature: "run-failed:abc".into(),
            title: title.into(),
            body: "the run failed".into(),
            rationale: "because".into(),
            judged_by: "heuristic".into(),
            proposals: Default::default(),
            status: ItemStatus::Pending.as_str().into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            decided_at: None,
            decided_by: None,
            decision_note: None,
            snooze_until: None,
            expires_at: None,
        }
    }

    #[test]
    fn empty_brief_still_renders() {
        let brief = render(
            BriefKind::Morning,
            &BriefInputs::default(),
            chrono::Utc::now(),
        );
        assert!(brief.text.contains("morning brief"));
        assert_eq!(brief.pending_count, 0);
    }

    #[test]
    fn approvals_lead_and_buffer_counts_group() {
        let inputs = BriefInputs {
            pending: vec![item("a failing run")],
            buffered: vec![
                (
                    "run_completed".into(),
                    "s1".into(),
                    "run one finished".into(),
                ),
                (
                    "run_completed".into(),
                    "s2".into(),
                    "run two finished".into(),
                ),
                (
                    "run_cancelled".into(),
                    "s3".into(),
                    "run three cancelled".into(),
                ),
            ],
            pending_approvals: 2,
            failed_runs_24h: 3,
            completed_runs_24h: 9,
            ..Default::default()
        };
        let brief = render(BriefKind::Evening, &inputs, chrono::Utc::now());
        assert!(brief.text.contains("**2 approvals waiting**"));
        assert!(brief.text.contains("Waiting on you (1)"));
        assert!(brief.text.contains("`run_completed` × 2"));
        assert!(brief.text.contains("failure rate: 25%"));
    }

    #[test]
    fn kinds_round_trip() {
        assert_eq!(BriefKind::parse("morning"), Some(BriefKind::Morning));
        assert_eq!(BriefKind::parse("on_demand"), Some(BriefKind::OnDemand));
        assert_eq!(BriefKind::parse("lunch"), None);
    }
}
