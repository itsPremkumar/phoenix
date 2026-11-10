//! Registering the service with the operating system.
//!
//! An always-on service has to come back by itself. The mechanism differs per
//! platform, and the differences are not cosmetic: a systemd unit is not a launchd
//! property list, and neither of them is a Windows scheduled task. What they have in
//! common is the contract, and this module keeps the contract in one place:
//!
//! * the service starts the supervisor, not the server;
//! * the supervisor is restarted when it fails, by the operating system;
//! * the supervisor is told to stop cleanly, so it can stop the server cleanly too;
//! * the registration is removed as cleanly as it was created.
//!
//! Nothing here is executed automatically. The rendered unit is a file an operator can
//! read before it is installed, and the installer reports exactly what it did.

use std::path::{Path, PathBuf};

use phoenix_config::{RestartPolicy, ServiceScope};

/// The operating system the service is registered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceManager {
    /// A systemd user unit.
    SystemdUser,
    /// A systemd system unit.
    SystemdSystem,
    /// A launchd property list.
    Launchd,
    /// A Windows scheduled task.
    WindowsTaskScheduler,
    /// A container, restarted by the container runtime.
    Container,
    /// No registration: the operator runs the supervisor themselves.
    Manual,
}

impl ServiceManager {
    /// The stable label used in reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceManager::SystemdUser => "systemd-user",
            ServiceManager::SystemdSystem => "systemd-system",
            ServiceManager::Launchd => "launchd",
            ServiceManager::WindowsTaskScheduler => "windows-task-scheduler",
            ServiceManager::Container => "container",
            ServiceManager::Manual => "manual",
        }
    }

    /// The manager this platform uses for a scope.
    pub fn detect(scope: ServiceScope) -> Self {
        if cfg!(target_os = "windows") {
            return ServiceManager::WindowsTaskScheduler;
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

/// What the registration is made of.
#[derive(Debug, Clone)]
pub struct ServiceSpec {
    /// The program the supervisor is started with.
    pub program: PathBuf,
    /// The arguments the supervisor is started with.
    pub args: Vec<String>,
    /// The working directory.
    pub working_dir: Option<PathBuf>,
    /// The environment the supervisor is given.
    pub environment: Vec<(String, String)>,
    /// The restart policy the registration should ask for.
    pub restart_policy: RestartPolicy,
    /// How long the operating system waits before it restarts the supervisor, in seconds.
    pub restart_seconds: u64,
    /// The user the service runs as, for a machine-wide registration.
    pub user: Option<String>,
    /// The name of the registration.
    pub label: String,
    /// The log directory, for the platforms that can be told where to write.
    pub log_dir: Option<PathBuf>,
    /// The script a Windows task runs, when the manager needs one.
    ///
    /// Task Scheduler starts an action in a system directory with none of the
    /// environment the installer had, and it parses the action string itself: an
    /// action with several quoted sections is rejected before it is ever stored. The
    /// launcher is a small script that carries the working directory and the
    /// environment into the program, so the action the task stores stays a single
    /// path — the only shape Task Scheduler accepts.
    pub launcher: Option<PathBuf>,
}

/// A rendered registration.
#[derive(Debug, Clone)]
pub struct Registration {
    /// The manager the registration belongs to.
    pub manager: ServiceManager,
    /// Where the registration is written.
    pub path: PathBuf,
    /// The contents of the registration.
    pub contents: String,
    /// The command that starts the service, when the manager has one.
    ///
    /// The command is carried rather than parsed out of the contents: a command line
    /// that is rebuilt by reading a text file is a command line that breaks when the
    /// text is reworded.
    pub command: Option<String>,
    /// What the operator has to do to make it take effect.
    pub activation: String,
    /// What the operator has to do to remove it.
    pub removal: String,
}

/// Render the registration for a manager.
pub fn render(manager: ServiceManager, spec: &ServiceSpec) -> Registration {
    match manager {
        ServiceManager::SystemdUser => render_systemd(spec, false),
        ServiceManager::SystemdSystem => render_systemd(spec, true),
        ServiceManager::Launchd => render_launchd(spec),
        ServiceManager::WindowsTaskScheduler => render_task_scheduler(spec),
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

/// Render a systemd unit.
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
    // A supervisor that is asked to stop has to be given time to stop the server it
    // owns, so the stop timeout is longer than the supervisor's own grace period.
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

/// Render a launchd property list.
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

/// Render the Windows scheduled task command.
fn render_task_scheduler(spec: &ServiceSpec) -> Registration {
    let task_command = windows_task_command(spec);
    let mut contents = String::new();
    contents.push_str(&format!(
        "schtasks /Create /TN \"{}\" /TR \"{}\" /SC ONLOGON /RL LIMITED /F\n",
        spec.label, task_command
    ));
    contents.push_str("\n");
    contents.push_str("The scheduled task starts the supervisor at every logon.\n");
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

/// The command a Windows task runs.
///
/// Task Scheduler starts an action in a system working directory with none of the
/// environment the operator installed from. Phoenix resolves its config, datastore,
/// plugin paths and workspace-relative state from those two things, so both are
/// carried into the program by a launcher script rather than by the action itself.
///
/// The action is deliberately a single quoted path. Task Scheduler parses the action
/// string with its own rules and rejects one that carries several quoted sections,
/// which is what a compound `set`/`cd`/program command looks like to it. The same
/// text is what `--print-only` shows and what the installer registers: a rendered
/// task that differs from the installed one is a task the operator cannot review.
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

/// The script a Windows task runs.
///
/// The script sets the configuration, enters the workspace and runs the program, so
/// the program sees the same installation the operator set up rather than a second,
/// empty one. `cmd` reads a batch file while it runs, so a launcher is never
/// rewritten in place: a changed launcher is a new file, named after its contents.
pub fn windows_task_launcher(spec: &ServiceSpec) -> String {
    let mut script = String::from("@echo off\r\n");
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

/// Escape the characters `cmd` would interpret inside a quoted value.
///
/// A percent sign introduces a variable expansion even inside quotes, so it is
/// doubled; inside a batch file a doubled percent is a literal one.
fn cmd_literal(value: &str) -> String {
    value.replace('%', "%%")
}

/// The Windows task that runs the watchdog pass.
pub const WINDOWS_WATCHDOG_TASK: &str = "com.phoenix.watchdog";

/// Render the Windows watchdog task.
///
/// The logon task starts the supervisor, but nothing restarts a supervisor that dies
/// mid-session: Task Scheduler has no crash-restart for it. This task runs the one-shot
/// `service ensure` pass every minute instead. The pass is short-lived by design — a
/// watchdog loop can freeze, but a scheduled one-shot cannot: the scheduler itself is
/// the layer that keeps the watchdog alive.
pub fn render_task_scheduler_watchdog(spec: &ServiceSpec) -> Registration {
    let task_command = windows_task_command(spec);
    let mut contents = String::new();
    contents.push_str(&format!(
        "schtasks /Create /TN \"{}\" /TR \"{}\" /SC MINUTE /MO 1 /RL LIMITED /F\n",
        spec.label, task_command
    ));
    contents.push_str("\n");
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

/// Render the container registration.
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

/// The command line a unit runs.
fn command_line(spec: &ServiceSpec) -> String {
    let program = spec.program.display().to_string();
    if spec.args.is_empty() {
        program
    } else {
        format!("{} {}", program, spec.args.join(" "))
    }
}

/// Escape the characters that are not allowed in an XML text node.
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The systemd user configuration directory.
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

/// The launchd agent directory.
pub fn launchd_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Library").join("LaunchAgents");
    }
    PathBuf::from("Library/LaunchAgents")
}

/// The Windows startup folder, for a per-user registration.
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

/// Write a registration to disk.
pub fn write_registration(registration: &Registration) -> std::io::Result<()> {
    if registration.path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = registration.path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&registration.path, &registration.contents)
}

/// Remove a registration from disk.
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
            user: None,
            label: label.to_string(),
            log_dir: None,
            launcher: Some(PathBuf::from(r"C:\phoenix\service\launcher.cmd")),
        }
    }

    #[test]
    fn the_windows_task_runs_one_launcher_script() {
        let command = windows_task_command(&spec(vec!["service", "run"], "com.phoenix.agent"));
        assert_eq!(
            command, r#"cmd /d /c "C:\phoenix\service\launcher.cmd""#,
            "the action must be a single path Task Scheduler can store"
        );
    }

    #[test]
    fn the_launcher_pins_the_workspace_and_config() {
        let launcher = windows_task_launcher(&spec(vec!["service", "run"], "com.phoenix.agent"));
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
        let mut plain = spec(vec!["service", "run"], "com.phoenix.agent");
        plain.launcher = None;
        assert_eq!(
            windows_task_command(&plain),
            r#""C:\phoenix\phoenix.exe" service run"#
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
