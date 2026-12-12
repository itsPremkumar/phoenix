//! EXPLAIN regression tests for the hot queries (Task 9).
//!
//! Every case is one of the top query shapes from
//! `docs/consolidation/audits/surrealdb-query-patterns.md`, run against the
//! isolated external SurrealDB service through
//! `powershell/tests/Run-IsolatedDbTests.ps1`. Each test seeds representative
//! rows and asserts the planner's `EXPLAIN` output names the index the plan
//! chose, so a future migration, index drop or query rewrite that turns a hot
//! lookup back into a table scan fails here instead of silently in production.
//!
//! No embedded engine and no production store: `SurrealEngine::open_isolated`
//! fails closed when `PHOENIX_TEST_SURREAL_ENDPOINT` is unset.
//!
//! One engine is shared by the cases: applying 113 migrations over the wire
//! dominates the runtime, and an EXPLAIN plan depends on the schema and the
//! predicate shape, not on how many rows another case seeded. Each case owns
//! its record ids so the shared database never has two rows with one key.

use phoenix_storage_surrealdb::{value, Param, SurrealEngine};

const OWNER: &str = "explain-owner";
const OTHER_OWNER: &str = "explain-other-owner";

async fn engine() -> &'static SurrealEngine {
    static ENGINE: tokio::sync::OnceCell<SurrealEngine> = tokio::sync::OnceCell::const_new();
    ENGINE
        .get_or_init(|| async {
            SurrealEngine::open_isolated()
                .await
                .expect("the isolated SurrealDB store opens and applies the schema")
        })
        .await
}

async fn seed(engine: &SurrealEngine, statement: &str, params: Vec<Param>) {
    engine
        .execute_with(statement, params)
        .await
        .expect("the fixture rows are accepted by the schema");
}

/// `EXPLAIN`s the query with the same binds the repository uses and asserts the
/// planner chose `index_name`. Returns the plan so a case can pin more of its
/// shape (for example that no `TableScan` node remains).
async fn assert_uses_index(
    engine: &SurrealEngine,
    query: &str,
    params: Vec<Param>,
    index_name: &str,
) -> String {
    let plan: String = engine
        .query_with(&format!("EXPLAIN {query}"), params)
        .await
        .expect("EXPLAIN answers")
        .into_iter()
        .next()
        .expect("EXPLAIN returns one plan");
    assert!(
        plan.contains(index_name),
        "expected the plan to use `{index_name}`, got: {plan}"
    );
    plan
}

#[tokio::test]
async fn run_list_uses_the_owner_created_index() {
    let engine = engine().await;
    // run_repository.rs: `SELECT * FROM run WHERE owner_id = $owner ORDER BY
    // created_at DESC LIMIT $limit`.
    seed(
        engine,
        "CREATE run:explain_list_a CONTENT { record_id: 'explain_list_a', owner_id: $owner, state: 'completed', created_at: time::now(), started_at: time::now() };
         CREATE run:explain_list_b CONTENT { record_id: 'explain_list_b', owner_id: $owner, state: 'running', created_at: time::now(), started_at: time::now() };
         CREATE run:explain_list_c CONTENT { record_id: 'explain_list_c', owner_id: $other, state: 'running', created_at: time::now(), started_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM run WHERE owner_id = $owner ORDER BY created_at DESC LIMIT $limit;",
        vec![("owner", value(OWNER)), ("limit", value(50))],
        "run_owner_created",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "the run list must not fall back to a table scan: {plan}"
    );
}

#[tokio::test]
async fn thread_list_uses_the_owner_created_index() {
    let engine = engine().await;
    // core.rs `list_threads_page`: owner partition ordered by created_at.
    //
    // The 0004 thread DDL lives in statement group 1, which is registered as a
    // data-backfill group (`migrations::DATA_BACKFILL_GROUPS` contains `(4, 1)`
    // because of its `UPDATE thread SET history_seq = 0`), so a boot-only store
    // has only the `owner_id` field that 0110 re-adds. Seed what the boot
    // schema accepts; the plan is what this case pins.
    seed(
        engine,
        "CREATE thread:explain_list_a CONTENT { owner_id: $owner };
         CREATE thread:explain_list_b CONTENT { owner_id: $owner };
         CREATE thread:explain_list_c CONTENT { owner_id: $other };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM thread WHERE owner_id = $owner ORDER BY created_at DESC, id DESC LIMIT $limit START $offset;",
        vec![
            ("owner", value(OWNER)),
            ("limit", value(50)),
            ("offset", value(0)),
        ],
        "thread_owner_created",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "the thread list must not fall back to a table scan: {plan}"
    );
}

#[tokio::test]
async fn messages_by_thread_use_the_thread_owner_created_index() {
    let engine = engine().await;
    // core.rs `list_messages_for_owner`: thread read scoped by owner.
    seed(
        engine,
        "CREATE thread:explain_messages CONTENT { owner_id: $owner };
         CREATE message:explain_msg_a CONTENT { record_id: 'explain_msg_a', owner_id: $owner, thread_id: thread:explain_messages, role: 'user', parts: 'first', created_at: time::now() };
         CREATE message:explain_msg_b CONTENT { record_id: 'explain_msg_b', owner_id: $owner, thread_id: thread:explain_messages, role: 'assistant', parts: 'second', created_at: time::now() };",
        vec![("owner", value(OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM message WHERE thread_id = $thread AND owner_id = $owner \
         AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) \
         ORDER BY created_at ASC LIMIT $limit;",
        vec![
            (
                "thread",
                value(surrealdb::types::RecordId::new("thread", "explain_messages")),
            ),
            ("thread_id", value("explain_messages")),
            ("owner", value(OWNER)),
            ("limit", value(100)),
        ],
        "message_thread_owner_created",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "reading a thread's messages must not fall back to a table scan: {plan}"
    );
}

#[tokio::test]
async fn task_claim_candidates_use_an_owner_state_index() {
    let engine = engine().await;
    // core.rs claim loop: ready candidates for one owner. The planner picks
    // `task_assignee` (owner prefix) rather than `task_proactive_stall_scan_v2`
    // for this shape; what matters is that the owner partition is scanned by
    // an index, never the whole table.
    seed(
        engine,
        "CREATE task:explain_claim_a CONTENT { record_id: 'explain_claim_a', owner_id: $owner, title: 'ready', state: 'pending', priority: 2, created_at: time::now(), updated_at: time::now() };
         CREATE task:explain_claim_b CONTENT { record_id: 'explain_claim_b', owner_id: $owner, title: 'retrying', state: 'retrying', priority: 1, created_at: time::now(), updated_at: time::now() };
         CREATE task:explain_claim_c CONTENT { record_id: 'explain_claim_c', owner_id: $other, title: 'other owner', state: 'pending', created_at: time::now(), updated_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT *, priority ?? 0 AS priority, attempt ?? 0 AS attempt, max_attempts ?? 1 AS max_attempts, \
         cancel_requested ?? false AS cancel_requested, tokens_in ?? 0 AS tokens_in, tokens_out ?? 0 AS tokens_out, \
         cost_micros ?? 0 AS cost_micros FROM task WHERE owner_id = $owner AND goal_id.state = 'active' \
         AND state IN ['pending','ready','waiting_dependency','retrying'] AND (cancel_requested ?? false) = false \
         AND (attempt ?? 0) < (max_attempts ?? 1) ORDER BY priority DESC, created_at ASC LIMIT 64;",
        vec![("owner", value(OWNER))],
        "task_assignee",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "claiming a task must not scan the whole task table: {plan}"
    );
}

#[tokio::test]
async fn per_bot_usage_rollup_uses_the_usage_owner_created_index() {
    let engine = engine().await;
    // bot_repository.rs `bot_usage_totals`: aggregate over one bot's runs. The
    // outer scan is owner-leading on usage_record; the run subquery is
    // owner-leading on run. 0107 dropped the shorter `usage_record_owner_run`.
    seed(
        engine,
        "CREATE run:explain_usage CONTENT { record_id: 'explain_usage', owner_id: $owner, agent_id: 'explain-bot', state: 'completed', created_at: time::now(), started_at: time::now() };
         CREATE usage_record:explain_usage_a CONTENT { record_id: 'explain_usage_a', owner_id: $owner, run_id: 'explain_usage', provider: 'p', model: 'm', tokens_in: 10, tokens_out: 5, created_at: time::now() };
         CREATE usage_record:explain_usage_b CONTENT { record_id: 'explain_usage_b', owner_id: $owner, run_id: 'explain_usage', provider: 'p', model: 'm', tokens_in: 3, tokens_out: 2, created_at: time::now() };",
        vec![("owner", value(OWNER))],
    )
    .await;

    assert_uses_index(
        engine,
        "SELECT count() AS runs, math::sum(tokens_in) AS input_tokens, math::sum(tokens_out) AS output_tokens, \
         math::sum(cost_micros) AS cost_micros FROM usage_record \
         WHERE owner_id = $owner AND run_id IN (SELECT VALUE record_id FROM run WHERE owner_id = $owner AND agent_id = $bot_id) \
         GROUP ALL;",
        vec![
            ("owner", value(OWNER)),
            ("bot_id", value("explain-bot".to_string())),
        ],
        "usage_record_owner_created",
    )
    .await;
}

#[tokio::test]
async fn lexical_memory_recall_uses_the_full_text_index() {
    let engine = engine().await;
    // memory.rs `LEXICAL_RECALL`: the lexical arm of hybrid recall.
    seed(
        engine,
        "CREATE memory_item:explain_recall_a CONTENT { record_id: 'explain_recall_a', owner_id: $owner, memory_type: 'semantic', scope: 'global', content: 'ferrous magnetic alloy', state: 'active', created_at: time::now(), updated_at: time::now() };
         CREATE memory_item:explain_recall_b CONTENT { record_id: 'explain_recall_b', owner_id: $owner, memory_type: 'semantic', scope: 'global', content: 'colonial maritime trade', state: 'active', created_at: time::now(), updated_at: time::now() };",
        vec![("owner", value(OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT record_id AS id, search::score(0) AS bm25 FROM memory_item \
         WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND state = 'active' AND search_text @0@ $q \
         ORDER BY bm25 DESC LIMIT $pool;",
        vec![
            ("owner", value(OWNER)),
            ("all_scopes", value(true)),
            ("scope", value("global")),
            ("q", value("ferrous")),
            ("pool", value(20)),
        ],
        "memory_item_fts",
    )
    .await;
    assert!(
        plan.contains("FullTextScan"),
        "lexical recall must be a full-text scan: {plan}"
    );
}

#[tokio::test]
async fn audit_cursor_uses_the_owner_seq_index() {
    let engine = engine().await;
    // audit_repository.rs: owner-scoped cursor over the audit log.
    seed(
        engine,
        "CREATE audit_event:explain_audit_a CONTENT { record_id: 'explain_audit_a', owner_id: $owner, outcome: 'ok', subject: 'run', created_at: time::now(), seq: 1, kind: 'run.start', action: 'start', actor: 'user', actor_id: 'u1', summary: 'started', source_id: 'src', source_sequence: 1 };
         CREATE audit_event:explain_audit_b CONTENT { record_id: 'explain_audit_b', owner_id: $owner, outcome: 'ok', subject: 'run', created_at: time::now(), seq: 2, kind: 'run.end', action: 'end', actor: 'user', actor_id: 'u1', summary: 'ended', source_id: 'src', source_sequence: 2 };
         CREATE audit_event:explain_audit_c CONTENT { record_id: 'explain_audit_c', owner_id: $other, outcome: 'ok', subject: 'run', created_at: time::now(), seq: 3, kind: 'run.end', action: 'end', actor: 'user', actor_id: 'u1', summary: 'ended', source_id: 'src', source_sequence: 3 };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM audit_event WHERE owner_id = $owner AND seq > $after AND ($kind = NONE OR kind = $kind) \
         ORDER BY seq ASC LIMIT $limit;",
        vec![
            ("owner", value(OWNER)),
            ("after", value(0)),
            ("kind", value(surrealdb::types::Value::None)),
            ("limit", value(100)),
        ],
        "audit_event_owner_seq",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "the audit cursor must not scan the whole audit log: {plan}"
    );
}

#[tokio::test]
async fn proactive_inbox_uses_the_owner_updated_index() {
    let engine = engine().await;
    // proactive_repository.rs: the owner inbox ordered by updated_at.
    seed(
        engine,
        "CREATE proactive_signal_inbox:explain_inbox_a CONTENT { record_id: 'explain_inbox_a', owner_id: $owner, source: 'watch', source_event_id: 'e1', input_json: '{}', status: 'queued', attempts: 0, cycle_attempts: 0, retry_cycles: 0, available_at: time::now(), created_at: time::now(), updated_at: time::now() };
         CREATE proactive_signal_inbox:explain_inbox_b CONTENT { record_id: 'explain_inbox_b', owner_id: $owner, source: 'watch', source_event_id: 'e2', input_json: '{}', status: 'done', attempts: 1, cycle_attempts: 1, retry_cycles: 0, available_at: time::now(), created_at: time::now(), updated_at: time::now() };
         CREATE proactive_signal_inbox:explain_inbox_c CONTENT { record_id: 'explain_inbox_c', owner_id: $other, source: 'watch', source_event_id: 'e3', input_json: '{}', status: 'queued', attempts: 0, cycle_attempts: 0, retry_cycles: 0, available_at: time::now(), created_at: time::now(), updated_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM proactive_signal_inbox WHERE owner_id = $owner AND ($status = NONE OR status = $status) \
         ORDER BY updated_at DESC LIMIT $limit;",
        vec![
            ("owner", value(OWNER)),
            ("status", value(surrealdb::types::Value::None)),
            ("limit", value(50)),
        ],
        "proactive_signal_inbox_owner_updated",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "the proactive inbox must not scan every owner's signals: {plan}"
    );
}

#[tokio::test]
async fn agent_message_inbox_uses_an_owner_leading_index() {
    let engine = engine().await;
    // agent_message_repository.rs: the unread inbox for one bot. The planner
    // picks `agent_message_group` (owner prefix) for this OR-heavy shape; the
    // regression this pins is the owner-leading index scan, not a table scan.
    seed(
        engine,
        "CREATE agent_message:explain_inbox_a CONTENT { record_id: 'explain_inbox_a', owner_id: $owner, from_bot: bot:explain_a, to_bot: bot:explain_b, kind: 'note', content: 'hello', status: 'unread', created_at: time::now() };
         CREATE agent_message:explain_inbox_b CONTENT { record_id: 'explain_inbox_b', owner_id: $owner, from_bot: bot:explain_b, to_bot: bot:explain_a, kind: 'note', content: 'reply', status: 'read', created_at: time::now() };
         CREATE agent_message:explain_inbox_c CONTENT { record_id: 'explain_inbox_c', owner_id: $other, from_bot: bot:explain_a, to_bot: bot:explain_b, kind: 'note', content: 'other owner', status: 'unread', created_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM agent_message WHERE owner_id = $owner AND from_bot != $bot \
         AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN (SELECT VALUE in FROM swarm_member WHERE out = $bot AND in.owner_id = $owner))) \
         AND ($unread = false OR status = 'unread') ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
        vec![
            ("owner", value(OWNER)),
            ("bot", value(surrealdb::types::RecordId::new("bot", "explain_b"))),
            ("unread", value(true)),
            ("limit", value(50)),
        ],
        "agent_message_group",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "the agent inbox must not scan every agent message: {plan}"
    );
}

#[tokio::test]
async fn graph_entity_lookup_uses_the_workspace_name_index() {
    let engine = engine().await;
    // graph_repository.rs `find_entity`: owner + workspace + normalized name.
    seed(
        engine,
        "CREATE graph_entity:explain_graph_a CONTENT { entity_id: 'explain_graph_a', owner_id: $owner, workspace: 'default', name: 'Ferrous Alloy', normalized_name: 'ferrous alloy', entity_type: 'concept', created_at: time::now(), updated_at: time::now() };
         CREATE graph_entity:explain_graph_b CONTENT { entity_id: 'explain_graph_b', owner_id: $owner, workspace: 'default', name: 'Maritime Trade', normalized_name: 'maritime trade', entity_type: 'concept', created_at: time::now(), updated_at: time::now() };
         CREATE graph_entity:explain_graph_c CONTENT { entity_id: 'explain_graph_c', owner_id: $other, workspace: 'default', name: 'Ferrous Alloy', normalized_name: 'ferrous alloy', entity_type: 'concept', created_at: time::now(), updated_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let plan = assert_uses_index(
        engine,
        "SELECT * FROM graph_entity WHERE owner_id = $owner AND workspace = $ws AND normalized_name = $name LIMIT 1;",
        vec![
            ("owner", value(OWNER)),
            ("ws", value("default")),
            ("name", value("ferrous alloy")),
        ],
        "graph_entity_name",
    )
    .await;
    assert!(
        !plan.contains("TableScan"),
        "a graph entity lookup must not scan the workspace: {plan}"
    );
}
