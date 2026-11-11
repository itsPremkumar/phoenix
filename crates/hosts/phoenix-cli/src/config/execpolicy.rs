//! `phoenix execpolicy` — hidden rule-checking tooling (Codex parity).
//!
//! `check` loads the named `.rules` files, evaluates one command against them, and prints the
//! same JSON shape as `codex execpolicy check`: the matched rules plus the strictest decision,
//! with `decision` omitted when nothing matched.

use anyhow::Result;

use crate::cli::{ExecPolicyCheckArgs, ExecpolicyArgs, ExecpolicySubcommand};

pub fn run(args: &ExecpolicyArgs) -> Result<()> {
    match &args.command {
        ExecpolicySubcommand::Check(check) => {
            let json = check_json(check)?;
            println!("{json}");
            Ok(())
        }
    }
}

/// Evaluate one command against the named policy files and render the check JSON.
fn check_json(args: &ExecPolicyCheckArgs) -> Result<String> {
    let policy = phoenix_security::execpolicy::load_policy_files(&args.rules)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let matched_rules = policy.matches_for_command_with_options(
        &args.command,
        /*heuristics_fallback*/ None,
        &phoenix_security::execpolicy::MatchOptions {
            resolve_host_executables: args.resolve_host_executables,
        },
    );
    phoenix_security::execpolicy::format_matches_json(&matched_rules, args.pretty)
        .map_err(|error| anyhow::anyhow!("cannot render execpolicy decision: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_args(rules: Vec<std::path::PathBuf>, command: &[&str]) -> ExecPolicyCheckArgs {
        ExecPolicyCheckArgs {
            rules,
            pretty: false,
            resolve_host_executables: false,
            command: command.iter().map(|token| token.to_string()).collect(),
        }
    }

    #[test]
    fn check_prints_matched_rules_and_the_strictest_decision() {
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("project.rules");
        std::fs::write(
            &rules,
            r#"
prefix_rule(pattern = ["git"], decision = "forbidden", justification = "no git")
prefix_rule(pattern = ["git", "status"], decision = "allow")
"#,
        )
        .unwrap();

        let json = check_json(&check_args(vec![rules], &["git", "status"])).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"matchedRules":["#,
                r#"{"prefixRuleMatch":{"matchedPrefix":["git"],"decision":"forbidden","justification":"no git"}},"#,
                r#"{"prefixRuleMatch":{"matchedPrefix":["git","status"],"decision":"allow"}}],"#,
                r#""decision":"forbidden"}"#
            )
        );
    }

    #[test]
    fn check_without_a_match_omits_the_decision() {
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("project.rules");
        std::fs::write(&rules, "prefix_rule(pattern = [\"git\", \"status\"])\n").unwrap();

        let json = check_json(&check_args(vec![rules], &["ls", "-la"])).unwrap();
        assert_eq!(json, r#"{"matchedRules":[]}"#);
    }

    #[test]
    fn check_reports_read_and_parse_failures() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.rules");
        let error = check_json(&check_args(vec![missing], &["ls"])).unwrap_err();
        assert!(error.to_string().contains("failed to read policy at"));

        let broken = dir.path().join("broken.rules");
        std::fs::write(&broken, "prefix_rule(pattern = [\"ls\"]\n").unwrap();
        let error = check_json(&check_args(vec![broken], &["ls"])).unwrap_err();
        assert!(error.to_string().contains("broken.rules:2:1:"));
    }
}
