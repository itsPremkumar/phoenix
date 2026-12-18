#[cfg(unix)]
use std::ffi::OsString;

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;

/// Applies the platform's process-hardening policy.
///
/// # Panics
///
/// On Linux, panics if the process already runs more than one thread. The
/// hardening sanitises the process environment, which is shared global state
/// that the C runtime does not protect with locks; call this first thing in
/// `main`, before starting any threads or async runtimes.
pub fn pre_main_hardening() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pre_main_hardening_linux();

    #[cfg(target_os = "macos")]
    pre_main_hardening_macos();

    #[cfg(any(target_os = "freebsd", target_os = "openbsd"))]
    pre_main_hardening_bsd();

    #[cfg(windows)]
    pre_main_hardening_windows();
}

#[cfg(any(target_os = "linux", target_os = "android"))]
const PRCTL_FAILED_EXIT_CODE: i32 = 5;

#[cfg(target_os = "macos")]
const PTRACE_DENY_ATTACH_FAILED_EXIT_CODE: i32 = 6;

#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
const SET_RLIMIT_CORE_FAILED_EXIT_CODE: i32 = 7;

#[cfg(any(target_os = "linux", target_os = "android"))]
fn disable_dumping() -> std::io::Result<()> {
    // `set_dumpable(false)` issues the same `prctl(PR_SET_DUMPABLE, 0)` kernel
    // request; nix owns the FFI boundary and converts errors for us.
    nix::sys::prctl::set_dumpable(false)?;
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn pre_main_hardening_linux() {
    if let Err(error) = disable_dumping() {
        eprintln!("ERROR: prctl(PR_SET_DUMPABLE, 0) failed: {error}");
        std::process::exit(PRCTL_FAILED_EXIT_CODE);
    }

    set_core_file_size_limit_to_zero();

    remove_env_vars_with_prefix(b"LD_");
}

#[cfg(target_os = "linux")]
pub fn disable_process_dumping() -> std::io::Result<()> {
    disable_dumping()
}

#[cfg(any(target_os = "freebsd", target_os = "openbsd"))]
pub(crate) fn pre_main_hardening_bsd() {
    set_core_file_size_limit_to_zero();

    remove_env_vars_with_prefix(b"LD_");
}

#[cfg(target_os = "macos")]
pub(crate) fn pre_main_hardening_macos() {
    // SAFETY: `ptrace(PT_DENY_ATTACH)` is a mac-only kernel request with plain integer
    // arguments; the null pointer is explicitly allowed for this request.
    let ret_code = unsafe { libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) };
    if ret_code == -1 {
        eprintln!(
            "ERROR: ptrace(PT_DENY_ATTACH) failed: {}",
            std::io::Error::last_os_error()
        );
        std::process::exit(PTRACE_DENY_ATTACH_FAILED_EXIT_CODE);
    }

    set_core_file_size_limit_to_zero();

    remove_env_vars_with_prefix(b"DYLD_");
}

#[cfg(unix)]
fn set_core_file_size_limit_to_zero() {
    if let Err(error) = limit_core_size() {
        eprintln!("ERROR: setrlimit(RLIMIT_CORE) failed: {error}");
        std::process::exit(SET_RLIMIT_CORE_FAILED_EXIT_CODE);
    }
}

#[cfg(unix)]
fn limit_core_size() -> std::io::Result<()> {
    use nix::sys::resource::{getrlimit, setrlimit, Resource};

    // Read the current limits first so an already-hardened process is left
    // untouched; otherwise apply the hardening policy of zero core dumps.
    let (soft_limit, hard_limit) = getrlimit(Resource::RLIMIT_CORE)?;
    if soft_limit == 0 && hard_limit == 0 {
        return Ok(());
    }
    setrlimit(Resource::RLIMIT_CORE, 0, 0)?;
    Ok(())
}

#[cfg(windows)]
pub(crate) fn pre_main_hardening_windows() {}

/// Removes every environment variable whose name starts with `prefix`.
///
/// `std::env::remove_var` is safe in edition 2021, but the process environment
/// is shared state and the C runtime's environment functions are not
/// thread-safe: mutating it while another thread reads or writes it is a data
/// race. This is only reachable from [`pre_main_hardening`], which callers
/// invoke at process startup before spawning threads; on Linux
/// [`assert_single_threaded`] checks that precondition.
#[cfg(unix)]
fn remove_env_vars_with_prefix(prefix: &[u8]) {
    assert_single_threaded();
    for key in env_keys_with_prefix(std::env::vars_os(), prefix) {
        std::env::remove_var(key);
    }
}

/// Asserts that the current thread is the only thread in the process.
///
/// Linux exposes the live thread list through `/proc/self/task`; when that
/// probe is unavailable the caller contract is documented rather than checked.
#[cfg(target_os = "linux")]
fn assert_single_threaded() {
    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        let count = tasks.filter_map(Result::ok).count();
        assert!(
            count <= 1,
            "process hardening mutates the environment, which is only sound while \
             single-threaded, but {count} threads are running"
        );
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn assert_single_threaded() {}

#[cfg(unix)]
fn env_keys_with_prefix<I>(vars: I, prefix: &[u8]) -> Vec<OsString>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    vars.into_iter()
        .filter_map(|(key, _)| {
            key.as_os_str()
                .as_bytes()
                .starts_with(prefix)
                .then_some(key)
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    #[cfg(target_os = "linux")]
    fn hardening_helpers_report_success() {
        assert!(disable_dumping().is_ok());
        assert!(limit_core_size().is_ok());
    }

    #[test]
    fn env_keys_with_prefix_handles_non_utf8_entries() {
        let non_utf8_key1 = OsStr::from_bytes(b"R\xD6DBURK").to_os_string();
        assert!(non_utf8_key1.clone().into_string().is_err());
        let non_utf8_key2 = OsString::from_vec(vec![b'L', b'D', b'_', 0xF0]);
        assert!(non_utf8_key2.clone().into_string().is_err());

        let non_utf8_value = OsString::from_vec(vec![0xF0, 0x9F, 0x92, 0xA9]);

        let keys = env_keys_with_prefix(
            vec![
                (non_utf8_key1, non_utf8_value.clone()),
                (non_utf8_key2.clone(), non_utf8_value),
            ],
            b"LD_",
        );
        assert_eq!(
            keys,
            vec![non_utf8_key2],
            "non-UTF-8 env entries with LD_ prefix should be retained"
        );
    }

    #[test]
    fn env_keys_with_prefix_filters_only_matching_keys() {
        let ld_test_var = OsStr::from_bytes(b"LD_TEST");
        let vars = vec![
            (OsString::from("PATH"), OsString::from("/usr/bin")),
            (ld_test_var.to_os_string(), OsString::from("1")),
            (OsString::from("DYLD_FOO"), OsString::from("bar")),
        ];

        let keys = env_keys_with_prefix(vars, b"LD_");
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].as_os_str(), ld_test_var);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn pre_main_hardening_is_a_noop_on_windows() {
        pre_main_hardening();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    #[test]
    fn disabling_process_dumping_succeeds() {
        disable_process_dumping().expect("prctl(PR_SET_DUMPABLE, 0) must succeed");
    }
}

