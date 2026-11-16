use std::path::PathBuf;

pub fn restorable_cwd(persisted: Option<&str>) -> Option<PathBuf> {
    let raw = persisted?.trim();
    if raw.is_empty() {
        return None;
    }
    let expanded = crate::tools::error::expand_tilde(raw);
    expanded.is_dir().then_some(expanded)
}
