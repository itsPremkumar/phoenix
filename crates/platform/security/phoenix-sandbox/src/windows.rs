use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    AclSizeInformation, AddAce, CreateRestrictedToken, GetAce, GetAclInformation, GetLengthSid,
    ACL, ACL_REVISION, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE,
    LUA_TOKEN, SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
    WRITE_RESTRICTED,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Memory::{LocalAlloc, LPTR};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, ResumeThread,
    WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, INFINITE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

use crate::policy::{SandboxPolicy, SandboxScope};
use crate::{SandboxError, SANDBOX_HELPER_ENV, SANDBOX_POLICY_ENV};

const CAPABILITY_WRITE_MASK: u32 = 0x120116 | 0x0001_0000 | 0x0000_0040;
const INHERIT_BOTH: u8 = 0x01 | 0x02;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxState {
    pub version: u32,
    pub roots: BTreeMap<String, String>,
    pub readonly_sid: String,
}

impl SandboxState {
    fn new() -> Self {
        Self {
            version: 1,
            roots: BTreeMap::new(),
            readonly_sid: random_sid_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowsSandboxStatus {
    pub state_path: PathBuf,
    pub state_present: bool,
    pub granted_roots: Vec<String>,
    pub helper: Option<PathBuf>,
    pub elevated: ElevatedStatus,
}

pub fn helper_path() -> Option<PathBuf> {
    if let Ok(value) = std::env::var(SANDBOX_HELPER_ENV) {
        if !value.trim().is_empty() {
            let candidate = PathBuf::from(value);
            return candidate.is_file().then_some(candidate);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let mut directory = exe.parent()?.to_path_buf();
    if directory
        .file_name()
        .map(|name| name == "deps")
        .unwrap_or(false)
    {
        directory = directory.parent()?.to_path_buf();
    }
    let candidate = directory.join("phoenix-sandbox-run.exe");
    candidate.is_file().then_some(candidate)
}

pub fn load_state() -> Result<Option<SandboxState>, SandboxError> {
    let path = crate::state::state_path();
    if !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path).map_err(|error| {
        SandboxError::Backend(format!("cannot read `{}`: {error}", path.display()))
    })?;
    let state = serde_json::from_str(&raw).map_err(|error| {
        SandboxError::Backend(format!(
            "`{}` is not valid sandbox state: {error}",
            path.display()
        ))
    })?;
    Ok(Some(state))
}

pub fn ensure_state() -> Result<SandboxState, SandboxError> {
    if let Some(state) = load_state()? {
        return Ok(state);
    }
    let state = SandboxState::new();
    save_state(&state)?;
    Ok(state)
}

fn save_state(state: &SandboxState) -> Result<(), SandboxError> {
    let path = crate::state::state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            SandboxError::Backend(format!("cannot create `{}`: {error}", parent.display()))
        })?;
    }
    let payload = serde_json::to_string_pretty(state)
        .map_err(|error| SandboxError::Backend(format!("cannot serialize state: {error}")))?;
    std::fs::write(&path, payload).map_err(|error| {
        SandboxError::Backend(format!("cannot write `{}`: {error}", path.display()))
    })
}

pub fn remove_state() -> Result<(), SandboxError> {
    let path = crate::state::state_path();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| {
            SandboxError::Backend(format!("cannot remove `{}`: {error}", path.display()))
        })?;
    }
    Ok(())
}

pub fn status() -> WindowsSandboxStatus {
    let state = load_state().ok().flatten();
    WindowsSandboxStatus {
        state_path: crate::state::state_path(),
        state_present: state.is_some(),
        granted_roots: state
            .map(|state| state.roots.keys().cloned().collect())
            .unwrap_or_default(),
        helper: helper_path(),
        elevated: elevated_status(),
    }
}

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Security::GetTokenInformation;
    use windows_sys::Win32::Security::TokenElevation;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: `GetCurrentProcess` takes no arguments and returns a pseudo-handle that
    // is valid for this process.
    let process = unsafe { GetCurrentProcess() };
    let mut token = std::ptr::null_mut();
    // SAFETY: `process` is the live process pseudo-handle; `token` is a writable
    // out-parameter that receives an owned token handle closed exactly once below.
    if unsafe {
        OpenProcessToken(
            process,
            windows_sys::Win32::Security::TOKEN_QUERY,
            &mut token,
        )
    } == 0
    {
        return false;
    }
    let mut elevation = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `token` is a live process token; `elevation` and `size` are live stack
    // locals, and `size` is the exact byte length of the out-buffer passed with them.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut u32).cast(),
            size,
            &mut size,
        )
    } != 0;
    // SAFETY: `token` was returned by `OpenProcessToken` above and is closed exactly
    // once here.
    unsafe { windows_sys::Win32::Foundation::CloseHandle(token) };
    ok && elevation != 0
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ElevatedStatus {
    pub available: bool,
    pub reason: Option<String>,
    pub capabilities: Vec<String>,
}

impl ElevatedStatus {
    pub fn detect() -> Self {
        let capabilities = vec![
            "deny-read enforcement through dedicated sandbox accounts".to_string(),
            "network filtering through the Windows Filtering Platform".to_string(),
            "a private desktop for the contained process tree".to_string(),
        ];
        if is_elevated() {
            return Self {
                available: true,
                reason: None,
                capabilities,
            };
        }
        Self {
            available: false,
            reason: Some(
                "the elevated sandbox needs an Administrator shell and a registered Windows service; \
                 run `phoenix sandbox setup --elevated` from an elevated prompt"
                    .to_string(),
            ),
            capabilities,
        }
    }
}

pub fn elevated_status() -> ElevatedStatus {
    ElevatedStatus::detect()
}

pub fn setup_elevated() -> Result<String, SandboxError> {
    let status = elevated_status();
    if !status.available {
        return Err(SandboxError::Backend(status.reason.unwrap_or_else(|| {
            "the elevated sandbox is not available".to_string()
        })));
    }
    let state = ensure_state()?;
    Ok(format!(
        "prepared the elevated sandbox state ({} capability SID(s) recorded). \
         The elevated backend additionally needs the Phoenix sandbox service to be registered; \
         it adds: {}.",
        state.roots.len(),
        status.capabilities.join(", ")
    ))
}

pub fn revoke_all_grants() -> Result<usize, SandboxError> {
    let Some(state) = load_state()? else {
        return Ok(0);
    };
    let mut revoked = 0usize;
    let mut first_error: Option<SandboxError> = None;
    for (root, sid) in &state.roots {
        match revoke_root_writable(sid, Path::new(root)) {
            Ok(()) => revoked += 1,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    remove_state()?;
    match first_error {
        Some(error) => Err(error),
        None => Ok(revoked),
    }
}

pub fn resolve_executable(program: &str) -> Result<std::path::PathBuf, SandboxError> {
    let path = std::env::var_os("PATH");
    resolve_executable_with_path(program, path.as_deref())
}

fn resolve_executable_with_path(
    program: &str,
    path: Option<&std::ffi::OsStr>,
) -> Result<std::path::PathBuf, SandboxError> {
    let candidate = std::path::Path::new(program);
    if candidate.components().count() > 1 {
        return Ok(candidate.to_path_buf());
    }
    let path = path.ok_or_else(|| {
        SandboxError::Backend(format!("cannot resolve `{program}`: PATH is not set"))
    })?;
    for directory in std::env::split_paths(path) {
        let full = directory.join(program);
        if full.is_file() {
            return Ok(full);
        }
        for extension in ["exe", "cmd", "bat"] {
            let with_extension = directory.join(format!("{program}.{extension}"));
            if with_extension.is_file() {
                return Ok(with_extension);
            }
        }
    }
    Err(SandboxError::Backend(format!(
        "cannot resolve `{program}` on PATH"
    )))
}

pub fn ensure_trusted_executable(
    path: &std::path::Path,
    writable_roots: &[std::path::PathBuf],
) -> Result<(), SandboxError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|error| {
        SandboxError::Backend(format!(
            "cannot inspect the executable `{}`: {error}",
            path.display()
        ))
    })?;
    if metadata.file_type().is_symlink() && is_inside_roots(path, writable_roots) {
        return Err(SandboxError::Backend(format!(
            "the executable `{}` is a symlink inside a writable root; \
             a replaceable link cannot be trusted",
            path.display()
        )));
    }
    let mut ancestor = path.parent();
    while let Some(directory) = ancestor {
        if directory.as_os_str().is_empty() {
            break;
        }
        if is_inside_roots(directory, writable_roots) {
            return Err(SandboxError::Backend(format!(
                "the executable `{}` lives under `{}`, which the sandboxed child can write; \
                 a replaceable lookup path cannot be trusted",
                path.display(),
                directory.display()
            )));
        }
        ancestor = directory.parent();
    }
    Ok(())
}

fn is_inside_roots(path: &std::path::Path, roots: &[std::path::PathBuf]) -> bool {
    roots.iter().any(|root| {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        let candidate = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        candidate.starts_with(&root)
    })
}

pub fn selftest() -> Result<String, SandboxError> {
    let policy = SandboxPolicy::read_only();
    let command = vec![
        "cmd.exe".to_string(),
        "/c".to_string(),
        "echo phoenix-sandbox-ok".to_string(),
    ];
    let output = run_sandboxed_with_policy(&policy, &command, true)?;
    if output.exit_code != 0 {
        return Err(SandboxError::Backend(format!(
            "the sandbox self-test command exited with code {}",
            output.exit_code
        )));
    }
    if !output.stdout.contains("phoenix-sandbox-ok") {
        return Err(SandboxError::Backend(format!(
            "the sandbox self-test produced unexpected output: {:?}",
            output.stdout.trim()
        )));
    }
    Ok("restricted-token sandbox self-test passed".into())
}

pub fn run_sandboxed(command: &[String]) -> Result<i32, SandboxError> {
    if command.is_empty() {
        return Err(SandboxError::Backend(
            "the sandbox helper needs a command after `--`".into(),
        ));
    }
    let raw = std::env::var(SANDBOX_POLICY_ENV).map_err(|_| {
        SandboxError::Backend(format!(
            "`{SANDBOX_POLICY_ENV}` is missing from the environment"
        ))
    })?;
    let policy: SandboxPolicy = serde_json::from_str(&raw)
        .map_err(|error| SandboxError::Backend(format!("invalid sandbox policy: {error}")))?;
    let outcome = run_sandboxed_with_policy(&policy, command, false)?;
    Ok(outcome.exit_code)
}

struct RunOutcome {
    exit_code: i32,
    stdout: String,
}

fn run_sandboxed_with_policy(
    policy: &SandboxPolicy,
    command: &[String],
    capture_stdout: bool,
) -> Result<RunOutcome, SandboxError> {
    policy.validate()?;
    if policy.scope == SandboxScope::DangerFullAccess {
        return Err(SandboxError::Unenforceable(
            "the policy grants full access; there is nothing to contain".into(),
        ));
    }
    if !policy.deny_read.is_empty() {
        return Err(SandboxError::Unenforceable(
            "windows unelevated restricted-token sandbox cannot enforce deny-read restrictions \
             directly; refusing to run unsandboxed"
                .into(),
        ));
    }

    let mut restricting_sids: Vec<String> = Vec::new();
    match policy.scope {
        SandboxScope::ReadOnly => {
            let state = ensure_state()?;
            restricting_sids.push(state.readonly_sid.clone());
        }
        SandboxScope::WorkspaceWrite => {
            let mut state = ensure_state()?;
            let mut changed = false;
            for root in &policy.writable_roots {
                if !root.is_absolute() {
                    return Err(SandboxError::Unenforceable(format!(
                        "writable root `{}` is not an absolute path",
                        root.display()
                    )));
                }
                let key = root_key(root);
                let sid = match state.roots.get(&key) {
                    Some(sid) => sid.clone(),
                    None => {
                        let sid = random_sid_string();
                        state.roots.insert(key.clone(), sid.clone());
                        changed = true;
                        sid
                    }
                };
                ensure_root_writable(&sid, root)?;
                restricting_sids.push(sid);
            }
            if changed {
                save_state(&state)?;
            }
        }
        SandboxScope::DangerFullAccess => unreachable!("checked above"),
    }

    // SAFETY: `spawn_restricted` requires that each restricting SID is a valid SID
    // string and that the command/writable roots outlive the call; all arguments are
    // borrowed from this frame for its duration.
    unsafe {
        spawn_restricted(
            command,
            &restricting_sids,
            capture_stdout,
            &policy.writable_roots,
        )
    }
}

/// # Safety
///
/// `command` must be non-empty when it names a program, and every entry of
/// `restricting_sids` must be a valid SID string; the returned SID pointers are freed
/// before this function returns.
unsafe fn spawn_restricted(
    command: &[String],
    restricting_sids: &[String],
    capture_stdout: bool,
    writable_roots: &[std::path::PathBuf],
) -> Result<RunOutcome, SandboxError> {
    if let Some(program) = command.first() {
        let resolved = resolve_executable(program)?;
        ensure_trusted_executable(&resolved, writable_roots)?;
    }
    let mut sid_pointers: Vec<*mut c_void> = Vec::new();
    for value in restricting_sids {
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sid: *mut c_void = std::ptr::null_mut();
        // SAFETY: `wide` is a null-terminated wide SID string alive for the call, and
        // `sid` is a writable out-parameter that receives an owned SID.
        if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) } == 0 {
            return Err(SandboxError::Backend(format!(
                "cannot turn `{value}` into a SID (error {})",
                // SAFETY: `GetLastError` has no preconditions and reads the error set
                // by the failed call immediately above.
                unsafe { GetLastError() }
            )));
        }
        sid_pointers.push(sid);
    }
    // SAFETY: every pointer in `sid_pointers` is a valid SID returned by
    // `ConvertStringSidToSidW` and stays alive until the call returns.
    let result = unsafe { spawn_restricted_inner(command, &sid_pointers, capture_stdout) };
    for sid in sid_pointers {
        // SAFETY: `sid` was allocated by `ConvertStringSidToSidW`, is owned by this
        // frame, and is freed exactly once here.
        unsafe { LocalFree(sid as *mut c_void) };
    }
    result
}

/// # Safety
///
/// Every pointer in `sid_pointers` must be a valid SID allocated with
/// `ConvertStringSidToSidW` and remain valid for the duration of the call.
unsafe fn spawn_restricted_inner(
    command: &[String],
    sid_pointers: &[*mut c_void],
    capture_stdout: bool,
) -> Result<RunOutcome, SandboxError> {
    let mut current_token: HANDLE = std::ptr::null_mut();
    // SAFETY: `GetCurrentProcess` takes no arguments and returns a pseudo-handle that
    // is valid for this process.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `process` is the live process pseudo-handle; `current_token` is a
    // writable out-parameter that receives an owned token handle closed exactly once
    // below.
    if unsafe {
        OpenProcessToken(
            process,
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
            &mut current_token,
        )
    } == 0
    {
        return Err(SandboxError::Backend(format!(
            "OpenProcessToken failed with error {}",
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }
    let mut entries: Vec<SID_AND_ATTRIBUTES> = sid_pointers
        .iter()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: *sid,
            Attributes: 0,
        })
        .collect();
    let mut restricted_token: HANDLE = std::ptr::null_mut();
    // SAFETY: `current_token` is a live token, every SID in `entries` is valid for the
    // call per the caller contract, and `restricted_token` is a writable out-parameter.
    let created = unsafe {
        CreateRestrictedToken(
            current_token,
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN | WRITE_RESTRICTED,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            entries.len() as u32,
            entries.as_mut_ptr(),
            &mut restricted_token,
        )
    };
    // SAFETY: `current_token` was returned by `OpenProcessToken` above and is closed
    // exactly once here; `restricted_token` is a separate owned handle.
    unsafe { CloseHandle(current_token) };
    if created == 0 {
        return Err(SandboxError::Backend(format!(
            "CreateRestrictedToken failed with error {}",
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }

    // SAFETY: `STARTUPINFOW` is a C struct of integers and pointers for which the
    // all-zero bit pattern is valid; `cb` is then set to its size.
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pipe_reader: Option<std::io::PipeReader> = None;
    let mut pipe_writer: Option<std::io::PipeWriter> = None;
    if capture_stdout {
        use std::os::windows::io::AsRawHandle as _;

        let (reader, writer) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                // SAFETY: `restricted_token` was returned by `CreateRestrictedToken`
                // and is closed exactly once on this error path.
                unsafe { CloseHandle(restricted_token) };
                return Err(SandboxError::Backend(format!(
                    "cannot create the stdout pipe: {error}"
                )));
            }
        };
        // SAFETY: both handles are live pipe handles for this call and the flags are
        // plain values; the return value is intentionally ignored as before.
        unsafe { SetHandleInformation(reader.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) };
        // SAFETY: both handles are live pipe handles for this call and the flags are
        // plain values; the return value is intentionally ignored as before.
        unsafe {
            SetHandleInformation(
                writer.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };
        startup.dwFlags |= STARTF_USESTDHANDLES;
        // SAFETY: `GetStdHandle` has no pointer preconditions and returns the process's
        // standard handle or an invalid/null pseudo-handle.
        startup.hStdInput = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        startup.hStdOutput = writer.as_raw_handle();
        startup.hStdError = writer.as_raw_handle();
        pipe_reader = Some(reader);
        pipe_writer = Some(writer);
    } else {
        // SAFETY: `GetStdHandle` has no pointer preconditions and returns the process's
        // standard handle or an invalid/null pseudo-handle.
        let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        // SAFETY: `GetStdHandle` has no pointer preconditions and returns the process's
        // standard handle or an invalid/null pseudo-handle.
        let output = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        // SAFETY: `GetStdHandle` has no pointer preconditions and returns the process's
        // standard handle or an invalid/null pseudo-handle.
        let error = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        let valid = |handle: HANDLE| !handle.is_null() && handle != INVALID_HANDLE_VALUE;
        if valid(input) && valid(output) && valid(error) {
            for handle in [input, output, error] {
                // SAFETY: `handle` was just checked to be a valid standard handle and
                // the flags are plain values; the return value is intentionally ignored.
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
            }
            startup.dwFlags |= STARTF_USESTDHANDLES;
            startup.hStdInput = input;
            startup.hStdOutput = output;
            startup.hStdError = error;
        }
    }

    let mut command_line: Vec<u16> = quote_command_line(command)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `PROCESS_INFORMATION` is a C struct of handles and ids for which the
    // all-zero bit pattern is valid; `CreateProcessAsUserW` fills it below.
    let mut process_info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `restricted_token` is a live token, `command_line` is a mutable
    // null-terminated wide buffer, `startup` is fully initialized, and
    // `process_info` is a writable out-parameter; a null environment inherits ours.
    let spawned = unsafe {
        CreateProcessAsUserW(
            restricted_token,
            std::ptr::null(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            std::ptr::null(),
            std::ptr::null(),
            &startup,
            &mut process_info,
        )
    };
    // SAFETY: `restricted_token` is owned by this frame and is closed exactly once here.
    unsafe { CloseHandle(restricted_token) };
    if spawned == 0 {
        drop(pipe_writer);
        drop(pipe_reader);
        return Err(SandboxError::Backend(format!(
            "CreateProcessAsUserW failed with error {}",
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }

    // SAFETY: `CreateJobObjectW` has no pointer preconditions; null name and
    // attributes request an unnamed job owned by this frame.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    let mut in_job = false;
    if !job.is_null() {
        // SAFETY: `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is a C struct of integers for
        // which the all-zero bit pattern is valid; the limit flag is then set.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `job` is a live job handle, `limits` is a valid initialized struct,
        // and the size matches the information class.
        if unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } != 0
        {
            // SAFETY: `job` is live and `process_info.hProcess` is the live process
            // handle returned by `CreateProcessAsUserW`.
            if unsafe { AssignProcessToJobObject(job, process_info.hProcess) } != 0 {
                in_job = true;
            } else {
                tracing::warn!(
                    "could not assign the sandboxed process to its job object (error {}); \
                     descendants are not guaranteed to be killed with the helper",
                    // SAFETY: `GetLastError` has no preconditions and reads the error
                    // set by the failed call immediately above.
                    unsafe { GetLastError() }
                );
            }
        }
    }
    // SAFETY: `process_info.hThread` is the live primary-thread handle returned by
    // `CreateProcessAsUserW` and is owned by this frame.
    unsafe { ResumeThread(process_info.hThread) };
    // SAFETY: `process_info.hThread` is owned by this frame and is closed exactly once
    // here, after the thread has been resumed.
    unsafe { CloseHandle(process_info.hThread) };

    // The child owns its inherited copy of the write end; closing ours lets the
    // reader observe end-of-file when the child exits.
    drop(pipe_writer);
    let reader = pipe_reader.map(|mut reader| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buffer = Vec::new();
            if let Err(error) = reader.read_to_end(&mut buffer) {
                tracing::warn!("could not read the sandboxed stdout: {error}");
            }
            buffer
        })
    });

    // SAFETY: `process_info.hProcess` is the live process handle returned by
    // `CreateProcessAsUserW`; `INFINITE` is a plain timeout value.
    unsafe { WaitForSingleObject(process_info.hProcess, INFINITE) };
    let mut exit_code: u32 = 0;
    // SAFETY: `process_info.hProcess` is live and `exit_code` is a writable
    // out-parameter.
    unsafe { GetExitCodeProcess(process_info.hProcess, &mut exit_code) };
    // SAFETY: `process_info.hProcess` is owned by this frame and is closed exactly once
    // here, after it has been waited on.
    unsafe { CloseHandle(process_info.hProcess) };
    if in_job {
        // SAFETY: `job` is the live job handle created above and is closed exactly once
        // here; `in_job` is only set after it was assigned successfully.
        unsafe { CloseHandle(job) };
    }
    let stdout = match reader {
        Some(handle) => match handle.join() {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => String::new(),
        },
        None => String::new(),
    };
    Ok(RunOutcome {
        exit_code: exit_code as i32,
        stdout,
    })
}

pub fn ensure_root_writable(sid: &str, root: &Path) -> Result<(), SandboxError> {
    // SAFETY: `sid` is a valid SID string; the returned pointer is an owned SID that
    // this frame frees exactly once below.
    let sid_pointer = unsafe { sid_to_pointer(sid)? };
    // SAFETY: `sid_pointer` is a valid SID that stays alive until after the call, and
    // `ensure_ace` only reads it while modifying the root's DACL.
    let result = unsafe { ensure_ace(sid_pointer, root) };
    // SAFETY: `sid_pointer` was allocated by `ConvertStringSidToSidW`, is owned by this
    // frame, and is freed exactly once here.
    unsafe { LocalFree(sid_pointer as *mut c_void) };
    result
}

pub fn revoke_root_writable(sid: &str, root: &Path) -> Result<(), SandboxError> {
    if !root.exists() {
        return Ok(());
    }
    // SAFETY: `sid` is a valid SID string; the returned pointer is an owned SID that
    // this frame frees exactly once below.
    let sid_pointer = unsafe { sid_to_pointer(sid)? };
    // SAFETY: `sid_pointer` is a valid SID that stays alive until after the call, and
    // `remove_aces` only reads it while rewriting the root's DACL.
    let result = unsafe { remove_aces(sid_pointer, root) };
    // SAFETY: `sid_pointer` was allocated by `ConvertStringSidToSidW`, is owned by this
    // frame, and is freed exactly once here.
    unsafe { LocalFree(sid_pointer as *mut c_void) };
    result
}

/// # Safety
///
/// The returned pointer is an owned SID that the caller must release with `LocalFree`.
unsafe fn sid_to_pointer(sid: &str) -> Result<*mut c_void, SandboxError> {
    let wide: Vec<u16> = sid.encode_utf16().chain(std::iter::once(0)).collect();
    let mut pointer: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is a null-terminated wide SID string alive for the call, and
    // `pointer` is a writable out-parameter that receives an owned SID.
    if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut pointer) } == 0 {
        return Err(SandboxError::Backend(format!(
            "cannot turn `{sid}` into a SID (error {})",
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }
    Ok(pointer)
}

/// # Safety
///
/// `sid` must point to a valid SID that stays alive for the call.
unsafe fn ensure_ace(sid: *const c_void, root: &Path) -> Result<(), SandboxError> {
    let wide: Vec<u16> = root
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is a null-terminated wide path alive for the call; `dacl` and
    // `descriptor` are writable out-parameters that receive an allocated DACL and its
    // owning security descriptor.
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(SandboxError::Backend(format!(
            "GetNamedSecurityInfoW failed for `{}` with error {status}",
            root.display()
        )));
    }

    // SAFETY: `ACL_SIZE_INFORMATION` is a C struct of integers for which the all-zero
    // bit pattern is valid; `GetAclInformation` fills it below.
    let mut size_info: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `dacl` is the live ACL returned above; `size_info` is a writable
    // out-parameter of exactly the size passed; `AclSizeInformation` selects its layout.
    if unsafe {
        GetAclInformation(
            dacl,
            &mut size_info as *mut _ as *mut c_void,
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    } == 0
    {
        // SAFETY: `descriptor` was allocated by `GetNamedSecurityInfoW` and is freed
        // exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend(format!(
            "GetAclInformation failed for `{}` with error {}",
            root.display(),
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }

    for index in 0..size_info.AceCount {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: `dacl` is live and `ace` is a writable out-parameter; `index` is
        // bounded by the ACL's own `AceCount`.
        if unsafe { GetAce(dacl, index as u32, &mut ace) } == 0 {
            continue;
        }
        let header = ace as *const u8;
        // SAFETY: `GetAce` returned a valid ACE pointer whose header starts with the
        // ACE type byte.
        let ace_type = unsafe { *header };
        if ace_type == 0 {
            // SAFETY: the ACE header is valid and the SID of an access-allowed ACE
            // starts at byte offset 8, still inside the ACE.
            let ace_sid = unsafe { header.add(8) } as *const c_void;
            // SAFETY: `ace_sid` points into the valid ACE and `sid` is the caller's
            // valid SID; `EqualSid` only compares them.
            if unsafe {
                windows_sys::Win32::Security::EqualSid(ace_sid as *mut c_void, sid as *mut c_void)
            } != 0
            {
                // SAFETY: `descriptor` was allocated above and is freed exactly once here.
                unsafe { LocalFree(descriptor) };
                return Ok(());
            }
        }
    }

    // SAFETY: `sid` is a valid SID per the caller contract; `GetLengthSid` only reads it.
    let sid_length = unsafe { GetLengthSid(sid as *mut c_void) } as usize;
    let ace_size = 8 + sid_length;
    let new_size = size_info.AclBytesInUse as usize + ace_size + 4;
    // SAFETY: `LocalAlloc` has no pointer preconditions; `LPTR` zeroes the allocation
    // and the result is checked for null below.
    let new_dacl = unsafe { LocalAlloc(LPTR, new_size) } as *mut ACL;
    if new_dacl.is_null() {
        // SAFETY: `descriptor` was allocated above and is freed exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend(
            "LocalAlloc failed for a new DACL".into(),
        ));
    }
    // SAFETY: the source DACL has `AclBytesInUse` initialized bytes, the destination was
    // allocated with at least that many bytes, and the two allocations do not overlap.
    unsafe {
        std::ptr::copy_nonoverlapping(
            dacl as *const u8,
            new_dacl as *mut u8,
            size_info.AclBytesInUse as usize,
        )
    };
    // SAFETY: `new_dacl` is a live allocation large enough for the ACL header fields.
    unsafe { (*new_dacl).AclSize = new_size as u16 };

    let mut ace_bytes = vec![0u8; ace_size];
    ace_bytes[0] = 0;
    ace_bytes[1] = INHERIT_BOTH;
    ace_bytes[2..4].copy_from_slice(&(ace_size as u16).to_le_bytes());
    ace_bytes[4..8].copy_from_slice(&CAPABILITY_WRITE_MASK.to_le_bytes());
    // SAFETY: `ace_bytes` has `ace_size == 8 + sid_length` bytes, so offset 8 still
    // leaves `sid_length` writable bytes.
    let ace_sid_destination = unsafe { ace_bytes.as_mut_ptr().add(8) };
    // SAFETY: `sid` is valid for `sid_length` read-only bytes and
    // `ace_sid_destination` points to `sid_length` writable bytes in `ace_bytes`; the
    // two allocations do not overlap.
    unsafe { std::ptr::copy_nonoverlapping(sid as *const u8, ace_sid_destination, sid_length) };
    // SAFETY: `new_dacl` is a live ACL with room for the new ACE, `ace_bytes` holds
    // `ace_size` initialized bytes describing it, and `u32::MAX` appends it.
    if unsafe {
        AddAce(
            new_dacl,
            ACL_REVISION as u32,
            u32::MAX,
            ace_bytes.as_ptr() as *const c_void,
            ace_size as u32,
        )
    } == 0
    {
        // SAFETY: `new_dacl` was allocated above and is freed exactly once here.
        unsafe { LocalFree(new_dacl as *mut c_void) };
        // SAFETY: `descriptor` was allocated above and is freed exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend(format!(
            "AddAce failed for `{}` with error {}",
            root.display(),
            // SAFETY: `GetLastError` has no preconditions and reads the error set by
            // the failed call immediately above.
            unsafe { GetLastError() }
        )));
    }

    // SAFETY: `wide` is a null-terminated wide path, `new_dacl` is a valid ACL owned by
    // this frame, and the remaining arguments are documented null values; both
    // allocations are freed exactly once below.
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr() as *mut u16,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: `new_dacl` was allocated above and is freed exactly once here.
    unsafe { LocalFree(new_dacl as *mut c_void) };
    // SAFETY: `descriptor` was allocated above and is freed exactly once here.
    unsafe { LocalFree(descriptor) };
    if applied != 0 {
        return Err(SandboxError::Backend(format!(
            "SetNamedSecurityInfoW failed for `{}` with error {applied}",
            root.display()
        )));
    }
    Ok(())
}

/// # Safety
///
/// `sid` must point to a valid SID that stays alive for the call.
unsafe fn remove_aces(sid: *const c_void, root: &Path) -> Result<(), SandboxError> {
    let wide: Vec<u16> = root
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is a null-terminated wide path alive for the call; `dacl` and
    // `descriptor` are writable out-parameters that receive an allocated DACL and its
    // owning security descriptor.
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(SandboxError::Backend(format!(
            "GetNamedSecurityInfoW failed for `{}` with error {status}",
            root.display()
        )));
    }
    // SAFETY: `ACL_SIZE_INFORMATION` is a C struct of integers for which the all-zero
    // bit pattern is valid; `GetAclInformation` fills it below.
    let mut size_info: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `dacl` is the live ACL returned above; `size_info` is a writable
    // out-parameter of exactly the size passed; `AclSizeInformation` selects its layout.
    if unsafe {
        GetAclInformation(
            dacl,
            &mut size_info as *mut _ as *mut c_void,
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    } == 0
    {
        // SAFETY: `descriptor` was allocated by `GetNamedSecurityInfoW` and is freed
        // exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend(
            "GetAclInformation failed while revoking".into(),
        ));
    }

    let buffer_size = (size_info.AclBytesInUse + 8) as u32;
    // SAFETY: `LocalAlloc` has no pointer preconditions; `LPTR` zeroes the allocation
    // and the result is checked for null below.
    let new_dacl = unsafe { LocalAlloc(LPTR, buffer_size as usize) } as *mut ACL;
    if new_dacl.is_null() {
        // SAFETY: `descriptor` was allocated above and is freed exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend(
            "LocalAlloc failed while revoking".into(),
        ));
    }
    // SAFETY: `new_dacl` is a live allocation of `buffer_size` bytes; `InitializeAcl`
    // initializes it as an ACL of that size and revision.
    if unsafe {
        windows_sys::Win32::Security::InitializeAcl(new_dacl, buffer_size, ACL_REVISION as u32)
    } == 0
    {
        // SAFETY: `new_dacl` was allocated above and is freed exactly once here.
        unsafe { LocalFree(new_dacl as *mut c_void) };
        // SAFETY: `descriptor` was allocated above and is freed exactly once here.
        unsafe { LocalFree(descriptor) };
        return Err(SandboxError::Backend("InitializeAcl failed".into()));
    }
    for index in 0..size_info.AceCount {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: `dacl` is live and `ace` is a writable out-parameter; `index` is
        // bounded by the ACL's own `AceCount`.
        if unsafe { GetAce(dacl, index as u32, &mut ace) } == 0 {
            continue;
        }
        let header = ace as *const u8;
        // SAFETY: `GetAce` returned a valid ACE pointer whose 4-byte header is
        // initialized; reading it as a slice keeps the later byte indexing safe.
        let header_bytes = unsafe { std::slice::from_raw_parts(header, 4) };
        let ace_type = header_bytes[0];
        let ace_size = u32::from(u16::from_le_bytes([header_bytes[2], header_bytes[3]]));
        let mut keep = true;
        if matches!(ace_type, 0 | 1) {
            // SAFETY: the ACE header is valid and the SID of an access-allowed or
            // access-denied ACE starts at byte offset 8, still inside the ACE.
            let ace_sid = unsafe { header.add(8) } as *const c_void;
            // SAFETY: `ace_sid` points into the valid ACE and `sid` is the caller's
            // valid SID; `EqualSid` only compares them.
            if unsafe {
                windows_sys::Win32::Security::EqualSid(ace_sid as *mut c_void, sid as *mut c_void)
            } != 0
            {
                keep = false;
            }
        }
        // SAFETY: `new_dacl` is the live ACL initialized above, `ace` is a valid ACE
        // from `dacl`, and `ace_size` is that ACE's own size; `u32::MAX` appends it.
        if keep
            && unsafe {
                AddAce(
                    new_dacl as *mut ACL,
                    ACL_REVISION as u32,
                    u32::MAX,
                    ace,
                    ace_size,
                )
            } == 0
        {
            // SAFETY: `new_dacl` was allocated above and is freed exactly once here.
            unsafe { LocalFree(new_dacl as *mut c_void) };
            // SAFETY: `descriptor` was allocated above and is freed exactly once here.
            unsafe { LocalFree(descriptor) };
            return Err(SandboxError::Backend("AddAce failed while revoking".into()));
        }
    }
    // SAFETY: `wide` is a null-terminated wide path, `new_dacl` is a valid ACL owned by
    // this frame, and the remaining arguments are documented null values; both
    // allocations are freed exactly once below.
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr() as *mut u16,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl as *mut ACL,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: `new_dacl` was allocated above and is freed exactly once here.
    unsafe { LocalFree(new_dacl as *mut c_void) };
    // SAFETY: `descriptor` was allocated above and is freed exactly once here.
    unsafe { LocalFree(descriptor) };
    if applied != 0 {
        return Err(SandboxError::Backend(format!(
            "SetNamedSecurityInfoW failed while revoking `{}` with error {applied}",
            root.display()
        )));
    }
    Ok(())
}

pub fn quote_windows_arg(argument: &str) -> String {
    if !argument.is_empty()
        && !argument
            .chars()
            .any(|ch| matches!(ch, ' ' | '\t' | '\n' | '\x0b' | '"'))
    {
        return argument.to_string();
    }
    let mut result = String::from("\"");
    let mut backslashes = 0usize;
    for ch in argument.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                continue;
            }
            '"' => {
                result.push_str(&"\\".repeat(backslashes * 2 + 1));
                result.push('"');
            }
            other => {
                result.push_str(&"\\".repeat(backslashes));
                result.push(other);
            }
        }
        backslashes = 0;
    }
    result.push_str(&"\\".repeat(backslashes * 2));
    result.push('"');
    result
}

fn quote_command_line(command: &[String]) -> String {
    command
        .iter()
        .map(|argument| quote_windows_arg(argument))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn root_key(root: &Path) -> String {
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let text = canonical.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.to_lowercase()
}

fn random_sid_string() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let (first, second, third, fourth) = (
        rng.gen::<u32>(),
        rng.gen::<u32>(),
        rng.gen::<u32>(),
        rng.gen::<u32>(),
    );
    format!("S-1-5-21-{first}-{second}-{third}-{fourth}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_matches_msvc_rules() {
        assert_eq!(quote_windows_arg("plain"), "plain");
        assert_eq!(quote_windows_arg("has space"), "\"has space\"");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_windows_arg("trailing\\"), "trailing\\");
        assert_eq!(quote_windows_arg("path with\\"), "\"path with\\\\\"");
    }

    #[test]
    fn root_keys_are_lowercase_and_stripped() {
        let key = root_key(Path::new("C:\\Windows"));
        assert!(!key.starts_with(r"\\?\"));
        assert_eq!(key, key.to_lowercase());
    }

    #[test]
    fn random_sids_are_distinct_and_well_formed() {
        let first = random_sid_string();
        let second = random_sid_string();
        assert_ne!(first, second);
        assert!(first.starts_with("S-1-5-21-"));
        assert_eq!(first.split('-').count(), 8);
    }

    #[test]
    fn an_executable_inside_a_writable_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let program = root.join("tool.exe");
        std::fs::write(&program, b"MZ").unwrap();
        assert!(ensure_trusted_executable(&program, &[root.clone()]).is_err());
        assert!(ensure_trusted_executable(&program, &[]).is_ok());
    }

    #[test]
    fn the_executable_is_resolved_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("phoenix-test-tool.exe");
        std::fs::write(&program, b"MZ").unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut entries: Vec<std::path::PathBuf> = std::env::split_paths(&path).collect();
        entries.push(dir.path().to_path_buf());
        let with_program = std::env::join_paths(entries).unwrap();
        let resolved =
            resolve_executable_with_path("phoenix-test-tool", Some(with_program.as_os_str()))
                .unwrap();
        assert_eq!(
            std::fs::canonicalize(resolved).unwrap(),
            std::fs::canonicalize(&program).unwrap()
        );
        assert!(resolve_executable_with_path(
            "phoenix-test-tool-that-does-not-exist",
            Some(path.as_os_str())
        )
        .is_err());
    }

    #[test]
    fn the_elevation_probe_agrees_with_the_reported_status() {
        let elevated = is_elevated();
        let status = elevated_status();
        assert_eq!(status.available, elevated);
        assert_eq!(status.reason.is_none(), elevated);
        assert!(!status.capabilities.is_empty());
    }

    #[test]
    fn root_grants_round_trip_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let sid = random_sid_string();
        ensure_root_writable(&sid, dir.path()).expect("grant the capability ACE");
        ensure_root_writable(&sid, dir.path()).expect("granting an existing ACE is a no-op");
        revoke_root_writable(&sid, dir.path()).expect("revoke the capability ACE");
        revoke_root_writable(&sid, dir.path()).expect("revoking an absent ACE is a no-op");
    }

    #[test]
    fn an_invalid_sid_is_rejected_before_the_dacl_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let error = ensure_root_writable("not-a-sid", dir.path()).expect_err("invalid SID");
        assert!(
            error
                .to_string()
                .contains("cannot turn `not-a-sid` into a SID"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn granting_on_a_missing_root_reports_the_security_query_error() {
        // A real SID converts, then the DACL query fails on the missing path and the
        // allocated SID must still be released; no elevation is involved.
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("removed");
        let error = ensure_root_writable(&random_sid_string(), &missing)
            .expect_err("a missing root has no DACL to extend");
        assert!(
            error.to_string().contains("GetNamedSecurityInfoW failed"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn revoking_a_root_that_no_longer_exists_is_a_noop() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("removed");
        revoke_root_writable("not-a-sid", &missing).expect("a missing root is a no-op");
    }

    #[test]
    fn sandboxed_runs_refuse_policies_that_cannot_be_enforced() {
        let full = SandboxPolicy::unrestricted();
        let error = run_sandboxed_with_policy(&full, &["cmd.exe".to_string()], false)
            .err()
            .expect("full access is not a sandbox");
        assert!(matches!(error, SandboxError::Unenforceable(_)));

        let mut deny = SandboxPolicy::read_only();
        deny.deny_read.push(std::path::PathBuf::from("C:\\Windows"));
        let error = run_sandboxed_with_policy(&deny, &["cmd.exe".to_string()], false)
            .err()
            .expect("deny-read needs the elevated backend");
        assert!(matches!(error, SandboxError::Unenforceable(_)));
        assert!(
            error.to_string().contains("deny-read"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn the_helper_rejects_an_empty_command_before_reading_the_policy() {
        let error = run_sandboxed(&[]).expect_err("empty command");
        assert!(
            error.to_string().contains("needs a command"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn resolution_reports_a_missing_path_and_a_missing_program() {
        let error = resolve_executable_with_path("phoenix-missing-tool", None)
            .expect_err("PATH is required");
        assert!(
            error.to_string().contains("PATH is not set"),
            "unexpected error: {error}"
        );

        let dir = tempfile::tempdir().unwrap();
        let error =
            resolve_executable_with_path("phoenix-missing-tool", Some(dir.path().as_os_str()))
                .expect_err("the program does not exist");
        assert!(
            error.to_string().contains("cannot resolve"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn the_self_test_runs_a_real_command_in_a_restricted_token() {
        let dir = tempfile::tempdir().unwrap();
        let previous = std::env::var_os("PHOENIX_HOME");
        std::env::set_var("PHOENIX_HOME", dir.path());
        let result = selftest();
        match previous {
            Some(value) => std::env::set_var("PHOENIX_HOME", value),
            None => std::env::remove_var("PHOENIX_HOME"),
        }
        let message = result.expect("the restricted-token self-test must run cmd.exe");
        assert!(
            message.contains("self-test passed"),
            "unexpected message: {message}"
        );
    }
}
