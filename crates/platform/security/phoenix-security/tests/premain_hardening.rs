//! Environment-sanitising coverage for [`pre_main_hardening`].
//!
//! Mutating the process environment is only sound while the process is
//! single-threaded, and a libtest harness always runs each test on a spawned
//! thread. This target therefore uses `harness = false`: `main` runs on the
//! initial thread and exercises the hardening exactly as production does,
//! before any thread is spawned.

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
fn main() {}
