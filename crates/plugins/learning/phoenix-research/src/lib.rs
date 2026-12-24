#![forbid(unsafe_code)]

pub mod council;
pub mod deep_research;
pub mod plugin;

pub use plugin::ResearchPlugin;

pub use council::{Belief, BeliefStatus, Council, CouncilEngine, Stance, Verdict};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum ResearchError {
    #[error("search failed: {0}")]
    Search(String),
    #[error("model failed: {0}")]
    Model(String),
    #[error("invalid research request: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchPass {
    Discovery,
    SpecificEvidence,
    AdversarialContradiction,
    FactVerification,
    StrategicSynthesis,
}

impl ResearchPass {
    pub fn as_str(self) -> &'static str {
        match self {
            ResearchPass::Discovery => "discovery",
            ResearchPass::SpecificEvidence => "specific_evidence",
            ResearchPass::AdversarialContradiction => "adversarial_contradiction",
            ResearchPass::FactVerification => "fact_verification",
            ResearchPass::StrategicSynthesis => "strategic_synthesis",
        }
    }

    pub fn all() -> [ResearchPass; 5] {
        [
            ResearchPass::Discovery,
            ResearchPass::SpecificEvidence,
            ResearchPass::AdversarialContradiction,
            ResearchPass::FactVerification,
            ResearchPass::StrategicSynthesis,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationStatus {
    Verified,
    Unsupported,
    Unverified,
    NotChecked,
}

impl CitationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CitationStatus::Verified => "verified",
            CitationStatus::Unsupported => "unsupported",
            CitationStatus::Unverified => "unverified",
            CitationStatus::NotChecked => "not_checked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub anchor: String,
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub pass: ResearchPass,
    pub status: CitationStatus,
    #[serde(default)]
    pub content: String,
    /// Why the page could not be read, when a read was attempted and failed.
    /// The source keeps its search snippet in the report but is never
    /// presented as evidence.
    #[serde(default)]
    pub read_error: Option<String>,
}

impl Source {
    pub fn digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.url.trim().as_bytes());
        hasher.update(b"\n");
        hasher.update(self.title.trim().as_bytes());
        let digest = hasher.finalize();
        digest
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn was_read(&self) -> bool {
        !self.content.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub text: String,
    pub sources: Vec<String>,
    pub supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeGap {
    pub description: String,
    pub kind: GapKind,
    pub addressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapKind {
    MissingMetric,
    MissingBenchmark,
    MissingTradeOff,
    UnresolvedContradiction,
    UnsupportedClaim,
}

impl GapKind {
    pub fn as_str(self) -> &'static str {
        match self {
            GapKind::MissingMetric => "missing_metric",
            GapKind::MissingBenchmark => "missing_benchmark",
            GapKind::MissingTradeOff => "missing_trade_off",
            GapKind::UnresolvedContradiction => "unresolved_contradiction",
            GapKind::UnsupportedClaim => "unsupported_claim",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchReport {
    pub question: String,
    pub sources: Vec<Source>,
    pub claims: Vec<Claim>,
    pub gaps: Vec<KnowledgeGap>,
    pub synthesis: String,
    pub passes: Vec<ResearchPass>,
    pub digest: String,
}

impl ResearchReport {
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# Deep research: {}\n\n", self.question));
        out.push_str("## Sources\n\n");
        if self.sources.is_empty() {
            out.push_str("_No source was found._\n");
        }
        for source in &self.sources {
            let read = if source.was_read() {
                "read".to_string()
            } else if let Some(error) = &source.read_error {
                format!("not read: {}", error.chars().take(120).collect::<String>())
            } else {
                "not read".to_string()
            };
            out.push_str(&format!(
                "- [{}] {} — {} ({}, {}, {})\n",
                source.anchor,
                source.title,
                source.url,
                source.pass.as_str(),
                source.status.as_str(),
                read
            ));
        }
        out.push_str("\n## Claims\n\n");
        if self.claims.is_empty() {
            out.push_str("_No claim was made._\n");
        }
        for claim in &self.claims {
            let sources = if claim.sources.is_empty() {
                "no source".to_string()
            } else {
                claim.sources.join(", ")
            };
            out.push_str(&format!(
                "- {} {} ({})\n",
                if claim.supported {
                    "supported"
                } else {
                    "not supported"
                },
                claim.text,
                sources
            ));
        }
        out.push_str("\n## Gaps\n\n");
        if self.gaps.is_empty() {
            out.push_str("_No gap was found._\n");
        }
        for gap in &self.gaps {
            out.push_str(&format!(
                "- {} ({}): {}\n",
                gap.kind.as_str(),
                if gap.addressed { "addressed" } else { "open" },
                gap.description
            ));
        }
        out.push_str(&format!("\n## Synthesis\n\n{}\n", self.synthesis));
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionRequest {
    pub system: String,
    pub user: String,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
}

#[async_trait]
pub trait Searcher: Send + Sync {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError>;
}

#[async_trait]
pub trait Reader: Send + Sync {
    async fn read(&self, url: &str) -> Result<SourceContent, ResearchError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceContent {
    pub title: String,
    pub text: String,
    /// The URL the text was actually served from after redirects, when the
    /// reader followed any. The citation is updated to it so it points at the
    /// content's real location, never at a stale pre-redirect result.
    #[serde(default)]
    pub final_url: Option<String>,
}

impl SourceContent {
    pub fn trimmed(&self, limit: usize) -> String {
        self.text.chars().take(limit).collect()
    }
}

#[async_trait]
pub trait Completer: Send + Sync {
    async fn complete(
        &self,
        model: &str,
        request: &CompletionRequest,
    ) -> Result<CompletionResponse, ResearchError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchLimits {
    pub max_sources_per_pass: usize,
    pub max_gap_follow_ups: usize,
    pub max_claims: usize,
    pub max_model_calls: usize,
    pub max_reads: usize,
    pub read_chars: usize,
}

impl Default for ResearchLimits {
    fn default() -> Self {
        Self {
            max_sources_per_pass: 5,
            max_gap_follow_ups: 1,
            max_claims: 12,
            max_model_calls: 4,
            max_reads: 8,
            read_chars: 4_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchRequest {
    pub question: String,
    pub limits: ResearchLimits,
}

impl ResearchRequest {
    pub fn new(question: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            limits: ResearchLimits::default(),
        }
    }
}

pub struct ResearchEngine<S: Searcher, C: Completer> {
    searcher: S,
    completer: C,
    model: String,
    reader: Option<Box<dyn Reader>>,
}

impl<S: Searcher, C: Completer> ResearchEngine<S, C> {
    pub fn new(searcher: S, completer: C, model: impl Into<String>) -> Self {
        Self {
            searcher,
            completer,
            model: model.into(),
            reader: None,
        }
    }

    pub fn with_reader(
        searcher: S,
        completer: C,
        reader: Box<dyn Reader>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            searcher,
            completer,
            model: model.into(),
            reader: Some(reader),
        }
    }

    async fn read_sources(
        &self,
        sources: &mut [Source],
        limits: &ResearchLimits,
        budget: &mut usize,
    ) {
        let Some(reader) = self.reader.as_ref() else {
            return;
        };
        for source in sources.iter_mut() {
            if *budget == 0 {
                break;
            }
            if source.url.trim().is_empty() {
                continue;
            }
            *budget -= 1;
            match reader.read(&source.url).await {
                Ok(content) => {
                    let text = content.trimmed(limits.read_chars);
                    if text.trim().is_empty() {
                        source.status = CitationStatus::NotChecked;
                        source.read_error = Some("the page had no readable text".to_string());
                        continue;
                    }
                    if let Some(final_url) = content
                        .final_url
                        .as_deref()
                        .map(str::trim)
                        .filter(|url| !url.is_empty())
                    {
                        source.url = final_url.to_string();
                    }
                    if !content.title.trim().is_empty() {
                        source.title = content.title;
                    }
                    source.excerpt = text.chars().take(400).collect();
                    source.content = text;
                    source.read_error = None;
                    source.status = CitationStatus::Unverified;
                }
                Err(error) => {
                    source.content.clear();
                    source.status = CitationStatus::NotChecked;
                    source.read_error = Some(error.to_string());
                }
            }
        }
    }

    pub async fn run(&self, request: &ResearchRequest) -> Result<ResearchReport, ResearchError> {
        let question = request.question.trim();
        if question.is_empty() {
            return Err(ResearchError::Invalid(
                "the research question must not be empty".into(),
            ));
        }
        if question.len() > 2_000 {
            return Err(ResearchError::Invalid(
                "the research question must be at most 2000 bytes".into(),
            ));
        }
        let limits = &request.limits;
        let mut sources: Vec<Source> = Vec::new();
        let mut anchors: u32 = 0;
        let mut read_budget = limits.max_reads;

        let discovery = self
            .searcher
            .search(&format!("{question} overview"), limits.max_sources_per_pass)
            .await?;
        for source in discovery {
            add_source(&mut sources, &mut anchors, source, ResearchPass::Discovery);
        }

        let evidence = self
            .searcher
            .search(
                &format!("{question} benchmark metrics trade-offs"),
                limits.max_sources_per_pass,
            )
            .await?;
        for source in evidence {
            add_source(
                &mut sources,
                &mut anchors,
                source,
                ResearchPass::SpecificEvidence,
            );
        }

        let contradiction = self
            .searcher
            .search(
                &format!("{question} limitations criticism failure"),
                limits.max_sources_per_pass,
            )
            .await?;
        for source in contradiction {
            add_source(
                &mut sources,
                &mut anchors,
                source,
                ResearchPass::AdversarialContradiction,
            );
        }

        self.read_sources(&mut sources, limits, &mut read_budget)
            .await;

        let claims = self.verify_claims(question, &sources, limits).await?;
        apply_claim_statuses(&mut sources, &claims);
        let mut gaps = detect_gaps(&claims, &sources);

        if !gaps.is_empty() && limits.max_gap_follow_ups > 0 {
            let gap_query = format!(
                "{question} {}",
                gaps.iter()
                    .map(|gap| gap.kind.as_str().replace('_', " "))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            if let Ok(follow_up) = self
                .searcher
                .search(&gap_query, limits.max_sources_per_pass)
                .await
            {
                let first_new = sources.len();
                let mut addressed = false;
                for source in follow_up {
                    if add_source(
                        &mut sources,
                        &mut anchors,
                        source,
                        ResearchPass::SpecificEvidence,
                    ) {
                        addressed = true;
                    }
                }
                if let Some(fresh) = sources.get_mut(first_new..) {
                    self.read_sources(fresh, limits, &mut read_budget).await;
                }
                for gap in gaps.iter_mut() {
                    gap.addressed = addressed;
                }
            }
        }

        let synthesis = self.synthesize(question, &sources, &claims, limits).await?;
        let mut passes = vec![
            ResearchPass::Discovery,
            ResearchPass::SpecificEvidence,
            ResearchPass::AdversarialContradiction,
            ResearchPass::FactVerification,
            ResearchPass::StrategicSynthesis,
        ];
        if gaps.iter().any(|gap| gap.addressed) {
            passes.push(ResearchPass::SpecificEvidence);
        }

        let mut report = ResearchReport {
            question: question.to_string(),
            sources,
            claims,
            gaps,
            synthesis,
            passes,
            digest: String::new(),
        };
        report.digest = report_digest(&report);
        Ok(report)
    }

    async fn verify_claims(
        &self,
        question: &str,
        sources: &[Source],
        limits: &ResearchLimits,
    ) -> Result<Vec<Claim>, ResearchError> {
        let read: Vec<Source> = sources
            .iter()
            .filter(|source| source.was_read())
            .cloned()
            .collect();
        if read.is_empty() || limits.max_model_calls == 0 {
            return Ok(Vec::new());
        }
        let listing = read
            .iter()
            .map(|source| {
                format!(
                    "[{}] {} — {}\n\n{}",
                    source.anchor, source.title, source.url, source.content
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let response = self
            .completer
            .complete(
                &self.model,
                &CompletionRequest {
                    system: VERIFIER_SYSTEM.to_string(),
                    user: format!("Question: {question}\n\nSources:\n{listing}"),
                    max_tokens: 1_200,
                },
            )
            .await?;
        parse_claims(&response.content, &read)
    }

    async fn synthesize(
        &self,
        question: &str,
        sources: &[Source],
        claims: &[Claim],
        limits: &ResearchLimits,
    ) -> Result<String, ResearchError> {
        if limits.max_model_calls < 2 {
            return Ok(String::new());
        }
        let listing = sources
            .iter()
            .map(|source| {
                if source.was_read() {
                    format!(
                        "[{}] {} — {}: {}",
                        source.anchor,
                        source.title,
                        source.url,
                        source.content.chars().take(600).collect::<String>()
                    )
                } else {
                    format!("[{}] {} — {}", source.anchor, source.title, source.url)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let claim_list = claims
            .iter()
            .map(|claim| {
                format!(
                    "- {} ({})",
                    claim.text,
                    if claim.supported {
                        "supported"
                    } else {
                        "not supported"
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let response = self
            .completer
            .complete(
                &self.model,
                &CompletionRequest {
                    system: SYNTHESIS_SYSTEM.to_string(),
                    user: format!(
                        "Question: {question}\n\nSources: {listing}\n\nClaims:\n{claim_list}"
                    ),
                    max_tokens: 1_600,
                },
            )
            .await?;
        Ok(response.content.trim().to_string())
    }
}

pub const VERIFIER_SYSTEM: &str = "\
You check claims against sources. Answer with one JSON object and nothing else:
{\"claims\":[{\"text\":\"...\",\"sources\":[\"S1\"],\"supported\":true}]}
Use only the anchors that are listed. A claim with no source is not supported. \
A claim that the sources contradict is not supported. Never invent an anchor.";

pub const SYNTHESIS_SYSTEM: &str = "\
You write the final synthesis of a research report. Use the anchors of the sources \
that support each statement, write [S1] style citations inline, state what the \
evidence does not show, and never state a claim the evidence does not support. \
Prefer short paragraphs over a list of restated claims.";

/// Whether two stage results name the same page.
///
/// The comparison reuses the live search's URL normalization, so research
/// treats `http://www.example/page/` and `https://example/page` as one source
/// exactly like ordinary search does, instead of duplicating a citation.
fn same_source(left: &Source, right: &Source) -> bool {
    let left_url = phoenix_web::search::normalize_url(&left.url);
    let right_url = phoenix_web::search::normalize_url(&right.url);
    if !left_url.is_empty() && !right_url.is_empty() {
        return left_url == right_url;
    }
    left.url.trim() == right.url.trim() && left.title.trim() == right.title.trim()
}

/// Fills what the first copy of a page lacked without moving it.
///
/// The earlier copy keeps its anchor, pass and position: research ranks by
/// the stage that found a page first, which is deliberately different from
/// the live search's relevance merge. Only empty metadata is taken from the
/// duplicate.
fn merge_source(existing: &mut Source, incoming: Source) {
    if existing.title.trim().is_empty() {
        existing.title = incoming.title;
    }
    if existing.excerpt.trim().is_empty() {
        existing.excerpt = incoming.excerpt;
    }
    if existing.content.trim().is_empty() {
        existing.content = incoming.content;
    }
    if existing.read_error.is_none() {
        existing.read_error = incoming.read_error;
    }
}

/// Adds one stage result and returns whether it was a new source.
///
/// The anchor is assigned only after the duplicate check, so the report's
/// `[S1]`-style anchors stay contiguous. The returned flag drives the gap
/// follow-up accounting: a duplicate follow-up result addresses no gap.
fn add_source(
    sources: &mut Vec<Source>,
    anchors: &mut u32,
    mut source: Source,
    pass: ResearchPass,
) -> bool {
    source.pass = pass;
    // Search metadata is unread until this run opens the page, whatever the
    // backend claimed: no citation starts out verified.
    source.status = CitationStatus::NotChecked;
    let duplicate = sources.iter().position(|held| same_source(held, &source));
    if let Some(existing) = duplicate.and_then(|index| sources.get_mut(index)) {
        merge_source(existing, source);
        return false;
    }
    *anchors += 1;
    source.anchor = format!("S{}", *anchors);
    sources.push(source);
    true
}

/// Maps the verifier's per-claim outcome back onto the cited sources.
///
/// A source cited by a rejected claim is `Unsupported` even when another
/// claim cited it successfully: an ambiguous source must not be presented as
/// verified evidence. This also makes the unresolved-contradiction gap
/// reachable, because it looks at the status of the adversarial pass.
fn apply_claim_statuses(sources: &mut [Source], claims: &[Claim]) {
    for source in sources.iter_mut() {
        let mut supported = false;
        let mut unsupported = false;
        for claim in claims {
            if !claim.sources.contains(&source.anchor) {
                continue;
            }
            if claim.supported {
                supported = true;
            } else {
                unsupported = true;
            }
        }
        if unsupported {
            source.status = CitationStatus::Unsupported;
        } else if supported {
            source.status = CitationStatus::Verified;
        }
    }
}

fn parse_claims(content: &str, sources: &[Source]) -> Result<Vec<Claim>, ResearchError> {
    let json = extract_json(content)
        .ok_or_else(|| ResearchError::Model("the verifier did not answer with JSON".into()))?;
    let parsed: serde_json::Value = serde_json::from_str(json).map_err(|error| {
        ResearchError::Model(format!("the verifier's JSON is invalid: {error}"))
    })?;
    let raw = parsed
        .get("claims")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let known: Vec<&str> = sources
        .iter()
        .map(|source| source.anchor.as_str())
        .collect();
    let mut claims = Vec::new();
    for item in raw {
        let text = item
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let mut anchors: Vec<String> = Vec::new();
        if let Some(list) = item.get("sources").and_then(serde_json::Value::as_array) {
            for value in list {
                if let Some(anchor) = value.as_str() {
                    let anchor = anchor.trim().trim_start_matches('[').trim_end_matches(']');
                    if known.contains(&anchor) && !anchors.iter().any(|held| held == anchor) {
                        anchors.push(anchor.to_string());
                    }
                }
            }
        }
        let supported = item
            .get("supported")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let has_source = !anchors.is_empty();
        claims.push(Claim {
            text,
            sources: anchors,
            supported: supported && has_source,
        });
    }
    Ok(claims)
}

fn detect_gaps(claims: &[Claim], sources: &[Source]) -> Vec<KnowledgeGap> {
    let mut gaps = Vec::new();
    if sources
        .iter()
        .all(|source| source.pass != ResearchPass::SpecificEvidence)
    {
        gaps.push(KnowledgeGap {
            description: "no source reported a metric, benchmark or measurement".into(),
            kind: GapKind::MissingMetric,
            addressed: false,
        });
    }
    if claims.is_empty() {
        gaps.push(KnowledgeGap {
            description: "no claim could be checked against the sources".into(),
            kind: GapKind::UnsupportedClaim,
            addressed: false,
        });
    }
    for claim in claims.iter().filter(|claim| !claim.supported) {
        gaps.push(KnowledgeGap {
            description: format!("the claim `{}` has no supporting source", claim.text),
            kind: GapKind::UnsupportedClaim,
            addressed: false,
        });
    }
    if sources.iter().any(|source| {
        source.pass == ResearchPass::AdversarialContradiction
            && source.status == CitationStatus::Unsupported
    }) {
        gaps.push(KnowledgeGap {
            description: "a source contradicts another source and the contradiction is unresolved"
                .into(),
            kind: GapKind::UnresolvedContradiction,
            addressed: false,
        });
    }
    gaps
}

fn report_digest(report: &ResearchReport) -> String {
    let mut hasher = Sha256::new();
    hasher.update(report.question.as_bytes());
    for source in &report.sources {
        hasher.update(source.anchor.as_bytes());
        hasher.update(source.url.as_bytes());
    }
    for claim in &report.claims {
        hasher.update(claim.text.as_bytes());
    }
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then_some(&text[start..=end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct StubSearcher {
        calls: Mutex<Vec<String>>,
    }

    impl StubSearcher {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl Searcher for StubSearcher {
        async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError> {
            self.calls.lock().unwrap().push(query.to_string());
            Ok(vec![Source {
                anchor: String::new(),
                title: format!("title for {query}"),
                url: format!("https://example.test/{}", query.replace(' ', "-")),
                excerpt: "an excerpt".into(),
                pass: ResearchPass::Discovery,
                status: CitationStatus::NotChecked,
                content: String::new(),
                read_error: None,
            }]
            .into_iter()
            .take(limit)
            .collect())
        }
    }

    struct StubCompleter {
        answer: String,
    }

    #[async_trait]
    impl Completer for StubCompleter {
        async fn complete(
            &self,
            _model: &str,
            _request: &CompletionRequest,
        ) -> Result<CompletionResponse, ResearchError> {
            Ok(CompletionResponse {
                content: self.answer.clone(),
            })
        }
    }

    struct StubReader {
        read: Mutex<Vec<String>>,
        fails: bool,
        final_url: Option<String>,
    }

    impl StubReader {
        fn new() -> Self {
            Self {
                read: Mutex::new(Vec::new()),
                fails: false,
                final_url: None,
            }
        }

        fn failing() -> Self {
            Self {
                read: Mutex::new(Vec::new()),
                fails: true,
                final_url: None,
            }
        }

        fn redirecting(final_url: &str) -> Self {
            Self {
                read: Mutex::new(Vec::new()),
                fails: false,
                final_url: Some(final_url.to_string()),
            }
        }
    }

    #[async_trait]
    impl Reader for StubReader {
        async fn read(&self, url: &str) -> Result<SourceContent, ResearchError> {
            self.read.lock().unwrap().push(url.to_string());
            if self.fails {
                return Err(ResearchError::Search("the page is gone".into()));
            }
            Ok(SourceContent {
                title: format!("read title for {url}"),
                text: format!("the full text of {url}"),
                final_url: self.final_url.clone(),
            })
        }
    }

    fn staged_source(url: &str, title: &str, excerpt: &str) -> Source {
        Source {
            anchor: String::new(),
            title: title.into(),
            url: url.into(),
            excerpt: excerpt.into(),
            pass: ResearchPass::Discovery,
            status: CitationStatus::NotChecked,
            content: String::new(),
            read_error: None,
        }
    }

    struct ScriptedSearcher {
        responses: Mutex<std::collections::VecDeque<Vec<Source>>>,
    }

    impl ScriptedSearcher {
        fn new(responses: Vec<Vec<Source>>) -> Self {
            Self {
                responses: Mutex::new(responses.into()),
            }
        }
    }

    #[async_trait]
    impl Searcher for ScriptedSearcher {
        async fn search(&self, _query: &str, _limit: usize) -> Result<Vec<Source>, ResearchError> {
            let mut responses = self.responses.lock().unwrap();
            Ok(responses.pop_front().unwrap_or_default())
        }
    }

    #[tokio::test]
    async fn the_sources_are_read_before_the_claims_are_checked() {
        let reader = StubReader::new();
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S1\"],\"supported\":true}]}"
                    .into(),
            },
            Box::new(reader),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();
        assert!(report.sources.iter().all(|source| source.was_read()));
        assert!(report.sources[0].content.contains("the full text of"));
        assert!(report.sources[0].title.starts_with("read title for"));
    }

    #[tokio::test]
    async fn a_source_that_cannot_be_read_stays_in_the_report() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            Box::new(StubReader::failing()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();
        assert!(report.sources.len() >= 3);
        assert!(report.sources.iter().all(|source| !source.was_read()));
        assert!(report.to_markdown().contains("not read"));
    }

    #[tokio::test]
    async fn the_read_budget_is_respected() {
        let reader = StubReader::new();
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            Box::new(reader),
            "test-model",
        );
        let mut request = ResearchRequest::new("question");
        request.limits.max_reads = 1;
        let report = engine.run(&request).await.unwrap();
        let read = report
            .sources
            .iter()
            .filter(|source| source.was_read())
            .count();
        assert_eq!(read, 1);
    }

    #[tokio::test]
    async fn the_report_carries_deterministic_anchors_and_a_digest() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S1\"],\"supported\":true}]}"
                    .into(),
            },
            Box::new(StubReader::new()),
            "test-model",
        );
        let report = engine
            .run(&ResearchRequest::new("is rust fast?"))
            .await
            .unwrap();
        assert_eq!(report.sources.len(), 3);
        assert_eq!(report.sources[0].anchor, "S1");
        assert_eq!(report.sources[1].anchor, "S2");
        assert_eq!(report.sources[2].anchor, "S3");
        assert_eq!(report.claims.len(), 1);
        assert!(report.claims[0].supported);
        assert_eq!(report.digest.len(), 64);
        assert!(report.to_markdown().contains("[S1]"));
    }

    #[tokio::test]
    async fn a_claim_without_a_known_anchor_is_not_supported() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer:
                    "{\"claims\":[{\"text\":\"invented\",\"sources\":[\"S9\"],\"supported\":true}]}"
                        .into(),
            },
            Box::new(StubReader::new()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();
        assert!(!report.claims[0].supported);
        assert!(report.claims[0].sources.is_empty());
        assert!(report
            .gaps
            .iter()
            .any(|gap| gap.kind == GapKind::UnsupportedClaim));
    }

    #[tokio::test]
    async fn the_pipeline_runs_every_stage_and_reports_the_gaps() {
        let searcher = StubSearcher::new();
        let engine = ResearchEngine::new(
            searcher,
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();
        assert!(report.passes.contains(&ResearchPass::Discovery));
        assert!(report
            .passes
            .contains(&ResearchPass::AdversarialContradiction));
        assert!(report.passes.contains(&ResearchPass::StrategicSynthesis));
        assert!(!report.gaps.is_empty());
    }

    #[tokio::test]
    async fn an_empty_question_is_refused() {
        let engine = ResearchEngine::new(
            StubSearcher::new(),
            StubCompleter {
                answer: String::new(),
            },
            "test-model",
        );
        let error = engine.run(&ResearchRequest::new("  ")).await.unwrap_err();
        assert!(matches!(error, ResearchError::Invalid(_)));
    }

    #[tokio::test]
    async fn a_search_snippet_alone_cannot_support_a_claim() {
        let engine = ResearchEngine::new(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S1\"],\"supported\":true}]}"
                    .into(),
            },
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert!(report.claims.is_empty(), "a snippet is not evidence");
        assert!(report.sources.iter().all(|source| !source.was_read()));
    }

    #[tokio::test]
    async fn a_duplicate_page_keeps_one_contiguous_anchor_and_its_richest_metadata() {
        let searcher = ScriptedSearcher::new(vec![
            vec![staged_source(
                "https://example.test/page",
                "first title",
                "",
            )],
            vec![
                staged_source("https://www.example.test/page/", "", "the detail"),
                staged_source("https://example.test/second", "second", "snippet"),
            ],
        ]);
        let engine = ResearchEngine::new(
            searcher,
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        let anchors: Vec<&str> = report
            .sources
            .iter()
            .map(|source| source.anchor.as_str())
            .collect();
        assert_eq!(
            anchors,
            ["S1", "S2"],
            "a dropped duplicate left an anchor gap"
        );
        assert_eq!(report.sources[0].title, "first title");
        assert_eq!(
            report.sources[0].excerpt, "the detail",
            "the missing metadata of the first copy must be filled from the duplicate"
        );
        assert_eq!(report.sources[0].pass, ResearchPass::Discovery);
        assert_eq!(report.sources[1].pass, ResearchPass::SpecificEvidence);
    }

    #[tokio::test]
    async fn an_unread_source_is_not_checked_and_keeps_the_read_error() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            Box::new(StubReader::failing()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert!(report
            .sources
            .iter()
            .all(|source| source.status == CitationStatus::NotChecked));
        assert!(report.sources.iter().all(|source| source
            .read_error
            .as_deref()
            .is_some_and(|reason| reason.contains("the page is gone"))));
        let markdown = report.to_markdown();
        assert!(markdown.contains("not_checked"));
        assert!(markdown.contains("not read: search failed: the page is gone"));
    }

    #[tokio::test]
    async fn a_read_source_is_unverified_until_a_claim_cites_it() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S1\"],\"supported\":true}]}"
                    .into(),
            },
            Box::new(StubReader::new()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert_eq!(report.sources[0].status, CitationStatus::Verified);
        assert!(report.sources[1..]
            .iter()
            .all(|source| source.status == CitationStatus::Unverified));
    }

    #[tokio::test]
    async fn a_rejected_claim_marks_its_source_unsupported_and_opens_the_contradiction_gap() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S3\"],\"supported\":false}]}"
                    .into(),
            },
            Box::new(StubReader::new()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert_eq!(
            report.sources[2].pass,
            ResearchPass::AdversarialContradiction
        );
        assert_eq!(report.sources[2].status, CitationStatus::Unsupported);
        assert!(report
            .gaps
            .iter()
            .any(|gap| gap.kind == GapKind::UnresolvedContradiction));
    }

    #[tokio::test]
    async fn a_source_cited_by_a_supported_and_a_rejected_claim_fails_closed() {
        let engine = ResearchEngine::with_reader(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"yes\",\"sources\":[\"S1\"],\"supported\":true},{\"text\":\"no\",\"sources\":[\"S1\"],\"supported\":false}]}"
                    .into(),
            },
            Box::new(StubReader::new()),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert_eq!(report.sources[0].status, CitationStatus::Unsupported);
    }

    #[tokio::test]
    async fn a_read_that_redirects_cites_the_final_url() {
        let searcher = ScriptedSearcher::new(vec![vec![staged_source(
            "https://example.test/old",
            "title",
            "snippet",
        )]]);
        let engine = ResearchEngine::with_reader(
            searcher,
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            Box::new(StubReader::redirecting("https://final.test/page")),
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert_eq!(report.sources.len(), 1);
        assert_eq!(report.sources[0].url, "https://final.test/page");
    }

    #[tokio::test]
    async fn a_follow_up_that_only_repeats_a_page_addresses_no_gap() {
        let searcher = ScriptedSearcher::new(vec![
            vec![staged_source(
                "https://example.test/page",
                "title",
                "snippet",
            )],
            Vec::new(),
            Vec::new(),
            vec![staged_source(
                "https://example.test/page",
                "title",
                "snippet",
            )],
        ]);
        let engine = ResearchEngine::new(
            searcher,
            StubCompleter {
                answer: "{\"claims\":[]}".into(),
            },
            "test-model",
        );
        let report = engine.run(&ResearchRequest::new("question")).await.unwrap();

        assert_eq!(report.sources.len(), 1);
        assert!(report.gaps.iter().all(|gap| !gap.addressed));
    }
}
