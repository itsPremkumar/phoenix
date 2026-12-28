pub mod codex;
pub mod opencode;
pub mod phoenix;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::Value;

use crate::error::{HarnessError, Result};
use crate::spec::{Install, RunOutcome};
use crate::tree::{self, HarnessTree, SurfaceSpec};

pub use codex::CodexSubstrate;
pub use opencode::OpenCodeSubstrate;
pub use phoenix::PhoenixSubstrate;

pub(crate) async fn run_with_deadline(
    command: &mut tokio::process::Command,
    timeout_s: u64,
    name: &str,
) -> Result<std::process::Output> {
    let child = command
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| HarnessError::Substrate(format!("could not start {name}: {error}")))?;
    let budget = std::time::Duration::from_secs(timeout_s.max(1));
    match tokio::time::timeout(budget, child.wait_with_output()).await {
        Ok(output) => output.map_err(|error| {
            HarnessError::Substrate(format!("{name} failed while running: {error}"))
        }),
        Err(_) => Err(HarnessError::Substrate(format!(
            "{name} exceeded its wall-clock budget of {}s and was stopped",
            timeout_s.max(1)
        ))),
    }
}

/// AL-06: `None` means no cost was reported on the stream, not a measured
/// zero-cost run. Only priced `step-finish` parts contribute to the sum.
pub(crate) fn stream_cost(stdout: &str) -> Option<f64> {
    let mut total = 0.0f64;
    let mut observed = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let part_type = event
            .get("part")
            .and_then(|part| part.get("type"))
            .and_then(Value::as_str)
            .or_else(|| event.get("type").and_then(Value::as_str));
        if matches!(part_type, Some("step-finish") | Some("step_finish")) {
            if let Some(cost) = event
                .get("part")
                .and_then(|part| part.get("cost"))
                .and_then(Value::as_f64)
            {
                total += cost;
                observed = true;
            }
        }
    }
    observed.then(|| (total * 1_000_000.0).round() / 1_000_000.0)
}

/// Replace every character that is not alphanumeric or one of `_`, `.`, `-`
/// with `_`, producing a path-safe segment for a run directory.
pub(crate) fn sanitize(label: &str) -> String {
    label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

const TRUNC_FMT: &str = "…(+{n} chars … render truncation)";

/// Truncate `text` to `limit` characters, appending a truncation marker when
/// anything was dropped. A `limit` of 0 disables truncation.
fn clip(text: &str, limit: usize) -> String {
    let text = text.replace('\u{0}', "");
    if limit == 0 || text.chars().count() <= limit {
        return text;
    }
    let total = text.chars().count();
    let kept: String = text.chars().take(limit).collect();
    format!(
        "{kept}{}",
        TRUNC_FMT.replace("{n}", &total.saturating_sub(limit).to_string())
    )
}

pub(super) fn current_env() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

pub(super) fn build_install(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    staging_root: PathBuf,
    staging_dir: Option<PathBuf>,
    system_prompt: String,
) -> Install {
    let mut skills: BTreeMap<String, String> = BTreeMap::new();
    for name in tree::skill_names(surface, tree) {
        if let Some(body) = tree.get(&format!("{}/{name}/SKILL.md", surface.skill_dir)) {
            skills.insert(name, body.clone());
        }
    }
    let mut subagents: BTreeMap<String, String> = BTreeMap::new();
    for name in tree::subagent_names(surface, tree) {
        if let Some(body) = tree.get(&format!("sub_agents/{name}/AGENT.md")) {
            subagents.insert(name, body.clone());
        }
    }
    let fingerprint = crate::report::harness_fingerprint(&staging_root);
    Install {
        fingerprint,
        staging_dir: staging_dir.unwrap_or(staging_root),
        system_prompt,
        skills,
        subagents,
        hooks: Vec::new(),
        extras: BTreeMap::new(),
    }
}

pub(super) fn prepare_run_workspace(run_dir: &Path, staging_dir: &Path) -> Result<PathBuf> {
    if run_dir.exists() {
        std::fs::remove_dir_all(run_dir)?;
    }
    std::fs::create_dir_all(run_dir)?;
    let workspace = run_dir.join("workspace");
    std::fs::create_dir_all(&workspace)?;
    crate::fs_util::copy_tree(staging_dir, &workspace)?;
    Ok(workspace)
}

pub(super) async fn invoke_cli_stream(
    run_dir: &Path,
    workspace: &Path,
    argv: &[String],
    env: &BTreeMap<String, String>,
    timeout_s: u64,
    cli_label: &str,
    pipe_stdio: bool,
) -> Result<(PathBuf, String)> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| HarnessError::Substrate(format!("{cli_label} argv must not be empty")))?;
    let mut command = tokio::process::Command::new(program);
    command.args(args).current_dir(workspace).envs(env);
    if pipe_stdio {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    let output = run_with_deadline(&mut command, timeout_s, cli_label).await?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let stream_path = run_dir.join("stream.jsonl");
    if let Err(error) = std::fs::write(&stream_path, &stdout) {
        tracing::warn!(path = %stream_path.display(), %error, "failed to write stream log");
    }
    if !output.status.success() && stdout.trim().is_empty() {
        return Err(HarnessError::Substrate(format!(
            "{cli_label} exited with {}: {}",
            output.status,
            stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
        )));
    }
    Ok((stream_path, stdout))
}

pub(super) fn finalize_run_outcome(
    run_dir: PathBuf,
    trajectory: String,
    deliverable: String,
    cost: Option<f64>,
    started: std::time::Instant,
) -> RunOutcome {
    let trajectory_path = run_dir.join("trajectory.md");
    if let Err(error) = std::fs::write(&trajectory_path, &trajectory) {
        tracing::warn!(path = %trajectory_path.display(), %error, "failed to write trajectory");
    }
    let deliverable_path = run_dir.join("deliverable.md");
    if let Err(error) = std::fs::write(&deliverable_path, &deliverable) {
        tracing::warn!(path = %deliverable_path.display(), %error, "failed to write deliverable");
    }
    RunOutcome {
        run_dir,
        deliverable,
        trajectory,
        files: Vec::new(),
        cost_usd: cost.unwrap_or(0.0),
        cost_unknown: cost.is_none(),
        wall_s: started.elapsed().as_secs_f64(),
    }
}

pub(super) fn read_cached_trajectory(
    run_dir: &Path,
    obs_trunc: usize,
    args_trunc: usize,
    render: fn(&Path, usize, usize, usize) -> String,
) -> Result<String> {
    let path = run_dir.join("trajectory.md");
    if path.is_file() {
        return Ok(std::fs::read_to_string(path)?);
    }
    let stream = run_dir.join("stream.jsonl");
    if stream.is_file() {
        return Ok(render(&stream, obs_trunc, 200_000, args_trunc));
    }
    Ok("(no parseable events in trajectory)".to_string())
}

pub(super) fn finalize_rendered_trajectory(lines: &[String], max_chars: usize) -> String {
    let rendered = lines.join("\n").trim().to_string();
    if rendered.is_empty() {
        return "(no parseable events in trajectory)".to_string();
    }
    if rendered.chars().count() > max_chars {
        let total = rendered.chars().count();
        let kept: String = rendered.chars().take(max_chars).collect();
        return format!(
            "{kept}\n{}",
            TRUNC_FMT.replace("{n}", &total.saturating_sub(max_chars).to_string())
        );
    }
    rendered
}
