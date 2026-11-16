use std::collections::{HashSet, VecDeque};

use super::helpers::normalize_loop_text;

pub const TEXT_LOOP_RING_CAP: usize = 8;
pub const TEXT_LOOP_TRIP_AT: usize = 3;
const NEAR_DUPLICATE_JACCARD: f64 = 0.8;
const NEAR_DUPLICATE_OVERLAP: f64 = 0.8;
const NEAR_DUPLICATE_MIN_WORDS: usize = 3;

pub fn near_duplicate(a: &str, b: &str) -> bool {
    let a = super::phantom::strip_inline_directives(a);
    let b = super::phantom::strip_inline_directives(b);
    let na = normalize_loop_text(&a);
    let nb = normalize_loop_text(&b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    match similarity_scores(&na, &nb) {
        Some((jaccard, overlap)) => {
            jaccard >= NEAR_DUPLICATE_JACCARD || overlap >= NEAR_DUPLICATE_OVERLAP
        }
        None => false,
    }
}

pub(crate) fn similarity_scores(na: &str, nb: &str) -> Option<(f64, f64)> {
    let wa: HashSet<&str> = na.split(' ').collect();
    let wb: HashSet<&str> = nb.split(' ').collect();
    if wa.len() < NEAR_DUPLICATE_MIN_WORDS || wb.len() < NEAR_DUPLICATE_MIN_WORDS {
        return None;
    }
    let inter = wa.intersection(&wb).count() as f64;
    let union = wa.union(&wb).count() as f64;
    let min_len = wa.len().min(wb.len()) as f64;
    let jaccard = if union > 0.0 { inter / union } else { 0.0 };
    let overlap = if min_len > 0.0 { inter / min_len } else { 0.0 };
    Some((jaccard, overlap))
}

const TRIP_LOG_EXCERPT_CHARS: usize = 240;

fn log_trip_pairs(text: &str, ring: &VecDeque<String>) {
    let current = normalize_loop_text(text);
    for prior in ring.iter() {
        let prior_norm = normalize_loop_text(prior);
        if !near_duplicate(text, prior) {
            continue;
        }
        let (jaccard, overlap) = if current == prior_norm {
            (1.0, 1.0)
        } else {
            similarity_scores(&current, &prior_norm).unwrap_or((0.0, 0.0))
        };
        tracing::debug!(
            current_words = current.split(' ').count(),
            prior_words = prior_norm.split(' ').count(),
            exact = current == prior_norm,
            jaccard = format!("{jaccard:.2}"),
            overlap = format!("{overlap:.2}"),
            current_text = %excerpt(text),
            prior_text = %excerpt(prior),
            "announcement_loop: near-duplicate pair at trip"
        );
    }
}

fn excerpt(text: &str) -> String {
    let mut out: String = text.chars().take(TRIP_LOG_EXCERPT_CHARS).collect();
    if text.chars().count() > TRIP_LOG_EXCERPT_CHARS {
        out.push('…');
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextLoopAction {
    Continue,
    Nudge,
    Abort,
}

pub const MAX_TEXT_LOOP_NUDGES: u32 = 5;

#[derive(Debug, Default)]
pub struct OutgoingTextRing {
    ring: VecDeque<String>,
    nudges: u32,
    tripped_this_turn: bool,
}

impl OutgoingTextRing {
    pub fn end_turn(&mut self) {
        if !self.tripped_this_turn {
            self.nudges = 0;
        }
        self.tripped_this_turn = false;
    }

    pub fn record_and_check(&mut self, text: &str) -> TextLoopAction {
        let comparable = super::phantom::strip_inline_directives(text);
        let stored = if comparable.trim().is_empty() {
            String::new()
        } else {
            text.to_string()
        };
        self.ring.push_back(stored);
        while self.ring.len() > TEXT_LOOP_RING_CAP {
            self.ring.pop_front();
        }
        let hits = self
            .ring
            .iter()
            .filter(|t| near_duplicate(&comparable, t))
            .count();
        if hits >= TEXT_LOOP_TRIP_AT {
            log_trip_pairs(&comparable, &self.ring);
            if !self.tripped_this_turn {
                self.tripped_this_turn = true;
                self.nudges += 1;
            }
            if self.nudges > MAX_TEXT_LOOP_NUDGES {
                tracing::warn!(
                    nudges = self.nudges,
                    max = MAX_TEXT_LOOP_NUDGES,
                    "announcement_loop: loop persisted after every nudge, aborting turn"
                );
                self.nudges = 0;
                self.tripped_this_turn = false;
                TextLoopAction::Abort
            } else {
                tracing::warn!(
                    nudges = self.nudges,
                    max = MAX_TEXT_LOOP_NUDGES,
                    "announcement_loop: near-identical outgoing text recurred, nudging"
                );
                TextLoopAction::Nudge
            }
        } else {
            TextLoopAction::Continue
        }
    }

    pub fn last_recorded(&self) -> Option<&str> {
        self.ring.back().map(String::as_str)
    }
}
