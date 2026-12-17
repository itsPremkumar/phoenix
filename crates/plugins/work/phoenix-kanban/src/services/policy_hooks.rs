//! Characterization of the policy differences between the two Kanban card
//! stores, as described in `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §3.2.
//!
//! This module is deliberately **inert**: it records the current behavior as
//! data and pure helpers so a future single card store can be configured to
//! reproduce either store exactly. Nothing here is wired into `KanbanService`
//! or the workspace projection yet; existing function bodies are untouched.
//!
//! Two sources are characterized:
//!
//! * the canonical `KanbanService` (`services/kanban_service.rs`), which does
//!   not enforce WIP limits at all, gates dependencies only when moving into
//!   `Review | Testing | Approval | Done`, accepts any assignee, generates
//!   `card-{uuid}` ids, and emits snake_case event kinds; and
//! * the company workspace card store (`phoenix-company-workspace`), which
//!   checks WIP on create/move (Done exempt, self excluded on move), gates
//!   dependencies on every move, validates assignees against known bots, reads
//!   `card-{seq}` legacy ids, and emits dotted event kinds such as
//!   `card.created`.

/// Which destination statuses trigger the dependency gate when a card moves.
///
/// Mirrors the two current implementations:
///
/// * [`DependencyGateSets::ReviewTestingApprovalDone`] is the canonical
///   `KanbanService::move_card` rule: dependencies are checked only when the
///   new status is `Review`, `Testing`, `Approval`, or `Done`. An unknown
///   dependency counts as satisfied there.
/// * [`DependencyGateSets::AllStatuses`] is the workspace card store rule:
///   every move checks the card's dependencies, regardless of target status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DependencyGateSets {
    /// Gate moves into `review`, `testing`, `approval`, or `done` only.
    #[default]
    ReviewTestingApprovalDone,
    /// Gate every move, whatever the target status.
    AllStatuses,
}

/// How an incoming event kind string is normalized for board-event storage.
///
/// The canonical `KanbanService` already emits snake_case kinds
/// (`card_created`, `card_moved`, `work_started`, …), so it leaves them alone.
/// The workspace store emits dotted kinds (`card.created`, `wip.updated`, …),
/// which must be translated before they are stored as board events. Only the
/// kind string is adapted: the event's audit payload and all other fields are
/// preserved verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventKindAdapter {
    /// Replace `.` with `_`, e.g. `card.created` -> `card_created`.
    #[default]
    DottedToSnake,
    /// Keep the kind exactly as supplied.
    Verbatim,
}

/// Policy options that distinguish the two card stores.
///
/// Defaults describe the **canonical `KanbanService`**; use
/// [`StorePolicyHooks::workspace_compatible`] to describe the workspace store.
/// All fields are inert until a future canonical store consults them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePolicyHooks {
    /// Check the target column's WIP limit when creating a card.
    ///
    /// The canonical store never checks, so this is `false` by default. The
    /// workspace store checks on create and rejects when the column is full.
    pub check_wip_create: bool,

    /// Check the target column's WIP limit when moving a card.
    ///
    /// The canonical store never checks, so this is `false` by default. The
    /// workspace store checks on every move (except into Done).
    pub check_wip_move: bool,

    /// Treat the `done` column as exempt from WIP limits.
    ///
    /// Inert while `check_wip_create`/`check_wip_move` are disabled; enabled
    /// by the workspace-compatible profile, which never limits Done.
    pub wip_done_exempt: bool,

    /// Do not count the card being moved against its target column's limit.
    ///
    /// Inert while `check_wip_move` is disabled; the workspace store excludes
    /// the moving card so a same-column move cannot fail its own limit.
    pub wip_exclude_self: bool,

    /// Target statuses whose moves must wait on unfinished dependencies.
    pub dependency_gate_sets: DependencyGateSets,

    /// Validate that an assignee is a known bot before saving the card.
    ///
    /// The canonical store accepts any assignee string; the workspace store
    /// returns `UnknownBot` for an unrecognized id.
    pub validate_assignee: bool,

    /// Read legacy `card-{seq}` ids in addition to `card-{uuid}` ids.
    ///
    /// Canonical cards use generated UUIDs; workspace projections use a
    /// per-board sequence, so the workspace-compatible profile enables this.
    pub legacy_card_id_reads: bool,

    /// Normalization applied to event kinds before storing board events.
    pub event_kind_adapter: EventKindAdapter,
}

impl Default for StorePolicyHooks {
    /// Current canonical `KanbanService` behavior: no WIP enforcement, the
    /// four-status dependency gate, no assignee validation, generated UUID
    /// ids, and snake_case event kinds stored verbatim.
    fn default() -> Self {
        Self {
            check_wip_create: false,
            check_wip_move: false,
            // Inert while WIP checks are disabled; the canonical service has
            // no WIP policy at all.
            wip_done_exempt: false,
            wip_exclude_self: false,
            dependency_gate_sets: DependencyGateSets::ReviewTestingApprovalDone,
            validate_assignee: false,
            legacy_card_id_reads: false,
            event_kind_adapter: EventKindAdapter::Verbatim,
        }
    }
}

impl StorePolicyHooks {
    /// Policy profile that reproduces the company workspace card store:
    /// WIP checks on create and move (Done exempt, moving card excluded),
    /// dependency checks on all moves, bot assignee validation, `card-{seq}`
    /// legacy reads, and dotted event kinds mapped to snake_case board events.
    /// Event payloads are not altered by the kind adapter.
    pub fn workspace_compatible() -> Self {
        Self {
            check_wip_create: true,
            check_wip_move: true,
            wip_done_exempt: true,
            wip_exclude_self: true,
            dependency_gate_sets: DependencyGateSets::AllStatuses,
            validate_assignee: true,
            legacy_card_id_reads: true,
            event_kind_adapter: EventKindAdapter::DottedToSnake,
        }
    }
}

/// Pure WIP admission check shared by a future create/move path.
///
/// * `count` is the number of cards currently counted in the target column.
/// * `limit` is the configured WIP limit for that column.
/// * `done_exempt` is `true` when the target is Done and the policy exempts
///   Done from WIP checks.
/// * `moving_is_self` is `true` when the card being moved is already included
///   in `count` and the policy excludes the moving card (`wip_exclude_self`);
///   one slot is then given back before comparing.
///
/// Returns `true` when the operation may proceed. The comparison is strict
/// (`count < limit`), so reaching the limit blocks the next card, and a zero
/// limit blocks everything except an exempt Done move.
pub fn wip_allows(count: usize, limit: usize, done_exempt: bool, moving_is_self: bool) -> bool {
    if done_exempt {
        return true;
    }
    let counted = if moving_is_self {
        count.saturating_sub(1)
    } else {
        count
    };
    counted < limit
}

/// Whether a dependency is satisfied by the canonical dependency gate.
///
/// `Some(true)` means the dependency card is `Done`; `Some(false)` means it is
/// still open. `None` means the dependency card could not be read, which the
/// canonical `KanbanService::move_card` deliberately treats as satisfied rather
/// than blocking the move on a dangling id.
pub fn dependency_satisfied(is_done: Option<bool>) -> bool {
    is_done.unwrap_or(true)
}

/// Whether a move into `status` must consult unfinished dependencies.
///
/// Statuses are the snake_case strings from `CardStatus::as_str()`. Unknown
/// statuses do not trigger the four-status gate, but are still gated by
/// [`DependencyGateSets::AllStatuses`].
pub fn dependency_blocks(set: DependencyGateSets, status: &str) -> bool {
    match set {
        DependencyGateSets::ReviewTestingApprovalDone => {
            matches!(status, "review" | "testing" | "approval" | "done")
        }
        DependencyGateSets::AllStatuses => true,
    }
}

/// Normalize an event kind according to `adapter`.
///
/// [`EventKindAdapter::DottedToSnake`] replaces only `.` with `_`
/// (`card.created` -> `card_created`); snake_case kinds are unchanged.
/// [`EventKindAdapter::Verbatim`] returns the kind unchanged. This function
/// touches only the kind string — audit payloads must be preserved by the
/// caller unchanged.
pub fn event_kind(kind: &str, adapter: EventKindAdapter) -> String {
    match adapter {
        EventKindAdapter::DottedToSnake => kind.replace('.', "_"),
        EventKindAdapter::Verbatim => kind.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_canonical_kanban_service() {
        let hooks = StorePolicyHooks::default();
        assert!(!hooks.check_wip_create);
        assert!(!hooks.check_wip_move);
        assert!(!hooks.wip_done_exempt);
        assert!(!hooks.wip_exclude_self);
        assert_eq!(
            hooks.dependency_gate_sets,
            DependencyGateSets::ReviewTestingApprovalDone
        );
        assert!(!hooks.validate_assignee);
        assert!(!hooks.legacy_card_id_reads);
        assert_eq!(hooks.event_kind_adapter, EventKindAdapter::Verbatim);
    }

    #[test]
    fn workspace_compatible_enables_workspace_store_behaviors() {
        let hooks = StorePolicyHooks::workspace_compatible();
        assert!(hooks.check_wip_create);
        assert!(hooks.check_wip_move);
        assert!(hooks.wip_done_exempt);
        assert!(hooks.wip_exclude_self);
        assert_eq!(hooks.dependency_gate_sets, DependencyGateSets::AllStatuses);
        assert!(hooks.validate_assignee);
        assert!(hooks.legacy_card_id_reads);
        assert_eq!(hooks.event_kind_adapter, EventKindAdapter::DottedToSnake);
    }

    #[test]
    fn wip_allows_uses_a_strict_limit() {
        assert!(wip_allows(0, 2, false, false));
        assert!(wip_allows(1, 2, false, false));
        assert!(!wip_allows(2, 2, false, false));
        assert!(!wip_allows(3, 2, false, false));
        assert!(!wip_allows(0, 0, false, false));
    }

    #[test]
    fn wip_allows_done_exempt_bypasses_the_limit() {
        assert!(wip_allows(99, 1, true, false));
        assert!(wip_allows(99, 0, true, false));
    }

    #[test]
    fn wip_allows_excludes_the_moving_card() {
        // A column at its limit still admits a card already counted there.
        assert!(!wip_allows(2, 2, false, false));
        assert!(wip_allows(2, 2, false, true));
        assert!(wip_allows(3, 3, false, true));
        // saturating_sub keeps an empty count safe.
        assert!(wip_allows(0, 1, false, true));
    }

    #[test]
    fn dependency_blocks_canonical_four_statuses() {
        let set = DependencyGateSets::ReviewTestingApprovalDone;
        for status in ["review", "testing", "approval", "done"] {
            assert!(dependency_blocks(set, status), "{status} must be gated");
        }
        for status in ["backlog", "todo", "ready", "in_progress", "blocked"] {
            assert!(
                !dependency_blocks(set, status),
                "{status} must not be gated"
            );
        }
        assert!(!dependency_blocks(set, "unknown"));
    }

    #[test]
    fn dependency_blocks_all_statuses() {
        let set = DependencyGateSets::AllStatuses;
        for status in [
            "backlog",
            "todo",
            "ready",
            "in_progress",
            "blocked",
            "review",
            "testing",
            "approval",
            "done",
            "unknown",
        ] {
            assert!(dependency_blocks(set, status), "{status} must be gated");
        }
    }

    #[test]
    fn event_kind_adapters_translate_only_dots() {
        assert_eq!(
            event_kind("card.created", EventKindAdapter::DottedToSnake),
            "card_created"
        );
        assert_eq!(
            event_kind("wip.limits.updated", EventKindAdapter::DottedToSnake),
            "wip_limits_updated"
        );
        assert_eq!(
            event_kind("card_created", EventKindAdapter::DottedToSnake),
            "card_created"
        );
        assert_eq!(
            event_kind("card.created", EventKindAdapter::Verbatim),
            "card.created"
        );
    }

    /// `wip_create_and_move_parity` (§3.2): the canonical profile never checks
    /// WIP; the workspace profile checks both paths but exempts Done and gives
    /// the moving card's own slot back.
    #[test]
    fn wip_create_and_move_parity_profiles() {
        let canonical = StorePolicyHooks::default();
        let workspace = StorePolicyHooks::workspace_compatible();
        assert!(!canonical.check_wip_create);
        assert!(!canonical.check_wip_move);
        assert!(workspace.check_wip_create);
        assert!(workspace.check_wip_move);

        // A column at its limit refuses a new card but still admits a move of
        // a card that is already counted in that column. The scenario is a
        // non-Done column, so the Done exemption must stay off: passing
        // `wip_done_exempt` here would exempt the check entirely.
        assert!(!wip_allows(2, 2, false, false));
        assert!(wip_allows(2, 2, false, workspace.wip_exclude_self));
        // Done is exempt for both create and move under the workspace profile.
        assert!(wip_allows(9, 1, workspace.wip_done_exempt, false));
        assert!(wip_allows(9, 1, workspace.wip_done_exempt, true));
    }

    #[test]
    fn dependency_satisfied_counts_a_missing_dependency_as_done() {
        assert!(
            dependency_satisfied(None),
            "dangling ids never block a move"
        );
        assert!(dependency_satisfied(Some(true)));
        assert!(!dependency_satisfied(Some(false)));
    }

    #[test]
    fn dependency_gate_parity_only_differs_outside_the_four_statuses() {
        for status in ["review", "testing", "approval", "done"] {
            assert_eq!(
                dependency_blocks(DependencyGateSets::ReviewTestingApprovalDone, status),
                dependency_blocks(DependencyGateSets::AllStatuses, status),
                "{status} is gated by both profiles"
            );
        }
        for status in [
            "backlog",
            "todo",
            "ready",
            "in_progress",
            "blocked",
            "custom",
        ] {
            assert!(!dependency_blocks(
                DependencyGateSets::ReviewTestingApprovalDone,
                status
            ));
            assert!(dependency_blocks(DependencyGateSets::AllStatuses, status));
        }
    }

    /// The kind adapter must not touch the audit payload: only `event_type`
    /// is normalized before the board event is stored.
    #[test]
    fn event_kind_adapter_preserves_the_audit_payload() {
        let mut event = crate::domain::BoardEvent::for_card(
            "card.created",
            "card-1",
            "operator",
            None,
            Some("review".into()),
            "Card created",
        );
        event.payload = serde_json::json!({"source": "workspace", "attempt": 2});
        let payload = event.payload.clone();
        let message = event.message.clone();
        event.event_type = event_kind(&event.event_type, EventKindAdapter::DottedToSnake);
        assert_eq!(event.event_type, "card_created");
        assert_eq!(event.payload, payload, "the audit payload is untouched");
        assert_eq!(event.message, message);
        assert_eq!(event.actor, "operator");
        assert_eq!(event.card_id.as_deref(), Some("card-1"));
    }

    #[test]
    fn legacy_card_id_reads_are_a_workspace_only_profile_flag() {
        assert!(!StorePolicyHooks::default().legacy_card_id_reads);
        assert!(StorePolicyHooks::workspace_compatible().legacy_card_id_reads);
    }
}
