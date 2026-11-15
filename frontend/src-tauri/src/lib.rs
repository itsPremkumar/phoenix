//! Phoenix desktop shell.
//!
//! Loads the Phoenix runtime UI (the axum server on 127.0.0.1:8181). If the
//! runtime is not running, the shell starts the bundled `phoenix` sidecar
//! (`phoenix serve`) hidden in the background and waits for readiness before
//! showing the window. A system tray icon keeps Phoenix reachable: left-click
//! toggles the window, the tray menu offers Open, Start at Login, Restart
//! Engine, and Quit, and closing the window hides it to the tray.

#![cfg_attr(mobile, tauri::mobile_entry_point)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

const RUNTIME_URL: &str = "http://127.0.0.1:8181";
const RUNTIME_ADDR: &str = "127.0.0.1:8181";

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE: &str = "PhoenixDesktop";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

struct SidecarState(Arc<Mutex<Option<Child>>>);

fn runtime_is_live() -> bool {
    std::net::TcpStream::connect(RUNTIME_ADDR).is_ok()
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

fn spawn_backend(app: &tauri::AppHandle, state: &Arc<Mutex<Option<Child>>>) -> bool {
    if runtime_is_live() {
        return true;
    }

    let resource_dist = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("dist"))
        .filter(|d| d.is_dir());

    for program in candidate_binaries(app) {
        let mut cmd = Command::new(&program);
        cmd.arg("serve")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dist) = &resource_dist {
            cmd.env("PHOENIX_FRONTEND_DIST", dist);
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(child) = cmd.spawn() else {
            continue;
        };
        if let Ok(mut guard) = state.lock() {
            *guard = Some(child);
        }
        for _ in 0..60 {
            if runtime_is_live() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    runtime_is_live()
}

fn stop_backend(state: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = state.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            if !spawn_backend(app.handle(), &sidecar_for_setup) {
                eprintln!("phoenix desktop: the runtime did not come up on {RUNTIME_URL}");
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
                .tooltip("Phoenix — Local AI Agent (127.0.0.1:8181)")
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
