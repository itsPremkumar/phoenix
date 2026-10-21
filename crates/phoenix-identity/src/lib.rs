//! Identity and authorization for Phoenix.
//!
//! This crate owns everything about *who* is acting and *what they may do*:
//!
//! - [`principal::Principal`] — the resolved identity attached to a request.
//! - [`permission::RbacPolicy`] — a compiled, fail-closed role → permission policy.
//! - [`password`] — Argon2id password hashing and the strength policy.
//! - [`token`] — signed session and personal access tokens.
//!
//! It has no knowledge of HTTP, SQL or storage. The API layer resolves a principal and the
//! storage layer persists one; domain code only ever sees the resolved [`Principal`].

pub mod password;
pub mod permission;
pub mod principal;
pub mod token;

pub use password::{hash_password, validate_password, verify_password, PasswordError};
pub use permission::{Action, AuthzError, Permission, RbacPolicy, Resource, Role, UnknownName};
pub use principal::{IdParseError, Principal, PrincipalKind, SessionId, TokenId, UserId};
pub use token::{
    generate_signing_key, hash_token, sign, verify, TokenClaims, TokenError, TokenKind,
};

/// Token failures surface as internal errors: a caller cannot fix a malformed or unsigned
/// token by changing their request.
impl From<token::TokenError> for phoenix_core::PhoenixError {
    fn from(error: token::TokenError) -> Self {
        phoenix_core::PhoenixError::Internal(error.to_string())
    }
}
