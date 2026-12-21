use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, WAIT_FAILED,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    AclSizeInformation, AddAce, CreateRestrictedToken, GetAclInformation, GetLengthSid,
    InitializeAcl, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION,
    DISABLE_MAX_PRIVILEGE, LUA_TOKEN, SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_QUERY, WRITE_RESTRICTED,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, ResumeThread,
    WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, INFINITE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

use crate::policy::{SandboxPolicy, SandboxScope};
use crate::{SandboxError, SANDBOX_HELPER_ENV, SANDBOX_POLICY_ENV};

const CAPABILITY_WRITE_MASK: u32 = 0x120116 | 0x0001_0000 | 0x0000_0040;
const INHERIT_BOTH: u8 = 0x01 | 0x02;
/// `ACE_HEADER` is `AceType: u8`, `AceFlags: u8`, `AceSize: u16`.
const ACE_HEADER_SIZE: usize = 4;
/// The SID of an access-allowed or access-denied ACE starts after the 4-byte
/// header and the 4-byte access mask.
const ACE_SID_OFFSET: usize = 8;

/// The Win32 error code of the last failed call, read through std's safe
/// `last_os_error` wrapper instead of the raw `GetLastError` API.
fn last_error() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .map_or(0, i32::unsigned_abs)
}

/// The current process's pseudo-handle, valid for the lifetime of the process.
fn current_process() -> HANDLE {
    // SAFETY: `GetCurrentProcess` takes no arguments and returns a pseudo-handle
    // that is valid for this process and never needs to be closed.
    unsafe { GetCurrentProcess() }
}

/// Adopts a Win32 handle that the caller owns into an `OwnedHandle`.
///
/// The caller must transfer a live handle that no other owner closes; the
/// returned value closes it exactly once when dropped.
fn adopt_owned_handle(handle: HANDLE) -> OwnedHandle {
    // SAFETY: Every caller passes a handle returned under the Win32 create rule
    // and transfers its single ownership here; `OwnedHandle` closes it once.
    unsafe { OwnedHandle::from_raw_handle(handle) }
}

/// Opens the current process's token with `access`, returning the Win32 error on
/// failure.
fn current_process_token(access: u32) -> Result<OwnedHandle, u32> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `current_process` is the live process pseudo-handle; `token` is a
    // writable out-parameter that receives an owned token handle adopted below.
    if unsafe { OpenProcessToken(current_process(), access, &mut token) } == 0 {
        return Err(last_error());
    }
    Ok(adopt_owned_handle(token))
}

/// An allocation made by a Win32 API with `LocalAlloc` and released with
/// `LocalFree` when this value is dropped.
struct LocalAllocation(*mut c_void);

impl LocalAllocation {
    fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is a non-null block allocated by a Win32 API with
            // `LocalAlloc`; this owner releases it exactly once.
            unsafe { LocalFree(self.0) };
        }
    }
}

/// An owned SID allocated by `ConvertStringSidToSidW`.
struct OwnedSid(LocalAllocation);

impl OwnedSid {
    /// Converts a string-format SID (`S-1-...`) into an owned SID.
    fn from_string(sid: &str) -> Result<Self, SandboxError> {
        let wide: Vec<u16> = sid.encode_utf16().chain(std::iter::once(0)).collect();
        let mut pointer: *mut c_void = std::ptr::null_mut();
        // SAFETY: `wide` is a null-terminated wide SID string alive for the call,
        // and `pointer` is a writable out-parameter. On success the API returns a
        // `LocalAlloc` SID that `LocalAllocation` releases exactly once.
        if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut pointer) } == 0 {
            return Err(SandboxError::Backend(format!(
                "cannot turn `{sid}` into a SID (error {})",
                last_error()
            )));
        }
        Ok(Self(LocalAllocation(pointer)))
    }

    fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// The initialized bytes of the SID.
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `self.0` is a valid SID returned by `ConvertStringSidToSidW`;
        // `GetLengthSid` only reads it, and the length it reports describes the
        // initialized bytes of that same allocation.
        unsafe {
            let length = GetLengthSid(self.0.as_ptr()) as usize;
            std::slice::from_raw_parts(self.0.as_ptr().cast::<u8>(), length)
        }
    }
}

/// One ACE inside an ACL byte buffer.
struct Ace<'a> {
    bytes: &'a [u8],
}

impl<'a> Ace<'a> {
    fn ace_type(&self) -> u8 {
        self.bytes[0]
    }

    fn len(&self) -> u32 {
        self.bytes.len() as u32
    }

    /// The SID of an access-allowed or access-denied ACE.
    fn sid(&self) -> Option<&'a [u8]> {
        if matches!(self.ace_type(), 0 | 1) {
            self.bytes.get(ACE_SID_OFFSET..)
        } else {
            None
        }
    }
}

/// Iterates the ACEs of an ACL, skipping the 8-byte ACL header.
struct AclAces<'a> {
    remaining: &'a [u8],
}

impl<'a> AclAces<'a> {
    fn new(acl: &'a [u8]) -> Self {
        Self {
            remaining: acl.get(size_of::<ACL>()..).unwrap_or_default(),
        }
    }
}

impl<'a> Iterator for AclAces<'a> {
    type Item = Ace<'a>;

    fn next(&mut self) -> Option<Ace<'a>> {
        let header = self.remaining.get(..ACE_HEADER_SIZE)?;
        let ace_size = usize::from(u16::from_le_bytes([header[2], header[3]]));
        if ace_size < ACE_SID_OFFSET || ace_size > self.remaining.len() {
            self.remaining = &[];
            return None;
        }
        let (ace, rest) = self.remaining.split_at(ace_size);
        self.remaining = rest;
        Some(Ace { bytes: ace })
    }
}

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

    let Ok(token) = current_process_token(TOKEN_QUERY) else {
        return false;
    };
    let mut elevation = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `token` owns a live process token; `elevation` and `size` are live stack
    // locals, and `size` is the exact byte length of the out-buffer passed with them.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut elevation as *mut u32).cast(),
            size,
            &mut size,
        )
    } != 0;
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

#[derive(Debug)]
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

    spawn_restricted(
        command,
        &restricting_sids,
        capture_stdout,
        &policy.writable_roots,
    )
}

fn spawn_restricted(
    command: &[String],
    restricting_sids: &[String],
    capture_stdout: bool,
    writable_roots: &[std::path::PathBuf],
) -> Result<RunOutcome, SandboxError> {
    if let Some(program) = command.first() {
        let resolved = resolve_executable(program)?;
        ensure_trusted_executable(&resolved, writable_roots)?;
    }
    let mut sids: Vec<OwnedSid> = Vec::new();
    for value in restricting_sids {
        sids.push(OwnedSid::from_string(value)?);
    }
    spawn_restricted_inner(command, &sids, capture_stdout)
}

/// Marks an already-valid handle inheritable by a child process.
///
/// `SetHandleInformation` only validates the handle value, so an invalid handle
/// is a reported error, never memory unsafety; the caller checks handle validity
/// where it matters.
fn make_inheritable(handle: HANDLE) {
    // SAFETY: `handle` is a live standard-stream or pipe handle supplied by the caller
    // and the flags are plain values; the return value is intentionally ignored as before.
    unsafe {
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    }
}

/// Decides the sandboxed child's exit code from the results of resuming,
/// waiting for and reaping it.
///
/// `resume` carries `ResumeThread`'s previous suspend count or its error, and
/// `wait` and `exit_code` run only after a successful resume, so a failed
/// resume can never reach the infinite wait. Every failure becomes an explicit
/// backend error instead of a hang or a fabricated exit code.
fn sandbox_exit_outcome(
    resume: Result<u32, u32>,
    wait: impl FnOnce() -> Result<(), u32>,
    exit_code: impl FnOnce() -> Result<u32, u32>,
) -> Result<u32, SandboxError> {
    let _previous_suspend_count = resume.map_err(|error| {
        SandboxError::Backend(format!("ResumeThread failed with error {error}"))
    })?;
    wait().map_err(|error| {
        SandboxError::Backend(format!("WaitForSingleObject failed with error {error}"))
    })?;
    exit_code().map_err(|error| {
        SandboxError::Backend(format!("GetExitCodeProcess failed with error {error}"))
    })
}

fn spawn_restricted_inner(
    command: &[String],
    sids: &[OwnedSid],
    capture_stdout: bool,
) -> Result<RunOutcome, SandboxError> {
    let current_token = current_process_token(TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY)
        .map_err(|error| {
            SandboxError::Backend(format!("OpenProcessToken failed with error {error}"))
        })?;
    let mut entries: Vec<SID_AND_ATTRIBUTES> = sids
        .iter()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.as_ptr(),
            Attributes: 0,
        })
        .collect();
    let mut restricted_token: HANDLE = std::ptr::null_mut();
    // SAFETY: `current_token` owns a live token, every SID in `entries` is valid for
    // the call, and `restricted_token` is a writable out-parameter.
    let created = unsafe {
        CreateRestrictedToken(
            current_token.as_raw_handle(),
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
    if created == 0 {
        return Err(SandboxError::Backend(format!(
            "CreateRestrictedToken failed with error {}",
            last_error()
        )));
    }
    let restricted_token = adopt_owned_handle(restricted_token);

    let mut startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..STARTUPINFOW::default()
    };
    let mut pipe_reader: Option<std::io::PipeReader> = None;
    let mut pipe_writer: Option<std::io::PipeWriter> = None;
    if capture_stdout {
        let (reader, writer) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(error) => {
                // `restricted_token` is released by its `OwnedHandle` on return.
                return Err(SandboxError::Backend(format!(
                    "cannot create the stdout pipe: {error}"
                )));
            }
        };
        // The read end stays in this process. `std::io::pipe` creates both handles
        // non-inheritable (`CreatePipe` without a security descriptor), so only the
        // write end is marked inheritable for the child's stdout.
        make_inheritable(writer.as_raw_handle());
        startup.dwFlags |= STARTF_USESTDHANDLES;
        startup.hStdInput = std::io::stdin().as_raw_handle();
        startup.hStdOutput = writer.as_raw_handle();
        startup.hStdError = writer.as_raw_handle();
        pipe_reader = Some(reader);
        pipe_writer = Some(writer);
    } else {
        let input = std::io::stdin().as_raw_handle();
        let output = std::io::stdout().as_raw_handle();
        let error = std::io::stderr().as_raw_handle();
        let valid = |handle: HANDLE| !handle.is_null() && handle != INVALID_HANDLE_VALUE;
        if valid(input) && valid(output) && valid(error) {
            for handle in [input, output, error] {
                make_inheritable(handle);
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
    let mut process_info = PROCESS_INFORMATION::default();
    // SAFETY: `restricted_token` owns a live token, `command_line` is a mutable
    // null-terminated wide buffer, `startup` is fully initialized, and
    // `process_info` is a writable out-parameter; a null environment inherits ours.
    let spawned = unsafe {
        CreateProcessAsUserW(
            restricted_token.as_raw_handle(),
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
    drop(restricted_token);
    if spawned == 0 {
        drop(pipe_writer);
        drop(pipe_reader);
        return Err(SandboxError::Backend(format!(
            "CreateProcessAsUserW failed with error {}",
            last_error()
        )));
    }
    let process = adopt_owned_handle(process_info.hProcess);
    let thread = adopt_owned_handle(process_info.hThread);

    // SAFETY: `CreateJobObjectW` has no pointer preconditions; null name and
    // attributes request an unnamed job.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    let job = if job.is_null() {
        None
    } else {
        // The job handle stays owned here even when the process below cannot be
        // assigned to it, so it is released exactly once on every path.
        Some(adopt_owned_handle(job))
    };
    if let Some(job) = &job {
        let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..JOBOBJECT_BASIC_LIMIT_INFORMATION::default()
            },
            ..JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default()
        };
        // SAFETY: `job` owns a live job handle, `limits` is a valid initialized
        // struct, and the size matches the information class.
        if unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } != 0
        {
            // SAFETY: `job` is live and `process` owns the live process handle
            // returned by `CreateProcessAsUserW`.
            if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) }
                == 0
            {
                tracing::warn!(
                    "could not assign the sandboxed process to its job object (error {}); \
                     descendants are not guaranteed to be killed with the helper",
                    last_error()
                );
            }
        }
    }
    // SAFETY: `thread` owns the live primary-thread handle returned by
    // `CreateProcessAsUserW`.
    let resumed = unsafe { ResumeThread(thread.as_raw_handle()) };
    // `ResumeThread` returns the thread's previous suspend count, or `u32::MAX`
    // on failure; read the error before any other Win32 call overwrites it.
    let resume = if resumed == u32::MAX {
        Err(last_error())
    } else {
        Ok(resumed)
    };
    drop(thread);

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

    let exit_code = sandbox_exit_outcome(
        resume,
        || {
            // SAFETY: `process` owns the live process handle returned by
            // `CreateProcessAsUserW`; `INFINITE` is a plain timeout value.
            let waited = unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
            if waited == WAIT_FAILED {
                Err(last_error())
            } else {
                Ok(())
            }
        },
        || {
            let mut exit_code: u32 = 0;
            // SAFETY: `process` owns a live process handle and `exit_code` is a
            // writable out-parameter.
            let queried = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut exit_code) };
            if queried == 0 {
                Err(last_error())
            } else {
                Ok(exit_code)
            }
        },
    )?;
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
    ensure_ace(&OwnedSid::from_string(sid)?, root)
}

pub fn revoke_root_writable(sid: &str, root: &Path) -> Result<(), SandboxError> {
    if !root.exists() {
        return Ok(());
    }
    remove_aces(&OwnedSid::from_string(sid)?, root)
}

/// A DACL read from a file, together with the security descriptor that owns it
/// and the file path used to open and rewrite it.
struct Dacl {
    wide_path: Vec<u16>,
    /// Frees the security descriptor that owns `acl`.
    _descriptor: LocalAllocation,
    acl: *mut ACL,
    size: ACL_SIZE_INFORMATION,
}

impl Dacl {
    fn open(root: &Path) -> Result<Self, SandboxError> {
        let wide_path: Vec<u16> = root
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut acl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = LocalAllocation(std::ptr::null_mut());
        // SAFETY: `wide_path` is a null-terminated wide path alive for the call;
        // `acl` is a writable out-parameter, and `descriptor` receives the owning
        // security descriptor, which `LocalAllocation` releases exactly once.
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut acl,
                std::ptr::null_mut(),
                &mut descriptor.0,
            )
        };
        if status != 0 {
            return Err(SandboxError::Backend(format!(
                "GetNamedSecurityInfoW failed for `{}` with error {status}",
                root.display()
            )));
        }
        if acl.is_null() {
            return Err(SandboxError::Backend(format!(
                "`{}` has no DACL to edit",
                root.display()
            )));
        }
        let mut size = ACL_SIZE_INFORMATION::default();
        // SAFETY: `acl` is the live ACL returned above; `size` is a writable
        // out-parameter of exactly the size passed, and `AclSizeInformation`
        // selects its layout.
        if unsafe {
            GetAclInformation(
                acl,
                (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
                size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        } == 0
        {
            return Err(SandboxError::Backend(format!(
                "GetAclInformation failed for `{}` with error {}",
                root.display(),
                last_error()
            )));
        }
        Ok(Self {
            wide_path,
            _descriptor: descriptor,
            acl,
            size,
        })
    }

    /// The ACL's initialized bytes. The borrow keeps the owning descriptor alive.
    fn bytes(&self) -> &[u8] {
        // SAFETY: `self._descriptor` owns the ACL returned by `GetNamedSecurityInfoW`,
        // and `AclBytesInUse` is the initialized length reported by
        // `GetAclInformation`; both stay alive for the returned borrow.
        unsafe {
            std::slice::from_raw_parts(self.acl.cast::<u8>(), self.size.AclBytesInUse as usize)
        }
    }
}

/// Appends one initialized ACE of `ace_len` bytes to an ACL buffer.
///
/// The ACL header must describe at most the buffer's byte length, which the
/// `Dacl` and `InitializeAcl` construction in this module guarantees.
fn append_ace(acl: &mut [u32], ace: &[u8], ace_len: u32) -> Result<(), u32> {
    // SAFETY: `acl` is a live ACL whose declared size fits its allocation, `ace`
    // holds `ace_len` initialized bytes describing the ACE, and `u32::MAX`
    // appends it.
    let appended = unsafe {
        AddAce(
            acl.as_mut_ptr().cast::<ACL>(),
            ACL_REVISION,
            u32::MAX,
            ace.as_ptr().cast(),
            ace_len,
        )
    };
    if appended == 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}

/// Replaces the DACL of `wide_path` with `acl`.
fn apply_dacl(wide_path: &[u16], acl: &[u32]) -> Result<(), u32> {
    // SAFETY: `wide_path` is a null-terminated wide path, `acl` is a live ACL
    // buffer, and the remaining arguments are documented null values.
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide_path.as_ptr().cast_mut(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            acl.as_ptr().cast::<ACL>().cast_mut(),
            std::ptr::null_mut(),
        )
    };
    if applied == 0 {
        Ok(())
    } else {
        Err(applied)
    }
}

fn ensure_ace(sid: &OwnedSid, root: &Path) -> Result<(), SandboxError> {
    let dacl = Dacl::open(root)?;
    let sid_bytes = sid.as_bytes();
    if AclAces::new(dacl.bytes()).any(|ace| ace.ace_type() == 0 && ace.sid() == Some(sid_bytes)) {
        return Ok(());
    }

    let ace_size = ACE_SID_OFFSET + sid_bytes.len();
    let new_size = dacl.size.AclBytesInUse as usize + ace_size + size_of::<ACL>();
    let Ok(new_size_u16) = u16::try_from(new_size) else {
        return Err(SandboxError::Backend(format!(
            "the DACL of `{}` cannot grow by another ACE",
            root.display()
        )));
    };
    let mut new_dacl = vec![0u32; new_size.div_ceil(size_of::<u32>())];
    for (word, chunk) in new_dacl
        .iter_mut()
        .zip(dacl.bytes().chunks_exact(size_of::<u32>()))
    {
        *word = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    // The ACL header is `AclRevision: u8`, `Sbz1: u8`, `AclSize: u16`, ...; widen the
    // copied size to the room reserved for the new ACE.
    new_dacl[0] = (new_dacl[0] & u32::from(u16::MAX)) | (u32::from(new_size_u16) << 16);

    let mut ace_bytes = vec![0u8; ace_size];
    ace_bytes[0] = 0;
    ace_bytes[1] = INHERIT_BOTH;
    ace_bytes[2..4].copy_from_slice(&(ace_size as u16).to_le_bytes());
    ace_bytes[4..8].copy_from_slice(&CAPABILITY_WRITE_MASK.to_le_bytes());
    ace_bytes[ACE_SID_OFFSET..].copy_from_slice(sid_bytes);
    if let Err(error) = append_ace(&mut new_dacl, &ace_bytes, ace_size as u32) {
        return Err(SandboxError::Backend(format!(
            "AddAce failed for `{}` with error {error}",
            root.display()
        )));
    }

    if let Err(error) = apply_dacl(&dacl.wide_path, &new_dacl) {
        return Err(SandboxError::Backend(format!(
            "SetNamedSecurityInfoW failed for `{}` with error {error}",
            root.display()
        )));
    }
    Ok(())
}

fn remove_aces(sid: &OwnedSid, root: &Path) -> Result<(), SandboxError> {
    let dacl = Dacl::open(root)?;
    let sid_bytes = sid.as_bytes();
    let buffer_size = dacl.size.AclBytesInUse + size_of::<ACL>() as u32;
    let mut new_dacl = vec![0u32; (buffer_size as usize).div_ceil(size_of::<u32>())];
    // SAFETY: `new_dacl` is a zeroed word buffer of at least `buffer_size` bytes;
    // `InitializeAcl` initializes its header as an ACL of exactly that size.
    if unsafe {
        InitializeAcl(
            new_dacl.as_mut_ptr().cast::<ACL>(),
            buffer_size,
            ACL_REVISION,
        )
    } == 0
    {
        return Err(SandboxError::Backend("InitializeAcl failed".into()));
    }
    for ace in AclAces::new(dacl.bytes()) {
        if matches!(ace.ace_type(), 0 | 1) && ace.sid() == Some(sid_bytes) {
            continue;
        }
        if let Err(error) = append_ace(&mut new_dacl, ace.bytes, ace.len()) {
            return Err(SandboxError::Backend(format!(
                "AddAce failed while revoking: error {error}"
            )));
        }
    }
    if let Err(error) = apply_dacl(&dacl.wide_path, &new_dacl) {
        return Err(SandboxError::Backend(format!(
            "SetNamedSecurityInfoW failed while revoking `{}` with error {error}",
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
    use rand::RngExt;
    let mut rng = rand::rng();
    let (first, second, third, fourth) = (
        rng.random::<u32>(),
        rng.random::<u32>(),
        rng.random::<u32>(),
        rng.random::<u32>(),
    );
    format!("S-1-5-21-{first}-{second}-{third}-{fourth}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_exit_outcome_reports_a_failed_resume_without_waiting() {
        let mut waited = false;
        let outcome = sandbox_exit_outcome(
            Err(6),
            || {
                waited = true;
                Ok(())
            },
            || Ok(0),
        );
        let error = outcome.expect_err("a failed resume must be an error");
        assert!(
            error.to_string().contains("ResumeThread failed"),
            "unexpected error: {error}"
        );
        assert!(!waited, "a failed resume must not reach the wait");
    }

    #[test]
    fn sandbox_exit_outcome_reports_a_failed_wait_without_querying() {
        let mut queried = false;
        let outcome = sandbox_exit_outcome(
            Ok(1),
            || Err(6),
            || {
                queried = true;
                Ok(0)
            },
        );
        let error = outcome.expect_err("a failed wait must be an error");
        assert!(
            error.to_string().contains("WaitForSingleObject failed"),
            "unexpected error: {error}"
        );
        assert!(!queried, "a failed wait must not query the exit code");
    }

    #[test]
    fn sandbox_exit_outcome_never_reports_a_failed_query_as_zero() {
        let outcome = sandbox_exit_outcome(Ok(1), || Ok(()), || Err(6));
        let error = outcome.expect_err("a failed exit-code query must be an error");
        assert!(
            error.to_string().contains("GetExitCodeProcess failed"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn sandbox_exit_outcome_returns_the_real_exit_code() {
        let outcome = sandbox_exit_outcome(Ok(1), || Ok(()), || Ok(7));
        assert_eq!(outcome.ok(), Some(7));
    }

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
        assert!(ensure_trusted_executable(&program, std::slice::from_ref(&root)).is_err());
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
            matches!(error, SandboxError::Backend(_)),
            "an invalid SID must map to `SandboxError::Backend`: {error:?}"
        );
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
            matches!(error, SandboxError::Backend(_)),
            "a missing root must map to `SandboxError::Backend`: {error:?}"
        );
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
    fn revoking_with_an_invalid_sid_on_an_existing_root_reports_a_backend_error() {
        // The missing-root short-circuit must not hide SID validation: an existing
        // root still converts the SID before the DACL is rewritten.
        let dir = tempfile::tempdir().unwrap();
        let error = revoke_root_writable("not-a-sid", dir.path()).expect_err("invalid SID");
        assert!(
            matches!(error, SandboxError::Backend(_)),
            "an invalid SID must map to `SandboxError::Backend`: {error:?}"
        );
        assert!(
            error
                .to_string()
                .contains("cannot turn `not-a-sid` into a SID"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn spawning_with_an_invalid_restricting_sid_creates_no_process() {
        // `spawn_restricted` converts every restricting SID before it opens a token
        // or calls `CreateProcessAsUserW`; an unparsable SID must return the
        // conversion error instead of running the command.
        let command = vec![
            "cmd.exe".to_string(),
            "/c".to_string(),
            "exit 0".to_string(),
        ];
        let error = spawn_restricted(&command, &["not-a-sid".to_string()], false, &[])
            .expect_err("an invalid restricting SID cannot be enforced");
        assert!(
            matches!(error, SandboxError::Backend(_)),
            "an invalid SID must map to `SandboxError::Backend`: {error:?}"
        );
        assert!(
            error
                .to_string()
                .contains("cannot turn `not-a-sid` into a SID"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn sandboxed_runs_refuse_policies_that_cannot_be_enforced() {
        let full = SandboxPolicy::unrestricted();
        let error = run_sandboxed_with_policy(&full, &["cmd.exe".to_string()], false)
            .expect_err("full access is not a sandbox");
        assert!(matches!(error, SandboxError::Unenforceable(_)));

        let mut deny = SandboxPolicy::read_only();
        deny.deny_read.push(std::path::PathBuf::from("C:\\Windows"));
        let error = run_sandboxed_with_policy(&deny, &["cmd.exe".to_string()], false)
            .expect_err("deny-read needs the elevated backend");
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
