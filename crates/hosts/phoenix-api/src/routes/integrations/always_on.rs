//! The always-on bootstrap: idempotently ensure the scheduled jobs that make
//! Phoenix a continuously self-improving agent exist.
//!
//! Runs once at gateway startup, after the datastore is open. Every job is
//! a durable scheduled job (cron-driven, catch-up enabled) that executes a
//! real prompt through the same agent-turn path as chat — so the nightly
//! passes are subject to the same approvals, kill switch and audit as
//! everything else. Nothing here applies anything without governance.
//!
//! Jobs (created only when absent — an operator's edits are preserved):
//! - `always-on-nightly-evolution` (03:00 daily) — `/evolve all` drafts soul
//!   proposals for every active bot from measured performance.
//! - `always-on-nightly-consolidation` (03:30 daily) — compaction turn for
//!   long-lived threads, countering context rot.
//! - `always-on-weekly-audit` (Sunday 04:00) — security + datastore posture.

use phoenix_storage_surrealdb::{
    NewScheduledJob, ScheduledJobRepository, Store,
};

/// One always-on job definition.
struct AlwaysOnJob {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    cron: &'static str,
    prompt: &'static str,
}

const ALWAYS_ON_JOBS: &[AlwaysOnJob] = &[
    AlwaysOnJob {
        id: "always-on-nightly-evolution",
        name: "Nightly bot evolution (always-on)",
        description: "Drafts soul-revision proposals for every active bot from measured performance, events and inbox. Proposals wait for review under the autonomy tiers.",
        cron: "0 3 * * *",
        prompt: "/evolve all",
    },
    AlwaysOnJob {
        id: "always-on-nightly-consolidation",
        name: "Nightly memory consolidation (always-on)",
        description: "Compacts long-lived conversation threads into durable memory summaries, countering context rot for months-old bots.",
        cron: "30 3 * * *",
        prompt: "/compact",
    },
    AlwaysOnJob {
        id: "always-on-weekly-audit",
        name: "Weekly security + datastore audit (always-on)",
        description: "Runs the security posture probes and reports datastore health into the audit trail.",
        cron: "0 4 * * 0",
        prompt: "/security-audit",
    },
];

/// Ensure every always-on job exists. Idempotent: a job the operator edited
/// or disabled is left exactly as they left it — only ABSENT jobs are created.
pub(crate) async fn ensure_always_on_jobs(store: &Store, owner: &str) -> usize {
    let repository = store.scoped_to(owner);
    let mut created = 0usize;
    for job in ALWAYS_ON_JOBS {
        match repository.get_scheduled_job(job.id).await {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, job = job.id, "always-on job lookup failed");
                continue;
            }
        }
        let new_job = NewScheduledJob {
            id: job.id.to_string(),
            name: format!("[always-on] {}", job.name),
            prompt: job.prompt.to_string(),
            schedule: job.cron.to_string(),
            schedule_kind: "cron".to_string(),
            schedule_interval_seconds: None,
            schedule_instant: None,
            schedule_cron: Some(job.cron.to_string()),
            next_run_at: next_cron_run(job.cron),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
            owner_id: Some(owner.to_string()),
        };
        match repository.create_scheduled_job(&new_job).await {
            Ok(()) => {
                tracing::info!(job = job.id, "always-on job created");
                created += 1;
            }
            Err(error) => {
                tracing::warn!(%error, job = job.id, "always-on job creation failed");
            }
        }
    }
    created
}

/// The next run time for a daily cron, as RFC3339 — used for `next_run_at`.
fn next_cron_run(cron: &str) -> String {
    // The scheduler recomputes occurrences itself on every tick; a
    // conservative "today + 1 day at the given hour" stamp is enough for the
    // first claim. Parse the hour/minute from the 5-field expression when it
    // is the simple daily form, else default to now + 1 day.
    let fields: Vec<&str> = cron.split_whitespace().collect();
    let hour: u32 = fields
        .get(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(3);
    let minute: u32 = fields
        .first()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let now = chrono::Utc::now();
    let mut tomorrow = now + chrono::Duration::days(1);
    let candidate = now
        .date_naive()
        .and_hms_opt(hour, minute, 0)
        .map(|naive| chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(naive, chrono::Utc));
    if let Some(candidate) = candidate {
        if candidate > now {
            tomorrow = candidate;
        }
    }
    tomorrow.to_rfc3339()
}
