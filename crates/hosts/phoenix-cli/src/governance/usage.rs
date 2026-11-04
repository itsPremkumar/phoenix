//! Compatibility re-export of the durable provider-usage sink.
//!
//! `StoreUsageSink` moved to `phoenix-host-composition` with the rest of the composition
//! root; the CLI keeps the same import path for its existing users.

pub use phoenix_host_composition::StoreUsageSink;
