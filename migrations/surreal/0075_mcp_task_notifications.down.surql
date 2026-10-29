-- 0075_mcp_task_notifications (down)
-- Removes delivery metadata only. Existing MCP task records and inbox notices remain.
REMOVE INDEX IF EXISTS mcp_task_notification_due ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_dispatch_attempt ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_capacity_wait_count ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_lease_expires_at ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_lease_owner ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_next_at ON TABLE mcp_task;
REMOVE FIELD IF EXISTS notification_run_id ON TABLE mcp_task;
