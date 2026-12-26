-- Phoenix schema migration: 0127_provider_key.surql
-- Owner-scoped provider API key store (`SurrealProviderKeyRepository`).
-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS provider_key SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE provider_key TYPE string
  ASSERT string::len($value) > 0;
DEFINE FIELD IF NOT EXISTS provider ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS secret ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS last4 ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS fingerprint ON TABLE provider_key TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE provider_key TYPE datetime;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE provider_key TYPE datetime;
DEFINE INDEX IF NOT EXISTS provider_key_owner_provider ON TABLE provider_key FIELDS owner_id, provider, name
  UNIQUE;
