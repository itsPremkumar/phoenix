use std::path::Path;

use serde::{Deserialize, Serialize};

/// Socket identity moved here from `phoenix-agent-types::daemon::outbound`
/// so the extracted `platform` crate does not depend on its parent.
/// The parent re-exports this type under the historical path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocketIdentity {
    pub dev: u64,
    pub ino: u64,
}

#[cfg(unix)]
#[must_use]
pub fn socket_identity(path: &Path) -> Option<SocketIdentity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::symlink_metadata(path).ok()?;
    Some(SocketIdentity {
        dev: metadata.dev(),
        ino: metadata.ino(),
    })
}

#[cfg(not(unix))]
#[must_use]
pub fn socket_identity(_path: &Path) -> Option<SocketIdentity> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn identity_is_stable_and_distinguishes_files() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let a = dir.path().join("a.sock");
        let b = dir.path().join("b.sock");
        std::fs::write(&a, b"x").expect("write");
        std::fs::write(&b, b"x").expect("write");
        let a1 = socket_identity(&a).expect("identity");
        let a2 = socket_identity(&a).expect("identity");
        assert_eq!(a1, a2, "stable for one file");
        assert_ne!(a1, socket_identity(&b).expect("identity"));
        assert_eq!(socket_identity(&dir.path().join("missing.sock")), None);
    }
}
