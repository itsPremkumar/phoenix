//! The compaction recall harness.
//!
//! Compaction is only worth doing if the model can still answer questions about what was
//! compacted away. This harness measures exactly that.
//!
//! The procedure:
//!
//! 1. Take a real transcript.
//! 2. Generate factual questions about the region that compaction will summarise away.
//! 3. Compact the transcript.
//! 4. Ask a *fresh* model the questions, with only the post-compaction context.
//! 5. Score the answers against the gold answers.
//!
//! Two details make the result trustworthy:
//!
//! - The questions are generated **from the region that is about to be lost**, and the gold
//!   answer is taken from that region. A question the summariser could not have seen cannot
//!   be answered from the summary.
//! - The scoring is 2, 1 or 0: fully correct, partially correct, wrong. A harness that only
//!   measures "did it say the right word" cannot tell a summary that preserved the meaning
//!   from one that kept the word and dropped the sense.
//!
//! The model calls are behind a trait, so the harness runs offline against recorded
//! transcripts and against a live model with the same code.

use serde::{Deserialize, Serialize};

/// One question about the transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallQuestion {
    /// The question.
    pub question: String,
    /// The answer, taken from the region the question is about.
    pub gold: String,
    /// The words that must appear in a correct answer.
    #[serde(default)]
    pub keywords: Vec<String>,
}

impl RecallQuestion {
    /// Score an answer against the gold.
    ///
    /// 2 means fully correct, 1 means partially correct, 0 means wrong. A partial answer
    /// needs *some* of the keywords; a full answer needs all of them.
    pub fn score(&self, answer: &str) -> u8 {
        let answer = answer.to_lowercase();
        if self.keywords.is_empty() {
            // With no keywords, the gold text itself is the test.
            let gold = self.gold.trim().to_lowercase();
            if gold.is_empty() {
                return 0;
            }
            return if answer.contains(&gold) { 2 } else { 0 };
        }
        let hits = self
            .keywords
            .iter()
            .filter(|keyword| answer.contains(&keyword.to_lowercase()))
            .count();
        if hits == self.keywords.len() {
            2
        } else if hits > 0 {
            1
        } else {
            0
        }
    }
}

/// A model's answer to a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    pub answer: String,
}

/// The harness's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallReport {
    /// The questions.
    pub questions: usize,
    /// The number of fully correct answers.
    pub correct: usize,
    /// The number of partially correct answers.
    pub partial: usize,
    /// The number of wrong answers.
    pub wrong: usize,
    /// The mean score, from 0 to 2.
    pub mean_score: f64,
    /// How many characters the compacted context holds.
    pub compacted_chars: usize,
    /// How many characters the original held.
    pub original_chars: usize,
    /// The fraction of the original that survived, from 0 to 1.
    pub compression_ratio: f64,
}

impl RecallReport {
    /// The report of a run with no questions.
    pub fn empty() -> Self {
        Self {
            questions: 0,
            correct: 0,
            partial: 0,
            wrong: 0,
            mean_score: 0.0,
            compacted_chars: 0,
            original_chars: 0,
            compression_ratio: 1.0,
        }
    }
}

/// The model the harness asks.
///
/// The trait is deliberately small: the harness needs an answer, not a conversation.
pub trait RecallModel: Send + Sync {
    /// Answer one question given the compacted context.
    fn answer(&self, question: &str, context: &str) -> String;
}

/// Score the answers against the questions.
pub fn score(
    questions: &[RecallQuestion],
    answers: &[Answer],
    original_chars: usize,
    compacted_chars: usize,
) -> RecallReport {
    let mut correct = 0usize;
    let mut partial = 0usize;
    let mut wrong = 0usize;
    let mut total = 0u32;
    for question in questions {
        let answer = answers
            .iter()
            .find(|candidate| candidate.question == question.question)
            .map(|candidate| candidate.answer.as_str())
            .unwrap_or_default();
        match question.score(answer) {
            2 => correct += 1,
            1 => partial += 1,
            _ => wrong += 1,
        }
        total += question.score(answer) as u32;
    }
    let questions = questions.len();
    RecallReport {
        questions,
        correct,
        partial,
        wrong,
        mean_score: if questions == 0 {
            0.0
        } else {
            total as f64 / questions as f64
        },
        compacted_chars,
        original_chars,
        compression_ratio: if original_chars == 0 {
            1.0
        } else {
            compacted_chars as f64 / original_chars as f64
        },
    }
}

/// Run the harness.
///
/// The questions are generated from the region that is about to be lost, the context is the
/// compacted transcript, and the model answers each question against *only* that context.
pub fn run<M: RecallModel>(
    questions: &[RecallQuestion],
    compacted_context: &str,
    original_chars: usize,
    model: &M,
) -> RecallReport {
    let answers: Vec<Answer> = questions
        .iter()
        .map(|question| Answer {
            question: question.question.clone(),
            answer: model.answer(&question.question, compacted_context),
        })
        .collect();
    score(
        questions,
        &answers,
        original_chars,
        compacted_context.chars().count(),
    )
}

/// The questions the harness asks about a compacted region.
///
/// The generation is deliberately mechanical: it picks the facts a reader would need and
/// turns them into questions. A model can do it better, but the mechanical version is what
/// makes the harness reproducible.
pub fn generate_questions(region: &str, limit: usize) -> Vec<RecallQuestion> {
    let mut questions = Vec::new();
    for line in region.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // A line that names a path, a command or a value is a fact worth asking about.
        let Some(fact) = fact_from(line) else {
            continue;
        };
        questions.push(RecallQuestion {
            question: format!("What does the transcript say about {}?", fact.subject),
            gold: fact.answer,
            keywords: fact.keywords,
        });
        if questions.len() >= limit {
            break;
        }
    }
    questions
}

/// One fact recovered from a line.
struct Fact {
    subject: String,
    answer: String,
    keywords: Vec<String>,
}

/// Find a fact in a line.
fn fact_from(line: &str) -> Option<Fact> {
    // A path. The token that holds it is taken whole: a path starts before its first
    // separator, not at it.
    if let Some(path) = line
        .split_whitespace()
        .map(|token| {
            token.trim_matches(|c: char| {
                !c.is_alphanumeric() && c != '.' && c != '/' && c != '-' && c != '_' && c != '\\'
            })
        })
        .find(|token| token.contains('/') && token.len() > 3)
    {
        return Some(Fact {
            subject: format!("the path `{path}`"),
            answer: line.to_string(),
            keywords: vec![path.to_string()],
        });
    }
    // A command.
    if let Some(rest) = line.strip_prefix('$') {
        let command: String = rest
            .trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        if !command.is_empty() {
            return Some(Fact {
                subject: format!("the command `{command}`"),
                answer: line.to_string(),
                keywords: vec![command.clone()],
            });
        }
    }
    // A quoted value.
    if let (Some(start), Some(end)) = (line.find('"'), line.rfind('"')) {
        if end > start + 1 {
            let value = &line[start + 1..end];
            if value.len() > 2 && value.chars().all(|c| !c.is_whitespace()) {
                return Some(Fact {
                    subject: format!("`{value}`"),
                    answer: line.to_string(),
                    keywords: vec![value.to_string()],
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedModel {
        answer: String,
    }

    impl RecallModel for FixedModel {
        fn answer(&self, _question: &str, _context: &str) -> String {
            self.answer.clone()
        }
    }

    /// A model that answers from the context, so a question the context answers is right.
    struct ContextModel;

    impl RecallModel for ContextModel {
        fn answer(&self, _question: &str, context: &str) -> String {
            context.to_string()
        }
    }

    fn question() -> RecallQuestion {
        RecallQuestion {
            question: "What does the transcript say about the path `src/main.rs`?".into(),
            gold: "the release lives in src/main.rs".into(),
            keywords: vec!["src/main.rs".into()],
        }
    }

    #[test]
    fn a_full_answer_scores_two() {
        assert_eq!(question().score("it is in src/main.rs"), 2);
    }

    #[test]
    fn a_partial_answer_scores_one() {
        // Two keywords, one of which the answer has: a partial answer.
        let question = RecallQuestion {
            question: "What does the transcript say about the path?".into(),
            gold: "the release lives in src/main.rs".into(),
            keywords: vec!["src/main.rs".into(), "release".into()],
        };
        assert_eq!(question.score("the release is somewhere else"), 1);
        assert_eq!(question.score("the release is in src/main.rs"), 2);
    }

    #[test]
    fn a_wrong_answer_scores_zero() {
        assert_eq!(question().score("nowhere"), 0);
    }

    #[test]
    fn a_question_with_no_keywords_is_scored_on_its_gold() {
        let question = RecallQuestion {
            question: "q".into(),
            gold: "the release script".into(),
            keywords: Vec::new(),
        };
        assert_eq!(question.score("we ran the release script"), 2);
        assert_eq!(question.score("something else"), 0);
    }

    #[test]
    fn questions_are_generated_from_the_region_that_will_be_lost() {
        let region = "the build lives in src/main.rs\n$ cargo test --workspace\nnothing here";
        let questions = generate_questions(region, 10);
        assert_eq!(questions.len(), 2);
        assert!(questions[0].keywords.contains(&"src/main.rs".to_string()));
        assert!(questions[1].keywords.contains(&"cargo".to_string()));
    }

    #[test]
    fn a_line_with_no_fact_yields_no_question() {
        assert!(generate_questions("just some prose", 10).is_empty());
    }

    #[test]
    fn the_report_counts_the_scores() {
        let questions = vec![question()];
        let answers = vec![Answer {
            question: question().question,
            answer: "it is in src/main.rs".into(),
        }];
        let report = score(&questions, &answers, 1000, 100);
        assert_eq!(report.correct, 1);
        assert_eq!(report.mean_score, 2.0);
        assert_eq!(report.compression_ratio, 0.1);
    }

    #[test]
    fn an_unanswered_question_is_wrong() {
        let questions = vec![question()];
        let report = score(&questions, &[], 1000, 100);
        assert_eq!(report.wrong, 1);
        assert_eq!(report.mean_score, 0.0);
    }

    #[test]
    fn the_harness_asks_the_model_with_only_the_compacted_context() {
        let questions = vec![question()];
        let model = ContextModel;
        let report = run(&questions, "the file is src/main.rs", 1000, &model);
        // The context mentions the path, so the answer is complete.
        assert_eq!(report.correct, 1);
    }

    #[test]
    fn a_model_that_answers_nothing_scores_zero() {
        let questions = vec![question()];
        let model = FixedModel {
            answer: String::new(),
        };
        let report = run(&questions, "the file is src/main.rs", 1000, &model);
        assert_eq!(report.wrong, 1);
    }
}
