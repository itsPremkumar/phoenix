//! `phoenix-ui-verify`: headless verification for the Phoenix rust frontend.
//!
//! Runs the app shell through [`ui_verify::harness::AppHarness`], optionally
//! replays an input script, and exports the requested artifacts: a PNG
//! capture, the semantic tree as JSON and/or the enabled UI diagnostics.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use ui_verify::DEFAULT_CONFIG_PATH;
use ui_verify::diagnostics::enabled_codes;
use ui_verify::harness::{AppHarness, repo_root};
use ui_verify::script::{UiScript, run_script};
use ui_verify::snapshot::write_png;

/// Command-line options for the verifier.
#[derive(Debug, Parser)]
#[command(
    name = "phoenix-ui-verify",
    version,
    about = "Runs the Phoenix rust frontend headlessly and exports verification artifacts.",
    long_about = "Runs the Phoenix rust frontend headlessly and exports verification artifacts.\n\
                  --config defaults to rust-frontend/config/ui.toml resolved from the repository root."
)]
struct Args {
    /// UI configuration file, relative to the working directory.
    ///
    /// Defaults to `rust-frontend/config/ui.toml` under the repository root.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Writes a PNG capture of the settled frame.
    #[arg(long)]
    snap: Option<PathBuf>,
    /// Writes the semantic node tree as JSON.
    #[arg(long)]
    tree: Option<PathBuf>,
    /// Runs a JSON input script before capturing.
    #[arg(long)]
    script: Option<PathBuf>,
    /// Reports UI diagnostics as JSON; exits 1 when any are found.
    #[arg(long)]
    diagnose: bool,
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(true) => ExitCode::FAILURE,
        Ok(false) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("phoenix-ui-verify: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the requested outputs; `Ok(true)` means diagnostics were reported.
fn run(args: Args) -> Result<bool, Box<dyn Error>> {
    let config_path = match args.config {
        Some(path) => path,
        None => repo_root()?.join(DEFAULT_CONFIG_PATH),
    };
    let mut harness = AppHarness::from_config(&config_path)?;
    harness.run_settled()?;
    if let Some(script_path) = args.script.as_deref() {
        let script = UiScript::load(script_path)?;
        run_script(&script, &mut harness)?;
    }
    if let Some(tree_path) = args.tree.as_deref() {
        let tree = harness.tree();
        let json = serde_json::to_string_pretty(&tree)?;
        write_file(tree_path, json.as_bytes())?;
    }
    if let Some(snap_path) = args.snap.as_deref() {
        let image = harness.image()?;
        write_png(snap_path, &image)?;
    }
    if args.diagnose {
        let enabled = enabled_codes(&harness.config().verification);
        let diagnostics = harness.diagnostics(harness.tokens(), &enabled);
        println!("{}", serde_json::to_string_pretty(&diagnostics)?);
        return Ok(!diagnostics.is_empty());
    }
    Ok(false)
}

/// Writes a file, creating its parent directory when needed.
fn write_file(path: &Path, contents: &[u8]) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, contents)?;
    Ok(())
}
