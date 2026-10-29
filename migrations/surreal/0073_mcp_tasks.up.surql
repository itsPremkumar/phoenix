-- 0073_mcp_tasks (up)
-- Durable handles for remote MCP tasks that continue after an agent turn ends.
-- Idempotent schema; it does not migrate or rewrite existing Phoenix data.

DEFINE TABLE IF NOT EXISTS mcp_task SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS run_id ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS server_id ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS driver_name ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS remote_task_id ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS task_name ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS poll_tool ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS cancel_tool ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS result_json ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS result_preview ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS result_truncated ON TABLE mcp_task TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS result_artifact_json ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS input_required_json ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS driver_data_json ON TABLE mcp_task TYPE string DEFAULT '{}';
DEFINE FIELD IF NOT EXISTS error ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE mcp_task TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS last_polled_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS last_poll_error ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS poll_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS consecutive_poll_error_count ON TABLE mcp_task TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS next_poll_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS cancel_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS last_cancel_error ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS next_cancel_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_status ON TABLE mcp_task TYPE string DEFAULT 'none';
DEFINE FIELD IF NOT EXISTS notification_error ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS lease_expires_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS completed_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE mcp_task TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE mcp_task TYPE string;
DEFINE INDEX IF NOT EXISTS mcp_task_owner_thread ON TABLE mcp_task FIELDS owner_id, thread_id, created_at;
DEFINE INDEX IF NOT EXISTS mcp_task_owner_record ON TABLE mcp_task FIELDS owner_id, record_id UNIQUE;
DEFINE INDEX IF NOT EXISTS mcp_task_poll_scan ON TABLE mcp_task FIELDS status, updated_at;
DEFINE INDEX IF NOT EXISTS mcp_task_poll_due ON TABLE mcp_task FIELDS status, next_poll_at;
DEFINE INDEX IF NOT EXISTS mcp_task_cancel_scan ON TABLE mcp_task FIELDS cancel_requested, next_cancel_at;
