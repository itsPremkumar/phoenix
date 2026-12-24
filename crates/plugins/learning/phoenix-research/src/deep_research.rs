use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{
    CitationStatus, Completer, CompletionRequest, CompletionResponse, ResearchEngine,
    ResearchError, ResearchLimits, ResearchPass, ResearchRequest, Searcher, Source, SourceContent,
};
use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolCapability, ToolSpec};
use phoenix_web::web_search::{self, SearchBackend};
use phoenix_web::SearchOptions;
use serde_json::{json, Value};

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
    .with_capabilities(&[ToolCapability::web_search()])
}

/// A search hit before this run has checked anything about it.
///
/// Both searchers map their results through this one adapter so a citation
/// starts with the same provenance (`NotChecked`, no anchor, no content) no
/// matter which backend found it.
fn discovered_source(title: String, url: String, excerpt: String) -> Source {
    Source {
        anchor: String::new(),
        title,
        url,
        excerpt,
        pass: ResearchPass::Discovery,
        status: CitationStatus::NotChecked,
        content: String::new(),
        read_error: None,
    }
}

/// The effective policy of one research query.
///
/// Research shares the operator's provider allowlist, search mode and
/// metasearch endpoint with ordinary `web_search`; only the result limit is
/// narrowed to what one research pass can use. Keeping this in one place is
/// what stops research from silently running a different policy.
fn research_search_options(base: &SearchOptions, limit: usize) -> SearchOptions {
    let mut options = base.clone();
    options.limit = limit.clamp(1, 10);
    options
}

pub struct WebSearcher {
    backend: SearchBackend,
}

impl WebSearcher {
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
            .map(|result| discovered_source(result.title, result.url, result.snippet))
            .collect())
    }
}

pub struct LiveSearcher {
    web: Arc<phoenix_web::LiveWeb>,
}

impl LiveSearcher {
    pub fn new(web: Arc<phoenix_web::LiveWeb>) -> Self {
        Self { web }
    }
}

#[async_trait]
impl Searcher for LiveSearcher {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Source>, ResearchError> {
        let options = research_search_options(&self.web.options().search, limit);
        let report = self.web.search(query, Some(options)).await;
        if report.hits.is_empty() && !report.failures.is_empty() {
            let reasons: Vec<String> = report
                .failures
                .iter()
                .map(|(id, reason)| format!("{}: {}", id.as_str(), reason))
                .collect();
            return Err(ResearchError::Search(reasons.join("; ")));
        }
        if !report.failures.is_empty() {
            // Provider ids only: a failure reason can quote a request URL.
            let providers = report
                .failures
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            tracing::warn!(
                providers = %providers,
                "some research search providers did not answer; the report uses the sources that did"
            );
        }
        Ok(report
            .hits
            .into_iter()
            .map(|hit| discovered_source(hit.title, hit.url, hit.snippet))
            .collect())
    }
}

pub struct LiveReader {
    web: Arc<phoenix_web::LiveWeb>,
}

impl LiveReader {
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
        let mut final_url = Some(page.final_url);
        if final_url
            .as_deref()
            .is_some_and(|url| url.trim().is_empty())
        {
            final_url = None;
        }
        Ok(SourceContent {
            title: page.title,
            text: page.text,
            final_url,
        })
    }
}

pub struct ModelCompleter {
    models: std::sync::Arc<phoenix_models::ModelRouter>,
    model_id: String,
}

impl ModelCompleter {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResearchOutcome {
    pub markdown: String,
    pub path: Option<PathBuf>,
    pub digest: String,
    pub source_count: usize,
    pub claim_count: usize,
    pub gap_count: usize,
}

impl ResearchOutcome {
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

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_web::{ProviderId, ProviderKind, SearchMode, WebOptions};

    #[test]
    fn research_narrows_the_limit_but_keeps_the_configured_policy() {
        let base = SearchOptions {
            limit: 25,
            providers: Some(vec![ProviderId::Wikipedia]),
            kind: Some(ProviderKind::Reference),
            mode: SearchMode::Exhaustive,
            region: Some("en-US".into()),
            freshness_days: Some(7),
            searxng_url: Some("http://localhost:8080".into()),
        };

        let options = research_search_options(&base, 3);

        assert_eq!(options.limit, 3);
        assert_eq!(
            options.providers, base.providers,
            "the allowlist must survive"
        );
        assert_eq!(options.kind, base.kind);
        assert_eq!(options.mode, base.mode);
        assert_eq!(options.region, base.region);
        assert_eq!(options.freshness_days, base.freshness_days);
        assert_eq!(options.searxng_url, base.searxng_url);
        assert_eq!(research_search_options(&base, 0).limit, 1);
        assert_eq!(research_search_options(&base, 99).limit, 10);
    }

    #[tokio::test]
    async fn ordinary_search_and_research_resolve_the_same_provider_allowlist() {
        let mut web_options = WebOptions::default().with_searxng("http://127.0.0.1:9");
        web_options.search.providers = Some(vec![ProviderId::Searxng]);
        let web = phoenix_web::LiveWeb::new(web_options).expect("the client builds");

        // Ordinary search refuses a provider outside the configured list
        // before any request is made.
        let output = phoenix_web::web::search_tool(
            &web,
            &serde_json::json!({"query": "rust", "provider": "wikipedia"}),
        )
        .await;
        assert!(output.is_error, "{}", output.content);
        assert!(output
            .content
            .contains("not enabled by the configured web provider list"));

        // Research resolves the same list; only the limit changes.
        let resolved = research_search_options(&web.options().search, 4);
        assert_eq!(resolved.providers, Some(vec![ProviderId::Searxng]));
        assert_eq!(resolved.searxng_url.as_deref(), Some("http://127.0.0.1:9"));
        assert_eq!(resolved.limit, 4);
    }

    #[tokio::test]
    async fn a_live_search_with_no_answering_provider_is_an_error_not_an_empty_result() {
        let mut web_options = WebOptions::default().with_searxng("http://127.0.0.1:9");
        web_options.search.providers = Some(vec![ProviderId::Searxng]);
        let web = Arc::new(phoenix_web::LiveWeb::new(web_options).expect("the client builds"));
        let searcher = LiveSearcher::new(web);

        let error = searcher
            .search("query", 3)
            .await
            .expect_err("an unavailable backend must not look like an empty result");

        assert!(matches!(&error, ResearchError::Search(_)), "{error}");
    }

    #[tokio::test]
    async fn an_unavailable_search_backend_is_a_typed_error() {
        let searcher = WebSearcher::new(SearchBackend::Custom("http://127.0.0.1:9/search".into()));

        let error = searcher
            .search("query", 3)
            .await
            .expect_err("a private backend must be refused before connecting");

        assert!(matches!(&error, ResearchError::Search(_)), "{error}");
    }

    #[test]
    fn a_discovered_hit_is_unchecked_and_unanchored() {
        let source = discovered_source(
            "a title".into(),
            "https://example.test/a".into(),
            "text".into(),
        );

        assert_eq!(source.status, CitationStatus::NotChecked);
        assert_eq!(source.pass, ResearchPass::Discovery);
        assert!(source.anchor.is_empty());
        assert!(!source.was_read());
        assert!(source.read_error.is_none());
    }
}
