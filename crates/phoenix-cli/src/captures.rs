//! `phoenix captures` — the recorded provider traffic.
//!
//! The capture is a diagnostic surface: it answers "what did Phoenix actually send?" when a
//! provider behaves unexpectedly. It is off by default, and everything it holds is redacted,
//! so it never contains a credential.

use anyhow::Result;
use phoenix_config::Config;

use crate::cli::{CapturesArgs, CapturesSubcommand};

/// Run `phoenix captures`.
pub async fn run(args: CapturesArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    match args.command {
        CapturesSubcommand::List { json } => list(&config, json),
        CapturesSubcommand::Show { id } => show(&config, &id),
        CapturesSubcommand::Coverage => coverage(),
        CapturesSubcommand::Clear => clear(&config),
    }
}

/// The capture directory of a configuration.
fn capture_directory(config: &Config) -> std::path::PathBuf {
    std::path::PathBuf::from(&config.observability.capture_dir)
}

fn list(config: &Config, json: bool) -> Result<()> {
    let sink = phoenix_models::FileCaptureSink::new(
        capture_directory(config),
        phoenix_security::redact::Redactor::new(),
    );
    let events = sink.stored();
    if json {
        println!("{}", serde_json::to_string_pretty(&events)?);
        return Ok(());
    }
    if events.is_empty() {
        println!(
            "No provider traffic is recorded. Turn the capture on with \
             `[observability] capture_provider_traffic = true`."
        );
        return Ok(());
    }
    println!(
        "{:<40} {:<14} {:<10} {:<10} {}",
        "ID", "PROVIDER", "STATUS", "DURATION", "URL"
    );
    for event in &events {
        println!(
            "{:<40} {:<14} {:<10} {:<10} {}",
            event.id,
            event.provider,
            event
                .status
                .map(|status| status.to_string())
                .unwrap_or_else(|| "-".into()),
            format!("{}ms", event.duration_ms),
            event.url
        );
    }
    Ok(())
}

fn show(config: &Config, id: &str) -> Result<()> {
    let sink = phoenix_models::FileCaptureSink::new(
        capture_directory(config),
        phoenix_security::redact::Redactor::new(),
    );
    let Some(event) = sink.stored().into_iter().find(|event| event.id == id) else {
        anyhow::bail!("capture `{id}` was not found");
    };
    println!("{}", serde_json::to_string_pretty(&event)?);
    Ok(())
}

fn coverage() -> Result<()> {
    let report = phoenix_models::coverage_report();
    println!(
        "{:<40} {:<14} {}",
        "SEAM", "STATUS", "NOTE"
    );
    for entry in &report.entries {
        println!(
            "{:<40} {:<14} {}",
            entry.id,
            entry.status.as_str(),
            entry.notes
        );
    }
    println!(
        "\n{} captured, {} proxy-only, {} uncovered.",
        report.captured, report.proxy_only, report.uncovered
    );
    Ok(())
}

fn clear(config: &Config) -> Result<()> {
    let sink = phoenix_models::FileCaptureSink::new(
        capture_directory(config),
        phoenix_security::redact::Redactor::new(),
    );
    let removed = sink.clear_stored();
    println!("Removed {removed} capture file(s).");
    Ok(())
}
