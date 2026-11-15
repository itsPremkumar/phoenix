//! Phoenix desktop shell.
//!
//! The window loads the Phoenix runtime UI (the axum server on
//! 127.0.0.1:8181, which serves apps/frontend/dist itself). If the runtime
//! is not running, the shell starts `phoenix serve` as a detached child and
//! waits for readiness before the webview navigates, so launching the
//! desktop app is enough to have the whole agent platform up. A Phoenix
//! tray icon keeps the app reachable: left-click toggles the window, the
//! tray menu offers Show and Quit, and closing the window hides it while
//! the platform keeps running.

#![cfg_attr(mobile, tauri::mobile_entry_point)]

use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

/// Where the Phoenix runtime serves the operator UI.
const RUNTIME_URL: &str = "http://127.0.0.1:8181";
/// Fallback locations for the runtime binary when `phoenix` is not on PATH.
const RUNTIME_BIN_CANDIDATES: &[&str] = &[
    "phoenix",
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/phoenix.exe"),
];

fn runtime_is_live() -> bool {
    std::net::TcpStream::connect("127.0.0.1:8181").is_ok()
}

/// Start `phoenix serve` detached if the runtime is not answering, then wait
/// (up to ~30 s) for the TCP listener. Returns whether the runtime is up.
fn ensure_runtime_running() -> bool {
    if runtime_is_live() {
        return true;
    }
    for program in RUNTIME_BIN_CANDIDATES {
        let Ok(mut child) = std::process::Command::new(program)
            .arg("serve")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            continue;
        };
        eprintln!("phoenix desktop: started runtime backend from {program} (pid {})", child.id());
        for _ in 0..60 {
            if runtime_is_live() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    runtime_is_live()
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            // Bring the agent platform up before the webview navigates, so
            // the window never shows a connection-refused page for more than
            // the initial load.
            if !ensure_runtime_running() {
                eprintln!("phoenix desktop: the runtime did not come up on {RUNTIME_URL}");
            }

            let show = MenuItem::with_id(app, "show", "Show Phoenix", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Phoenix", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;

            TrayIconBuilder::with_id("phoenix-tray")
                .icon(
                    app.default_window_icon()
                        .expect("the bundle ships a window icon")
                        .clone(),
                )
                .tooltip("Phoenix — agent platform running")
                .menu(&menu)
                .menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "quit" => app.exit(0),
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

            // Keep the app alive in the tray when the operator closes the
            // window: the agent platform keeps running behind it.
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
