use std::path::{Path, PathBuf};

pub fn launch_cwd() -> PathBuf {
    sanitize_launch_cwd(std::env::current_dir().unwrap_or_default())
}

pub fn sanitize_launch_cwd(raw: PathBuf) -> PathBuf {
    if is_windows_system_dir(&raw)
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    raw
}

#[cfg(windows)]
fn is_windows_system_dir(p: &Path) -> bool {
    fn norm(p: &Path) -> String {
        p.to_string_lossy().replace('/', "\\").to_ascii_lowercase()
    }
    let raw = norm(p);
    let raw = raw.trim_end_matches('\\');

    let root = std::env::var("SYSTEMROOT")
        .map(|v| v.replace('/', "\\").to_ascii_lowercase())
        .unwrap_or_else(|_| "c:\\windows".to_string());
    let root = root.trim_end_matches('\\').to_string();

    [
        root.clone(),
        format!("{root}\\system32"),
        format!("{root}\\syswow64"),
        format!("{root}\\sysnative"),
    ]
    .iter()
    .any(|c| raw == c.trim_end_matches('\\'))
}

#[cfg(not(windows))]
fn is_windows_system_dir(_p: &Path) -> bool {
    false
}
