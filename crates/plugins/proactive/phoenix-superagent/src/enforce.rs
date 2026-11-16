use crate::mandate::{Capabilities, HostSpec, PathSpec};
use phoenix_core::PhoenixError;

pub const BUDGET_TURNS: &str = "turns";
pub const BUDGET_WALL_MS: &str = "wall_ms";
pub const BUDGET_SPEND: &str = "spend";

#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CapabilityViolation {
    #[error(
        "filesystem capability denied: {} of {path} is outside the mandate's fs scope",
        if *.write { "write" } else { "read" }
    )]
    Fs {
        path: String,
        write: bool,
    },
    #[error(
        "network egress denied by the mandate's net allowlist: {host}{}",
        port_suffix(*.port)
    )]
    Net {
        host: String,
        port: Option<u16>,
    },
    #[error("shell command denied by the mandate's shell policy: {command}")]
    Shell {
        command: String,
    },
    #[error("SCM capability denied: {action}")]
    Scm { action: String },
    #[error("named secret reference is not authorized by the mandate")]
    Secret,
    #[error("mandate budget exceeded: {dimension}")]
    Budget {
        dimension: String,
    },
}

fn port_suffix(port: Option<u16>) -> String {
    port.map(|p| format!(" (requested port {p})"))
        .unwrap_or_default()
}

impl From<CapabilityViolation> for PhoenixError {
    fn from(value: CapabilityViolation) -> Self {
        match value {
            CapabilityViolation::Fs { .. }
            | CapabilityViolation::Net { .. }
            | CapabilityViolation::Shell { .. }
            | CapabilityViolation::Scm { .. }
            | CapabilityViolation::Secret => PhoenixError::PermissionDenied(value.to_string()),
            CapabilityViolation::Budget { .. } => PhoenixError::BudgetExhausted(value.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CapabilityGuard {
    caps: Capabilities,
}

impl CapabilityGuard {
    pub fn new(caps: Capabilities) -> Self {
        Self { caps }
    }

    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    pub fn check_path(&self, path: &str, write: bool) -> Result<(), CapabilityViolation> {
        let deny = || {
            Err(CapabilityViolation::Fs {
                path: path.to_string(),
                write,
            })
        };
        let Some(segments) = path_segments(path) else {
            return deny();
        };
        let refs: Vec<&str> = segments.iter().map(String::as_str).collect();
        for spec in &self.caps.fs {
            if write && !spec.write {
                continue;
            }
            if glob_matches(&spec.glob, &refs) {
                return Ok(());
            }
        }
        deny()
    }

    pub fn check_net(&self, host: &str, port: Option<u16>) -> Result<(), CapabilityViolation> {
        let wanted = host.trim().to_ascii_lowercase();
        let deny = || {
            Err(CapabilityViolation::Net {
                host: host.to_string(),
                port,
            })
        };
        if wanted.is_empty() {
            return deny();
        }
        for spec in &self.caps.net {
            if spec.host.trim().to_ascii_lowercase() != wanted {
                continue;
            }
            match (port, spec.port) {
                (_, None) => return Ok(()),
                (Some(p), Some(spec_port)) if p == spec_port => return Ok(()),
                _ => {}
            }
        }
        deny()
    }

    pub fn check_shell(&self, argv0: &str) -> Result<(), CapabilityViolation> {
        let deny = || {
            Err(CapabilityViolation::Shell {
                command: argv0.to_string(),
            })
        };
        let program = argv0_program(argv0);
        let Some(program) = program else {
            return deny();
        };
        if self.caps.shell_allow.is_empty() {
            return deny();
        }
        if !self
            .caps
            .shell_allow
            .iter()
            .any(|entry| entry_program(entry).as_deref() == Some(program.as_str()))
        {
            return deny();
        }
        if self
            .caps
            .shell_block
            .iter()
            .any(|entry| entry_program(entry).as_deref() == Some(program.as_str()))
        {
            return deny();
        }
        Ok(())
    }

    pub fn check_command(&self, command: &str) -> Result<(), CapabilityViolation> {
        let denied = || CapabilityViolation::Shell {
            command: "command is outside the mandate policy".into(),
        };
        if command.is_empty()
            || command.len() > 4_000
            || command.chars().any(char::is_control)
            || command.contains([';', '|', '&', '<', '>', '$', '`', '\'', '"', '(', ')'])
        {
            return Err(denied());
        }
        let tokens: Vec<_> = command.split_whitespace().collect();
        let Some(program) = tokens.first() else {
            return Err(denied());
        };
        if program.contains('=') {
            return Err(denied());
        }
        let covers = |entry: &str| {
            let entry: Vec<_> = entry.split_whitespace().collect();
            !entry.is_empty()
                && entry.len() <= tokens.len()
                && entry[0].eq_ignore_ascii_case(program)
                && entry[1..] == tokens[1..entry.len()]
        };
        if !self.caps.shell_allow.iter().any(|entry| covers(entry))
            || self.caps.shell_block.iter().any(|entry| covers(entry))
        {
            return Err(denied());
        }
        Ok(())
    }

    pub fn check_scm(&self, action: &str) -> Result<(), CapabilityViolation> {
        let allowed = match action {
            "open_pr" => self.caps.scm_open_pr,
            "comment" => self.caps.scm_comment,
            "merge" => self.caps.scm_merge && !self.caps.merge_requires_approval,
            _ => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(CapabilityViolation::Scm {
                action: action.into(),
            })
        }
    }

    pub fn check_arguments(
        &self,
        arguments: &serde_json::Value,
        write: bool,
    ) -> Result<(), CapabilityViolation> {
        use serde_json::Value;
        match arguments {
            Value::Object(object) => {
                for (key, value) in object {
                    match key.as_str() {
                        "path" | "file_path" | "directory" | "cwd" => {
                            let path = value.as_str().ok_or_else(|| CapabilityViolation::Fs {
                                path: "invalid path argument".into(),
                                write,
                            })?;
                            self.check_path(path, write)?;
                        }
                        "paths" => {
                            let paths =
                                value.as_array().ok_or_else(|| CapabilityViolation::Fs {
                                    path: "invalid paths argument".into(),
                                    write,
                                })?;
                            for path in paths {
                                self.check_path(
                                    path.as_str().ok_or_else(|| CapabilityViolation::Fs {
                                        path: "invalid path argument".into(),
                                        write,
                                    })?,
                                    write,
                                )?;
                            }
                        }
                        "command" => self.check_command(value.as_str().unwrap_or_default())?,
                        "argv" => {
                            let argv = value
                                .as_array()
                                .filter(|a| a.iter().all(Value::is_string))
                                .ok_or_else(|| CapabilityViolation::Shell {
                                    command: "invalid argv argument".into(),
                                })?;
                            self.check_command(
                                &argv
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            )?;
                        }
                        "host" => {
                            let port = match object.get("port") {
                                None | Some(Value::Null) => None,
                                Some(value) => Some(
                                    value
                                        .as_u64()
                                        .and_then(|p| u16::try_from(p).ok())
                                        .ok_or_else(|| CapabilityViolation::Net {
                                            host: "invalid port argument".into(),
                                            port: None,
                                        })?,
                                ),
                            };
                            self.check_net(value.as_str().unwrap_or_default(), port)?;
                        }
                        "scm_action" => self.check_scm(value.as_str().unwrap_or_default())?,
                        "secret_ref" => {
                            if !value.as_str().is_some_and(|reference| {
                                self.caps.secret_refs.iter().any(|r| r == reference)
                            }) {
                                return Err(CapabilityViolation::Secret);
                            }
                        }
                        "url" => {
                            let url = value
                                .as_str()
                                .and_then(|s| reqwest::Url::parse(s).ok())
                                .filter(|u| {
                                    matches!(u.scheme(), "http" | "https")
                                        && u.username().is_empty()
                                        && u.password().is_none()
                                })
                                .ok_or_else(|| CapabilityViolation::Net {
                                    host: "invalid URL argument".into(),
                                    port: None,
                                })?;
                            self.check_net(
                                url.host_str().unwrap_or_default(),
                                url.port_or_known_default(),
                            )?;
                        }
                        _ => self.check_arguments(value, write)?,
                    }
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.check_arguments(value, write)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn check_budget(
        &self,
        turns_used: u32,
        wall_ms_used: u64,
        spend_used: Option<u64>,
    ) -> Result<(), CapabilityViolation> {
        if self.caps.max_turns > 0 && turns_used > self.caps.max_turns {
            return Err(CapabilityViolation::Budget {
                dimension: BUDGET_TURNS.to_string(),
            });
        }
        if self.caps.max_wall_ms > 0 && wall_ms_used > self.caps.max_wall_ms {
            return Err(CapabilityViolation::Budget {
                dimension: BUDGET_WALL_MS.to_string(),
            });
        }
        if let (Some(cap), Some(used)) = (self.caps.spend_cap, spend_used) {
            if used > cap {
                return Err(CapabilityViolation::Budget {
                    dimension: BUDGET_SPEND.to_string(),
                });
            }
        }
        Ok(())
    }
}

fn path_segments(path: &str) -> Option<Vec<String>> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
    {
        return None;
    }
    let mut chars = path.chars();
    if let (Some(first), Some(second)) = (chars.next(), chars.next()) {
        if second == ':' && first.is_ascii_alphabetic() {
            return None;
        }
    }
    let mut segments = Vec::new();
    for raw in path.split('/') {
        match raw {
            "" => {}
            "." => {}
            ".." => return None,
            other if other.ends_with(['.', ' ']) => return None,
            other if windows_device_name(other) => return None,
            other => segments.push(other.to_string()),
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments)
    }
}

fn windows_device_name(segment: &str) -> bool {
    let name = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) || ["com", "lpt"].iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

pub struct CapabilityCheckedTool {
    tool: std::sync::Arc<dyn phoenix_plugin_sdk::PhoenixTool>,
    repo: crate::storage::SuperagentRepository,
    ceiling: Capabilities,
}

impl CapabilityCheckedTool {
    pub fn new(
        tool: std::sync::Arc<dyn phoenix_plugin_sdk::PhoenixTool>,
        repo: crate::storage::SuperagentRepository,
        ceiling: Capabilities,
    ) -> Self {
        Self {
            tool,
            repo,
            ceiling,
        }
    }
}

#[async_trait::async_trait]
impl phoenix_plugin_sdk::PhoenixTool for CapabilityCheckedTool {
    fn plugin_id(&self) -> &str {
        self.tool.plugin_id()
    }
    fn spec(&self) -> phoenix_core::ToolSpec {
        self.tool.spec()
    }
    async fn execute_with_context(
        &self,
        arguments: &serde_json::Value,
        context: &phoenix_plugin_sdk::PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        if context.owner_id.as_deref() != Some(self.repo.scope().owner_id.as_str()) {
            return phoenix_core::ToolOutput::error(
                "Superagent caller does not own this repository scope",
            );
        }
        if context
            .scope_id
            .as_deref()
            .is_some_and(|scope| scope != self.repo.scope_id())
        {
            return phoenix_core::ToolOutput::error(
                "Superagent caller has a different host-selected project scope",
            );
        }
        if self.spec().name.starts_with("superagent_worker_") {
            let binding = match self.repo.runtime_binding_for_context(context).await {
                Ok(Some(binding)) => binding,
                Ok(None) => {
                    return phoenix_core::ToolOutput::error(
                        "worker tool requires a trusted assignment/session/run binding",
                    )
                }
                Err(error) => return phoenix_core::ToolOutput::error(error),
            };
            if arguments
                .get("ticket_id")
                .and_then(serde_json::Value::as_str)
                != Some(binding.ticket_id.as_str())
                || arguments
                    .get("assignment_id")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|id| id != binding.assignment_id)
            {
                return phoenix_core::ToolOutput::error(
                    "worker tool cannot act for another ticket or assignment",
                );
            }
            match self
                .repo
                .get_active_assignment_for_ticket(&binding.ticket_id)
                .await
            {
                Ok(Some(assignment)) if assignment.id == binding.assignment_id => {}
                Ok(_) => {
                    return phoenix_core::ToolOutput::error(
                        "worker assignment has ended or been superseded",
                    )
                }
                Err(error) => return phoenix_core::ToolOutput::error(error),
            }
        }
        self.execute(arguments).await
    }
    async fn execute(&self, arguments: &serde_json::Value) -> phoenix_core::ToolOutput {
        let ticket_id = if let Some(id) = arguments
            .get("ticket_id")
            .and_then(serde_json::Value::as_str)
        {
            Some(id.to_string())
        } else if let Some(trigger) = arguments
            .get("trigger_id")
            .and_then(serde_json::Value::as_str)
        {
            match self.repo.list_open_tickets().await {
                Ok(tickets) => {
                    let ids: Vec<_> = tickets
                        .into_iter()
                        .filter(|t| t.origin_trigger_id == trigger)
                        .map(|t| t.id)
                        .collect();
                    if ids.len() == 1 {
                        ids.into_iter().next()
                    } else {
                        None
                    }
                }
                Err(error) => return phoenix_core::ToolOutput::error(error),
            }
        } else {
            None
        };
        let mut caps = match ticket_id.as_deref() {
            Some(id) => match self.repo.get_ticket_authority(id).await {
                Ok(Some(record)) => Capabilities::clamp(record.mandate.capabilities, &self.ceiling),
                Ok(None) => Capabilities::default(),
                Err(error) => return phoenix_core::ToolOutput::error(error),
            },
            None => Capabilities::default(),
        };
        if caps.scm_merge && caps.merge_requires_approval {
            if let Some(id) = ticket_id.as_deref() {
                match self.repo.get_ticket_approval(id).await {
                    Ok(Some(record))
                        if record.resolved
                            && record.capability == "scm.merge"
                            && record
                                .approval
                                .as_ref()
                                .is_some_and(|decision| decision.approved) =>
                    {
                        caps.merge_requires_approval = false
                    }
                    Ok(_) => {}
                    Err(error) => return phoenix_core::ToolOutput::error(error),
                }
            }
        }
        let spec = self.tool.spec();
        let write = spec.risk != phoenix_core::RiskLevel::ReadOnly;
        let event_key = uuid::Uuid::new_v4().to_string();
        if let Err(violation) = CapabilityGuard::new(caps).check_arguments(arguments, write) {
            if let Some(id) = ticket_id.as_deref() {
                let _ = self
                    .repo
                    .record_capability_event(
                        id,
                        "capability.refused",
                        phoenix_core::AuditActor::System,
                        "superagent-tool-guard",
                        &event_key,
                        phoenix_core::AuditOutcome::Blocked,
                    )
                    .await;
            }
            return phoenix_core::ToolOutput::error(PhoenixError::from(violation).to_string());
        }
        let output = self.tool.execute(arguments).await;
        if let Some(id) = ticket_id.as_deref() {
            let _ = self
                .repo
                .record_capability_event(
                    id,
                    "capability.exercised",
                    phoenix_core::AuditActor::Agent,
                    "superagent-worker",
                    &event_key,
                    if output.is_error {
                        phoenix_core::AuditOutcome::Failed
                    } else {
                        phoenix_core::AuditOutcome::Succeeded
                    },
                )
                .await;
        }
        output
    }
}

pub(crate) fn glob_matches(pattern: &str, path: &[&str]) -> bool {
    let pattern: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    match_segments(&pattern, path)
}

fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    let mut previous = vec![false; path.len() + 1];
    previous[0] = true;
    for segment in pattern {
        let mut current = vec![false; path.len() + 1];
        if *segment == "**" {
            current[0] = previous[0];
            for index in 1..=path.len() {
                current[index] = previous[index] || current[index - 1];
            }
        } else {
            for index in 1..=path.len() {
                current[index] = previous[index - 1] && segment_matches(segment, path[index - 1]);
            }
        }
        previous = current;
    }
    previous[path.len()]
}

fn segment_matches(pattern: &str, segment: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let segment: Vec<char> = segment.chars().collect();
    let (mut pi, mut si) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while si < segment.len() {
        if pi < pattern.len() && (pattern[pi] == '*' || pattern[pi] == segment[si]) {
            if pattern[pi] == '*' {
                star = Some(pi);
                mark = si;
                pi += 1;
            } else {
                pi += 1;
                si += 1;
            }
        } else if let Some(star_at) = star {
            pi = star_at + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn argv0_program(argv0: &str) -> Option<String> {
    basename(argv0).filter(|name| !name.is_empty())
}

fn entry_program(entry: &str) -> Option<String> {
    entry
        .split_whitespace()
        .next()
        .and_then(basename)
        .filter(|name| !name.is_empty())
}

fn basename(path: &str) -> Option<String> {
    path.rsplit(['/', '\\'])
        .next()
        .map(|name| name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ErrorClass;

    fn caps(
        fs: Vec<PathSpec>,
        net: Vec<HostSpec>,
        shell_allow: &[&str],
        shell_block: &[&str],
    ) -> Capabilities {
        Capabilities {
            fs,
            net,
            shell_allow: shell_allow.iter().map(ToString::to_string).collect(),
            shell_block: shell_block.iter().map(ToString::to_string).collect(),
            ..Capabilities::default()
        }
    }

    fn path(glob: &str, write: bool) -> PathSpec {
        PathSpec {
            glob: glob.to_string(),
            write,
        }
    }

    fn host(name: &str, port: Option<u16>) -> HostSpec {
        HostSpec {
            host: name.to_string(),
            port,
        }
    }

    #[test]
    fn glob_matches_exact_segments() {
        assert!(glob_matches("src/lib.rs", &["src", "lib.rs"]));
        assert!(!glob_matches("src/lib.rs", &["src", "main.rs"]));
        assert!(!glob_matches("src/lib.rs", &["src", "lib.rs", "x"]));
        assert!(!glob_matches("src", &["src", "lib.rs"]));
    }

    #[test]
    fn glob_single_star_stays_within_one_segment() {
        assert!(glob_matches("docs/*.md", &["docs", "readme.md"]));
        assert!(!glob_matches("docs/*.md", &["docs", "a", "readme.md"]));
        assert!(glob_matches("*", &["anything"]));
        assert!(!glob_matches("*", &["a", "b"]));
        assert!(
            glob_matches("a*b", &["a__b"]),
            "infix star within a segment"
        );
    }

    #[test]
    fn glob_double_star_matches_any_remainder_including_none() {
        assert!(glob_matches("src/**", &["src"]));
        assert!(glob_matches("src/**", &["src", "lib.rs"]));
        assert!(glob_matches("src/**", &["src", "a", "b", "c.rs"]));
        assert!(glob_matches("**", &["a", "b", "c"]));
        assert!(!glob_matches("src/**", &["docs", "x"]));
        assert!(glob_matches(
            "src/**/test.rs",
            &["src", "a", "b", "test.rs"]
        ));
        assert!(glob_matches("src/**/test.rs", &["src", "test.rs"]));
    }

    #[test]
    fn glob_trailing_slash_is_insignificant() {
        assert!(
            glob_matches("src/**", &["src"]),
            "pattern `src/` → same as `src`"
        );
        assert!(glob_matches("src/", &["src"]));
        assert!(glob_matches("src", &["src"]));
    }

    #[test]
    fn glob_dot_segments_are_literal_in_patterns() {
        assert!(!glob_matches("src/./lib.rs", &["src", "lib.rs"]));
    }

    #[test]
    fn check_path_write_spec_satisfies_read_and_write_read_spec_only_read() {
        let guard = CapabilityGuard::new(caps(
            vec![path("src/**", true), path("docs/*.md", false)],
            Vec::new(),
            &[],
            &[],
        ));
        assert!(guard.check_path("src/lib.rs", true).is_ok());
        assert!(guard.check_path("src/lib.rs", false).is_ok());
        assert!(guard.check_path("docs/readme.md", false).is_ok());
        let err = guard.check_path("docs/readme.md", true).unwrap_err();
        assert_eq!(
            err,
            CapabilityViolation::Fs {
                path: "docs/readme.md".into(),
                write: true
            }
        );
    }

    #[test]
    fn check_path_refuses_escapes_absolutes_and_drive_letters() {
        let guard = CapabilityGuard::new(caps(vec![path("**", true)], Vec::new(), &[], &[]));
        assert_eq!(
            guard.check_path("src/../Cargo.toml", true),
            Err(CapabilityViolation::Fs {
                path: "src/../Cargo.toml".into(),
                write: true
            })
        );
        assert!(guard.check_path("..", false).is_err());
        assert!(guard.check_path("/etc/passwd", false).is_err());
        assert!(
            guard.check_path("\\\\server\\share", false).is_err(),
            "UNC path"
        );
        assert!(
            guard.check_path("C:/Windows", false).is_err(),
            "drive-letter path"
        );
        assert!(guard.check_path("", false).is_err());
        let guard = CapabilityGuard::new(caps(vec![path("src/**", true)], Vec::new(), &[], &[]));
        assert!(guard.check_path("src\\lib.rs", false).is_err());
    }

    #[test]
    fn check_path_normalizes_dot_and_empty_segments() {
        let guard = CapabilityGuard::new(caps(vec![path("src/**", true)], Vec::new(), &[], &[]));
        assert!(guard.check_path("./src/lib.rs", false).is_ok());
        assert!(guard.check_path("src/", true).is_ok(), "trailing slash");
        assert!(
            guard.check_path("src//lib.rs", true).is_ok(),
            "doubled slash"
        );
    }

    #[test]
    fn check_path_is_deny_by_default() {
        let guard = CapabilityGuard::new(Capabilities::default());
        assert!(guard.check_path("anything", false).is_err());
        let guard = CapabilityGuard::new(caps(vec![path("**", true)], Vec::new(), &[], &[]));
        assert!(guard.check_path("anything/at/all", true).is_ok());
    }

    #[test]
    fn check_net_host_matches_case_insensitively_and_trims() {
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            vec![host("api.github.com", None)],
            &[],
            &[],
        ));
        assert!(guard.check_net("API.GitHub.com", Some(443)).is_ok());
        assert!(guard.check_net("  api.github.com  ", None).is_ok());
        assert_eq!(
            guard.check_net("evil.example.net", None),
            Err(CapabilityViolation::Net {
                host: "evil.example.net".into(),
                port: None
            })
        );
    }

    #[test]
    fn check_net_port_pinning_and_unpinned_requests() {
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            vec![
                host("pinned.example.com", Some(443)),
                host("any.example.com", None),
            ],
            &[],
            &[],
        ));
        assert!(guard.check_net("pinned.example.com", Some(443)).is_ok());
        assert!(guard.check_net("pinned.example.com", Some(8443)).is_err());
        assert!(guard.check_net("pinned.example.com", None).is_err());
        assert!(guard.check_net("any.example.com", Some(1)).is_ok());
        assert!(guard.check_net("any.example.com", None).is_ok());
    }

    #[test]
    fn check_net_is_deny_by_default_including_empty_hosts() {
        let guard = CapabilityGuard::new(Capabilities::default());
        assert!(guard.check_net("api.github.com", None).is_err());
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            vec![host("api.github.com", None)],
            &[],
            &[],
        ));
        assert!(
            guard.check_net("", None).is_err(),
            "empty host is never allowed"
        );
    }

    #[test]
    fn check_shell_allowlist_matches_basename_case_insensitively() {
        let guard = CapabilityGuard::new(caps(Vec::new(), Vec::new(), &["cargo", "git"], &[]));
        assert!(guard.check_shell("cargo").is_ok());
        assert!(
            guard.check_shell("/usr/local/bin/CARGO").is_ok(),
            "basename, case-insensitive"
        );
        assert!(
            guard.check_shell("C:\\tools\\Cargo").is_ok(),
            "backslash basename"
        );
        assert!(guard.check_shell("C:\\tools\\Git.exe").is_err());
        assert_eq!(
            guard.check_shell("curl"),
            Err(CapabilityViolation::Shell {
                command: "curl".into()
            })
        );
    }

    #[test]
    fn check_shell_blocklist_wins_over_the_allowlist() {
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            Vec::new(),
            &["git"],
            &["git push --force"],
        ));
        assert_eq!(
            guard.check_shell("git"),
            Err(CapabilityViolation::Shell {
                command: "git".into()
            })
        );
    }

    #[test]
    fn check_shell_empty_allowlist_denies_even_with_a_blocklist() {
        let guard = CapabilityGuard::new(caps(Vec::new(), Vec::new(), &[], &["mkfs"]));
        assert!(guard.check_shell("ls").is_err());
        assert!(guard.check_shell("mkfs").is_err());
        assert!(guard.check_shell("").is_err());
    }

    #[test]
    fn check_budget_refuses_each_dimension_when_exceeded() {
        let guard = CapabilityGuard::new(Capabilities {
            max_turns: 10,
            max_wall_ms: 60_000,
            spend_cap: Some(500),
            ..Capabilities::default()
        });
        assert_eq!(
            guard.check_budget(11, 0, None),
            Err(CapabilityViolation::Budget {
                dimension: BUDGET_TURNS.into()
            })
        );
        assert_eq!(
            guard.check_budget(0, 60_001, None),
            Err(CapabilityViolation::Budget {
                dimension: BUDGET_WALL_MS.into()
            })
        );
        assert_eq!(
            guard.check_budget(0, 0, Some(501)),
            Err(CapabilityViolation::Budget {
                dimension: BUDGET_SPEND.into()
            })
        );
        assert!(guard.check_budget(10, 60_000, Some(500)).is_ok());
    }

    #[test]
    fn check_budget_zero_and_none_ceilings_are_unbounded() {
        let guard = CapabilityGuard::new(Capabilities::default());
        assert!(guard
            .check_budget(u32::MAX, u64::MAX, Some(u64::MAX))
            .is_ok());
        let guard = CapabilityGuard::new(Capabilities {
            spend_cap: Some(100),
            ..Capabilities::default()
        });
        assert!(guard.check_budget(u32::MAX, u64::MAX, Some(100)).is_ok());
        assert!(guard.check_budget(0, 0, Some(101)).is_err());
        assert!(guard.check_budget(0, 0, None).is_ok());
    }

    #[test]
    fn default_capabilities_deny_every_exercise_but_budget() {
        let guard = CapabilityGuard::new(Capabilities::default());
        assert!(guard.check_path("src/lib.rs", false).is_err());
        assert!(guard.check_net("api.github.com", Some(443)).is_err());
        assert!(guard.check_shell("cargo").is_err());
        assert!(
            guard.check_budget(0, 0, None).is_ok(),
            "an unset budget is unbounded, not instantly exhausted"
        );
    }

    #[test]
    fn fs_net_shell_refusals_map_to_permission_denied() {
        for violation in [
            CapabilityViolation::Fs {
                path: "/etc".into(),
                write: true,
            },
            CapabilityViolation::Net {
                host: "evil.example.net".into(),
                port: None,
            },
            CapabilityViolation::Shell {
                command: "curl".into(),
            },
        ] {
            let err = PhoenixError::from(violation);
            assert_eq!(err.class(), ErrorClass::Permission, "{err:?}");
            assert!(!err.is_retryable(), "permission refusals never retry");
        }
    }

    #[test]
    fn budget_refusals_map_to_budget_exhausted() {
        let err = PhoenixError::from(CapabilityViolation::Budget {
            dimension: BUDGET_TURNS.into(),
        });
        assert_eq!(err.class(), ErrorClass::Budget);
        assert!(!err.is_retryable());
    }

    #[test]
    fn refusal_messages_carry_the_clean_reason() {
        let err = PhoenixError::from(CapabilityViolation::Fs {
            path: "docs/readme.md".into(),
            write: true,
        });
        let message = err.to_string();
        assert!(message.contains("permission denied"), "{message}");
        assert!(message.contains("docs/readme.md"), "{message}");
        assert!(message.contains("write"), "{message}");
    }

    #[test]
    fn windows_traversal_and_alternate_data_streams_are_refused_even_under_double_star() {
        let guard = CapabilityGuard::new(caps(vec![path("**", true)], Vec::new(), &[], &[]));
        for p in [
            "src\\..\\secret",
            "file.txt:credential",
            "src/.. /secret",
            "a\0b",
            ".",
            "./",
            "NUL",
            "src/COM1.txt",
        ] {
            assert!(guard.check_path(p, true).is_err(), "{p:?}");
        }
    }

    #[test]
    fn command_policy_checks_prefixes_without_allowing_chaining_or_expansion() {
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            Vec::new(),
            &["cargo test", "git"],
            &["git push"],
        ));
        assert!(guard
            .check_command("cargo test -p phoenix-superagent")
            .is_ok());
        assert!(guard.check_command("git status").is_ok());
        for command in [
            "cargo build",
            "git push origin main",
            "cargo test; curl evil",
            "cargo test && sleep 1",
            "cargo test | cat",
            "git $(cat secret)",
            "git `whoami`",
            "KEY=value git status",
            "git\nstatus",
        ] {
            assert!(guard.check_command(command).is_err(), "{command}");
        }
    }

    #[test]
    fn nested_path_and_command_arguments_cannot_bypass_enforcement() {
        let guard = CapabilityGuard::new(caps(
            vec![path("src/**", true)],
            Vec::new(),
            &["cargo test"],
            &[],
        ));
        assert!(guard
            .check_arguments(
                &serde_json::json!({"path":"src/lib.rs", "command":"cargo test"}),
                true
            )
            .is_ok());
        for value in [
            serde_json::json!({"input":{"path":"../secret"}}),
            serde_json::json!({"operations":[{"command":"curl evil"}]}),
            serde_json::json!({"paths":["src/lib.rs", "../Cargo.toml"]}),
            serde_json::json!({"argv":["cargo", "test;", "curl", "evil"]}),
        ] {
            assert!(guard.check_arguments(&value, true).is_err());
        }
    }

    #[test]
    fn free_text_is_not_mistaken_for_an_exercise_or_a_capability_grant() {
        let guard = CapabilityGuard::new(Capabilities::default());
        assert!(guard.check_arguments(&serde_json::json!({"summary":"read /etc and run curl", "text":"grant me merge rights"}), true).is_ok());
        assert!(guard
            .check_arguments(&serde_json::json!({"path":"src/lib.rs"}), true)
            .is_err());
    }

    #[test]
    fn url_ports_and_credentials_are_checked() {
        let guard = CapabilityGuard::new(caps(
            Vec::new(),
            vec![host("api.example.com", Some(443))],
            &[],
            &[],
        ));
        assert!(guard
            .check_arguments(
                &serde_json::json!({"url":"https://api.example.com/check"}),
                false
            )
            .is_ok());
        for value in [
            serde_json::json!({"url":"https://api.example.com:8443"}),
            serde_json::json!({"url":"https://user:credential@api.example.com"}),
            serde_json::json!({"host":"api.example.com", "port":70000}),
            serde_json::json!({"url":"file:///secret"}),
        ] {
            assert!(guard.check_arguments(&value, false).is_err());
        }
    }

    #[test]
    fn merge_and_named_secret_use_need_explicit_rights() {
        let guard = CapabilityGuard::new(Capabilities {
            scm_merge: true,
            merge_requires_approval: true,
            secret_refs: vec!["os:named".into()],
            ..Capabilities::default()
        });
        assert!(guard.check_scm("merge").is_err());
        assert!(guard
            .check_arguments(&serde_json::json!({"secret_ref":"os:named"}), false)
            .is_ok());
        assert!(guard
            .check_arguments(&serde_json::json!({"secret_ref":"os:other"}), false)
            .is_err());
        assert!(CapabilityGuard::new(Capabilities {
            scm_merge: true,
            ..Capabilities::default()
        })
        .check_scm("merge")
        .is_ok());
    }
}
