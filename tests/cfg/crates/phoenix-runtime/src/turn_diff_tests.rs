// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-runtime\src\turn_diff.rs
// original inline module name: tests

    use super::*;
    use crate::apply::apply_git_patch;
    use phoenix_apply_patch::{apply_patch, PatchFs};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Instant;
    use tempfile::tempdir;

    /// Root-relative filesystem used to produce real committed deltas for the tracker.
    struct TempFs {
        root: PathBuf,
    }

    impl PatchFs for TempFs {
        fn read(&self, path: &str) -> Result<Option<String>, String> {
            match std::fs::read_to_string(self.root.join(path)) {
                Ok(contents) => Ok(Some(contents)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }

        fn write(&self, path: &str, contents: &str) -> Result<(), String> {
            let full = self.root.join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::write(full, contents).map_err(|error| error.to_string())
        }

        fn remove(&self, path: &str) -> Result<(), String> {
            std::fs::remove_file(self.root.join(path)).map_err(|error| error.to_string())
        }
