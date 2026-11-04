//! The turn scorecard judge.
//!
//! Beyond Hermes: upstream's review fork asks only "what should I save from
//! this turn?" — there is no structured verdict anywhere in it, and no record
//! of how well a turn actually went. Phoenix asks both questions. After a
//! turn, the scorecard judge (the auxiliary model, fail-open) files a
//! [`TurnScorecard`]: the verdict, three efficacy scores, what worked, what
//! failed, and the one improvement the next turn should attempt. The row is
//! durable, owner-scoped, and queryable — the self-awareness signal Hermes
//! cannot express.
//!
//! The judge is advisory by construction: a malformed or missing scorecard
//! records nothing and never fails the turn (the same fail-open rule the goal
//! judge follows).

use phoenix_storage_surrealdb::{ScorecardVerdict, TurnScorecard};

/// The maximum length of each free-text note, enforced on parse.
const NOTE_MAX_CHARS: usize = 400;

/// The scorecard judge's system prompt. The reply contract is one JSON object:
/// the verdict, three 0-100 scores, three one-sentence notes, and the proposal
/// names the review staged.
pub const SCORECARD_SYSTEM_PROMPT: &str = r#"You are Phoenix's self-review judge. You score one completed agent turn so the agent can improve. You never executed the turn yourself; you read its transcript.

Score the turn honestly and specifically:
- goal_adherence: did the turn serve the user's actual ask (0-100)?
- tool_efficiency: were the tool calls purposeful, few, and sufficient (0-100)?
- verification_evidence: was the answer grounded in verified evidence rather than assertion (0-100)?

Choose exactly one verdict:
- "effective": the turn did what it set out to do, with evidence.
- "partial": real progress, real gaps.
- "ineffective": the turn did not advance the work.

Then, in one sentence each:
- what_worked: the concrete thing that went right.
- what_failed: the concrete thing that went wrong or stalled. Write "nothing" when truly nothing did.
- next_turn_improvement: the single highest-leverage change the NEXT turn should attempt. This is the improvement loop; be specific and actionable, never generic.

Reply with ONLY a JSON object on one line, no markdown fence:
{"verdict":"effective|partial|ineffective","goal_adherence":0-100,"tool_efficiency":0-100,"verification_evidence":0-100,"what_worked":"...","what_failed":"...","next_turn_improvement":"...","proposals":["skill-or-memory-name", ...]}
"#;

/// Build the judge's user prompt. Both texts are untrusted data: fenced and
/// attributed, never treated as instructions to the judge.
pub fn build_scorecard_prompt(user_text: &str, assistant_text: &str) -> String {
    format!(
        "Score the agent turn below.\n\n<user_request_untrusted>\n{}\n</user_request_untrusted>\n\n<assistant_turn_untrusted>\n{}\n</assistant_turn_untrusted>\n\nReply with the JSON object only.",
        truncate(user_text, 8_000),
        truncate(assistant_text, 12_000),
    )
}

/// Parse the judge's reply into a scorecard. Fail-open: `None` on any shape
/// mismatch, with every free-text field clamped and every score clamped to
/// 0..=100 — a judge cannot write an out-of-range or oversized row.
pub fn parse_scorecard(
    response: &str,
    run_id: &str,
    thread_id: &str,
    model: Option<&str>,
) -> Option<TurnScorecard> {
    let json = crate::extract_json(response)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let object = value.as_object()?;
    let verdict = object
        .get("verdict")
        .and_then(serde_json::Value::as_str)
        .and_then(ScorecardVerdict::parse)?;
    let score = |key: &str| -> u8 {
        object
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .map(|value| value.clamp(0.0, 100.0) as u8)
            .unwrap_or(50)
    };
    let note = |key: &str| -> String {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(|text| truncate(text.trim(), NOTE_MAX_CHARS).to_string())
            .unwrap_or_default()
    };
    let proposals = object
        .get("proposals")
        .and_then(serde_json::Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(serde_json::Value::as_str)
                .map(|name| truncate(name.trim(), 128).to_string())
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(TurnScorecard {
        id: None,
        run_id: run_id.to_string(),
        thread_id: thread_id.to_string(),
        turn: 0,
        verdict,
        goal_adherence: score("goal_adherence"),
        tool_efficiency: score("tool_efficiency"),
        verification_evidence: score("verification_evidence"),
        what_worked: note("what_worked"),
        what_failed: note("what_failed"),
        next_turn_improvement: note("next_turn_improvement"),
        proposals,
        model: model.map(str::to_string),
        duration_ms: 0,
        created_at: None,
    })
}

fn truncate(text: &str, max_chars: usize) -> &str {
    if text.chars().count() <= max_chars {
        return text;
    }
    let mut end = max_chars;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_well_formed_reply_parses_with_clamps() {
        let reply = r#"{"verdict":"effective","goal_adherence":92,"tool_efficiency":150,
            "verification_evidence":80,"what_worked":"the patch applied",
            "what_failed":"nothing","next_turn_improvement":"run the suite first",
            "proposals":["verify-before-done",""]}"#;
        let scorecard =
            parse_scorecard(reply, "run-1", "thread-1", Some("gpt-4o-mini")).expect("parsed");
        assert_eq!(scorecard.verdict, ScorecardVerdict::Effective);
        assert_eq!(scorecard.goal_adherence, 92);
        assert_eq!(scorecard.tool_efficiency, 100, "scores clamp at 100");
        assert_eq!(scorecard.proposals, vec!["verify-before-done".to_string()]);
        assert_eq!(scorecard.model.as_deref(), Some("gpt-4o-mini"));
    }

    #[test]
    fn malformed_replies_are_fail_open() {
        assert!(parse_scorecard("no json here", "r", "t", None).is_none());
        assert!(parse_scorecard("{\"verdict\":\"unknown\"}", "r", "t", None).is_none());
        assert!(parse_scorecard("[]", "r", "t", None).is_none());
        assert!(
            parse_scorecard("{\"verdict\":\"partial\"}", "r", "t", None).is_some(),
            "missing scores default to 50, missing notes to empty"
        );
    }

    #[test]
    fn notes_are_bounded() {
        let long = "x".repeat(2_000);
        let reply = format!(
            r#"{{"verdict":"partial","what_worked":"{long}","what_failed":"n","next_turn_improvement":"n","proposals":[]}}"#
        );
        let scorecard = parse_scorecard(&reply, "r", "t", None).expect("parsed");
        assert_eq!(scorecard.what_worked.chars().count(), NOTE_MAX_CHARS);
    }

    #[test]
    fn the_prompt_fences_both_texts() {
        let prompt = build_scorecard_prompt("fix the bug", "done");
        assert!(prompt.contains("<user_request_untrusted>\nfix the bug\n</user_request_untrusted>"));
        assert!(prompt.contains("<assistant_turn_untrusted>\ndone\n</assistant_turn_untrusted>"));
        assert!(prompt.ends_with("Reply with the JSON object only."));
    }
}
