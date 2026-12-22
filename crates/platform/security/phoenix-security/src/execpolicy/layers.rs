use std::path::{Path, PathBuf};

use crate::execpolicy::error::{Error, Result};
use crate::execpolicy::parser::PolicyParser;
use crate::execpolicy::policy::Policy;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RulesDirs {
    pub system: Vec<PathBuf>,
    pub user: Vec<PathBuf>,
    pub project: Vec<PathBuf>,
}

impl RulesDirs {
    #[must_use]
    pub fn selected(&self, ignore_user_and_project: bool) -> Vec<PathBuf> {
        let mut selected = self.system.clone();
        if !ignore_user_and_project {
            selected.extend(self.user.iter().cloned());
            selected.extend(self.project.iter().cloned());
        }
        selected
    }
}

#[must_use]
pub fn discover_rules_dirs(project_root: &Path) -> RulesDirs {
    let mut user = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        user.push(PathBuf::from(appdata).join("phoenix").join("rules"));
    }
    let config_home = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|home| PathBuf::from(home).join(".config")));
    if let Ok(config_home) = config_home {
        user.push(config_home.join("phoenix").join("rules"));
    }
    user.dedup();

    let mut system = Vec::new();
    if cfg!(windows) {
        if let Ok(program_data) = std::env::var("PROGRAMDATA") {
            system.push(PathBuf::from(program_data).join("phoenix").join("rules"));
        }
    } else {
        system.push(PathBuf::from("/etc/phoenix/rules"));
    }

    RulesDirs {
        system,
        user,
        project: vec![project_root.join(".phoenix").join("rules")],
    }
}

#[derive(Clone, Debug)]
pub struct LoadedPolicy {
    pub policy: Policy,
    pub files: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// Load every `*.rules` file from `dirs` into a single policy.
///
/// # Errors
///
/// Returns an error when a rules directory or file cannot be read. Parse
/// failures of individual files are collected as warnings instead.
pub fn load_policy_from_dirs(dirs: &[PathBuf]) -> Result<LoadedPolicy> {
    let mut files = Vec::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let entries = std::fs::read_dir(dir).map_err(|error| {
            Error::new(format!(
                "failed to read rules directory {}: {error}",
                dir.display()
            ))
        })?;
        let mut dir_files = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| {
                Error::new(format!(
                    "failed to read rules directory {}: {error}",
                    dir.display()
                ))
            })?;
            let path = entry.path();
            let is_rules = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rules"));
            if is_rules && path.is_file() {
                dir_files.push(path);
            }
        }
        dir_files.sort();
        files.extend(dir_files);
    }

    let mut parser = PolicyParser::new();
    let mut warnings = Vec::new();
    for file in &files {
        let contents = std::fs::read_to_string(file).map_err(|error| {
            Error::new(format!(
                "failed to read policy at {}: {error}",
                file.display()
            ))
        })?;
        let identifier = file.to_string_lossy().to_string();
        if let Err(error) = parser.parse(&identifier, &contents) {
            warnings.push(format!("failed to parse rules: {error}"));
        }
    }

    let policy = if warnings.is_empty() {
        parser.build()
    } else {
        Policy::empty()
    };
    Ok(LoadedPolicy {
        policy,
        files,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::execpolicy::decision::Decision;

    #[test]
    fn selected_skips_user_and_project_layers_only() {
        let dirs = RulesDirs {
            system: vec![PathBuf::from("/operator/rules")],
            user: vec![PathBuf::from("/home/user/rules")],
            project: vec![PathBuf::from("/project/.phoenix/rules")],
        };
        assert_eq!(
            dirs.selected(false),
            vec![
                PathBuf::from("/operator/rules"),
                PathBuf::from("/home/user/rules"),
                PathBuf::from("/project/.phoenix/rules"),
            ]
        );
        assert_eq!(dirs.selected(true), vec![PathBuf::from("/operator/rules")]);
    }

    #[test]
    fn discovery_includes_project_rules_under_the_workspace() {
        let dirs = discover_rules_dirs(Path::new("/workspace"));
        assert_eq!(
            dirs.project,
            vec![PathBuf::from("/workspace/.phoenix/rules")]
        );
    }

    #[test]
    fn loading_merges_directories_and_ignores_other_files() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        std::fs::write(
            first.path().join("a.rules"),
            "prefix_rule(pattern = [\"ls\"], decision = \"allow\")\n",
        )
        .unwrap();
        std::fs::write(second.path().join("b.rules.txt"), "not parsed\n").unwrap();
        std::fs::write(
            second.path().join("c.rules"),
            "prefix_rule(pattern = [\"rm\"], decision = \"forbidden\", justification = \"dangerous\")\n",
        )
        .unwrap();
        std::fs::write(second.path().join("ignored.txt"), "prefix_rule(\n").unwrap();

        let missing = first.path().join("does-not-exist");
        let loaded = load_policy_from_dirs(&[
            first.path().to_path_buf(),
            missing,
            second.path().to_path_buf(),
        ])
        .unwrap();
        assert!(
            loaded.warnings.is_empty(),
            "unexpected warnings: {:?}",
            loaded.warnings
        );
        assert_eq!(loaded.files.len(), 2);
        assert_eq!(loaded.policy.rules().len(), 2);
        assert_eq!(
            loaded.policy.rules().get("rm").unwrap()[0].decision,
            Decision::Forbidden
        );
    }

    #[test]
    fn parse_failures_degrade_to_an_empty_policy_with_warnings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("good.rules"),
            "prefix_rule(pattern = [\"ls\"])\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("broken.rules"),
            "prefix_rule(pattern = [\"rm\"], decision = \"nope\")\n",
        )
        .unwrap();
        let loaded = load_policy_from_dirs(&[dir.path().to_path_buf()]).unwrap();
        assert_eq!(loaded.files.len(), 2);
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.warnings[0].contains("invalid decision: nope"));
        assert!(loaded.policy.is_empty());
    }
}
