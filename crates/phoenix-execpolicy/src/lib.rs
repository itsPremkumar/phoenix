//! Phoenix's execpolicy engine: Codex-compatible `.rules` files and command decisions.
//!
//! A policy is a set of prefix rules (keyed by the command's first token, with per-token
//! alternative lists), network rules and `host_executable` declarations. Evaluating a command
//! collects every matching rule and takes the strictest decision (`allow < prompt < forbidden`);
//! when nothing matches, a caller-supplied heuristics fallback decides. This is the same
//! behavior as Codex's `codex-execpolicy` crate, reimplemented natively.
//!
//! `.rules` files are parsed from the documented call subset (`prefix_rule`, `network_rule`,
//! `host_executable`) rather than from Starlark; see `parser` for the accepted grammar.

mod check;
mod decision;
mod error;
mod layers;
mod parser;
mod policy;
mod reasons;
mod rule;

pub use check::format_matches_json;
pub use decision::Decision;
pub use error::{Error, ErrorLocation, TextPosition};
pub use layers::{discover_rules_dirs, load_policy_from_dirs, LoadedPolicy, RulesDirs};
pub use parser::{load_policy_files, PolicyParser};
pub use policy::{Evaluation, MatchOptions, Policy};
pub use reasons::{forbidden_reason, prompt_reason, render_command};
pub use rule::{
    normalize_network_rule_host, NetworkRule, NetworkRuleProtocol, PatternToken, PrefixPattern,
    PrefixRule, RuleMatch, RuleRef,
};
