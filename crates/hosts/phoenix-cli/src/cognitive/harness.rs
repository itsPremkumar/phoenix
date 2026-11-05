//! `phoenix harness` -- run the recursive agent harnessing loop.
//!
//! The commands work directly against the local database and the configured models, so a
//! harnessing run shares the server's configuration, its provider credentials and its
//! database without needing a running server.
//!
//! A run needs three things: a **task file** (the work), a **base harness** (the tree the
//! run starts from) and a **model**. The loop itself is the method: propose, probe, compose,
//! select, reflect.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_harness::benchmark::{FileTaskAdapter, FileTaskSet, FragmentRubric};
use phoenix_harness::proposer::{ClaudeCliProposer, OpenCodeProposer, PhoenixProposer, Proposer};
use phoenix_harness::spec::BenchPrompts;
use phoenix_harness::substrate::{CodexSubstrate, OpenCodeSubstrate, PhoenixSubstrate};
use phoenix_harness::{
    BenchmarkAdapter, HarnessRunSettings, HarnessService, Substrate, SurfaceSpec,
};

/// The configuration the CLI uses.
///
/// A **missing** configuration file is fine -- the defaults are used. A **broken** one is
/// reported, not silently defaulted: a harnessing run spends real money, and a typo in
/// `phoenix.toml` that quietly fell back to the defaults would run against the wrong base
/// harness, in the wrong directory, with the wrong model.
fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(phoenix_config::ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(anyhow::anyhow!(
            "the configuration could not be loaded: {error}. Fix phoenix.toml, or point \
             PHOENIX_CONFIG at the file to use."
        )),
    }
}

/// The harness settings, with the command-line overrides applied.
fn resolve_settings(config: &Config, overrides: &Overrides) -> HarnessRunSettings {
    let harness = &config.harness;
    HarnessRunSettings {
        k: overrides.k.unwrap_or(harness.k),
        modes: overrides
            .modes
            .clone()
            .unwrap_or_else(|| harness.modes.clone()),
        probes: overrides.probes.unwrap_or(1).max(1),
        max_usd: overrides.max_usd,
        seed: overrides.seed.or(harness.seed),
        tag: overrides.tag.clone().unwrap_or_else(|| harness.tag.clone()),
        split: harness.split.clone(),
        only_domains: harness.only_domains.clone(),
        only_tasks: overrides
            .only_tasks
            .clone()
            .unwrap_or_else(|| harness.only_tasks.clone()),
        max_tasks: overrides.max_tasks.or(harness.max_tasks),
        runs_root: overrides
            .runs
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&harness.runs_dir)),
        library_root: overrides
            .library
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&harness.library_dir)),
    }
}

/// The command-line overrides.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// The width or the depth of the recursion.
    pub k: Option<usize>,
    /// The recursion modes.
    pub modes: Option<Vec<String>>,
    /// How many replicates each candidate and final is rolled.
    pub probes: Option<usize>,
    /// The spend ceiling of one task, in dollars.
    pub max_usd: Option<f64>,
    /// The seed.
    pub seed: Option<i64>,
    /// The tag.
    pub tag: Option<String>,
    /// The only tasks.
    pub only_tasks: Option<Vec<String>>,
    /// The largest number of tasks per domain.
    pub max_tasks: Option<usize>,
    /// Where the runs are written.
    pub runs: Option<String>,
    /// Where the libraries are written.
    pub library: Option<String>,
    /// The task file.
    pub tasks: Option<String>,
    /// The base harness directory.
    pub base: Option<String>,
    /// The rubric file.
    pub rubric: Option<String>,
    /// The model that proposes the edits.
    pub model: Option<String>,
    /// The model that picks the final output and reflects, when it differs from the
    /// proposer's.
    pub selector_model: Option<String>,
    /// The solver substrate: `phoenix`, `oc` (OpenCode) or `cx` (Codex).
    pub substrate: Option<String>,
    /// The improving-session channel: `phoenix`, `claude_cli` or `opencode`.
    pub channel: Option<String>,
    /// A benchmark to run instead of the task file: `jb`, `lab` or `wb`.
    pub benchmark: Option<String>,
    /// The WorkBuddy subset: `office`, `web` or `code`.
    pub subset: Option<String>,
    /// Where the dataset repositories live.
    pub dataset_root: Option<String>,
}

/// The paths the run needs.
struct Paths {
    tasks: PathBuf,
    base: PathBuf,
}

fn paths(config: &Config, overrides: &Overrides) -> Result<Paths> {
    let tasks = match &overrides.tasks {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(&config.harness.tasks_file),
    };
    let base = match &overrides.base {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(&config.harness.base_harness_dir),
    };
    Ok(Paths { tasks, base })
}

/// The service the commands drive.
async fn service(
    config: &Config,
    overrides: &Overrides,
) -> Result<(HarnessService, std::path::PathBuf)> {
    let settings = resolve_settings(config, overrides);
    settings
        .validate()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let paths = paths(config, overrides)?;

    if overrides.benchmark.is_none() && !paths.tasks.is_file() {
        bail!(
            "there is no task file at {}; write one with a list of tasks, pass --tasks, or pass \
             --benchmark with the dataset root",
            paths.tasks.display()
        );
    }
    if !paths.base.is_dir() {
        bail!(
            "there is no base harness directory at {}; create it with at least a systemprompt.md, \
             or pass --base",
            paths.base.display()
        );
    }

    let tasks = match &overrides.benchmark {
        Some(benchmark) => {
            let root = overrides
                .dataset_root
                .clone()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("vendor/datasets"));
            let roots = phoenix_harness::benchmarks::DatasetRoots {
                jobbench: root.join("job-bench-eval").join("dataset").join("main"),
                lab: root.join("harvey-labs").join("tasks"),
                workbuddy: root.join("workbuddy-bench"),
            };
            phoenix_harness::benchmarks::to_task_set(benchmark, overrides.subset.as_deref(), &roots)
                .map_err(|error| anyhow::anyhow!("{error}"))?
        }
        None => {
            if !paths.tasks.is_file() {
                bail!(
                    "there is no task file at {}; write one with a list of tasks, pass --tasks, or \
                     pass --benchmark with the dataset root",
                    paths.tasks.display()
                );
            }
            FileTaskSet::load(&paths.tasks).with_context(|| {
                format!("could not read the task file {}", paths.tasks.display())
            })?
        }
    };
    if tasks.tasks.is_empty() {
        bail!("there are no tasks to run");
    }
    let rubric = match &overrides.rubric {
        Some(path) => Some(
            FragmentRubric::load(Path::new(path))
                .with_context(|| format!("could not read the rubric {path}"))?,
        ),
        None => None,
    };

    let (store, _) = crate::exec::open_store(config, false).await?;
    let store = Arc::new(store);
    let models = phoenix_models::build_router(config, None, None)
        .map_err(|error| anyhow::anyhow!("could not build the provider router: {error}"))?;
    let workspace = settings.runs_root.join("workspace");
    std::fs::create_dir_all(&workspace)?;

    // The solver substrate. Phoenix is the default; OpenCode and Codex are the frameworks
    // the published method was defined against.
    let substrate_name = overrides
        .substrate
        .clone()
        .unwrap_or_else(|| config.harness.substrate.clone());
    let substrate: Arc<dyn Substrate> = match substrate_name.as_str() {
        "phoenix" => Arc::new(PhoenixSubstrate::new(
            config.clone(),
            store.clone(),
            models.clone(),
            workspace,
        )),
        "oc" | "opencode" => {
            let mut substrate = OpenCodeSubstrate::new(
                PathBuf::from(&config.harness.opencode_dir),
                PathBuf::from(&config.harness.bun_path),
                workspace,
            );
            if let Some(model) = &overrides.model {
                substrate = substrate.with_model(model.clone());
            }
            Arc::new(substrate)
        }
        "cx" | "codex" => {
            let mut substrate = CodexSubstrate::new(
                PathBuf::from(&config.harness.codex_path),
                PathBuf::from(&config.harness.codex_home),
                workspace,
            );
            if let Some(model) = &overrides.model {
                substrate = substrate.with_model(model.clone());
            }
            Arc::new(substrate)
        }
        other => {
            bail!("unknown substrate {other:?}; expected phoenix | oc (OpenCode) | cx (Codex)")
        }
    };
    substrate
        .preflight()
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;

    let prompts = BenchPrompts {
        work: "The work the task describes.".to_string(),
        domain_word: "domain".to_string(),
        deliverable_word: "deliverable".to_string(),
        ..Default::default()
    };
    let adapter = FileTaskAdapter::new(
        &substrate_name,
        tasks,
        paths.base.clone(),
        substrate,
        prompts,
        rubric,
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?
    .with_rollout_timeout(config.harness.rollout_timeout_secs.max(1));
    // A model-backed judge grades the criteria a task file carries when the benchmark ships
    // no judge of its own. Without a judge model, only the deterministic rubric runs.
    let adapter: Arc<dyn BenchmarkAdapter> = if config.harness.judge_model.is_empty() {
        Arc::new(adapter)
    } else {
        let judge = phoenix_harness::ModelRubricJudge::new(
            phoenix_models::build_router(config, None, None)
                .map_err(|error| anyhow::anyhow!("could not build the provider router: {error}"))?,
            Some(config.harness.judge_model.clone()),
        );
        Arc::new(adapter.with_judge(Arc::new(judge)))
    };

    // The improving-session channel. Phoenix drives the same model router the agent
    // runtime uses; the other two are the upstream's channels.
    let audit_dir = settings.runs_root.join("audit");
    let selector_audit_dir = audit_dir.join("selector");
    std::fs::create_dir_all(&audit_dir)?;
    let channel = overrides
        .channel
        .clone()
        .unwrap_or_else(|| config.harness.channel.clone());
    let proposer: Arc<dyn Proposer> = match channel.as_str() {
        "phoenix" => {
            let mut proposer = PhoenixProposer::new(
                models,
                overrides.model.clone(),
                settings.runs_root.join("sessions"),
                Some(audit_dir),
            )
            .with_max_steps(config.harness.max_steps)
            .with_timeout_secs(config.harness.session_timeout_secs)
            .with_system_prompt(surface_system_prompt(adapter.substrate().surface()));
            if let Some(model) = &overrides.model {
                proposer = proposer.with_model(model.clone());
            }
            Arc::new(proposer)
        }
        "claude_cli" => {
            let mut proposer =
                ClaudeCliProposer::new(PathBuf::from(&config.harness.claude_path), Some(audit_dir));
            if let Some(model) = &overrides.model {
                proposer = proposer.with_model(model.clone());
            }
            Arc::new(proposer)
        }
        "opencode" => {
            let model = overrides
                .model
                .clone()
                .or_else(|| config.default_model.clone())
                .unwrap_or_default();
            if model.is_empty() {
                bail!("the opencode channel needs a model: set `default_model` or pass --model");
            }
            Arc::new(OpenCodeProposer::new(
                PathBuf::from(&config.harness.opencode_dir),
                PathBuf::from(&config.harness.bun_path),
                model,
                Some(audit_dir),
            ))
        }
        other => bail!("unknown channel {other:?}; expected phoenix | claude_cli | opencode"),
    };

    // The selector is a second channel when the deployment names a separate model for the
    // blind chooser; otherwise the proposer serves both roles, which is the cheaper default.
    let selector: Option<Arc<dyn Proposer>> = {
        let selector_model = overrides
            .selector_model
            .clone()
            .filter(|model| !model.is_empty())
            .or_else(|| {
                if config.harness.selector_model.is_empty() {
                    None
                } else {
                    Some(config.harness.selector_model.clone())
                }
            });
        match (channel.as_str(), selector_model) {
            (_, None) => None,
            ("phoenix", Some(model)) => Some(Arc::new(
                PhoenixProposer::new(
                    phoenix_models::build_router(config, None, None).map_err(|error| {
                        anyhow::anyhow!("could not build the provider router: {error}")
                    })?,
                    Some(model),
                    settings.runs_root.join("sessions"),
                    Some(selector_audit_dir),
                )
                .with_max_steps(config.harness.max_steps)
                .with_timeout_secs(config.harness.session_timeout_secs),
            )),
            ("claude_cli", Some(model)) => Some(Arc::new(
                ClaudeCliProposer::new(
                    PathBuf::from(&config.harness.claude_path),
                    Some(selector_audit_dir),
                )
                .with_model(model),
            )),
            ("opencode", Some(model)) => Some(Arc::new(OpenCodeProposer::new(
                PathBuf::from(&config.harness.opencode_dir),
                PathBuf::from(&config.harness.bun_path),
                model,
                Some(selector_audit_dir),
            ))),
            (other, Some(_)) => {
                bail!("unknown channel {other:?}; expected phoenix | claude_cli | opencode")
            }
        }
    };

    let mut service = HarnessService::new(adapter, proposer, settings).with_store(store);
    if let Some(selector) = selector {
        service = service.with_selector(selector);
    }
    Ok((service, paths.base))
}

/// The system prompt an improving session runs under.
fn surface_system_prompt(surface: &SurfaceSpec) -> String {
    format!(
        "You edit an autonomous agent's harness.\n\nThe editable surface is:\n\n{}\n\nOpen the \
         files in `context/harness/`, change them in place with your normal tools, and reply \
         with one `<notes>` block naming the moment in a trajectory that motivated each change. \
         Your edits on disk are the proposal.",
        phoenix_harness::prompts::surface_prompt(surface)
    )
}

/// Check the run before any money is spent.
///
/// The check is exactly the set of things that would otherwise fail *after* a model call:
/// the task file, the base harness, the model access and the substrate's own readiness.
/// It never exercises the model.
pub async fn check(overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let settings = resolve_settings(&config, &overrides);
    let paths = paths(&config, &overrides)?;
    let mut errors: Vec<String> = Vec::new();

    if !paths.tasks.is_file() {
        errors.push(format!(
            "there is no task file at {}; write one with a list of tasks, or pass --tasks",
            paths.tasks.display()
        ));
    }
    if !paths.base.is_dir() {
        errors.push(format!(
            "there is no base harness directory at {}; create it with at least a systemprompt.md, \
             or pass --base",
            paths.base.display()
        ));
    }

    let mut report = serde_json::Map::new();
    report.insert(
        "tasks_file".to_string(),
        serde_json::Value::String(paths.tasks.display().to_string()),
    );
    report.insert(
        "base_harness_dir".to_string(),
        serde_json::Value::String(paths.base.display().to_string()),
    );
    report.insert("k".to_string(), serde_json::Value::from(settings.k));
    report.insert(
        "modes".to_string(),
        serde_json::Value::from(settings.modes.clone()),
    );

    if let Ok(tasks) = FileTaskSet::load(&paths.tasks) {
        report.insert(
            "n_tasks".to_string(),
            serde_json::Value::from(tasks.tasks.len()),
        );
        let mut domains: std::collections::BTreeSet<String> = Default::default();
        for task in &tasks.tasks {
            domains.insert(task.domain.clone());
        }
        report.insert(
            "domains".to_string(),
            serde_json::Value::from(domains.into_iter().collect::<Vec<_>>()),
        );
        if tasks.tasks.is_empty() {
            errors.push("the task file holds no tasks".to_string());
        }
    }

    if paths.base.is_dir() {
        let surface = phoenix_harness::phoenix_surface();
        let tree = phoenix_harness::tree::read_tree(&surface, &paths.base, None);
        if tree.is_empty() {
            errors.push(format!(
                "the harness at {} carries nothing on the editable surface; it needs at least a \
                 systemprompt.md",
                paths.base.display()
            ));
        } else {
            match phoenix_harness::tree::validate(&surface, &tree, true, None, &[]) {
                Ok(census) => {
                    report.insert(
                        "harness".to_string(),
                        serde_json::json!({
                            "always_on_chars": census.always_on_chars,
                            "files": census.n_files,
                            "skills": census.skills,
                            "sub_agents": census.sub_agents,
                            "scripts": census.scripts,
                            "hooks": census.hooks,
                        }),
                    );
                }
                Err(error) => errors.push(format!("the base harness is not valid: {error}")),
            }
        }
    }

    // The model access is checked without calling it.
    match phoenix_models::build_router(&config, None, None) {
        Ok(router) => {
            if router.default_model().is_none() {
                errors.push(
                    "no default model is configured; set `default_model` in phoenix.toml"
                        .to_string(),
                );
            } else {
                report.insert(
                    "default_model".to_string(),
                    serde_json::Value::String(
                        router.default_model().unwrap_or_default().to_string(),
                    ),
                );
            }
        }
        Err(error) => errors.push(format!("could not build the provider router: {error}")),
    }

    // The substrate runtime is checked without running it.
    let substrate_name = overrides
        .substrate
        .clone()
        .unwrap_or_else(|| config.harness.substrate.clone());
    report.insert(
        "substrate".to_string(),
        serde_json::Value::String(substrate_name.clone()),
    );
    let workspace = settings.runs_root.join("workspace");
    let _ = std::fs::create_dir_all(&workspace);
    let substrate: Arc<dyn Substrate> = match substrate_name.as_str() {
        "phoenix" => Arc::new(PhoenixSubstrate::new(
            config.clone(),
            Arc::new(
                crate::exec::open_store(&config, false)
                    .await
                    .map_err(|error| anyhow::anyhow!("{error}"))?
                    .0,
            ),
            phoenix_models::build_router(&config, None, None)
                .map_err(|error| anyhow::anyhow!("{error}"))?,
            workspace,
        )),
        "oc" | "opencode" => Arc::new(OpenCodeSubstrate::new(
            PathBuf::from(&config.harness.opencode_dir),
            PathBuf::from(&config.harness.bun_path),
            workspace,
        )),
        "cx" | "codex" => Arc::new(CodexSubstrate::new(
            PathBuf::from(&config.harness.codex_path),
            PathBuf::from(&config.harness.codex_home),
            workspace,
        )),
        other => {
            errors.push(format!(
                "unknown substrate {other:?}; expected phoenix | oc (OpenCode) | cx (Codex)"
            ));
            Arc::new(OpenCodeSubstrate::new(
                PathBuf::from(&config.harness.opencode_dir),
                PathBuf::from(&config.harness.bun_path),
                workspace,
            ))
        }
    };
    if let Err(error) = substrate.preflight().await {
        errors.push(format!(
            "the {substrate_name} substrate is not ready: {error}"
        ));
    }

    // The improving channel is reported, and its runtime is checked when it is not Phoenix.
    let channel = overrides
        .channel
        .clone()
        .unwrap_or_else(|| config.harness.channel.clone());
    report.insert(
        "channel".to_string(),
        serde_json::Value::String(channel.clone()),
    );
    match channel.as_str() {
        "phoenix" => {}
        "claude_cli" => {
            let path = PathBuf::from(&config.harness.claude_path);
            if !path.is_file() {
                errors.push(format!(
                    "the claude CLI is not at {}; install it or point `harness.claude_path` at it",
                    path.display()
                ));
            }
        }
        "opencode" => {
            let entry = PathBuf::from(&config.harness.opencode_dir)
                .join("packages")
                .join("opencode")
                .join("src")
                .join("index.ts");
            if !entry.is_file() {
                errors.push(format!(
                    "the OpenCode checkout is missing at {} (no packages/opencode/src/index.ts)",
                    config.harness.opencode_dir
                ));
            }
            if !PathBuf::from(&config.harness.bun_path).is_file() {
                errors.push(format!(
                    "bun is not at {}; install bun on PATH or point `harness.bun_path` at it",
                    config.harness.bun_path
                ));
            }
        }
        other => errors.push(format!(
            "unknown channel {other:?}; expected phoenix | claude_cli | opencode"
        )),
    }

    if errors.is_empty() {
        report.insert("ready".to_string(), serde_json::Value::Bool(true));
        println!("{}", serde_json::to_string_pretty(&report)?);
        println!(
            "\nReady. The model was not exercised: the first real run is the first model call."
        );
        Ok(())
    } else {
        report.insert("ready".to_string(), serde_json::Value::Bool(false));
        report.insert(
            "errors".to_string(),
            serde_json::Value::from(errors.clone()),
        );
        println!("{}", serde_json::to_string_pretty(&report)?);
        for error in &errors {
            eprintln!("FAIL: {error}");
        }
        eprintln!("Setup incomplete: {} issue(s).", errors.len());
        std::process::exit(1);
    }
}

/// Run one task.
pub async fn run(task: Option<String>, overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let (service, _base) = service(&config, &overrides).await?;
    let task_id = match task {
        Some(task) => task,
        None => {
            let stream = service.task_stream()?;
            let first = stream
                .values()
                .flat_map(|tasks| tasks.iter())
                .next()
                .cloned();
            match first {
                Some(first) => first,
                None => bail!("the task stream is empty; there is nothing to run"),
            }
        }
    };
    let result = service
        .run_task(&task_id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    println!("{}", serde_json::to_string_pretty(&result.to_record())?);
    if result.status != "ok" {
        bail!(
            "the task finished as {:?}: {}",
            result.status,
            result.errors.join("; ")
        );
    }
    Ok(())
}

/// Run the whole task stream.
pub async fn sweep(overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let (service, _base) = service(&config, &overrides).await?;
    let record = service
        .run_sweep()
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    println!("{}", serde_json::to_string_pretty(&record)?);
    Ok(())
}

/// Judge the selections and print the summary.
///
/// `bases` also judges the reference executions every summary records, so the adapted
/// finals can be compared against the harness they started from.
pub async fn report(bases: bool, overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let (service, _base) = service(&config, &overrides).await?;
    let (rows, summaries) = service
        .judge()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    println!(
        "{}",
        phoenix_harness::report::render(&summaries, "Harnessing summary")
    );
    if rows.is_empty() {
        println!("\nNo selection has been recorded yet.");
    }
    if bases {
        let judged = service
            .judge_bases()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let graded = judged.iter().filter(|row| row.graded()).count();
        println!(
            "\nbase rollouts: {} row(s), {} graded (judge failures are not zeros)",
            judged.len(),
            graded
        );
    }
    Ok(())
}

/// Show the library of one domain and mode.
pub async fn library(domain: String, mode: String, overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let settings = resolve_settings(&config, &overrides);
    let library = phoenix_harness::Library::new(
        settings.library_root.join(&mode),
        &domain,
        phoenix_harness::phoenix_surface(),
    );
    let index = library
        .rebuild_index()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let body = std::fs::read_to_string(&index)
        .with_context(|| format!("could not read {}", index.display()))?;
    print!("{body}");
    Ok(())
}

/// Validate a harness tree against the surface.
pub fn validate(overrides: &Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let paths = paths(&config, overrides)?;
    let base = match &overrides.base {
        Some(path) => PathBuf::from(path),
        None => paths.base,
    };
    if !base.is_dir() {
        bail!("there is no harness directory at {}", base.display());
    }
    let surface = phoenix_harness::phoenix_surface();
    let tree = phoenix_harness::tree::read_tree(&surface, &base, None);
    if tree.is_empty() {
        bail!(
            "the harness at {} carries nothing on the editable surface; it needs at least a \
             systemprompt.md",
            base.display()
        );
    }
    match phoenix_harness::tree::validate(&surface, &tree, true, None, &[]) {
        Ok(census) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "path": base.display().to_string(),
                    "always_on_chars": census.always_on_chars,
                    "files": census.n_files,
                    "skills": census.skills,
                    "sub_agents": census.sub_agents,
                    "scripts": census.scripts,
                    "hooks": census.hooks,
                }))?
            );
            Ok(())
        }
        Err(error) => {
            eprintln!("the harness at {} is not valid:", base.display());
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// List the tasks of a benchmark, with their domains.
///
/// The three upstream benchmarks keep their task lists in separate dataset repositories, so
/// the datasets have to be present. The discovery -- how a task id and its domain are
/// derived -- is Phoenix's, and is the part that is worth having.
pub fn tasks(
    benchmark: String,
    subset: Option<String>,
    dataset_root: Option<String>,
    split: String,
    split_file: Option<String>,
) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let root = dataset_root
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("vendor/datasets"));
    let roots = phoenix_harness::benchmarks::DatasetRoots {
        jobbench: root.join("job-bench-eval").join("dataset").join("main"),
        lab: root.join("harvey-labs").join("tasks"),
        workbuddy: root.join("workbuddy-bench"),
    };
    let discovered = phoenix_harness::benchmarks::discover(&benchmark, subset.as_deref(), &roots)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let selected = phoenix_harness::benchmarks::select(
        &discovered,
        &split,
        split_file.as_ref().map(Path::new),
        &benchmark,
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;

    let mut out: Vec<serde_json::Value> = selected
        .iter()
        .map(|task_id| {
            serde_json::json!({
                "task_id": task_id,
                "domain": discovered.get(task_id).cloned().unwrap_or_default(),
            })
        })
        .collect();
    out.sort_by(|left, right| {
        left.get("task_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .cmp(
                right
                    .get("task_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default(),
            )
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "benchmark": benchmark,
            "subset": subset,
            "split": split,
            "n_discovered": discovered.len(),
            "n_selected": out.len(),
            "tasks": out,
        }))?
    );
    Ok(())
}

/// Show the configured settings.
pub fn settings(overrides: &Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let resolved = resolve_settings(&config, overrides);
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "config": config.harness,
            "resolved": resolved,
        }))?
    );
    Ok(())
}

/// Run the whole loop with no model and no network.
///
/// The demo exercises the real wiring -- the task file, the base harness, the evidence tree,
/// the recursion, the blind selection, the reflection and the library -- against a simulated
/// rollout. It costs nothing, and it is the way to check that a task file and a base harness
/// are wired correctly before a real run spends anything.
pub async fn demo(task: Option<String>, overrides: Overrides) -> Result<()> {
    let config = load_config()?;
    let _ = &config;
    let settings = resolve_settings(&config, &overrides);
    settings
        .validate()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let paths = paths(&config, &overrides)?;
    if !paths.tasks.is_file() {
        bail!(
            "there is no task file at {}; write one with a list of tasks, or pass --tasks",
            paths.tasks.display()
        );
    }
    if !paths.base.is_dir() {
        bail!(
            "there is no base harness directory at {}; create it with at least a systemprompt.md, \
             or pass --base",
            paths.base.display()
        );
    }

    let tasks = match &overrides.benchmark {
        Some(benchmark) => {
            let root = overrides
                .dataset_root
                .clone()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("vendor/datasets"));
            let roots = phoenix_harness::benchmarks::DatasetRoots {
                jobbench: root.join("job-bench-eval").join("dataset").join("main"),
                lab: root.join("harvey-labs").join("tasks"),
                workbuddy: root.join("workbuddy-bench"),
            };
            phoenix_harness::benchmarks::to_task_set(benchmark, overrides.subset.as_deref(), &roots)
                .map_err(|error| anyhow::anyhow!("{error}"))?
        }
        None => FileTaskSet::load(&paths.tasks)
            .with_context(|| format!("could not read the task file {}", paths.tasks.display()))?,
    };
    if tasks.tasks.is_empty() {
        bail!("there are no tasks to run");
    }
    let surface = phoenix_harness::phoenix_surface();
    let base_tree = phoenix_harness::tree::read_tree(&surface, &paths.base, None);
    if base_tree.is_empty() {
        bail!(
            "the base harness at {} carries nothing on the editable surface",
            paths.base.display()
        );
    }

    // The demo candidate: the base harness plus one triggered skill.
    let mut improved = base_tree.clone();
    let system = base_tree
        .get("systemprompt.md")
        .cloned()
        .unwrap_or_default();
    improved.insert(
        "systemprompt.md".to_string(),
        format!("{system}\n\nWhen reviewing a document, load the `doc_review` skill."),
    );
    improved.insert(
        "skills/doc_review/SKILL.md".to_string(),
        "---\nname: doc_review\ndescription: Review a document against its source\n---\nRead the \
         source, name every open question it raises, and check that the review covers each \
         one."
            .to_string(),
    );

    let modes = settings.mode_tokens()?;
    let mode = modes.first().copied().unwrap_or("agg");
    let final_labels: Vec<String> = (1..=settings.k)
        .map(|index| {
            if mode == "agg" {
                format!("agg{index}")
            } else {
                format!("c{index}")
            }
        })
        .collect();
    let task_id = match task {
        Some(task) => task,
        None => tasks
            .tasks
            .first()
            .map(|task| task.id.clone())
            .unwrap_or_default(),
    };
    if task_id.is_empty() {
        bail!("the task file is empty; there is nothing to run");
    }
    let choice = phoenix_harness::selection::assign_ids(&final_labels, &task_id, settings.k, mode)
        .iter()
        .find(|(_, label)| **label == final_labels[0])
        .map(|(anon, _)| anon.clone())
        .unwrap_or_else(|| "A".to_string());

    let mut trees = std::collections::BTreeMap::new();
    for prefix in ["inv", "dom", "agg", "c"] {
        trees.insert(prefix.to_string(), improved.clone());
    }
    let mut replies = std::collections::BTreeMap::new();
    replies.insert(
        "select.".to_string(),
        format!(
            "<why>\nThe complete review names every requested section.\n</why>\n\n```choice\n{choice}\n```"
        ),
    );
    replies.insert(
        "experience.".to_string(),
        "<edits>\ncomponent: skills/doc_review/SKILL.md\ncandidates: inv1, dom1\nchange: added a \
         reusable review skill\nobserved: the rollout produced a complete review\nverdict: \
         helped\n</edits>\n\n<experience>\ncue: when a review must cover every requested \
         section\nlesson: ship a skill for the review and name it in the always-on text\nevidence: \
         the rollout produced a complete review where the base produced a partial one\nconfidence: \
         high: the contrast is in every run\n</experience>"
            .to_string(),
    );
    let proposer: Arc<dyn Proposer> = Arc::new(phoenix_harness::proposer::OfflineProposer {
        trees,
        replies,
        default_reply: "<notes>\nkept -> skills/doc_review/SKILL.md -> the rollout covered every \
                        section\n</notes>"
            .to_string(),
    });

    let workspace = settings.runs_root.join("demo");
    std::fs::create_dir_all(&workspace)?;
    let substrate = Arc::new(phoenix_harness::benchmark::DemoSubstrate::new(workspace));
    let prompts = BenchPrompts {
        work: "The work the task describes.".to_string(),
        domain_word: "domain".to_string(),
        deliverable_word: "deliverable".to_string(),
        ..Default::default()
    };
    let adapter = Arc::new(
        FileTaskAdapter::new("demo", tasks, paths.base.clone(), substrate, prompts, None)
            .map_err(|error| anyhow::anyhow!("{error}"))?,
    );
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let service = HarnessService::new(adapter, proposer, settings).with_store(Arc::new(store));
    let result = service
        .run_task(&task_id)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    println!("{}", serde_json::to_string_pretty(&result.to_record())?);
    println!(
        "\nThis was a simulation: no model was called and nothing was spent. The real run is \
         `phoenix harness run --task {}`.",
        result.task_id
    );
    Ok(())
}
