//! The rule policy: layering, command evaluation and heuristics fallback.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::execpolicy::decision::Decision;
use crate::execpolicy::error::{Error, Result};
use crate::execpolicy::rule::{
    executable_path_lookup_key, normalize_network_rule_host, NetworkRule, NetworkRuleProtocol,
    PatternToken, PrefixPattern, PrefixRule, RuleMatch, RuleRef,
};

/// Options controlling how a command is matched against the policy.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MatchOptions {
    /// Resolve absolute program paths against basename rules, gated by any `host_executable`
    /// definitions in the policy.
    pub resolve_host_executables: bool,
}

type HeuristicsFallback<'a> = Option<&'a dyn Fn(&[String]) -> Decision>;

/// The merged result of every `.rules` file plus any in-process additions.
///
/// Rules are keyed by their first token; evaluation is order-independent because the effective
/// decision is the strictest decision among all matches.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    rules_by_program: HashMap<String, Vec<RuleRef>>,
    network_rules: Vec<NetworkRule>,
    host_executables_by_name: HashMap<String, Arc<[PathBuf]>>,
}

impl Policy {
    /// An empty policy: every command falls back to the heuristics decision.
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_parts(
        rules_by_program: HashMap<String, Vec<RuleRef>>,
        network_rules: Vec<NetworkRule>,
        host_executables_by_name: HashMap<String, Arc<[PathBuf]>>,
    ) -> Self {
        Self {
            rules_by_program,
            network_rules,
            host_executables_by_name,
        }
    }

    /// Whether this policy contains no rules at all.
    pub fn is_empty(&self) -> bool {
        self.rules_by_program.is_empty()
            && self.network_rules.is_empty()
            && self.host_executables_by_name.is_empty()
    }

    pub fn rules(&self) -> &HashMap<String, Vec<RuleRef>> {
        &self.rules_by_program
    }

    pub fn network_rules(&self) -> &[NetworkRule] {
        &self.network_rules
    }

    pub fn host_executables(&self) -> &HashMap<String, Arc<[PathBuf]>> {
        &self.host_executables_by_name
    }

    /// Every `allow` prefix as a token list, sorted and deduplicated.
    pub fn get_allowed_prefixes(&self) -> Vec<Vec<String>> {
        let mut prefixes = Vec::new();
        for rules in self.rules_by_program.values() {
            for rule in rules {
                if rule.decision != Decision::Allow {
                    continue;
                }
                let mut prefix = Vec::with_capacity(rule.pattern.rest.len() + 1);
                prefix.push(rule.pattern.first.as_ref().to_string());
                prefix.extend(rule.pattern.rest.iter().map(render_pattern_token));
                prefixes.push(prefix);
            }
        }
        prefixes.sort();
        prefixes.dedup();
        prefixes
    }

    /// Append one prefix rule (used by tests and future amendment tooling).
    pub fn add_prefix_rule(&mut self, prefix: &[String], decision: Decision) -> Result<()> {
        let (first_token, rest) = prefix
            .split_first()
            .ok_or_else(|| Error::invalid_pattern("prefix cannot be empty"))?;
        let rule: RuleRef = Arc::new(PrefixRule {
            pattern: PrefixPattern {
                first: Arc::from(first_token.as_str()),
                rest: rest
                    .iter()
                    .map(|token| PatternToken::Single(token.clone()))
                    .collect::<Vec<_>>()
                    .into(),
            },
            decision,
            justification: None,
        });
        self.rules_by_program
            .entry(first_token.clone())
            .or_default()
            .push(rule);
        Ok(())
    }

    /// Append one network rule after normalizing its host.
    pub fn add_network_rule(
        &mut self,
        host: &str,
        protocol: NetworkRuleProtocol,
        decision: Decision,
        justification: Option<String>,
    ) -> Result<()> {
        let host = normalize_network_rule_host(host)?;
        if let Some(raw) = justification.as_deref() {
            if raw.trim().is_empty() {
                return Err(Error::invalid_rule("justification cannot be empty"));
            }
        }
        self.network_rules.push(NetworkRule {
            host,
            protocol,
            decision,
            justification,
        });
        Ok(())
    }

    /// Declare the absolute paths one executable basename is trusted at.
    pub fn set_host_executable_paths(&mut self, name: String, paths: Vec<PathBuf>) {
        self.host_executables_by_name.insert(name, paths.into());
    }

    /// Merge `overlay` on top of this policy; all rules are kept and the strictest decision
    /// still wins per command.
    pub fn merge_overlay(&self, overlay: &Policy) -> Policy {
        let mut rules_by_program = self.rules_by_program.clone();
        for (program, rules) in &overlay.rules_by_program {
            rules_by_program
                .entry(program.clone())
                .or_default()
                .extend(rules.iter().cloned());
        }
        let mut network_rules = self.network_rules.clone();
        network_rules.extend(overlay.network_rules.iter().cloned());
        let mut host_executables_by_name = self.host_executables_by_name.clone();
        host_executables_by_name.extend(
            overlay
                .host_executables_by_name
                .iter()
                .map(|(name, paths)| (name.clone(), paths.clone())),
        );
        Policy::from_parts(rules_by_program, network_rules, host_executables_by_name)
    }

    /// Compile the ordered network rules into allow/deny domain lists. Later rules win per
    /// host; `prompt` rules are not part of the compiled lists.
    pub fn compiled_network_domains(&self) -> (Vec<String>, Vec<String>) {
        let mut allowed = Vec::new();
        let mut denied = Vec::new();
        for rule in &self.network_rules {
            match rule.decision {
                Decision::Allow => {
                    denied.retain(|entry| entry != &rule.host);
                    upsert_domain(&mut allowed, &rule.host);
                }
                Decision::Forbidden => {
                    allowed.retain(|entry| entry != &rule.host);
                    upsert_domain(&mut denied, &rule.host);
                }
                Decision::Prompt => {}
            }
        }
        (allowed, denied)
    }

    /// Evaluate one command, falling back to `heuristics_fallback` when no rule matches.
    pub fn check<F>(&self, cmd: &[String], heuristics_fallback: &F) -> Evaluation
    where
        F: Fn(&[String]) -> Decision,
    {
        self.check_with_options(cmd, heuristics_fallback, &MatchOptions::default())
    }

    pub fn check_with_options<F>(
        &self,
        cmd: &[String],
        heuristics_fallback: &F,
        options: &MatchOptions,
    ) -> Evaluation
    where
        F: Fn(&[String]) -> Decision,
    {
        let matched_rules =
            self.matches_for_command_with_options(cmd, Some(heuristics_fallback), options);
        Evaluation::from_matches(matched_rules)
    }

    /// Evaluate several commands and aggregate every match; the strictest decision wins.
    pub fn check_multiple<Commands, F>(
        &self,
        commands: Commands,
        heuristics_fallback: &F,
    ) -> Evaluation
    where
        Commands: IntoIterator,
        Commands::Item: AsRef<[String]>,
        F: Fn(&[String]) -> Decision,
    {
        self.check_multiple_with_options(commands, heuristics_fallback, &MatchOptions::default())
    }

    pub fn check_multiple_with_options<Commands, F>(
        &self,
        commands: Commands,
        heuristics_fallback: &F,
        options: &MatchOptions,
    ) -> Evaluation
    where
        Commands: IntoIterator,
        Commands::Item: AsRef<[String]>,
        F: Fn(&[String]) -> Decision,
    {
        let mut matched_rules = Vec::new();
        for command in commands {
            matched_rules.extend(self.matches_for_command_with_options(
                command.as_ref(),
                Some(heuristics_fallback),
                options,
            ));
        }
        Evaluation::from_matches(matched_rules)
    }

    /// Every matching rule for `cmd`. Without a `heuristics_fallback` the result may be empty;
    /// with one it always contains at least the heuristics match.
    pub fn matches_for_command(
        &self,
        cmd: &[String],
        heuristics_fallback: HeuristicsFallback<'_>,
    ) -> Vec<RuleMatch> {
        self.matches_for_command_with_options(cmd, heuristics_fallback, &MatchOptions::default())
    }

    pub fn matches_for_command_with_options(
        &self,
        cmd: &[String],
        heuristics_fallback: HeuristicsFallback<'_>,
        options: &MatchOptions,
    ) -> Vec<RuleMatch> {
        let mut matched_rules = self.match_exact_rules(cmd);
        if matched_rules.is_empty() && options.resolve_host_executables {
            matched_rules = self.match_host_executable_rules(cmd);
        }
        if matched_rules.is_empty() {
            if let Some(heuristics_fallback) = heuristics_fallback {
                return vec![RuleMatch::HeuristicsRuleMatch {
                    command: cmd.to_vec(),
                    decision: heuristics_fallback(cmd),
                }];
            }
        }
        matched_rules
    }

    fn match_exact_rules(&self, cmd: &[String]) -> Vec<RuleMatch> {
        let Some(first) = cmd.first() else {
            return Vec::new();
        };
        self.rules_by_program
            .get(first)
            .map(|rules| rules.iter().filter_map(|rule| rule.matches(cmd)).collect())
            .unwrap_or_default()
    }

    fn match_host_executable_rules(&self, cmd: &[String]) -> Vec<RuleMatch> {
        let Some(first) = cmd.first() else {
            return Vec::new();
        };
        let program = PathBuf::from(first);
        if !program.is_absolute() {
            return Vec::new();
        }
        let Some(basename) = executable_path_lookup_key(&program) else {
            return Vec::new();
        };
        let Some(rules) = self.rules_by_program.get(&basename) else {
            return Vec::new();
        };
        if let Some(paths) = self.host_executables_by_name.get(&basename) {
            if !paths.iter().any(|path| path == &program) {
                return Vec::new();
            }
        }
        let mut basename_command = Vec::with_capacity(cmd.len());
        basename_command.push(basename);
        basename_command.extend(cmd.iter().skip(1).cloned());
        rules
            .iter()
            .filter_map(|rule| rule.matches(&basename_command))
            .map(|rule_match| rule_match.with_resolved_program(&program))
            .collect()
    }
}

fn upsert_domain(entries: &mut Vec<String>, host: &str) {
    entries.retain(|entry| entry != host);
    entries.push(host.to_string());
}

fn render_pattern_token(token: &PatternToken) -> String {
    match token {
        PatternToken::Single(value) => value.clone(),
        PatternToken::Alts(alternatives) => format!("[{}]", alternatives.join("|")),
    }
}

/// The effective decision for one command together with every rule that matched.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluation {
    pub decision: Decision,
    pub matched_rules: Vec<RuleMatch>,
}

impl Evaluation {
    /// Whether a real policy rule (not the heuristics fallback) matched.
    pub fn is_match(&self) -> bool {
        self.matched_rules
            .iter()
            .any(|rule_match| !matches!(rule_match, RuleMatch::HeuristicsRuleMatch { .. }))
    }

    /// Caller is responsible for ensuring `matched_rules` is non-empty; every `check*` path
    /// guarantees it through the heuristics fallback.
    fn from_matches(matched_rules: Vec<RuleMatch>) -> Self {
        let decision = matched_rules
            .iter()
            .map(RuleMatch::decision)
            .max()
            .expect("invariant: matched rules must be non-empty");
        Self {
            decision,
            matched_rules,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn allow_all(_: &[String]) -> Decision {
        Decision::Allow
    }

    fn prompt_all(_: &[String]) -> Decision {
        Decision::Prompt
    }

    #[test]
    fn unmatched_commands_use_the_heuristics_fallback() {
        let policy = Policy::empty();
        let evaluation = policy.check(&tokens(&["ls"]), &prompt_all);
        assert_eq!(evaluation.decision, Decision::Prompt);
        assert!(!evaluation.is_match());
        assert_eq!(
            evaluation.matched_rules,
            vec![RuleMatch::HeuristicsRuleMatch {
                command: tokens(&["ls"]),
                decision: Decision::Prompt,
            }]
        );
    }

    #[test]
    fn a_policy_match_overrides_the_heuristics_fallback() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["ls"]), Decision::Allow)
            .unwrap();
        // The fallback would forbid, but the matched allow rule is the whole evaluation:
        // the fallback only renders a decision when *no* rule matched.
        let evaluation = policy.check(&tokens(&["ls", "-la"]), &|_: &[String]| Decision::Forbidden);
        assert_eq!(evaluation.decision, Decision::Allow);
        assert!(evaluation.is_match());
    }

    #[test]
    fn strictest_decision_wins_across_matched_rules() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "reset"]), Decision::Forbidden)
            .unwrap();
        let evaluation = policy.check(&tokens(&["git", "reset", "--hard"]), &allow_all);
        assert_eq!(evaluation.decision, Decision::Forbidden);
        assert_eq!(evaluation.matched_rules.len(), 2);
    }

    #[test]
    fn multiple_commands_aggregate_to_the_strictest_decision() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["cargo", "test"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["rm"]), Decision::Forbidden)
            .unwrap();
        let commands = vec![tokens(&["cargo", "test"]), tokens(&["rm", "-rf", "/"])];
        let evaluation = policy.check_multiple(commands, &prompt_all);
        assert_eq!(evaluation.decision, Decision::Forbidden);
        assert_eq!(evaluation.matched_rules.len(), 2);
    }

    #[test]
    fn empty_prefixes_and_empty_commands_are_handled() {
        let mut policy = Policy::empty();
        let error = policy.add_prefix_rule(&[], Decision::Allow).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid pattern element: prefix cannot be empty"
        );
        assert!(policy.matches_for_command(&[], None).is_empty());
    }

    #[test]
    fn allowed_prefixes_are_sorted_and_deduplicated() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "log"]), Decision::Forbidden)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["cargo", "test"]), Decision::Allow)
            .unwrap();
        assert_eq!(
            policy.get_allowed_prefixes(),
            vec![tokens(&["cargo", "test"]), tokens(&["git", "status"])]
        );
    }

    #[test]
    fn network_rules_compile_with_last_wins_ordering() {
        let mut policy = Policy::empty();
        policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "blocked.test",
                NetworkRuleProtocol::Https,
                Decision::Prompt,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "denied.test",
                NetworkRuleProtocol::Http,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        let (allowed, denied) = policy.compiled_network_domains();
        assert_eq!(allowed, vec!["example.com"]);
        assert_eq!(denied, vec!["denied.test"]);
    }

    #[test]
    fn network_rules_reject_empty_justifications() {
        let mut policy = Policy::empty();
        let error = policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                Some("  ".into()),
            )
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid rule: justification cannot be empty"
        );
    }

    #[test]
    fn absolute_paths_resolve_basename_rules_when_enabled() {
        let absolute = if cfg!(windows) {
            r"C:\tools\git.exe"
        } else {
            "/usr/bin/git"
        };
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        let command = vec![absolute.to_string(), "status".to_string()];
        let options = MatchOptions {
            resolve_host_executables: true,
        };

        // Without resolution the literal first token has no rules.
        assert!(policy.matches_for_command(&command, None).is_empty());
        let matched = policy.matches_for_command_with_options(&command, None, &options);
        assert_eq!(matched.len(), 1);
        match &matched[0] {
            RuleMatch::PrefixRuleMatch {
                resolved_program,
                matched_prefix,
                ..
            } => {
                assert_eq!(
                    resolved_program.as_deref(),
                    Some(PathBuf::from(absolute).as_path())
                );
                assert_eq!(matched_prefix, &tokens(&["git", "status"]));
            }
            other => panic!("expected a prefix rule match, got {other:?}"),
        }
    }

    #[test]
    fn host_executable_paths_gate_basename_resolution() {
        let declared = if cfg!(windows) {
            r"C:\tools\git.exe"
        } else {
            "/usr/bin/git"
        };
        let other = if cfg!(windows) {
            r"D:\evil\git.exe"
        } else {
            "/opt/evil/git"
        };
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        policy.set_host_executable_paths(
            crate::execpolicy::rule::executable_lookup_key("git"),
            vec![PathBuf::from(declared)],
        );
        let options = MatchOptions {
            resolve_host_executables: true,
        };
        assert_eq!(
            policy
                .matches_for_command_with_options(
                    &vec![declared.to_string(), "status".into()],
                    None,
                    &options
                )
                .len(),
            1
        );
        assert!(policy
            .matches_for_command_with_options(
                &vec![other.to_string(), "status".into()],
                None,
                &options
            )
            .is_empty());
    }

    #[test]
    fn identical_host_executable_names_replace_each_other() {
        let mut policy = Policy::empty();
        let first = if cfg!(windows) {
            r"C:\a\git.exe"
        } else {
            "/a/git"
        };
        let second = if cfg!(windows) {
            r"C:\b\git.exe"
        } else {
            "/b/git"
        };
        policy.set_host_executable_paths("git".into(), vec![PathBuf::from(first)]);
        policy.set_host_executable_paths("git".into(), vec![PathBuf::from(second)]);
        assert_eq!(
            policy
                .host_executables()
                .get("git")
                .map(|paths| paths.len()),
            Some(1)
        );
    }
}
