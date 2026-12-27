use anyhow::{Context, Result};
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "PhoenixTray";
const TRAY_TASK: &str = "com.phoenix.tray";

/// Hidden helper processes must never flash a console window; the tray itself
/// may run without a console. Detaching with `CREATE_BREAKAWAY_FROM_JOB` keeps
/// the tray host alive when the parent shell or IDE terminal closes its job
/// object, while falling back cleanly when a restricted job forbids breakaway.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
#[cfg(windows)]
const DETACHED_CREATION_FLAGS: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
#[cfg(windows)]
const BREAKAWAY_CREATION_FLAGS: u32 = DETACHED_CREATION_FLAGS | CREATE_BREAKAWAY_FROM_JOB;

/// How long the tray host may go without a heartbeat before it counts as
/// wedged. The host writes one every few seconds; a minute tolerates a
/// suspended machine or a slow shell without treating a hung host as healthy.
const HOST_STALE_AFTER: Duration = Duration::from_secs(60);
const HOST_STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const HOST_STARTUP_POLL: Duration = Duration::from_millis(250);
const SCRIPT: &str = include_str!("../../../../../powershell/runtime/tray.ps1");
const ICON: &[u8] = include_bytes!("../../../../../assets/icons/phoenix.ico");

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub install: bool,
    pub uninstall: bool,
    pub status: bool,
    pub open: bool,
    pub quiet: bool,
}

fn tray_dir() -> PathBuf {
    phoenix_supervisor::state::state_home().join("tray")
}

pub(crate) fn stop_marker() -> PathBuf {
    tray_dir().join("tray.stop")
}

fn frontend_url(server_port: u16) -> Result<String> {
    if let Ok(value) = std::env::var("PHOENIX_FRONTEND_URL") {
        let url =
            reqwest::Url::parse(value.trim()).context("PHOENIX_FRONTEND_URL is not a valid URL")?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            anyhow::bail!("PHOENIX_FRONTEND_URL must be an absolute HTTP(S) URL");
        }
        return Ok(url.to_string());
    }
    if probe_address(phoenix_config::ports::dev_ui_port())
        .and_then(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(200))
                .ok()
        })
        .is_some()
    {
        return Ok(phoenix_config::ports::dev_ui_url());
    }
    Ok(format!(
        "http://{}:{}",
        phoenix_config::ports::host(),
        server_port
    ))
}

fn frontend_needs_preparation(url: &str, server_port: u16) -> Result<bool> {
    let address = reqwest::Url::parse(url)?;
    let host = phoenix_config::ports::host();
    if !matches!(address.host_str(), Some(value) if value == host || value == "localhost") {
        return Ok(false);
    }
    let port = address
        .port_or_known_default()
        .unwrap_or_else(phoenix_config::ports::dev_ui_port);
    Ok(port != server_port)
}

fn prepare_workspace(exe: &std::path::Path) -> Result<PathBuf> {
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

fn probe_address(port: u16) -> Option<std::net::SocketAddr> {
    (phoenix_config::ports::host(), port)
        .to_socket_addrs()
        .ok()?
        .next()
}

fn server_port() -> u16 {
    phoenix_config::Config::load()
        .map(|config| config.server.port)
        .unwrap_or_else(|_| phoenix_config::ports::phoenix_port())
}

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
        println!("icon:     {}", tray_state());
        println!("server:   {}", health_summary(port));
        println!("ui:       {}", frontend_url(port)?);
        println!("tray log: {}", tray_dir().join("stderr.log").display());
        return Ok(0);
    }
    if options.open {
        open_ui(port)?;
        return Ok(0);
    }
    if options.install || options.uninstall {
        return Ok(0);
    }

    launch(&exe, port, options.quiet)?;
    Ok(0)
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

pub(crate) fn spawn_detached(
    program: &str,
    args: &[String],
    working_dir: &std::path::Path,
) -> std::io::Result<std::process::Child> {
    spawn_detached_with_env(program, args, working_dir, &[])
}

#[cfg(windows)]
fn should_retry_without_breakaway(error: &std::io::Error) -> bool {
    // ERROR_ACCESS_DENIED (5) is returned when the parent Job Object does not
    // grant JOB_OBJECT_LIMIT_BREAKAWAY_OK; ERROR_INVALID_PARAMETER (87) is a
    // defensive fallback for environments that reject the breakaway flag.
    error.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(error.raw_os_error(), Some(5 | 87))
}

#[cfg(windows)]
fn spawn_powershell_hidden(
    command_line: &str,
    creation_flags: u32,
) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;

    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-Command",
        command_line,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    cmd.creation_flags(creation_flags);
    cmd.spawn()
}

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
        match spawn_powershell_hidden(&command_line, BREAKAWAY_CREATION_FLAGS) {
            Ok(child) => Ok(child),
            Err(error) if should_retry_without_breakaway(&error) => {
                tracing::debug!(
                    %error,
                    "detached spawn with CREATE_BREAKAWAY_FROM_JOB was refused by the parent job object; retrying without breakaway"
                );
                spawn_powershell_hidden(&command_line, DETACHED_CREATION_FLAGS)
            }
            Err(error) => Err(error),
        }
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

/// Whether any Phoenix supervisor is already running on this machine,
/// regardless of service scope. The tray runs in the operator's session with
/// the per-user home, while the boot-time service lives under the system home
/// (`%ProgramData%\phoenix`). Checking only the local home is how the tray used
/// to start a second supervisor (and a second server on the same port) beside
/// the SYSTEM task.
fn supervisor_is_running() -> bool {
    crate::server::service::running_supervisor_any_scope().is_some()
}

fn ensure_agent(exe: &std::path::Path, port: u16) -> bool {
    let paths =
        phoenix_supervisor::state::ServicePaths::new(phoenix_supervisor::state::state_home());
    let stop_ttl = phoenix_supervisor::state::stop_request_ttl(
        phoenix_config::ServiceConfig::default().shutdown_grace_seconds,
    );
    if phoenix_supervisor::state::stop_requested(&paths, stop_ttl) {
        return false;
    }
    if probe_address(port)
        .and_then(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1)).ok()
        })
        .is_some()
    {
        return false;
    }
    if supervisor_is_running() {
        // A supervisor in some scope owns the agent; it restarts its own server.
        return false;
    }
    if cfg!(windows)
        && Command::new("schtasks")
            .args(["/Run", "/TN", crate::server::service::SUPERVISOR_TASK])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    {
        return true;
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

fn config_environment() -> Vec<(String, String)> {
    match phoenix_config::Config::discover_path() {
        Ok(path) => {
            let absolute = std::path::absolute(&path).unwrap_or(path);
            vec![("PHOENIX_CONFIG".to_string(), absolute.display().to_string())]
        }
        Err(_) => Vec::new(),
    }
}

fn launch(exe: &std::path::Path, port: u16, quiet: bool) -> Result<()> {
    match std::fs::remove_file(stop_marker()) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("the tray stop marker could not be cleared"),
    }
    let agent_started = ensure_agent(exe, port);
    launch_host(exe, port, quiet)?;
    if agent_started && !quiet {
        println!("  the agent was not answering, so the supervisor was started");
    }
    Ok(())
}

pub(crate) fn ensure_running() -> Result<()> {
    let exe = std::env::current_exe().context("the Phoenix program could not be located")?;
    let _workspace = prepare_workspace(&exe)?;
    let port = server_port();
    launch_host(&exe, port, true)
}

fn launch_host(exe: &std::path::Path, port: u16, quiet: bool) -> Result<()> {
    replace_wedged_host();
    let dir = tray_dir();
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("the tray directory {} could not be created", dir.display()))?;
    let script = dir.join("tray.ps1");
    std::fs::write(&script, SCRIPT)
        .with_context(|| format!("the tray host could not be written to {}", script.display()))?;
    let icon = dir.join("phoenix.ico");
    std::fs::write(&icon, ICON)
        .with_context(|| format!("the tray icon could not be written to {}", icon.display()))?;

    let log_dir = phoenix_supervisor::state::state_home().join("logs");
    let working_dir = std::env::current_dir()?;
    let ui_url = frontend_url(port)?;
    let ensure_frontend = frontend_needs_preparation(&ui_url, port)?;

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
    let switches = host_switches(quiet);
    host_command.push(' ');
    host_command.push_str(switches);
    if ensure_frontend {
        host_command.push_str(" -EnsureFrontend");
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
    wait_for_host_ready(HOST_STARTUP_TIMEOUT)?;

    if !quiet {
        println!(
            "Phoenix tray host launched for http://{}:{port}",
            phoenix_config::ports::host()
        );
        println!("  host script: {}", script.display());
        println!("  frontend: {ui_url}");
        println!("  tray log: {}", dir.join("stderr.log").display());
        println!("  right-click the icon for status, server control and startup options");
    }
    Ok(())
}

fn wait_for_host_ready(timeout: Duration) -> Result<()> {
    if wait_until_ready(timeout, HOST_STARTUP_POLL, tray_host_ready) {
        return Ok(());
    }
    anyhow::bail!(
        "the Phoenix tray host did not become ready within {} seconds; inspect {} and {}",
        timeout.as_secs(),
        tray_dir().join("stdout.log").display(),
        tray_dir().join("stderr.log").display()
    )
}

fn wait_until_ready(
    timeout: Duration,
    poll_interval: Duration,
    mut is_ready: impl FnMut() -> bool,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if is_ready() {
            return true;
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep(poll_interval.min(deadline.saturating_duration_since(now)));
    }
}

pub(crate) fn launcher_path() -> PathBuf {
    tray_dir().join("phoenix-tray.ps1")
}

/// Returns true when `exe` points inside an ephemeral Cargo/build output tree
/// (such as `target/debug` or a temporary Cargo target directory) that may be
/// cleaned or moved after `phoenix tray --install`.
fn looks_like_ephemeral_build_exe(exe: &std::path::Path) -> bool {
    exe.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            component.as_os_str().to_str().is_some_and(|segment| {
                segment.eq_ignore_ascii_case("debug")
                    || segment.eq_ignore_ascii_case("release")
                    || segment.eq_ignore_ascii_case("target")
                    || segment.eq_ignore_ascii_case("phx-t")
                    || segment.eq_ignore_ascii_case("deps")
                    || segment.eq_ignore_ascii_case("temp")
                    || segment.eq_ignore_ascii_case("tmp")
            })
        })
    })
}

/// Prefer a permanent installed `phoenix.exe` when autostart is registered from
/// a transient Cargo build directory so subsequent builds or cleans never break
/// login tray startup.
fn resolve_autostart_exe(
    exe: &std::path::Path,
    program_data: Option<&std::path::Path>,
    local_app_data: Option<&std::path::Path>,
) -> PathBuf {
    if !looks_like_ephemeral_build_exe(exe) {
        return exe.to_path_buf();
    }
    for root in [program_data, local_app_data].into_iter().flatten() {
        let candidate = root.join("phoenix").join("bin").join("phoenix.exe");
        if candidate.is_file() {
            tracing::info!(
                ephemeral = %exe.display(),
                installed = %candidate.display(),
                "registering permanent installed phoenix.exe for tray autostart"
            );
            return candidate;
        }
    }
    exe.to_path_buf()
}

fn launcher_contents(exe: &std::path::Path) -> Result<String> {
    let program_data = std::env::var_os("ProgramData").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let primary_exe =
        resolve_autostart_exe(exe, program_data.as_deref(), local_app_data.as_deref());
    let stdout_log = tray_dir().join("stdout.log");
    let stderr_log = tray_dir().join("stderr.log");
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
    script.push_str(&format!(
        "$phoenixCandidates = @({})\n",
        ps_quote(&primary_exe.to_string_lossy())
    ));
    script.push_str(
        "if ($env:ProgramData) { $phoenixCandidates += (Join-Path $env:ProgramData 'phoenix\\bin\\phoenix.exe') }\n",
    );
    script.push_str(
        "if ($env:LOCALAPPDATA) { $phoenixCandidates += (Join-Path $env:LOCALAPPDATA 'phoenix\\bin\\phoenix.exe') }\n",
    );
    script.push_str(
        "$phoenixExe = $phoenixCandidates | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1\n",
    );
    script.push_str(&format!(
        "if (-not $phoenixExe) {{ 'No installed phoenix.exe was found for tray startup.' >> {}; exit 1 }}\n",
        ps_quote(&stderr_log.to_string_lossy())
    ));
    script.push_str(&format!(
        "& $phoenixExe tray >> {} 2>> {}\n",
        ps_quote(&stdout_log.to_string_lossy()),
        ps_quote(&stderr_log.to_string_lossy())
    ));
    script.push_str("exit $LASTEXITCODE\n");
    Ok(script)
}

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
    install_tray_keepalive_task(exe)?;
    Ok(())
}

fn install_tray_keepalive_task(exe: &std::path::Path) -> Result<()> {
    let program_data = std::env::var_os("ProgramData").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let primary_exe =
        resolve_autostart_exe(exe, program_data.as_deref(), local_app_data.as_deref());
    let task_command = format!("\"{}\" tray --quiet", primary_exe.display());
    let status = Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            TRAY_TASK,
            "/TR",
            &task_command,
            "/SC",
            "MINUTE",
            "/MO",
            "1",
            "/IT",
            "/RL",
            "LIMITED",
            "/F",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("schtasks could not be run")?;
    if !status.success() {
        anyhow::bail!(
            "the tray keepalive task was rejected by schtasks (exit {status}); the login launcher was retained"
        );
    }
    Ok(())
}

pub(crate) fn uninstall_autostart() -> Result<()> {
    let status = Command::new("reg")
        .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("reg.exe could not be run")?;
    if !status.success() {
        anyhow::bail!(
            "the startup registration could not be removed by reg.exe (exit {status}); the launcher was retained"
        );
    }
    let task_status = Command::new("schtasks")
        .args(["/Delete", "/TN", TRAY_TASK, "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("schtasks could not be run")?;
    if !task_status.success() {
        anyhow::bail!(
            "the tray keepalive task could not be removed by schtasks (exit {task_status}); the launcher was retained"
        );
    }
    let launcher = launcher_path();
    match std::fs::remove_file(&launcher) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "the startup launcher {} could not be removed",
                    launcher.display()
                )
            });
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn autostart_installed() -> bool {
    match Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) => status.success(),
        Err(error) => {
            tracing::warn!(%error, "reg.exe could not be run while checking tray startup");
            false
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn autostart_installed() -> bool {
    false
}

/// The tray host pid recorded by the running (or last) host.
fn host_pid() -> Option<u32> {
    let raw = std::fs::read_to_string(tray_dir().join("tray.pid")).ok()?;
    raw.trim().parse().ok()
}

/// Whether the pid really is the PowerShell tray host, so a reused pid is
/// never terminated by mistake. The process name alone is not enough: any
/// other PowerShell could have inherited the old pid, so the command line
/// must actually run the tray script.
fn process_is_tray_host(pid: u32) -> bool {
    let script = format!(
        "$p = Get-CimInstance Win32_Process -Filter 'ProcessId={pid}' -ErrorAction SilentlyContinue; \
         if ($p) {{ $p.CommandLine }}"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .to_ascii_lowercase()
                .contains("tray.ps1")
        })
        .unwrap_or(false)
}

/// Whether the tray host process named by the pid file is still running.
fn host_process_alive() -> bool {
    host_pid().is_some_and(process_is_tray_host)
}

/// The epoch-seconds stamp at the start of the host heartbeat file.
fn parse_heartbeat(raw: &str) -> Option<u64> {
    raw.split_whitespace().next()?.parse().ok()
}

fn parse_heartbeat_pid(raw: &str) -> Option<u32> {
    raw.split_whitespace().find_map(|field| {
        field
            .strip_prefix("pid=")
            .and_then(|value| value.parse().ok())
    })
}

fn heartbeat_is_ready(raw: &str) -> bool {
    if parse_heartbeat(raw).is_none() || parse_heartbeat_pid(raw).is_none() {
        return false;
    }
    match raw
        .split_whitespace()
        .find_map(|field| field.strip_prefix("ready="))
    {
        Some("1") => true,
        Some(_) => false,
        // Older tray hosts wrote a heartbeat only from their message-loop
        // timer. Keep accepting that format while installed binaries update.
        None => true,
    }
}

fn heartbeat_age_from(raw: &str) -> Option<Duration> {
    let stamp = parse_heartbeat(raw)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(Duration::from_secs(now.saturating_sub(stamp)))
}

fn heartbeat_age() -> Option<Duration> {
    let raw = std::fs::read_to_string(tray_dir().join("tray.heartbeat")).ok()?;
    heartbeat_age_from(&raw)
}

fn tray_host_ready() -> bool {
    let Some(pid) = host_pid() else {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(tray_dir().join("tray.heartbeat")) else {
        return false;
    };
    let Some(age) = heartbeat_age_from(&raw) else {
        return false;
    };
    parse_heartbeat_pid(&raw) == Some(pid)
        && heartbeat_is_ready(&raw)
        && age <= HOST_STALE_AFTER
        && process_is_tray_host(pid)
}

/// Whether a heartbeat age means the host's message loop stopped.
fn heartbeat_is_stale_after(age: Option<Duration>, stale_after: Duration) -> bool {
    matches!(age, Some(age) if age > stale_after)
}

fn heartbeat_is_stale(age: Option<Duration>) -> bool {
    heartbeat_is_stale_after(age, HOST_STALE_AFTER)
}

/// What startup should do with the host recorded in `tray.pid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostTakeover {
    /// Nothing is recorded (or the recorded process is gone): register self.
    None,
    /// The recorded pid no longer names the tray host; never touch it.
    NotTrayHost,
    /// The recorded tray host is still heartbeating: leave it alone.
    Alive,
    /// The recorded tray host stopped heartbeating: it must be replaced.
    Stale,
}

/// Decide whether the host recorded on disk must be taken over.
///
/// A pid alone proves nothing (it may have been reused) and a missing
/// heartbeat proves nothing either (the host may have just started), so only
/// a verified tray host whose heartbeat is older than the threshold is
/// replaced. The PowerShell host applies the same rule at its own startup.
fn takeover_decision(
    recorded_pid: Option<u32>,
    heartbeat_age: Option<Duration>,
    is_tray_host: bool,
    stale_after: Duration,
) -> HostTakeover {
    if recorded_pid.is_none() {
        return HostTakeover::None;
    }
    if !is_tray_host {
        return HostTakeover::NotTrayHost;
    }
    if heartbeat_is_stale_after(heartbeat_age, stale_after) {
        HostTakeover::Stale
    } else {
        HostTakeover::Alive
    }
}

/// A tray host is alive only while its message loop keeps writing
/// heartbeats. A wedged host still owns the single-instance mutex, so calling
/// it alive would make every restart a silent no-op.
pub(crate) fn pid_alive() -> bool {
    host_process_alive() && !heartbeat_is_stale(heartbeat_age())
}

/// Tray state for `phoenix tray --status`.
fn tray_state() -> String {
    if !host_process_alive() {
        return "not running".to_string();
    }
    match std::fs::read_to_string(tray_dir().join("tray.heartbeat")) {
        Ok(raw) => match heartbeat_age_from(&raw) {
            Some(age) if heartbeat_is_stale(Some(age)) => {
                format!(
                    "running but unresponsive (last heartbeat {}s ago)",
                    age.as_secs()
                )
            }
            Some(age) if !heartbeat_is_ready(&raw) => {
                format!("starting (heartbeat {}s ago)", age.as_secs())
            }
            Some(age) => format!("running (heartbeat {}s ago)", age.as_secs()),
            None => "running (invalid heartbeat)".to_string(),
        },
        Err(_) => "running (no heartbeat yet)".to_string(),
    }
}

/// A wedged host keeps the single-instance mutex and the log files it was
/// started with, so a fresh launch would either exit at the mutex or fail to
/// redirect. Terminate it first; the next host then starts cleanly. Only a
/// verified tray host with a stale heartbeat is ever terminated.
fn replace_wedged_host() {
    let Some(pid) = host_pid() else {
        return;
    };
    let decision = takeover_decision(
        Some(pid),
        heartbeat_age(),
        process_is_tray_host(pid),
        HOST_STALE_AFTER,
    );
    if decision != HostTakeover::Stale {
        return;
    }
    tracing::info!(
        pid,
        "the tray host stopped sending heartbeats; replacing it"
    );
    let result = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match result {
        Ok(status) if status.success() => {}
        Ok(_) if !process_is_tray_host(pid) => {}
        Ok(status) => tracing::warn!(
            pid,
            %status,
            "taskkill did not stop the stale tray host; the new host will verify mutex takeover"
        ),
        Err(_) if !process_is_tray_host(pid) => {}
        Err(error) => tracing::warn!(
            pid,
            %error,
            "taskkill could not stop the stale tray host; the new host will verify mutex takeover"
        ),
    }
}

fn health_summary(port: u16) -> String {
    use std::io::{BufRead, BufReader, Write};

    let Some(address) = probe_address(port) else {
        return "not reachable".to_string();
    };
    let Ok(mut stream) =
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(2))
    else {
        return "not reachable".to_string();
    };
    if let Err(error) = stream.set_read_timeout(Some(std::time::Duration::from_secs(2))) {
        return format!("health probe read timeout could not be set: {error}");
    }
    if let Err(error) = stream.set_write_timeout(Some(std::time::Duration::from_secs(2))) {
        return format!("health probe write timeout could not be set: {error}");
    }
    let request = format!(
        "GET /api/ready HTTP/1.1\r\nHost: {}:{port}\r\nConnection: close\r\n\r\n",
        phoenix_config::ports::host()
    );
    if let Err(error) = stream.write_all(request.as_bytes()) {
        return format!("not reachable: {error}");
    }
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    if let Err(error) = reader.read_line(&mut status_line) {
        return format!("no response: {error}");
    }
    if status_line.is_empty() {
        return "no response".to_string();
    }
    if status_line.contains(" 200") {
        "healthy (200)".to_string()
    } else {
        status_line.trim().to_string()
    }
}

fn open_ui(server_port: u16) -> Result<()> {
    let url = frontend_url(server_port)?;
    ensure_frontend(&url, server_port)?;
    let mut open = Command::new("cmd");
    open.args(["/C", "start", "", &url])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    open.status().context("the browser could not be started")?;
    Ok(())
}

fn ensure_frontend(url: &str, server_port: u16) -> Result<()> {
    let address = reqwest::Url::parse(url)?;
    let host = phoenix_config::ports::host();
    if !matches!(address.host_str(), Some(value) if value == host || value == "localhost") {
        return Ok(());
    }
    let port = address
        .port_or_known_default()
        .unwrap_or_else(phoenix_config::ports::dev_ui_port);
    if probe_address(port)
        .and_then(|address| {
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(1)).ok()
        })
        .is_some()
    {
        return Ok(());
    }
    if port == server_port {
        return Ok(());
    }
    // This workspace ships a Vite frontend in `frontend/`, not the old
    // Next.js app under `apps/frontend`. Start the local dev server from the
    // real location so `phoenix tray --open` is not handed a dead URL.
    let frontend = std::env::current_dir()?.join("frontend");
    let entry = frontend.join("node_modules/vite/bin/vite.js");
    if !entry.is_file() {
        return Ok(());
    }
    let logs = phoenix_supervisor::state::state_home().join("logs");
    std::fs::create_dir_all(&logs)?;
    let port_arg = port.to_string();
    Command::new("node")
        .arg(&entry)
        .args(["--host", phoenix_config::ports::host(), "--port", &port_arg])
        .current_dir(&frontend)
        .env(
            "PHOENIX_API_URL",
            format!("http://{}:{server_port}", phoenix_config::ports::host()),
        )
        .env("NODE_OPTIONS", "--max-old-space-size=512")
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(logs.join("frontend.stdout.log"))?)
        .stderr(std::fs::File::create(logs.join("frontend.stderr.log"))?)
        .spawn()
        .context("the Phoenix frontend could not be started; Node.js must be on PATH")?;
    Ok(())
}

/// Extra switches for the PowerShell host start.
///
/// An interactive start (the login launcher or a manual `phoenix tray`) opens
/// the web UI once the server is ready; the supervisor's watchdog restarts the
/// host quietly, so it never opens a duplicate browser tab.
fn host_switches(quiet: bool) -> &'static str {
    if quiet {
        "-Quiet"
    } else {
        "-OpenUi"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_restarts_stay_quiet_and_never_open_the_ui() {
        assert_eq!(host_switches(true), "-Quiet");
        assert_eq!(host_switches(false), "-OpenUi");
    }

    #[test]
    fn hidden_login_launcher_preserves_startup_diagnostics(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let contents = launcher_contents(std::path::Path::new("phoenix-test.exe"))?;
        assert!(contents.contains("stdout.log"));
        assert!(contents.contains("stderr.log"));
        assert!(contents.contains("2>>"));
        assert!(contents.contains("Test-Path -LiteralPath $_ -PathType Leaf"));
        assert!(contents.contains("exit $LASTEXITCODE"));
        Ok(())
    }

    #[test]
    fn autostart_prefers_installed_binary_over_ephemeral_build_paths(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program_data = dir.path().join("ProgramData");
        let installed = program_data.join("phoenix").join("bin").join("phoenix.exe");
        let installed_dir = installed
            .parent()
            .ok_or_else(|| std::io::Error::other("installed binary has no parent"))?;
        std::fs::create_dir_all(installed_dir)?;
        std::fs::write(&installed, b"installed")?;

        let ephemeral = dir.path().join("phx-t").join("debug").join("phoenix.exe");
        assert!(looks_like_ephemeral_build_exe(&ephemeral));
        assert_eq!(
            resolve_autostart_exe(&ephemeral, Some(&program_data), None),
            installed
        );

        let temp_exe = dir.path().join("phoenix.exe");
        assert!(looks_like_ephemeral_build_exe(&temp_exe));
        assert_eq!(
            resolve_autostart_exe(&temp_exe, Some(&program_data), None),
            installed
        );

        let permanent = PathBuf::from("custom").join("bin").join("phoenix.exe");
        assert!(!looks_like_ephemeral_build_exe(&permanent));
        assert_eq!(
            resolve_autostart_exe(&permanent, Some(&program_data), None),
            permanent
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn detached_spawn_breakaway_flags_and_retry_predicate_match_win32_contract() {
        assert_eq!(
            BREAKAWAY_CREATION_FLAGS,
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB
        );
        assert!(should_retry_without_breakaway(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
        assert!(should_retry_without_breakaway(
            &std::io::Error::from_raw_os_error(5)
        ));
        assert!(should_retry_without_breakaway(
            &std::io::Error::from_raw_os_error(87)
        ));
        assert!(!should_retry_without_breakaway(&std::io::Error::from(
            std::io::ErrorKind::NotFound
        )));
    }

    #[test]
    fn only_local_non_api_frontends_need_preparation() -> Result<(), Box<dyn std::error::Error>> {
        let server_port = phoenix_config::ports::phoenix_port();
        let host = phoenix_config::ports::host();
        let api_url = format!("http://{host}:{server_port}");
        let dev_url = format!("http://{host}:{}", phoenix_config::ports::dev_ui_port());

        assert!(!frontend_needs_preparation(&api_url, server_port)?);
        assert!(frontend_needs_preparation(&dev_url, server_port)?);
        assert!(!frontend_needs_preparation(
            "https://phoenix.example",
            server_port
        )?);
        Ok(())
    }

    #[test]
    fn heartbeat_staleness_only_follows_the_threshold() {
        assert!(!heartbeat_is_stale(None));
        assert!(!heartbeat_is_stale(Some(HOST_STALE_AFTER)));
        assert!(heartbeat_is_stale(Some(
            HOST_STALE_AFTER + Duration::from_secs(1)
        )));
    }

    #[test]
    fn a_stale_heartbeat_at_startup_takes_the_host_over() {
        let stale = HOST_STALE_AFTER + Duration::from_secs(1);
        // The recorded host stopped heartbeating: replace it.
        assert_eq!(
            takeover_decision(Some(9700), Some(stale), true, HOST_STALE_AFTER),
            HostTakeover::Stale
        );
        // A fresh heartbeat is a working host: leave it alone.
        assert_eq!(
            takeover_decision(
                Some(9700),
                Some(Duration::from_secs(5)),
                true,
                HOST_STALE_AFTER
            ),
            HostTakeover::Alive
        );
        // No heartbeat yet is a just-started host, not proof of a wedge.
        assert_eq!(
            takeover_decision(Some(9700), None, true, HOST_STALE_AFTER),
            HostTakeover::Alive
        );
        // A reused pid that is not the tray host is never terminated.
        assert_eq!(
            takeover_decision(Some(9700), Some(stale * 10), false, HOST_STALE_AFTER),
            HostTakeover::NotTrayHost
        );
        // Nothing recorded: nothing to take over.
        assert_eq!(
            takeover_decision(None, Some(stale), true, HOST_STALE_AFTER),
            HostTakeover::None
        );
    }

    #[test]
    fn the_takeover_threshold_is_the_one_the_host_uses() {
        // The PowerShell host hardcodes the same 60 s threshold; keep the
        // embedded script and this crate in agreement.
        assert_eq!(HOST_STALE_AFTER, Duration::from_secs(60));
        assert!(SCRIPT.contains("$staleAfterSeconds = 60"));
    }

    #[test]
    fn heartbeat_lines_start_with_epoch_seconds() {
        assert_eq!(
            parse_heartbeat("1765900000 pid=9700 icon=present"),
            Some(1765900000)
        );
        assert_eq!(parse_heartbeat("  \r\n"), None);
        assert_eq!(parse_heartbeat("garbage"), None);
    }

    #[test]
    fn startup_readiness_requires_a_matching_heartbeat_and_message_loop_tick() {
        assert!(heartbeat_is_ready(
            "1765900000 pid=9700 icon=present ready=1"
        ));
        assert!(!heartbeat_is_ready(
            "1765900000 pid=9700 icon=missing ready=0"
        ));
        assert!(heartbeat_is_ready("1765900000 pid=9700 icon=present"));
        assert!(!heartbeat_is_ready("1765900000 icon=present ready=1"));
        assert_eq!(
            parse_heartbeat_pid("1765900000 pid=9700 icon=present ready=1"),
            Some(9700)
        );
        assert_eq!(parse_heartbeat_pid("1765900000 icon=present"), None);

        let timer_tick = SCRIPT.find("$timer.add_Tick({");
        let ready_mark = SCRIPT.find("$script:hostReady = $true");
        assert!(matches!((timer_tick, ready_mark), (Some(tick), Some(ready)) if ready > tick));
    }

    #[test]
    fn startup_wait_succeeds_on_readiness_and_stops_at_its_deadline() {
        let mut observations = 0;
        assert!(wait_until_ready(
            Duration::from_secs(1),
            Duration::from_millis(1),
            || {
                observations += 1;
                observations == 3
            }
        ));
        assert_eq!(observations, 3);
        assert!(!wait_until_ready(
            Duration::ZERO,
            Duration::from_millis(1),
            || false
        ));
    }
}
