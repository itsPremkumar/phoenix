//! Pure decision rules for the GitHub integration
//! (plan §5.B B7 — "PR claim/observe rules + CI fingerprint triggers").
//!
//! Everything in this module is **pure logic**: it takes snapshots of the
//! outside world ([`pull::PullRef`], [`ci::CiSnapshot`]) and returns
//! decisions. It performs no network I/O — GitHub API calls, webhook
//! receipt, and polling belong to the future GitHub *source plugin*
//! (`superagent.integrations.github`, plan §5.D D1/D2), which maps native
//! payloads onto these snapshot types and turns the decisions emitted here
//! into [`crate::sources::Trigger`]s, effects, and notices.
//!
//! Split:
//!
//! * [`pull`] — whether a PR belongs to a ticket (the claim rules), and what
//!   a PR's close means for the ticket (the inputs of the B1 artifact-close
//!   rule).
//! * [`ci`] — CI fingerprint triggers: the failing-checks fingerprint,
//!   baseline stepping, and the recovery rule ("recovery reports once when
//!   all pass").
//!
//! The module name matches the plan's config namespace on purpose: source
//! plugin instances live under `superagent.integrations.<id>`, so the shared
//! decision layer for them lives here.

pub mod ci;
pub mod pull;
