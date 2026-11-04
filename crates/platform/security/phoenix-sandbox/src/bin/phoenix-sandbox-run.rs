//! `phoenix-sandbox-run` — helper that launches one command inside the Phoenix process sandbox.
//!
//! On Windows the launcher re-creates the command with a restricted token (see
//! [`phoenix_sandbox::windows`]) and forwards its exit code. On other platforms the helper is a
//! passthrough: containment there is applied by the launcher itself (`bwrap`,
//! `/usr/bin/sandbox-exec`), so the helper exists only to keep one spawn contract everywhere.

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--") {
        args.remove(0);
    }
    if args.is_empty() {
        eprintln!("phoenix-sandbox-run: missing command (expected `-- <program> [args...]`)");
        std::process::exit(2);
    }

    #[cfg(windows)]
    {
        match phoenix_sandbox::windows::run_sandboxed(&args) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("phoenix-sandbox: {error}");
                std::process::exit(1);
            }
        }
    }

    #[cfg(not(windows))]
    {
        let status = std::process::Command::new(&args[0])
            .args(&args[1..])
            .status();
        match status {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(error) => {
                eprintln!("phoenix-sandbox: cannot start `{}`: {error}", args[0]);
                std::process::exit(1);
            }
        }
    }
}
