use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub line: Option<usize>,
}

impl Diagnostic {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            line: None,
        }
    }

    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerFeedback {
    pub exit_code: i32,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
}

impl CompilerFeedback {
    pub fn clean() -> Self {
        Self {
            exit_code: 0,
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub fn failed(&self) -> bool {
        !self.errors.is_empty() || self.exit_code != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Paraphrase,
    Expand,
    Compress,
    Restructure,
    Specialize,
    Generalize,
}

impl Operator {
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

pub fn choose_operator(feedback: &CompilerFeedback) -> Operator {
    if !feedback.errors.is_empty() {
        return Operator::Expand;
    }
    if !feedback.warnings.is_empty() {
        return Operator::Compress;
    }
    Operator::Generalize
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mutation {
    pub operator: Operator,
    pub body: String,
    pub rationale: String,
}

pub fn mutate(body: &str, feedback: &CompilerFeedback) -> Mutation {
    let operator = choose_operator(feedback);
    let (mutated, rationale) = apply(body, operator, feedback);
    Mutation {
        operator,
        body: mutated,
        rationale,
    }
}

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

fn subject_of(message: &str) -> String {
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
