use crate::core::MemoryError;
use crate::scope::owner::{private_scope, resolve};

/// Visibility policy: who may read/write a given scope.
#[derive(Clone, Debug)]
pub struct ScopePolicy {
    /// Owners allowed to read a scope.
    pub readers: Vec<String>,
    /// Owners allowed to write a scope.
    pub writers: Vec<String>,
}

impl Default for ScopePolicy {
    fn default() -> Self {
        ScopePolicy {
            readers: Vec::new(),
            writers: Vec::new(),
        }
    }
}

impl ScopePolicy {
    /// Private scope: only the owner may read/write.
    pub fn private(owner: &str) -> Self {
        ScopePolicy {
            readers: vec![owner.to_string()],
            writers: vec![owner.to_string()],
        }
    }

    pub fn can_read(&self, owner: &str) -> bool {
        self.readers.is_empty() || self.readers.iter().any(|r| r == owner || r == "*")
    }

    pub fn can_write(&self, owner: &str) -> bool {
        self.writers.is_empty() || self.writers.iter().any(|w| w == owner || w == "*")
    }

    /// Enforce before a write; returns `PermissionDenied` on failure.
    pub fn check_write(&self, owner: &str) -> Result<(), MemoryError> {
        if self.can_write(owner) {
            Ok(())
        } else {
            Err(MemoryError::PermissionDenied(
                owner.to_string(),
                private_scope(owner),
            ))
        }
    }
}
