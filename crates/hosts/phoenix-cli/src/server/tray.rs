//! Windows notification-area integration.
//!
//! `phoenix tray` puts a real icon in the notification area that reports the agent's
//! health, opens the UI, starts/stops/restarts the always-on service, and toggles
//! "run at login".
//!
//! The icon itself is a WinForms `NotifyIcon` hosted by a hidden PowerShell process.
//! That is a deliberate split, not a shortcut:
//!
//! * the tray needs a Windows message loop and shell integration (`Shell_NotifyIcon`);
//! * Phoenix's Rust binary must stay a console/server program that works with no
//!   window station at all (services, CI, SSH);
//! * a crash in the tray host cannot take the agent down, and `phoenix tray` stays a
//!   thin launcher that is trivial to observe and restart.
//!
//! The host script is embedded in the binary (`assets/tray.ps1`), written next to the
//! runtime state on each launch so it can never drift from the binary, and started
//! hidden. Registration for login is a per-user `Run` key, which is what
//! `phoenix service install` does for the server itself.
//!
//! The icon is the project's own logo (`assets/phoenix.ico`), embedded the same way
//! and written next to the host on each launch. The notification area shows the same
//! mark the product's own surfaces use, rather than a drawing of it.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Per-user startup key, the same mechanism Windows uses for login items.
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
/// Value name under [`RUN_KEY`].
const RUN_VALUE: &str = "PhoenixTray";
/// The tray host, embedded so the written copy always matches this binary.
const SCRIPT: &str = include_str!("../../assets/tray.ps1");
/// The Phoenix logo, embedded so the notification area shows the product's own
/// mark rather than a drawn approximation of it.
///
/// The file carries the sizes Windows asks for (16 to 256), so the icon is crisp
/// at whatever scale the desktop runs.
const ICON: &[u8] = include_bytes!("../../assets/phoenix.ico");

/// What `phoenix tray` was asked to do.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Register the tray to start with Windows.
    pub install: bool,
    /// Remove the startup registration.
    pub uninstall: bool,
    /// Report the registration and the server's health, then exit.
    pub status: bool,
    /// Open the web UI instead of starting the tray.
    pub open: bool,
    /// Do not print the launch banner.
    pub quiet: bool,
}

/// Directory holding the written host script and its pid file.
fn tray_dir() -> PathBuf {
    phoenix_supervisor::state::state_home().join("tray")
}

/// The marker a tray quit leaves behind.
///
/// The watchdog reads it: a quit is a sanctioned stop of the icon, so the watchdog
/// must not bring the icon straight back. An explicit `phoenix tray` (including the
/// login entry) clears it, so the tray returns at the next logon.
pub(crate) fn stop_marker() -> PathBuf {
    tray_dir().join("tray.stop")
}

const DEFAULT_UI_URL: &str = "http://127.0.0.1:3000";

fn frontend_url() -> Result<String> {
    if let Ok(value) = std::env::var("PHOENIX_FRONTEND_URL") {
        let url =
            reqwest::Url::parse(value.trim()).context("PHOENIX_FRONTEND_URL is not a valid URL")?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            anyhow::bail!("PHOENIX_FRONTEND_URL must be an absolute HTTP(S) URL");
        }
        return Ok(url.to_string());
    }
    // If port 3000 is already active, prefer it (e.g. dev server)
    if std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 3000)),
        std::time::Duration::from_millis(200),
    )
    .is_ok()
    {
        return Ok(DEFAULT_UI_URL.to_string());
    }
    // Otherwise open the server's own port where phoenix-api serves the web UI
    Ok(format!("http://127.0.0.1:{}", server_port()))
}

/// Login entries have no working directory. Locate the project instead of
/// trying to write tray state beneath Windows/System32.
fn prepare_workspace(exe: &std::path::Path) -> Result<PathBuf> {
    // A global AppData config must not make a project-specific login entry use
    // Windows/System32 as its working directory for relative datastore paths.
    if std::env::var_os("PHOENIX_CONFIG").is_none()
        && !std::env::current_dir()?.join("phoenix.toml").is_file()
    {
        if let Some(root) = exe
            .ancestors()
            .find(|path| path.join("phoenix.toml").is_file())
        {
            std::env::set_current_dir(root)
                .context("the Phoenix tray workspace could not be selected")?;
            phoenix_config::load_dotenv();
        }
    }
    std::env::current_dir().context("the Phoenix tray working directory could not be located")
}

/// Port the tray probes and opens.
fn server_port() -> u16 {
    phoenix_config::Config::load()
        .map(|config| config.server.port)
        .unwrap_or(8181)
}

/// Run the requested tray action.
pub fn run(options: Options) -> Result<i32> {
    let exe = std::env::current_exe().context("the Phoenix program could not be located")?;
    let _workspace = prepare_workspace(&exe)?;
    let port = server_port();

    if options.install {
        install_autostart(&exe)?;
        println!("registered \"{RUN_VALUE}\" to start the tray at login");
        println!("  launcher: {}", launcher_path().display());
    }
    if options.uninstall {
        uninstall_autostart()?;
        println!("removed the \"{RUN_VALUE}\" startup registration");
    }
    if options.status {
        println!(
            "startup:  {}",
            if autostart_installed() {
                "registered"
            } else {
                "not registered"
            }
        );
        println!(
            "icon:     {}",
            if pid_alive() {
                "running"
            } else {
                "not running"
            }
        );
        println!("server:   {}", health_summary(port));
        println!("ui:       {}", frontend_url()?);
        println!("tray log: {}", tray_dir().join("stderr.log").display());
        return Ok(0);
    }
    if options.open {
        open_ui()?;
        return Ok(0);
    }
    if options.install || options.uninstall {
        return Ok(0);
    }

    launch(&exe, port, options.quiet)?;
    Ok(0)
}

/// Quote a string as a single-quoted PowerShell literal.
fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Spawn a long-lived child fully detached from the launching terminal.
///
/// A direct `CreateProcess` child inherits every inheritable handle the
/// launcher holds, including the terminal's stdout/stderr pipes: the terminal
/// then hangs until the child exits, and closing the terminal takes the child
/// (the tray icon) with it. `Start-Process` goes through ShellExecute, which
/// inherits no handles; the short-lived outer PowerShell exits immediately.
pub(crate) fn spawn_detached(
    program: &str,
    args: &[String],
    working_dir: &std::path::Path,
) -> std::io::Result<std::process::Child> {
    spawn_detached_with_env(program, args, working_dir, &[])
}

/// Spawn a detached child with explicit environment variables.
///
/// The watchdog is started by Task Scheduler, whose process has no inherited Phoenix
/// environment. It uses this to pass `PHOENIX_CONFIG` and the workspace to the process
/// it starts, so a repaired supervisor or tray is the same installation the operator
/// registered rather than a second, empty one.
pub(crate) fn spawn_detached_with_env(
    program: &str,
    args: &[String],
    working_dir: &std::path::Path,
    env: &[(String, String)],
) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        let list = args
            .iter()
            .map(|arg| ps_quote(arg))
            .collect::<Vec<_>>()
            .join(", ");
        let mut assignments = String::new();
        for (key, value) in env {
            assignments.push_str(&format!("$env:{} = {}; ", key, ps_quote(value)));
        }
        let command_line = format!(
            "{assignments}Start-Process -FilePath {} -ArgumentList @({list}) -WorkingDirectory {} -WindowStyle Hidden",
            ps_quote(program),
            ps_quote(&working_dir.to_string_lossy()),
        );
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &command_line,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        cmd.spawn()
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .envs(env.iter().map(|(key, value)| (key, value)))
            .current_dir(working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
    }
}

/// Start the supervised agent when it is not already answering.
///
/// The tray is the surface an operator sees at login, so it is the right place to bring
/// the agent up. Doing it here (rather than inside the PowerShell host) keeps the one
/// step that decides "is Phoenix running" in the binary that owns the service, and it
/// happens before the icon appears, so the icon never starts in a wrong state.
fn ensure_agent(exe: &std::path::Path, port: u16) -> bool {
    // A sanctioned stop must not be bypassed by the tray bringing the agent up.
    let paths =
        phoenix_supervisor::state::ServicePaths::new(phoenix_supervisor::state::state_home());
    if phoenix_supervisor::state::stop_requested(&paths) {
        return false;
    }
    // An alive-but-starting server must not trigger a duplicate supervisor.
    if std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_secs(1),
    )
    .is_ok()
    {
        return false;
    }
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    spawn_detached_with_env(
        &exe.to_string_lossy(),
        &["service".to_string(), "run".to_string()],
        &cwd,
        &config_environment(),
    )
    .is_ok()
}

/// The environment the supervised agent needs to find the operator's configuration.
///
/// The supervisor resolves its configuration from `PHOENIX_CONFIG` first and only
/// then from the working directory. A tray that starts the agent without it would
/// start a supervisor that reads a different configuration than the operator's shell
/// does.
fn config_environment() -> Vec<(String, String)> {
    match phoenix_config::Config::discover_path() {
        Ok(path) => {
            let absolute = std::path::absolute(&path).unwrap_or(path);
            vec![("PHOENIX_CONFIG".to_string(), absolute.display().to_string())]
        }
        Err(_) => Vec::new(),
    }
}

/// Write the host script and start it hidden, detached from this process.
fn launch(exe: &std::path::Path, port: u16, quiet: bool) -> Result<()> {
    // An explicit launch (including the login entry) overrules an earlier quit.
    // Clear the marker before `ensure_agent` asks whether the agent may start, or
    // the launch would bring back the icon but leave the supervisor stopped.
    let _ = std::fs::remove_file(stop_marker());
    let agent_started = ensure_agent(exe, port);
    launch_host(exe, port, quiet)?;
    if agent_started && !quiet {
        println!("  the agent was not answering, so the supervisor was started");
    }
    Ok(())
}

/// Start the tray host without touching the supervisor.
///
/// The watchdog calls this after it has made its own decision about the supervisor.
/// Keeping the host launch separate means the two repairs cannot race each other into
/// starting a second supervisor.
pub(crate) fn ensure_running() -> Result<()> {
    let exe = std::env::current_exe().context("the Phoenix program could not be located")?;
    let _workspace = prepare_workspace(&exe)?;
    let port = server_port();
    launch_host(&exe, port, true)
}

/// Write the host script and start it hidden, detached from this process.
fn launch_host(exe: &std::path::Path, port: u16, quiet: bool) -> Result<()> {
    let dir = tray_dir();
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("the tray directory {} could not be created", dir.display()))?;
    let script = dir.join("tray.ps1");
    std::fs::write(&script, SCRIPT)
        .with_context(|| format!("the tray host could not be written to {}", script.display()))?;
    // The logo travels with the binary: the host is written next to the runtime
    // state, and the icon is written next to the host.
    let icon = dir.join("phoenix.ico");
    std::fs::write(&icon, ICON)
        .with_context(|| format!("the tray icon could not be written to {}", icon.display()))?;

    let log_dir = phoenix_supervisor::state::state_home().join("logs");
    let working_dir = std::env::current_dir()?;
    let ui_url = frontend_url()?;

    // The host runs under an inner PowerShell whose output streams are
    // redirected to the tray logs; the outer Start-Process detaches it without
    // inheriting any of the launcher's handles.
    let mut host_command = format!(
        "& {} -Exe {} -Port {} -UiUrl {} -StateDir {} -WorkingDir {} -LogDir {} -IconPath {}",
        ps_quote(&script.to_string_lossy()),
        ps_quote(&exe.to_string_lossy()),
        port,
        ps_quote(&ui_url),
        ps_quote(&dir.to_string_lossy()),
        ps_quote(&working_dir.to_string_lossy()),
        ps_quote(&log_dir.to_string_lossy()),
        ps_quote(&icon.to_string_lossy()),
    );
    if quiet {
        host_command.push_str(" -Quiet");
    }
    host_command.push_str(&format!(
        " >> {} 2>> {}",
        ps_quote(&dir.join("stdout.log").to_string_lossy()),
        ps_quote(&dir.join("stderr.log").to_string_lossy()),
    ));
    let host_args: Vec<String> = [
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-Command",
        &host_command,
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();

    spawn_detached("powershell", &host_args, &working_dir)
        .context("the PowerShell tray host could not be started")?;
    // The host owns its PID file. A duplicate host exits at the mutex and must
    // never overwrite the live host's PID with its short-lived launcher PID.

    if !quiet {
        println!("Phoenix tray host launched for http://127.0.0.1:{port}");
        println!("  host script: {}", script.display());
        println!("  frontend: {ui_url}");
        println!("  tray log: {}", dir.join("stderr.log").display());
        println!("  right-click the icon for status, server control and startup options");
    }
    Ok(())
}

/// The launcher the login entry runs.
///
/// A login entry has neither a working directory nor the environment the operator
/// installed with. Running `"<exe>" tray` directly therefore resolves a different
/// workspace — and, with a relative database path, a second empty datastore. The
/// launcher pins both before the tray starts.
pub(crate) fn launcher_path() -> PathBuf {
    tray_dir().join("phoenix-tray.ps1")
}

/// The environment and directory the launcher pins.
fn launcher_contents(exe: &std::path::Path) -> Result<String> {
    let mut script = String::from("# Generated by `phoenix tray --install`: do not edit.\n");
    if let Ok(path) = phoenix_config::Config::discover_path() {
        let absolute = std::path::absolute(&path).unwrap_or(path);
        script.push_str(&format!(
            "$env:PHOENIX_CONFIG = {}\n",
            ps_quote(&absolute.to_string_lossy())
        ));
    }
    let workspace =
        std::env::current_dir().context("the Phoenix workspace could not be located")?;
    script.push_str(&format!(
        "Set-Location -LiteralPath {}\n",
        ps_quote(&workspace.to_string_lossy())
    ));
    script.push_str(&format!("& {} tray\n", ps_quote(&exe.to_string_lossy())));
    Ok(script)
}

/// Register the tray launcher under the per-user Run key.
pub(crate) fn install_autostart(exe: &std::path::Path) -> Result<()> {
    let dir = tray_dir();
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("the tray directory {} could not be created", dir.display()))?;
    let launcher = launcher_path();
    std::fs::write(&launcher, launcher_contents(exe)?).with_context(|| {
        format!(
            "the tray launcher could not be written to {}",
            launcher.display()
        )
    })?;
    let command = format!(
        "powershell -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
        launcher.display()
    );
    let status = Command::new("reg")
        .args([
            "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &command, "/f",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("reg.exe could not be run")?;
    if !status.success() {
        anyhow::bail!("the startup registration was rejected by reg.exe (exit {status})");
    }
    Ok(())
}

/// Remove the startup registration. Absent is success.
pub(crate) fn uninstall_autostart() -> Result<()> {
    let status = Command::new("reg")
        .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("reg.exe could not be run")?;
    let _ = std::fs::remove_file(launcher_path());
    if !status.success() {
        // `reg delete` fails when the value is already absent; that is the desired state.
        return Ok(());
    }
    Ok(())
}

/// Whether the startup entry exists.
pub(crate) fn autostart_installed() -> bool {
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Whether the recorded tray process is still alive.
pub(crate) fn pid_alive() -> bool {
    let pid_path = tray_dir().join("tray.pid");
    let Ok(raw) = std::fs::read_to_string(&pid_path) else {
        return false;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        return false;
    };
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .map(|output| {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            text.lines().any(|line| {
                let fields = line.trim_matches('"').split("\",\"").collect::<Vec<_>>();
                fields.len() >= 2
                    && fields[0].eq_ignore_ascii_case("powershell.exe")
                    && fields[1] == pid.to_string()
            })
        })
        .unwrap_or(false)
}

/// A one-line health answer for `--status`.
///
/// Only the status line is read. Draining the whole response waits for a close that a
/// kept-alive connection may never send, which reported a healthy server as "no
/// response".
fn health_summary(port: u16) -> String {
    use std::io::{BufRead, BufReader, Write};

    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_secs(2),
    ) else {
        return "not reachable".to_string();
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)));
    let request =
        format!("GET /api/ready HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return "not reachable".to_string();
    }
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    if reader.read_line(&mut status_line).is_err() || status_line.is_empty() {
        return "no response".to_string();
    }
    if status_line.contains(" 200") {
        "healthy (200)".to_string()
    } else {
        status_line.trim().to_string()
    }
}

/// Open the web UI in the default browser.
fn open_ui() -> Result<()> {
    let url = frontend_url()?;
    ensure_frontend(&url)?;
    let mut open = Command::new("cmd");
    open.args(["/C", "start", "", &url])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    open.status().context("the browser could not be started")?;
    Ok(())
}

/// Opening the tray's UI starts the already-built local frontend on demand.
/// It never installs services, rebuilds source, or starts a second listener.
fn ensure_frontend(url: &str) -> Result<()> {
    let address = reqwest::Url::parse(url)?;
    if !matches!(address.host_str(), Some("127.0.0.1" | "localhost")) {
        return Ok(());
    }
    let port = address.port_or_known_default().unwrap_or(3000);
    if std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_secs(1),
    )
    .is_ok()
    {
        return Ok(());
    }
    if port == server_port() {
        return Ok(());
    }
    let frontend = std::env::current_dir()?.join("apps").join("frontend");
    let entry = frontend.join("node_modules/next/dist/bin/next");
    if !entry.is_file() || !frontend.join(".next/BUILD_ID").is_file() {
        return Ok(());
    }
    let logs = phoenix_supervisor::state::state_home().join("logs");
    std::fs::create_dir_all(&logs)?;
    Command::new("node")
        .arg(&entry)
        .args(["start", "-H", "127.0.0.1", "-p", &port.to_string()])
        .current_dir(&frontend)
        .env(
            "PHOENIX_API_URL",
            format!("http://127.0.0.1:{}", server_port()),
        )
        .env("NEXT_PUBLIC_GATEWAY_URL", "/api")
        .env("NODE_OPTIONS", "--max-old-space-size=512")
        .env("NEXT_TELEMETRY_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(logs.join("frontend.stdout.log"))?)
        .stderr(std::fs::File::create(logs.join("frontend.stderr.log"))?)
        .spawn()
        .context("the Phoenix frontend could not be started; Node.js must be on PATH")?;
    Ok(())
}
