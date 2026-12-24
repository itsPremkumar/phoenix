#![forbid(unsafe_code)]
use std::io::IsTerminal;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use clap::Parser;
use phoenix_file_search::run_main;
use phoenix_file_search::Cli;
use phoenix_file_search::FileMatch;
use phoenix_file_search::Reporter;
use serde_json::json;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let errors: Arc<Mutex<Option<std::io::Error>>> = Arc::new(Mutex::new(None));
    let reporter = StdioReporter {
        write_output_as_json: cli.json,
        show_indices: cli.compute_indices && std::io::stdout().is_terminal(),
        errors: Arc::clone(&errors),
    };
    run_main(cli, reporter).await?;
    let first_error = errors
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(error) = first_error {
        return Err(error.into());
    }
    Ok(())
}

#[derive(Clone)]
struct StdioReporter {
    write_output_as_json: bool,
    show_indices: bool,
    /// The first stdout/stderr write failure, shared with `main` so it can be
    /// returned instead of silently discarded.
    errors: Arc<Mutex<Option<std::io::Error>>>,
}

impl StdioReporter {
    fn record(&self, result: std::io::Result<()>) {
        if let Err(error) = result {
            let mut slot = self
                .errors
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.is_none() {
                *slot = Some(error);
            }
        }
    }
}

impl Reporter for StdioReporter {
    fn report_match(&self, file_match: &FileMatch) {
        if self.write_output_as_json {
            match serde_json::to_string(file_match) {
                Ok(json) => self.record(writeln!(std::io::stdout(), "{json}")),
                Err(error) => self.record(writeln!(
                    std::io::stderr(),
                    "failed to serialize match: {error}"
                )),
            }
        } else if self.show_indices {
            let Some(indices) = file_match.indices.as_ref() else {
                self.record(writeln!(
                    std::io::stdout(),
                    "{}",
                    file_match.path.to_string_lossy()
                ));
                return;
            };
            let mut indices_iter = indices.iter().peekable();

            for (i, c) in file_match.path.to_string_lossy().chars().enumerate() {
                match indices_iter.peek() {
                    Some(next) if **next == u32::try_from(i).unwrap_or(u32::MAX) => {
                        self.record(write!(std::io::stdout(), "\x1b[1m{c}\x1b[0m"));
                        indices_iter.next();
                    }
                    _ => {
                        self.record(write!(std::io::stdout(), "{c}"));
                    }
                }
            }
            self.record(writeln!(std::io::stdout()));
        } else {
            self.record(writeln!(
                std::io::stdout(),
                "{}",
                file_match.path.to_string_lossy()
            ));
        }
    }

    fn warn_matches_truncated(&self, total_match_count: usize, shown_match_count: usize) {
        if self.write_output_as_json {
            let value = json!({"matches_truncated": true});
            self.record(writeln!(std::io::stdout(), "{value}"));
        } else {
            self.record(writeln!(
                std::io::stderr(),
                "Warning: showing {shown_match_count} out of {total_match_count} results. Provide a more specific pattern or increase the --limit.",
            ));
        }
    }

    fn warn_no_search_pattern(&self, search_directory: &Path) {
        self.record(writeln!(
            std::io::stderr(),
            "No search pattern specified. Showing the contents of the current directory ({}):",
            search_directory.to_string_lossy()
        ));
    }
}
