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
    MemoryArgs, MemoryBackupArgs, MemoryBeliefSubcommand, MemoryBenchmarkArgs, MemoryDecideArgs,
    MemoryExperienceSubcommand, MemoryIdArgs, MemoryImportArgs, MemoryListArgs, MemoryOutcomeArgs,
    MemoryPreferenceSubcommand, MemoryRecallArgs, MemoryResolveArgs, MemoryRestoreArgs,
    MemoryScopeArgs, MemorySubcommand, MemorySummarizeArgs, SurrealMemorySubcommand,
};

async fn surreal_memory(config: &Config, command: SurrealMemorySubcommand) -> Result<()> {
    use phoenix_storage_surrealdb::{
        RecallQuery, SurrealConfig, SurrealEngine, SurrealMemoryStore,
    };

    let surreal = &config.database.surreal;
    let surreal_config =
        SurrealConfig::from_phoenix_database(&config.database).map_err(anyhow::Error::msg)?;
    let engine = SurrealEngine::open(&surreal_config).await?;
    let memory = SurrealMemoryStore::new(engine.clone());

    match command {
        SurrealMemorySubcommand::Status => {
            engine.health_check().await?;
            println!(
                "SurrealDB {} is ready (namespace={}, database={})",
                phoenix_storage_surrealdb::ENGINE_VERSION,
                surreal.namespace,
                surreal.database
            );
        }
        SurrealMemorySubcommand::List {
            owner,
            scope,
            limit,
        } => {
            let items = memory.list(&owner, &scope, limit.clamp(1, 256)).await?;
            println!("{} active memory record(s)", items.len());
            for item in items {
                println!("{} [{}] {}", item.record_id, item.memory_type, item.content);
            }
        }
        SurrealMemorySubcommand::Write {
            content,
            owner,
            scope,
            memory_type,
            summary,
            tags,
        } => {
            let id = memory
                .write_text(
                    &owner,
                    &scope,
                    &memory_type,
                    &content,
                    summary.as_deref(),
                    tags,
                )
                .await?;
            println!("stored memory {id} in scope {scope}");
        }
        SurrealMemorySubcommand::Recall {
            query,
            owner,
            scope,
            limit,
        } => {
            let vector = phoenix_memory::HashingEmbedder::default().embed_sync(&query);
            let result = memory
                .recall(&RecallQuery::hybrid(
                    &query,
                    &owner,
                    &scope,
                    vector,
                    limit.clamp(1, 128),
                ))
                .await?;
            println!(
                "mode=hybrid trace={} hits={}",
                result.trace.trace_id,
                result.hits.len()
            );
            for hit in result.hits {
                println!(
                    "{} score={:.5} {}",
                    hit.record_id, hit.rrf_score, hit.content
                );
            }
        }
        SurrealMemorySubcommand::Forget { record_id, owner } => {
            if memory.forget(&owner, &record_id).await? {
                println!("forgot memory {record_id}");
            } else {
                bail!("memory `{record_id}` was not found for owner `{owner}`");
            }
        }
        SurrealMemorySubcommand::Graph {
            record_id,
            owner,
            scope,
            limit,
        } => {
            let related = memory
                .related_scoped(&owner, &scope, &record_id, limit.clamp(1, 256))
                .await?;
            for record in related {
                println!(
                    "{} [{}] {}",
                    record.record_id, record.memory_type, record.content
                );
            }
        }
    }
    Ok(())
}

/// Run one repair pass over the memory store.
async fn repair(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let sentinel = phoenix_memory::Sentinel::new(memory.clone());
    let report = sentinel.repair(&scope).await?;
    println!("repair pass on scope {scope}: {}", report.summary());
    Ok(())
}

/// Read or record what the agent believes.
async fn belief(
    memory: &MemoryService,
    config: &Config,
    command: MemoryBeliefSubcommand,
) -> Result<()> {
    let service = phoenix_memory::EpistemicService::new(memory.clone());
    match command {
        MemoryBeliefSubcommand::List(args) => {
            let scope = scope_of(config, &args.scope);
            let beliefs = service.beliefs(&scope).await?;
            if beliefs.is_empty() {
                println!("the agent holds no beliefs in scope {scope}");
                return Ok(());
            }
            for belief in beliefs {
                println!(
                    "{} [{}] {} (confidence {:.2})",
                    belief.id,
                    belief.status.as_str(),
                    belief.proposition,
                    belief.confidence
                );
                if let Some(reason) = &belief.reason {
                    println!("  reason: {reason}");
                }
            }
        }
        MemoryBeliefSubcommand::Claim(args) => {
            let scope = scope_of(config, &args.scope);
            let claim = phoenix_memory::BeliefClaim {
                scope: Some(scope),
                proposition: args.proposition.clone(),
                subject: args.subject.clone(),
                confidence: Some(args.confidence),
                evidence: Vec::new(),
                reason: args.reason.clone(),
                agent_id: None,
            };
            let belief = service.claim(claim).await?;
            println!(
                "belief {} recorded: {} (confidence {:.2})",
                belief.id, belief.proposition, belief.confidence
            );
        }
        MemoryBeliefSubcommand::Retract(args) => {
            if !service.retract(&args.id, None).await? {
                bail!("belief `{}` was not found", args.id);
            }
            println!("withdrew belief {}", args.id);
        }
    }
    Ok(())
}

/// Read or record what worked.
async fn experience(
    memory: &MemoryService,
    config: &Config,
    command: MemoryExperienceSubcommand,
) -> Result<()> {
    let service = phoenix_memory::EpistemicService::new(memory.clone());
    match command {
        MemoryExperienceSubcommand::List(args) => {
            let scope = scope_of(config, &args.scope);
            let experiences = service.experiences(&scope).await?;
            if experiences.is_empty() {
                println!("no experiences in scope {scope}");
                return Ok(());
            }
            for experience in experiences {
                println!(
                    "{} {}{} ({} success, {} failure, needs {})",
                    experience.id,
                    if experience.is_usable() {
                        ""
                    } else {
                        "[not usable] "
                    },
                    experience.situation,
                    experience.success_count,
                    experience.failure_count,
                    experience.min_evidence
                );
            }
        }
        MemoryExperienceSubcommand::Record(args) => {
            let scope = scope_of(config, &args.scope);
            let request = phoenix_memory::ExperienceRecord {
                scope: Some(scope),
                situation: args.situation.clone(),
                action: args.action.clone(),
                outcome: args.outcome.clone(),
                evidence: None,
                success: args.success,
                min_evidence: Some(args.min_evidence),
            };
            let experience = service.record_experience(request).await?;
            println!(
                "experience {} recorded ({} success so far, needs {})",
                experience.id, experience.success_count, experience.min_evidence
            );
        }
        MemoryExperienceSubcommand::Outcome(args) => {
            if !service
                .record_experience_outcome(&args.id, args.success, None)
                .await?
            {
                bail!("experience `{}` was not found", args.id);
            }
            println!(
                "recorded a {} outcome for experience {}",
                if args.success { "successful" } else { "failed" },
                args.id
            );
        }
    }
    Ok(())
}

/// Report what the agents in a shared scope agree on, and where they differ.
async fn consensus(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let service = phoenix_memory::ConsensusService::new(memory.clone());
    let reports = service.report(&scope).await?;
    if reports.is_empty() {
        println!("no subject in scope {scope} was written about by more than one agent");
        return Ok(());
    }
    for report in &reports {
        println!("{} [{}]", report.subject, report.agents.join(", "));
        for statement in &report.agreed {
            println!("  agreed    {statement}");
        }
        for statement in &report.divergent {
            println!(
                "  diverges  {} (agent {}): {}",
                statement.record_id, statement.agent_id, statement.content
            );
        }
    }
    let divergences = reports
        .iter()
        .filter(|report| report.has_divergence())
        .count();
    if divergences > 0 {
        println!(
            "{divergences} subject(s) the agents disagree about; record them as conflicts with `phoenix memory conflicts`"
        );
    }
    Ok(())
}

/// The consolidation service, with a model conflict detector when one is configured.
///
/// The heuristic detector finds the candidates and the model decides. Without a model
/// the heuristic verdict stands on its own.
fn cli_consolidation_service(
    memory: &MemoryService,
    config: &Config,
) -> Result<phoenix_memory::ConsolidationService> {
    let service = phoenix_memory::ConsolidationService::new(memory.clone()).with_policy(
        phoenix_memory::ConsolidationPolicy {
            max_items_per_type: config.memory.max_items_per_type,
            ..phoenix_memory::ConsolidationPolicy::default()
        },
    );
    if !config.memory.model_conflict_detection {
        return Ok(service);
    }
    let Some(model) = config.default_model.clone() else {
        return Ok(service);
    };
    let router = phoenix_models::build_router(config, None, None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    Ok(service.with_detector(std::sync::Arc::new(
        phoenix_memory::ModelConflictDetector::new(std::sync::Arc::new(router), model),
    )))
}

/// The summary service, with a model summarizer when one is configured.
///
/// The extractive summarizer is the fallback: it needs no model, so a summary is never
/// blocked on a provider.
fn cli_summary_service(
    memory: &MemoryService,
    config: &Config,
) -> Result<phoenix_memory::SummaryService> {
    let service = phoenix_memory::SummaryService::new(memory.clone());
    if !config.memory.model_summarization {
        return Ok(service);
    }
    let Some(model) = config.default_model.clone() else {
        return Ok(service);
    };
    let router = phoenix_models::build_router(config, None, None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    Ok(
        service.with_summarizer(std::sync::Arc::new(phoenix_memory::ModelSummarizer::new(
            std::sync::Arc::new(router),
            model,
        ))),
    )
}

/// Open the memory service over the configured database.
fn open_memory(config: &Config) -> Result<MemoryService> {
    let (store, _) = crate::exec::open_store(config, false)?;
    Ok(MemoryService::new(std::sync::Arc::new(store))
        .with_retention_days(config.memory.retention_days)
        .with_decay_enabled(config.memory.decay_enabled)
        // The embedder the configuration names makes the semantic half of hybrid
        // retrieval work; the local embedder is the fallback when none is configured.
        .with_embedder(phoenix_memory::embedder_for(config)))
}

fn scope_of(config: &Config, scope: &Option<String>) -> String {
    scope.clone().unwrap_or_else(|| config.memory.scope_name())
}

pub async fn run(args: MemoryArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let command = match args.command {
        MemorySubcommand::Surreal(args) => return surreal_memory(&config, args.command).await,
        command => command,
    };
    let memory = open_memory(&config)?;
    match command {
        MemorySubcommand::Surreal(_) => unreachable!("SurrealDB memory command returned above"),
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
        MemorySubcommand::Preferences(command) => preferences(&memory, &config, command).await?,
        MemorySubcommand::Graph(args) => graph(&memory, args).await?,
        MemorySubcommand::Conflicts(args) => conflicts(&memory, &config, args).await?,
        MemorySubcommand::ResolveConflict(args) => resolve_conflict(&memory, args).await?,
        MemorySubcommand::Consolidate(args) => consolidate(&memory, &config, args).await?,
        MemorySubcommand::Export(args) => export(&memory, &config, args).await?,
        MemorySubcommand::Import(args) => import(&memory, &config, args).await?,
        MemorySubcommand::Backup(args) => backup(&memory, &config, args).await?,
        MemorySubcommand::Restore(args) => restore(&memory, &config, args).await?,
        MemorySubcommand::Benchmark(args) => benchmark(&memory, args).await?,
        MemorySubcommand::Reinforce(args) => reinforce(&memory, args).await?,
        MemorySubcommand::Outcome(args) => outcome(&memory, args).await?,
        MemorySubcommand::Summarize(args) => summarize(&memory, &config, args).await?,
        MemorySubcommand::Decay(args) => decay(&memory, &config, args).await?,
        MemorySubcommand::Health(args) => health(&memory, &config, args).await?,
        MemorySubcommand::Plan(args) => plan(&memory, &config, args).await?,
        MemorySubcommand::Proposals(args) => proposals(&memory, &config, args).await?,
        MemorySubcommand::Decide(args) => decide(&memory, args).await?,
        MemorySubcommand::Dream(args) => dream(&memory, &config, args).await?,
        MemorySubcommand::Consensus(args) => consensus(&memory, &config, args).await?,
        MemorySubcommand::Belief(command) => belief(&memory, &config, command).await?,
        MemorySubcommand::Experience(command) => experience(&memory, &config, command).await?,
        MemorySubcommand::Repair(args) => repair(&memory, &config, args).await?,
    }
    Ok(())
}

/// Plan a consolidation and print it. Nothing is changed.
async fn plan(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone());
    let proposal = consolidation.plan(&scope).await?;
    println!("consolidation proposal {} for scope {scope}:", proposal.id);
    println!(
        "  {} fact(s) would be distilled from the episodes",
        proposal.plan.facts.len()
    );
    for fact in &proposal.plan.facts {
        println!(
            "    - {} (from {} episodes)",
            fact.subject,
            fact.episodes.len()
        );
    }
    println!(
        "  {} record(s) would be promoted to long-term memory",
        proposal.plan.promote.len()
    );
    println!(
        "  {} record(s) would be expired",
        proposal.plan.expire.len()
    );
    println!(
        "  {} record(s) would be trimmed by the type cap",
        proposal.plan.trim.len()
    );
    println!(
        "  {} contradiction(s) want a decision",
        proposal.plan.conflicts.len()
    );
    if proposal.plan.is_empty() {
        println!("  the plan is empty; there is nothing to consolidate");
    }
    println!(
        "review it with `phoenix memory decide {}` or `phoenix memory proposals`",
        proposal.id
    );
    Ok(())
}

/// List the consolidation proposals waiting for a decision.
async fn proposals(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone());
    let proposals = consolidation.proposals(&scope, Some("pending")).await?;
    if proposals.is_empty() {
        println!("no pending consolidation proposals in scope {scope}");
        return Ok(());
    }
    for proposal in proposals {
        println!(
            "{} created {}: {} fact(s), {} promotion(s), {} expiry(ies), {} conflict(s)",
            proposal.id,
            proposal.created_at,
            proposal.plan.facts.len(),
            proposal.plan.promote.len(),
            proposal.plan.expire.len(),
            proposal.plan.conflicts.len()
        );
    }
    Ok(())
}

/// Apply or refuse a consolidation proposal.
async fn decide(memory: &MemoryService, args: MemoryDecideArgs) -> Result<()> {
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone());
    match args.action.as_str() {
        "apply" => {
            let report = consolidation.apply(&args.id, args.note.as_deref()).await?;
            println!(
                "applied {}: {} promoted, {} expired, {} superseded, {} linked, {} skipped",
                args.id,
                report.promoted,
                report.expired,
                report.superseded,
                report.linked,
                report.skipped
            );
        }
        "reject" => {
            if !consolidation.reject(&args.id, args.note.as_deref()).await? {
                bail!(
                    "consolidation proposal `{}` was not found or is not pending",
                    args.id
                );
            }
            println!("rejected consolidation proposal {}", args.id);
        }
        other => bail!("`{other}` is not a known action; use apply or reject"),
    }
    Ok(())
}

/// Run the dreaming pass.
async fn dream(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let consolidation = phoenix_memory::ConsolidationService::new(memory.clone());
    let report = consolidation.dream(&scope).await?;
    println!(
        "dreaming pass on scope {scope}: {} relation(s) discovered",
        report.linked
    );
    Ok(())
}

/// Report the health of the memory subsystem.
async fn health(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let report = phoenix_memory::report(memory, &scope).await?;
    println!("memory health for scope {scope}");
    println!(
        "  records     {} live, {} expired, {} superseded, {} refuted",
        report.live, report.expired, report.superseded, report.refuted
    );
    println!(
        "  vectors     {} live records carry one, {} are missing from the index",
        report.embedded, report.missing_from_index
    );
    println!("  conflicts   {} open", report.open_conflicts);
    if !report.by_type.is_empty() {
        println!("  by type");
        for entry in &report.by_type {
            println!("    {:<16} {}", entry.memory_type, entry.count);
        }
    }
    if !report.decay.is_empty() {
        println!("  decay");
        for entry in &report.decay {
            println!(
                "    {:<16} {:>6.1} days old, {:>5.0}% of its salience left",
                entry.memory_type,
                entry.average_age_days,
                entry.surviving_salience * 100.0
            );
        }
    }
    if !report.capture.is_empty() {
        println!("  captured");
        for entry in &report.capture {
            println!(
                "    {:<16} {:<16} {}",
                entry.source_kind, entry.memory_type, entry.count
            );
        }
    }
    if report.healthy {
        println!("  healthy     no problems found");
    } else {
        println!("  problems");
        for issue in &report.issues {
            println!("    - {issue}");
        }
    }
    Ok(())
}

/// Write a checksummed backup of a scope.
async fn backup(memory: &MemoryService, config: &Config, args: MemoryBackupArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let document = phoenix_memory::backup::export(memory, &scope).await?;
    let payload = serde_json::to_string_pretty(&document)?;
    if args.path == "-" {
        println!("{payload}");
        return Ok(());
    }
    std::fs::write(&args.path, payload).with_context(|| format!("cannot write `{}`", args.path))?;
    println!(
        "backed up {} records, {} preferences, {} summaries and {} edges from scope {scope} to {}",
        document.records.len(),
        document.preferences.len(),
        document.summaries.len(),
        document.relations.len(),
        args.path
    );
    Ok(())
}

/// Restore a scope from a checksummed backup.
async fn restore(memory: &MemoryService, config: &Config, args: MemoryRestoreArgs) -> Result<()> {
    let raw = if args.path == "-" {
        let mut buffer = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)?;
        buffer
    } else {
        std::fs::read_to_string(&args.path)
            .with_context(|| format!("cannot read `{}`", args.path))?
    };
    let document = phoenix_memory::backup::parse_backup(&raw)?;
    let report = phoenix_memory::backup::import(memory, &document).await?;
    let _ = config;
    println!(
        "restored {} records, {} preferences, {} summaries and {} edges ({} skipped)",
        report.records, report.preferences, report.summaries, report.relations, report.skipped
    );
    Ok(())
}

/// Measure the retrieval quality, latency and storage cost of the memory store.
async fn benchmark(memory: &MemoryService, args: MemoryBenchmarkArgs) -> Result<()> {
    let options = phoenix_memory::BenchmarkOptions {
        records: args.records,
        topics: args.topics,
        queries: args.queries,
        top_k: args.top_k,
        scope: "benchmark".to_string(),
        cleanup: args.cleanup,
    };
    let report = phoenix_memory::run_benchmark(memory, &options).await?;
    println!(
        "retrieval benchmark: {} records, {} queries",
        report.records, report.queries
    );
    println!("  recall@{:<3} {:.3}", options.top_k, report.recall_at_k);
    println!("  precision@1 {:.3}", report.precision_at_1);
    println!("  mrr         {:.3}", report.mrr);
    println!("  ndcg@{:<3} {:.3}", options.top_k, report.ndcg_at_k);
    println!(
        "  latency     p50 {:.1} ms, p95 {:.1} ms (write p50 {:.1} ms)",
        report.latency_p50_ms, report.latency_p95_ms, report.write_latency_p50_ms
    );
    println!(
        "  storage     {} bytes, {:.0} bytes per record, {} embedded",
        report.corpus_bytes, report.bytes_per_record, report.embedded
    );
    println!(
        "  empty       {} recalls found nothing",
        report.empty_recalls
    );
    if args.verbose {
        for case in report.cases.iter().filter(|case| !case.hit).take(20) {
            println!("  miss: {} ({} ms)", case.query, case.latency_ms);
        }
    }
    Ok(())
}

/// Record that a memory was used.
async fn reinforce(memory: &MemoryService, args: MemoryIdArgs) -> Result<()> {
    if !memory.reinforce(&args.id).await? {
        bail!("memory `{}` was not found", args.id);
    }
    println!("reinforced memory {}", args.id);
    Ok(())
}

/// Record the outcome of following a procedure.
async fn outcome(memory: &MemoryService, args: MemoryOutcomeArgs) -> Result<()> {
    if !memory
        .record_procedure_outcome(&args.id, args.success)
        .await?
    {
        bail!("memory `{}` was not found", args.id);
    }
    println!(
        "recorded a {} outcome for {}",
        if args.success { "successful" } else { "failed" },
        args.id
    );
    Ok(())
}

/// Compress a thread's turns into a summary memory.
async fn summarize(
    memory: &MemoryService,
    config: &Config,
    args: MemorySummarizeArgs,
) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let thread_id: phoenix_core::ThreadId = args.thread_id.parse()?;
    // Transcript storage belongs to the main application repository, not the memory
    // repository contract. Until thread/message SurrealDB parity is complete, resolve
    // the transcript through the existing application store explicitly.
    let (application_store, _) = crate::exec::open_store(config, false)?;
    let messages = application_store
        .list_messages(thread_id, args.turns.clamp(1, 500))
        .await?;
    let turns: Vec<phoenix_memory::Turn> = messages
        .iter()
        .map(|message| phoenix_memory::Turn {
            role: message.role.clone(),
            text: message.parts.clone(),
            message_id: Some(message.id.clone()),
        })
        .collect();
    if turns.is_empty() {
        bail!("thread {} has no messages to summarize", args.thread_id);
    }
    let summaries = cli_summary_service(memory, config)?;
    let summary = summaries
        .summarize(&scope, Some(&args.thread_id), &turns)
        .await?;
    println!(
        "summarized {} turns of thread {} into memory {}",
        summary.message_count, args.thread_id, summary.id
    );
    Ok(())
}

/// Show how much of each memory's salience has faded.
async fn decay(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let filter = phoenix_storage::MemoryRecordFilter {
        scope: Some(scope.clone()),
        state: Some(phoenix_memory::MemoryState::Active.as_str().to_string()),
        ..phoenix_storage::MemoryRecordFilter::default()
    };
    let rows = memory.store().list_memory_records(&filter, 500).await?;
    if rows.is_empty() {
        println!("no memories in scope {scope}");
        return Ok(());
    }
    for row in rows {
        let item = phoenix_memory::row_to_item(row);
        let factor =
            phoenix_memory::decay_factor(&item, phoenix_memory::daily_decay_rate(item.memory_type));
        println!(
            "{} [{}] salience {:.2} -> {:.2} ({:.0}% kept)",
            item.id,
            item.memory_type.as_str(),
            item.salience,
            phoenix_memory::decayed_salience(&item),
            factor * 100.0
        );
    }
    Ok(())
}

/// List the live records of a scope.
async fn list(memory: &MemoryService, config: &Config, args: MemoryListArgs) -> Result<()> {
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
    let hits = retriever
        .retrieve(&args.query, Some(&scope), &options)
        .await?;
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
    println!(
        "{:<16} {:>8} {:>10} {:>10} {:>8}  {}",
        "TYPE", "RETENTION", "CONFIDENCE", "SALIENCE", "TIER", "NOTES"
    );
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
async fn overview(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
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
async fn conflicts(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let conflicts = memory
        .store()
        .list_memory_conflicts(&scope, Some("open"), 100)
        .await?;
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
async fn consolidate(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
    let scope = scope_of(config, &args.scope);
    let consolidation = cli_consolidation_service(memory, config)?;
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
async fn export(memory: &MemoryService, config: &Config, args: MemoryScopeArgs) -> Result<()> {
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
async fn import(memory: &MemoryService, config: &Config, args: MemoryImportArgs) -> Result<()> {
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
