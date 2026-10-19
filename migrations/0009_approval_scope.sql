-- Session-scoped approval decisions. A `session` scope asks the runtime to keep the approval
-- as an in-memory session grant after resuming the call; NULL means the decision covers exactly
-- one invocation.
ALTER TABLE approvals ADD COLUMN decision_scope TEXT;
