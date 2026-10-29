-- 0073_mcp_tasks (down)
-- This removes persisted MCP task handles and lifecycle history. Back up first.
REMOVE TABLE IF EXISTS mcp_task;
