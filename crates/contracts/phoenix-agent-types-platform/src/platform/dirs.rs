use std::path::PathBuf;

#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        return Some(PathBuf::from(home));
    }
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) =
            (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH"))
        {
            let mut home = PathBuf::from(drive);
            home.push(path);
            return Some(home);
        }
    }
    None
}

pub const ENV_AGENT_DIR: &str = "PHOENIX_CODING_AGENT_DIR";
pub const LEGACY_ENV_AGENT_DIR: &str = "PRIME_AGENT_CODING_AGENT_DIR";

pub const CONFIG_DIR_NAME: &str = ".prime/agent";

#[must_use]
pub fn agent_dir() -> Option<PathBuf> {
    let override_dir = std::env::var_os(ENV_AGENT_DIR)
        .filter(|dir| !dir.is_empty())
        .or_else(|| {
            std::env::var_os(LEGACY_ENV_AGENT_DIR).filter(|dir| !dir.is_empty())
        });
    if let Some(dir) = override_dir {
        return Some(expand_tilde(&dir.to_string_lossy()));
    }
    home_dir().map(|home| home.join(CONFIG_DIR_NAME))
}

#[must_use]
pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        return resolved_home().map_or_else(|| PathBuf::from(path), |home| home.join(rest));
    }
    #[cfg(windows)]
    if let Some(rest) = path.strip_prefix("~\\") {
        return resolved_home().map_or_else(|| PathBuf::from(path), |home| home.join(rest));
    }
    if path == "~" {
        return resolved_home().unwrap_or_else(|| PathBuf::from(path));
    }
    PathBuf::from(path)
}

fn resolved_home() -> Option<PathBuf> {
    home_dir().or_else(dirs::home_dir)
}

const CODEWHALE_APP_DIR: &str = ".codewhale";

const ENV_CODEWHALE_HOME: &str = "CODEWHALE_HOME";

pub fn codewhale_home() -> Result<PathBuf, String> {
    if let Some(path) = path_env(ENV_CODEWHALE_HOME) {
        let expanded = expand_codewhale_tilde(path)?;
        if expanded.is_absolute() {
            return Ok(expanded);
        }
        return Err(format!(
            "CODEWHALE_HOME must be an absolute path, got {}",
            expanded.display()
        ));
    }
    codewhale_user_home()
        .map(|home| home.join(CODEWHALE_APP_DIR))
        .ok_or_else(|| "failed to resolve home directory".to_string())
}

fn expand_codewhale_tilde(path: PathBuf) -> Result<PathBuf, String> {
    let Some(text) = path.to_str() else {
        return Ok(path);
    };
    if text == "~" {
        return codewhale_user_home().ok_or_else(|| {
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved".to_string()
        });
    }
    if let Some(suffix) = text.strip_prefix('~')
        && (suffix.starts_with('/') || suffix.starts_with('\\'))
    {
        let mut home = codewhale_user_home().ok_or_else(|| {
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

fn codewhale_user_home() -> Option<PathBuf> {
    if let Some(home) = path_env("HOME") {
        return home.is_absolute().then_some(home);
    }
    path_env("USERPROFILE")
        .filter(|path| path.is_absolute())
        .or_else(windows_home_from_environment)
        .or_else(dirs::home_dir)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn windows_home_from_environment() -> Option<PathBuf> {
    let mut path = path_env("HOMEDRIVE")?;
    path.push(path_env("HOMEPATH")?);
    (!path.as_os_str().is_empty()).then_some(path)
}

#[cfg(not(windows))]
fn windows_home_from_environment() -> Option<PathBuf> {
    None
}

fn path_env(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name)?;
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
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env(names: &[(&str, Option<&str>)], body: impl FnOnce()) {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous: Vec<(&str, Option<std::ffi::OsString>)> = names
            .iter()
            .map(|(name, _)| (*name, std::env::var_os(name)))
            .collect();
        for (name, value) in names {
            #[allow(unsafe_op_in_unsafe_fn)]
            unsafe {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
        body();
        for (name, value) in previous {
            #[allow(unsafe_op_in_unsafe_fn)]
            unsafe {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_env_override_expands_tilde() {
        with_env(
            &[
                ("HOME", Some("/home/tester")),
                ("PHOENIX_CODING_AGENT_DIR", Some("~/state")),
                (LEGACY_ENV_AGENT_DIR, None),
            ],
            || {
                assert_eq!(agent_dir(), Some(PathBuf::from("/home/tester/state")));
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_env_override_passthrough() {
        with_env(
            &[
                ("HOME", None),
                ("PHOENIX_CODING_AGENT_DIR", Some("/opt/state")),
                (LEGACY_ENV_AGENT_DIR, None),
            ],
            || {
                assert_eq!(agent_dir(), Some(PathBuf::from("/opt/state")));
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_falls_back_to_the_legacy_env_name() {
        with_env(
            &[
                ("HOME", None),
                ("PHOENIX_CODING_AGENT_DIR", None),
                (LEGACY_ENV_AGENT_DIR, Some("/opt/legacy-state")),
            ],
            || {
                assert_eq!(agent_dir(), Some(PathBuf::from("/opt/legacy-state")));
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_new_env_name_takes_precedence_over_legacy() {
        with_env(
            &[
                ("HOME", None),
                ("PHOENIX_CODING_AGENT_DIR", Some("/opt/new-state")),
                (LEGACY_ENV_AGENT_DIR, Some("/opt/legacy-state")),
            ],
            || {
                assert_eq!(agent_dir(), Some(PathBuf::from("/opt/new-state")));
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_default_under_home() {
        with_env(
            &[
                ("HOME", Some("/home/tester")),
                ("PHOENIX_CODING_AGENT_DIR", None),
                (LEGACY_ENV_AGENT_DIR, None),
            ],
            || {
                assert_eq!(
                    agent_dir(),
                    Some(PathBuf::from("/home/tester/.prime/agent"))
                );
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn agent_dir_without_home_is_none() {
        with_env(
            &[
                ("HOME", None),
                ("PHOENIX_CODING_AGENT_DIR", None),
                (LEGACY_ENV_AGENT_DIR, None),
            ],
            || {
                assert_eq!(agent_dir(), None);
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_follows_home() {
        with_env(&[("HOME", Some("/home/tester"))], || {
            assert_eq!(home_dir(), Some(PathBuf::from("/home/tester")));
        });
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_unset_is_none() {
        with_env(&[("HOME", None)], || {
            assert_eq!(home_dir(), None);
        });
    }

    #[test]
    #[cfg(unix)]
    fn home_dir_empty_is_none() {
        with_env(&[("HOME", Some(""))], || {
            assert_eq!(home_dir(), None);
        });
    }

    #[test]
    #[cfg(windows)]
    fn agent_dir_env_override_expands_the_win32_backslash_tilde() {
        with_env(
            &[
                ("HOME", None),
                ("USERPROFILE", Some(r"C:\Users\tester")),
                ("PHOENIX_CODING_AGENT_DIR", Some(r"~\state")),
                (LEGACY_ENV_AGENT_DIR, None),
            ],
            || {
                assert_eq!(agent_dir(), Some(PathBuf::from(r"C:\Users\tester\state")));
            },
        );
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_prefers_home_over_userprofile() {
        with_env(
            &[
                ("HOME", Some("/home/tester")),
                ("USERPROFILE", Some(r"C:\Users\tester")),
            ],
            || {
                assert_eq!(home_dir(), Some(PathBuf::from("/home/tester")));
            },
        );
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_falls_back_to_userprofile() {
        with_env(
            &[("HOME", None), ("USERPROFILE", Some(r"C:\Users\tester"))],
            || {
                assert_eq!(home_dir(), Some(PathBuf::from(r"C:\Users\tester")));
            },
        );
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_falls_back_to_homedrive_homepath() {
        with_env(
            &[
                ("HOME", None),
                ("USERPROFILE", None),
                ("HOMEDRIVE", Some("C:")),
                ("HOMEPATH", Some(r"\Users\tester")),
            ],
            || {
                assert_eq!(home_dir(), Some(PathBuf::from(r"C:\Users\tester")));
            },
        );
    }

    #[test]
    #[cfg(windows)]
    fn home_dir_unset_is_none() {
        with_env(
            &[
                ("HOME", None),
                ("USERPROFILE", None),
                ("HOMEDRIVE", None),
                ("HOMEPATH", None),
            ],
            || {
                assert_eq!(home_dir(), None);
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_env_override_is_absolute() {
        with_env(
            &[
                ("CODEWHALE_HOME", Some("/opt/codewhale")),
                ("HOME", None),
                ("USERPROFILE", None),
                ("HOMEDRIVE", None),
                ("HOMEPATH", None),
            ],
            || {
                assert_eq!(
                    codewhale_home(),
                    Ok(PathBuf::from("/opt/codewhale")),
                    "an absolute override wins over the home directory"
                );
            },
        );
    }

    #[test]
    #[cfg(windows)]
    fn codewhale_home_env_override_is_absolute_windows() {
        with_env(
            &[
                ("CODEWHALE_HOME", Some(r"C:\opt\codewhale")),
                ("HOME", None),
                ("USERPROFILE", None),
                ("HOMEDRIVE", None),
                ("HOMEPATH", None),
            ],
            || {
                assert_eq!(
                    codewhale_home(),
                    Ok(PathBuf::from(r"C:\opt\codewhale")),
                    "an absolute override wins over the home directory"
                );
            },
        );
    }

    #[test]
    fn codewhale_home_relative_override_is_an_error() {
        with_env(&[("CODEWHALE_HOME", Some("relative/path"))], || {
            let error = codewhale_home().unwrap_err();
            assert!(
                error.starts_with("CODEWHALE_HOME must be an absolute path, got "),
                "{error}"
            );
        });
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_expands_the_tilde_override() {
        with_env(
            &[
                ("CODEWHALE_HOME", Some("~/codewhale-state")),
                ("HOME", Some("/home/tester")),
            ],
            || {
                assert_eq!(
                    codewhale_home(),
                    Ok(PathBuf::from("/home/tester/codewhale-state"))
                );
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_defaults_to_the_home_app_dir() {
        with_env(
            &[
                ("CODEWHALE_HOME", None),
                ("HOME", Some("/home/tester")),
                ("USERPROFILE", None),
                ("HOMEDRIVE", None),
                ("HOMEPATH", None),
            ],
            || {
                assert_eq!(codewhale_home(), Ok(PathBuf::from("/home/tester/.codewhale")));
            },
        );
    }

    #[test]
    #[cfg(unix)]
    fn codewhale_home_trims_repeated_separators_in_the_tilde_override() {
        with_env(
            &[
                ("CODEWHALE_HOME", Some("~//codewhale-state")),
                ("HOME", Some("/home/tester")),
            ],
            || {
                assert_eq!(
                    codewhale_home(),
                    Ok(PathBuf::from("/home/tester/codewhale-state"))
                );
            },
        );
    }

    #[test]
    fn expand_tilde_passes_non_tilde_paths_through() {
        assert_eq!(expand_tilde("/opt/state"), PathBuf::from("/opt/state"));
        assert_eq!(expand_tilde("~user/state"), PathBuf::from("~user/state"));
        assert_eq!(expand_tilde(""), PathBuf::from(""));
    }
}
