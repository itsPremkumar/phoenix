//! Human-readable reasons for prompt and forbidden decisions, matching Codex's wording.

use crate::execpolicy::decision::Decision;
use crate::execpolicy::policy::Evaluation;
use crate::execpolicy::rule::RuleMatch;

/// Render a command for display, quoting tokens that contain special characters.
pub fn render_command(args: &[String]) -> String {
    args.iter()
        .map(|token| quote_token(token))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_token(token: &str) -> String {
    let plain = !token.is_empty()
        && token.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '_' | '-' | '.' | '/' | '\\' | '=' | ':' | '@' | ',' | '+' | '%'
                )
        });
    if plain {
        token.to_string()
    } else {
        format!("'{}'", token.replace('\'', "'\\''"))
    }
}

/// The approval reason when a `prompt` rule (not the heuristics fallback) drove the decision.
pub fn prompt_reason(command_args: &[String], evaluation: &Evaluation) -> Option<String> {
    let command = render_command(command_args);
    let most_specific_prompt = evaluation
        .matched_rules
        .iter()
        .filter_map(|rule_match| match rule_match {
            RuleMatch::PrefixRuleMatch {
                matched_prefix,
                decision: Decision::Prompt,
                justification,
                ..
            } => Some((matched_prefix.len(), justification.as_deref())),
            _ => None,
        })
        .max_by_key(|(matched_prefix_len, _)| *matched_prefix_len);

    match most_specific_prompt {
        Some((_matched_prefix_len, Some(justification))) => {
            Some(format!("`{command}` requires approval: {justification}"))
        }
        Some((_matched_prefix_len, None)) => {
            Some(format!("`{command}` requires approval by policy"))
        }
        None => None,
    }
}

/// The rejection reason for a forbidden command; prefers the most specific matched rule and its
/// justification, falling back to the matched prefix or a generic policy message.
pub fn forbidden_reason(command_args: &[String], evaluation: &Evaluation) -> String {
    let command = render_command(command_args);
    let most_specific_forbidden = evaluation
        .matched_rules
        .iter()
        .filter_map(|rule_match| match rule_match {
            RuleMatch::PrefixRuleMatch {
                matched_prefix,
                decision: Decision::Forbidden,
                justification,
                ..
            } => Some((matched_prefix, justification.as_deref())),
            _ => None,
        })
        .max_by_key(|(matched_prefix, _)| matched_prefix.len());

    match most_specific_forbidden {
        Some((_matched_prefix, Some(justification))) => {
            format!("`{command}` rejected: {justification}")
        }
        Some((matched_prefix, None)) => {
            let prefix = render_command(matched_prefix);
            format!("`{command}` rejected: policy forbids commands starting with `{prefix}`")
        }
        None => format!("`{command}` rejected: blocked by policy"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn evaluate(matched: Vec<RuleMatch>) -> Evaluation {
        let decision = matched.iter().map(RuleMatch::decision).max().unwrap();
        Evaluation {
            decision,
            matched_rules: matched,
        }
    }

    #[test]
    fn plain_commands_render_without_quotes() {
        assert_eq!(
            render_command(&tokens(&["git", "reset", "--hard"])),
            "git reset --hard"
        );
        assert_eq!(
            render_command(&tokens(&["echo", "two words"])),
            "echo 'two words'"
        );
    }

    #[test]
    fn prompt_reasons_use_the_justification_of_the_most_specific_rule() {
        let evaluation = evaluate(vec![
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["deploy"]),
                decision: Decision::Prompt,
                resolved_program: None,
                justification: Some("production deploys need review".into()),
            },
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["deploy", "prod"]),
                decision: Decision::Prompt,
                resolved_program: None,
                justification: Some("prod deploys are dangerous".into()),
            },
        ]);
        assert_eq!(
            prompt_reason(&tokens(&["deploy", "prod", "api"]), &evaluation).unwrap(),
            "`deploy prod api` requires approval: prod deploys are dangerous"
        );
    }

    #[test]
    fn prompt_reasons_without_justification_say_by_policy() {
        let evaluation = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["deploy"]),
            decision: Decision::Prompt,
            resolved_program: None,
            justification: None,
        }]);
        assert_eq!(
            prompt_reason(&tokens(&["deploy"]), &evaluation).unwrap(),
            "`deploy` requires approval by policy"
        );
    }

    #[test]
    fn prompt_reasons_are_none_without_a_prompt_rule() {
        let evaluation = evaluate(vec![RuleMatch::HeuristicsRuleMatch {
            command: tokens(&["ls"]),
            decision: Decision::Prompt,
        }]);
        assert!(prompt_reason(&tokens(&["ls"]), &evaluation).is_none());
    }

    #[test]
    fn forbidden_reasons_prefer_justification_then_prefix_then_policy() {
        let justified = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git", "reset"]),
            decision: Decision::Forbidden,
            resolved_program: None,
            justification: Some("Use `git restore` instead".into()),
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "reset", "--hard"]), &justified),
            "`git reset --hard` rejected: Use `git restore` instead"
        );

        let bare = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git", "reset"]),
            decision: Decision::Forbidden,
            resolved_program: None,
            justification: None,
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "reset", "--hard"]), &bare),
            "`git reset --hard` rejected: policy forbids commands starting with `git reset`"
        );

        let heuristics = evaluate(vec![RuleMatch::HeuristicsRuleMatch {
            command: tokens(&["ls"]),
            decision: Decision::Forbidden,
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["ls"]), &heuristics),
            "`ls` rejected: blocked by policy"
        );
    }

    #[test]
    fn forbidden_reasons_choose_the_longest_matching_prefix() {
        let evaluation = evaluate(vec![
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["git"]),
                decision: Decision::Forbidden,
                resolved_program: None,
                justification: Some("no git at all".into()),
            },
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["git", "push"]),
                decision: Decision::Forbidden,
                resolved_program: None,
                justification: Some("no pushes".into()),
            },
        ]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "push", "origin"]), &evaluation),
            "`git push origin` rejected: no pushes"
        );
    }
}
