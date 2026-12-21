use std::ffi::OsString;
use std::path::PathBuf;

#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from(|name| std::env::var_os(name))
}

fn home_dir_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(home) = lookup("HOME").filter(|home| !home.is_empty()) {
        return Some(PathBuf::from(home));
    }
    #[cfg(windows)]
    {
        if let Some(profile) = lookup("USERPROFILE").filter(|p| !p.is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) = (lookup("HOMEDRIVE"), lookup("HOMEPATH")) {
            let mut home = PathBuf::from(drive);
            home.push(path);
            return Some(home);
        }
    }
    None
}

pub const ENV_AGENT_DIR: &str = "PHOENIX_CODING_AGENT_DIR";

pub const CONFIG_DIR_NAME: &str = ".phoenix/agent";

#[must_use]
pub fn agent_dir() -> Option<PathBuf> {
    agent_dir_from(|name| std::env::var_os(name))
}

fn agent_dir_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let override_dir = lookup(ENV_AGENT_DIR).filter(|dir| !dir.is_empty());
    if let Some(dir) = override_dir {
        return Some(expand_tilde_from(&lookup, &dir.to_string_lossy()));
    }
    home_dir_from(&lookup).map(|home| home.join(CONFIG_DIR_NAME))
}

#[must_use]
pub fn expand_tilde(path: &str) -> PathBuf {
    expand_tilde_from(|name| std::env::var_os(name), path)
}

fn expand_tilde_from(lookup: impl Fn(&str) -> Option<OsString>, path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        return resolved_home_from(&lookup)
            .map_or_else(|| PathBuf::from(path), |home| home.join(rest));
    }
    #[cfg(windows)]
    if let Some(rest) = path.strip_prefix("~\\") {
        return resolved_home_from(&lookup)
            .map_or_else(|| PathBuf::from(path), |home| home.join(rest));
    }
    if path == "~" {
        return resolved_home_from(&lookup).unwrap_or_else(|| PathBuf::from(path));
    }
    PathBuf::from(path)
}

fn resolved_home_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    home_dir_from(lookup).or_else(dirs::home_dir)
}

const CODEWHALE_APP_DIR: &str = ".codewhale";

const ENV_CODEWHALE_HOME: &str = "CODEWHALE_HOME";

/// # Errors
///
/// Returns an error string when `CODEWHALE_HOME` is set but not absolute, or
/// when the user home directory cannot be resolved.
pub fn codewhale_home() -> Result<PathBuf, String> {
    codewhale_home_from(|name| std::env::var_os(name))
}

fn codewhale_home_from(lookup: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    if let Some(path) = path_env_from(&lookup, ENV_CODEWHALE_HOME) {
        let expanded = expand_codewhale_tilde_from(&lookup, path)?;
        if expanded.is_absolute() {
            return Ok(expanded);
        }
        return Err(format!(
            "CODEWHALE_HOME must be an absolute path, got {}",
            expanded.display()
        ));
    }
    codewhale_user_home_from(lookup)
        .map(|home| home.join(CODEWHALE_APP_DIR))
        .ok_or_else(|| "failed to resolve home directory".to_string())
}

fn expand_codewhale_tilde_from(
    lookup: impl Fn(&str) -> Option<OsString>,
    path: PathBuf,
) -> Result<PathBuf, String> {
    let Some(text) = path.to_str() else {
        return Ok(path);
    };
    if text == "~" {
        return codewhale_user_home_from(&lookup).ok_or_else(|| {
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved".to_string()
        });
    }
    if let Some(suffix) = text.strip_prefix('~')
        && (suffix.starts_with('/') || suffix.starts_with('\\'))
    {
        let mut home = codewhale_user_home_from(&lookup).ok_or_else(|| {
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved".to_string()
        })?;
        let suffix = suffix.trim_start_matches(['/', '\\']);
        if !suffix.is_empty() {
            home.push(suffix);
        }
        return Ok(home);
    }
    Ok(PathBuf::from(text))
}

fn codewhale_user_home_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(home) = path_env_from(&lookup, "HOME") {
        return home.is_absolute().then_some(home);
    }
    path_env_from(&lookup, "USERPROFILE")
        .filter(|path| path.is_absolute())
        .or_else(|| windows_home_from_environment_from(&lookup))
        .or_else(dirs::home_dir)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn windows_home_from_environment_from(
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let mut path = path_env_from(&lookup, "HOMEDRIVE")?;
    path.push(path_env_from(&lookup, "HOMEPATH")?);
    (!path.as_os_str().is_empty()).then_some(path)
}

#[cfg(not(windows))]
fn windows_home_from_environment_from(
    _lookup: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    None
}

fn path_env_from(lookup: impl Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    let value = lookup(name)?;
    if value.is_empty() {
        return None;
    }
    match value.to_str() {
        Some(value) => {
            let value = value.trim();
            (!value.is_empty()).then(|| PathBuf::from(value))
        }
        None => Some(PathBuf::from(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    #[cfg(unix)]
    fn agent_dir_env_override_expands_tilde() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("/home/tester")),
            "PHOENIX_CODING_AGENT_DIR" => Some(OsString::from("~/state")),
            _ => None,
        };
        assert_eq!(
            agent_dir_from(env),
            Some(PathBuf::from("/home/tester/state"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_env_override_passthrough() {
        let env = |name: &str| match name {
            "PHOENIX_CODING_AGENT_DIR" => Some(OsString::from("/opt/state")),
            _ => None,
        };
        assert_eq!(agent_dir_from(env), Some(PathBuf::from("/opt/state")));
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_default_under_home() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("/home/tester")),
            _ => None,
        };
        assert_eq!(
            agent_dir_from(env),
            Some(PathBuf::from("/home/tester/.phoenix/agent"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_without_home_is_none() {
        let env = |_name: &str| None;
        assert_eq!(agent_dir_from(env), None);
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_follows_home() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("/home/tester")),
            _ => None,
        };
        assert_eq!(home_dir_from(env), Some(PathBuf::from("/home/tester")));
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_unset_is_none() {
        let env = |_name: &str| None;
        assert_eq!(home_dir_from(env), None);
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_empty_is_none() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("")),
            _ => None,
        };
        assert_eq!(home_dir_from(env), None);
    }

    #[test]
    #[cfg(windows)]
    fn agent_dir_env_override_expands_the_win32_backslash_tilde() {
        let env = |name: &str| match name {
            "USERPROFILE" => Some(OsString::from(r"C:\Users\tester")),
            "PHOENIX_CODING_AGENT_DIR" => Some(OsString::from(r"~\state")),
            _ => None,
        };
        assert_eq!(
            agent_dir_from(env),
            Some(PathBuf::from(r"C:\Users\tester\state"))
        );
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_prefers_home_over_userprofile() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("/home/tester")),
            "USERPROFILE" => Some(OsString::from(r"C:\Users\tester")),
            _ => None,
        };
        assert_eq!(home_dir_from(env), Some(PathBuf::from("/home/tester")));
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_falls_back_to_userprofile() {
        let env = |name: &str| match name {
            "USERPROFILE" => Some(OsString::from(r"C:\Users\tester")),
            _ => None,
        };
        assert_eq!(home_dir_from(env), Some(PathBuf::from(r"C:\Users\tester")));
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_falls_back_to_homedrive_homepath() {
        let env = |name: &str| match name {
            "HOMEDRIVE" => Some(OsString::from("C:")),
            "HOMEPATH" => Some(OsString::from(r"\Users\tester")),
            _ => None,
        };
        assert_eq!(home_dir_from(env), Some(PathBuf::from(r"C:\Users\tester")));
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_unset_is_none() {
        let env = |_name: &str| None;
        assert_eq!(home_dir_from(env), None);
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_env_override_is_absolute() {
        let env = |name: &str| match name {
            "CODEWHALE_HOME" => Some(OsString::from("/opt/codewhale")),
            _ => None,
        };
        assert_eq!(
            codewhale_home_from(env),
            Ok(PathBuf::from("/opt/codewhale")),
            "an absolute override wins over the home directory"
        );
    }

    #[test]
    #[cfg(windows)]
    fn codewhale_home_env_override_is_absolute_windows() {
        let env = |name: &str| match name {
            "CODEWHALE_HOME" => Some(OsString::from(r"C:\opt\codewhale")),
            _ => None,
        };
        assert_eq!(
            codewhale_home_from(env),
            Ok(PathBuf::from(r"C:\opt\codewhale")),
            "an absolute override wins over the home directory"
        );
    }

    #[test]
    fn codewhale_home_relative_override_is_an_error() {
        let env = |name: &str| match name {
            "CODEWHALE_HOME" => Some(OsString::from("relative/path")),
            _ => None,
        };
        let error = codewhale_home_from(env).unwrap_err();
        assert!(
            error.starts_with("CODEWHALE_HOME must be an absolute path, got "),
            "{error}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_expands_the_tilde_override() {
        let env = |name: &str| match name {
            "CODEWHALE_HOME" => Some(OsString::from("~/codewhale-state")),
            "HOME" => Some(OsString::from("/home/tester")),
            _ => None,
        };
        assert_eq!(
            codewhale_home_from(env),
            Ok(PathBuf::from("/home/tester/codewhale-state"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_defaults_to_the_home_app_dir() {
        let env = |name: &str| match name {
            "HOME" => Some(OsString::from("/home/tester")),
            _ => None,
        };
        assert_eq!(
            codewhale_home_from(env),
            Ok(PathBuf::from("/home/tester/.codewhale"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_trims_repeated_separators_in_the_tilde_override() {
        let env = |name: &str| match name {
            "CODEWHALE_HOME" => Some(OsString::from("~//codewhale-state")),
            "HOME" => Some(OsString::from("/home/tester")),
            _ => None,
        };
        assert_eq!(
            codewhale_home_from(env),
            Ok(PathBuf::from("/home/tester/codewhale-state"))
        );
    }

    #[test]
    fn expand_tilde_passes_non_tilde_paths_through() {
        assert_eq!(expand_tilde("/opt/state"), PathBuf::from("/opt/state"));
        assert_eq!(expand_tilde("~user/state"), PathBuf::from("~user/state"));
        assert_eq!(expand_tilde(""), PathBuf::from(""));
    }
}
