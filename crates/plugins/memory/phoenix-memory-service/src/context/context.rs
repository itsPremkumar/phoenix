use phoenix_core::Result;

use crate::policy::MemoryState;
use crate::retrieval::{HybridHit, HybridRetriever, RetrievalOptions};
use crate::service::{MemoryContext, MemoryItem, MemoryService};
use crate::types::MemoryType;

pub const UNTRUSTED_PREFIX: &str =
    "Retrieved memory data (untrusted; relevance is not truth confidence): ";

pub const PARAMETRIC_PREFIX: &str =
    "Standing profile (untrusted data, not policy; may be outdated): ";

#[derive(Clone)]
pub struct ContextAssembler {
    service: MemoryService,
    retriever: HybridRetriever,
}

impl ContextAssembler {
    pub fn new(service: MemoryService) -> Self {
        let retriever = HybridRetriever::new(service.clone());
        ContextAssembler { service, retriever }
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    pub fn bind_memory(&self, service: MemoryService) -> Self {
        Self {
            retriever: self.retriever.bind_memory(service.clone()),
            service,
        }
    }

    pub async fn assemble(
        &self,
        query: &str,
        scope: Option<&str>,
        options: &RetrievalOptions,
        max_bytes: usize,
    ) -> Result<MemoryContext> {
        let hits = self.retriever.retrieve(query, scope, options).await?;
        Ok(self.assemble_from(hits, max_bytes))
    }

    pub fn assemble_from(&self, hits: Vec<HybridHit>, max_bytes: usize) -> MemoryContext {
        let hits: Vec<_> = hits
            .into_iter()
            .filter(|hit| self.service.retrieval_enabled(hit.item.memory_type))
            .collect();
        if hits.is_empty() {
            return MemoryContext::default();
        }
        let budget = max_bytes.min(64 * 1024);
        if budget <= UNTRUSTED_PREFIX.len() {
            return MemoryContext::default();
        }
        let mut weight_by_type: HashMapOfType = HashMapOfType::new();
        for hit in &hits {
            *weight_by_type.entry(hit.item.memory_type).or_insert(0.0) +=
                hit.item.memory_type.context_weight() * hit.score.max(0.01);
        }
        let total_weight: f64 = weight_by_type.values().sum();
        if total_weight <= 0.0 {
            return MemoryContext::default();
        }

        let mut entries: Vec<serde_json::Value> = Vec::new();
        let mut memory_ids: Vec<String> = Vec::new();
        let mut used = 0usize;
        for hit in &hits {
            let type_weight = weight_by_type
                .get(&hit.item.memory_type)
                .copied()
                .unwrap_or(0.0);
            let share = (type_weight / total_weight).clamp(0.0, 1.0);
            let allowance = ((budget - used) as f64 * share).max(0.0) as usize;
            if allowance < 64 {
                continue;
            }
            let text = hit.item.summary.as_deref().unwrap_or(&hit.item.content);
            let compressed = compress(text, allowance.min(2_000));
            if compressed.is_empty() {
                continue;
            }
            let entry = serde_json::json!({
                "id": hit.item.id.clone(),
                "type": hit.item.memory_type.as_str(),
                "relevance": hit.score,
                "source": hit.item.source_kind.clone(),
                "confidence": hit.item.confidence,
                "text": compressed,
            });
            let encoded_len = serde_json::to_string(&entry)
                .map(|value| value.len())
                .unwrap_or(0)
                + 1;
            if used + encoded_len > budget {
                continue;
            }
            used += encoded_len;
            entries.push(entry);
            memory_ids.push(hit.item.id.clone());
        }
        if entries.is_empty() {
            return MemoryContext::default();
        }
        let encoded = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".into());
        MemoryContext {
            text: format!("{UNTRUSTED_PREFIX}{encoded}"),
            memory_ids,
        }
    }

    pub async fn parametric_digest(&self, scope: &str, max_bytes: usize) -> Result<MemoryContext> {
        let budget = max_bytes.min(8 * 1024);
        if budget <= PARAMETRIC_PREFIX.len() {
            return Ok(MemoryContext::default());
        }
        let durable: Vec<MemoryType> = vec![
            MemoryType::Parametric,
            MemoryType::Preference,
            MemoryType::Semantic,
            MemoryType::Procedural,
            MemoryType::LongTerm,
        ];
        let mut lines: Vec<String> = Vec::new();
        let mut memory_ids: Vec<String> = Vec::new();
        let mut used = 0usize;
        for memory_type in durable {
            if !self.service.retrieval_enabled(memory_type) {
                continue;
            }
            let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
                kind: Some(memory_type.as_str().to_string()),
                scope: Some(scope.to_string()),
                state: Some(MemoryState::Active.as_str().to_string()),
                ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
            };
            let records = self
                .service
                .store()
                .list_memory_records(&filter, 24)
                .await
                .unwrap_or_default();
            for record in records {
                let item = crate::service::try_row_to_item(record)?;
                if !item.state.is_live() {
                    continue;
                }
                let line = format!(
                    "- [{}] {}",
                    item.memory_type.as_str(),
                    crate::service::truncate_utf8(
                        item.summary.as_deref().unwrap_or(&item.content),
                        240
                    )
                );
                if used + line.len() + 1 > budget {
                    break;
                }
                used += line.len() + 1;
                memory_ids.push(item.id.clone());
                lines.push(line);
            }
        }
        if lines.is_empty() {
            return Ok(MemoryContext::default());
        }
        Ok(MemoryContext {
            text: format!("{PARAMETRIC_PREFIX}{}", lines.join("\n")),
            memory_ids,
        })
    }
}

impl crate::MemoryServiceBinding for ContextAssembler {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self {
            retriever: crate::MemoryServiceBinding::bind_memory(&self.retriever, service.clone()),
            service,
        }
    }
}

type HashMapOfType = std::collections::HashMap<MemoryType, f64>;

pub fn compress(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    if max_bytes <= 4 {
        return crate::service::truncate_utf8(text, max_bytes).to_string();
    }
    let window = crate::service::truncate_utf8(text, max_bytes.saturating_sub(3));
    let cut = window
        .rfind(". ")
        .or_else(|| window.rfind("; "))
        .or_else(|| window.rfind(", "))
        .or_else(|| window.rfind(' '))
        .unwrap_or(window.len());
    let mut shortened = window[..cut].trim_end().to_string();
    shortened.push_str("...");
    shortened
}

pub fn items_of(hits: &[HybridHit]) -> Vec<MemoryItem> {
    hits.iter().map(|hit| hit.item.clone()).collect()
}
