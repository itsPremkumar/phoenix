use regex::Regex;
use std::sync::LazyLock;

use super::phantom_lang;

pub fn has_phantom_tool_intent_no_tools(text: &str) -> bool {
    let cleaned = strip_inline_directives(text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lang = phantom_lang::detect_language(trimmed);
    let too_short_for_phrases = trimmed.len() < 20;

    for window in [prose_lead_in(trimmed), prose_tail(trimmed)] {
        if window.is_empty() {
            continue;
        }
        if matches_work_announcement(window) {
            return true;
        }
        if matches_now_gerund(window) {
            return true;
        }
        if matches_plan_announcement(window) {
            return true;
        }
        if matches_participle_object(window) {
            return true;
        }
        if too_short_for_phrases {
            continue;
        }
        let lower = window.to_lowercase();
        if has_intent_phrase(&lower) {
            return true;
        }
        if has_past_tense_action_claim(&lower, &lang.action_verbs) {
            return true;
        }
    }
    false
}

fn prose_tail(text: &str) -> &str {
    const TAIL_LINES: usize = 5;
    let lines: Vec<&str> = text.lines().collect();
    let first_kept = lines
        .iter()
        .enumerate()
        .rev()
        .take(TAIL_LINES)
        .take_while(|(_, line)| !is_structural_line(line))
        .map(|(idx, _)| idx)
        .last();
    let Some(first_kept) = first_kept else {
        return "";
    };
    let offset: usize = lines[..first_kept].iter().map(|l| l.len() + 1).sum();
    text[offset.min(text.len())..].trim()
}

pub(crate) fn has_past_tense_action_claim(lower: &str, action_verbs: &[String]) -> bool {
    for raw_sentence in lower.split(['.', '\n', '!']) {
        let normalized = raw_sentence.replace('\u{2019}', "'");
        let s = normalized.trim();
        if s.is_empty() || s.len() > 80 {
            continue;
        }
        let words: Vec<&str> = s
            .split_whitespace()
            .take(4)
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
            .collect();
        for verb in action_verbs {
            if let Some(pos) = words.iter().position(|w| w == verb) {
                const AUX: &[&str] = &[
                    "is", "are", "was", "were", "been", "be", "being", "gets", "get", "got", "i'm",
                    "im", "am", "we're", "you're", "they're", "it's", "youre", "theyre", "its",
                    "he's", "she's", "hes", "shes", "that's", "there's", "what's", "thats",
                    "theres", "whats", "isn't", "aren't", "wasn't", "weren't", "isnt", "arent",
                    "wasnt", "werent", "está", "están", "foi", "é", "est", "sont",
                ];
                let passive = pos > 0 && AUX.contains(&words[pos - 1]);
                if !passive {
                    return true;
                }
            }
        }
    }
    false
}

pub fn has_investigative_intent(text: &str) -> bool {
    let lower = text.to_lowercase();
    lang_intent_match_any(&lower)
}

pub fn has_forward_intent_post_success(text: &str) -> bool {
    let cleaned = strip_inline_directives(text);
    let trimmed = cleaned.trim();
    if trimmed.len() < 20 {
        return false;
    }
    if prose_tail(trimmed).contains('?')
        && !matches_work_announcement(trimmed)
        && !matches_now_gerund(trimmed)
    {
        return false;
    }
    for window in [prose_lead_in(trimmed), prose_tail(trimmed)] {
        if window.is_empty() {
            continue;
        }
        let lower = window.to_lowercase();
        if has_intent_phrase(&lower)
            || matches_work_announcement(window)
            || matches_now_gerund(window)
        {
            return true;
        }
    }
    false
}

pub(crate) fn strip_inline_directives(text: &str) -> String {
    static DIRECTIVE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<<[^<>\n]{1,120}>>").expect("directive regex"));
    DIRECTIVE_RE.replace_all(text, "").into_owned()
}

pub fn mentions_registered_tool(text: &str, tool_names: &[String]) -> bool {
    let lower = text.to_lowercase();
    for name in tool_names {
        let bare = !name.contains('_');
        let mut from = 0;
        while let Some(rel) = lower[from..].find(name.as_str()) {
            let start = from + rel;
            let end = start + name.len();
            let before_ok = start == 0
                || !lower[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
            let after_ok = end == lower.len()
                || !lower[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
            if before_ok && after_ok && (!bare || bare_name_in_tool_context(&lower, start, end)) {
                return true;
            }
            from = end;
        }
    }
    false
}

fn bare_name_in_tool_context(lower: &str, start: usize, end: usize) -> bool {
    let before = &lower[..start];
    if matches!(before.chars().next_back(), Some('`') | Some('/')) {
        return true;
    }

    let after = lower[end..].trim_start();
    let next_word: String = after.chars().take_while(|c| c.is_alphanumeric()).collect();
    let words: Vec<String> = before
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .rev()
        .take(3)
        .map(str::to_string)
        .collect();

    phantom_lang::all_langs().iter().any(|lang| {
        if !next_word.is_empty() && lang.tool_nouns.iter().any(|n| n == &next_word) {
            return true;
        }
        let is_marker = |single: Option<&String>, pair_tail: Option<&String>| -> bool {
            let Some(w) = single else { return false };
            if lang.tool_use_markers.iter().any(|m| m == w) {
                return true;
            }
            pair_tail.is_some_and(|prev| {
                let pair = format!("{prev} {w}");
                lang.tool_use_markers.iter().any(|m| m == &pair)
            })
        };
        if is_marker(words.first(), words.get(1)) {
            return true;
        }
        words
            .first()
            .is_some_and(|w| lang.tool_name_determiners.iter().any(|d| d == w))
            && is_marker(words.get(1), words.get(2))
    })
}

const SIDE_EFFECT_CATEGORIES: &[&[&str]] = &[
    &[
        "shipped",
        "released",
        "release complete",
        "release is shipped",
        "release was completed",
        "release is done",
    ],
    &[
        "pushed to origin",
        "pushed to remote",
        "tag pushed",
        "pushed (",
        "push status",
        "git push",
    ],
    &[
        "tag created",
        "created and pushed",
        "tagged v",
        "tag `v",
        "created` and pushed",
    ],
    &[
        "bumped to",
        "version bump",
        "version bumped",
        "cargo.toml bumped",
        "bumped cargo",
    ],
    &[
        "changelog updated",
        "changelog entry",
        "entry inserted",
        "new entry inserted",
    ],
    &[
        "posts appended",
        "posts appended to",
        "release posts",
        "published to",
        "posted to",
    ],
];

pub fn count_unbacked_side_effect_claims(text: &str) -> usize {
    let lower = text.to_lowercase();
    SIDE_EFFECT_CATEGORIES
        .iter()
        .filter(|category| category.iter().any(|phrase| lower.contains(phrase)))
        .count()
}

pub fn claims_unbacked_side_effects(text: &str) -> bool {
    count_unbacked_side_effect_claims(text) >= 2
}

pub fn claims_unbacked_media_result(text: &str) -> bool {
    if text.contains("<<IMG:") || text.contains("<<VID:") {
        return false;
    }
    let lower = text.to_lowercase();
    let claims_delivery = phantom_lang::all_langs()
        .iter()
        .flat_map(|l| l.media_delivery_phrases.iter())
        .any(|p| lower.contains(p.as_str()));
    let is_visual = phantom_lang::all_langs()
        .iter()
        .flat_map(|l| l.media_context_words.iter())
        .any(|w| lower.contains(w.as_str()));
    claims_delivery && is_visual
}

pub fn count_intent_line_starts(text: &str) -> usize {
    let lang = phantom_lang::detect_language(text);
    if lang.line_start_re.is_empty() {
        return 0;
    }
    let re = Regex::new(&lang.line_start_re).unwrap_or_else(|_| {
        Regex::new(r"$^").unwrap()
    });
    re.find_iter(text).count()
}

pub const STUCK_INTENT_LOOP_THRESHOLD: usize = 3;

pub fn max_repeated_intent_line(text: &str) -> usize {
    let lang = phantom_lang::detect_language(text);
    if lang.line_start_re.is_empty() {
        return 0;
    }
    let Ok(re) = Regex::new(&lang.line_start_re) else {
        return 0;
    };
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut max = 0;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if re.find(trimmed).map(|m| m.start() == 0).unwrap_or(false) {
            let norm = trimmed
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let c = counts.entry(norm).or_insert(0);
            *c += 1;
            max = max.max(*c);
        }
    }
    max
}

pub fn is_stuck_in_intent_loop(text: &str) -> bool {
    max_repeated_intent_line(text) >= STUCK_INTENT_LOOP_THRESHOLD
}

fn max_lang_regex_count(
    lower: &str,
    regex_of: impl Fn(&phantom_lang::LangConfig) -> &str,
) -> usize {
    phantom_lang::all_langs()
        .iter()
        .filter_map(|lang| {
            let re = regex_of(lang);
            (!re.is_empty())
                .then(|| Regex::new(re).ok().map(|r| r.find_iter(lower).count()))
                .flatten()
        })
        .max()
        .unwrap_or(0)
}

fn any_lang_regex_match(text: &str, regex_of: impl Fn(&phantom_lang::LangConfig) -> &str) -> bool {
    phantom_lang::all_langs().iter().any(|lang| {
        let re = regex_of(lang);
        !re.is_empty() && Regex::new(re).map(|r| r.is_match(text)).unwrap_or(false)
    })
}

pub fn has_phantom_tool_intent(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 40 {
        return false;
    }
    let lower = trimmed.to_lowercase();

    if max_lang_regex_count(&lower, |l| &l.now_imperative_re) >= 2 {
        return true;
    }

    if max_lang_regex_count(&lower, |l| &l.numbered_steps_re) >= 2 {
        return true;
    }

    if max_lang_regex_count(&lower, |l| &l.past_tense_standalone_re) >= 2 {
        return true;
    }

    if phantom_lang::all_langs()
        .iter()
        .any(|l| lang_completion_match(&lower, &l.completion_claims))
    {
        return true;
    }

    if any_lang_regex_match(trimmed, |l| &l.gerund_re) {
        return true;
    }

    if any_lang_regex_match(trimmed, |l| &l.trailing_colon_re) {
        return true;
    }

    if lang_intent_match_any(&lower) {
        let path = any_lang_regex_match(trimmed, |l| &l.path_re)
            || any_lang_regex_match(trimmed, |l| &l.ext_re)
            || any_lang_regex_match(trimmed, |l| &l.backtick_code_re);
        if path {
            return true;
        }
    }

    false
}

fn lang_intent_match(lower: &str, phrases: &[String]) -> bool {
    phrases.iter().any(|p| lower.contains(p.as_str()))
}

fn matches_generic_intent(lower: &str) -> bool {
    phantom_lang::all_langs().iter().any(|lang| {
        if lang.generic_intent_re.is_empty() {
            return false;
        }
        let Ok(re) = Regex::new(&lang.generic_intent_re) else {
            return false;
        };
        re.captures_iter(lower).any(|caps| {
            caps.get(1).is_some_and(|verb| {
                let verb = verb.as_str();
                !lang
                    .intent_verb_exclusions
                    .iter()
                    .any(|excluded| excluded == verb)
            })
        })
    })
}

fn has_intent_phrase(lower: &str) -> bool {
    lang_intent_match_any(lower) || matches_generic_intent(lower)
}

fn lang_intent_match_any(lower: &str) -> bool {
    phantom_lang::all_langs()
        .iter()
        .any(|lang| lang_intent_match(lower, &lang.intent_phrases))
}

pub(crate) fn matches_work_announcement(lead: &str) -> bool {
    let lead = strip_inline_directives(lead);
    let lead = lead.trim();
    phantom_lang::all_langs().iter().any(|lang| {
        !lang.work_announcement_re.is_empty()
            && Regex::new(&lang.work_announcement_re)
                .map(|re| announcement_matches_anywhere(&re, lead))
                .unwrap_or(false)
    })
}

fn announcement_clause_starts(lead: &str) -> Vec<usize> {
    let mut starts: Vec<usize> = vec![0];
    let mut after_ender = false;
    for (idx, ch) in lead.char_indices() {
        if after_ender && !ch.is_whitespace() {
            starts.push(idx);
            after_ender = false;
        }
        if matches!(ch, '.' | '!' | '?' | '\n' | '…' | '—' | '–' | ':' | ';') {
            after_ender = true;
        }
    }
    starts
}

fn announcement_candidate_slices(lead: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for &start in &announcement_clause_starts(lead) {
        let suffix = &lead[start..];
        out.push(suffix);
        let window_end = suffix
            .char_indices()
            .take_while(|(i, _)| *i <= 48)
            .last()
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        if let Some(comma) = suffix[..window_end].find(", ") {
            out.push(&suffix[comma + 2..]);
        }
    }
    out
}

fn announcement_matches_anywhere(re: &Regex, lead: &str) -> bool {
    announcement_candidate_slices(lead)
        .iter()
        .any(|slice| re.is_match(slice))
}

pub(crate) fn matches_now_gerund(text: &str) -> bool {
    let text = strip_inline_directives(text);
    phantom_lang::all_langs().iter().any(|lang| {
        !lang.gerund_re.is_empty()
            && Regex::new(&lang.gerund_re)
                .map(|re| re.is_match(&text))
                .unwrap_or(false)
    })
}

pub(crate) fn matches_plan_announcement(text: &str) -> bool {
    let text = strip_inline_directives(text);
    let text = text.trim();
    phantom_lang::all_langs().iter().any(|lang| {
        !lang.plan_announcement_re.is_empty()
            && Regex::new(&lang.plan_announcement_re)
                .map(|re| re.is_match(text))
                .unwrap_or(false)
    })
}

pub(crate) fn matches_participle_object(text: &str) -> bool {
    let text = strip_inline_directives(text);
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    phantom_lang::all_langs().iter().any(|lang| {
        !lang.participle_object_re.is_empty()
            && Regex::new(&lang.participle_object_re)
                .map(|re| {
                    announcement_candidate_slices(text).iter().any(|slice| {
                        re.captures(slice).is_some_and(|caps| {
                            tail_reads_as_announcement(
                                caps.get(1).map_or("", |m| m.as_str()),
                                &lang.announcement_tail_words,
                            )
                        })
                    })
                })
                .unwrap_or(false)
    })
}

fn tail_reads_as_announcement(tail: &str, closed: &[String]) -> bool {
    let tail = tail.trim_start();
    if tail.is_empty() {
        return true;
    }
    if matches!(tail.chars().next(), Some(',' | ':' | ';' | '…' | '(')) {
        return true;
    }
    let head: String = tail
        .chars()
        .take_while(|c| c.is_alphabetic() || c.is_ascii_digit() || *c == '\'')
        .collect();
    if head.is_empty() {
        return true;
    }
    closed.iter().any(|w| w == &head.to_lowercase())
}

fn lang_completion_match(lower: &str, claims: &[String]) -> bool {
    claims.iter().any(|c| lower.contains(c.as_str()))
}

fn is_structural_line(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```")
        || (t.starts_with('|') && t.contains('|'))
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("• ")
        || (t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.contains(". "))
}

fn prose_lead_in(text: &str) -> &str {
    let mut byte_offset: usize = 0;
    for (idx, line) in text.lines().enumerate() {
        if is_structural_line(line) {
            return text[..byte_offset].trim_end();
        }
        if idx >= 6 {
            break;
        }
        byte_offset += line.len() + 1;
    }
    text
}

pub fn is_analysis_intent(text: &str) -> bool {
    let lower = text.to_lowercase();
    let body = lower.rsplit('\n').next().unwrap_or(&lower);
    let head: String = body.chars().take(200).collect();
    let leading_word = |w: &str| -> bool {
        let needle = format!(" {w} ");
        if head.starts_with(&format!("{w} ")) {
            return true;
        }
        head.contains(&needle)
    };
    const ANALYSIS_VERBS: &[&str] = &[
        "audit",
        "review",
        "compare",
        "explain",
        "summarise",
        "summarize",
        "check",
        "describe",
        "analyse",
        "analyze",
        "find",
        "look up",
        "look at",
        "what does",
        "how does",
        "why does",
        "what is",
        "what are",
        "tell me",
        "show me",
        "investigate",
        "diagnose",
    ];
    ANALYSIS_VERBS.iter().any(|v| leading_word(v))
}

const BARE_COMPLETION_PHRASES: &[&str] = &[
    "done",
    "all done",
    "ready",
    "all ready",
    "ready to go",
    "good to go",
    "finished",
    "all finished",
    "complete",
    "completed",
    "task complete",
    "task completed",
    "all set",
    "all good",
    "taken care of",
    "handled",
    "sorted",
    "there you go",
    "here you go",
];

pub fn is_bare_completion_only(text: &str) -> bool {
    let cleaned = strip_inline_directives(text);
    if cleaned.contains("```") {
        return false;
    }
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > 48 {
        return false;
    }
    let normalized: String = trimmed
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    BARE_COMPLETION_PHRASES.contains(&normalized.as_str())
}

pub fn is_delivery_intent(text: &str) -> bool {
    let lower = text.to_lowercase();
    let body = lower.trim_start();
    let body = if body.starts_with('[') {
        body.split_once(']')
            .map(|x| x.1)
            .unwrap_or(body)
            .trim_start()
    } else {
        body
    };
    const QUESTION_OPENERS: &[&str] = &[
        "did ", "do ", "does ", "is ", "are ", "was ", "were ", "have ", "has ", "had ", "can ",
        "could ", "will ", "would ", "should ", "what ", "where ", "when ", "why ", "how ",
        "which ", "who ",
    ];
    if QUESTION_OPENERS.iter().any(|q| body.starts_with(q)) {
        return false;
    }
    let head: String = body.chars().take(1000).collect();
    let leading_word = |w: &str| -> bool {
        let needle = format!(" {w} ");
        head.starts_with(&format!("{w} ")) || head.contains(&needle)
    };
    const DELIVERY_VERBS: &[&str] = &[
        "create",
        "build",
        "generate",
        "write",
        "implement",
        "produce",
        "make",
        "draft",
        "compose",
        "design",
        "provide",
    ];
    DELIVERY_VERBS.iter().any(|v| leading_word(v))
}

pub fn looks_truncated_mid_sentence(text: &str) -> bool {
    let trimmed = text.trim_end();
    if trimmed.chars().count() < 40 {
        return false;
    }
    let fence_lines = trimmed
        .lines()
        .filter(|l| l.trim_start().starts_with("```"))
        .count();
    if fence_lines % 2 == 1 {
        return true;
    }
    if trimmed.ends_with("```") {
        return false;
    }
    if trimmed.ends_with('|') {
        return false;
    }
    if ends_with_url(trimmed) {
        return false;
    }
    let last = match trimmed.chars().next_back() {
        Some(c) => c,
        None => return false,
    };
    if last.is_alphanumeric() {
        return true;
    }
    if backticks_outside_fences(trimmed) % 2 == 1 {
        return true;
    }
    matches!(
        last,
        ',' | ';' | ':' | '-' | '(' | '[' | '{' | '<' | '/' | '\\' | '&' | '@' | '#' | '—' | '–'
    )
}

fn backticks_outside_fences(text: &str) -> usize {
    let mut in_fence = false;
    let mut count = 0;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence {
            count += line.bytes().filter(|&b| b == b'`').count();
        }
    }
    count
}

fn ends_with_url(text: &str) -> bool {
    let trimmed = text.trim_end();
    let boundary = trimmed
        .rfind(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '"' | '\''))
        .map(|i| trimmed.ceil_char_boundary(i + 1))
        .unwrap_or(0);
    let tail = &trimmed[boundary..];
    tail.contains("://")
}

pub fn claims_unbacked_evidence(text: &str, tool_outputs: &[String]) -> bool {
    const MIN_EVIDENCE_LINES: usize = 3;

    let evidence: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| is_evidence_line(l))
        .collect();
    if evidence.len() < MIN_EVIDENCE_LINES {
        return false;
    }
    let backed = evidence
        .iter()
        .filter(|line| tool_outputs.iter().any(|out| out.contains(**line)))
        .count();
    backed * 2 < evidence.len()
}

fn is_evidence_line(line: &str) -> bool {
    let numbered = line.split_once(':').is_some_and(|(n, rest)| {
        !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && !rest.trim().is_empty()
    });
    let marker = line.len() > 6 && line.starts_with("===") && line.ends_with("===");
    let aligned_kv = line.split_once(':').is_some_and(|(k, v)| {
        let key = k.trim_end();
        !key.is_empty()
            && k.len() > key.len()
            && key.len() <= 24
            && !key.contains(' ')
            && !v.trim().is_empty()
    });
    let column_row = line.starts_with('#')
        && line.contains("  ")
        && line[1..].chars().take_while(|c| c.is_ascii_digit()).count() >= 2;
    numbered || marker || aligned_kv || column_row
}

pub fn claims_uncalled_commands(text: &str, executed_inputs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for sentence in sentences_outside_code_spans(text) {
        if !frames_as_executed_any(&sentence.to_lowercase()) {
            continue;
        }
        for cmd in backticked_commands(sentence) {
            let head: String = cmd.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
            if head.is_empty() {
                continue;
            }
            if !executed_inputs.iter().any(|inp| inp.contains(&head)) {
                out.push(cmd);
            }
        }
    }
    out
}

pub fn asserted_facts(text: &str) -> Vec<String> {
    const MAX_FACTS: usize = 20;
    let mut out = asserted_shas(text);
    out.extend(asserted_tallies(text));
    out.extend(asserted_diagnostics(text));
    out.sort();
    out.dedup();
    out.truncate(MAX_FACTS);
    out
}

pub fn unbacked_facts(facts: &[String], known: &str) -> Vec<String> {
    facts
        .iter()
        .filter(|fact| !fact_is_backed(fact, known))
        .cloned()
        .collect()
}

#[derive(Debug)]
pub(crate) struct MixedFactViolation {
    pub(crate) branches: Vec<&'static str>,
    pub(crate) uncalled_commands: Vec<String>,
    pub(crate) unbacked_facts: Vec<String>,
    pub(crate) unbacked_actions: Vec<String>,
    pub(crate) structured_report: bool,
}

#[cfg(test)]
pub(crate) fn mixed_iteration_facts(
    text: &str,
    executed_inputs: &[String],
    tool_outputs: &[String],
    evidence: &str,
) -> Option<MixedFactViolation> {
    mixed_iteration_facts_with_history(text, executed_inputs, tool_outputs, evidence, &[])
}

pub(crate) fn mixed_iteration_facts_with_history(
    text: &str,
    executed_inputs: &[String],
    tool_outputs: &[String],
    evidence: &str,
    session_inputs: &[String],
) -> Option<MixedFactViolation> {
    if text.trim().is_empty() {
        return None;
    }
    let uncalled_commands = claims_uncalled_commands(text, executed_inputs);
    let facts = unbacked_facts(&asserted_facts(text), evidence);
    let unbacked_evidence = claims_unbacked_evidence(text, tool_outputs);
    let denials = asserted_history_denials(text);
    let mut unbacked_actions = denials_contradicted(&denials, executed_inputs);
    for contradicted in denials_contradicted(&denials, session_inputs) {
        if !unbacked_actions.contains(&contradicted) {
            unbacked_actions.push(contradicted);
        }
    }
    for identifier in asserted_produced_identifiers(text) {
        if !identifier_is_backed(&identifier, evidence) {
            unbacked_actions.push(format!(
                "{identifier} (reported as produced, absent from the evidence)"
            ));
        }
    }

    let mut branches = Vec::new();
    if !uncalled_commands.is_empty() {
        branches.push("mixed_uncalled_commands");
    }
    if !facts.is_empty() {
        branches.push("mixed_unbacked_facts");
    }
    if !unbacked_actions.is_empty() {
        branches.push("mixed_unbacked_actions");
    }
    if unbacked_evidence {
        branches.push("mixed_unbacked_evidence");
    }
    if branches.is_empty() {
        return None;
    }
    Some(MixedFactViolation {
        branches,
        uncalled_commands,
        unbacked_facts: facts,
        unbacked_actions,
        structured_report: is_structured_report(text),
    })
}

fn asserted_shas(text: &str) -> Vec<String> {
    const MIN_SHA: usize = 7;
    const MAX_SHA: usize = 40;
    let chars: Vec<char> = text.chars().collect();
    let touches_word =
        |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-');
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_hexdigit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_hexdigit() {
            i += 1;
        }
        let run: String = chars[start..i].iter().collect();
        let standalone =
            (start == 0 || !touches_word(Some(&chars[start - 1]))) && !touches_word(chars.get(i));
        if run.len() >= MIN_SHA
            && run.len() <= MAX_SHA
            && standalone
            && run.chars().any(|c| c.is_ascii_digit())
            && run.chars().any(|c| c.is_ascii_alphabetic())
        {
            out.push(run.to_ascii_lowercase());
        }
    }
    out
}

fn asserted_tallies(text: &str) -> Vec<String> {
    const KEYWORDS: [&str; 3] = ["passed", "failed", "ignored"];
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    for kw in KEYWORDS {
        let mut search = 0;
        while let Some(rel) = lower[search..].find(kw) {
            let at = search + rel;
            search = at + kw.len();
            if lower[at + kw.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            let before = lower[..at].trim_end();
            let digits: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == ',')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let plain: String = digits.chars().filter(|c| *c != ',').collect();
            if plain.is_empty() || !before.ends_with(&digits) {
                continue;
            }
            out.push(format!("{digits} {kw}"));
        }
    }
    out
}

fn asserted_diagnostics(text: &str) -> Vec<String> {
    const MAX_DIAGNOSTICS: usize = 8;
    const CODE_LEN: usize = 5;
    let chars: Vec<char> = text.chars().collect();
    let touches_word = |c: Option<&char>| {
        c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + CODE_LEN <= chars.len() {
        if chars[i] != 'E'
            || !chars[i + 1..i + CODE_LEN]
                .iter()
                .all(|c| c.is_ascii_digit())
        {
            i += 1;
            continue;
        }
        if !touches_word(i.checked_sub(1).map(|p| &chars[p]))
            && !touches_word(chars.get(i + CODE_LEN))
        {
            out.push(chars[i..i + CODE_LEN].iter().collect());
        }
        i += CODE_LEN;
    }
    out.truncate(MAX_DIAGNOSTICS);
    out
}

pub fn asserted_history_denials(text: &str) -> Vec<String> {
    const MAX_DENIALS: usize = 6;
    static DENIAL_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:no\s+`?([a-z0-9_.-]{2,40})`?\s+(?:command|call|invocation|tool)\b)",
            r"|(?:(?:never|didn'?t|did\s+not)\s+",
            r"(?:ran|run|called|call|invoked|invoke|executed|execute)\s+",
            r"`?([a-z0-9_.-]{2,40})`?)",
        ))
        .expect("denial regex is valid")
    });
    const PRONOUNS: [&str; 10] = [
        "it", "that", "this", "anything", "nothing", "them", "those", "these", "one", "any",
    ];
    let mut out = Vec::new();
    for caps in DENIAL_RE.captures_iter(text) {
        let Some(token) = caps.get(1).or_else(|| caps.get(2)) else {
            continue;
        };
        let token = token
            .as_str()
            .to_lowercase()
            .trim_end_matches(['.', '-', '_'])
            .to_string();
        if PRONOUNS.contains(&token.as_str()) {
            continue;
        }
        out.push(token);
    }
    out.sort();
    out.dedup();
    out.truncate(MAX_DENIALS);
    out
}

pub fn denials_contradicted(denials: &[String], executed_inputs: &[String]) -> Vec<String> {
    let commands: Vec<String> = executed_inputs
        .iter()
        .map(|input| extract_command_field(input).unwrap_or_else(|| input.clone()))
        .collect();
    denials
        .iter()
        .filter(|denial| {
            commands
                .iter()
                .any(|command| command_invokes(command, denial))
        })
        .cloned()
        .collect()
}

fn command_invokes(command: &str, token: &str) -> bool {
    crate::tools::bash::split_command_segments(command)
        .iter()
        .any(|segment| {
            for raw in segment.split_whitespace() {
                let word = raw.trim_matches(|c: char| c == '`' || c == '"' || c == '\'');
                if word.eq_ignore_ascii_case(token) {
                    return true;
                }
                let skippable = matches!(
                    word,
                    "sudo"
                        | "command"
                        | "exec"
                        | "nohup"
                        | "env"
                        | "do"
                        | "then"
                        | "timeout"
                        | "xargs"
                ) || word.starts_with('-')
                    || word.contains('=')
                    || (!word.is_empty() && word.chars().all(|c| c.is_ascii_digit()));
                if !skippable {
                    break;
                }
            }
            false
        })
}

pub fn ledger_tool_inputs(contents: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for content in contents {
        let mut rest = content.as_str();
        while let Some(ledger) = crate::tui::app::ledger_scan::next_ledger(rest) {
            if ledger.is_v2
                && let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(ledger.body)
            {
                for entry in entries {
                    let input = entry.get("i").map(|v| v.to_string()).or_else(|| {
                        entry.get("d").and_then(|v| v.as_str()).map(|d| {
                            d.split_once(": ")
                                .map(|(_, rest)| rest.to_string())
                                .unwrap_or_else(|| d.to_string())
                        })
                    });
                    if let Some(input) = input {
                        out.push(input);
                    }
                }
            }
            rest = &rest[ledger.end..];
        }
    }
    out
}

pub fn asserted_produced_identifiers(text: &str) -> Vec<String> {
    const MAX_IDENTIFIERS: usize = 8;
    const WINDOW: usize = 80;
    const VERBS: [&str; 7] = [
        "filed",
        "opened",
        "closed",
        "created",
        "merged",
        "reopened",
        "commented on",
    ];
    let mut out = Vec::new();
    for line in text.lines() {
        let lower = line.to_lowercase();
        for verb in VERBS {
            let mut search = 0;
            while let Some(rel) = lower[search..].find(verb) {
                let after = search + rel + verb.len();
                search = after;
                let window_end = {
                    let mut end = (after + WINDOW).min(lower.len());
                    while end < lower.len() && !lower.is_char_boundary(end) {
                        end += 1;
                    }
                    end
                };
                if after >= window_end {
                    continue;
                }
                let window = &lower[after..window_end];
                let bytes = window.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    if bytes[i] != b'#' {
                        i += 1;
                        continue;
                    }
                    let mut j = i + 1;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > i + 1 {
                        out.push(window[i..j].to_string());
                        i = j;
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out.truncate(MAX_IDENTIFIERS);
    out
}

fn identifier_is_backed(identifier: &str, known: &str) -> bool {
    let Some(digits) = identifier.strip_prefix('#') else {
        return known.contains(identifier);
    };
    known.contains(identifier)
        || known.contains(&format!("issues/{digits}"))
        || known.contains(&format!("pull/{digits}"))
        || known.contains(&format!("discussions/{digits}"))
}

pub fn claimed_artifacts(text: &str) -> Vec<String> {
    const MAX_CLAIMS: usize = 10;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !completion_cue(&trimmed.to_lowercase()) {
            continue;
        }
        let Some(name) = artifact_name(trimmed) else {
            continue;
        };
        if trimmed.contains(&format!("`{name}`")) {
            continue;
        }
        out.push(name);
    }
    out.sort();
    out.dedup();
    out.truncate(MAX_CLAIMS);
    out
}

fn completion_cue(lower: &str) -> bool {
    const CUES: [&str; 10] = [
        "(exact",
        "exact text",
        "verbatim",
        "transcribe",
        "completed",
        "work is done",
        "has been written",
        "have been written",
        "were written",
        "was written",
    ];
    CUES.iter().any(|c| lower.contains(*c))
}

fn artifact_name(line: &str) -> Option<String> {
    const EXTS: [&str; 6] = [".md", ".json", ".txt", ".csv", ".tsv", ".log"];
    const INTROS: [&str; 4] = ["of ", "in ", "into ", "from "];
    let chars: Vec<char> = line.chars().collect();
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-';
    let mut best = None;
    let mut i = 0;
    while i < chars.len() {
        if !is_name(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_name(chars[i]) {
            i += 1;
        }
        let run: String = chars[start..i].iter().collect();
        let has_ext = EXTS.iter().any(|e| run.ends_with(*e)) && run.len() > 3;
        let prefix: String = chars[..start].iter().collect::<String>().to_lowercase();
        let bare_stem =
            run.chars().any(|c| c.is_ascii_digit()) && INTROS.iter().any(|p| prefix.ends_with(*p));
        if has_ext || bare_stem {
            best = Some(run);
        }
    }
    best
}

pub fn claimed_artifact_unbacked(claim: &str, evidence: &str) -> bool {
    let strip = |s: &str| -> String {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '/' && *c != '\\')
            .collect()
    };
    let needle = strip(claim);
    !needle.is_empty() && !strip(evidence).contains(&needle)
}

fn fact_is_backed(fact: &str, known: &str) -> bool {
    if let Some(plain) = digits_of(fact) {
        return known.contains(&plain) || known.contains(&group_thousands(&plain));
    }
    known.contains(fact)
}

fn digits_of(fact: &str) -> Option<String> {
    let (digits, _keyword) = fact.split_once(' ')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == ',') {
        return None;
    }
    let plain: String = digits.chars().filter(|c| *c != ',').collect();
    (!plain.is_empty()).then_some(plain)
}

fn group_thousands(digits: &str) -> String {
    let chars: Vec<char> = digits.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

fn sentences_outside_code_spans(text: &str) -> Vec<&str> {
    let spans = code_span_ranges(text);
    let mut out = Vec::new();
    let mut start = 0;
    for (offset, c) in text.char_indices() {
        if !matches!(c, '.' | '\n' | '!' | '?') {
            continue;
        }
        if spans
            .iter()
            .any(|(open, close)| offset > *open && offset < *close)
        {
            continue;
        }
        out.push(&text[start..offset]);
        start = offset + c.len_utf8();
    }
    out.push(&text[start..]);
    out
}

fn code_span_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(open_rel) = text[cursor..].find('`') {
        let open = cursor + open_rel;
        let Some(close_rel) = text[open + 1..].find('`') else {
            break;
        };
        let close = open + 1 + close_rel;
        ranges.push((open, close));
        cursor = close + 1;
    }
    ranges
}

fn frames_as_executed_any(lower: &str) -> bool {
    phantom_lang::all_langs().iter().any(|lang| {
        lang.executed_framings
            .iter()
            .any(|m| lower.contains(m.as_str()))
    })
}

pub(crate) const KNOWN_PROGRAMS: &[&str] = &[
    "gh",
    "git",
    "cargo",
    "npm",
    "pnpm",
    "yarn",
    "make",
    "pip",
    "pip3",
    "brew",
    "rustc",
    "rustup",
    "go",
    "node",
    "python",
    "python3",
    "grep",
    "rg",
    "ls",
    "cat",
    "wc",
    "sed",
    "awk",
    "diff",
    "find",
    "head",
    "tail",
    "sort",
    "uniq",
    "jq",
    "stat",
    "date",
    "du",
    "df",
    "ps",
    "lsof",
    "uname",
    "whoami",
    "which",
    "uptime",
    "shasum",
    "sha256sum",
    "md5sum",
    "openssl",
    "curl",
    "wget",
    "dig",
    "ping",
    "ssh",
    "scp",
    "rsync",
    "systemctl",
    "journalctl",
    "docker",
    "kubectl",
    "terraform",
    "psql",
    "sqlite3",
];

fn backticked_commands(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('`') else { break };
        let span = after[..close].trim();
        rest = &after[close + 1..];
        let mut words = span.split_whitespace();
        if let Some(prog) = words.next()
            && words.next().is_some()
            && KNOWN_PROGRAMS.contains(&prog)
        {
            out.push(span.to_string());
        }
    }
    out
}

pub fn all_calls_were_null_effect(tool_inputs: &[String]) -> bool {
    !tool_inputs.is_empty() && tool_inputs.iter().all(|input| is_null_effect_call(input))
}

fn is_null_effect_call(input_json: &str) -> bool {
    let Some(command) = extract_command_field(input_json) else {
        return false;
    };
    is_null_effect_command(&command)
}

pub fn is_null_effect_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.contains("&&")
        || trimmed.contains("||")
        || trimmed.contains('|')
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains(';')
        || trimmed.contains('`')
        || trimmed.contains("$(")
    {
        return false;
    }
    if trimmed == "true" || trimmed == ":" {
        return true;
    }
    trimmed.strip_prefix("echo ").is_some_and(|rest| {
        !rest.contains('$')
    })
}

fn extract_command_field(input_json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(input_json).ok()?;
    value
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

const FILE_SEND_MARKERS: &[&str] = &[
    "send_document",
    "send_file",
    "upload_file",
    "document_url",
    "file_url",
    "media_url",
];

pub fn claims_unsent_file(text: &str, tool_inputs: &[String]) -> bool {
    if tool_inputs
        .iter()
        .any(|input| FILE_SEND_MARKERS.iter().any(|m| input.contains(m)))
    {
        return false;
    }
    let lower = text.to_lowercase();
    let claims_delivery = phantom_lang::all_langs()
        .iter()
        .flat_map(|l| l.file_delivery_phrases.iter())
        .any(|p| lower.contains(p.as_str()));
    if !claims_delivery {
        return false;
    }
    phantom_lang::all_langs()
        .iter()
        .flat_map(|l| l.file_context_words.iter())
        .any(|w| lower.contains(w.as_str()))
}

pub fn is_structured_report(text: &str) -> bool {
    let mut pipe_rows = 0usize;
    let mut separator_seen = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        pipe_rows += 1;
        let inner = trimmed.trim_start_matches('|').trim_end_matches('|');
        if inner.contains("---") && !inner.chars().any(|c| c.is_alphanumeric()) {
            separator_seen = true;
        }
    }
    if separator_seen && pipe_rows >= 3 {
        return true;
    }
    text.lines()
        .filter(|line| line.trim_start().starts_with("## "))
        .count()
        >= 2
}

pub fn is_fact_check_branch(branch: &str) -> bool {
    matches!(
        branch,
        "unbacked_facts" | "uncalled_commands" | "unbacked_evidence"
    )
}

pub fn structured_report_exempts(structured: bool, fired_branches: &[&str]) -> bool {
    structured && !fired_branches.iter().any(|b| is_fact_check_branch(b))
}

pub fn option_halt_exempts(fired_branches: &[&str]) -> bool {
    !fired_branches.iter().any(|b| is_fact_check_branch(b))
}
