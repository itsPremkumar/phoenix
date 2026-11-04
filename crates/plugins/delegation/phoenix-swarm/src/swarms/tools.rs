//! Tool calling (`swarms/tools/` port).
//!
//! A tool is any async function with a declared JSON-Schema. [`ToolRegistry`] holds
//! registered tools, renders their OpenAI function schemas for the LLM request, and
//! executes calls with retry (`tool_execution_retry`). [`DeferredCatalog`] implements
//! `dynamic_tools`: tools stay behind a searchable `tool_search` tool until loaded.

use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::swarms::error::{Result, SwarmsError};

/// Build an OpenAI-style function schema (`py_func_to_openai_func_str.py` equivalent).
pub fn function_schema(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": parameters.get("properties").cloned().unwrap_or_else(|| json!({})),
                "required": parameters.get("required").cloned().unwrap_or_else(|| json!([])),
            },
        },
    })
}

/// A callable tool with a declared schema (`BaseTool.function_map` entries).
#[async_trait]
pub trait SwarmTool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    /// JSON Schema for the arguments object (`{"type": "object", "properties": ...}`).
    fn parameters_schema(&self) -> Value;
    async fn execute(&self, args: &Value) -> Result<String>;

    /// The OpenAI function-call schema for this tool.
    fn schema(&self) -> Value {
        function_schema(self.name(), self.description(), self.parameters_schema())
    }
}

/// Adapter turning a closure into a [`SwarmTool`] (the common registration path).
pub struct FunctionTool<F> {
    name: String,
    description: String,
    parameters: Value,
    function: F,
}

impl<F> FunctionTool<F>
where
    F: Fn(&Value) -> Result<String> + Send + Sync,
{
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
        function: F,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
            function,
        }
    }
}

#[async_trait]
impl<F> SwarmTool for FunctionTool<F>
where
    F: Fn(&Value) -> Result<String> + Send + Sync,
{
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn parameters_schema(&self) -> Value {
        self.parameters.clone()
    }
    async fn execute(&self, args: &Value) -> Result<String> {
        (self.function)(args)
    }
}

/// Registry of named tools with retrying execution.
#[derive(Default)]
pub struct ToolRegistry {
    tools: parking_lot::RwLock<BTreeMap<String, Arc<dyn SwarmTool>>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, tool: Arc<dyn SwarmTool>) {
        self.tools
            .write()
            .insert(tool.name().to_owned(), tool);
    }

    /// Register a synchronous closure as a tool.
    pub fn register_fn(
        &self,
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
        function: impl Fn(&Value) -> Result<String> + Send + Sync + 'static,
    ) {
        self.register(Arc::new(FunctionTool::new(
            name,
            description,
            parameters,
            function,
        )));
    }

    pub fn remove(&self, name: &str) -> bool {
        self.tools.write().remove(name).is_some()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn SwarmTool>> {
        self.tools.read().get(name).cloned()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.tools.read().contains_key(name)
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.read().keys().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.tools.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// OpenAI schemas for every registered tool (deduplicated by name).
    pub fn schemas(&self) -> Vec<Value> {
        self.tools.read().values().map(|t| t.schema()).collect()
    }

    /// Execute a tool by name with retries (`tool_execution_retry`).
    pub async fn execute(&self, name: &str, args: &Value, retries: u32) -> Result<String> {
        let tool = self.get(name).ok_or_else(|| {
            SwarmsError::tool(name, 0, "tool not registered")
        })?;
        let mut last_err = None;
        for attempt in 1..=retries.max(1) {
            match tool.execute(args).await {
                Ok(output) => return Ok(output),
                Err(e) => {
                    last_err = Some(e);
                    if attempt < retries.max(1) {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            100 * attempt as u64,
                        ))
                        .await;
                    }
                }
            }
        }
        Err(SwarmsError::tool(
            name,
            retries.max(1),
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown".into()),
        ))
    }
}

impl std::fmt::Debug for ToolRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolRegistry")
            .field("tools", &self.names())
            .finish()
    }
}

// ---------------------------------------------------------------------------
// Deferred tools (dynamic_tools / tool_search)
// ---------------------------------------------------------------------------

/// A tool deferred behind `tool_search` until a search loads it.
struct DeferredTool {
    tool: Arc<dyn SwarmTool>,
    loaded: bool,
}

/// Catalog implementing `dynamic_tools`: only always-loaded tools are exposed to
/// the model; everything else is reachable through the `tool_search` tool.
pub struct DeferredCatalog {
    entries: parking_lot::RwLock<Vec<DeferredTool>>,
    search_tool: Arc<dyn SwarmTool>,
}

impl DeferredCatalog {
    const SEARCH_NAME: &'static str = "tool_search";

    pub fn new() -> Self {
        Self {
            entries: parking_lot::RwLock::new(Vec::new()),
            search_tool: Arc::new(FunctionTool::new(
                Self::SEARCH_NAME,
                "Search the deferred tool catalog by name/description keywords and load \
                 matching tools so they become callable on the next turn.",
                json!({
                    "properties": {
                        "query": {"type": "string", "description": "Keyword query"},
                        "max_results": {"type": "integer", "description": "Max tools to load (default 5)"}
                    },
                    "required": ["query"]
                }),
                |args| {
                    let query = args
                        .get("query")
                        .and_then(|q| q.as_str())
                        .unwrap_or("")
                        .to_owned();
                    let max = args
                        .get("max_results")
                        .and_then(|m| m.as_u64())
                        .unwrap_or(5) as usize;
                    Ok(format!("__deferred_search__{query}\u{1}{max}"))
                },
            )),
        }
    }

    pub fn register(&self, tool: Arc<dyn SwarmTool>, always_loaded: bool) {
        self.entries.write().push(DeferredTool {
            tool,
            loaded: always_loaded,
        });
    }

    /// Tokenized keyword-overlap search (`DynamicToolLoader::search`); loads hits.
    pub fn search_and_load(&self, query: &str, max_results: usize) -> Vec<String> {
        let terms: Vec<String> = query
            .to_lowercase()
            .split(|c: char| c.is_whitespace() || c == ',' || c == '_')
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
        let mut entries = self.entries.write();
        let mut scored: Vec<(f64, usize)> = entries
            .iter()
            .enumerate()
            .map(|(idx, e)| {
                let haystack = format!(
                    "{} {}",
                    e.tool.name().to_lowercase(),
                    e.tool.description().to_lowercase()
                );
                let hits = terms
                    .iter()
                    .filter(|t| haystack.contains(t.as_str()))
                    .count() as f64;
                (hits / terms.len().max(1) as f64, idx)
            })
            .filter(|(score, _)| *score > 0.0)
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut loaded = Vec::new();
        for (_, idx) in scored.into_iter().take(max_results) {
            if !entries[idx].loaded {
                entries[idx].loaded = true;
            }
            loaded.push(entries[idx].tool.name().to_owned());
        }
        loaded
    }

    /// Schemas of every exposed tool: always-loaded + loaded deferred + the
    /// `tool_search` tool itself (only when there is anything deferred).
    pub fn schemas(&self) -> Vec<Value> {
        let entries = self.entries.read();
        let mut schemas: Vec<Value> = entries
            .iter()
            .filter(|e| e.loaded)
            .map(|e| e.tool.schema())
            .collect();
        if !entries.is_empty() {
            schemas.push(self.search_tool.schema());
        }
        schemas
    }

    /// Execute `tool_search` (detects the sentinel and loads tools) or a normal tool.
    pub async fn execute(
        &self,
        registry: &ToolRegistry,
        name: &str,
        args: &Value,
        retries: u32,
    ) -> Result<String> {
        if name == Self::SEARCH_NAME {
            let query = args
                .get("query")
                .and_then(|q| q.as_str())
                .unwrap_or("")
                .to_owned();
            let max = args
                .get("max_results")
                .and_then(|m| m.as_u64())
                .unwrap_or(5) as usize;
            let loaded = self.search_and_load(&query, max);
            return Ok(format!(
                "Loaded tools: [{}]. They are now callable.",
                loaded.join(", ")
            ));
        }
        registry.execute(name, args, retries).await
    }

    pub fn deferred_count(&self) -> usize {
        self.entries.read().iter().filter(|e| !e.loaded).count()
    }
}

impl Default for DeferredCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for DeferredCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let entries = self.entries.read();
        f.debug_struct("DeferredCatalog")
            .field("total", &entries.len())
            .field(
                "loaded",
                &entries.iter().filter(|e| e.loaded).count(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn registry_executes_with_retry() {
        let registry = ToolRegistry::new();
        let counter = Arc::new(parking_lot::Mutex::new(0u32));
        let counter_clone = counter.clone();
        registry.register_fn(
            "flaky",
            "fails twice then succeeds",
            json!({"properties": {}}),
            move |_args| {
                let mut count = counter_clone.lock();
                *count += 1;
                if *count < 3 {
                    Err(SwarmsError::invalid("boom"))
                } else {
                    Ok("ok".into())
                }
            },
        );
        let result = registry.execute("flaky", &json!({}), 5).await.unwrap();
        assert_eq!(result, "ok");
        assert_eq!(*counter.lock(), 3);
    }

    #[tokio::test]
    async fn deferred_search_loads_tools() {
        let catalog = DeferredCatalog::new();
        catalog.register(
            Arc::new(FunctionTool::new(
                "web_search",
                "search the web for pages",
                json!({"properties": {"q": {"type": "string"}}}),
                |_| Ok("results".into()),
            )),
            false,
        );
        let schemas = catalog.schemas();
        assert_eq!(schemas.len(), 1); // only tool_search exposed
        assert_eq!(catalog.search_and_load("web search", 5), vec!["web_search"]);
        assert_eq!(catalog.schemas().len(), 2);
    }
}
