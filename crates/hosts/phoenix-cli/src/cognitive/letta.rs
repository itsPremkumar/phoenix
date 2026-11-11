//! The `phoenix letta` command.
//!
//! The command is the operator's window into the stateful-agent layer: the memory
//! blocks, the memory filesystem and its history, the subagents, the custom
//! commands, the transcript search, the dreaming pass and the mod registry.
//!
//! Every command here works on the layer's own store, which is the SurrealDB
//! datastore the configuration names. The layer is off by default, and a command
//! that is run while it is off says so rather than pretending the store is empty.

use anyhow::{bail, Context, Result};
use phoenix_config::Config;

use phoenix_memory::letta::{Actor, DreamTrigger, LettaService, ProposalState, SearchMode, SearchQuery};

use crate::cli::{LettaArgs, LettaDecideArgs, LettaExpandArgs, LettaSearchArgs, LettaSubcommand};

/// The owner the command line acts as.
///
/// The command line is the operator's own surface, so it acts as one owner, and it
/// says which one.
const LOCAL_OWNER: &str = "local";

/// Run the command.
pub async fn run(args: LettaArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let Some(service) = phoenix_memory::letta::service_from_config(&config).await? else {
        bail!(
            "the stateful-agent layer is not enabled; set `[letta] enabled = true` in the configuration"
        );
    };
    let scope_of =
        |scope: &Option<String>| scope.clone().unwrap_or_else(|| "workspace".to_string());

    match args.command {
        LettaSubcommand::Status => {
            let status = service.status().await;
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        LettaSubcommand::Blocks(args) => {
            let scope = scope_of(&args.scope);
            let blocks = service.blocks().list(LOCAL_OWNER, &scope).await?;
            if blocks.is_empty() {
                println!("no memory blocks in scope {scope}");
                return Ok(());
            }
            for block in blocks {
                println!(
                    "{}{}  version {}  {} characters",
                    block.label,
                    if block.read_only { " (read-only)" } else { "" },
                    block.version,
                    phoenix_memory::letta::blocks::character_count(&block.value)
                );
                if !block.description.is_empty() {
                    println!("    {}", block.description);
                }
            }
        }
        LettaSubcommand::Block(args) => {
            let scope = scope_of(&args.scope);
            let Some(block) = service
                .blocks()
                .get(LOCAL_OWNER, &scope, &args.label)
                .await?
            else {
                bail!("no memory block named `{}`", args.label);
            };
            println!("{}", serde_json::to_string_pretty(&block)?);
        }
        LettaSubcommand::Set(args) => {
            let scope = scope_of(&args.scope);
            let edit = service
                .blocks()
                .edit(
                    LOCAL_OWNER,
                    &scope,
                    &args.label,
                    &args.value,
                    Actor::Operator,
                    Some("set from the command line"),
                    None,
                )
                .await?;
            println!(
                "wrote {} ({} characters, version {})",
                args.label, edit.characters, edit.block.version
            );
        }
        LettaSubcommand::Revisions(args) => {
            let scope = scope_of(&args.scope);
            let revisions = service
                .blocks()
                .revisions(LOCAL_OWNER, &scope, &args.label, 50)
                .await?;
            if revisions.is_empty() {
                println!("no revisions of `{}`", args.label);
                return Ok(());
            }
            for revision in revisions {
                println!(
                    "v{}  {}  {} characters  {}",
                    revision.version,
                    revision.author,
                    phoenix_memory::letta::blocks::character_count(&revision.value),
                    revision.created_at
                );
            }
        }
        LettaSubcommand::Memfs(args) => {
            let scope = scope_of(&args.scope);
            let files = service.memfs().read_tree(LOCAL_OWNER, &scope).await?;
            if files.is_empty() {
                println!("the memory filesystem is empty; run `phoenix letta sync`");
                return Ok(());
            }
            for file in &files {
                println!("{}  {} characters", file.path, file.characters());
            }
        }
        LettaSubcommand::Sync(args) => {
            let scope = scope_of(&args.scope);
            let blocks = service.blocks().list(LOCAL_OWNER, &scope).await?;
            let revision = phoenix_memory::letta::git::head(service.memory_root()).unwrap_or_default();
            let files = service
                .memfs()
                .sync(
                    LOCAL_OWNER,
                    &scope,
                    &blocks,
                    service.layout(),
                    &revision,
                    "Project the memory blocks into the filesystem",
                    LOCAL_OWNER,
                )
                .await?;
            println!("wrote {} files to the memory filesystem", files.len());
        }
        LettaSubcommand::Commits(args) => {
            let scope = scope_of(&args.scope);
            let commits = service.memfs().commits(LOCAL_OWNER, &scope, 50).await?;
            if commits.is_empty() {
                println!("the memory repository has no commits");
                return Ok(());
            }
            for commit in commits {
                println!(
                    "{}  {}  {}  {}",
                    &commit.revision[..commit.revision.len().min(8)],
                    commit.author,
                    commit.message,
                    commit.created_at
                );
            }
        }
        LettaSubcommand::Subagents => {
            let catalogue = phoenix_memory::letta::discover_subagents(
                Some(std::path::Path::new(".")),
                user_home().as_deref(),
            );
            for definition in catalogue.definitions.values() {
                println!(
                    "{:<20} {:<9} {}",
                    definition.name,
                    definition.source.as_str(),
                    definition.description
                );
            }
            for error in &catalogue.errors {
                eprintln!("warning: {error}");
            }
        }
        LettaSubcommand::Commands => {
            let catalogue = phoenix_memory::letta::commands::discover(
                Some(std::path::Path::new(".")),
                user_home().as_deref(),
            );
            if catalogue.commands.is_empty() {
                println!("no custom commands; look in .commands/ and ~/.phoenix/commands/");
            }
            for command in catalogue.commands.values() {
                println!(
                    "/{:<20} {:<9} {}",
                    command.name,
                    command.scope.as_str(),
                    command.description.clone().unwrap_or_default()
                );
            }
            for error in &catalogue.errors {
                eprintln!("warning: {error}");
            }
        }
        LettaSubcommand::Expand(args) => {
            expand(&service, args).await?;
        }
        LettaSubcommand::Search(args) => {
            search(&service, args).await?;
        }
        LettaSubcommand::Dream(args) => {
            let scope = scope_of(&args.scope);
            let run = service
                .dreaming()
                .start(LOCAL_OWNER, &scope, DreamTrigger::Manual)
                .await?;
            println!("started dream run {}", run.run_id);
        }
        LettaSubcommand::Proposals(args) => {
            let scope = scope_of(&args.scope);
            let proposals = service
                .dreaming()
                .proposals(LOCAL_OWNER, &scope, Some(ProposalState::Proposed), 50)
                .await?;
            if proposals.is_empty() {
                println!("no memory proposals are waiting");
                return Ok(());
            }
            for proposal in proposals {
                println!(
                    "{}  {}  {}  {}",
                    proposal.proposal_id, proposal.kind, proposal.label, proposal.reason
                );
            }
        }
        LettaSubcommand::Decide(args) => {
            decide(&service, args).await?;
        }
        LettaSubcommand::Mods => {
            let registry = phoenix_memory::letta::mods::discover(
                Some(std::path::Path::new(".")),
                user_home().as_deref(),
            );
            if registry.mods.is_empty() {
                println!("no mods; look in .phoenix/mods/ and ~/.phoenix/mods/");
            }
            for installed in registry.mods.values() {
                println!(
                    "{:<20} {:<8} {}  [{}]",
                    installed.mod_id,
                    installed.version,
                    installed.description,
                    installed.capabilities.join(", ")
                );
            }
            for error in &registry.errors {
                eprintln!("warning: {error}");
            }
        }
    }
    Ok(())
}

/// Expand a custom command and print the prompt it produces.
async fn expand(service: &LettaService, args: LettaExpandArgs) -> Result<()> {
    let _ = service;
    let catalogue =
        phoenix_memory::letta::commands::discover(Some(std::path::Path::new(".")), user_home().as_deref());
    let Some(command) = catalogue.get(&args.name) else {
        bail!("no custom command named `{}`", args.name);
    };
    let expansion = phoenix_memory::letta::commands::expand(
        &command.body,
        &args.arguments,
        &phoenix_memory::letta::RefusingShellRunner,
        &phoenix_memory::letta::RefusingFileReader,
    )
    .context("the command could not be expanded")?;
    for substitution in &expansion.substitutions {
        eprintln!(
            "substituted {} from {}",
            match substitution.kind {
                phoenix_memory::letta::SubstitutionKind::Argument => "an argument",
                phoenix_memory::letta::SubstitutionKind::Shell => "the shell",
                phoenix_memory::letta::SubstitutionKind::File => "a file",
            },
            substitution.source
        );
    }
    println!("{}", expansion.prompt);
    Ok(())
}

/// Search the transcript.
async fn search(service: &LettaService, args: LettaSearchArgs) -> Result<()> {
    let mode = SearchMode::parse(&args.mode)
        .ok_or_else(|| anyhow::anyhow!("`{}` is not a search mode", args.mode))?;
    let scope = args
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let query = SearchQuery {
        text: args.query.clone(),
        owner_id: LOCAL_OWNER.to_string(),
        scope,
        vector: None,
        limit: args.limit.clamp(1, 100),
        candidate_pool: args.limit.saturating_mul(4).max(64),
        mode,
    };
    let outcome = service.search().search(&query).await?;
    if outcome.hits.is_empty() {
        println!("nothing matched");
        return Ok(());
    }
    for hit in outcome.hits {
        println!("--- {} {} {}", hit.role, hit.thread_id, hit.created_at);
        println!("{}", hit.content);
    }
    Ok(())
}

/// Decide a memory proposal.
async fn decide(service: &LettaService, args: LettaDecideArgs) -> Result<()> {
    let scope = args
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let decision = match args.decision.as_str() {
        "applied" | "apply" => ProposalState::Applied,
        "rejected" | "reject" => ProposalState::Rejected,
        other => bail!("`{other}` is not a decision; use `applied` or `rejected`"),
    };
    service
        .dreaming()
        .decide(LOCAL_OWNER, &scope, &args.id, decision)
        .await?;
    println!("proposal {} is now {}", args.id, decision.as_str());
    Ok(())
}

/// The user's home directory, when there is one.
fn user_home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
}
