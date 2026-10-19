-- Keep exact swarm ownership separate from bot membership. A bot can be a member of several
-- swarms, so membership alone cannot safely attribute task runs or shared budget consumption.
CREATE TABLE IF NOT EXISTS task_swarm_assignments (
    task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    swarm_id TEXT NOT NULL REFERENCES swarms(id) ON DELETE CASCADE,
    assigned_at TEXT NOT NULL DEFAULT (datetime('now'))
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_task_swarm_assignments_swarm
    ON task_swarm_assignments(swarm_id, task_id);

-- Preserve attribution for pre-migration live swarms when a task has exactly one matching active
-- swarm. Ambiguous historical membership is deliberately left unmapped rather than guessed.
INSERT OR IGNORE INTO task_swarm_assignments(task_id, swarm_id, assigned_at)
SELECT t.id, MIN(s.id), COALESCE(t.updated_at, t.created_at, datetime('now'))
FROM tasks t
JOIN swarms s ON s.goal_id = t.goal_id AND s.state IN ('running', 'paused', 'aggregating')
JOIN swarm_members m ON m.swarm_id = s.id AND m.bot_id = t.assigned_bot
WHERE t.assigned_bot IS NOT NULL
GROUP BY t.id
HAVING COUNT(DISTINCT s.id) = 1;
