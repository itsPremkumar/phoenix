#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnIntent {
    Directive,
    Question,
    Verification,
    Incidental,
    Meta,
}

impl TurnIntent {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnIntent::Directive => "directive",
            TurnIntent::Question => "question",
            TurnIntent::Verification => "verification",
            TurnIntent::Incidental => "incidental",
            TurnIntent::Meta => "meta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnDirective {
    pub intent: TurnIntent,
    pub dispatch_verification: bool,
    pub reason: String,
    pub evidence: Vec<String>,
}

const VERIFICATION_VERBS: &[&str] = &[
    "verify", "check", "confirm", "prove", "validate", "ensure", "recheck",
];

const VERIFICATION_PHRASES: &[&str] = &["make sure", "double check", "double-check"];

const POLITE_PREFIXES: &[&str] = &[
    "please ",
    "could you ",
    "can you ",
    "would you ",
    "will you ",
    "i need you to ",
    "i want you to ",
    "you should ",
    "go ahead and ",
];

const INCIDENTAL_MARKERS: &[&str] = &[
    "failed",
    "failure",
    "error",
    "previously",
    "already",
    "before",
    "after",
    "step",
    "script",
    "command",
    "should probably",
    "might",
    "could",
    "used to",
    "was",
    "were",
    "is",
    "are",
];

const DIRECTIVE_VERBS: &[&str] = &[
    "add",
    "write",
    "fix",
    "run",
    "implement",
    "create",
    "remove",
    "delete",
    "update",
    "test",
    "refactor",
    "rename",
    "build",
    "install",
    "port",
    "port over",
    "port to",
    "generate",
    "explain",
    "show",
    "list",
    "find",
    "search",
    "apply",
    "move",
    "rename",
    "document",
    "measure",
    "benchmark",
];

const QUESTION_WORDS: &[&str] = &[
    "what", "why", "how", "when", "where", "which", "who", "is", "are", "does", "do", "can",
    "could", "should", "would",
];

const META_MARKERS: &[&str] = &[
    "who are you",
    "what are you",
    "what can you do",
    "what do you do",
    "your capabilities",
    "how do you work",
    "are you an ai",
];

fn strip_polite(sentence: &str) -> &str {
    let mut current = sentence.trim_start();
    loop {
        let mut changed = false;
        for prefix in POLITE_PREFIXES {
            if let Some(rest) = current.strip_prefix(prefix) {
                current = rest.trim_start();
                changed = true;
                break;
            }
        }
        if !changed {
            return current;
        }
    }
}

fn first_word(sentence: &str) -> String {
    sentence
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

fn is_incidental(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    INCIDENTAL_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

fn is_verification_demand(sentence: &str) -> Option<String> {
    let stripped = strip_polite(sentence);
    let lower = stripped.to_lowercase();
    for phrase in VERIFICATION_PHRASES {
        if lower.contains(phrase) {
            return Some((*phrase).to_string());
        }
    }
    let head = first_word(stripped);
    for verb in VERIFICATION_VERBS {
        if head == *verb {
            return Some((*verb).to_string());
        }
    }
    None
}

pub fn evaluate(content: &str) -> TurnDirective {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return TurnDirective {
            intent: TurnIntent::Incidental,
            dispatch_verification: false,
            reason: "the turn says nothing".to_string(),
            evidence: Vec::new(),
        };
    }

    let lower = trimmed.to_lowercase();
    if META_MARKERS.iter().any(|marker| lower.contains(marker)) {
        return TurnDirective {
            intent: TurnIntent::Meta,
            dispatch_verification: false,
            reason: "the turn asks about the agent itself".to_string(),
            evidence: Vec::new(),
        };
    }

    let sentences: Vec<&str> = trimmed
        .split('\n')
        .flat_map(|line| line.split(". "))
        .flat_map(|part| part.split(';'))
        .map(str::trim)
        .filter(|sentence| !sentence.is_empty())
        .collect();

    for sentence in &sentences {
        if let Some(evidence) = is_verification_demand(sentence) {
            let head = first_word(strip_polite(sentence));
            let asked_for = VERIFICATION_VERBS.iter().any(|verb| head == *verb)
                || VERIFICATION_PHRASES
                    .iter()
                    .any(|phrase| sentence.to_lowercase().contains(phrase));
            if asked_for {
                return TurnDirective {
                    intent: TurnIntent::Verification,
                    dispatch_verification: true,
                    reason: format!(
                        "the turn asks for a check: the sentence opens with `{evidence}`"
                    ),
                    evidence: vec![evidence],
                };
            }
        }
    }

    let mentions: Vec<String> = sentences
        .iter()
        .filter(|sentence| is_incidental(sentence))
        .filter_map(|sentence| {
            let lower = sentence.to_lowercase();
            VERIFICATION_VERBS
                .iter()
                .chain(VERIFICATION_PHRASES.iter())
                .find(|word| lower.contains(**word))
                .map(|word| (*word).to_string())
        })
        .collect();
    if !mentions.is_empty() {
        return TurnDirective {
            intent: TurnIntent::Incidental,
            dispatch_verification: false,
            reason: "the turn mentions a check but does not ask for one".to_string(),
            evidence: mentions,
        };
    }

    if trimmed.ends_with('?') {
        return TurnDirective {
            intent: TurnIntent::Question,
            dispatch_verification: false,
            reason: "the turn asks a question".to_string(),
            evidence: Vec::new(),
        };
    }
    let head = first_word(trimmed);
    if QUESTION_WORDS.contains(&head.as_str()) {
        return TurnDirective {
            intent: TurnIntent::Question,
            dispatch_verification: false,
            reason: "the turn asks a question".to_string(),
            evidence: Vec::new(),
        };
    }

    for verb in DIRECTIVE_VERBS {
        if head == *verb {
            return TurnDirective {
                intent: TurnIntent::Directive,
                dispatch_verification: false,
                reason: format!("the turn opens with the directive `{verb}`"),
                evidence: vec![(*verb).to_string()],
            };
        }
    }

    TurnDirective {
        intent: TurnIntent::Incidental,
        dispatch_verification: false,
        reason: "the turn states something without asking for anything".to_string(),
        evidence: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_to_check_dispatches_a_verification() {
        let directive = evaluate("Check that the parser handles the empty input");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn a_polite_request_to_check_dispatches_a_verification() {
        let directive = evaluate("please verify that the migration applied");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn a_make_sure_request_dispatches_a_verification() {
        let directive = evaluate("Make sure the suite is green before we push");
        assert_eq!(directive.intent, TurnIntent::Verification);
        assert!(directive.dispatch_verification);
    }

    #[test]
    fn an_incidental_mention_does_not_dispatch_a_verification() {
        let directive = evaluate("the check that the build passes is broken");
        assert_eq!(directive.intent, TurnIntent::Incidental);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_mention_of_a_past_failure_does_not_dispatch_a_verification() {
        let directive = evaluate("the verify step failed earlier, I moved on");
        assert_eq!(directive.intent, TurnIntent::Incidental);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_plain_question_is_a_question() {
        let directive = evaluate("what does the parser do with an empty file?");
        assert_eq!(directive.intent, TurnIntent::Question);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_plain_directive_is_a_directive() {
        let directive = evaluate("add a test for the empty input");
        assert_eq!(directive.intent, TurnIntent::Directive);
        assert!(!directive.dispatch_verification);
    }

    #[test]
    fn a_question_about_the_agent_is_meta() {
        let directive = evaluate("who are you?");
        assert_eq!(directive.intent, TurnIntent::Meta);
    }
}
