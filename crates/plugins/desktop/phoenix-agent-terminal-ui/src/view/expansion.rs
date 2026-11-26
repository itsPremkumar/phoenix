use super::AgentView;
use crate::chat::Detail;

impl AgentView {
    #[must_use]
    pub(super) fn entry_detail(&self, index: usize) -> Detail {
        if self.toggled_cards.contains(&index) {
            if self.detail.tool_output_expanded() {
                Detail::Overview
            } else {
                Detail::All
            }
        } else {
            self.detail
        }
    }

    pub(crate) fn toggle_card_expansion(&mut self, index: usize) {
        self.prepare_entry_mutation(index);
        if !self.toggled_cards.remove(&index) {
            self.toggled_cards.insert(index);
        }
        self.mark_entry_stale(index);
    }

    pub(crate) fn cycle_detail(&mut self) {
        for index in std::mem::take(&mut self.toggled_cards) {
            self.mark_entry_stale(index);
        }
        self.detail = self.detail.next();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::chat::{ChatEntry, ToolResultView};
    use crate::theme::{ColorMode, Theme};
    use crate::tool_card::ToolCallCard;
    use serde_json::json;

    pub(in crate::view) fn finished_tool_card(id: &str, line: &str) -> ChatEntry {
        let output = (1..=8)
            .map(|number| format!("{line} {number}"))
            .collect::<Vec<_>>()
            .join("\n");
        ChatEntry::Tool(Box::new(ToolCallCard {
            id: id.to_string(),
            name: "bash".to_string(),
            args: json!({ "command": "echo hi" }),
            started: true,
            started_at: Some(std::time::Instant::now()),
            ended_at: Some(std::time::Instant::now()),
            result: Some(ToolResultView {
                content: vec![json!({ "type": "text", "text": output })],
                details: serde_json::Value::Null,
                is_error: false,
            }),
            result_partial: false,
            aborted: false,
        }))
    }

    pub(in crate::view) fn transcript_text(view: &mut AgentView) -> String {
        view.render_transcript(80)
            .iter()
            .map(|line| line.iter().map(|span| span.content.as_str()).collect())
            .collect::<Vec<String>>()
            .join("\n")
    }

    #[test]
    fn the_detail_cycle_resets_a_toggled_card() {
        let mut view = AgentView::new(Theme::builtin("phoenix", ColorMode::TrueColor));
        view.push_entry(finished_tool_card("c0", "alpha"));
        view.push_entry(finished_tool_card("c1", "beta"));
        assert_eq!(view.detail, Detail::Overview);
        view.toggle_card_expansion(0);
        let toggled = transcript_text(&mut view);
        assert!(
            toggled.contains("alpha 1"),
            "the clicked card's own output expanded: {toggled}"
        );
        assert!(
            !toggled.contains("beta 1"),
            "the other card stays collapsed: {toggled}"
        );
        view.cycle_detail();
        let at_details = transcript_text(&mut view);
        assert_eq!(view.detail, Detail::Details);
        assert!(
            !at_details.contains("alpha 1"),
            "the cycle reset the toggled card: {at_details}"
        );
        view.cycle_detail();
        let at_all = transcript_text(&mut view);
        assert!(
            at_all.contains("alpha 1") && at_all.contains("beta 1"),
            "the `all` level expands every card: {at_all}"
        );
        view.cycle_detail();
        let collapsed = transcript_text(&mut view);
        assert_eq!(view.detail, Detail::Overview);
        assert!(
            !collapsed.contains("alpha 1"),
            "no stale flipped rows survive the cycle: {collapsed}"
        );
    }
}
