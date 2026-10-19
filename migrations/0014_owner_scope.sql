-- Ownership scope: attach an owner to every user-owned resource family.
--
-- `owner_id` holds a `users.id`. Rows that predate identity (created before this migration) are
-- marked `__legacy__` and are claimed by the first owner account that is initialized, so an
-- existing installation is never orphaned and never silently re-assigned to a stranger.
--
-- Ownership is *advisory for reads and mandatory for writes*: a principal may read a resource
-- it does not own only where the route explicitly allows it, and may never write a resource
-- owned by another user.

ALTER TABLE threads ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE goals ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE tasks ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE bots ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE swarms ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE memory_items ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';

UPDATE threads SET owner_id = '__legacy__' WHERE owner_id IS NULL;
UPDATE goals SET owner_id = '__legacy__' WHERE owner_id IS NULL;
UPDATE tasks SET owner_id = '__legacy__' WHERE owner_id IS NULL;
UPDATE bots SET owner_id = '__legacy__' WHERE owner_id IS NULL;
UPDATE swarms SET owner_id = '__legacy__' WHERE owner_id IS NULL;
UPDATE memory_items SET owner_id = '__legacy__' WHERE owner_id IS NULL;

CREATE INDEX IF NOT EXISTS idx_threads_owner ON threads(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_goals_owner ON goals(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_tasks_owner ON tasks(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_bots_owner ON bots(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_swarms_owner ON swarms(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_memory_owner ON memory_items(owner_id, updated_at);
