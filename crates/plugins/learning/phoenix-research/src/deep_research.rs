//! The `deep_research` tool: a staged research pipeline with an explicit citation contract.
//!
//! The tool is opt-in: it reaches the network and spends model calls, so it is only
//! advertised when the operator enabled it. Every run writes a Markdown artifact under the
//! thread's output directory, and the artifact carries the same citation anchors the tool
//! returns, so a report can be checked later without re-running the research.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use crate::{
    CitationStatus, Completer, CompletionRequest, CompletionResponse, ResearchEngine,
    ResearchError, ResearchLimits, ResearchPass, ResearchRequest, Searcher, Source, SourceContent,
};
use phoenix_core::{RiskLevel, ToolSpec};
use phoenix_web::web_search::{self, SearchBackend};
use serde_json::{Value, json};

/// The catalog entry for the research tool.
pub fn deep_research_spec() -> ToolSpec {
    ToolSpec::new(
        "deep_research",
        "Answer a research question with a staged search: discovery, specific evidence, adversarial contradiction, fact verification and synthesis. The pages the search finds are opened and read before any claim is checked against them, and a page that could not be read stays in the report marked as unread rather than being treated as evidence. Every source carries a deterministic [S1]-style anchor and a status (verified, unsupported, unverified or not_checked), and the gaps in the evidence are reported rather than filled in. The report is written under the thread's output directory.",
        json!({
            "type": "object",
            "properties": {
                "question": {"type": "string", "description": "The research question; at most 2000 bytes"},
                "thread_id": {"type": "string", "description": "The thread the report belongs to; used for the output path"},
                "max_sources": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Maximum sources per stage; defaults to 5"},
                "max_reads": {"type": "integer", "minimum": 0, "maximum": 20, "description": "Maximum pages to open and read; defaults to 8"},
                "max_gap_follow_ups": {"type": "integer", "minimum": 0, "maximum": 3, "description": "Bounded follow-up stages for knowledge gaps; defaults to 1"}
            },
            "required": ["question"],
            "additionalProperties": false
        }),
        RiskLevel::External,
    )
    .with_timeout_ms(180_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["research", "network"])
}

/// A searcher that uses the configured web search backend.
pub struct WebSearcher {
    backend: SearchBackend,
}

impl WebSearcher {
    /// Build a searcher over a backend.
    pub fn new(backend: SearchBackend) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Searcher for WebSearcher {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError> {
        let results = web_search::search(&self.backend, query, limit)
            .await
            .map_err(ResearchError::Search)?;
        Ok(results
            .into_iter()
            .map(|result| Source {
                anchor: String::new(),
                title: result.title,
                url: result.url,
                excerpt: result.snippet,
                pass: ResearchPass::Discovery,
                status: CitationStatus::NotChecked,
                content: String::new(),
            })
            .collect())
    }
}

/// A searcher that runs over the keyless live web.
///
/// The live web reaches far more sources than one backend does, and every one of them
/// is free, so the research pipeline uses it when the operator enabled it.
pub struct LiveSearcher {
    web: Arc<phoenix_web::LiveWeb>,
}

impl LiveSearcher {
    /// Build a searcher over the live web.
    pub fn new(web: Arc<phoenix_web::LiveWeb>) -> Self {
        Self { web }
    }
}

#[async_trait]
impl Searcher for LiveSearcher {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError> {
        let mut options = self.web.options().search.clone();
        options.limit = limit.clamp(1, 10);
        let report = self.web.search(query, Some(options)).await;
        if report.hits.is_empty() && !report.failures.is_empty() {
            let reasons: Vec<String> = report
                .failures
                .iter()
                .map(|(id, reason)| format!("{}: {}", id.as_str(), reason))
                .collect();
            return Err(ResearchError::Search(reasons.join("; ")));
        }
        Ok(report
            .hits
            .into_iter()
            .map(|hit| Source {
                anchor: String::new(),
                title: hit.title,
                url: hit.url,
                excerpt: hit.snippet,
                pass: ResearchPass::Discovery,
                status: CitationStatus::NotChecked,
                content: String::new(),
            })
            .collect())
    }
}

/// A reader that opens a page with the live web.
pub struct LiveReader {
    web: Arc<phoenix_web::LiveWeb>,
}

impl LiveReader {
    /// Build a reader over the live web.
    pub fn new(web: Arc<phoenix_web::LiveWeb>) -> Self {
        Self { web }
    }
}

#[async_trait]
impl crate::Reader for LiveReader {
    async fn read(&self, url: &str) -> Result<SourceContent, ResearchError> {
        let page = self
            .web
            .read(url)
            .await
            .map_err(|error| ResearchError::Search(error.to_string()))?;
        if page.text.trim().is_empty() {
            return Err(ResearchError::Search(
                "the page had no readable text".into(),
            ));
        }
        Ok(SourceContent {
            title: page.title,
            text: page.text,
        })
    }
}

/// A model that answers the pipeline's verification and synthesis requests.
pub struct ModelCompleter {
    models: std::sync::Arc<phoenix_models::ModelRouter>,
    model_id: String,
}

impl ModelCompleter {
    /// Build a completer over a router and a model id.
    pub fn new(models: std::sync::Arc<phoenix_models::ModelRouter>, model_id: String) -> Self {
        Self { models, model_id }
    }
}

#[async_trait]
impl Completer for ModelCompleter {
    async fn complete(
        &self,
        model: &str,
        request: &CompletionRequest,
    ) -> Result<CompletionResponse, ResearchError> {
        use phoenix_core::Message;
        use phoenix_models::ChatRequest;
        // The model the caller names wins over the one the completer was built with, so one
        // completer can serve a pipeline and a council.
        let model = if model.trim().is_empty() {
            self.model_id.clone()
        } else {
            model.to_string()
        };
        let chat = ChatRequest::new(
            model,
            vec![
                Message::system(request.system.clone()),
                Message::user(request.user.clone()),
            ],
        )
        .with_max_tokens(request.max_tokens);
        let response = self
            .models
            .complete(&chat)
            .await
            .map_err(|error| ResearchError::Model(error.to_string()))?;
        Ok(CompletionResponse {
            content: response.content,
        })
    }
}

/// The outcome of a research run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchOutcome {
    /// The report as Markdown.
    pub markdown: String,
    /// The path the report was written to, if it was written.
    pub path: Option<PathBuf>,
    /// The content digest of the report.
    pub digest: String,
    /// The number of sources the report cites.
    pub source_count: usize,
    /// The number of claims the report makes.
    pub claim_count: usize,
    /// The number of gaps the report names.
    pub gap_count: usize,
}

impl ResearchOutcome {
    /// The structured payload the tool returns.
    pub fn to_json(&self) -> Value {
        json!({
            "digest": self.digest,
            "path": self.path.as_ref().map(|path| path.display().to_string()),
            "sources": self.source_count,
            "claims": self.claim_count,
            "gaps": self.gap_count,
        })
    }
}

/// Run the research pipeline and write the artifact.
pub async fn run(
    searcher: WebSearcher,
    completer: ModelCompleter,
    model: &str,
    question: &str,
    thread_id: Option<&str>,
    limits: ResearchLimits,
    output_root: Option<&Path>,
) -> Result<ResearchOutcome, ResearchError> {
    let engine = ResearchEngine::new(searcher, completer, model);
    run_engine(engine, question, thread_id, limits, output_root).await
}

/// Run the research pipeline over the live web, and write the artifact.
///
/// This is the pipeline that reads the pages it cites. A report whose sources were
/// never opened is a report about search results, and the difference is the whole
/// point of a research tool.
pub async fn run_live(
    web: Arc<phoenix_web::LiveWeb>,
    completer: ModelCompleter,
    model: &str,
    question: &str,
    thread_id: Option<&str>,
    limits: ResearchLimits,
    output_root: Option<&Path>,
) -> Result<ResearchOutcome, ResearchError> {
    let engine = ResearchEngine::with_reader(
        LiveSearcher::new(Arc::clone(&web)),
        completer,
        Box::new(LiveReader::new(web)),
        model,
    );
    run_engine(engine, question, thread_id, limits, output_root).await
}

/// Run an engine and write the artifact.
async fn run_engine<S: Searcher>(
    engine: ResearchEngine<S, ModelCompleter>,
    question: &str,
    thread_id: Option<&str>,
    limits: ResearchLimits,
    output_root: Option<&Path>,
) -> Result<ResearchOutcome, ResearchError> {
    let request = ResearchRequest {
        question: question.to_string(),
        limits,
    };
    let report = engine.run(&request).await?;
    let markdown = report.to_markdown();
    let path = write_artifact(&report.digest, thread_id, &markdown, output_root)?;
    Ok(ResearchOutcome {
        markdown,
        path,
        digest: report.digest,
        source_count: report.sources.len(),
        claim_count: report.claims.len(),
        gap_count: report.gaps.len(),
    })
}

/// Write the report under the thread's output directory.
///
/// The write is atomic: the report is written to a hidden part file and then renamed, so a
/// reader never sees a half-written report.
fn write_artifact(
    digest: &str,
    thread_id: Option<&str>,
    markdown: &str,
    output_root: Option<&Path>,
) -> Result<Option<PathBuf>, ResearchError> {
    let Some(root) = output_root else {
        return Ok(None);
    };
    let directory = match thread_id {
        Some(thread) if !thread.trim().is_empty() => root.join(thread),
        _ => root.to_path_buf(),
    };
    std::fs::create_dir_all(&directory).map_err(|error| {
        ResearchError::Invalid(format!("cannot create the output directory: {error}"))
    })?;
    let final_path = directory.join(format!("research-{}.md", &digest[..digest.len().min(16)]));
    let part_path = directory.join(format!(
        ".research-{}.part",
        &digest[..digest.len().min(16)]
    ));
    std::fs::write(&part_path, markdown).map_err(|error| {
        ResearchError::Invalid(format!("cannot write the research report: {error}"))
    })?;
    std::fs::rename(&part_path, &final_path).map_err(|error| {
        ResearchError::Invalid(format!("cannot publish the research report: {error}"))
    })?;
    Ok(Some(final_path))
}
