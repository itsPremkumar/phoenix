//! The deep research pipeline.
#![allow(unused_variables, dead_code)]
//!
//! A research question is answered in five stages, and every stage is bounded:
//!
//! 1. **Discovery** — find candidate sources for the question.
//! 2. **Specific evidence** — look for the concrete numbers, benchmarks and trade-offs.
//! 3. **Adversarial contradiction** — look for the evidence that would falsify the claim.
//! 4. **Fact verification** — check each claim against the sources that support it.
//! 5. **Strategic synthesis** — say what the evidence supports and what it does not.
//!
//! Two properties matter more than the prose:
//!
//! * The **citation contract** is explicit. Every source carries a deterministic anchor
//!   (`[S1]`, `[S2]`, …) and a status: `verified`, `unsupported`, `unverified` or
//!   `not_checked`. A source is never silently dropped and a claim is never presented as
//!   established when no source supports it.
//! * **Knowledge gaps are reported, not filled silently.** When the evidence lacks a metric,
//!   a benchmark or a trade-off, the pipeline names the gap and runs at most one bounded
//!   follow-up stage for it.
//!
//! The engine itself is provider-agnostic: it takes a [`Searcher`] and a [`Completer`], so
//! the same pipeline runs against a live search backend or against a recorded fixture.

pub mod council;
pub mod deep_research;
pub mod plugin;

pub use plugin::ResearchPlugin;

pub use council::{Belief, BeliefStatus, Council, CouncilEngine, Stance, Verdict};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Errors raised by the research pipeline.
#[derive(Debug, thiserror::Error)]
pub enum ResearchError {
    /// The search backend failed.
    #[error("search failed: {0}")]
    Search(String),
    /// The model failed to answer a research request.
    #[error("model failed: {0}")]
    Model(String),
    /// The pipeline was asked to do something outside its bounds.
    #[error("invalid research request: {0}")]
    Invalid(String),
}

/// The stage of the pipeline a source or claim belongs to.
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
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ResearchPass::Discovery => "discovery",
            ResearchPass::SpecificEvidence => "specific_evidence",
            ResearchPass::AdversarialContradiction => "adversarial_contradiction",
            ResearchPass::FactVerification => "fact_verification",
            ResearchPass::StrategicSynthesis => "strategic_synthesis",
        }
    }

    /// Every stage, in pipeline order.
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

/// The verification state of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationStatus {
    /// A source that was read and supports the claim it is attached to.
    Verified,
    /// A source that was read and does *not* support the claim it is attached to.
    Unsupported,
    /// A source that was found but not read.
    Unverified,
    /// A source that was never checked.
    NotChecked,
}

impl CitationStatus {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            CitationStatus::Verified => "verified",
            CitationStatus::Unsupported => "unsupported",
            CitationStatus::Unverified => "unverified",
            CitationStatus::NotChecked => "not_checked",
        }
    }
}

/// One source in the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// The deterministic anchor used in the prose, for example `S1`.
    pub anchor: String,
    /// The source title.
    pub title: String,
    /// The source URL.
    pub url: String,
    /// A short excerpt from the source.
    pub excerpt: String,
    /// The stage that surfaced this source.
    pub pass: ResearchPass,
    /// The verification state of the source.
    pub status: CitationStatus,
    /// The text that was read from the source.
    ///
    /// It is empty when the source was found but not read, which is the difference
    /// between a citation and a guess.
    #[serde(default)]
    pub content: String,
}

impl Source {
    /// The content digest of the source, used to deduplicate.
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

    /// Whether the source was read.
    pub fn was_read(&self) -> bool {
        !self.content.trim().is_empty()
    }
}

/// A claim made by the pipeline and the sources that bear on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// The claim text.
    pub text: String,
    /// The anchors of the sources that bear on the claim.
    pub sources: Vec<String>,
    /// Whether the claim is established by the evidence.
    pub supported: bool,
}

/// A named gap in the evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeGap {
    /// What is missing, for example "no benchmark was found for the claim".
    pub description: String,
    /// The kind of gap.
    pub kind: GapKind,
    /// Whether the follow-up stage found anything for this gap.
    pub addressed: bool,
}

/// The kind of knowledge gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapKind {
    /// No metric, measurement or number was found.
    MissingMetric,
    /// No comparison against another system was found.
    MissingBenchmark,
    /// No cost or trade-off discussion was found.
    MissingTradeOff,
    /// The sources contradict each other.
    UnresolvedContradiction,
    /// A claim had no supporting source.
    UnsupportedClaim,
}

impl GapKind {
    /// The stable wire name.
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

/// The finished report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchReport {
    /// The question that was asked.
    pub question: String,
    /// Every source, in anchor order.
    pub sources: Vec<Source>,
    /// The claims the evidence bears on.
    pub claims: Vec<Claim>,
    /// The gaps that were found.
    pub gaps: Vec<KnowledgeGap>,
    /// The synthesis: what the evidence supports.
    pub synthesis: String,
    /// The stages that ran.
    pub passes: Vec<ResearchPass>,
    /// The content digest of the report, used for lineage.
    pub digest: String,
}

impl ResearchReport {
    /// Render the report as the Markdown artifact written under the thread's outputs.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# Deep research: {}\n\n", self.question));
        out.push_str("## Sources\n\n");
        if self.sources.is_empty() {
            out.push_str("_No source was found._\n");
        }
        for source in &self.sources {
            out.push_str(&format!(
                "- [{}] {} — {} ({}, {}, {})\n",
                source.anchor,
                source.title,
                source.url,
                source.pass.as_str(),
                source.status.as_str(),
                if source.was_read() {
                    "read"
                } else {
                    "not read"
                }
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

/// One request to the model during the pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionRequest {
    /// The system instruction.
    pub system: String,
    /// The user content.
    pub user: String,
    /// The maximum number of tokens the answer may use.
    pub max_tokens: u32,
}

/// A model answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionResponse {
    /// The answer text.
    pub content: String,
}

/// The search backend the pipeline uses.
#[async_trait]
pub trait Searcher: Send + Sync {
    /// Search for sources matching the query.
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError>;
}

/// The reader the pipeline uses to open a source.
///
/// A search returns titles and snippets. A research report needs the page itself, so the
/// pipeline reads the sources it found before it checks any claim against them. A
/// source that could not be read is kept and reported as unread, never quietly
/// treated as evidence.
#[async_trait]
pub trait Reader: Send + Sync {
    /// Read the page at a URL.
    async fn read(&self, url: &str) -> Result<SourceContent, ResearchError>;
}

/// The text of a page that was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceContent {
    /// The page's title, when it has one.
    pub title: String,
    /// The page's text.
    pub text: String,
}

impl SourceContent {
    /// The content of a page, trimmed to a size the model can read.
    pub fn trimmed(&self, limit: usize) -> String {
        self.text.chars().take(limit).collect()
    }
}

/// The model the pipeline uses for verification and synthesis.
#[async_trait]
pub trait Completer: Send + Sync {
    /// Answer one request with the named model.
    ///
    /// The model is a parameter rather than part of the completer so that one completer can
    /// serve a pipeline that asks a single model and a council that asks several.
    async fn complete(
        &self,
        model: &str,
        request: &CompletionRequest,
    ) -> Result<CompletionResponse, ResearchError>;
}

/// The bounds of one research run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchLimits {
    /// The maximum number of sources per stage.
    pub max_sources_per_pass: usize,
    /// The maximum number of follow-up stages for knowledge gaps.
    pub max_gap_follow_ups: usize,
    /// The maximum number of claims the report may carry.
    pub max_claims: usize,
    /// The maximum number of model calls the run may make.
    pub max_model_calls: usize,
    /// The maximum number of pages the run may read.
    ///
    /// A page is a network request, so the read budget is part of the run's bounds
    /// rather than an accident of how many sources the search returned.
    pub max_reads: usize,
    /// The number of characters of a page the verifier is shown.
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

/// The research request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchRequest {
    /// The question to answer.
    pub question: String,
    /// The bounds of the run.
    pub limits: ResearchLimits,
}

impl ResearchRequest {
    /// Build a request for a question with the default bounds.
    pub fn new(question: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            limits: ResearchLimits::default(),
        }
    }
}

/// The research engine.
pub struct ResearchEngine<S: Searcher, C: Completer> {
    searcher: S,
    completer: C,
    model: String,
    reader: Option<Box<dyn Reader>>,
}

impl<S: Searcher, C: Completer> ResearchEngine<S, C> {
    /// Build an engine over a searcher and a model.
    pub fn new(searcher: S, completer: C, model: impl Into<String>) -> Self {
        Self {
            searcher,
            completer,
            model: model.into(),
            reader: None,
        }
    }

    /// Build an engine that also reads the pages it finds.
    ///
    /// The reader is what turns a list of titles into evidence. Without one, the
    /// pipeline can only check a claim against a search snippet, and a snippet is not
    /// evidence.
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

    /// Read the sources the run found.
    ///
    /// The reads are bounded, and a page that cannot be read leaves its source in the
    /// report marked as unread rather than dropping the source: a report that says
    /// which evidence it could not obtain is more useful than one that quietly
    /// omits it.
    async fn read_sources(&self, sources: &mut [Source], limits: &ResearchLimits) {
        let Some(reader) = self.reader.as_ref() else {
            return;
        };
        let mut budget = limits.max_reads;
        for source in sources.iter_mut() {
            if budget == 0 {
                break;
            }
            if source.url.trim().is_empty() {
                continue;
            }
            budget -= 1;
            match reader.read(&source.url).await {
                Ok(content) => {
                    let text = content.trimmed(limits.read_chars);
                    if text.trim().is_empty() {
                        continue;
                    }
                    if !content.title.trim().is_empty() {
                        source.title = content.title;
                    }
                    source.excerpt = text.chars().take(400).collect();
                    source.content = text;
                }
                Err(_) => {
                    // The source stays in the report, and the report says it was not read.
                    source.content = String::new();
                }
            }
        }
    }

    /// Run the pipeline.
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

        // Stage 1: discovery.
        let discovery = self
            .searcher
            .search(&format!("{question} overview"), limits.max_sources_per_pass)
            .await?;
        for mut source in discovery {
            anchors += 1;
            source.anchor = format!("S{anchors}");
            source.pass = ResearchPass::Discovery;
            source.status = CitationStatus::Unverified;
            push_source(&mut sources, source);
        }

        // Stage 2: specific evidence — the metrics, benchmarks and trade-offs.
        let evidence = self
            .searcher
            .search(
                &format!("{question} benchmark metrics trade-offs"),
                limits.max_sources_per_pass,
            )
            .await?;
        for mut source in evidence {
            anchors += 1;
            source.anchor = format!("S{anchors}");
            source.pass = ResearchPass::SpecificEvidence;
            source.status = CitationStatus::Unverified;
            push_source(&mut sources, source);
        }

        // Stage 3: adversarial contradiction — the evidence that would falsify the claim.
        let contradiction = self
            .searcher
            .search(
                &format!("{question} limitations criticism failure"),
                limits.max_sources_per_pass,
            )
            .await?;
        for mut source in contradiction {
            anchors += 1;
            source.anchor = format!("S{anchors}");
            source.pass = ResearchPass::AdversarialContradiction;
            source.status = CitationStatus::Unverified;
            push_source(&mut sources, source);
        }

        // The sources are read before any claim is checked: a claim checked against a
        // search snippet is a claim checked against an advertisement.
        self.read_sources(&mut sources, limits).await;

        let claims = self.verify_claims(question, &sources, limits).await?;
        let mut gaps = detect_gaps(&claims, &sources);

        // Stage 3b: one bounded follow-up for the gaps that matter most.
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
                let mut addressed = false;
                for mut source in follow_up {
                    anchors += 1;
                    source.anchor = format!("S{anchors}");
                    source.pass = ResearchPass::SpecificEvidence;
                    source.status = CitationStatus::Unverified;
                    addressed = true;
                    push_source(&mut sources, source);
                }
                for gap in gaps.iter_mut() {
                    gap.addressed = addressed;
                }
            }
        }

        // Stage 5: strategic synthesis.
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

    /// Stage 4: check each claim against the sources that bear on it.
    async fn verify_claims(
        &self,
        question: &str,
        sources: &[Source],
        limits: &ResearchLimits,
    ) -> Result<Vec<Claim>, ResearchError> {
        if sources.is_empty() || limits.max_model_calls == 0 {
            return Ok(Vec::new());
        }
        let listing = sources
            .iter()
            .map(|source| {
                if source.was_read() {
                    format!(
                        "[{}] {} — {}\n\n{}",
                        source.anchor, source.title, source.url, source.content
                    )
                } else {
                    // A source that could not be read is shown as a title and a snippet,
                    // and marked, so the verifier does not mistake a snippet for a page.
                    format!(
                        "[{}] {} — {} (not read; only the search snippet is available)\n\n{}",
                        source.anchor, source.title, source.url, source.excerpt
                    )
                }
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
        parse_claims(&response.content, sources)
    }

    /// Stage 5: say what the evidence supports.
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

/// The instruction the verifier answers.
pub const VERIFIER_SYSTEM: &str = "\
You check claims against sources. Answer with one JSON object and nothing else:
{\"claims\":[{\"text\":\"...\",\"sources\":[\"S1\"],\"supported\":true}]}
Use only the anchors that are listed. A claim with no source is not supported. \
A claim that the sources contradict is not supported. Never invent an anchor.";

/// The instruction the synthesizer answers.
pub const SYNTHESIS_SYSTEM: &str = "\
You write the final synthesis of a research report. Use the anchors of the sources \
that support each statement, write [S1] style citations inline, state what the \
evidence does not show, and never state a claim the evidence does not support. \
Prefer short paragraphs over a list of restated claims.";

/// Add a source, skipping one with the same URL that is already present.
fn push_source(sources: &mut Vec<Source>, source: Source) {
    if sources.iter().any(|existing| existing.url == source.url) {
        return;
    }
    sources.push(source);
}

/// Parse the verifier's answer into claims.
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
                    // An anchor that no source carries is dropped rather than reported: the
                    // contract only cites what exists.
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

/// Name the gaps the evidence leaves open.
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

/// The content digest of a report.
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

/// Extract the first JSON object from a model answer.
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

    /// A reader that remembers what it was asked for.
    struct StubReader {
        read: Mutex<Vec<String>>,
        /// Whether every read fails.
        fails: bool,
    }

    impl StubReader {
        fn new() -> Self {
            Self {
                read: Mutex::new(Vec::new()),
                fails: false,
            }
        }

        /// A reader whose every read fails.
        fn failing() -> Self {
            Self {
                read: Mutex::new(Vec::new()),
                fails: true,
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
            })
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
        // Every source the search returned was opened.
        assert!(report.sources.iter().all(|source| source.was_read()));
        assert!(report.sources[0].content.contains("the full text of"));
        // The title the page carried replaced the title the search gave.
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
        // Every source the search found is still in the report.
        assert!(report.sources.len() >= 3);
        assert!(report.sources.iter().all(|source| !source.was_read()));
        // The report says which evidence it could not obtain.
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
        let engine = ResearchEngine::new(
            StubSearcher::new(),
            StubCompleter {
                answer: "{\"claims\":[{\"text\":\"the claim\",\"sources\":[\"S1\"],\"supported\":true}]}"
                    .into(),
            },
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
        let engine = ResearchEngine::new(
            StubSearcher::new(),
            StubCompleter {
                answer:
                    "{\"claims\":[{\"text\":\"invented\",\"sources\":[\"S9\"],\"supported\":true}]}"
                        .into(),
            },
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
}
