-- Phoenix schema migration: 0106_scheduled_job_keyset_index.surql
-- Append-only index for the keyset page added to
-- ScheduledJobRepository::list_scheduled_jobs_page. The fields match
-- `WHERE owner_id = $owner ORDER BY created_at DESC, record_id DESC`, so the
-- page is an index range scan instead of Limit -> Sort -> IndexScan.
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS scheduled_job_owner_created ON TABLE scheduled_job FIELDS owner_id, created_at, record_id;
