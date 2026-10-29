-- 0075_mcp_task_notifications (up)
-- Durable Agent-run delivery state for terminal ordinary-MCP task updates.
-- Existing rows are preserved; legacy terminal rows receive no replay notification.

DEFINE FIELD IF NOT EXISTS notification_run_id ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_next_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_lease_owner ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_lease_expires_at ON TABLE mcp_task TYPE option<string>;
DEFINE FIELD IF NOT EXISTS notification_dispatch_attempt ON TABLE mcp_task TYPE int DEFAULT 0;
UPDATE mcp_task SET notification_dispatch_attempt = 0 WHERE notification_dispatch_attempt = NONE;
DEFINE FIELD IF NOT EXISTS notification_capacity_wait_count ON TABLE mcp_task TYPE int DEFAULT 0;
UPDATE mcp_task SET notification_capacity_wait_count = 0 WHERE notification_capacity_wait_count = NONE;
DEFINE INDEX IF NOT EXISTS mcp_task_notification_due ON TABLE mcp_task FIELDS status, notification_status, notification_next_at;
