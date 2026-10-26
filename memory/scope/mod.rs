//! Ownership & access control. Every query is frozen under an owner+scope and the
//! filter is applied **in the query**, never only in Rust, so a forgotten filter
//! is visible in review rather than leaking another principal's rows.

pub mod access_control;
pub mod owner;
pub mod policy;
