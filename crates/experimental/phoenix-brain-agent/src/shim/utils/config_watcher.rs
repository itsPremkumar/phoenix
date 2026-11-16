use crate::shim::config::{Config, opencrabs_home};
use notify::{RecursiveMode, Watcher};
use std::sync::Arc;
use std::time::Duration;

pub type ReloadCallback = Arc<dyn Fn(Config) + Send + Sync>;

fn profile_suffix() -> String {
    profile_suffix_from(crate::config::profile::active_profile())
}

pub(crate) fn profile_suffix_from(profile: Option<&str>) -> String {
    match profile {
        Some(name) if !name.is_empty() && name != "default" => format!(" (profile: {name})"),
        _ => String::new(),
    }
}

pub type ReloadNotify = Arc<dyn Fn(String) + Send + Sync>;

pub fn spawn(
    callbacks: Vec<ReloadCallback>,
    notify: Option<ReloadNotify>,
) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let base = opencrabs_home();

        let (tx, rx) = std::sync::mpsc::channel();

        let mut watcher =
            match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res {
                    let relevant = event.paths.iter().any(|p| {
                        matches!(
                            p.file_name().and_then(|n| n.to_str()),
                            Some("config.toml" | "keys.toml" | "commands.toml")
                        )
                    });
                    if relevant {
                        let _ = tx.send(event);
                    }
                }
            }) {
                Ok(w) => w,
                Err(e) => {
                    tracing::error!("ConfigWatcher: failed to create watcher: {}", e);
                    return;
                }
            };

        if base.exists()
            && let Err(e) = watcher.watch(&base, RecursiveMode::NonRecursive)
        {
            tracing::error!("ConfigWatcher: cannot watch {:?}: {}", base, e);
            return;
        }

        tracing::info!(
            "ConfigWatcher: watching config.toml, keys.toml and commands.toml in {:?}",
            base
        );

        let debounce = Duration::from_millis(300);

        while rx.recv().is_ok() {
            let deadline = std::time::Instant::now() + debounce;
            loop {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match rx.recv_timeout(remaining) {
                    Ok(_) => {}
                    Err(_) => break,
                }
            }

            match Config::load_with_status() {
                Ok((new_config, status)) => {
                    tracing::info!(
                        "ConfigWatcher: reloaded — firing {} callback(s)",
                        callbacks.len()
                    );
                    if status.recovered {
                        let reason = status
                            .recovery_reason
                            .clone()
                            .unwrap_or_else(|| "no reason recorded".to_string());
                        let path_for_check = base.join("config.toml");
                        let file_is_empty_now = std::fs::metadata(&path_for_check)
                            .map(|m| m.len() == 0)
                            .unwrap_or(false);
                        let transient = crate::utils::config_reload_reason::is_transient_read_race(
                            &reason,
                            file_is_empty_now,
                        );
                        tracing::warn!(
                            "ConfigWatcher: load fell back to last-known-good                              (transient={transient}) — snapshot left untouched. Reason: {reason}"
                        );
                        if let Some(ref notify) = notify {
                            let path = base.join("config.toml");
                            notify(if transient {
                                format!(
                                    "⚠️ Config reload{} read {} while it was being written \
                                     and saw an empty file, so it is running on the previous \
                                     config for now. This is a write race, not a problem with \
                                     your file — it clears on the next save.",
                                    profile_suffix(),
                                    path.display(),
                                )
                            } else {
                                format!(
                                    "⚠️ Config reload{} failed, so your edits to {} are NOT \
                                     active — it is still running on the previous config.\n\n\
                                     {}\n\nFix that and save; hot-reload applies automatically.",
                                    profile_suffix(),
                                    path.display(),
                                    reason,
                                )
                            });
                        }
                    } else {
                        crate::config::save_last_good_config();
                    }
                    let switched_off = crate::config::voice_flag_flips::voice_flags_switched_off(
                        &Config::current(),
                        &new_config,
                    );
                    if !switched_off.is_empty() {
                        let path = base.join("config.toml");
                        let modified = std::fs::metadata(&path)
                            .and_then(|m| m.modified())
                            .map(|t| format!("{:?}", t))
                            .unwrap_or_else(|e| format!("unknown ({e})"));
                        tracing::warn!(
                            "ConfigWatcher: voice switched OFF by this reload of {} (mtime {}): {}. \
                             No per-key writer logged it, so the change came from a wholesale \
                             rewrite or another process.",
                            path.display(),
                            modified,
                            switched_off.join(", ")
                        );
                    }
                    Config::set_current(new_config.clone());
                    for cb in &callbacks {
                        let cb = cb.clone();
                        let cfg = new_config.clone();
                        rt.spawn(async move { cb(cfg) });
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "ConfigWatcher: reload failed, keeping current config: {}",
                        e
                    );
                    if let Some(ref notify) = notify {
                        notify(format!(
                            "⚠️ config reload failed{} — keeping the running config. Error: {}. \
                             Fix {} and save; hot-reload will apply automatically.",
                            profile_suffix(),
                            e,
                            base.join("config.toml").display(),
                        ));
                    }
                }
            }
        }

        tracing::info!("ConfigWatcher: stopped");
    })
}
