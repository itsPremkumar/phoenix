//! Owner-scoped transcript search backed by SurrealDB FULLTEXT/BM25.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage::{
    ConversationRepository, SearchHit, SearchMode, SearchQuery, SearchResults, SessionSearchRepository,
    SessionSummary, DISCOVER_MAX_RESULTS, DISCOVER_SCAN_LIMIT, DEMOTED_SOURCES, HIDDEN_SOURCES,
    READ_MAX_CONTENT,
};
use serde::Deserialize;
use std::str::FromStr;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue, Value};

use crate::{SurrealCoreStore, SurrealEngine};

#[derive(Debug, Deserialize, SurrealValue)]
struct SearchRow {
    record_id: String,
    thread_id: RecordId,
    role: String,
    parts: String,
    created_at: Datetime,
    score: Option<f64>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct ThreadSearchRow {
    record_id: String,
    title: Option<String>,
    workspace: Option<String>,
    updated_at: Datetime,
    message_count: Option<i64>,
    last_message_at: Option<Datetime>,
}

#[derive(Clone)]
pub struct SurrealSessionSearchRepository {
    engine: SurrealEngine,
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealSessionSearchRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self { core: SurrealCoreStore::new(engine.clone()), engine, owner_id: owner_id.into() }
    }

    fn query_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    async fn execute_rows(&self, statement: &str, params: Vec<(&'static str, Value)>) -> Result<Vec<SearchRow>> {
        self.engine.query_with(statement, params).await.map_err(Self::query_error)
    }

    async fn summaries(&self, hits: &[SearchHit]) -> Result<Vec<SessionSummary>> {
        let mut summaries = Vec::new();
        for hit in hits {
            let rows: Vec<ThreadSearchRow> = self.engine.query_with(
                "SELECT record_id, title, workspace, updated_at, \
                 (SELECT count() FROM message WHERE thread_id = $thread GROUP ALL)[0].count AS message_count, \
                 (SELECT created_at FROM message WHERE thread_id = $thread ORDER BY created_at DESC LIMIT 1)[0].created_at AS last_message_at \
                 FROM thread WHERE record_id = $thread_id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("thread", Value::from_t(RecordId::new("thread", hit.thread_id.as_str()))),
                    ("thread_id", Value::from_t(hit.thread_id.clone())),
                    ("owner", Value::from_t(self.owner_id.clone())),
                ],
            ).await.map_err(Self::query_error)?;
            if let Some(row) = rows.into_iter().next() {
                let demoted = row.workspace.as_deref().is_some_and(|workspace| DEMOTED_SOURCES.contains(&workspace));
                if !demoted || true {
                    summaries.push(SessionSummary {
                        thread_id: row.record_id,
                        title: row.title,
                        workspace: row.workspace,
                        message_count: row.message_count.unwrap_or_default().max(0) as u64,
                        last_message_at: row.last_message_at.unwrap_or(row.updated_at).to_string(),
                        demoted,
                    });
                }
            }
        }
        Ok(summaries)
    }

    async fn hits(&self, statement: &str, params: Vec<(&'static str, Value)>, strategy: &str) -> Result<SearchResults> {
        let rows = self.execute_rows(statement, params).await?;
        let scanned = rows.len();
        let hits = rows.into_iter().map(|row| {
            let (content, truncated) = truncate(&row.parts);
            SearchHit {
                message_id: row.record_id,
                thread_id: match row.thread_id.key { surrealdb::types::RecordIdKey::String(id) => id, key => serde_json::to_string(&key).unwrap_or_default() },
                role: row.role,
                content,
                created_at: row.created_at.to_string(),
                score: row.score.unwrap_or_default(),
                truncated,
            }
        }).collect::<Vec<_>>();
        let sessions = self.summaries(&hits).await?;
        Ok(SearchResults { hits, sessions, strategy: strategy.to_string(), scanned })
    }
}

#[async_trait]
impl SessionSearchRepository for SurrealSessionSearchRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        let owner = Value::from_t(self.owner_id.clone());
        match request.mode() {
            SearchMode::Discovery => {
                let query = request.query.as_deref().unwrap_or_default().trim();
                if query.is_empty() { return Ok(SearchResults { strategy: "fulltext_bm25".into(), ..Default::default() }); }
                let limit = request.limit.unwrap_or(DISCOVER_MAX_RESULTS).min(DISCOVER_MAX_RESULTS);
                let mut statement = "SELECT record_id, thread_id, role, parts, created_at, search::score(0) AS score FROM message WHERE owner_id = $owner AND role IN ['user','assistant','system'] AND thread_id IN (SELECT VALUE id FROM thread WHERE owner_id = $owner AND workspace NOT IN ['kanban','subagent','tool']) AND search_text @0@ $query AND ($after = '' OR created_at >= <datetime>$after) AND ($before = '' OR created_at <= <datetime>$before) ORDER BY score DESC LIMIT $scan".to_string();
                if !request.include_demoted { statement.push_str(";"); } else { statement = statement.replace(" AND workspace NOT IN ['kanban','subagent','tool']", ""); }
                let rows = self.execute_rows(&statement, vec![
                    ("owner", owner), ("query", Value::from_t(query.to_string())),
                    ("after", Value::from_t(request.after.clone().unwrap_or_default())),
                    ("before", Value::from_t(request.before.clone().unwrap_or_default())),
                    ("scan", Value::from_t(DISCOVER_SCAN_LIMIT as i64)),
                ]).await?;
                let scanned = rows.len();
                let mut seen = std::collections::HashSet::new();
                let mut hits = Vec::new();
                for row in rows {
                    let thread_id = record_key(row.thread_id.key);
                    if seen.insert(thread_id.clone()) {
                        if !request.include_demoted && self.is_demoted(&thread_id).await? { continue; }
                        let (content, truncated) = truncate(&row.parts);
                        hits.push(SearchHit { message_id: row.record_id, thread_id, role: row.role, content, created_at: row.created_at.to_string(), score: row.score.unwrap_or_default(), truncated });
                        if hits.len() >= limit { break; }
                    }
                }
                let sessions = self.summaries(&hits).await?;
                Ok(SearchResults { hits, sessions, strategy: "fulltext_bm25".into(), scanned })
            }
            SearchMode::Scroll => {
                let Some(thread) = request.session_id.as_deref() else { return Ok(empty("scroll")); };
                let Some(anchor) = request.around_message_id.as_deref() else { return self.search_sessions(&SearchQuery { session_id: request.session_id.clone(), limit: request.limit, after: request.after.clone(), before: request.before.clone(), ..Default::default() }).await; };
                let thread_id = ThreadId::from_str(thread).map_err(|e| PhoenixError::Invalid(e.to_string()))?;
                if self.core.get_thread_for_owner(thread, &self.owner_id).await.map_err(Self::query_error)?.is_none() { return Ok(empty("scroll")); }
                let messages = self.core.list_messages_for_owner(thread, &self.owner_id, 10_000).await.map_err(Self::query_error)?;
                let Some(index) = messages.iter().position(|m| m.record_id == anchor) else { return Ok(empty("scroll")); };
                let window = request.limit.unwrap_or(10).clamp(1,100);
                let start=index.saturating_sub(window); let end=(index+window+1).min(messages.len());
                let hits=messages[start..end].iter().map(|m| { let (content,truncated)=truncate(&m.parts); SearchHit { message_id:m.record_id.clone(),thread_id:thread.to_string(),role:m.role.clone(),content,created_at:m.created_at.to_string(),score:0.0,truncated } }).collect::<Vec<_>>();
                let sessions=self.summaries(&hits).await?;
                let _=thread_id;
                Ok(SearchResults { scanned:hits.len(),hits,sessions,strategy:"scroll".into() })
            }
            SearchMode::Read => {
                let Some(thread) = request.session_id.as_deref() else { return self.search_sessions(&SearchQuery { ..Default::default() }).await; };
                let id=ThreadId::from_str(thread).map_err(|e| PhoenixError::Invalid(e.to_string()))?;
                if self.core.get_thread_for_owner(thread,&self.owner_id).await.map_err(Self::query_error)?.is_none() { return Ok(empty("read")); }
                let limit=request.limit.unwrap_or(200).clamp(1,1000);
                let rows=self.core.list_messages_for_owner(thread,&self.owner_id,limit).await.map_err(Self::query_error)?;
                let hits=rows.into_iter().filter(|m|request.after.as_deref().is_none_or(|a|m.created_at.to_string().as_str()>=a)&&request.before.as_deref().is_none_or(|b|m.created_at.to_string().as_str()<=b)).map(|m|{let(content,truncated)=truncate(&m.parts);SearchHit{message_id:m.record_id,thread_id:thread.to_string(),role:m.role,content,created_at:m.created_at.to_string(),score:0.0,truncated}}).collect::<Vec<_>>();
                let sessions=self.summaries(&hits).await?;
                let _=id;
                Ok(SearchResults{scanned:hits.len(),hits,sessions,strategy:"read".into()})
            }
            SearchMode::Browse => {
                let limit=request.limit.unwrap_or(50).clamp(1,500);
                let threads: Vec<ThreadSearchRow>=self.engine.query_with("SELECT record_id,title,workspace,updated_at,(SELECT count() FROM message WHERE thread_id = thread.id AND owner_id = $owner GROUP ALL)[0].count AS message_count,(SELECT created_at FROM message WHERE thread_id = thread.id AND owner_id = $owner ORDER BY created_at DESC LIMIT 1)[0].created_at AS last_message_at FROM thread WHERE owner_id = $owner ORDER BY updated_at DESC LIMIT $limit;",vec![("owner",owner),("limit",Value::from_t(limit as i64))]).await.map_err(Self::query_error)?;
                let sessions=threads.into_iter().filter_map(|row|{let workspace=row.workspace.clone();let demoted=workspace.as_deref().is_some_and(|v|DEMOTED_SOURCES.contains(&v));let hidden=workspace.as_deref().is_some_and(|v|HIDDEN_SOURCES.contains(&v));(!hidden&&(request.include_demoted||!demoted)).then_some(SessionSummary{thread_id:row.record_id,title:row.title,workspace,message_count:row.message_count.unwrap_or_default().max(0) as u64,last_message_at:row.last_message_at.unwrap_or(row.updated_at).to_string(),demoted})}).collect();
                Ok(SearchResults{hits:Vec::new(),sessions,strategy:"browse".into(),scanned:0})
            }
        }
    }
}

impl SurrealSessionSearchRepository {
    async fn is_demoted(&self, thread_id:&str)->Result<bool>{
        let rows:Vec<ThreadSearchRow>=self.engine.query_with("SELECT record_id,title,workspace,updated_at FROM thread WHERE record_id=$id AND owner_id=$owner LIMIT 1;",vec![("id",Value::from_t(thread_id.to_string())),("owner",Value::from_t(self.owner_id.clone()))]).await.map_err(Self::query_error)?;
        Ok(rows.first().and_then(|r|r.workspace.as_deref()).is_some_and(|v|DEMOTED_SOURCES.contains(&v)))
    }
}

fn truncate(text:&str)->(String,bool){if text.chars().count()<=READ_MAX_CONTENT{return(text.to_string(),false)}(text.chars().take(READ_MAX_CONTENT).collect(),true)}
fn empty(strategy:&str)->SearchResults{SearchResults{strategy:strategy.into(),..Default::default()}}
fn record_key(key:surrealdb::types::RecordIdKey)->String{match key{surrealdb::types::RecordIdKey::String(v)=>v, surrealdb::types::RecordIdKey::Uuid(v)=>v.to_string(), surrealdb::types::RecordIdKey::Number(v)=>v.to_string(), other=>serde_json::to_string(&other).unwrap_or_default()}}
