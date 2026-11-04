//! The Agentic Variation Operators.
//!
//! The evolution crate mutates candidates, but a mutation is only useful if it is
//! *driven*: the operator that is applied is chosen by what the compiler said about the
//! code the previous body produced. An error that names a missing thing is answered by
//! making the body say what is missing; a warning that names something unused is
//! answered by taking it out.
//!
//! Every operator is deterministic. The same body and the same feedback always produce
//! the same mutation, so a run can be replayed and a mutation can be compared.

use serde::{Deserialize, Serialize};

/// One thing the compiler said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// The compiler's code, for example `E0425`.
    pub code: String,
    /// What the compiler said.
    pub message: String,
    /// The line the compiler named, when it named one.
    #[serde(default)]
    pub line: Option<usize>,
}

impl Diagnostic {
    /// A diagnostic.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: None,
        }
    }

    /// The diagnostic, with a line.
    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }
}

/// What the compiler said about the code the body produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerFeedback {
    /// The compiler's exit code.
    pub exit_code: i32,
    /// The errors it reported.
    pub errors: Vec<Diagnostic>,
    /// The warnings it reported.
    pub warnings: Vec<Diagnostic>,
}

impl CompilerFeedback {
    /// Feedback that says nothing is wrong.
    pub fn clean() -> Self {
        Self {
            exit_code: 0,
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Whether the compiler reported an error.
    pub fn failed(&self) -> bool {
        !self.errors.is_empty() || self.exit_code != 0
    }
}

/// The operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    /// Say the same thing in different words.
    Paraphrase,
    /// Say what is missing.
    Expand,
    /// Leave out what is not needed.
    Compress,
    /// Put the constraints first.
    Restructure,
    /// Narrow the body to the subject that was named.
    Specialize,
    /// Take the subject out of the body.
    Generalize,
}

impl Operator {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Operator::Paraphrase => "paraphrase",
            Operator::Expand => "expand",
            Operator::Compress => "compress",
            Operator::Restructure => "restructure",
            Operator::Specialize => "specialize",
            Operator::Generalize => "generalize",
        }
    }

    /// Every operator.
    pub fn all() -> [Operator; 6] {
        [
            Operator::Paraphrase,
            Operator::Expand,
            Operator::Compress,
            Operator::Restructure,
            Operator::Specialize,
            Operator::Generalize,
        ]
    }
}

/// The operator the feedback calls for.
///
/// An error means something is missing, so the body has to say more. A warning means
/// something is not needed, so the body has to say less. A clean compile means there is
/// nothing to fix, so the body is broadened to see whether it still holds.
pub fn choose_operator(feedback: &CompilerFeedback) -> Operator {
    if !feedback.errors.is_empty() {
        return Operator::Expand;
    }
    if !feedback.warnings.is_empty() {
        return Operator::Compress;
    }
    Operator::Generalize
}

/// One mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mutation {
    /// The operator that was applied.
    pub operator: Operator,
    /// The body after the mutation.
    pub body: String,
    /// Why the operator was chosen and what it did.
    pub rationale: String,
}

/// Mutate a body under the operator the feedback calls for.
pub fn mutate(body: &str, feedback: &CompilerFeedback) -> Mutation {
    let operator = choose_operator(feedback);
    let (mutated, rationale) = apply(body, operator, feedback);
    Mutation {
        operator,
        body: mutated,
        rationale,
    }
}

/// Apply an operator to a body.
pub fn apply(body: &str, operator: Operator, feedback: &CompilerFeedback) -> (String, String) {
    let lines: Vec<&str> = body.lines().collect();
    match operator {
        Operator::Paraphrase => {
            let out: Vec<String> = lines.iter().map(|line| paraphrase(line)).collect();
            (
                out.join("\n"),
                "the wording was changed and the meaning was not".into(),
            )
        }
        Operator::Expand => {
            let mut out: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
            for error in &feedback.errors {
                out.push(format!(
                    "Ensure that {}.",
                    error.message.trim_end_matches('.')
                ));
            }
            (
                out.join("\n"),
                format!(
                    "the body now says what the {} compiler error(s) named",
                    feedback.errors.len()
                ),
            )
        }
        Operator::Compress => {
            let warned: Vec<usize> = feedback
                .warnings
                .iter()
                .filter_map(|warning| warning.line)
                .collect();
            let kept: Vec<String> = lines
                .iter()
                .enumerate()
                .filter(|(index, _)| !warned.contains(&(*index + 1)))
                .map(|(_, line)| line.to_string())
                .collect();
            (
                kept.join("\n"),
                format!(
                    "the body dropped the {} line(s) the compiler warned about",
                    warned.len()
                ),
            )
        }
        Operator::Restructure => {
            // The constraints come first; everything else keeps its order.
            let mut constraints = Vec::new();
            let mut rest = Vec::new();
            for line in &lines {
                let lower = line.to_lowercase();
                if [
                    "must ", "must not", "never ", "always ", "do not ", "don't ",
                ]
                .iter()
                .any(|marker| lower.contains(marker))
                {
                    constraints.push(line.to_string());
                } else {
                    rest.push(line.to_string());
                }
            }
            let mut out = constraints;
            out.extend(rest);
            (out.join("\n"), "the constraints come first now".into())
        }
        Operator::Specialize => {
            let subject = feedback
                .errors
                .first()
                .or_else(|| feedback.warnings.first())
                .map(|diagnostic| subject_of(&diagnostic.message));
            match subject {
                Some(subject) => {
                    let kept: Vec<String> = lines
                        .iter()
                        .filter(|line| line.to_lowercase().contains(&subject.to_lowercase()))
                        .map(|line| line.to_string())
                        .collect();
                    (
                        kept.join("\n"),
                        format!("the body now speaks only about `{subject}`"),
                    )
                }
                None => (
                    body.to_string(),
                    "there was no subject to narrow to, so the body was left alone".into(),
                ),
            }
        }
        Operator::Generalize => {
            let subject = feedback
                .errors
                .first()
                .or_else(|| feedback.warnings.first())
                .map(|diagnostic| subject_of(&diagnostic.message));
            match subject {
                Some(subject) => {
                    let kept: Vec<String> = lines
                        .iter()
                        .filter(|line| !line.to_lowercase().contains(&subject.to_lowercase()))
                        .map(|line| line.to_string())
                        .collect();
                    (
                        kept.join("\n"),
                        format!("the body no longer speaks about `{subject}`"),
                    )
                }
                None => (
                    body.to_string(),
                    "there was no subject to take out, so the body was left alone".into(),
                ),
            }
        }
    }
}

/// The subject a diagnostic is about.
///
/// The compiler names it in backticks: ``cannot find value `foo` `` is about `foo`.
fn subject_of(message: &str) -> String {
    // The compiler names the subject in backticks: ``cannot find value `foo` `` is
    // about `foo`.
    let backticked: Vec<&str> = message.split('`').collect();
    if backticked.len() >= 2 {
        return backticked[1].trim().to_string();
    }
    message
        .split_whitespace()
        .find(|word| {
            word.chars()
                .all(|character| character.is_alphanumeric() || character == '_')
        })
        .unwrap_or("")
        .to_string()
}

/// Rewrite a line in different words.
///
/// The rewrites are lexical and fixed: the same line always comes out the same way.
fn paraphrase(line: &str) -> String {
    let mut out = line.to_string();
    for (from, to) in [
        ("must not ", "is forbidden to "),
        ("must ", "is required to "),
        ("should ", "is expected to "),
        ("do not ", "is not to "),
        ("don't ", "is not to "),
        ("cannot ", "is not able to "),
    ] {
        out = out.replace(from, to);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failing() -> CompilerFeedback {
        CompilerFeedback {
            exit_code: 1,
            errors: vec![Diagnostic::new("E0425", "cannot find value `foo`")],
            warnings: Vec::new(),
        }
    }

    #[test]
    fn an_error_calls_for_an_expansion() {
        let mutation = mutate("Do the thing.", &failing());
        assert_eq!(mutation.operator, Operator::Expand);
        assert!(mutation.body.contains("cannot find value `foo`"));
    }

    #[test]
    fn a_warning_calls_for_a_compression() {
        let feedback = CompilerFeedback {
            exit_code: 0,
            errors: Vec::new(),
            warnings: vec![Diagnostic::new("unused", "unused import").at_line(2)],
        };
        let mutation = mutate("keep\ndrop\nkeep too", &feedback);
        assert_eq!(mutation.operator, Operator::Compress);
        assert_eq!(mutation.body, "keep\nkeep too");
    }

    #[test]
    fn a_clean_compile_calls_for_a_generalization() {
        let mutation = mutate("keep\ndrop", &CompilerFeedback::clean());
        assert_eq!(mutation.operator, Operator::Generalize);
    }

    #[test]
    fn the_same_feedback_gives_the_same_mutation() {
        let first = mutate("Do the thing.", &failing());
        let second = mutate("Do the thing.", &failing());
        assert_eq!(first, second);
    }

    #[test]
    fn the_paraphrase_keeps_the_meaning() {
        let (out, _) = apply(
            "You must not write to /etc",
            Operator::Paraphrase,
            &CompilerFeedback::clean(),
        );
        assert!(out.contains("forbidden"));
        assert!(!out.contains("must"));
    }

    #[test]
    fn the_restructure_puts_the_constraints_first() {
        let (out, _) = apply(
            "Some context.\nYou must be careful.\nMore context.",
            Operator::Restructure,
            &CompilerFeedback::clean(),
        );
        assert!(out.starts_with("You must be careful."));
    }

    #[test]
    fn the_specialize_narrows_the_body_to_the_subject() {
        let (out, _) = apply(
            "Handle foo carefully.\nHandle bar carefully.",
            Operator::Specialize,
            &failing(),
        );
        assert_eq!(out, "Handle foo carefully.");
    }
}
