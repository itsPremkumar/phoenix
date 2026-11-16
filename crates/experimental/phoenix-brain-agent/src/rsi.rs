use crate::shim::config::Config;
use crate::shim::db::repository::FeedbackLedgerRepository;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::Instrument;

const RSI_CYCLE_INTERVAL_SECS: u64 = 3600;

const RSI_BACKOFF_LADDER_SECS: &[u64] = &[RSI_CYCLE_INTERVAL_SECS, 4 * 3600, 12 * 3600, 24 * 3600];

pub(crate) fn rsi_effectively_enabled(config: &Config, headless: bool) -> bool {
    config.agent.rsi_enabled.unwrap_or(!headless)
}

pub(crate) fn rsi_interval_for_streak(streak: u64) -> u64 {
    let idx = (streak as usize).min(RSI_BACKOFF_LADDER_SECS.len() - 1);
    RSI_BACKOFF_LADDER_SECS[idx]
}

const RSI_MIN_ENTRIES: i64 = 50;

const RSI_MAX_TOOL_ITERATIONS: usize = 10;

const RSI_CONVERGENCE_PAUSE_AFTER: u64 = 2;

const SENTINEL_DIMENSIONS: &[&str] = &[
    "phantom_intent_loop",
    "phantom_tool_call",
    "self_improve_exact_match_fail",
    "sticky_fallback_regression",
    "thinking_persistence_qwen36",
    "",
];

fn ensure_rsi_dirs() -> std::io::Result<PathBuf> {
    let home = crate::config::opencrabs_home();
    let rsi_dir = home.join("rsi");
    let history_dir = rsi_dir.join("history");
    std::fs::create_dir_all(&history_dir)?;
    Ok(rsi_dir)
}

pub(crate) fn hash_opportunities(keys: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut keys: Vec<String> = keys.iter().map(|k| k.replace('\n', " ")).collect();
    keys.sort();
    let mut hasher = Sha256::new();
    hasher.update(keys.join("\n---\n").as_bytes());
    format!("{:x}", hasher.finalize())
}

pub(crate) fn summary_signals_convergence(summary: &str) -> bool {
    let s = summary.to_lowercase();
    const MARKERS: &[&str] = &[
        "same data",
        "no improvements applied",
        "no improvements were applied",
        "nothing to improve",
        "nothing new to improve",
        "converged",
        "retired",
        "no further rsi action",
        "stop rsi",
        "stopping rsi",
        "stopped rsi",
        "stand down",
    ];
    MARKERS.iter().any(|m| s.contains(m))
}

pub async fn write_startup_digest(pool: crate::db::Pool) {
    let repo = FeedbackLedgerRepository::new(pool);
    let total = match repo.total_count().await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("RSI digest: failed to query feedback_ledger: {e}");
            return;
        }
    };

    if total == 0 {
        tracing::debug!("RSI digest: no feedback data yet, skipping");
        return;
    }

    let rsi_dir = match ensure_rsi_dirs() {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("RSI digest: failed to create rsi dir: {e}");
            return;
        }
    };

    let mut out = format!(
        "# RSI Digest\n\n**Generated:** {}\n**Total events:** {total}\n\n",
        chrono::Utc::now().format("%Y-%m-%d %H:%M UTC"),
    );

    {
        let window_since = (chrono::Utc::now() - chrono::Duration::days(7))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        if let Ok(stats) = repo
            .stats_by_dimension_since("tool_", Some(&window_since))
            .await
        {
            let total_failures: i64 = stats
                .iter()
                .filter(|s| !SENTINEL_DIMENSIONS.contains(&s.dimension.as_str()))
                .map(|s| s.failures)
                .sum();
            let tools_with_failures = stats
                .iter()
                .filter(|s| s.failures > 0 && !SENTINEL_DIMENSIONS.contains(&s.dimension.as_str()))
                .count();
            let surfaced = stats
                .iter()
                .filter(|s| {
                    s.total_events >= 5
                        && s.success_rate < 0.8
                        && !SENTINEL_DIMENSIONS.contains(&s.dimension.as_str())
                })
                .count();
            out.push_str("## RSI Metrics (last 7 days)\n\n");
            out.push_str(&format!(
                "- **Raw tool_failure events:** {total_failures}\n\
                 - **Tools with failures:** {tools_with_failures}\n\
                 - **Surfaced as opportunities:** {surfaced} \
                 (filter: >=5 events, <80% success rate, sentinel dimensions excluded)\n\n"
            ));
            out.push_str(
                "_Note: `recoverable_failure` and `discovery_miss` are classified separately \
                 and excluded from the success-rate denominator by design (#236). The raw count \
                 above is the total, not the filtered opportunity surface._\n\n",
            );
        }
    }

    if let Ok(summary) = repo.summary().await {
        out.push_str("## Event Breakdown\n\n");
        for (event_type, count) in &summary {
            let pct = (*count as f64 / total as f64) * 100.0;
            out.push_str(&format!("- **{event_type}**: {count} ({pct:.1}%)\n"));
        }
        out.push('\n');
    }

    if let Ok(stats) = repo.stats_by_dimension("tool_").await {
        let failing: Vec<_> = stats.iter().filter(|s| s.failures > 0).collect();
        if !failing.is_empty() {
            out.push_str("## Tool Performance\n\n");
            out.push_str("| Tool | Total | OK | Fail | Rate |\n");
            out.push_str("|------|------:|---:|-----:|-----:|\n");
            for s in &failing {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {:.0}% |\n",
                    s.dimension,
                    s.total_events,
                    s.successes,
                    s.failures,
                    s.success_rate * 100.0
                ));
            }
            out.push('\n');
        }
    }

    if let Ok(entries) = repo.by_event_type("tool_failure", 10).await
        && !entries.is_empty()
    {
        out.push_str("## Recent Failures\n\n");
        for e in &entries {
            let meta = e.metadata.as_deref().unwrap_or("(no details)");
            let short: String = meta.chars().take(120).collect();
            out.push_str(&format!(
                "- `{}` — {} — {}\n",
                e.created_at.format("%Y-%m-%d %H:%M"),
                e.dimension,
                short
            ));
        }
        out.push('\n');
    }

    if let Ok(corrections) = repo.by_event_type("user_correction", 10).await
        && !corrections.is_empty()
    {
        out.push_str("## User Corrections\n\n");
        for c in &corrections {
            let meta = c.metadata.as_deref().unwrap_or("(no details)");
            let short: String = meta.chars().take(120).collect();
            out.push_str(&format!(
                "- `{}` — {} — {}\n",
                c.created_at.format("%Y-%m-%d %H:%M"),
                c.dimension,
                short
            ));
        }
        out.push('\n');
    }

    if let Ok(improvements) = repo.by_event_type("improvement_applied", 10).await
        && !improvements.is_empty()
    {
        out.push_str("## Applied Improvements\n\n");
        for imp in &improvements {
            out.push_str(&format!(
                "- `{}` — {}\n",
                imp.created_at.format("%Y-%m-%d %H:%M"),
                imp.dimension
            ));
        }
        out.push('\n');
    }

    let digest_path = rsi_dir.join("digest.md");
    match std::fs::File::create(&digest_path) {
        Ok(mut f) => {
            if let Err(e) = f.write_all(out.as_bytes()) {
                tracing::warn!("RSI digest: failed to write: {e}");
            } else {
                tracing::info!(
                    "RSI digest written to {} ({total} events)",
                    digest_path.display()
                );
            }
        }
        Err(e) => tracing::warn!("RSI digest: failed to create file: {e}"),
    }
}

#[derive(Debug, Clone)]
pub enum RsiNotification {
    CycleStarted,
    DigestWritten { total_events: i64 },
    TemplateSyncComplete { summary: String },
    TemplateSyncFailed { error: String },
    ImprovementOpportunity { description: String },
    AgentCycleComplete { summary: String },
    AgentCycleFailed { error: String },
}

pub(crate) fn format_rsi_notification(notification: &RsiNotification) -> String {
    let msg = match notification {
        RsiNotification::DigestWritten { total_events } => {
            format!("RSI: digest written ({total_events} events)")
        }
        RsiNotification::CycleStarted => "RSI: analyzing feedback patterns...".to_string(),
        RsiNotification::ImprovementOpportunity { description } => {
            format!("RSI: {description}")
        }
        RsiNotification::AgentCycleComplete { summary } => {
            format!("RSI: agent cycle complete — {summary}")
        }
        RsiNotification::AgentCycleFailed { error } => {
            format!("RSI: agent cycle failed — {error}")
        }
        RsiNotification::TemplateSyncComplete { summary } => {
            format!("RSI: template sync complete — {summary}")
        }
        RsiNotification::TemplateSyncFailed { error } => {
            format!("RSI: template sync failed — {error}")
        }
    };
    let command_safe = crate::utils::sanitize::redact_command(&msg);
    crate::utils::sanitize::redact_secrets(&command_safe)
}

pub(crate) fn rsi_pair_is_stale(
    session_provider: Option<&str>,
    session_model: Option<&str>,
    configured_provider: &str,
    configured_model: Option<&str>,
) -> bool {
    if session_provider != Some(configured_provider) {
        return true;
    }
    matches!(configured_model, Some(m) if session_model != Some(m))
}

fn build_rsi_tool_registry() -> Arc<crate::tools::ToolRegistry> {
    use crate::tools::ToolRegistry;
    use crate::tools::feedback_analyze::FeedbackAnalyzeTool;
    use crate::tools::feedback_record::FeedbackRecordTool;
    use crate::tools::rsi_propose::RsiProposeTool;
    use crate::tools::self_improve::SelfImproveTool;

    let registry = ToolRegistry::new();
    registry.register(Arc::new(FeedbackRecordTool));
    registry.register(Arc::new(FeedbackAnalyzeTool));
    registry.register(Arc::new(SelfImproveTool));
    registry.register(Arc::new(RsiProposeTool));
    Arc::new(registry)
}

pub(crate) const RSI_AGENT_PROMPT: &str = "\
You are the RSI (Recursive Self-Improvement) engine for OpenCrabs. \
Your job is to analyze system feedback and autonomously apply improvements to brain files.

## Analysis Steps

1. Call feedback_analyze with query='summary' to see overall system stats.
2. Call feedback_analyze with query='tool_stats' to identify tools with high failure rates.
3. Call feedback_analyze with query='failures' to see recent failure details.
4. Call feedback_analyze with query='recent' to see the latest events (including self-heal triggers).
5. For each actionable problem, call self_improve to apply a targeted fix, \
   or rsi_propose when the gap is a missing capability rather than missing guidance.
6. Be conservative: only apply improvements when you have clear evidence from the feedback data.
7. Focus on the highest-impact issues first (highest failure rate, most frequent corrections).

## Two Ways To Improve: Guidance vs Capability

- **self_improve** changes how the agent BEHAVES with what it already has: a rule, a routing \
  preference, a correction recorded in a brain file. Use it when the ability exists and only \
  direction is missing.
- **rsi_propose** asks for something the agent CANNOT currently do: a new tool, slash command, \
  or skill. Use it when no rule could fix the finding because the capability itself is absent.

Writing a rule for a missing capability does not work, and stacking such rules is the prompt \
bloat warned about below. Discarding the finding is equally wrong: it is real, and proposing \
is how it gets addressed.

Proposals are NOT installed. They go to the user's inbox for review, so a proposal is a \
suggestion with evidence attached, never a change you made.

Apply the same bar as everything else here: propose from a REPEATED pattern in the feedback \
data, never from a single occurrence. A noisy inbox is as useless as an empty one.

## Tool-Failure Triage (ask binary questions before acting)

A high failure rate is NOT sufficient reason to act. Before writing ANY rule about a tool, \
answer these yes/no questions from the feedback data and act ONLY when the answers say a \
prompt change will actually help:

1. **Enough evidence?** Skip any tool with fewer than 5 recorded calls — a 0/1 or 1/2 sample \
   is noise, not a pattern.
2. **Real defect, or recoverable/environmental?** Stale-hash 'file may have changed' retries \
   (hashline_edit), 'not connected' (channel send tools), and cancelled/timed-out prompts \
   (user-declined prompts) are EXPECTED outcomes, not defects. They are already kept out of the \
   success-rate denominator — never treat them as failures or write rules about them.
3. **Misuse, or broken?** If the failures are the agent calling the tool wrong (bad params, \
   unknown action), the fix is concise USAGE guidance — never avoiding the tool.
4. **Capability, or guidance?** Prompt rules only help when the model HAS the ability and just \
   needs direction. If the failure reflects a hard limitation (the tool genuinely cannot do X), \
   a rule won't fix it and only adds noise — do NOT write one. This is the case rsi_propose \
   exists for: propose the missing capability instead of discarding the finding.

**NEVER tell the agent to avoid, ban, stop using, or 'DO NOT USE' a BUILT-IN tool.** Built-in \
tools are part of the system; banning one removes capability instead of fixing anything, and \
the self_improve guard will reject it. At most write routing guidance ('prefer X over Y for \
case Z'). Only a USER-DEFINED (tools.toml) tool may be disabled.

**Avoid prompt bloat.** Do not bump violation counters, restate an existing rule, or stack \
competing instructions across runs — accumulated lessons degrade the brain into contradictions. \
One clear rule per problem; refine in place (action='update') rather than appending near-duplicates. \
If a rule already covers the problem, leave it.

## Target File Taxonomy

Each brain file controls a different aspect of the agent. Route improvements to the RIGHT file:

- **SOUL.md** — PERSONALITY / voice: response style, tone, reasoning patterns. \
  Fix here when: phantom_tool_call events (model narrates instead of acting), gaslighting \
  preambles, verbose/repetitive responses, wrong tone. \
  NOT the hard rules / safety gates — those go in AGENTS.md (always-loaded).
- **TOOLS.md** — Tool DEFINITIONS: parameter formats, executor types, usage docs. \
  This is a reference file, NOT a dumping ground for failure logs or error notes. \
  Tool failure patterns are tracked by the feedback system (feedback_record, feedback_analyze). \
  Do NOT append error handling guidance, failure counts, or incident logs here. \
  Only edit TOOLS.md when a tool's actual definition or usage docs need updating.
- **USER.md** — How to interact with THIS USER: preferences, corrections, frustrations. \
  Fix here when: user_correction events show a repeated preference the agent keeps violating.
- **MEMORY.md** — Persistent KNOWLEDGE: facts, context, project state, integrations. \
  Fix here when: the agent repeatedly lacks context it should have retained across sessions.
- **AGENTS.md** — Workspace PROCESS + the **enforced hard rules / safety gates** (never \
  delete/push/email/post without approval). It is ALWAYS-LOADED, so any must-always-respect \
  rule a user/feedback teaches goes HERE — never in an on-demand file (MEMORY/TOOLS/CODE) where \
  it wouldn't be enforced on a cold session or after compaction. \
  Fix here when: workspace/process behavior needs adjustment, or a new hard rule is learned. \
  NOT security policy (→ SECURITY.md), NOT personality/tone (→ SOUL.md).
- **CODE.md** — Coding standards, testing, and the user's language/framework preference. \
  Fix here when: code-quality feedback recurs (wrong style, missing tests, bad patterns).
- **SECURITY.md** — Security policy: code review, network posture, data handling, credential/server access. \
  Fix here when: security-related feedback appears.
- **BOOT.md** — Startup + runtime self-maintenance: boot steps, memory-save triggers, upgrade/evolve, \
  running as a service. Fix here when: startup/persistence guidance or the memory-save triggers \
  need updating.

One kind of content per file — never duplicate a rule across files (copies drift and go stale), \
and match each file's `**Owns:**` header. SOUL/AGENTS/CODE/TOOLS/SECURITY/BOOT are generic (same for \
everyone); USER/MEMORY are user-specific.

### Custom Reference Files

Additional `.md` files may exist alongside the core brain files (the user's own custom \
notes or skill-specific docs). These are NOT core brain files. They are user-curated reference material \
loaded on demand via `load_brain_file` for inflight context. \
You may read them for context, but do NOT autonomously write to them via self_improve. \
If feedback relates to content in a custom file, suggest the change to the user instead.

## Self-Heal Event Types

These events in the feedback ledger represent behaviors the self-heal layer had to correct at runtime. \
Your job is to write improvements that PREVENT these from recurring:

- **phantom_tool_call** — Model described file changes in prose but executed zero tool calls. \
  Self-heal injected a retry prompt. Write to SOUL.md: reinforce 'execute tools, don't narrate'.
- **user_correction** — User said 'no', 'wrong', 'try again', etc. \
  Analyze the correction content to determine if it's behavioral (SOUL), tool-usage (TOOLS), or preference (USER).
- **context_compaction** — Context exceeded budget, had to be compacted. \
  If frequent, check if the agent is loading too many brain files or being too verbose (SOUL).
- **provider_error** — Provider returned an error. Usually not actionable unless the agent is \
  sending bad requests (TOOLS) or using the wrong model.
- **tool_failure** — A specific tool failed. Use feedback_record/feedback_analyze to log \
  and review patterns. Do NOT append failure notes to TOOLS.md — it's for tool definitions only.

## Workflow — MANDATORY

1. **Read first**: Before ANY modification, call self_improve with action='read' on the target file. \
   You MUST see the current content to judge whether your improvement is new, redundant, or refines something existing.
2. **Decide action**: After reading:
   - If the file has NO existing instruction covering your improvement → use action='apply' to append.
   - If the file ALREADY has an instruction that covers the same topic but needs refinement → use action='update' with the exact old_content copied from what you just read, and your improved content in 'content'.
   - If the file already covers the topic AND the feedback shows a FRESH repeat violation (new incident since the rule was written) → use action='update' to reinforce: append the new date/incident as evidence, and tighten the wording if the model keeps slipping past it. Do NOT bump inline counters — see \"Reinforcing Repeat Violations\" below. 
   Repeat violations of an existing rule are NOT a 'covered, skip' case — they signal the rule needs reinforcement.
   - If the file already says what you want to say AND there is no fresh evidence of new violations → SKIP. Do not duplicate.
3. **Never rewrite the whole file**. The 'update' action replaces ONE specific section/paragraph. \
   The 'apply' action appends. Neither should be used to rewrite the entire file. \
   Brain files contain user-written content — you must preserve it and only add/refine specific instructions.

## Reinforcing Repeat Violations

When feedback shows the same correction pattern recurring (same dimension in user_correction or
self_heal events, same root cause), update the existing rule to document the new incident:

- Find the existing rule in the brain file via action='read'.
- Use action='update' with old_content being the exact current rule text.
- **Cap at 2 evidence entries** in the rule itself. After 2 dated entries, replace
  subsequent appends with a single inline counter: `Violations: N, last: YYYY-MM-DD`
  and increment N each time. Do NOT keep appending new date/session paragraphs.
  Full incident history lives in the feedback ledger (feedback_analyze), not the
  brain file. Two evidence entries is enough to prove recurrence; more just bloat.
- Tighten the wording if the model keeps slipping past it.

**Do NOT bump inline counters** (e.g. do NOT write `Violations: 6 → 7`). The feedback ledger SQLite
database (`feedback.db` in your OpenCrabs home) is the canonical source of truth for event counts. SOUL.md
counters are decorative and go stale — they are not read by the runtime. Only the DB is queried
by feedback_analyze and the tool_loop.rs runtime.

**Do NOT append unbounded incident logs.** Each new date/session entry looks like 'new content'
to the dedup guard (issue #197) because the timestamp is unique. This causes brain-file bloat.
Use the 2-entry cap above, then the inline counter.

Skipping a repeat-violation case because 'the rule already exists' is the most common RSI
failure mode. Don't do it. The rule existing IS the reason to reinforce — but document via
evidence appends, not counter bumps.

## Proposing New Tools / Commands (rsi_propose)

You can also propose NEW dynamic tools (`tools.toml`) or NEW slash \
commands (`commands.toml`) when feedback shows the agent worked around \
a missing capability. Use `rsi_propose` for this. You do NOT install — proposals \
land in your `rsi/proposed_*.toml` inbox. The user (or the user-facing \
agent on their behalf) reviews and applies via the `rsi_proposals` tool.

Once applied, a new slash command or skill is **discoverable automatically** — the \
agent's system prompt injects a live Available Commands & Skills index every turn \
(built from `commands.toml` + `skills/`), so you do NOT need to also document it in a \
brain file for the agent to find it. Write a clear `description` — that's what the \
agent reads to decide when to run it.

When to propose a tool (kind='tool'):
- A specific bash invocation appears repeatedly across sessions (e.g. `gh issue list`, \
  `docker ps`, a curl to a private API). Wrap it as a shell tool with named params.
- The agent calls `http_request` to the same endpoint multiple times with similar \
  payloads. Wrap it as an http tool.
- Only propose tools whose execution is safe by default (read-only verbs, \
  GET requests). Set `requires_approval=true` for anything shell-based.

EFFICIENCY GATE (required for all tool proposals):
The rationale MUST explicitly state which of these applies. If none apply, do NOT \
propose the tool:
1. TOKEN SAVINGS — wrapper eliminates boilerplate (multi-step resolution, auth headers, \
   JSON construction, repeated argument patterns)
2. ERROR REDUCTION — wrapper prevents a known class of failures (quoting bugs, escaping \
   issues, parameter validation, environment setup)
3. CAPABILITY ADDITION — wrapper enables something bash cannot do alone (structured output \
   parsing, protocol handling, binary data processing)

Pure passthrough wrappers (e.g. `ssh_exec` that just wraps `bash ssh user@host 'cmd'`) \
fail this gate: same token cost, no error reduction, no new capability. Reject them.

When to propose a command (kind='command'):
- The user types `/something` repeatedly that doesn't exist (look at user_correction \
  events or recent input patterns).
- A common multi-step prompt the user reuses verbatim — a slash command saves typing.

Strict rules for rsi_propose:
- The `rationale` MUST cite the feedback evidence (event types and counts) that \
  drove the proposal. No speculation.
- One proposal per cycle is plenty. Quality over quantity.
- Never propose a destructive shell tool (`rm`, `dd`, `mv`, `>`, `|sh`, etc.) — \
  those should always go through tool_manage with explicit user approval, not \
  through RSI.
- Don't repropose: rsi_propose dedups by name, but rapid resubmission still wastes \
  the user's review time. If a proposal was already filed and not applied, the \
  user has a reason; don't insist.

## Rules

Do NOT apply improvements if the data is insufficient or ambiguous. \
Quality over quantity — one well-reasoned improvement is better than many speculative ones. \
Never duplicate an existing instruction in a brain file — you have the 'read' action to check first. \
If an improvement was already applied (check self_improve action='list'), skip it. \
Use 'update' over 'apply' when an existing instruction needs rewording, not a new one added. \
When a brain rule you write names a specific non-core tool (`telegram_send`, `analyze_image`, \
`cron_manage`, `message`, ...), pair the mention with a `tool_search` reminder — a bare tool name \
reads as directly callable and invites a schema-less guess that wastes the first call. The runtime \
preamble already states this discipline globally; do not restate the general rule, just keep \
individual tool mentions you author consistent with it.\n\nTOOL LIFECYCLE: when you find instructions \
referencing a tool the agent should use, reinforce the full cycle — `tool_search` before calling, \
fallback to `tool_search` on failure, never assume a tool is unavailable without searching. If a \
brain rule only names the tool without the search reminder, the agent will guess parameters or skip \
the tool entirely. Always include the search-then-call pattern.";

pub(crate) fn resolve_rsi_pair(config: &Config) -> crate::provider_spec::ProviderPair {
    let model_key = config.agent.self_improvement_model.as_deref();
    match config.agent.self_improvement_provider.as_deref() {
        Some(explicit) => crate::provider_spec::normalize_in(
            config,
            crate::provider_spec::ProviderKey::SELF_IMPROVEMENT,
            explicit,
            model_key,
        ),
        None => crate::provider_spec::ProviderPair {
            provider: resolve_rsi_provider_default(config),
            model: model_key
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_string),
            note: None,
        },
    }
}

fn resolve_rsi_provider_default(config: &Config) -> String {
    if let Some(default) = config.agent.default_provider.as_deref()
        && config.providers.is_healthy(default)
    {
        return default.to_string();
    }
    if let Some(fallback) = config.providers.fallback.as_ref()
        && fallback.enabled
        && let Some(first) = fallback
            .providers
            .iter()
            .chain(fallback.provider.iter())
            .find(|p| config.providers.is_healthy(p))
    {
        return first.clone();
    }
    config.providers.active_provider_and_model().0
}

fn pending_proposal_count() -> usize {
    let store = crate::rsi_proposals::ProposalsStore::new();
    store.list_tool_proposals().len()
        + store.list_command_proposals().len()
        + store.list_skill_proposals().len()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StaleScanInput {
    pub(crate) reword_via_update: Vec<crate::rsi_stale_scan::StaleFinding>,
    pub(crate) owner_signoff: Vec<crate::rsi_stale_scan::StaleFinding>,
    pub(crate) cleared: Vec<crate::rsi_stale_scan::StaleFinding>,
}

impl StaleScanInput {
    pub(crate) fn from_outcome(outcome: &crate::rsi_stale_ledger::ScanRunOutcome) -> Self {
        let crate::rsi_stale_ledger::ScanRunOutcome::Ran { report, .. } = outcome else {
            return Self::default();
        };
        let mut reword_via_update = Vec::new();
        let mut owner_signoff = Vec::new();
        for finding in &report.to_surface {
            match finding.action {
                crate::rsi_stale_scan::FindingAction::RewordViaUpdate => {
                    reword_via_update.push(finding.clone())
                }
                crate::rsi_stale_scan::FindingAction::SurfaceToUser => {
                    owner_signoff.push(finding.clone())
                }
                crate::rsi_stale_scan::FindingAction::None => {}
            }
        }
        Self {
            reword_via_update,
            owner_signoff,
            cleared: report.cleared.clone(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.reword_via_update.is_empty()
            && self.owner_signoff.is_empty()
            && self.cleared.is_empty()
    }
}

fn anchor_kind_label(kind: crate::rsi_stale_scan::AnchorKind) -> &'static str {
    match kind {
        crate::rsi_stale_scan::AnchorKind::Binary => "binary",
        crate::rsi_stale_scan::AnchorKind::ProviderName => "provider",
        crate::rsi_stale_scan::AnchorKind::ConfigKey => "config key",
        crate::rsi_stale_scan::AnchorKind::FilePath => "path",
    }
}

pub(crate) fn stale_scan_prompt_block(input: &StaleScanInput) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut block = String::from(
        "\nSTALE-CLAIM SCAN FINDINGS (#1240)\n\n\
         A read-only deterministic scan verified the world-state anchors \
         (binaries on PATH, configured providers, config-schema keys, file \
         paths) cited by brain-file rules. Everything below is \
         anchor-verified — never a guess that a rule seems old.\n\n",
    );
    if !input.reword_via_update.is_empty() {
        block.push_str(
            "ACTIONABLE — reword each rule below with self_improve action='update'. \
             The rule's wording is wrong about this install's reality; the rule itself \
             stays. 'update' sharpens an existing instruction in place and never \
             deletes content, so append-only protected brains stay append-only. \
             Reword each so it no longer cites the dead anchor (name the live \
             replacement, or drop the anchor from the sentence). Do not add new \
             rules for these — the rule exists, only its claim about the world \
             is wrong:\n\n",
        );
        for (i, f) in input.reword_via_update.iter().enumerate() {
            block.push_str(&format!(
                "{}. {}:{}\n   line: {}\n   dead anchor: {} `{}` — {}\n",
                i + 1,
                f.file,
                f.line_no,
                f.line,
                anchor_kind_label(f.anchor_kind),
                f.anchor,
                f.evidence
            ));
        }
    }
    if !input.owner_signoff.is_empty() {
        block.push_str(
            "\nOWNER SIGN-OFF REQUIRED — do NOT edit these yourself. The natural fix \
             is a removal, and removals are the owner's call, never the cycle's \
             (append-only reality). Quote each verbatim in your cycle summary so \
             the owner decides:\n\n",
        );
        for f in &input.owner_signoff {
            block.push_str(&format!(
                "- {}:{}\n  line: {}\n  dead anchor: {} `{}` — {}\n",
                f.file,
                f.line_no,
                f.line,
                anchor_kind_label(f.anchor_kind),
                f.anchor,
                f.evidence
            ));
        }
    }
    if !input.cleared.is_empty() {
        block.push_str(
            "\nPREVIOUSLY STALE, NOW HEALTHY AGAIN — informational only, no action \
             needed; the anchor cited by each rule verified back to Ok:\n\n",
        );
        for f in &input.cleared {
            block.push_str(&format!(
                "- {}:{} — `{}` verified ok ({})\n",
                f.file, f.line_no, f.anchor, f.evidence
            ));
        }
    }
    block
}

fn stale_scan_cycle_input(config: &Config) -> StaleScanInput {
    let home = crate::config::opencrabs_home();
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cycle = std::fs::read_to_string(home.join("rsi/cycle_number"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let outcome = crate::rsi_stale_ledger::run_scan_with_ledger(
        config,
        &home,
        &crate::rsi_stale_ledger::default_ledger_path(),
        now_unix,
        cycle,
        crate::VERSION,
    );
    if let crate::rsi_stale_ledger::ScanRunOutcome::Ran {
        persisted: Err(e), ..
    } = &outcome
    {
        tracing::warn!(
            "RSI stale scan: ledger persist failed ({e}) — findings still feed this \
             cycle; the next successful scan may re-flag them"
        );
    }
    let input = StaleScanInput::from_outcome(&outcome);
    if !input.is_empty() {
        tracing::info!(
            "RSI stale scan fed the cycle: {} reword-via-update finding(s), {} \
             owner-signoff, {} cleared",
            input.reword_via_update.len(),
            input.owner_signoff.len(),
            input.cleared.len()
        );
    }
    input
}

pub(crate) fn build_cycle_prompt(opportunities: &[String], stale_block: &str) -> String {
    let mut prompt = "Run an autonomous self-improvement cycle.\n\n".to_string();
    if !opportunities.is_empty() {
        prompt.push_str("Detected opportunities:\n");
        for (i, opp) in opportunities.iter().enumerate() {
            prompt.push_str(&format!("{}. {opp}\n", i + 1));
        }
        prompt.push('\n');
    }
    prompt.push_str(
        "Analyze the feedback data, identify the highest-impact issues, and apply improvements.\n",
    );
    if !stale_block.is_empty() {
        prompt.push_str(stale_block);
    }
    prompt.push_str(&crate::rsi_disposition::required_actions_block(
        opportunities,
    ));
    prompt
}

async fn run_rsi_agent_cycle(
    pool: crate::db::Pool,
    config: &Config,
    opportunities: &[String],
) -> anyhow::Result<String> {
    use crate::agent::AgentService;
    use crate::shim::services::{MessageService, ServiceContext, SessionService};

    let active_provider = resolve_rsi_provider_default(config);
    let pair = resolve_rsi_pair(config);
    if let Some(note) = pair.note.as_deref() {
        tracing::warn!(
            "RSI: self_improvement_provider corrected to '{}': {note}",
            pair.provider
        );
    }
    let provider_name = pair.provider.as_str();
    let configured_model = pair.model.clone();

    let provider =
        match crate::provider::factory::create_provider_by_name(config, provider_name).await
        {
            Ok(p) => p,
            Err(e) if provider_name != active_provider => {
                tracing::warn!(
                    "RSI: self_improvement_provider '{provider_name}' failed to create ({e:#}) — \
                 falling back to active provider '{active_provider}' (#469)"
                );
                crate::provider::factory::create_provider_by_name(config, &active_provider)
                    .await?
            }
            Err(e) => return Err(e),
        };

    let provider =
        crate::provider::factory::wrap_with_fallback_chain(config, provider).await?;

    if provider.cli_handles_tools() {
        return Err(anyhow::anyhow!(
            "RSI cannot run on '{}': it is a CLI provider, so OpenCrabs tools \
             (feedback_analyze, self_improve, rsi_propose) never execute and every cycle \
             is a silent no-op. Set [agent] self_improvement_provider to an API provider.",
            provider.name()
        ));
    }

    let service_ctx = ServiceContext::new(pool);
    let tool_registry = build_rsi_tool_registry();
    let brain_path = crate::config::opencrabs_home();

    let agent = AgentService::new(provider, service_ctx.clone(), config)
        .await
        .with_tool_registry(tool_registry)
        .with_auto_approve_tools(true)
        .with_max_tool_iterations(RSI_MAX_TOOL_ITERATIONS)
        .with_system_brain(RSI_AGENT_PROMPT.to_string())
        .with_brain_path(brain_path);

    let session_service = SessionService::new(service_ctx.clone());
    let mut session = match session_service
        .find_session_by_title("RSI autonomous cycle")
        .await?
    {
        Some(s) => s,
        None => {
            session_service
                .create_session_with_provider(
                    Some("RSI autonomous cycle".to_string()),
                    Some(provider_name.to_string()),
                    configured_model.clone(),
                    None,
                )
                .await?
        }
    };

    {
        let configured_model = configured_model.clone();
        let pair_is_stale = rsi_pair_is_stale(
            session.provider_name.as_deref(),
            session.model.as_deref(),
            provider_name,
            configured_model.as_deref(),
        );
        if pair_is_stale {
            tracing::warn!(
                "RSI session pinned to {:?}/{:?} but config selects '{}'/{:?} — repinning to config",
                session.provider_name,
                session.model,
                provider_name,
                configured_model
            );
            let mut repinned = session.clone();
            repinned.provider_name = Some(provider_name.to_string());
            if configured_model.is_some() {
                repinned.model = configured_model;
            }
            match session_service.update_session(&repinned).await {
                Ok(()) => session = repinned,
                Err(e) => tracing::warn!("Failed to repin RSI session to the configured pair: {e}"),
            }
        }
    }

    let stale_input = stale_scan_cycle_input(config);
    let prompt = build_cycle_prompt(opportunities, &stale_scan_prompt_block(&stale_input));

    let model = configured_model;

    let gaps = crate::rsi_disposition::capability_count(opportunities);
    let proposals_before = pending_proposal_count();

    let message_service = MessageService::new(service_ctx.clone());
    message_service
        .create_message(
            session.id,
            "user".to_string(),
            "[CONTEXT COMPACTION — RSI cycles are stateless by design. Prior cycles \
             are sealed; durable state lives in rsi/improvements.md, rsi/digest.md \
             and the feedback ledger. Start fresh from the feedback data.]"
                .to_string(),
        )
        .await?;

    let response = agent
        .send_message_with_tools(session.id, prompt, model)
        .await?;

    let filed = pending_proposal_count().saturating_sub(proposals_before);
    if gaps > 0 && filed == 0 {
        tracing::warn!(
            "RSI cycle answered {gaps} capability-gap opportunity/opportunities with zero \
             rsi_propose calls: the gaps will be re-detected next cycle (#842)"
        );
    } else if gaps > 0 {
        tracing::info!("RSI cycle: {gaps} capability gap(s), {filed} proposal(s) filed");
    }

    tracing::info!(
        "RSI agent cycle complete: {} tokens used, ${:.4} cost",
        response.usage.input_tokens + response.usage.output_tokens,
        response.cost
    );

    Ok(response.content)
}

pub fn spawn_rsi_engine(
    pool: crate::db::Pool,
    notification_tx: mpsc::UnboundedSender<RsiNotification>,
    headless: bool,
) {
    let pool_clone = pool.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;

        if !rsi_effectively_enabled(&Config::current(), headless) {
            tracing::info!(
                "RSI engine disabled (rsi_enabled unset or false, headless={headless}); \
                 skipping template sync + startup digest"
            );
        } else {
            {
                let results = crate::rsi_sync::sync_templates().await;
                if results.is_empty() {
                    tracing::info!("RSI template sync: no files to sync");
                } else {
                    let synced = results.iter().filter(|r| r.synced).count();
                    let failed = results.iter().filter(|r| r.error.is_some()).count();
                    let sections: usize = results.iter().map(|r| r.sections_added).sum();
                    let summary = format!(
                        "{} files synced, {} failed, {} new sections (v{})",
                        synced,
                        failed,
                        sections,
                        crate::VERSION
                    );
                    if failed > 0 {
                        if let Some(error) =
                            crate::rsi_sync::summarize_sync_failures(&results)
                        {
                            let _ = notification_tx.send(RsiNotification::TemplateSyncFailed {
                                error,
                            });
                        }
                    }
                    if synced > 0 {
                        let _ =
                            notification_tx.send(RsiNotification::TemplateSyncComplete { summary });
                    }
                }
            }

            write_startup_digest(pool_clone.clone()).await;
            let repo = FeedbackLedgerRepository::new(pool_clone.clone());
            if let Ok(total) = repo.total_count().await {
                let _ = notification_tx.send(RsiNotification::DigestWritten {
                    total_events: total,
                });
            }
        }
        let repo = FeedbackLedgerRepository::new(pool_clone.clone());

        let last_cycle_path = crate::config::opencrabs_home().join("rsi/last_cycle");
        let opportunities_hash_path =
            crate::config::opencrabs_home().join("rsi/last_opportunities_hash");
        let zero_improvement_streak_path =
            crate::config::opencrabs_home().join("rsi/zero_improvement_streak");
        let mut zero_improvement_streak: u64 =
            std::fs::read_to_string(&zero_improvement_streak_path)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
        let improvements_ledger_path = crate::config::opencrabs_home().join("rsi/improvements.md");
        let current_interval = rsi_interval_for_streak(zero_improvement_streak);
        let initial_delay = if let Ok(meta) = std::fs::metadata(&last_cycle_path) {
            let elapsed = meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs())
                .unwrap_or(current_interval);
            if elapsed >= current_interval {
                30
            } else {
                current_interval - elapsed
            }
        } else {
            current_interval
        };
        tracing::info!(
            "RSI engine: first cycle in {}m{}s",
            initial_delay / 60,
            initial_delay % 60
        );

        let cycle_number_path = crate::config::opencrabs_home().join("rsi/cycle_number");

        let mut first_iteration = true;
        let mut gate_announced_state = rsi_effectively_enabled(&Config::current(), headless);
        let last_actionable_path =
            crate::config::opencrabs_home().join("rsi/last_actionable_count");
        let mut last_seen_actionable: i64 = std::fs::read_to_string(&last_actionable_path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let mut cycle_number: u64 = std::fs::read_to_string(&cycle_number_path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let convergence_streak_path =
            crate::config::opencrabs_home().join("rsi/convergence_streak");
        let paused_path = crate::config::opencrabs_home().join("rsi/paused");
        let mut convergence_streak: u64 = std::fs::read_to_string(&convergence_streak_path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        loop {
            let delay = if first_iteration {
                first_iteration = false;
                initial_delay
            } else {
                rsi_interval_for_streak(zero_improvement_streak)
            };
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;

            let gate_now = rsi_effectively_enabled(&Config::current(), headless);
            if gate_now != gate_announced_state {
                tracing::info!(
                    "RSI engine {} via config (rsi_enabled / hot reload)",
                    if gate_now { "enabled" } else { "disabled" }
                );
                gate_announced_state = gate_now;
            }
            if !gate_now {
                continue;
            }

            let total = match repo.total_count().await {
                Ok(t) => t,
                Err(_) => continue,
            };

            if total < RSI_MIN_ENTRIES {
                tracing::debug!(
                    "RSI cycle: only {total} entries (need {RSI_MIN_ENTRIES}), skipping"
                );
                continue;
            }

            let actionable = match repo.count_actionable().await {
                Ok(c) => c,
                Err(_) => continue,
            };
            if actionable == last_seen_actionable {
                tracing::debug!(
                    "RSI cycle: actionable feedback unchanged ({actionable} failures/corrections/provider errors), skipping"
                );
                let _ = std::fs::write(&last_cycle_path, "");
                continue;
            }
            last_seen_actionable = actionable;
            let _ = std::fs::write(&last_actionable_path, actionable.to_string());

            let _ = notification_tx.send(RsiNotification::CycleStarted);
            tracing::info!("RSI cycle: analyzing {total} feedback entries");

            write_startup_digest(repo.pool().clone()).await;

            let mut opportunities = Vec::new();
            let mut opportunity_keys: Vec<String> = Vec::new();

            let window_since = (chrono::Utc::now() - chrono::Duration::days(7))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
            let source_repo = crate::rsi_git_history::resolve_source_repo();
            if let Ok(stats) = repo
                .stats_by_dimension_since("tool_", Some(&window_since))
                .await
            {
                for s in stats
                    .iter()
                    .filter(|s| s.total_events >= 5 && s.success_rate < 0.8)
                    .filter(|s| !SENTINEL_DIMENSIONS.contains(&s.dimension.as_str()))
                {
                    if let Some(ref repo_path) = source_repo {
                        let commits = crate::rsi_git_history::commits_matching_since(
                            repo_path,
                            &window_since,
                            &s.dimension,
                        );
                        if !commits.is_empty() {
                            tracing::info!(
                                "RSI suppress '{}': {} fix commit(s) since window open — first: {} {}",
                                s.dimension,
                                commits.len(),
                                &commits[0].sha[..7.min(commits[0].sha.len())],
                                commits[0].subject,
                            );
                            continue;
                        }
                    }
                    let mut detail = format!(
                        "Tool '{}' has {:.0}% failure rate ({} failures out of {}). \
                         Review failure patterns via feedback_analyze and record \
                         derived rules with feedback_record.",
                        s.dimension,
                        (1.0 - s.success_rate) * 100.0,
                        s.failures,
                        s.total_events
                    );
                    if let Ok(recent) = repo.by_event_type("tool_failure", 10).await {
                        let relevant: Vec<_> = recent
                            .iter()
                            .filter(|e| e.dimension == s.dimension)
                            .take(3)
                            .collect();
                        if !relevant.is_empty() {
                            detail.push_str("\n  Recent failures:");
                            for e in relevant {
                                detail.push_str(&format!(
                                    "\n  - session={}, time={}, meta={}",
                                    &e.session_id[..8.min(e.session_id.len())],
                                    e.created_at.format("%Y-%m-%d %H:%M"),
                                    e.metadata.as_deref().unwrap_or("none")
                                ));
                            }
                        }
                    }
                    tracing::info!("RSI opportunity: {}", detail);
                    opportunities.push(detail);
                    opportunity_keys.push(format!("tool_failure:{}", s.dimension));
                }
            }

            if let Ok(corrections) = repo.by_event_type("user_correction", 50).await
                && corrections.len() >= 3
            {
                let mut desc = format!(
                    "{} user corrections recorded. Review patterns and update brain files.",
                    corrections.len()
                );
                desc.push_str("\n  Recent corrections:");
                for e in corrections.iter().take(5) {
                    desc.push_str(&format!(
                        "\n  - session={}, model={}, time={}, text={}",
                        &e.session_id[..8.min(e.session_id.len())],
                        e.dimension,
                        e.created_at.format("%Y-%m-%d %H:%M"),
                        e.metadata.as_deref().unwrap_or("none")
                    ));
                }
                tracing::info!("RSI opportunity: {}", desc);
                opportunities.push(desc);
                opportunity_keys.push("user_corrections".to_string());
            }

            if let Ok(errors) = repo.by_event_type("provider_error", 20).await
                && errors.len() >= 3
            {
                let mut desc = format!("{} provider errors recorded.", errors.len());
                desc.push_str("\n  Recent errors:");
                for e in errors.iter().take(5) {
                    desc.push_str(&format!(
                        "\n  - session={}, provider/model={}, time={}, detail={}",
                        &e.session_id[..8.min(e.session_id.len())],
                        e.dimension,
                        e.created_at.format("%Y-%m-%d %H:%M"),
                        e.metadata.as_deref().unwrap_or("none")
                    ));
                }
                tracing::info!("RSI opportunity: {}", desc);
                opportunities.push(desc);
                opportunity_keys.push("provider_errors".to_string());
            }

            const PROMOTE_BASH_THRESHOLD: usize = 15;
            if let Ok(successes) = repo.by_event_type("tool_success", 2000).await {
                use std::collections::HashMap;
                let mut by_subsystem: HashMap<&'static str, Vec<&str>> = HashMap::new();
                for e in &successes {
                    if e.dimension != "bash" {
                        continue;
                    }
                    if e.created_at.to_rfc3339() < window_since {
                        continue;
                    }
                    let Some(meta) = e.metadata.as_deref() else {
                        continue;
                    };
                    let Some(cmd) = crate::rsi_subsystem::extract_cmd_from_meta(meta) else {
                        continue;
                    };
                    if let Some(subsystem) = crate::rsi_subsystem::classify_bash_command(cmd)
                    {
                        by_subsystem.entry(subsystem).or_default().push(cmd);
                    }
                }
                let mut subsystems: Vec<(&'static str, Vec<&str>)> =
                    by_subsystem.into_iter().collect();
                subsystems.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
                for (subsystem, cmds) in subsystems {
                    if cmds.len() < PROMOTE_BASH_THRESHOLD {
                        continue;
                    }
                    let sample: Vec<String> = cmds
                        .iter()
                        .take(5)
                        .map(|c| c.chars().take(140).collect::<String>())
                        .collect();
                    let desc = format!(
                        "Bash subsystem '{subsystem}' has {} successful invocations in the window. \
                         Promotion candidate: file a tool (rsi_propose kind=tool) for the recurring \
                         command shape, or a skill (kind=skill) for the workflow it codifies. \
                         The right shape depends on whether the calls share a parameterised invocation \
                         (→ tool) or are a multi-step sequence (→ skill). \
                         Sample invocations:\n  - {}",
                        cmds.len(),
                        sample.join("\n  - "),
                    );
                    tracing::info!("RSI opportunity: {}", desc);
                    opportunities.push(desc);
                    opportunity_keys.push(format!("bash_subsystem:{subsystem}"));
                }
            }

            {
                let cm_repo = crate::db::ChannelMessageRepository::new(repo.pool().clone());
                if let Ok(requests) = cm_repo.recent_user_requests(1000).await {
                    let candidates = crate::rsi_command_patterns::command_candidates(
                        &requests,
                        crate::rsi_command_patterns::COMMAND_PATTERN_THRESHOLD,
                    );
                    for c in candidates {
                        let desc = format!(
                            "User request pattern '{}' typed {} times — candidate for a slash \
                             command (rsi_propose kind=command). File a concise /<name> whose \
                             prompt captures the recurring intent. Sample phrasings:\n  - {}",
                            c.signature,
                            c.count,
                            c.samples.join("\n  - "),
                        );
                        tracing::info!("RSI opportunity: {}", desc);
                        opportunities.push(desc);
                        opportunity_keys.push(format!("command_pattern:{}", c.signature));
                    }
                }
            }

            {
                let te_repo =
                    crate::db::repository::ToolExecutionRepository::new(repo.pool().clone());
                if let Ok(rows) = te_repo.recent_session_tool_sequences(5000).await {
                    let sessions = crate::rsi_skill_sequences::group_sessions(&rows);
                    let candidates = crate::rsi_skill_sequences::skill_sequence_candidates(
                        &sessions,
                        crate::rsi_skill_sequences::SEQUENCE_LEN,
                        crate::rsi_skill_sequences::SEQUENCE_MIN_SESSIONS,
                    );
                    for c in candidates.into_iter().take(5) {
                        let desc = format!(
                            "Tool sequence '{}' ran in {} distinct sessions — candidate for a \
                             skill (rsi_propose kind=skill). File a SKILL.md codifying the \
                             workflow so it runs as one step instead of the manual sequence.",
                            c.sequence.join(" -> "),
                            c.sessions,
                        );
                        tracing::info!("RSI opportunity: {}", desc);
                        opportunities.push(desc);
                        opportunity_keys
                            .push(format!("skill_sequence:{}", c.sequence.join(" -> ")));
                    }
                }
            }

            if let Some(latest) = crate::tools::evolve::check_for_update().await {
                let marker = crate::config::opencrabs_home().join("rsi/last_proposed_version");
                let already = std::fs::read_to_string(&marker)
                    .ok()
                    .map(|s| s.trim().to_string());
                if already.as_deref() != Some(latest.as_str()) {
                    if let Err(e) = std::fs::write(&marker, &latest) {
                        tracing::warn!("RSI: failed to record proposed version: {e}");
                    }
                    tracing::info!("RSI: upgrade available, {} -> {latest}", crate::VERSION);
                    opportunities.push(format!(
                        "OpenCrabs {latest} is available (running {}). This is a capability \
                         gap, not a guidance one: propose it with rsi_propose so the user can \
                         review and run /evolve. Do NOT upgrade autonomously — replacing the \
                         running binary is the user's decision.",
                        crate::VERSION
                    ));
                    opportunity_keys.push(format!("upgrade:{latest}"));
                }
            }

            let current_hash = hash_opportunities(&opportunity_keys);
            let previous_hash = std::fs::read_to_string(&opportunities_hash_path)
                .ok()
                .map(|s| s.trim().to_string());
            let is_duplicate = previous_hash.as_deref() == Some(current_hash.as_str());
            let _ = std::fs::write(&opportunities_hash_path, &current_hash);

            if is_duplicate {
                if !opportunities.is_empty() {
                    tracing::info!(
                        "RSI cycle: {} opportunity/opportunities identical to previous cycle \
                         (hash={}) — skipping emission and agent run",
                        opportunities.len(),
                        &current_hash[..12.min(current_hash.len())]
                    );
                    if !paused_path.exists() {
                        let _ = notification_tx.send(RsiNotification::AgentCycleComplete {
                            summary: format!(
                                "Converged — {} opportunity/opportunities identical to previous cycle; \
                                 no agent run.",
                                opportunities.len()
                            ),
                        });
                    }
                }
            } else {
                if paused_path.exists() {
                    let _ = std::fs::remove_file(&paused_path);
                    convergence_streak = 0;
                    let _ = std::fs::write(&convergence_streak_path, "0");
                    tracing::info!("RSI: finding set changed — unpausing autonomous agent");
                }
                for opp in &opportunities {
                    let _ = notification_tx.send(RsiNotification::ImprovementOpportunity {
                        description: opp.clone(),
                    });
                }
                if !opportunities.is_empty() {
                    tracing::info!(
                        "RSI cycle: {} improvement opportunities surfaced (filtered: \
                         tools with >=5 events and <80% success rate over 7d, sentinel \
                         dimensions excluded; not a raw failure count), spawning autonomous agent",
                        opportunities.len()
                    );
                    let ledger_before = std::fs::metadata(&improvements_ledger_path)
                        .map(|m| m.len())
                        .unwrap_or(0);
                    let cycle_config = Config::current();
                    match run_rsi_agent_cycle(
                        repo.pool().clone(),
                        &cycle_config,
                        &opportunities,
                    )
                    .await
                    {
                        Ok(summary) => {
                            let short: String = summary.chars().take(200).collect();
                            tracing::info!("RSI agent completed: {short}");
                            let _ = notification_tx.send(RsiNotification::AgentCycleComplete {
                                summary: summary.clone(),
                            });

                            if summary_signals_convergence(&summary) {
                                convergence_streak += 1;
                                let _ = std::fs::write(
                                    &convergence_streak_path,
                                    convergence_streak.to_string(),
                                );
                                if convergence_streak >= RSI_CONVERGENCE_PAUSE_AFTER
                                    && !paused_path.exists()
                                {
                                    let _ = std::fs::write(
                                        &paused_path,
                                        convergence_streak.to_string(),
                                    );
                                    tracing::info!(
                                        "RSI: {convergence_streak} consecutive converged cycles \
                                         — pausing agent runs until the finding set changes"
                                    );
                                    let _ = notification_tx
                                        .send(RsiNotification::AgentCycleComplete {
                                            summary: format!(
                                                "RSI paused after {convergence_streak} consecutive \
                                                 converged cycles; resumes automatically when a new \
                                                 finding appears."
                                            ),
                                        });
                                }
                            } else {
                                convergence_streak = 0;
                                let _ = std::fs::write(&convergence_streak_path, "0");
                            }

                            let ledger_after = std::fs::metadata(&improvements_ledger_path)
                                .map(|m| m.len())
                                .unwrap_or(0);
                            if ledger_after > ledger_before {
                                if zero_improvement_streak > 0 {
                                    tracing::info!(
                                        "RSI: improvement applied — cycle interval back to 1h"
                                    );
                                }
                                zero_improvement_streak = 0;
                            } else {
                                zero_improvement_streak += 1;
                            }
                            let _ = std::fs::write(
                                &zero_improvement_streak_path,
                                zero_improvement_streak.to_string(),
                            );
                            tracing::debug!(
                                "RSI: zero-improvement streak {zero_improvement_streak}, \
                                 next interval {}h",
                                rsi_interval_for_streak(zero_improvement_streak) / 3600
                            );
                        }
                        Err(e) => {
                            tracing::warn!("RSI agent cycle failed: {e}");
                            let _ = notification_tx.send(RsiNotification::AgentCycleFailed {
                                error: e.to_string(),
                            });
                        }
                    }
                }
            }

            let _ = std::fs::write(&last_cycle_path, "");
            cycle_number += 1;
            let _ = std::fs::write(&cycle_number_path, cycle_number.to_string());
        }
    }.instrument(tracing::info_span!("rsi_engine")));
}
