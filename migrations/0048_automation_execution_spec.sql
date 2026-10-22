-- The structured execution contract for an automation.
--
-- A job that carries a structured contract is checked against that contract before it
-- is ever armed, so a job that could not succeed is never scheduled in the first place.
--
-- The column is nullable: a job without a contract keeps the free-form prompt it
-- always had. Adding the contract is an opt-in, not a migration of every job.
ALTER TABLE automations ADD COLUMN spec_json TEXT;
