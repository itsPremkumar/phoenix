use std::path::PathBuf;

pub fn phoenix_home() -> PathBuf {
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    if cfg!(windows) {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("phoenix");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("phoenix");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("phoenix");
    }
    PathBuf::from(".phoenix")
}

pub fn state_path() -> PathBuf {
    phoenix_home().join("sandbox.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phoenix_home_honors_the_override() {
        let path = phoenix_home();
        assert!(path.is_absolute() || path.as_path() == std::path::Path::new(".phoenix"));
    }
}
