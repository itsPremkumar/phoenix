#![forbid(unsafe_code)]
//! Shared route helpers extracted from phoenix-api so route crates can depend
//! on them without a cycle.

// resolve_owner is intentionally NOT defined here: the glob re-export
// of phoenix-api-kernel below carries the canonical implementation
// (which itself delegates to phoenix-agent::runs_surface).
pub use phoenix_api_kernel::*;

pub mod parity_helpers;

/// Additive error-profile seam is re-exported by the kernel glob above; the
/// obsolete `ErrorField` / `ResponseProfile` experiment is replaced by the
/// single canonical `ErrorProfile` / `map_error_with` / `unavailable_with`.
/// The full parity helper set stays available under `parity_helpers::*`.

/// Shared read-only permission check used by enterprise/parity route modules.
pub fn require_workflows_read(
    state: &AppState,
    principal: &Principal,
) -> Result<(), axum::response::Response> {
    require_permission(
        state,
        principal,
        phoenix_security::identity::Resource::Workflows,
        phoenix_security::identity::Action::Read,
    )
}

use axum::http::StatusCode;
use axum::response::Response;
use phoenix_core::{GoalId, TaskId};
use phoenix_storage_surrealdb::ApprovalRow;
use serde_json::{json, Value};
use std::str::FromStr;

pub fn approval_json(row: ApprovalRow) -> Value {
    json!({"id":row.id,"run_id":row.run_id,"thread_id":row.thread_id,"tool":row.tool,
        "call_id":row.call_id,"argument_digest":row.argument_digest,"risk":row.risk,
        "reason":row.reason,"state":row.state,"decision_scope":row.decision_scope,
        "created_at":row.created_at,
        "expires_at":row.expires_at,"decided_at":row.decided_at,"actor":row.actor})
}

pub fn parse_goal_task_ids(
    raw_goal_id: &str,
    raw_task_id: &str,
) -> Result<(GoalId, TaskId), Response> {
    let goal_id = GoalId::from_str(raw_goal_id)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid goal id"))?;
    let task_id = TaskId::from_str(raw_task_id)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid task id"))?;
    Ok((goal_id, task_id))
}

#[cfg(test)]
mod parity_reexport_contract_tests {
    use axum::http::StatusCode;
    use serde_json::json;

    // All 26 canonical functions/types must resolve through BOTH historical
    // paths. An unresolved import here is a compile failure by design.
    use crate::parity_helpers::{
        bad, browser_unavailable_body, conflict, created, error_body, event_json, journal,
        ledger_for, limit_from, load, map_error, map_error_with, mcp_ledger_for, mutate,
        mutate_and_journal, mutate_with_state, new_id, not_found, ok, owner, record_json,
        record_with_events_json, require_state, required_str, transition, unavailable,
        unavailable_with, unprocessable, validate_credential_reference, ErrorProfile,
    };
    use phoenix_api_kernel::parity_helpers::{
        bad as kernel_bad, browser_unavailable_body as kernel_browser_body,
        conflict as kernel_conflict, created as kernel_created, error_body as kernel_body,
        event_json as kernel_event_json, journal as kernel_journal, ledger_for as kernel_ledger,
        limit_from as kernel_limit, load as kernel_load, map_error as kernel_map_error,
        map_error_with as kernel_map_error_with, mcp_ledger_for as kernel_mcp_ledger,
        mutate as kernel_mutate, mutate_and_journal as kernel_mutate_and_journal,
        mutate_with_state as kernel_mutate_with_state, new_id as kernel_new_id,
        not_found as kernel_not_found, ok as kernel_ok, owner as kernel_owner,
        record_json as kernel_record_json,
        record_with_events_json as kernel_record_with_events_json,
        require_state as kernel_require_state, required_str as kernel_required_str,
        transition as kernel_transition, unavailable as kernel_unavailable,
        unavailable_with as kernel_unavailable_with, unprocessable as kernel_unprocessable,
        validate_credential_reference as kernel_validate_credential_reference,
        ErrorProfile as KernelErrorProfile,
    };

    /// Keeps every imported historical path live: each name above must
    /// resolve, and referencing it here proves it does without needing to be
    /// called. Types are checked through `type_name`.
    #[test]
    fn every_historical_path_resolves() {
        // Fix generic argument types in function pointers so new conversion
        // traits in dependencies cannot make the contract tuple ambiguous.
        let _ = (
            |message: &str| bad(message),
            |capability: &str, message: &str| browser_unavailable_body(capability, message),
            |message: &str| conflict(message),
            created,
            |profile: ErrorProfile, message: &str| error_body(profile, message),
            event_json,
            journal,
            ledger_for,
            limit_from,
            load,
            map_error,
            map_error_with,
            mcp_ledger_for,
            new_id,
            |what: &str| not_found(what),
            ok,
            owner,
            record_json,
            record_with_events_json,
            require_state,
            required_str,
            |message: &str| unavailable(message),
            |profile: ErrorProfile, message: &str| unavailable_with(profile, message),
            |message: &str| unprocessable(message),
            validate_credential_reference,
        );
        // Generic helpers are referenced fully instantiated so no type
        // inference is needed; `FnMut` is implemented by fn pointers.
        let _ = mutate::<fn(&mut serde_json::Value) -> Result<(), axum::response::Response>>;
        let _ =
            mutate_with_state::<fn(&mut serde_json::Value) -> Result<(), axum::response::Response>>;
        let _ = transition::<fn(&mut serde_json::Value) -> Result<(), axum::response::Response>>;
        let _ = mutate_and_journal::<
            fn(&mut serde_json::Value) -> Result<(), axum::response::Response>,
            fn(&serde_json::Value) -> serde_json::Value,
        >;
        // Functions whose argument is `impl Trait` are wrapped in a closure
        // that fixes the argument type: a bare fn item leaves the type
        // parameter unconstrained, and any new `Into<String>`/`AsRef<str>`
        // impl in the dependency graph would make the tuple ambiguous.
        let _ = (
            |message: &str| kernel_bad(message),
            |capability: &str, message: &str| kernel_browser_body(capability, message),
            |message: &str| kernel_conflict(message),
            kernel_created,
            |profile: KernelErrorProfile, message: &str| kernel_body(profile, message),
            kernel_event_json,
            kernel_journal,
            kernel_ledger,
            kernel_limit,
            kernel_load,
            kernel_map_error,
            kernel_map_error_with,
            kernel_mcp_ledger,
            kernel_new_id,
            |what: &str| kernel_not_found(what),
            kernel_ok,
            kernel_owner,
            kernel_record_json,
            kernel_record_with_events_json,
            kernel_require_state,
            kernel_required_str,
            |message: &str| kernel_unavailable(message),
            |profile: KernelErrorProfile, message: &str| {
                kernel_unavailable_with(profile, message)
            },
            |message: &str| kernel_unprocessable(message),
            kernel_validate_credential_reference,
        );
        let _ = kernel_mutate::<fn(&mut serde_json::Value) -> Result<(), axum::response::Response>>;
        let _ = kernel_mutate_with_state::<
            fn(&mut serde_json::Value) -> Result<(), axum::response::Response>,
        >;
        let _ =
            kernel_transition::<fn(&mut serde_json::Value) -> Result<(), axum::response::Response>>;
        let _ = kernel_mutate_and_journal::<
            fn(&mut serde_json::Value) -> Result<(), axum::response::Response>,
            fn(&serde_json::Value) -> serde_json::Value,
        >;
        let _ = std::any::type_name::<ErrorProfile>();
        let _ = std::any::type_name::<KernelErrorProfile>();
    }

    async fn body_json(response: axum::response::Response) -> serde_json::Value {
        let (_, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("read response body");
        serde_json::from_slice(&bytes).expect("response body is JSON")
    }

    #[tokio::test]
    async fn facade_and_kernel_paths_are_byte_identical() {
        let message = "the durable capability ledger is not configured";
        let via_facade = unavailable(message);
        let via_kernel = kernel_unavailable(message);
        assert_eq!(via_facade.status(), via_kernel.status());
        assert_eq!(body_json(via_facade).await, body_json(via_kernel).await);

        let response = unavailable(message);
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            body_json(response).await,
            json!({"error": message, "backend": "surrealdb", "durable": false})
        );
    }

    #[tokio::test]
    async fn every_parity_error_body_keeps_its_exact_shape_and_sentence() {
        let cases = [
            (
                bad("bad input"),
                StatusCode::BAD_REQUEST,
                json!({"error": "bad input"}),
            ),
            (
                not_found("task `t_1`"),
                StatusCode::NOT_FOUND,
                json!({"error": "task `t_1` not found"}),
            ),
            (
                conflict("version_conflict: expected 1"),
                StatusCode::CONFLICT,
                json!({"error": "version_conflict: expected 1"}),
            ),
            (
                unprocessable("nope"),
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({"error": "nope"}),
            ),
        ];
        for (response, status, body) in cases {
            assert_eq!(response.status(), status);
            assert_eq!(body_json(response).await, body);
        }

        let response = map_error(phoenix_core::PhoenixError::PermissionDenied(
            "denied".into(),
        ));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_json(response).await, json!({"error": "denied"}));

        let response = map_error(phoenix_core::PhoenixError::Invalid("oops".into()));
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body_json(response).await, json!({"error": "oops"}));
    }
}
