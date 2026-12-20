-- Phoenix schema migration: 0119_desktop_record_privacy_backfill.surql
--
-- Privacy backfill for the desktop embodiment records introduced by 0118.
-- The first revision of the desktop control session persisted payloads that
-- the design forbids: the serialized action (typed text and key chords), an
-- approval summary built from the action label (which embedded the same
-- text), and the focused window title on every observation row.
--
-- This migration redacts those payloads on rows that already exist. It keeps
-- the action's `kind` so an audit can still tell a click from a type, and it
-- never deletes a row. New writes are redacted at the record boundary by the
-- control session itself, so this file is a one-time cleanup, not the
-- ongoing policy.
--
-- It is a data backfill: a normal boot records it as pending and
-- `phoenix db migrate` (or PHOENIX_SCHEMA_DATA_BACKFILLS=1) runs it. Every
-- statement is idempotent, so re-running writes the same marker values.
-- @phoenix-statement

UPDATE desktop_action SET
  action = {
    kind: action.kind ?? 'unknown',
    redacted: true,
  };

UPDATE desktop_approval SET summary = 'redacted by migration 0119'
WHERE summary != 'redacted by migration 0119';

UPDATE desktop_observation SET window = NONE WHERE window != NONE;
