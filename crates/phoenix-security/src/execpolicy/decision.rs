//! Rule decisions, ordered from most permissive to most restrictive.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::execpolicy::error::Error;

/// What a matching rule (or the heuristics fallback) decides for a command.
///
/// The derived ordering is significant: `Allow < Prompt < Forbidden`, so the maximum over all
/// matching rules is the strictest decision (Codex parity).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    /// The command may run without further approval.
    Allow,
    /// The command requires explicit approval.
    Prompt,
    /// The command is blocked without further consideration.
    Forbidden,
}

impl Decision {
    /// Parse a `.rules` decision literal.
    pub fn parse(raw: &str) -> Result<Self, Error> {
        match raw {
            "allow" => Ok(Self::Allow),
            "prompt" => Ok(Self::Prompt),
            "forbidden" => Ok(Self::Forbidden),
            other => Err(Error::invalid_decision(other)),
        }
    }
}

impl fmt::Display for Decision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let raw = match self {
            Self::Allow => "allow",
            Self::Prompt => "prompt",
            Self::Forbidden => "forbidden",
        };
        formatter.write_str(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_parse_from_their_literals() {
        assert_eq!(Decision::parse("allow").unwrap(), Decision::Allow);
        assert_eq!(Decision::parse("prompt").unwrap(), Decision::Prompt);
        assert_eq!(Decision::parse("forbidden").unwrap(), Decision::Forbidden);
    }

    #[test]
    fn invalid_decisions_report_the_codex_message() {
        let error = Decision::parse("deny").unwrap_err();
        assert_eq!(error.to_string(), "invalid decision: deny");
    }

    #[test]
    fn strictest_decision_is_the_maximum() {
        let mut decisions = [Decision::Prompt, Decision::Allow, Decision::Forbidden];
        decisions.sort();
        assert_eq!(
            decisions,
            [Decision::Allow, Decision::Prompt, Decision::Forbidden]
        );
        assert_eq!(
            decisions.iter().copied().max().unwrap(),
            Decision::Forbidden
        );
    }

    #[test]
    fn decisions_render_lowercase_in_json() {
        assert_eq!(
            serde_json::to_string(&Decision::Allow).unwrap(),
            "\"allow\""
        );
        assert_eq!(
            serde_json::to_string(&Decision::Forbidden).unwrap(),
            "\"forbidden\""
        );
    }
}
