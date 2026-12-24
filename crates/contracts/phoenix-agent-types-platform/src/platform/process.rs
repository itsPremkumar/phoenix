#[cfg(unix)]
#[must_use]
pub fn process_start_id(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        let command_end = stat.rfind(')')?;
        let start_time = stat.get(command_end + 2..)?.split(' ').nth(19)?;
        if !start_time.is_empty() {
            return Some(format!("proc:{start_time}"));
        }
    }
    ps_process_start_id(pid)
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn ps_process_start_id(pid: u32) -> Option<String> {
    if matches!(pid_exists(pid), Ok(false)) {
        return None;
    }
    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .env("LC_ALL", "C")
        .env("LC_TIME", "C")
        .env("LANG", "C")
        .env("TZ", "UTC")
        .output()
        .ok()?;
    let start_time = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!start_time.is_empty()).then(|| format!("ps:{start_time}"))
}

#[cfg(target_vendor = "apple")]
fn ps_process_start_id(pid: u32) -> Option<String> {
    let start = darwin::kinfo_proc(pid).ok().flatten()?.p_starttime.tv_sec;
    // `libc::tm` has no `Default` impl on every supported libc, so initialize the
    // fields explicitly; `gmtime_r` fully overwrites the value on success.
    let mut civil = libc::tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null_mut(),
    };
    // SAFETY: `start` is a live `time_t` and `civil` is a writable `libc::tm`; `gmtime_r`
    // writes into it and returns null on failure, which is checked.
    if unsafe { libc::gmtime_r(&raw const start, &raw mut civil) }.is_null() {
        return None;
    }
    let mut buffer = [0u8; 64];
    // SAFETY: `buffer` is a 64-byte writable array, the format and `civil` are valid
    // C pointers for the call, and the locale argument may be null.
    let written = unsafe {
        libc::strftime_l(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            c"%c".as_ptr(),
            &raw const civil,
            std::ptr::null_mut(),
        )
    };
    let lstart = String::from_utf8_lossy(buffer.get(..written)?);
    (written > 0).then(|| format!("ps:{lstart}"))
}

#[cfg(windows)]
#[must_use]
pub fn process_start_id(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = winapi::open_process(winapi::PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let ticks = winapi::process_creation_ticks(&handle);
    ticks.map(|ticks| format!("win:{ticks}"))
}

#[cfg(not(any(unix, windows)))]
pub fn process_start_id(_pid: u32) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
#[must_use]
pub fn process_executable_path(pid: u32) -> Option<std::path::PathBuf> {
    if pid == 0 {
        return None;
    }
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(all(unix, target_vendor = "apple"))]
#[must_use]
pub fn process_executable_path(pid: u32) -> Option<std::path::PathBuf> {
    if pid == 0 {
        return None;
    }
    let Ok(path_max) = usize::try_from(libc::PATH_MAX) else {
        return None;
    };
    let mut buffer = vec![0u8; 4 * path_max];
    let Ok(buffer_len) = u32::try_from(buffer.len()) else {
        return None;
    };
    let Ok(pid) = checked_pid(pid) else {
        return None;
    };
    // SAFETY: `buffer` is a live PATH_MAX array and `pid` is the checked C `pid_t`;
    // `proc_pidpath` writes at most `buffer_len` bytes into it.
    let written = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer_len) };
    if written <= 0 {
        return None;
    }
    let Ok(written) = usize::try_from(written) else {
        return None;
    };
    let written = written.min(buffer.len());
    let end = buffer[..written]
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(written);
    Some(std::path::PathBuf::from(
        String::from_utf8_lossy(&buffer[..end]).into_owned(),
    ))
}

#[cfg(all(unix, not(any(target_os = "linux", target_vendor = "apple"))))]
pub fn process_executable_path(_pid: u32) -> Option<std::path::PathBuf> {
    None
}

#[cfg(windows)]
#[must_use]
pub fn process_executable_path(pid: u32) -> Option<std::path::PathBuf> {
    if pid == 0 {
        return None;
    }
    let handle = winapi::open_process(winapi::PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let mut buffer = [0u16; 1024];
    let Ok(mut size) = u32::try_from(buffer.len()) else {
        return None;
    };
    let written = winapi::query_full_process_image_name(
        &handle,
        buffer.as_mut_ptr(),
        std::ptr::from_mut(&mut size),
    );
    if written == 0 {
        return None;
    }
    let size = usize::try_from(size).map_or(buffer.len(), |size| size.min(buffer.len()));
    let end = buffer
        .iter()
        .take(size)
        .position(|wide| *wide == 0)
        .unwrap_or(size);
    // Invariant: `end` is either a position within `buffer[..size]` or `size`,
    // and `size <= buffer.len()`, so `end <= buffer.len()` and `split_at` is safe.
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        buffer.split_at(end).0,
    )))
}

#[cfg(not(any(unix, windows)))]
pub fn process_executable_path(_pid: u32) -> Option<std::path::PathBuf> {
    None
}

#[cfg(unix)]
fn send_signal(pid: libc::pid_t, signal: libc::c_int) -> std::io::Result<()> {
    // SAFETY: `kill` has no memory-safety preconditions; `pid` is a `pid_t` and `signal`
    // is a plain signal number, and the result is checked here.
    if unsafe { libc::kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(unix)]
fn set_sigint_disposition(handler: libc::sighandler_t) -> std::io::Result<()> {
    // SAFETY: `handler` is `SIG_DFL`, `SIG_IGN`, or a valid `extern "C"` function pointer
    // with the signal-handler ABI, and `signal` only changes this process's SIGINT
    // disposition.
    if unsafe { libc::signal(libc::SIGINT, handler) } == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when sending `SIGTSTP` to the process group fails.
pub fn stop_own_process_group() -> anyhow::Result<()> {
    if let Err(error) = send_signal(0, libc::SIGTSTP) {
        anyhow::bail!("stopping the process group failed: {error}");
    }
    Ok(())
}

#[cfg(unix)]
extern "C" fn swallow_sigint(_signal: libc::c_int) {}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when the `SIGINT` disposition cannot be changed.
pub fn ignore_sigint_for_suspend() -> anyhow::Result<()> {
    let handler: extern "C" fn(libc::c_int) = swallow_sigint;
    #[expect(
        clippy::as_conversions,
        reason = "signal requires an integer handler; no safe fn-pointer conversion exists and transmute is forbidden"
    )]
    let handler = handler as libc::sighandler_t;
    set_sigint_disposition(handler)
        .map_err(|error| anyhow::anyhow!("ignoring SIGINT for suspend failed: {error}"))
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when the `SIGINT` disposition cannot be restored.
pub fn restore_default_sigint() -> anyhow::Result<()> {
    set_sigint_disposition(libc::SIG_DFL).map_err(|error| {
        anyhow::anyhow!("restoring the default SIGINT after suspend failed: {error}")
    })
}

#[cfg(not(unix))]
/// # Errors
///
/// Always fails on non-POSIX platforms: suspending requires a process group.
pub fn stop_own_process_group() -> anyhow::Result<()> {
    anyhow::bail!("suspend to background requires a POSIX process group")
}

#[cfg(not(unix))]
/// # Errors
///
/// Always fails on non-POSIX platforms: suspending requires a process group.
pub fn ignore_sigint_for_suspend() -> anyhow::Result<()> {
    anyhow::bail!("suspend to background requires a POSIX process group")
}

#[cfg(not(unix))]
/// # Errors
///
/// Always fails on non-POSIX platforms: suspending requires a process group.
pub fn restore_default_sigint() -> anyhow::Result<()> {
    anyhow::bail!("suspend to background requires a POSIX process group")
}

/// Converts a `u32` pid to a C process id type, preserving the conversion error.
///
/// A pid wider than the target type must never be `as`-cast: the wrap turns it
/// negative and could address a different process or process group.
///
/// # Errors
///
/// Returns the target type's conversion error when `pid` does not fit.
// `libc::pid_t` exists only on unix, so the helper is generic instead of naming
// it, and is compiled for tests on every platform. Its production caller is the
// Darwin executable-path lookup.
#[cfg(any(test, target_vendor = "apple"))]
fn checked_pid<T>(pid: u32) -> Result<T, T::Error>
where
    T: TryFrom<u32>,
{
    T::try_from(pid)
}

#[cfg(unix)]
fn pid_exists(pid: u32) -> std::io::Result<bool> {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return Ok(false);
    };
    match send_signal(pid, 0) {
        Ok(()) => Ok(true),
        Err(error) => match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(false),
            Some(libc::EPERM) => Ok(true),
            _ => Err(error),
        },
    }
}

#[cfg(unix)]
/// # Errors
///
/// Returns an error when the liveness probe itself fails, for example when
/// `kill(0)` reports an error other than "no such process" or "not permitted".
pub fn is_process_alive(pid: u32) -> anyhow::Result<bool> {
    if pid == 0 {
        return Ok(false);
    }
    if std::path::Path::new(&format!("/proc/{pid}")).exists() {
        let zombie = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find_map(|l| l.strip_prefix("State:"))
                    .map(|state| state.trim_start().starts_with('Z'))
            });
        return Ok(!zombie.unwrap_or(false));
    }
    if !pid_exists(pid)
        .map_err(|error| anyhow::anyhow!("kill(0) liveness probe failed: {error}"))?
    {
        return Ok(false);
    }
    #[cfg(target_vendor = "apple")]
    let zombie = darwin::kinfo_proc(pid)?.is_some_and(|info| u32::from(info.p_stat) == libc::SZOMB);
    #[cfg(not(target_vendor = "apple"))]
    let zombie = {
        let output = std::process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "stat="])
            .output()?;
        String::from_utf8_lossy(&output.stdout)
            .trim_start()
            .starts_with('Z')
    };
    Ok(!zombie)
}

#[cfg(windows)]
/// # Errors
///
/// Returns an error only when the process handle could be opened but its exit
/// code could not be queried. A failed open never errors: access denied
/// reports `Ok(true)` (the process exists but is protected) and every other
/// open failure reports `Ok(false)`. `pid == 0` is `Ok(false)`.
pub fn is_process_alive(pid: u32) -> anyhow::Result<bool> {
    if pid == 0 {
        return Ok(false);
    }
    winapi::is_still_active(pid)
        .map_err(|error| anyhow::anyhow!("process liveness query failed: {error}"))
}

#[cfg(not(any(unix, windows)))]
/// # Errors
///
/// Always fails: process liveness is not implemented on this platform.
pub fn is_process_alive(_pid: u32) -> anyhow::Result<bool> {
    anyhow::bail!("process liveness is not implemented on this platform")
}

#[cfg(target_vendor = "apple")]
mod darwin {
    #[repr(C)]
    pub(super) struct KinfoProc {
        pub(super) p_starttime: libc::timeval,
        _p_vmspace: *mut libc::c_void,
        _p_sigacts: *mut libc::c_void,
        _p_flag: libc::c_int,
        pub(super) p_stat: u8,
        _rest: [u8; 611],
    }

    const _: () = assert!(
        std::mem::size_of::<KinfoProc>() == 648 && std::mem::offset_of!(KinfoProc, p_stat) == 36
    );

    impl KinfoProc {
        fn zeroed_layout() -> Self {
            Self {
                p_starttime: libc::timeval {
                    tv_sec: 0,
                    tv_usec: 0,
                },
                _p_vmspace: std::ptr::null_mut(),
                _p_sigacts: std::ptr::null_mut(),
                _p_flag: 0,
                p_stat: 0,
                _rest: [0; 611],
            }
        }
    }

    pub(super) fn kinfo_proc(pid: u32) -> std::io::Result<Option<KinfoProc>> {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return Ok(None);
        };
        let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
        let mut info = KinfoProc::zeroed_layout();
        let mut length = std::mem::size_of::<KinfoProc>();
        // SAFETY: `name` is a live 4-element MIB array, `info`/`length` are valid
        // out-parameters sized to `KinfoProc`, and the old-value pointers are null.
        let status = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                4,
                (&raw mut info).cast(),
                &raw mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((length != 0).then_some(info))
    }
}

#[cfg(windows)]
mod winapi {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    pub(crate) const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    pub(crate) const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: i32 = 5;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.high_date_time)) << 32 | u64::from(self.low_date_time)
        }
    }

    type Handle = *mut c_void;

    // SAFETY: These are the documented Win32 process APIs; call sites below pass
    // handles obtained from `OpenProcess` and valid out-parameters. `OpenProcess`
    // takes only integer arguments and returns a handle value, so calling it has
    // no memory-safety preconditions; using the returned handle still requires the
    // ownership established at the call site.
    unsafe extern "system" {
        #[link_name = "OpenProcess"]
        safe fn open_process_win32(access: u32, inherit_handle: i32, process_id: usize) -> Handle;
        #[link_name = "QueryFullProcessImageNameW"]
        fn query_full_process_image_name_win32(
            handle: Handle,
            flags: u32,
            exe_name: *mut u16,
            size: *mut u32,
        ) -> i32;
        #[link_name = "GetExitCodeProcess"]
        fn get_exit_code_process(handle: Handle, exit_code: *mut u32) -> i32;
        #[link_name = "GetProcessTimes"]
        fn get_process_times(
            handle: Handle,
            creation_time: *mut FileTime,
            exit_time: *mut FileTime,
            kernel_time: *mut FileTime,
            user_time: *mut FileTime,
        ) -> i32;
    }

    pub(crate) fn open_process(access: u32, pid: u32) -> Option<OwnedHandle> {
        let pid = usize::try_from(pid).ok()?;
        let handle = open_process_win32(access, 0, pid);
        if handle.is_null() {
            return None;
        }
        // SAFETY: `OpenProcess` succeeded, so `handle` is an owned process handle;
        // `OwnedHandle` closes it exactly once on every later path and on drop.
        Some(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    pub(crate) fn query_full_process_image_name(
        handle: &OwnedHandle,
        buffer: *mut u16,
        size: *mut u32,
    ) -> i32 {
        // SAFETY: `handle` owns a live process handle and the caller guarantees
        // `buffer`/`size` describe a valid writable UTF-16 buffer and its capacity.
        unsafe { query_full_process_image_name_win32(handle.as_raw_handle(), 0, buffer, size) }
    }

    pub(crate) fn process_creation_ticks(handle: &OwnedHandle) -> Option<u64> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // SAFETY: `handle` owns a live process handle and all four out-parameters
        // are valid, distinct `FileTime` values on this stack frame.
        let ok = unsafe {
            get_process_times(
                handle.as_raw_handle(),
                std::ptr::from_mut(&mut creation),
                std::ptr::from_mut(&mut exit),
                std::ptr::from_mut(&mut kernel),
                std::ptr::from_mut(&mut user),
            )
        };
        (ok != 0).then(|| creation.ticks())
    }

    /// Pure decision table for process liveness.
    ///
    /// `open_error` is the OS error of a failed `OpenProcess` (`None` when the
    /// handle was opened); `exit_code` is the result of `GetExitCodeProcess`
    /// and is only consulted when the handle opened.
    fn liveness_outcome(
        open_error: Option<std::io::Error>,
        exit_code: std::io::Result<u32>,
    ) -> std::io::Result<bool> {
        match open_error {
            Some(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) => Ok(true),
            Some(_) => Ok(false),
            None => exit_code.map(|code| code == STILL_ACTIVE),
        }
    }

    pub(crate) fn is_still_active(pid: u32) -> std::io::Result<bool> {
        let Some(handle) = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid) else {
            // `last_os_error` is std's safe wrapper around `GetLastError`; the
            // failed `OpenProcess` immediately above set it on this thread.
            return liveness_outcome(Some(std::io::Error::last_os_error()), Ok(0));
        };
        let mut exit_code = 0;
        // SAFETY: `handle` owns a live process handle and `exit_code` is a valid
        // `u32` out-parameter; the handle is closed by its owner on return.
        let ok = unsafe {
            get_exit_code_process(handle.as_raw_handle(), std::ptr::from_mut(&mut exit_code))
        };
        let exit_code = if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(exit_code)
        };
        liveness_outcome(None, exit_code)
    }

    #[cfg(test)]
    mod tests {
        use super::{liveness_outcome, FileTime, STILL_ACTIVE};

        #[test]
        fn file_time_ticks_combine_the_high_and_low_words() {
            let time = FileTime {
                low_date_time: u32::MAX,
                high_date_time: 1,
            };
            assert_eq!(time.ticks(), 0x1_FFFF_FFFF);
            assert_eq!(FileTime::default().ticks(), 0);
        }

        #[test]
        fn liveness_outcome_covers_every_os_answer() {
            // Open denied: the process exists but is protected.
            assert!(matches!(
                liveness_outcome(
                    Some(std::io::Error::from_raw_os_error(
                        super::ERROR_ACCESS_DENIED
                    )),
                    Ok(0)
                ),
                Ok(true)
            ));
            // Any other open failure: no such process.
            assert!(matches!(
                liveness_outcome(Some(std::io::Error::other("open failed")), Ok(0)),
                Ok(false)
            ));
            // Exit-code query failure surfaces as an error.
            assert!(liveness_outcome(None, Err(std::io::Error::other("query failed"))).is_err());
            // Successful query: the STILL_ACTIVE sentinel means alive, any
            // other exit code means dead.
            assert!(matches!(liveness_outcome(None, Ok(STILL_ACTIVE)), Ok(true)));
            assert!(matches!(liveness_outcome(None, Ok(1)), Ok(false)));
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn self_process_identity_and_liveness() {
        let id = process_start_id(std::process::id());
        let Some(id) = id else {
            panic!("a live process must expose its creation-time identity");
        };
        assert!(id.starts_with("win:") && id[4..].chars().all(|c| c.is_ascii_digit()));
        assert_eq!(process_start_id(std::process::id()), Some(id));
        assert!(is_process_alive(std::process::id()).unwrap_or(false));
    }

    #[test]
    fn invalid_pid_is_dead() {
        assert_eq!(process_start_id(0), None);
        assert_eq!(process_start_id(u32::MAX), None);
        assert!(!is_process_alive(0).unwrap_or(true));
        assert!(!is_process_alive(u32::MAX).unwrap_or(true));
    }

    #[test]
    fn the_idle_process_pid_cannot_be_opened() {
        assert!(winapi::open_process(winapi::PROCESS_QUERY_LIMITED_INFORMATION, 0).is_none());
    }
}

#[cfg(all(test, unix))]
mod liveness_tests {
    use super::*;

    #[test]
    fn a_live_process_reads_alive() {
        assert!(is_process_alive(std::process::id()).expect("liveness probe"));
    }

    #[test]
    fn a_pid_beyond_the_pidt_range_is_dead() {
        assert!(!is_process_alive(u32::MAX).expect("liveness probe"));
    }

    #[test]
    fn zero_and_unrepresentable_pids_are_rejected_before_any_signal() {
        assert_eq!(process_start_id(0), None);
        assert!(!is_process_alive(0).expect("liveness probe"));
        // A pid wider than `pid_t` fails the conversion in `pid_exists` and reads
        // dead without a `kill` probe.
        assert!(!pid_exists(u32::MAX).expect("the pid conversion must not error"));
        assert_eq!(process_start_id(u32::MAX), None);
    }

    #[test]
    fn the_signal_wrapper_reports_a_missing_process() {
        assert_eq!(
            send_signal(libc::pid_t::MAX, 0)
                .expect_err("no process can own the maximum pid")
                .raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[test]
    fn a_nonexistent_pid_reads_dead_through_the_fallback() {
        assert!(!is_process_alive(100_000_000).expect("liveness probe"));
    }

    #[test]
    fn a_dead_pid_has_no_identity_and_spawns_no_ps() {
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "PA_TYPES_DEAD_PID_PS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().expect("temp dir");
            let fake_ps = dir.path().join("ps");
            std::fs::write(&fake_ps, "#!/bin/sh\necho 'Thu Jan  1 00:00:00 1970'\n")
                .expect("write the fake ps");
            std::fs::set_permissions(&fake_ps, std::fs::Permissions::from_mode(0o755))
                .expect("make the fake ps executable");
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "platform::process::liveness_tests::a_dead_pid_has_no_identity_and_spawns_no_ps",
                ])
                .env(CHILD, "1")
                .env("PATH", dir.path())
                .output()
                .expect("re-run with only the fake ps on PATH");
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let fake_ps_output = std::process::Command::new("ps").output().unwrap();
        assert_ne!(fake_ps_output.stdout.len(), 0);
        assert_eq!(process_start_id(100_000_000), None);
        assert!(process_start_id(std::process::id()).is_some());
    }
}

#[cfg(all(test, target_vendor = "apple"))]
mod darwin_process_record_tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn ps_lstart_identity(pid: u32) -> Option<String> {
        let output = Command::new("/bin/ps")
            .args(["-p", &pid.to_string(), "-o", "lstart="])
            .env("LC_ALL", "C")
            .env("LC_TIME", "C")
            .env("LANG", "C")
            .env("TZ", "UTC")
            .output()
            .ok()?;
        let lstart = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!lstart.is_empty()).then(|| format!("ps:{lstart}"))
    }

    #[test]
    fn identity_and_zombie_state_match_ps_with_no_ps_on_path() {
        const CHILD: &str = "PA_TYPES_PROCESS_RECORD_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "platform::process::darwin_process_record_tests::identity_and_zombie_state_match_ps_with_no_ps_on_path",
                ])
                .env(CHILD, "1")
                .env("PATH", "/var/empty")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let mut child = Command::new("/bin/sleep")
            .arg("600")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let live = [pid, 1];
        assert_eq!(live.map(process_start_id), live.map(ps_lstart_identity));
        assert!(is_process_alive(pid).unwrap());
        child.kill().unwrap();
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        assert_eq!(
            // SAFETY: `info.as_mut_ptr()` is a valid out-parameter for one `siginfo_t` and
            // `pid` is the child just killed; `waitid` with WNOWAIT only observes that
            // child's state, and the initialized result is never read.
            unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOWAIT,
                )
            },
            0
        );
        assert_eq!(process_start_id(pid), ps_lstart_identity(pid));
        assert!(!is_process_alive(pid).unwrap());
        child.wait().unwrap();
        assert_eq!(
            (process_start_id(pid), ps_lstart_identity(pid)),
            (None, None)
        );
    }
}

#[cfg(all(test, unix))]
mod suspend_shield_tests {
    use super::*;

    fn sigint_disposition() -> &'static str {
        let mut action = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
        // SAFETY: `action` is zero-initialized, which is a valid `sigaction` bit pattern,
        // and a null new-handler means "query only"; the call fills `action`.
        unsafe {
            libc::sigaction(libc::SIGINT, std::ptr::null(), action.as_mut_ptr());
        }
        // SAFETY: a zero-initialized `sigaction` is valid even if the query failed, and a
        // successful call above initialized it fully.
        let handler = unsafe { action.assume_init().sa_sigaction };
        if handler == libc::SIG_DFL {
            "default"
        } else if handler == libc::SIG_IGN {
            "ignored"
        } else {
            "caught"
        }
    }

    #[test]
    fn shield_installs_a_handler_and_restore_returns_the_default() {
        let before = sigint_disposition();
        ignore_sigint_for_suspend().expect("shield");
        assert_eq!(
            sigint_disposition(),
            "caught",
            "the shield is a caught handler (a queued signal delivered to a stopped process is evaluated at delivery — SIG_IGN would let a pending SIGINT kill the process after the resume restored the default)"
        );
        restore_default_sigint().expect("restore");
        assert_eq!(
            sigint_disposition(),
            "default",
            "the resume restored the default disposition"
        );
        set_sigint_disposition(if before == "ignored" {
            libc::SIG_IGN
        } else {
            libc::SIG_DFL
        })
        .expect("restore the disposition observed at the start of the test");
    }
}

#[cfg(test)]
mod executable_path_tests {
    use super::*;

    #[test]
    fn own_pid_resolves_and_zero_does_not() {
        let resolved = process_executable_path(std::process::id())
            .expect("the own pid's executable must resolve");
        let current = std::env::current_exe().expect("current_exe");
        let resolved_name = resolved
            .file_name()
            .map_or_else(String::default, |name| name.to_string_lossy().to_string());
        let current_name = current
            .file_name()
            .map_or_else(String::default, |name| name.to_string_lossy().to_string());
        assert_eq!(
            resolved_name, current_name,
            "the own pid must resolve to the running executable ({resolved:?} vs {current:?})"
        );
        assert_eq!(process_executable_path(0), None);
    }

    #[test]
    fn a_pid_with_no_process_has_no_executable_path() {
        assert_eq!(process_executable_path(100_000_000), None);
    }
}

#[cfg(all(test, not(unix)))]
mod posix_only_api_tests {
    use super::*;

    #[test]
    fn suspend_helpers_report_the_missing_posix_process_group() {
        for result in [
            stop_own_process_group(),
            ignore_sigint_for_suspend(),
            restore_default_sigint(),
        ] {
            let error = result.expect_err("POSIX-only suspend helpers must fail here");
            assert!(
                error.to_string().contains("POSIX process group"),
                "unexpected error: {error}"
            );
        }
    }
}

#[cfg(all(test, windows))]
mod windows_child_tests {
    use super::*;

    #[test]
    fn a_live_child_has_a_stable_identity_and_is_not_alive_after_reaping() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 5 127.0.0.1 >nul"])
            .spawn()
            .expect("spawn a short-lived child");
        let pid = child.id();
        let identity = process_start_id(pid).expect("a live child exposes its creation identity");
        assert!(identity.starts_with("win:"));
        assert_eq!(process_start_id(pid), Some(identity));
        assert!(is_process_alive(pid).expect("liveness probe"));
        child.kill().expect("kill the child");
        child.wait().expect("reap the child");
        drop(child);
        assert!(
            !is_process_alive(pid).expect("liveness probe after reaping"),
            "a reaped child must not read as alive"
        );
    }
}

#[cfg(test)]
mod pid_conversion_tests {
    use super::*;

    #[test]
    fn checked_pid_accepts_a_normal_pid_and_rejects_a_wrapping_one() {
        assert_eq!(checked_pid::<i32>(4242), Ok(4242));
        // `u32::MAX` must be an error, never a negative pid that could address
        // a different process or process group.
        assert!(checked_pid::<i32>(u32::MAX).is_err());
    }
}
