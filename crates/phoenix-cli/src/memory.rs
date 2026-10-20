//! The `phoenix memory` command.
//!
//! The command is the operator's window into the memory subsystem: what the agent
//! remembers, what it contradicts, what it knows about the user, and how the whole
//! thing can be backed up and restored.

use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_memory::{
    Consent, ContextAssembler, HybridRetriever, MemoryService, MemoryType, PreferenceService,
    Provenance, ProvenanceSource, RetrievalOptions, Sensitivity,
};
use serde_json::json;

use crate::cli::{
    MemoryArgs, MemoryIdArgs, MemoryImportArgs, MemoryListArgs, MemoryPreferenceSubcommand,
    MemoryRecallArgs, MemoryResolveArgs, MemoryScopeArgs, MemorySubcommand,
};

/// Open the memory service over the configured database.
fn open_memory(config: &Config) -> Result<MemoryService> {
    let (store, _) = crate::exec::open_store(config, false)?;
    Ok(MemoryService::new(std::sync::Arc::new(store))
        .with_retention_days(config.memory.retention_days))
}

fn scope_of(config: &Config, scope: &Option<String>) -> String {
    scope
        .clone()
        .unwrap_or_else(|| config.memory.scope_name())
}

pub async fn run(args: MemoryArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let memory = open_memory(&config)?;
    match args.command {
        MemorySubcommand::Pending => {
            println!(
                "{}",
                serde_json::to_string_pretty(&memory.pending_proposals().await?)?
            );
        }
        MemorySubcommand::Approve(args) => match memory.approve_proposal(&args.id).await? {
            Some(id) => println!("Approved memory proposal {}; saved memory {}", args.id, id),
            None => bail!("pending memory proposal `{}` was not found", args.id),
        },
        MemorySubcommand::Reject(args) => {
            if !memory.reject_proposal(&args.id).await? {
                bail!("pending memory proposal `{}` was not found", args.id);
            }
            println!("Rejected memory proposal {}", args.id);
        }
        MemorySubcommand::List(args) => list(&memory, &config, args).await?,
        MemorySubcommand::Recall(args) => recall(&memory, &config, args).await?,
        MemorySubcommand::Types => types(),
        MemorySubcommand::Overview(args) => overview(&memory, &config, args).await?,
        MemorySubcommand::Preferences(command) => {
            preferences(&memory, &config, command).await?
        }
        MemorySubcommand::Graph(args) => graph(&memory, args).await?,
        MemorySubcommand::Conflicts(args) => conflicts(&memory, &config, args).await?,
        MemorySubcommand::ResolveConflict(args) => resolve_conflict(&memory, args).await?,
        MemorySubcommand::Consolidate(args) => consolidate(&memory, &config, args).await?,
        MemorySubcommand::Export(args) => export(&memory, &config, args).await?,
        MemorySubcommand::Import(args) => import(&memory, &config, args).await?,
    }
    Ok(())
}

/// List the live records of a scope.
async fn list(
    memory: &MemoryService,
    config: &Config,
    args: MemoryListArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let limit = args.limit.clamp(1, 500);
    let types = match &args.memory_type {
        Some(name) => match MemoryType::parse(name) {
            Some(memory_type) => vec![memory_type],
            None => bail!("`{name}` is not a known memory type"),
        },
        None => Vec::new(),
    };
    let mut items = Vec::new();
    for memory_type in &types {
        items.extend(memory.list_typed(*memory_type, &scope, limit).await?);
    }
    if types.is_empty() {
        let filter = phoenix_storage::MemoryRecordFilter {
            scope: Some(scope.clone()),
            state: Some(phoenix_memory::MemoryState::Active.as_str().to_string()),
            ..phoenix_storage::MemoryRecordFilter::default()
        };
        for row in memory.store().list_memory_records(&filter, limit).await? {
            items.push(phoenix_memory::row_to_item(row));
        }
    }
    if items.is_empty() {
        println!("no memories in scope {scope}");
        return Ok(());
    }
    for item in items.iter().take(limit) {
        println!(
            "{} [{}] confidence {:.2} salience {:.2} {}",
            item.id,
            item.memory_type.as_str(),
            item.confidence,
            item.salience,
            item.summary.as_deref().unwrap_or(&item.content)
        );
    }
    Ok(())
}

/// Search the memories with hybrid retrieval.
async fn recall(memory: &MemoryService, config: &Config, args: MemoryRecallArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let types = match &args.memory_type {
        Some(name) => match MemoryType::parse(name) {
            Some(memory_type) => vec![memory_type],
            None => bail!("`{name}` is not a known memory type"),
        },
        None => Vec::new(),
    };
    let mut options = RetrievalOptions {
        limit: args.limit.clamp(1, 50),
        types,
        ..RetrievalOptions::default()
    };
    if !config.memory.hybrid_search {
        options.vector_weight = 0.0;
    }
    let retriever = HybridRetriever::new(memory.clone());
    let hits = retriever.retrieve(&args.query, Some(&scope), &options).await?;
    if hits.is_empty() {
        println!("no matching memories");
        return Ok(());
    }
    for hit in hits {
        println!(
            "{} [{}] relevance {:.3} (lexical {:?}, vector {:?}) {}",
            hit.item.id,
            hit.item.memory_type.as_str(),
            hit.score,
            hit.lexical_rank,
            hit.vector_rank,
            hit.item.summary.as_deref().unwrap_or(&hit.item.content)
        );
    }
    Ok(())
}

/// Print the memory taxonomy.
fn types() {
    println!("{:<16} {:>8} {:>10} {:>10} {:>8}  {}", "TYPE", "RETENTION", "CONFIDENCE", "SALIENCE", "TIER", "NOTES");
    for memory_type in MemoryType::ALL {
        let mut notes = Vec::new();
        if memory_type.is_transient() {
            notes.push("transient");
        }
        if memory_type.is_private() {
            notes.push("private");
        }
        if memory_type.requires_provenance() {
            notes.push("needs provenance");
        }
        if memory_type.is_keyed_slot() {
            notes.push("keyed slot");
        }
        println!(
            "{:<16} {:>8} {:>10.2} {:>10.2} {:>8}  {}",
            memory_type.as_str(),
            memory_type.default_retention_days(),
            memory_type.default_confidence(),
            memory_type.default_salience(),
            memory_type
                .cognitive_tier()
                .map(|tier| tier.as_str())
                .unwrap_or("-"),
            notes.join(", ")
        );
    }
}

/// Print the live record count of every memory type.
async fn overview(
    memory: &MemoryService,
    config: &Config,
    args: MemoryScopeArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let counts = memory.overview(&scope).await?;
    if counts.is_empty() {
        println!("no memories in scope {scope}");
        return Ok(());
    }
    for (memory_type, count) in counts {
        println!("{:<16} {count}", memory_type.as_str());
    }
    Ok(())
}

/// Read or write the user preferences.
async fn preferences(
    memory: &MemoryService,
    config: &Config,
    command: MemoryPreferenceSubcommand,
) -> Result<()> {
    let service = PreferenceService::new(memory.clone());
    match command {
        MemoryPreferenceSubcommand::List(args) => {
            let scope = scope_of(config, &args.scope);
            for preference in service.list(&scope).await? {
                println!(
                    "{} {} = {} (sensitivity {}, consent {}, {})",
                    preference.id,
                    preference.key,
                    preference.value,
                    preference.sensitivity.as_str(),
                    preference.consent.as_str(),
                    if preference.is_applicable() {
                        "applicable"
                    } else {
                        "not applied"
                    }
                );
            }
        }
        MemoryPreferenceSubcommand::Set(args) => {
            let scope = scope_of(config, &args.scope);
            let sensitivity = Sensitivity::parse(&args.sensitivity).ok_or_else(|| {
                anyhow::anyhow!(
                    "`{}` is not a known sensitivity; use public, normal, private or secret",
                    args.sensitivity
                )
            })?;
            let preference = service
                .set(
                    &scope,
                    &args.subject,
                    &args.key,
                    &args.value,
                    sensitivity,
                    Consent::Granted,
                )
                .await?;
            println!(
                "recorded preference {} (sensitivity {})",
                preference.key,
                preference.sensitivity.as_str()
            );
        }
        MemoryPreferenceSubcommand::Remove(args) => {
            if !service.remove(&args.id).await? {
                bail!("preference `{}` was not found", args.id);
            }
            println!("withdrew preference {}", args.id);
        }
    }
    Ok(())
}

/// Print the knowledge-graph edges of a record.
async fn graph(memory: &MemoryService, args: MemoryIdArgs) -> Result<()> {
    let links = memory.links(&args.id).await?;
    if links.is_empty() {
        println!("no links for {}", args.id);
        return Ok(());
    }
    for link in links {
        println!(
            "{} -{}-> {} (weight {:.2})",
            link.from_id, link.relation, link.to_id, link.weight
        );
    }
    Ok(())
}

/// Print the detected contradictions.
async fn conflicts(
    memory: &MemoryService,
    config: &Config,
    args: MemoryScopeArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let conflicts = memory.store().list_memory_conflicts(&scope, Some("open"), 100).await?;
    if conflicts.is_empty() {
        println!("no open conflicts in scope {scope}");
        return Ok(());
    }
    for conflict in conflicts {
        println!(
            "{} {} ({} vs {})",
            conflict.id, conflict.subject, conflict.record_a, conflict.record_b
        );
    }
    Ok(())
}

/// Resolve a contradiction.
async fn resolve_conflict(memory: &MemoryService, args: MemoryResolveArgs) -> Result<()> {
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone());
    let resolution = args
        .resolution
        .clone()
        .unwrap_or_else(|| "resolved by the operator".to_string());
    if !consolidation
        .resolve_conflict(&args.id, &args.keep, &args.refute, &resolution)
        .await?
    {
        bail!("conflict `{}` was not found or is not open", args.id);
    }
    println!("resolved conflict {}; kept {}", args.id, args.keep);
    Ok(())
}

/// Run one consolidation pass.
async fn consolidate(
    memory: &MemoryService,
    config: &Config,
    args: MemoryScopeArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone()).with_policy(
        phoenix_memory::ConsolidationPolicy {
            max_items_per_type: config.memory.max_items_per_type,
            ..phoenix_memory::ConsolidationPolicy::default()
        },
    );
    let report = consolidation.consolidate(&scope).await?;
    println!(
        "consolidated scope {scope}: {} expired, {} deduplicated, {} promoted, {} conflicts, {} trimmed",
        report.expired,
        report.deduplicated,
        report.promoted.len(),
        report.conflicts.len(),
        report.trimmed
    );
    Ok(())
}

/// Export the memory of a scope as JSON.
///
/// The export is the backup path: the whole record store, the knowledge graph, the
/// preferences and the summaries, in a form that can be imported again.
async fn export(
    memory: &MemoryService,
    config: &Config,
    args: MemoryScopeArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let filter = phoenix_storage::MemoryRecordFilter {
        scope: Some(scope.clone()),
        ..phoenix_storage::MemoryRecordFilter::default()
    };
    let rows = memory.store().list_memory_records(&filter, 5_000).await?;
    let records: Vec<serde_json::Value> = rows
        .into_iter()
        .map(phoenix_memory::row_to_item)
        .map(|item| serde_json::to_value(&item).unwrap_or(serde_json::Value::Null))
        .collect();
    let preferences = PreferenceService::new(memory.clone())
        .list(&scope)
        .await?
        .into_iter()
        .map(|preference| serde_json::to_value(&preference).unwrap_or(serde_json::Value::Null))
        .collect::<Vec<_>>();
    let summaries = memory
        .summaries(&scope, None, 500)
        .await?
        .into_iter()
        .map(|summary| serde_json::to_value(&summary).unwrap_or(serde_json::Value::Null))
        .collect::<Vec<_>>();
    let assembler = ContextAssembler::new(memory.clone());
    let digest = assembler.parametric_digest(&scope, 4_096).await?;
    let payload = json!({
        "version": 1,
        "scope": scope,
        "exported_at": chrono::Utc::now().to_rfc3339(),
        "records": records,
        "preferences": preferences,
        "summaries": summaries,
        "parametric_digest": digest.text,
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

/// Import memory records from a JSON export.
async fn import(
    memory: &MemoryService,
    config: &Config,
    args: MemoryImportArgs,
) -> Result<()> {
    let raw = if args.path == "-" {
        let mut buffer = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)?;
        buffer
    } else {
        std::fs::read_to_string(&args.path)
            .with_context(|| format!("cannot read `{}`", args.path))?
    };
    let payload: serde_json::Value = serde_json::from_str(&raw)?;
    let scope = args
        .scope
        .clone()
        .or_else(|| {
            payload
                .get("scope")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| config.memory.scope_name());
    let records = payload
        .get("records")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let mut imported = 0usize;
    for record in records {
        let content = record
            .get("content")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if content.trim().is_empty() {
            continue;
        }
        let memory_type = record
            .get("memory_type")
            .and_then(|value| value.as_str())
            .and_then(MemoryType::parse)
            .unwrap_or(MemoryType::Note);
        let provenance = Provenance::single(ProvenanceSource::new("import"));
        let request = phoenix_memory::MemoryWrite {
            memory_type: Some(memory_type),
            scope: Some(scope.clone()),
            content: content.to_string(),
            summary: record
                .get("summary")
                .and_then(|value| value.as_str())
                .map(str::to_string),
            tags: record
                .get("tags")
                .and_then(|value| value.as_array())
                .map(|tags| {
                    tags.iter()
                        .filter_map(|tag| tag.as_str())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            source_kind: Some("import".to_string()),
            provenance,
            ..phoenix_memory::MemoryWrite::default()
        };
        if memory.write(request).await.is_ok() {
            imported += 1;
        }
    }
    println!("imported {imported} records into scope {scope}");
    Ok(())
}
