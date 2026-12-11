//! Phoenix desktop shell.
//!
//! Loads the Phoenix runtime UI (the axum server at the host/port configured in
//! `config/endpoints.json`, with env overrides). If the
//! runtime is not running, the shell starts the bundled `phoenix` sidecar
//! (`phoenix serve`) hidden in the background and waits for readiness before
//! showing the window. A system tray icon keeps Phoenix reachable: left-click
//! toggles the window, the tray menu offers Open, Start at Login, Restart
//! Engine, and Quit, and closing the window hides it to the tray.

#![cfg_attr(mobile, tauri::mobile_entry_point)]

use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, io};

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

// Last-resort fallbacks only: the runtime host/port come from
// `config/endpoints.json` with PHOENIX_HOST / PHOENIX_PORT overrides.
const RUNTIME_HOST_FALLBACK: &str = "127.0.0.1";
const RUNTIME_PORT_FALLBACK: u16 = 8181;
const FRONTEND_DIR_ENV: &str = "PHOENIX_FRONTEND_DIR";
const SURREAL_INSTALLER_ENV: &str = "PHOENIX_SURREAL_INSTALLER";
const BACKEND_STARTUP_TIMEOUT: Duration = Duration::from_secs(300);

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE: &str = "PhoenixDesktop";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Candidate locations for the shared endpoint config, in priority order.
fn runtime_endpoint_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    paths.push(PathBuf::from("config/endpoints.json"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/endpoints.json"));
        }
    }
    paths
}

fn runtime_endpoint_value(key: &str) -> Option<serde_json::Value> {
    for path in runtime_endpoint_paths() {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(entry) = value.get(key) {
                    return Some(entry.clone());
                }
            }
        }
    }
    None
}

fn runtime_host() -> String {
    if let Ok(value) = std::env::var("PHOENIX_HOST") {
        let value = value.trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    runtime_endpoint_value("host")
        .and_then(|entry| entry.as_str().map(str::to_string))
        .filter(|host| !host.trim().is_empty())
        .unwrap_or_else(|| RUNTIME_HOST_FALLBACK.to_string())
}

fn runtime_port() -> u16 {
    for name in ["PHOENIX_PORT", "PHOENIX_PHOENIX_PORT"] {
        if let Ok(raw) = std::env::var(name) {
            if let Ok(port) = raw.trim().parse::<u16>() {
                return port;
            }
        }
    }
    if let Some(port) = runtime_endpoint_value("phoenix").and_then(|entry| entry.as_u64()) {
        if (1..=65535).contains(&port) {
            return port as u16;
        }
    }
    RUNTIME_PORT_FALLBACK
}

fn runtime_addr() -> String {
    format!("{}:{}", runtime_host(), runtime_port())
}

fn runtime_url() -> String {
    format!("http://{}", runtime_addr())
}

struct SidecarState(Arc<Mutex<Option<Child>>>);

impl Drop for SidecarState {
    fn drop(&mut self) {
        stop_backend(&self.0);
    }
}

fn runtime_is_ready() -> bool {
    let address_text = runtime_addr();
    let Ok(address) = address_text.parse::<SocketAddr>() else {
        return false;
    };
    let timeout = Duration::from_millis(500);
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&address, timeout) else {
        return false;
    };
    let request = format!(
        "GET /api/ready HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        address_text
    );
    if stream.set_read_timeout(Some(timeout)).is_err()
        || stream.set_write_timeout(Some(timeout)).is_err()
        || stream.write_all(request.as_bytes()).is_err()
    {
        return false;
    }

    let mut status_line = String::new();
    BufReader::new(stream)
        .read_line(&mut status_line)
        .is_ok_and(|_| is_success_status_line(&status_line))
}

fn is_success_status_line(status_line: &str) -> bool {
    let mut parts = status_line.split_ascii_whitespace();
    parts
        .next()
        .is_some_and(|version| version.starts_with("HTTP/"))
        && parts.next() == Some("200")
}

fn candidate_binaries(app: &tauri::AppHandle) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(target_os = "windows")]
            {
                list.push(dir.join("phoenix.exe"));
                list.push(dir.join("phoenix-x86_64-pc-windows-msvc.exe"));
            }
            #[cfg(not(target_os = "windows"))]
            list.push(dir.join("phoenix"));
        }
    }
    if let Ok(res_dir) = app.path().resource_dir() {
        #[cfg(target_os = "windows")]
        list.push(res_dir.join("phoenix.exe"));
        #[cfg(not(target_os = "windows"))]
        list.push(res_dir.join("phoenix"));
    }
    list.push(PathBuf::from("phoenix"));
    list.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/release/phoenix.exe"
    )));
    list.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/debug/phoenix.exe"
    )));
    list
}

fn backend_config_path(app: &tauri::AppHandle) -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_CONFIG") {
        return absolute_from_current_dir(PathBuf::from(path));
    }

    let mut candidates = Vec::new();
    if let Ok(current_dir) = std::env::current_dir() {
        candidates.extend(
            ["phoenix.toml", "config.toml", ".phoenix.toml"]
                .into_iter()
                .map(|name| current_dir.join(name)),
        );
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(appdata).join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let dir = PathBuf::from(xdg).join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    } else if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home).join(".config").join("phoenix");
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("phoenix.toml"));
    }
    if let Some(existing) = candidates.into_iter().find(|path| path.is_file()) {
        return absolute_from_current_dir(existing);
    }

    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| io::Error::other(error.to_string()))?;
    fs::create_dir_all(&data_dir)?;
    let config_path = data_dir.join("phoenix.toml");
    let resource_dir = app
        .path()
        .resource_dir()
        .map_err(|error| io::Error::other(error.to_string()))?;
    ensure_desktop_config_file(
        &config_path,
        &resource_dir.join("phoenix.toml.example"),
        &data_dir.join("workspace"),
    )?;
    Ok(config_path)
}

fn absolute_from_current_dir(path: PathBuf) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn ensure_desktop_config_file(
    config_path: &Path,
    template_path: &Path,
    workspace_dir: &Path,
) -> io::Result<()> {
    if config_path.exists() {
        return if config_path.is_file() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Phoenix config path exists and is not a file",
            ))
        };
    }

    fs::create_dir_all(workspace_dir)?;
    let template = fs::read_to_string(template_path)?;
    let workspace = workspace_dir
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let desktop_config = template.replace(
        "workspace_roots = [\".\"]",
        &format!("workspace_roots = [\"{workspace}\"]"),
    );
    write_config_once(config_path, desktop_config.as_bytes())
}

fn write_config_once(config_path: &Path, contents: &[u8]) -> io::Result<()> {
    if config_path.exists() {
        return if config_path.is_file() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Phoenix config path exists and is not a file",
            ))
        };
    }
    let parent = config_path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Phoenix config path has no parent",
        )
    })?;
    fs::create_dir_all(parent)?;
    let mut config = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(config_path)
    {
        Ok(config) => config,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error),
    };
    if let Err(error) = config.write_all(contents).and_then(|_| config.sync_all()) {
        drop(config);
        let _ = fs::remove_file(config_path);
        return Err(error);
    }
    Ok(())
}

fn spawn_backend(app: &tauri::AppHandle, state: &Arc<Mutex<Option<Child>>>) -> bool {
    if runtime_is_ready() {
        return true;
    }

    let config_path = match backend_config_path(app) {
        Ok(path) => path,
        Err(error) => {
            log::error!("Could not prepare Phoenix config: {error}");
            return false;
        }
    };

    let resource_dist = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("dist"))
        .filter(|d| d.is_dir());
    let resource_installer = app
        .path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("install-surrealdb.ps1"))
        .filter(|path| path.is_file());

    for program in candidate_binaries(app) {
        let mut cmd = Command::new(&program);
        cmd.arg("serve")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env("PHOENIX_CONFIG", &config_path);
        if let Some(config_dir) = config_path.parent() {
            cmd.current_dir(config_dir);
        }
        if let Some(dist) = &resource_dist {
            cmd.env(FRONTEND_DIR_ENV, dist);
        }
        if let Some(installer) = &resource_installer {
            cmd.env(SURREAL_INSTALLER_ENV, installer);
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = match cmd.spawn() {
            Ok(child) => child,
            Err(error) => {
                log::debug!(
                    "Could not launch Phoenix backend candidate {}: {error}",
                    program.display()
                );
                continue;
            }
        };
        log::info!("Started Phoenix backend candidate {}", program.display());
        if let Ok(mut guard) = state.lock() {
            *guard = Some(child);
        }
        let readiness_deadline = std::time::Instant::now() + BACKEND_STARTUP_TIMEOUT;
        while std::time::Instant::now() < readiness_deadline {
            if runtime_is_ready() {
                log::info!("Phoenix backend is ready at {}", runtime_url());
                return true;
            }
            let exited = state.lock().is_ok_and(|mut guard| match guard.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => {
                        log::warn!("Phoenix backend exited before readiness: {status}");
                        *guard = None;
                        true
                    }
                    Ok(None) => false,
                    Err(error) => {
                        log::warn!("Could not inspect Phoenix backend process: {error}");
                        let _ = child.kill();
                        let _ = child.wait();
                        *guard = None;
                        true
                    }
                },
                None => true,
            });
            if exited {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        log::warn!(
            "Phoenix backend candidate {} did not become ready; stopping it",
            program.display()
        );
        stop_backend(state);
    }
    let ready = runtime_is_ready();
    if !ready {
        log::error!("Phoenix backend is unavailable at {}", runtime_url());
    }
    ready
}

fn stop_backend(state: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = state.lock() {
        if let Some(mut child) = guard.take() {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                // Kill the full process tree so a managed SurrealDB sidecar is not orphaned.
                let _ = Command::new("taskkill")
                    .args(["/PID", &child.id().to_string(), "/T", "/F"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status();
            }
            if let Err(error) = child.kill() {
                log::debug!("Phoenix backend kill request returned: {error}");
            }
            if let Err(error) = child.wait() {
                log::warn!("Could not reap Phoenix backend process: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ensure_desktop_config_file, is_success_status_line};
    use std::path::PathBuf;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("phoenix-desktop-tests-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn readiness_requires_an_http_200_response() {
        assert!(is_success_status_line("HTTP/1.1 200 OK\r\n"));
        assert!(!is_success_status_line(
            "HTTP/1.1 503 Service Unavailable\r\n"
        ));
        assert!(!is_success_status_line("HTTP/1.1 404 Not Found\r\n"));
        assert!(!is_success_status_line("not an HTTP response"));
    }

    #[test]
    fn desktop_config_uses_stable_workspace_and_preserves_existing_settings() {
        let temp = TestDirectory::new();
        let config = temp.0.join("data").join("phoenix.toml");
        let template = temp.0.join("phoenix.toml.example");
        let workspace = temp.0.join("data").join("workspace");
        std::fs::write(
            &template,
            "[server]\nport = 8181\n[security]\nworkspace_roots = [\".\"]\n",
        )
        .unwrap();

        ensure_desktop_config_file(&config, &template, &workspace).unwrap();
        let generated = std::fs::read_to_string(&config).unwrap();
        assert!(generated.contains("workspace_roots = [\""));
        assert!(!generated.contains("workspace_roots = [\".\"]"));
        assert!(workspace.is_dir());

        std::fs::write(&config, "operator setting\n").unwrap();
        ensure_desktop_config_file(&config, &template, &workspace).unwrap();
        assert_eq!(
            std::fs::read_to_string(&config).unwrap(),
            "operator setting\n"
        );
    }
}

#[cfg(target_os = "windows")]
fn is_autostart_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
fn is_autostart_enabled() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn set_autostart_enabled(enable: bool) {
    use std::os::windows::process::CommandExt;
    if enable {
        if let Ok(exe) = std::env::current_exe() {
            let quoted = format!("\"{}\"", exe.display());
            let _ = Command::new("reg")
                .args([
                    "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &quoted, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(not(target_os = "windows"))]
fn set_autostart_enabled(_enable: bool) {}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let sidecar: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
    let sidecar_for_setup = sidecar.clone();

    tauri::Builder::default()
        .manage(SidecarState(sidecar.clone()))
        .setup(move |app| {
            let log_level = if cfg!(debug_assertions) {
                log::LevelFilter::Debug
            } else {
                log::LevelFilter::Info
            };
            app.handle().plugin(
                tauri_plugin_log::Builder::new()
                    .level(log_level)
                    .max_file_size(5 * 1024 * 1024)
                    .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                    .targets([tauri_plugin_log::Target::new(
                        tauri_plugin_log::TargetKind::LogDir {
                            file_name: Some("phoenix-desktop".to_string()),
                        },
                    )])
                    .build(),
            )?;

            if !spawn_backend(app.handle(), &sidecar_for_setup) {
                eprintln!(
                    "phoenix desktop: the runtime did not come up on {}",
                    runtime_url()
                );
            }

            let show = MenuItem::with_id(app, "show", "Open Phoenix", true, None::<&str>)?;
            let autostart = CheckMenuItem::with_id(
                app,
                "autostart",
                "Start at Windows Login",
                true,
                is_autostart_enabled(),
                None::<&str>,
            )?;
            let restart = MenuItem::with_id(app, "restart", "Restart Engine", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Phoenix", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &autostart, &restart, &sep, &quit])?;

            let autostart_item = autostart.clone();
            TrayIconBuilder::with_id("phoenix-tray")
                .icon(
                    app.default_window_icon()
                        .expect("the bundle ships a window icon")
                        .clone(),
                )
                .tooltip(format!("Phoenix — Local AI Agent ({})", runtime_addr()))
                .menu(&menu)
                .menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "autostart" => {
                        let next = autostart_item.is_checked().unwrap_or(false);
                        set_autostart_enabled(next);
                    }
                    "restart" => {
                        let state = app.state::<SidecarState>().0.clone();
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            stop_backend(&state);
                            let _ = spawn_backend(&handle, &state);
                        });
                    }
                    "quit" => {
                        let state = app.state::<SidecarState>().0.clone();
                        stop_backend(&state);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let visible = window.is_visible().unwrap_or(false);
                            if visible {
                                let _ = window.hide();
                            } else {
                                show_main_window(tray.app_handle());
                            }
                        }
                    }
                })
                .build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                let window_clone = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = window_clone.hide();
                    }
                });
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
