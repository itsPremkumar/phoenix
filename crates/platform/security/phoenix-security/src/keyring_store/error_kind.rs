use crate::keyring_store::CredentialStoreError;
use std::error::Error;
use std::io::ErrorKind;

pub(super) fn classify(error: &CredentialStoreError) -> ErrorKind {
    let mut cause: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(error) = cause {
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            return error.kind();
        }
        if let Some(error) = error.downcast_ref::<std::sync::Arc<std::io::Error>>() {
            return error.kind();
        }
        #[cfg(target_os = "macos")]
        if let Some(error) = error.downcast_ref::<security_framework::base::Error>() {
            return match error.code() {
                -25291 => ErrorKind::NotConnected,
                -25292 | -25293 => ErrorKind::PermissionDenied,
                -4 => ErrorKind::Unsupported,
                _ => ErrorKind::Other,
            };
        }
        #[cfg(target_os = "linux")]
        if let Some(error) = error.downcast_ref::<secret_service::Error>() {
            match error {
                secret_service::Error::Locked => return ErrorKind::WouldBlock,
                secret_service::Error::Unavailable => return ErrorKind::NotConnected,
                _ => {}
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(error) = error.downcast_ref::<keyring::windows::Error>() {
            return match error.0 {
                1312 => ErrorKind::NotConnected,
                5 => ErrorKind::PermissionDenied,
                50 => ErrorKind::Unsupported,
                1460 => ErrorKind::TimedOut,
                _ => ErrorKind::Other,
            };
        }
        cause = error.source();
    }
    ErrorKind::Other
}

