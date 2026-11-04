//! Transitional forwarding facade. It opens no datastore and provides no fallback.
//! Remaining callers are migrated to individual repository contracts before removal.

pub mod store;
