use keyring::Entry;
use keyring::Error as KeyringError;
use std::error::Error;
use std::fmt;
use std::fmt::Debug;
use tracing::trace;

pub enum CredentialStoreError {
    Other(KeyringError),
}

impl CredentialStoreError {
    #[must_use]
    pub fn new(error: KeyringError) -> Self {
        Self::Other(error)
    }

    #[must_use]
    pub fn message(&self) -> String {
        self.to_string()
    }

    #[must_use]
    pub fn into_error(self) -> KeyringError {
        match self {
            Self::Other(error) => error,
        }
    }
}

impl fmt::Display for CredentialStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Other(KeyringError::Ambiguous(items)) => {
                write!(f, "Entry is matched by {} credentials", items.len())
            }
            Self::Other(error) => write!(f, "{error}"),
        }
    }
}

impl Debug for CredentialStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Error for CredentialStoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Other(KeyringError::Ambiguous(_) | KeyringError::BadEncoding(_)) => None,
            Self::Other(error) => Some(error),
        }
    }
}

mod error_kind;

impl From<CredentialStoreError> for std::io::Error {
    fn from(error: CredentialStoreError) -> Self {
        Self::new(error_kind::classify(&error), error)
    }
}

pub trait KeyringStore: Debug + Send + Sync {
    /// Load a credential, returning `None` when the entry does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`CredentialStoreError`] when the backend cannot be opened or
    /// read.
    fn load(&self, service: &str, account: &str) -> Result<Option<String>, CredentialStoreError>;

    /// Save a credential, overwriting any existing value.
    ///
    /// # Errors
    ///
    /// Returns [`CredentialStoreError`] when the backend cannot be opened or
    /// written.
    fn save(&self, service: &str, account: &str, value: &str) -> Result<(), CredentialStoreError>;

    /// Delete a credential, reporting whether one existed.
    ///
    /// # Errors
    ///
    /// Returns [`CredentialStoreError`] when the backend cannot be opened or
    /// the entry cannot be removed.
    fn delete(&self, service: &str, account: &str) -> Result<bool, CredentialStoreError>;
}

#[derive(Debug, Clone, Copy)]
pub struct DefaultKeyringStore;

impl KeyringStore for DefaultKeyringStore {
    fn load(&self, service: &str, account: &str) -> Result<Option<String>, CredentialStoreError> {
        trace!("keyring.load start");
        let entry = Entry::new(service, account).map_err(CredentialStoreError::new)?;
        match entry.get_password() {
            Ok(password) => {
                trace!("keyring.load success");
                Ok(Some(password))
            }
            Err(keyring::Error::NoEntry) => {
                trace!("keyring.load no entry");
                Ok(None)
            }
            Err(error) => {
                trace!("keyring.load error");
                Err(CredentialStoreError::new(error))
            }
        }
    }

    fn save(&self, service: &str, account: &str, value: &str) -> Result<(), CredentialStoreError> {
        trace!("keyring.save start");
        let entry = Entry::new(service, account).map_err(CredentialStoreError::new)?;
        match entry.set_password(value) {
            Ok(()) => {
                trace!("keyring.save success");
                Ok(())
            }
            Err(error) => {
                trace!("keyring.save error");
                Err(CredentialStoreError::new(error))
            }
        }
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, CredentialStoreError> {
        trace!("keyring.delete start");
        let entry = Entry::new(service, account).map_err(CredentialStoreError::new)?;
        match entry.delete_credential() {
            Ok(()) => {
                trace!("keyring.delete success");
                Ok(true)
            }
            Err(keyring::Error::NoEntry) => {
                trace!("keyring.delete no entry");
                Ok(false)
            }
            Err(error) => {
                trace!("keyring.delete error");
                Err(CredentialStoreError::new(error))
            }
        }
    }
}

pub mod tests {
    use super::CredentialStoreError;
    use super::KeyringStore;
    use keyring::Error as KeyringError;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    /// In-memory stand-in for a credential backend. keyring 4 moved its mock
    /// credential behind keyring-core; keeping the fake here preserves the same
    /// test surface without depending on keyring internals.
    #[derive(Default, Debug)]
    pub struct MockCredential {
        password: Mutex<Option<String>>,
        error: Mutex<Option<KeyringError>>,
    }

    impl MockCredential {
        fn lock_password(&self) -> std::sync::MutexGuard<'_, Option<String>> {
            self.password.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn lock_error(&self) -> std::sync::MutexGuard<'_, Option<KeyringError>> {
            self.error.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn take_error(&self) -> Option<KeyringError> {
            self.lock_error().take()
        }

        /// Read the mock password.
        ///
        /// # Errors
        ///
        /// Returns the configured mock error, or [`KeyringError::NoEntry`]
        /// when no password is stored.
        pub fn get_password(&self) -> Result<String, KeyringError> {
            if let Some(error) = self.take_error() {
                return Err(error);
            }
            self.lock_password().clone().ok_or(KeyringError::NoEntry)
        }

        /// Store the mock password.
        ///
        /// # Errors
        ///
        /// Returns the configured mock error.
        pub fn set_password(&self, value: &str) -> Result<(), KeyringError> {
            if let Some(error) = self.take_error() {
                return Err(error);
            }
            *self.lock_password() = Some(value.to_string());
            Ok(())
        }

        /// Remove the mock password.
        ///
        /// # Errors
        ///
        /// Returns the configured mock error, or [`KeyringError::NoEntry`]
        /// when no password is stored.
        pub fn delete_credential(&self) -> Result<(), KeyringError> {
            if let Some(error) = self.take_error() {
                return Err(error);
            }
            self.lock_password()
                .take()
                .map(|_| ())
                .ok_or(KeyringError::NoEntry)
        }

        pub fn set_error(&self, error: KeyringError) {
            *self.lock_error() = Some(error);
        }
    }

    #[derive(Default, Clone, Debug)]
    pub struct MockKeyringStore {
        credentials: Arc<Mutex<HashMap<String, Arc<MockCredential>>>>,
    }

    impl MockKeyringStore {
        pub fn credential(&self, account: &str) -> Arc<MockCredential> {
            let mut guard = self
                .credentials
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard
                .entry(account.to_string())
                .or_insert_with(|| Arc::new(MockCredential::default()))
                .clone()
        }

        pub fn saved_value(&self, account: &str) -> Option<String> {
            let credential = {
                let guard = self
                    .credentials
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                guard.get(account).cloned()
            }?;
            credential.get_password().ok()
        }

        pub fn set_error(&self, account: &str, error: KeyringError) {
            let credential = self.credential(account);
            credential.set_error(error);
        }

        pub fn contains(&self, account: &str) -> bool {
            let guard = self
                .credentials
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.contains_key(account)
        }
    }

    impl KeyringStore for MockKeyringStore {
        fn load(
            &self,
            _service: &str,
            account: &str,
        ) -> Result<Option<String>, CredentialStoreError> {
            let credential = {
                let guard = self
                    .credentials
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                guard.get(account).cloned()
            };

            let Some(credential) = credential else {
                return Ok(None);
            };

            match credential.get_password() {
                Ok(password) => Ok(Some(password)),
                Err(KeyringError::NoEntry) => Ok(None),
                Err(error) => Err(CredentialStoreError::new(error)),
            }
        }

        fn save(
            &self,
            _service: &str,
            account: &str,
            value: &str,
        ) -> Result<(), CredentialStoreError> {
            let credential = self.credential(account);
            credential
                .set_password(value)
                .map_err(CredentialStoreError::new)
        }

        fn delete(&self, _service: &str, account: &str) -> Result<bool, CredentialStoreError> {
            let credential = {
                let guard = self
                    .credentials
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                guard.get(account).cloned()
            };

            let Some(credential) = credential else {
                return Ok(false);
            };

            let removed = match credential.delete_credential() {
                Ok(()) => Ok(true),
                Err(KeyringError::NoEntry) => Ok(false),
                Err(error) => Err(CredentialStoreError::new(error)),
            }?;

            let mut guard = self
                .credentials
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.remove(account);
            Ok(removed)
        }
    }
}
