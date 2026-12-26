use std::path::{Path, PathBuf};

use phoenix_config::{RestartPolicy, ServiceScope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceManager {
    SystemdUser,
    SystemdSystem,
    Launchd,
    WindowsTaskScheduler,
    /// A session-0 task that starts at boot without an interactive logon.
    WindowsOnStartTask,
    Container,
    Manual,
}

impl ServiceManager {
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceManager::SystemdUser => "systemd-user",
            ServiceManager::SystemdSystem => "systemd-system",
            ServiceManager::Launchd => "launchd",
            ServiceManager::WindowsTaskScheduler => "windows-task-scheduler",
            ServiceManager::WindowsOnStartTask => "windows-onstart-task",
            ServiceManager::Container => "container",
            ServiceManager::Manual => "manual",
        }
    }

    pub fn detect(scope: ServiceScope) -> Self {
        if cfg!(target_os = "windows") {
            return match scope {
                // System scope is the only way to survive a reboot without an
                // interactive logon (SL-07). It runs in session 0 as SYSTEM.
                ServiceScope::System => ServiceManager::WindowsOnStartTask,
                ServiceScope::User => ServiceManager::WindowsTaskScheduler,
            };
        }
        if cfg!(target_os = "macos") {
            return ServiceManager::Launchd;
        }
        match scope {
            ServiceScope::System => ServiceManager::SystemdSystem,
            ServiceScope::User => ServiceManager::SystemdUser,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServiceSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub environment: Vec<(String, String)>,
    pub restart_policy: RestartPolicy,
    pub restart_seconds: u64,
    pub scope: ServiceScope,
    pub user: Option<String>,
    pub label: String,
    pub log_dir: Option<PathBuf>,
    pub launcher: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub manager: ServiceManager,
    pub path: PathBuf,
    pub contents: String,
    pub command: Option<String>,
    pub activation: String,
    pub removal: String,
}

pub fn render(manager: ServiceManager, spec: &ServiceSpec) -> Registration {
    match manager {
        ServiceManager::SystemdUser => render_systemd(spec, false),
        ServiceManager::SystemdSystem => render_systemd(spec, true),
        ServiceManager::Launchd => render_launchd(spec),
        ServiceManager::WindowsTaskScheduler => render_task_scheduler(spec),
        ServiceManager::WindowsOnStartTask => render_task_scheduler_onstart(spec),
        ServiceManager::Container => render_container(spec),
        ServiceManager::Manual => Registration {
            manager,
            path: PathBuf::new(),
            contents: String::new(),
            command: None,
            activation: "run `phoenix service run` yourself".to_string(),
            removal: "stop the supervisor with a Ctrl+C or `phoenix service stop`".to_string(),
        },
    }
}

fn render_systemd(spec: &ServiceSpec, machine_wide: bool) -> Registration {
    let mut unit = String::new();
    unit.push_str("[Unit]\n");
    unit.push_str("Description=Phoenix always-on agent runtime\n");
    unit.push_str("Documentation=https://github.com/itsPremkumar/phoenix\n");
    unit.push_str("After=network-online.target\n");
    unit.push_str("Wants=network-online.target\n");
    unit.push_str("\n[Service]\n");
    unit.push_str("Type=simple\n");
    unit.push_str(&format!("ExecStart={}\n", command_line(spec)));
    if let Some(directory) = &spec.working_dir {
        unit.push_str(&format!("WorkingDirectory={}\n", directory.display()));
    }
    for (key, value) in &spec.environment {
        unit.push_str(&format!("Environment=\"{}={}\"\n", key, value));
    }
    if let Some(user) = &spec.user {
        if machine_wide {
            unit.push_str(&format!("User={user}\n"));
            unit.push_str(&format!("Group={user}\n"));
        }
    }
    unit.push_str(&format!(
        "Restart={}\n",
        match spec.restart_policy {
            RestartPolicy::Never => "no",
            RestartPolicy::OnFailure => "on-failure",
            RestartPolicy::Always => "always",
        }
    ));
    unit.push_str(&format!("RestartSec={}\n", spec.restart_seconds.max(1)));
    unit.push_str("TimeoutStopSec=60\n");
    unit.push_str("KillSignal=SIGTERM\n");
    unit.push_str("\n[Install]\n");
    unit.push_str(if machine_wide {
        "WantedBy=multi-user.target\n"
    } else {
        "WantedBy=default.target\n"
    });
    let (path, activation, removal) = if machine_wide {
        (
            PathBuf::from("/etc/systemd/system/phoenix.service"),
            "run `systemctl daemon-reload && systemctl enable --now phoenix`".to_string(),
            "run `systemctl disable --now phoenix` and delete the unit file".to_string(),
        )
    } else {
        (
            systemd_user_dir().join("phoenix.service"),
            "run `systemctl --user daemon-reload && systemctl --user enable --now phoenix`"
                .to_string(),
            "run `systemctl --user disable --now phoenix` and delete the unit file".to_string(),
        )
    };
    Registration {
        manager: if machine_wide {
            ServiceManager::SystemdSystem
        } else {
            ServiceManager::SystemdUser
        },
        path,
        contents: unit,
        command: None,
        activation,
        removal,
    }
}

fn render_launchd(spec: &ServiceSpec) -> Registration {
    let mut plist = String::new();
    plist.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    plist.push_str(
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
    );
    plist.push_str("<plist version=\"1.0\">\n<dict>\n");
    plist.push_str(&format!(
        "  <key>Label</key>\n  <string>{}</string>\n",
        spec.label
    ));
    plist.push_str("  <key>ProgramArguments</key>\n  <array>\n");
    plist.push_str(&format!(
        "    <string>{}</string>\n",
        xml_escape(&spec.program.display().to_string())
    ));
    for argument in &spec.args {
        plist.push_str(&format!("    <string>{}</string>\n", xml_escape(argument)));
    }
    plist.push_str("  </array>\n");
    plist.push_str("  <key>RunAtLoad</key>\n  <true/>\n");
    plist.push_str("  <key>KeepAlive</key>\n  <true/>\n");
    if let Some(directory) = &spec.working_dir {
        plist.push_str(&format!(
            "  <key>WorkingDirectory</key>\n  <string>{}</string>\n",
            xml_escape(&directory.display().to_string())
        ));
    }
    if !spec.environment.is_empty() {
        plist.push_str("  <key>EnvironmentVariables</key>\n  <dict>\n");
        for (key, value) in &spec.environment {
            plist.push_str(&format!(
                "    <key>{}</key>\n    <string>{}</string>\n",
                xml_escape(key),
                xml_escape(value)
            ));
        }
        plist.push_str("  </dict>\n");
    }
    if let Some(log_dir) = &spec.log_dir {
        plist.push_str(&format!(
            "  <key>StandardOutPath</key>\n  <string>{}</string>\n",
            xml_escape(&log_dir.join("supervisor.log").display().to_string())
        ));
        plist.push_str(&format!(
            "  <key>StandardErrorPath</key>\n  <string>{}</string>\n",
            xml_escape(&log_dir.join("supervisor.err.log").display().to_string())
        ));
    }
    plist.push_str("</dict>\n</plist>\n");
    let path = launchd_dir().join(format!("{}.plist", spec.label));
    Registration {
        manager: ServiceManager::Launchd,
        path,
        contents: plist,
        command: None,
        activation: "run `launchctl load -w <the property list>`".to_string(),
        removal: "run `launchctl unload -w <the property list>` and delete it".to_string(),
    }
}

fn render_task_scheduler(spec: &ServiceSpec) -> Registration {
    let task_command = windows_task_command(spec);
    let mut contents = String::new();
    contents.push_str(&format!(
        "schtasks /Create /TN \"{}\" /TR \"{}\" /SC ONLOGON /RL LIMITED /F\n",
        spec.label, task_command
    ));
    contents.push('\n');
    contents.push_str("The scheduled task starts the supervisor at every logon.\n");
    contents.push_str(
        "PREREQUISITE: this user-scope task needs an interactive logon; after a reboot\n",
    );
    contents.push_str("Phoenix stays down until someone logs on. Install with --system (or set\n");
    contents.push_str(
        "service.scope = \"system\") for a session-0 ONSTART task that needs no login.\n",
    );
    contents.push_str("To start it now:\n");
    contents.push_str(&format!("schtasks /Run /TN \"{}\"\n", spec.label));
    contents.push_str("\nTo remove it:\n");
    contents.push_str(&format!("schtasks /Delete /TN \"{}\" /F\n", spec.label));
    Registration {
        manager: ServiceManager::WindowsTaskScheduler,
        path: PathBuf::new(),
        contents,
        command: Some(task_command),
        activation: "run the `schtasks` command above from an elevated prompt".to_string(),
        removal: "run `schtasks /Delete /TN \"<the task name>\" /F`".to_string(),
    }
}

/// A boot-time, session-0 registration. This avoids the interactive-logon
/// prerequisite of the ONLOGON task (SL-07). Output and state go to the
/// canonical system home pinned in the launcher by `windows_task_launcher`.
fn render_task_scheduler_onstart(spec: &ServiceSpec) -> Registration {
    let task_command = windows_task_command(spec);
    let mut contents = String::new();
    contents.push_str(&format!(
        "schtasks /Create /TN \"{}\" /TR \"{}\" /SC ONSTART /RU SYSTEM /RL HIGHEST /F\n",
        spec.label, task_command
    ));
    contents.push('\n');
    contents.push_str("The task starts the supervisor at boot in session 0 as SYSTEM;\n");
    contents.push_str("no interactive logon is required. The tray is a separate, per-user\n");
    contents.push_str("registration and is optional for headless operation.\n");
    contents.push_str("\nTo start it now:\n");
    contents.push_str(&format!("schtasks /Run /TN \"{}\"\n", spec.label));
    contents.push_str("\nTo remove it:\n");
    contents.push_str(&format!("schtasks /Delete /TN \"{}\" /F\n", spec.label));
    Registration {
        manager: ServiceManager::WindowsOnStartTask,
        path: PathBuf::new(),
        contents,
        command: Some(task_command),
        activation: "run the `schtasks` command above from an elevated prompt".to_string(),
        removal: format!("run `schtasks /Delete /TN \"{}\" /F`", spec.label),
    }
}

pub fn windows_task_command(spec: &ServiceSpec) -> String {
    match &spec.launcher {
        Some(launcher) => format!("cmd /d /c \"{}\"", launcher.display()),
        None => {
            let program = spec.program.display().to_string();
            let arguments = if spec.args.is_empty() {
                String::new()
            } else {
                format!(" {}", spec.args.join(" "))
            };
            format!("\"{program}\"{arguments}")
        }
    }
}

pub fn windows_task_launcher(spec: &ServiceSpec) -> String {
    let mut script = String::from("@echo off\r\n");
    if spec.scope == ServiceScope::System {
        if let Some(home) = system_state_home() {
            // SYSTEM's APPDATA is not the operator's; pin one canonical state
            // home so logs, journal and pid files are shared and writable.
            script.push_str(&format!(
                "set \"PHOENIX_HOME={}\"\r\n",
                cmd_literal(&home.display().to_string())
            ));
        }
    }
    for (key, value) in &spec.environment {
        script.push_str(&format!("set \"{key}={}\"\r\n", cmd_literal(value)));
    }
    if let Some(directory) = &spec.working_dir {
        script.push_str(&format!(
            "cd /d \"{}\"\r\n",
            cmd_literal(&directory.display().to_string())
        ));
    }
    let arguments = if spec.args.is_empty() {
        String::new()
    } else {
        format!(" {}", spec.args.join(" "))
    };
    script.push_str(&format!(
        "\"{}\"{arguments}\r\n",
        cmd_literal(&spec.program.display().to_string())
    ));
    script
}

fn cmd_literal(value: &str) -> String {
    value.replace('%', "%%")
}

pub const SUPERVISOR_TASK: &str = "com.phoenix.agent";
pub const WINDOWS_WATCHDOG_TASK: &str = "com.phoenix.watchdog";

/// PowerShell that makes a Task Scheduler registration durable for an
/// always-on service. Task Scheduler's default execution limit stops a task
/// after 72 hours, and a start missed while the machine reboots is skipped by
/// default; `PT0S` means no limit and `StartWhenAvailable` catches up.
pub fn durable_task_settings_script(task_name: &str) -> String {
    let task = task_name.replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'; \
         $settings = (Get-ScheduledTask -TaskName '{task}').Settings; \
         $settings.ExecutionTimeLimit = 'PT0S'; \
         $settings.StartWhenAvailable = $true; \
         Set-ScheduledTask -TaskName '{task}' -Settings $settings; \
         if (-not $?) {{ exit 1 }}"
    )
}

pub fn render_task_scheduler_watchdog(spec: &ServiceSpec) -> Registration {
    render_task_scheduler_watchdog_for(spec)
}

pub fn render_task_scheduler_watchdog_for(spec: &ServiceSpec) -> Registration {
    let task_command = windows_task_command(spec);
    let privileges = if spec.scope == ServiceScope::System {
        "/RU SYSTEM /RL HIGHEST"
    } else {
        "/RL LIMITED"
    };
    let mut contents = String::new();
    contents.push_str(&format!(
        "schtasks /Create /TN \"{}\" /TR \"{}\" /SC MINUTE /MO 1 {} /F\n",
        spec.label, task_command, privileges
    ));
    contents.push('\n');
    contents.push_str("The scheduled task runs one watchdog pass every minute.\n");
    contents.push_str("Each pass restarts the supervisor or the tray if it died,\n");
    contents.push_str("and stands down while a stop request is on file.\n");
    contents.push_str("\nTo run a pass now:\n");
    contents.push_str(&format!("schtasks /Run /TN \"{}\"\n", spec.label));
    contents.push_str("\nTo remove it:\n");
    contents.push_str(&format!("schtasks /Delete /TN \"{}\" /F\n", spec.label));
    Registration {
        manager: ServiceManager::WindowsTaskScheduler,
        path: PathBuf::new(),
        contents,
        command: Some(task_command),
        activation: "run the `schtasks` command above".to_string(),
        removal: format!(
            "run `schtasks /Delete /TN \"{}\" /F`",
            WINDOWS_WATCHDOG_TASK
        ),
    }
}

fn render_container(spec: &ServiceSpec) -> Registration {
    let mut contents = String::new();
    contents.push_str("services:\n");
    contents.push_str("  phoenix:\n");
    contents.push_str("    image: phoenix:latest\n");
    contents.push_str("    restart: unless-stopped\n");
    contents.push_str("    command: [\"service\", \"run\"]\n");
    contents.push_str("    environment:\n");
    for (key, value) in &spec.environment {
        contents.push_str(&format!("      - {key}={value}\n"));
    }
    if let Some(directory) = &spec.working_dir {
        contents.push_str(&format!("    working_dir: {}\n", directory.display()));
    }
    contents.push_str("    healthcheck:\n");
    contents.push_str("      test: [\"CMD\", \"phoenix\", \"service\", \"health\"]\n");
    contents.push_str("      interval: 30s\n");
    contents.push_str("      timeout: 5s\n");
    contents.push_str("      retries: 3\n");
    contents.push_str("    stop_grace_period: 60s\n");
    Registration {
        manager: ServiceManager::Container,
        path: PathBuf::new(),
        contents,
        command: None,
        activation: "run `docker compose up -d`".to_string(),
        removal: "run `docker compose down`".to_string(),
    }
}

fn command_line(spec: &ServiceSpec) -> String {
    let program = spec.program.display().to_string();
    if spec.args.is_empty() {
        program
    } else {
        format!("{} {}", program, spec.args.join(" "))
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn systemd_user_dir() -> PathBuf {
    if let Ok(config) = std::env::var("XDG_CONFIG_HOME") {
        if !config.trim().is_empty() {
            return PathBuf::from(config).join("systemd").join("user");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("systemd")
            .join("user");
    }
    PathBuf::from(".config/systemd/user")
}

pub fn launchd_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Library").join("LaunchAgents");
    }
    PathBuf::from("Library/LaunchAgents")
}

pub fn system_state_home() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|root| PathBuf::from(root).join("phoenix"))
}

pub fn windows_startup_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup");
    }
    PathBuf::from("Startup")
}

pub fn write_registration(registration: &Registration) -> std::io::Result<()> {
    if registration.path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = registration.path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&registration.path, &registration.contents)
}

pub fn remove_registration(path: &Path) -> std::io::Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::RestartPolicy;

    fn spec(args: Vec<&str>, label: &str) -> ServiceSpec {
        ServiceSpec {
            program: PathBuf::from(r"C:\phoenix\phoenix.exe"),
            args: args.into_iter().map(str::to_string).collect(),
            working_dir: Some(PathBuf::from(r"C:\phoenix")),
            environment: vec![(
                "PHOENIX_CONFIG".to_string(),
                r"C:\phoenix\phoenix.toml".to_string(),
            )],
            restart_policy: RestartPolicy::Always,
            restart_seconds: 5,
            scope: ServiceScope::User,
            user: None,
            label: label.to_string(),
            log_dir: None,
            launcher: Some(PathBuf::from(r"C:\phoenix\service\launcher.cmd")),
        }
    }

    #[test]
    fn the_windows_task_runs_one_launcher_script() {
        let command = windows_task_command(&spec(vec!["service", "run"], SUPERVISOR_TASK));
        assert_eq!(
            command, r#"cmd /d /c "C:\phoenix\service\launcher.cmd""#,
            "the action must be a single path Task Scheduler can store"
        );
    }

    #[test]
    fn the_launcher_pins_the_workspace_and_config() {
        let launcher = windows_task_launcher(&spec(vec!["service", "run"], SUPERVISOR_TASK));
        assert!(
            launcher.contains("set \"PHOENIX_CONFIG=C:\\phoenix\\phoenix.toml\""),
            "the config path must be set by the launcher: {launcher}"
        );
        assert!(
            launcher.contains("cd /d \"C:\\phoenix\""),
            "the workspace must be pinned by the launcher: {launcher}"
        );
        assert!(
            launcher.contains("\"C:\\phoenix\\phoenix.exe\" service run"),
            "the launcher must run the installed program: {launcher}"
        );
    }

    #[test]
    fn a_launcher_without_a_launcher_runs_the_program_directly() {
        let mut plain = spec(vec!["service", "run"], SUPERVISOR_TASK);
        plain.launcher = None;
        assert_eq!(
            windows_task_command(&plain),
            r#""C:\phoenix\phoenix.exe" service run"#
        );
    }

    #[test]
    fn the_user_task_states_its_interactive_logon_prerequisite() {
        let registration = render_task_scheduler(&spec(vec!["service", "run"], SUPERVISOR_TASK));
        assert!(
            registration.contents.contains("ONLOGON"),
            "the user task still uses ONLOGON: {}",
            registration.contents
        );
        assert!(
            registration.contents.contains("PREREQUISITE"),
            "the logon prerequisite must be explicit: {}",
            registration.contents
        );
    }

    #[test]
    fn the_system_scope_renders_a_session_zero_onstart_task() {
        let mut system = spec(vec!["service", "run"], SUPERVISOR_TASK);
        system.scope = ServiceScope::System;
        let registration = render(ServiceManager::WindowsOnStartTask, &system);
        assert_eq!(registration.manager, ServiceManager::WindowsOnStartTask);
        assert!(
            registration.contents.contains("/SC ONSTART /RU SYSTEM"),
            "the boot task must not need a login: {}",
            registration.contents
        );
        if system_state_home().is_some() {
            assert!(
                windows_task_launcher(&system).contains("set \"PHOENIX_HOME="),
                "system scope must pin its state home: {}",
                windows_task_launcher(&system)
            );
        }
    }

    #[test]
    fn the_durable_settings_script_unlimits_the_named_task() {
        let script = durable_task_settings_script(SUPERVISOR_TASK);
        assert!(script.contains(SUPERVISOR_TASK));
        assert!(script.contains("ExecutionTimeLimit = 'PT0S'"));
        assert!(script.contains("StartWhenAvailable = $true"));
        assert!(
            script.contains("$ErrorActionPreference = 'Stop'"),
            "a failing Get/Set-ScheduledTask must not exit 0: {script}"
        );
        assert!(
            script.contains("exit 1"),
            "the script must set an explicit failure exit code: {script}"
        );
    }

    #[test]
    fn the_watchdog_task_runs_one_ensure_pass_per_minute() {
        let registration =
            render_task_scheduler_watchdog(&spec(vec!["service", "ensure"], WINDOWS_WATCHDOG_TASK));
        assert_eq!(registration.manager, ServiceManager::WindowsTaskScheduler);
        assert!(
            registration.contents.contains("/SC MINUTE /MO 1"),
            "the watchdog must be scheduled every minute: {}",
            registration.contents
        );
        assert!(
            registration
                .command
                .as_deref()
                .is_some_and(|command| command.contains(WINDOWS_WATCHDOG_TASK)
                    || command.contains("launcher")),
            "the watchdog action must name the launcher it runs: {:?}",
            registration.command
        );
        let launcher =
            windows_task_launcher(&spec(vec!["service", "ensure"], WINDOWS_WATCHDOG_TASK));
        assert!(
            launcher.contains("service ensure"),
            "the launcher must run the watchdog pass: {launcher}"
        );
    }
}
