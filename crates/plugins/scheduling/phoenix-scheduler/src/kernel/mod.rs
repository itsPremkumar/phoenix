//! Additive scheduler kernel surface.
//!
//! Phase 1 of the consolidation (see `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`
//! section 3.1) introduces type surfaces only. Nothing in this module changes a
//! running scheduler loop; the existing facades remain canonical until a later
//! phase.
//!
//! ## Phase-2 cutover (planned, not active)
//!
//! Phase 2 wires policy *values* into the existing facades without moving
//! behaviour: the automations `failure_backoff` facade now evaluates the kernel
//! B1 curve (`BackoffPolicy::EXPONENTIAL_30`), and `SchedulerConfig` /
//! `SchedulerSettings` convert into a `ClaimPolicy`. The cron `next_after`
//! implementations stay exactly where they are — `phoenix_scheduler_cron` for
//! the five-field IANA grammar and `automations::cron` for six-field seconds,
//! `L`, `+` and Sunday `0`/`7`. `SchedulerFeature` and its registry are inert
//! by default; no loop, router or plugin consults them yet. Cutover to the
//! kernel hooks is a later phase and requires the full equivalence suite,
//! route smoke and soak gates from §3.1 before any deletion.
//!
//! ## Sign-off decisions (master plan §6)
//!
//! 1. **Catch-up ON and OFF are both preserved — do not unify.** ON is the
//!    120-second grace with a 2-claim bound used by `SchedulerConfig`;
//!    OFF is the 3600-second grace with the orchestrator's 32-way bound.
//!    Both remain reachable through `From` conversions into `ClaimPolicy`.
//! 2. **`run_now` wording bug is pinned, not fixed.** The callers are told the
//!    job is "due now", while the implementation re-arms the next occurrence
//!    into the future before the current run executes (QA-122). The wording
//!    stays as-is during consolidation; `ManualMode` records the intent for a
//!    later, separately signed-off change.
//! 3. Plugin IDs and route prefixes are frozen in [`features`]:
//!    `phoenix.orchestration.scheduler` / `/api/plugins/phoenix.orchestration.scheduler/v1`
//!    and the compatibility alias `phoenix.automation.core` /
//!    `/api/plugins/phoenix.automation.core/v1`.
//! 4. The foreign `phoenix_orchestrator::scheduler::SchedulerSettings` type
//!    cannot be referenced here (the orchestrator depends on this crate), so
//!    its conversion is provided through the host-independent mirror in the
//!    crate root — marked PARTIAL for the cross-crate impl itself.

/// Dispatch request and receipt data.
pub mod dispatch;
/// Evaluation data for deciding which occurrences are due.
pub mod evaluate;
/// Canonical feature surface and its policy/context types.
pub mod features;
/// Job descriptor types.
pub mod job;
/// Pure retry/backoff data types and constructors.
pub mod retry;
/// Serializable trigger surface (`at`, `every`, `cron`).
pub mod schedule;
/// Supervisor state types.
pub mod supervisor;
/// Pure terminal/dead-letter data types and constructors.
pub mod terminal;
