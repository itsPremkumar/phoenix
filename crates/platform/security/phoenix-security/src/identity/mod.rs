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

impl From<token::TokenError> for phoenix_core::PhoenixError {
    fn from(error: token::TokenError) -> Self {
        phoenix_core::PhoenixError::Internal(error.to_string())
    }
}
