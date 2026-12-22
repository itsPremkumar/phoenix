//! Environment-sanitising coverage for [`pre_main_hardening`].
//!
//! Mutating the process environment is only sound while the process is
//! single-threaded, and a libtest harness always runs each test on a spawned
//! thread. This target therefore uses `harness = false`: `main` runs on the
//! initial thread and exercises the hardening exactly as production does,
//! before any thread is spawned.
//!
//! The target is registered as `premain_hardening_unix`: the hardening it
//! covers only exists on unix. On Windows it prints that limit and does
//! nothing, so a green run there is not mistaken for coverage.

#[cfg(unix)]
fn main() {
    use std::ffi::OsStr;

    // `pre_main_hardening` strips the dynamic-loader prefix for the platform.
    let prefix = if cfg!(target_os = "macos") {
        "DYLD_"
    } else {
        "LD_"
    };
    let removed = format!("{prefix}PHOENIX_TEST_REMOVE");
    let kept = "PHOENIX_TEST_KEEP";

    std::env::set_var(&removed, "remove-me");
    std::env::set_var(kept, "keep-me");

    phoenix_security::process_hardening::pre_main_hardening();

    assert!(
        std::env::var_os(&removed).is_none(),
        "{removed} must be removed by pre-main hardening"
    );
    assert_eq!(
        std::env::var_os(kept).as_deref(),
        Some(OsStr::new("keep-me")),
        "unrelated variables must survive pre-main hardening"
    );
}

#[cfg(not(unix))]
fn main() {
    use std::io::Write as _;

    let message = b"premain_hardening_unix: skipped on this platform; the pre-main hardening it covers is unix-only\n";
    if let Err(error) = std::io::stderr().write_all(message) {
        std::process::exit(error.raw_os_error().unwrap_or(1));
    }
}
