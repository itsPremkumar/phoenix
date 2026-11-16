use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};

pub const MIN_PASSWORD_LEN: usize = 12;

pub const MAX_PASSWORD_LEN: usize = 256;

const ARGON2_MEMORY_KIB: u32 = 19_456;

const ARGON2_ITERATIONS: u32 = 2;

const ARGON2_PARALLELISM: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasswordError {
    #[error("password is too short: at least {MIN_PASSWORD_LEN} characters are required")]
    TooShort,
    #[error("password is too long: at most {MAX_PASSWORD_LEN} characters are allowed")]
    TooLong,
    #[error("password must not be entirely whitespace")]
    Empty,
    #[error("password hashing failed: {0}")]
    Hashing(String),
}

pub fn validate_password(password: &str) -> Result<(), PasswordError> {
    if password.trim().is_empty() {
        return Err(PasswordError::Empty);
    }
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(PasswordError::TooShort);
    }
    if password.chars().count() > MAX_PASSWORD_LEN {
        return Err(PasswordError::TooLong);
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    validate_password(password)?;
    let params = Params::new(
        ARGON2_MEMORY_KIB,
        ARGON2_ITERATIONS,
        ARGON2_PARALLELISM,
        None,
    )
    .map_err(|error| PasswordError::Hashing(error.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let salt = generate_salt();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| PasswordError::Hashing(error.to_string()))
}

pub fn verify_password(stored_hash: &str, password: &str) -> bool {
    let parsed = match PasswordHash::new(stored_hash) {
        Ok(parsed) => parsed,
        Err(_) => return false,
    };
    let params = match Params::new(
        ARGON2_MEMORY_KIB,
        ARGON2_ITERATIONS,
        ARGON2_PARALLELISM,
        None,
    ) {
        Ok(params) => params,
        Err(_) => return false,
    };
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon2.verify_password(password.as_bytes(), &parsed).is_ok()
}

fn generate_salt() -> SaltString {
    let mut bytes = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    SaltString::encode_b64(&bytes).expect("base64 salt is always valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify_round_trip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password(&hash, "correct horse battery staple"));
        assert!(!verify_password(&hash, "correct horse battery stapl"));
    }

    #[test]
    fn hashes_are_salted_and_unique() {
        let first = hash_password("correct horse battery staple").unwrap();
        let second = hash_password("correct horse battery staple").unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn hash_is_never_the_plaintext() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(!hash.contains("correct horse battery staple"));
    }

    #[test]
    fn short_passwords_are_rejected() {
        assert_eq!(validate_password("short"), Err(PasswordError::TooShort));
        assert!(hash_password("short").is_err());
    }

    #[test]
    fn overlong_passwords_are_rejected() {
        let long = "a".repeat(MAX_PASSWORD_LEN + 1);
        assert_eq!(validate_password(&long), Err(PasswordError::TooLong));
    }

    #[test]
    fn malformed_hash_verifies_false() {
        assert!(!verify_password("not-a-phc-string", "whatever"));
    }
}
