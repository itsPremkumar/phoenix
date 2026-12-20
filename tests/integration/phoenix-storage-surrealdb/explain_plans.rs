//! EXPLAIN regression tests for the hot queries (Task 9).
//!
//! Every case is one of the hot query shapes from
//! `docs/consolidation/audits/surrealdb-query-patterns.md`, run against the
//! isolated external SurrealDB service through
//! `powershell/tests/Run-IsolatedDbTests.ps1`. Each case seeds representative
//! rows and asserts the planner's `EXPLAIN` output names the index the plan
//! chose, so a future migration, index drop or query rewrite that turns a hot
//! lookup back into a table scan fails here instead of silently in production.
//!
//! No embedded engine and no production store: `SurrealEngine::open_isolated`
//! fails closed when `PHOENIX_TEST_SURREAL_ENDPOINT` is unset.
//!
//! All cases share one engine inside one `#[tokio::test]`: applying the
//! migrations over the wire dominates the runtime, and the engine's connection
//! task belongs to the tokio runtime that opened it - a second test runtime
//! would tear the shared connection down when it finishes. Each case owns its
//! record ids, so the shared database never has two rows with one key.

use phoenix_storage_surrealdb::{value, Param, SurrealEngine};

const OWNER: &str = "explain-owner";
const OTHER_OWNER: &str = "explain-other-owner";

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

fn assert_no_table_scan(plan: &str) {
    assert!(
        !plan.contains("TableScan"),
        "a hot query must not fall back to a table scan: {plan}"
    );
}

/// run_repository.rs: `SELECT * FROM run WHERE owner_id = $owner ORDER BY
/// created_at DESC LIMIT $limit`.
async fn case_run_list(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// core.rs `list_threads_page`: owner partition ordered by created_at.
///
/// The 0004 thread DDL lives in statement group 1, which is registered as a
/// data-backfill group (`migrations::DATA_BACKFILL_GROUPS` contains `(4, 1)`
/// because of its `UPDATE thread SET history_seq = 0`). Later migrations
/// reapply the required timestamps, so seed those fields while pinning the
/// query plan.
async fn case_thread_list(engine: &SurrealEngine) {
    seed(
        engine,
        "CREATE thread:explain_list_a CONTENT { record_id: 'explain_list_a', owner_id: $owner, mode: 'chat', created_at: time::now(), updated_at: time::now(), history_seq: 0 };
         CREATE thread:explain_list_b CONTENT { record_id: 'explain_list_b', owner_id: $owner, mode: 'chat', created_at: time::now(), updated_at: time::now(), history_seq: 0 };
         CREATE thread:explain_list_c CONTENT { record_id: 'explain_list_c', owner_id: $other, mode: 'chat', created_at: time::now(), updated_at: time::now(), history_seq: 0 };",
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
    assert_no_table_scan(&plan);
}

/// core.rs `list_messages_for_owner`: thread read scoped by owner.
async fn case_messages_by_thread(engine: &SurrealEngine) {
    seed(
        engine,
        "CREATE thread:explain_messages CONTENT { record_id: 'explain_messages', owner_id: $owner, mode: 'chat', created_at: time::now(), updated_at: time::now(), history_seq: 0 };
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
    assert_no_table_scan(&plan);
}

/// session_search.rs: the two bounded owner-scoped reads used for each summary
/// batch, with the aggregate staying on the thread/owner/created index.
async fn case_session_summary_batch(engine: &SurrealEngine) {
    seed(
        engine,
        "CREATE thread:explain_summary_a CONTENT { record_id: 'explain_summary_a', owner_id: $owner, title: 'first', workspace: 'workspace', created_at: time::now(), updated_at: time::now() };
         CREATE thread:explain_summary_b CONTENT { record_id: 'explain_summary_b', owner_id: $owner, title: 'second', workspace: 'workspace', created_at: time::now(), updated_at: time::now() };
         CREATE thread:explain_summary_other CONTENT { record_id: 'explain_summary_other', owner_id: $other, title: 'other', workspace: 'workspace', created_at: time::now(), updated_at: time::now() };
         CREATE message:explain_summary_msg_a CONTENT { record_id: 'explain_summary_msg_a', owner_id: $owner, thread_id: thread:explain_summary_a, role: 'user', parts: 'first', created_at: time::now() };
         CREATE message:explain_summary_msg_b CONTENT { record_id: 'explain_summary_msg_b', owner_id: $owner, thread_id: thread:explain_summary_b, role: 'assistant', parts: 'second', created_at: time::now() };",
        vec![("owner", value(OWNER)), ("other", value(OTHER_OWNER))],
    )
    .await;

    let thread_plan = assert_uses_index(
        engine,
        "SELECT record_id, title, workspace, updated_at FROM thread WITH INDEX thread_owner_record \
         WHERE owner_id = $owner AND record_id IN $thread_ids;",
        vec![
            ("owner", value(OWNER)),
            (
                "thread_ids",
                value(vec!["explain_summary_a", "explain_summary_b"]),
            ),
        ],
        "thread_owner_record",
    )
    .await;
    assert_no_table_scan(&thread_plan);

    let message_plan = assert_uses_index(
        engine,
        "SELECT thread_id, count() AS count, time::max(created_at) AS last_message_at \
         FROM message WITH INDEX message_thread_owner_created \
         WHERE owner_id = $owner AND thread_id IN $threads \
         GROUP BY thread_id;",
        vec![
            ("owner", value(OWNER)),
            (
                "threads",
                value(vec![
                    surrealdb::types::RecordId::new("thread", "explain_summary_a"),
                    surrealdb::types::RecordId::new("thread", "explain_summary_b"),
                ]),
            ),
        ],
        "message_thread_owner_created",
    )
    .await;
    assert_no_table_scan(&message_plan);

    let before_plan = assert_uses_index(
        engine,
        "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
         WHERE owner_id = $owner AND thread_id = $thread \
         AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) \
         AND (created_at < $created_at OR (created_at = $created_at AND record_id < $record_id)) \
         ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
        vec![
            (
                "thread",
                value(surrealdb::types::RecordId::new(
                    "thread",
                    "explain_messages",
                )),
            ),
            ("thread_id", value("explain_messages")),
            ("owner", value(OWNER)),
            ("created_at", value(surrealdb::types::Datetime::now())),
            ("record_id", value("explain_msg_b")),
            ("limit", value(10)),
        ],
        "message_thread_owner_created",
    )
    .await;
    assert_no_table_scan(&before_plan);

    let after_plan = assert_uses_index(
        engine,
        "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
         WHERE owner_id = $owner AND thread_id = $thread \
         AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) \
         AND (created_at > $created_at OR (created_at = $created_at AND record_id > $record_id)) \
         ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
        vec![
            (
                "thread",
                value(surrealdb::types::RecordId::new(
                    "thread",
                    "explain_messages",
                )),
            ),
            ("thread_id", value("explain_messages")),
            ("owner", value(OWNER)),
            ("created_at", value(surrealdb::types::Datetime::now())),
            ("record_id", value("explain_msg_b")),
            ("limit", value(10)),
        ],
        "message_thread_owner_created",
    )
    .await;
    assert_no_table_scan(&after_plan);
}

/// core.rs claim loop: ready candidates for one owner. The planner picks
/// `task_assignee` (owner prefix) rather than `task_proactive_stall_scan_v2`
/// for this shape; what matters is that the owner partition is scanned by an
/// index, never the whole table.
async fn case_task_claim(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// bot_repository.rs `bot_usage_totals`: aggregate over one bot's runs. The
/// outer scan is owner-leading on usage_record; the run subquery is
/// owner-leading on run. 0107 dropped the shorter `usage_record_owner_run`.
async fn case_usage_rollup(engine: &SurrealEngine) {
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

/// memory.rs `LEXICAL_RECALL`: the lexical arm of hybrid recall.
async fn case_memory_recall(engine: &SurrealEngine) {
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

/// audit_repository.rs: owner-scoped cursor over the audit log.
async fn case_audit_cursor(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// proactive_repository.rs: the owner inbox ordered by updated_at.
async fn case_proactive_inbox(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// agent_message_repository.rs: the unread inbox for one bot. The planner
/// picks `agent_message_group` (owner prefix) for this OR-heavy shape; the
/// regression this pins is the owner-leading index scan, not a table scan.
async fn case_agent_message_inbox(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// graph_repository.rs `find_entity`: owner + workspace + normalized name.
async fn case_graph_lookup(engine: &SurrealEngine) {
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
    assert_no_table_scan(&plan);
}

/// Point reads: the record-key shape (`WHERE id = $id`, bound with a
/// `RecordId`) returns the same row as the legacy `record_id` filter, keeps the
/// owner fence and the missing-key contract, and the planner addresses it by
/// record key instead of a secondary index.
async fn point_reads_by_record_key_return_the_same_row_as_record_id_filters(
    engine: &SurrealEngine,
) {
    // The boot-only store defers 0004 group 1 (the thread DDL) to the release
    // step, so `thread` has only the fields 0110 re-adds. `record_id` is what
    // every repository write stores; define it (optional, because earlier
    // cases seed owner-only rows) so both shapes address the same row here.
    seed(
        engine,
        "DEFINE FIELD IF NOT EXISTS record_id ON thread TYPE option<string>;",
        vec![],
    )
    .await;
    seed(
        engine,
        "CREATE thread:explain_point CONTENT { record_id: 'explain_point', owner_id: $owner, mode: 'chat', created_at: time::now(), updated_at: time::now(), history_seq: 0 };
         CREATE run:explain_point CONTENT { record_id: 'explain_point', owner_id: $owner, state: 'completed', created_at: time::now(), started_at: time::now() };
         CREATE memory_item:explain_point CONTENT { record_id: 'explain_point', owner_id: $owner, memory_type: 'semantic', scope: 'global', content: 'ferrous magnetic alloy', state: 'active', created_at: time::now(), updated_at: time::now() };
         CREATE memory_vector:explain_point CONTENT { record_id: 'explain_point', owner_id: $owner, scope: 'global', embedding: array::repeat(0.1, 384), embedding_dim: 384, embedding_model: 'm', updated_at: time::now() };",
        vec![("owner", value(OWNER))],
    )
    .await;

    for table in ["thread", "run", "memory_item", "memory_vector"] {
        let key = surrealdb::types::RecordId::new(table, "explain_point");
        let by_record_id: Vec<surrealdb::types::RecordId> = engine
            .query_with(
                &format!(
                    "SELECT VALUE id FROM {table} WHERE record_id = $id AND owner_id = $owner LIMIT 1;"
                ),
                vec![("id", value("explain_point")), ("owner", value(OWNER))],
            )
            .await
            .expect("the legacy point read answers");
        let by_record_key: Vec<surrealdb::types::RecordId> = engine
            .query_with(
                &format!(
                    "SELECT VALUE id FROM {table} WHERE id = $id AND owner_id = $owner LIMIT 1;"
                ),
                vec![("id", value(key.clone())), ("owner", value(OWNER))],
            )
            .await
            .expect("the record-key point read answers");
        assert_eq!(
            by_record_id, by_record_key,
            "{table}: both point-read shapes must return the same row"
        );
        assert_eq!(
            by_record_key,
            vec![key.clone()],
            "{table}: the seeded row is found by its record key"
        );

        let foreign_owner: Vec<surrealdb::types::RecordId> = engine
            .query_with(
                &format!(
                    "SELECT VALUE id FROM {table} WHERE id = $id AND owner_id = $owner LIMIT 1;"
                ),
                vec![("id", value(key.clone())), ("owner", value(OTHER_OWNER))],
            )
            .await
            .expect("the owner-fenced point read answers");
        assert!(
            foreign_owner.is_empty(),
            "{table}: the owner fence still applies to the record-key shape"
        );

        let missing: Vec<surrealdb::types::RecordId> = engine
            .query_with(
                &format!(
                    "SELECT VALUE id FROM {table} WHERE id = $id AND owner_id = $owner LIMIT 1;"
                ),
                vec![
                    (
                        "id",
                        value(surrealdb::types::RecordId::new(table, "explain_missing")),
                    ),
                    ("owner", value(OWNER)),
                ],
            )
            .await
            .expect("a missing key is not an error");
        assert!(
            missing.is_empty(),
            "{table}: a missing key reads as none, not an error"
        );

        let plan: String = engine
            .query_with(
                &format!(
                    "EXPLAIN SELECT * FROM {table} WHERE id = $id AND owner_id = $owner LIMIT 1;"
                ),
                vec![("id", value(key)), ("owner", value(OWNER))],
            )
            .await
            .expect("EXPLAIN answers")
            .into_iter()
            .next()
            .expect("EXPLAIN returns one plan");
        assert_no_table_scan(&plan);
        assert!(
            plan.contains("RecordIdScan"),
            "{table}: the point read must address the record key, got: {plan}"
        );
    }
}

/// The tracked hot query shapes from the query-pattern audit, all against one
/// isolated store. A case that starts scanning fails with the plan text.
#[tokio::test]
async fn hot_queries_are_planned_as_index_scans() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("the isolated SurrealDB store opens and applies the schema");
    let engine = &engine;

    case_run_list(engine).await;
    case_thread_list(engine).await;
    case_messages_by_thread(engine).await;
    case_session_summary_batch(engine).await;
    case_task_claim(engine).await;
    case_usage_rollup(engine).await;
    case_memory_recall(engine).await;
    case_audit_cursor(engine).await;
    case_proactive_inbox(engine).await;
    case_agent_message_inbox(engine).await;
    case_graph_lookup(engine).await;
    point_reads_by_record_key_return_the_same_row_as_record_id_filters(engine).await;
}
