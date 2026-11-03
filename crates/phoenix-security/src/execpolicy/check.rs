//! JSON rendering for `phoenix execpolicy check`.

use serde::Serialize;

use crate::execpolicy::decision::Decision;
use crate::execpolicy::rule::RuleMatch;

/// Render the matched rules and the effective decision as Codex's `execpolicy check` JSON.
///
/// `decision` is omitted when nothing matched; matched rules serialize as externally tagged
/// `prefixRuleMatch`/`heuristicsRuleMatch` objects.
pub fn format_matches_json(
    matched_rules: &[RuleMatch],
    pretty: bool,
) -> Result<String, serde_json::Error> {
    let output = CheckOutput {
        matched_rules,
        decision: matched_rules.iter().map(RuleMatch::decision).max(),
    };
    if pretty {
        serde_json::to_string_pretty(&output)
    } else {
        serde_json::to_string(&output)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckOutput<'a> {
    matched_rules: &'a [RuleMatch],
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<Decision>,
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    #[test]
    fn matched_rules_render_with_the_effective_decision() {
        let matched = vec![
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["git", "status"]),
                decision: Decision::Allow,
                resolved_program: None,
                justification: None,
            },
            RuleMatch::HeuristicsRuleMatch {
                command: tokens(&["git", "status"]),
                decision: Decision::Forbidden,
            },
        ];
        assert_eq!(
            format_matches_json(&matched, false).unwrap(),
            r#"{"matchedRules":[{"prefixRuleMatch":{"matchedPrefix":["git","status"],"decision":"allow"}},{"heuristicsRuleMatch":{"command":["git","status"],"decision":"forbidden"}}],"decision":"forbidden"}"#
        );
    }

    #[test]
    fn resolved_programs_and_justifications_are_included_when_present() {
        let matched = vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git"]),
            decision: Decision::Prompt,
            resolved_program: Some(PathBuf::from("/usr/bin/git")),
            justification: Some("needs review".into()),
        }];
        let rendered = format_matches_json(&matched, false).unwrap();
        assert!(rendered.contains("\"resolvedProgram\":\"/usr/bin/git\""));
        assert!(rendered.contains("\"justification\":\"needs review\""));
    }

    #[test]
    fn no_matches_omit_the_decision() {
        assert_eq!(
            format_matches_json(&[], false).unwrap(),
            r#"{"matchedRules":[]}"#
        );
        assert_eq!(
            format_matches_json(&[], true).unwrap(),
            "{\n  \"matchedRules\": []\n}"
        );
    }
}
