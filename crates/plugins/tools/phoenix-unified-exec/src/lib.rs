//! Managed interactive process sessions, modeled on Codex's unified exec runtime.
//!
//! One [`SessionManager`] owns up to [`MAX_PROCESSES`] long-lived child processes. Commands
//! start either with plain pipes (`tty: false`) or behind a real PTY (`tty: true`); output is
//! pumped into a per-session head/tail buffer that keeps a stable prefix and the newest bytes,
//! and every poll returns only the bytes produced since the previous poll. Yield-time clamping,
//! the 1 MiB capture cap, the omission marker and the 64-process LRU cap follow Codex's
//! `unified_exec` semantics.
//!
//! This crate is transport only: tool policy, allowlists and approvals live in
//! `phoenix-tools`.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use tokio::sync::{mpsc, watch};

pub mod capture;
pub mod process;

use process::ProcessTree;

/// Minimum wait before a session poll reports output.
pub const MIN_YIELD_TIME_MS: u64 = 250;
/// Windows startup is slow enough that Codex floors the first exec wait at 10 s.
pub const WINDOWS_INITIAL_EXEC_YIELD_TIME_FLOOR_MS: u64 = 10_000;
/// Minimum wait for an empty `write_stdin` poll.
pub const MIN_EMPTY_YIELD_TIME_MS: u64 = 5_000;
/// Maximum wait before a poll returns.
pub const MAX_YIELD_TIME_MS: u64 = 30_000;
/// Default maximum wait for an empty `write_stdin` poll.
pub const DEFAULT_MAX_BACKGROUND_TERMINAL_TIMEOUT_MS: u64 = 300_000;
/// Maximum bytes retained per session (50% head, 50% tail).
pub const OUTPUT_MAX_BYTES: usize = 1024 * 1024;
/// Maximum live sessions before the least-recently-used one is pruned.
pub const MAX_PROCESSES: usize = 64;
/// The newest sessions are never pruned to keep a burst of fresh sessions usable.
const PROTECTED_RECENT_PROCESSES: usize = 8;
/// After the process exits, wait at most this long for the output pipes to close.
const POST_EXIT_CLOSE_WAIT: Duration = Duration::from_millis(50);
/// Default model-facing output budget (Codex's 10k token default).
pub const DEFAULT_MAX_OUTPUT_TOKENS: usize = 10_000;

/// Ctrl-C, as written to a PTY or accepted as the only stdin bytes of a pipe session.
pub const INTERRUPT: &str = "\u{3}";

/// The Codex-compatible middle-omission marker.
pub fn format_output_omission_marker(omitted_bytes: usize) -> String {
    format!("... {omitted_bytes} bytes omitted ...")
}

/// Approximate token count from a byte count (four bytes per token).
pub fn approx_tokens(bytes: usize) -> usize {
    bytes.div_ceil(4)
}

/// Clamp the first wait of a freshly started command.
pub fn clamp_initial_exec_yield(yield_time_ms: u64) -> u64 {
    clamp_initial_exec_yield_for(yield_time_ms, cfg!(windows))
}

/// Clamp the first wait with an explicit Windows floor (for tests).
pub fn clamp_initial_exec_yield_for(yield_time_ms: u64, windows_floor: bool) -> u64 {
    let yield_time_ms = if windows_floor {
        yield_time_ms.max(WINDOWS_INITIAL_EXEC_YIELD_TIME_FLOOR_MS)
    } else {
        yield_time_ms
    };
    yield_time_ms.clamp(MIN_YIELD_TIME_MS, MAX_YIELD_TIME_MS)
}

/// Clamp one `write_stdin` wait. Empty polls use the background-wait bounds so a session can be
/// polled for a long time; non-empty writes keep interactive latency bounded.
pub fn clamp_write_yield(yield_time_ms: u64, input_is_empty: bool, max_empty_yield_ms: u64) -> u64 {
    let time_ms = yield_time_ms.max(MIN_YIELD_TIME_MS);
    if input_is_empty {
        time_ms.clamp(
            MIN_EMPTY_YIELD_TIME_MS,
            max_empty_yield_ms.max(MIN_EMPTY_YIELD_TIME_MS),
        )
    } else {
        time_ms.min(MAX_YIELD_TIME_MS)
    }
}

/// A capped buffer that preserves a stable prefix ("head") and the newest suffix ("tail").
///
/// Bytes beyond the cap are dropped from the middle and counted in
/// [`HeadTailBuffer::omitted_bytes`]; rendering can insert the omission marker between the two.
#[derive(Debug)]
pub struct HeadTailBuffer<const MAX_BYTES: usize = OUTPUT_MAX_BYTES> {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    omitted_bytes: usize,
}

impl<const MAX_BYTES: usize> Default for HeadTailBuffer<MAX_BYTES> {
    fn default() -> Self {
        Self {
            head: Vec::new(),
            tail: std::collections::VecDeque::new(),
            omitted_bytes: 0,
        }
    }
}

impl<const MAX_BYTES: usize> HeadTailBuffer<MAX_BYTES> {
    const HEAD_BUDGET: usize = MAX_BYTES / 2;
    const TAIL_BUDGET: usize = MAX_BYTES - Self::HEAD_BUDGET;

    /// Retained bytes (head plus tail).
    pub fn retained_bytes(&self) -> usize {
        self.head.len().saturating_add(self.tail.len())
    }

    /// Bytes dropped from the middle by the cap.
    pub fn omitted_bytes(&self) -> usize {
        self.omitted_bytes
    }

    /// Every byte observed by the buffer, including omitted bytes.
    pub fn total_bytes(&self) -> usize {
        self.retained_bytes().saturating_add(self.omitted_bytes)
    }

    /// Append one chunk: fill the head first, then keep the newest tail bytes.
    pub fn push_chunk(&mut self, chunk: &[u8]) {
        let remaining_head = Self::HEAD_BUDGET.saturating_sub(self.head.len());
        let (chunk_head, chunk_tail) = chunk
            .split_at_checked(remaining_head)
            .unwrap_or((chunk, &[]));
        self.head.extend_from_slice(chunk_head);
        self.push_tail(chunk_tail);
    }

    fn push_tail(&mut self, chunk: &[u8]) {
        let remaining_tail = Self::TAIL_BUDGET.saturating_sub(self.tail.len());
        let excess_tail = chunk.len().saturating_sub(remaining_tail);
        self.omitted_bytes = self.omitted_bytes.saturating_add(excess_tail);
        let chunk = match excess_tail.checked_sub(self.tail.len()) {
            None => {
                self.tail.drain(..excess_tail);
                chunk
            }
            Some(skip) => {
                self.tail.clear();
                &chunk[skip..]
            }
        };
        self.tail.extend(chunk);
    }

    /// Merge a later buffer with the same budget, preserving the omission summary.
    pub fn push_buffer(&mut self, buffer: Self) {
        self.omitted_bytes = self.omitted_bytes.saturating_add(buffer.omitted_bytes);
        let retained = buffer.to_bytes();
        self.push_chunk(&retained);
    }

    /// The retained bytes without any omission marker.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.retained_bytes());
        out.extend_from_slice(&self.head);
        out.extend(self.tail.iter().copied());
        out
    }

    /// The retained bytes with the omission marker between the head and the tail.
    pub fn to_bytes_with_omission_marker(&self) -> Vec<u8> {
        if self.omitted_bytes == 0 {
            return self.to_bytes();
        }
        let marker = format_output_omission_marker(self.omitted_bytes);
        let mut out = Vec::with_capacity(self.retained_bytes() + marker.len() + 2);
        out.extend_from_slice(&self.head);
        out.push(b'\n');
        out.extend_from_slice(marker.as_bytes());
        out.push(b'\n');
        out.extend(self.tail.iter().copied());
        out
    }
}

/// Everything one session needs to start.
#[derive(Debug, Clone)]
pub struct SpawnRequest {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Only these variables are inherited by the child.
    pub env: Vec<(String, String)>,
    pub tty: bool,
}

/// One poll's output. `output` and the counters describe only bytes produced since the previous
/// poll of the same session.
#[derive(Debug, Clone)]
pub struct PollOutput {
    pub session_id: u32,
    /// Bytes with the omission marker between head and tail.
    pub output: Vec<u8>,
    /// Bytes dropped from the middle of this poll's capture.
    pub omitted_bytes: usize,
    /// Total bytes produced during this poll, including omitted ones.
    pub original_bytes: usize,
    pub wall_time: Duration,
    /// Present once the process has exited. A signal termination has no code.
    pub exit_code: Option<i32>,
    pub running: bool,
}

/// Why a session operation failed.
#[derive(Debug)]
pub enum ExecError {
    UnknownSession(u32),
    Spawn(String),
    /// Pipe sessions accept no text input; only [`INTERRUPT`] is understood.
    StdinClosed,
    Write(String),
    /// Only PTY sessions can be resized.
    NotTty,
    /// The terminal could not be resized.
    Resize(String),
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecError::UnknownSession(id) => write!(formatter, "unknown session id {id}"),
            ExecError::Spawn(message) => write!(formatter, "could not start process: {message}"),
            ExecError::StdinClosed => formatter.write_str(
                "this session was started without a TTY; only the interrupt character can be written",
            ),
            ExecError::Write(message) => write!(formatter, "could not write to the process: {message}"),
            ExecError::NotTty => {
                formatter.write_str("this session was started without a TTY; it cannot be resized")
            }
            ExecError::Resize(message) => {
                write!(formatter, "could not resize the terminal: {message}")
            }
        }
    }
}

impl std::error::Error for ExecError {}

#[derive(Debug, Clone, Copy)]
struct ExitInfo {
    code: Option<i32>,
}

/// Shared output/exit state, pumped by reader and wait threads and observed by polls.
struct SessionState {
    buffers: Mutex<HeadTailBuffer>,
    epoch: watch::Sender<u64>,
    exit: Mutex<Option<ExitInfo>>,
    output_closed: AtomicBool,
    readers: AtomicUsize,
}

impl SessionState {
    fn new(readers: usize) -> (Arc<Self>, watch::Receiver<u64>) {
        let (epoch, receiver) = watch::channel(0u64);
        let state = Arc::new(Self {
            buffers: Mutex::new(HeadTailBuffer::default()),
            epoch,
            exit: Mutex::new(None),
            output_closed: AtomicBool::new(false),
            readers: AtomicUsize::new(readers),
        });
        (state, receiver)
    }

    fn push_chunk(&self, chunk: &[u8]) {
        self.buffers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_chunk(chunk);
        self.bump();
    }

    fn take_pending(&self) -> HeadTailBuffer {
        let mut buffers = self
            .buffers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *buffers)
    }

    fn record_exit(&self, code: Option<i32>) {
        let mut exit = self
            .exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if exit.is_none() {
            *exit = Some(ExitInfo { code });
            drop(exit);
            self.bump();
        }
    }

    fn exit_info(&self) -> Option<ExitInfo> {
        *self
            .exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn reader_finished(&self) {
        if self.readers.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.output_closed.store(true, Ordering::Release);
            self.bump();
        }
        self.bump();
    }

    fn output_closed(&self) -> bool {
        self.output_closed.load(Ordering::Acquire)
    }

    fn bump(&self) {
        self.epoch
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }
}

enum ProcessHandle {
    Pipes {
        child: Arc<tokio::sync::Mutex<Option<tokio::process::Child>>>,
        /// Best-effort containment for descendants. `None` when the platform refused to place
        /// the child in a job/process group; the direct child is still killed normally.
        tree: Option<ProcessTree>,
    },
    Pty {
        /// Kept alive for the lifetime of the session: dropping the master closes the PTY.
        master: Mutex<Box<dyn MasterPty + Send>>,
        killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
        writer: mpsc::UnboundedSender<Vec<u8>>,
        tree: Option<ProcessTree>,
    },
}

impl ProcessHandle {
    async fn terminate(&self) {
        match self {
            ProcessHandle::Pipes { child, tree } => {
                if let Some(tree) = tree {
                    tree.terminate();
                }
                let mut guard = child.lock().await;
                if let Some(child) = guard.as_mut() {
                    let _ = child.start_kill();
                }
            }
            ProcessHandle::Pty { killer, tree, .. } => {
                if let Some(tree) = tree {
                    tree.terminate();
                }
                let _ = killer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .kill();
            }
        }
    }

    fn terminate_blocking(&self, state: &SessionState) {
        match self {
            ProcessHandle::Pipes { child, tree } => {
                if let Some(tree) = tree {
                    tree.terminate();
                }
                if let Ok(mut guard) = child.try_lock() {
                    if let Some(child) = guard.as_mut() {
                        let _ = child.start_kill();
                    }
                }
            }
            ProcessHandle::Pty { killer, tree, .. } => {
                if let Some(tree) = tree {
                    tree.terminate();
                }
                let _ = killer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .kill();
                // `ClosePseudoConsole` (issued when the master is dropped) can block until the
                // client process is gone, so give the wait thread a moment to observe the
                // termination before the handle closes.
                let deadline = Instant::now() + Duration::from_secs(2);
                while state.exit_info().is_none() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    fn resize(&self, rows: u16, cols: u16) -> Result<(), ExecError> {
        let ProcessHandle::Pty { master, .. } = self else {
            return Err(ExecError::NotTty);
        };
        master
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| ExecError::Resize(error.to_string()))
    }

    fn pty_size(&self) -> Result<(u16, u16), ExecError> {
        let ProcessHandle::Pty { master, .. } = self else {
            return Err(ExecError::NotTty);
        };
        master
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_size()
            .map(|size| (size.rows, size.cols))
            .map_err(|error| ExecError::Resize(error.to_string()))
    }

    fn write(&self, bytes: &[u8]) -> Result<(), ExecError> {
        match self {
            ProcessHandle::Pipes { .. } => Err(ExecError::StdinClosed),
            ProcessHandle::Pty { writer, .. } => writer
                .send(bytes.to_vec())
                .map_err(|_| ExecError::Write("the PTY writer closed".into())),
        }
    }

    /// Best-effort synchronous exit refresh for pipe sessions.
    fn refresh_exit(&self, state: &SessionState) {
        let ProcessHandle::Pipes { child, .. } = self else {
            return;
        };
        let status = match child.try_lock() {
            Ok(mut guard) => guard
                .as_mut()
                .and_then(|child| child.try_wait().ok().flatten()),
            Err(_) => None,
        };
        if let Some(status) = status {
            state.record_exit(status.code());
        }
    }
}

struct Session {
    id: u32,
    /// Kept for diagnostics; tools already know the command they started.
    #[allow(dead_code)]
    command: String,
    tty: bool,
    state: Arc<SessionState>,
    process: ProcessHandle,
    last_used: Mutex<Instant>,
}

impl Session {
    async fn spawn(id: u32, request: SpawnRequest) -> Result<Self, ExecError> {
        let command = if request.args.is_empty() {
            request.program.clone()
        } else {
            format!("{} {}", request.program, request.args.join(" "))
        };
        let (state, epoch) = SessionState::new(if request.tty { 1 } else { 2 });
        let process = if request.tty {
            spawn_pty(&request, Arc::clone(&state))?
        } else {
            spawn_pipes(&request, Arc::clone(&state), epoch).await?
        };
        Ok(Self {
            id,
            command,
            tty: request.tty,
            state,
            process,
            last_used: Mutex::new(Instant::now()),
        })
    }

    async fn terminate(&self) {
        tracing::debug!(session_id = self.id, "terminating managed process session");
        self.process.terminate().await;
        self.state.bump();
    }

    fn resize(&self, rows: u16, cols: u16) -> Result<(), ExecError> {
        self.process.resize(rows, cols)
    }

    fn pty_size(&self) -> Result<(u16, u16), ExecError> {
        self.process.pty_size()
    }

    async fn poll(&self, input: &str, yield_time_ms: u64) -> Result<PollOutput, ExecError> {
        *self
            .last_used
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
        if !input.is_empty() {
            if self.tty {
                self.process.write(input.as_bytes())?;
                // Give the process a brief window to react so the poll below is more likely to
                // capture the response (Codex parity).
                tokio::time::sleep(Duration::from_millis(100)).await;
            } else if input == INTERRUPT {
                self.terminate().await;
            } else {
                return Err(ExecError::StdinClosed);
            }
        }
        self.process.refresh_exit(&self.state);
        let started = Instant::now();
        let mut epoch = self.state.epoch.subscribe();
        let mut collected = HeadTailBuffer::default();
        let mut post_exit_deadline: Option<Instant> = None;
        let deadline = started + Duration::from_millis(yield_time_ms);
        loop {
            let drained = self.state.take_pending();
            if drained.retained_bytes() > 0 || drained.omitted_bytes() > 0 {
                collected.push_buffer(drained);
                if Instant::now() >= deadline {
                    break;
                }
                continue;
            }
            self.process.refresh_exit(&self.state);
            let exited = self.state.exit_info().is_some();
            if exited && self.state.output_closed() {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let wait = if exited {
                let cap = post_exit_deadline
                    .get_or_insert_with(|| Instant::now() + remaining.min(POST_EXIT_CLOSE_WAIT));
                let left = cap.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                left
            } else {
                remaining
            };
            tokio::select! {
                changed = epoch.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                _ = tokio::time::sleep(wait) => {}
            }
        }
        let exit = self.state.exit_info();
        Ok(PollOutput {
            session_id: self.id,
            output: collected.to_bytes_with_omission_marker(),
            omitted_bytes: collected.omitted_bytes(),
            original_bytes: collected.total_bytes(),
            wall_time: started.elapsed(),
            exit_code: exit.and_then(|exit| exit.code),
            running: exit.is_none(),
        })
    }
}

fn allowlisted_env(request: &SpawnRequest) -> Vec<(String, String)> {
    request.env.clone()
}

/// Build the process tree for a just-spawned child. Containment is a defence-in-depth measure,
/// not a prerequisite for running the command, so a platform refusal is logged and execution
/// continues with the direct-child kill path.
fn attach_process_tree(pid: Option<u32>, transport: &'static str) -> Option<ProcessTree> {
    let pid = pid?;
    match ProcessTree::attach(pid) {
        Ok(tree) => Some(tree),
        Err(error) => {
            tracing::warn!(
                pid,
                transport,
                %error,
                "process-tree containment is unavailable for this session"
            );
            None
        }
    }
}

/// Resolve a bare program name against the spawn `PATH` (and `PATHEXT` on Windows).
///
/// The PTY transport passes the program as the application name, which does not search
/// `PATH`; resolving here keeps both transports pointing at the same executable.
fn resolve_program(program: &str, env: &[(String, String)]) -> PathBuf {
    let path = std::path::Path::new(program);
    if path.is_absolute() || program.contains(std::path::MAIN_SEPARATOR) || program.contains('/') {
        return path.to_path_buf();
    }
    let env_value = |name: &str| {
        env.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
            .or_else(|| std::env::var(name).ok())
    };
    let Some(path_var) = env_value("PATH") else {
        return path.to_path_buf();
    };
    let extensions: Vec<String> = if cfg!(windows) {
        env_value("PATHEXT")
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(|extension| extension.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for directory in std::env::split_paths(&path_var) {
        for extension in &extensions {
            let candidate = directory.join(format!("{program}{extension}"));
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    path.to_path_buf()
}

/// Resolve the program and wrap Windows `.cmd`/`.bat` shims in `cmd.exe /C`, which
/// `CreateProcessW` cannot start directly.
fn resolve_command(request: &SpawnRequest) -> (PathBuf, Vec<String>) {
    let resolved = resolve_program(&request.program, &request.env);
    if cfg!(windows) {
        if let Some(extension) = resolved
            .extension()
            .and_then(|extension| extension.to_str())
        {
            if extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat") {
                let shell = resolve_program("cmd", &request.env);
                let mut args = vec!["/C".to_string(), resolved.display().to_string()];
                args.extend(request.args.iter().cloned());
                return (shell, args);
            }
        }
    }
    (resolved, request.args.clone())
}

async fn spawn_pipes(
    request: &SpawnRequest,
    state: Arc<SessionState>,
    epoch: watch::Receiver<u64>,
) -> Result<ProcessHandle, ExecError> {
    let (program, args) = resolve_command(request);
    let mut command = tokio::process::Command::new(&program);
    command
        .args(&args)
        .current_dir(&request.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env_clear();
    for (key, value) in allowlisted_env(request) {
        command.env(key, value);
    }
    #[cfg(unix)]
    {
        // A pipe child does not get a new session. Put it in its own process group so a
        // termination can reach descendants; the direct-child kill remains the fallback.
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| {
        ExecError::Spawn(format!("could not start `{}`: {error}", request.program))
    })?;
    let tree = attach_process_tree(child.id(), "pipes");
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let child = Arc::new(tokio::sync::Mutex::new(Some(child)));
    if let Some(stdout) = stdout {
        spawn_pipe_reader(stdout, Arc::clone(&state));
    }
    if let Some(stderr) = stderr {
        spawn_pipe_reader(stderr, Arc::clone(&state));
    }
    // The waiter polls `try_wait` so the child stays available for an interrupt kill.
    let wait_child = Arc::clone(&child);
    let wait_state = Arc::clone(&state);
    let mut wait_epoch = epoch;
    tokio::spawn(async move {
        loop {
            let status = {
                let mut guard = wait_child.lock().await;
                match guard.as_mut() {
                    Some(child) => child.try_wait(),
                    None => Ok(None),
                }
            };
            match status {
                Ok(Some(status)) => {
                    wait_state.record_exit(status.code());
                    break;
                }
                Ok(None) => {}
                Err(_) => {
                    wait_state.record_exit(None);
                    break;
                }
            }
            tokio::select! {
                changed = wait_epoch.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(30)) => {}
            }
        }
    });
    Ok(ProcessHandle::Pipes { child, tree })
}

fn spawn_pipe_reader<R>(mut stream: R, state: Arc<SessionState>)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buffer = [0u8; 8192];
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => state.push_chunk(&buffer[..read]),
            }
        }
        state.reader_finished();
    });
}

fn spawn_pty(request: &SpawnRequest, state: Arc<SessionState>) -> Result<ProcessHandle, ExecError> {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|error| ExecError::Spawn(format!("could not open a PTY: {error}")))?;
    let (program, args) = resolve_command(request);
    let mut command = CommandBuilder::new(&program);
    for arg in &args {
        command.arg(arg);
    }
    command.cwd(&request.cwd);
    command.env_clear();
    for (key, value) in allowlisted_env(request) {
        command.env(key, value);
    }
    if cfg!(windows) && request.env.is_empty() {
        // `CommandBuilder` renders an empty environment as a single NUL, which ConPTY's
        // CreateProcessW rejects with ERROR_INVALID_PARAMETER. One benign variable makes the
        // block well-formed without leaking the parent environment.
        command.env("PHOENIX_EXEC_TRANSPORT", "pty");
    }
    let mut child = pair.slave.spawn_command(command).map_err(|error| {
        ExecError::Spawn(format!("could not start `{}`: {error}", request.program))
    })?;
    drop(pair.slave);
    // portable-pty makes the PTY child a session leader on Unix, so its pid is also the
    // process-group id. On Windows the child is placed in a kill-on-close job.
    let tree = attach_process_tree(child.process_id(), "pty");
    let killer = child.clone_killer();
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| ExecError::Spawn(format!("could not read the PTY: {error}")))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| ExecError::Spawn(format!("could not write the PTY: {error}")))?;

    let (write_tx, mut write_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let reader_state = Arc::clone(&state);
    let cursor_writer = write_tx.clone();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if buffer[..read].windows(4).any(|window| window == b"\x1b[6n") {
                        // ConPTY is created with INHERIT_CURSOR, so it waits for the terminal
                        // to answer the cursor-position query before the client process may
                        // run. Answer with the top-left corner and keep the raw query in the
                        // transcript like any other terminal escape sequence.
                        let _ = cursor_writer.send(b"\x1b[1;1R".to_vec());
                    }
                    reader_state.push_chunk(&buffer[..read]);
                }
            }
        }
        reader_state.reader_finished();
    });
    let wait_state = Arc::clone(&state);
    std::thread::spawn(move || {
        let code = child.wait().ok().map(|status| status.exit_code() as i32);
        wait_state.record_exit(code);
    });
    let write_state = Arc::clone(&state);
    std::thread::spawn(move || {
        let mut writer = writer;
        while let Some(bytes) = write_rx.blocking_recv() {
            if writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .is_err()
            {
                write_state.record_exit(None);
                break;
            }
        }
    });
    Ok(ProcessHandle::Pty {
        master: Mutex::new(pair.master),
        killer: Mutex::new(killer),
        writer: write_tx,
        tree,
    })
}

#[derive(Default)]
struct Store {
    sessions: HashMap<u32, Arc<Session>>,
    reserved: HashSet<u32>,
    /// Some(next) selects deterministic ids (tests); `None` uses random ids.
    next_deterministic: Option<u32>,
}

impl Store {
    fn reserve_id(&mut self) -> u32 {
        loop {
            let id = match self.next_deterministic {
                Some(next) => {
                    let id = next;
                    self.next_deterministic = Some(next.wrapping_add(1).max(1000));
                    id
                }
                None => rand::Rng::gen_range(&mut rand::thread_rng(), 1_000..100_000),
            };
            if !self.reserved.contains(&id) {
                self.reserved.insert(id);
                return id;
            }
        }
    }

    fn take(&mut self, id: u32) -> Option<Arc<Session>> {
        self.reserved.remove(&id);
        self.sessions.remove(&id)
    }
}

/// Select which session to evict when the cap is reached: exited sessions first, oldest first,
/// never one of the eight most recently used sessions.
fn select_process_to_prune(meta: &[(u32, Instant, bool)]) -> Option<u32> {
    if meta.is_empty() {
        return None;
    }
    let mut by_recency = meta.to_vec();
    by_recency.sort_by_key(|(_, last_used, _)| std::cmp::Reverse(*last_used));
    let protected: HashSet<u32> = by_recency
        .iter()
        .take(PROTECTED_RECENT_PROCESSES)
        .map(|(id, _, _)| *id)
        .collect();
    let mut by_age = meta.to_vec();
    by_age.sort_by_key(|(_, last_used, _)| *last_used);
    by_age
        .iter()
        .find(|(id, _, exited)| !protected.contains(id) && *exited)
        .or_else(|| by_age.iter().find(|(id, _, _)| !protected.contains(id)))
        .map(|(id, _, _)| *id)
}

/// Owns every live interactive session for one tool registry / process.
pub struct SessionManager {
    store: Mutex<Store>,
    max_empty_yield_ms: u64,
    foreground_limit_ms: Option<u64>,
}

/// Metadata observation only; reading it never drains a process's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub session_id: u32,
    pub running: bool,
    pub exit_code: Option<i32>,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    pub fn new() -> Self {
        Self::with_max_empty_yield(DEFAULT_MAX_BACKGROUND_TERMINAL_TIMEOUT_MS)
    }

    /// Build a manager whose empty `write_stdin` polls wait at most `max_empty_yield_ms`.
    pub fn with_max_empty_yield(max_empty_yield_ms: u64) -> Self {
        Self {
            store: Mutex::new(Store::default()),
            max_empty_yield_ms: max_empty_yield_ms.max(MIN_EMPTY_YIELD_TIME_MS),
            foreground_limit_ms: None,
        }
    }

    /// Tighten foreground waits without changing the legacy interactive
    /// minimums or the lifetime of background children.
    pub fn with_foreground_budget(max_yield_ms: u64) -> Self {
        let mut manager = Self::new();
        manager.foreground_limit_ms = Some(max_yield_ms.clamp(1, 5_000));
        manager
    }

    pub fn snapshots(&self) -> Vec<SessionSnapshot> {
        let sessions: Vec<_> = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sessions
            .values()
            .cloned()
            .collect();
        let mut snapshots: Vec<_> = sessions
            .into_iter()
            .map(|session| {
                session.process.refresh_exit(&session.state);
                let exit = session.state.exit_info();
                SessionSnapshot {
                    session_id: session.id,
                    running: exit.is_none(),
                    exit_code: exit.and_then(|exit| exit.code),
                }
            })
            .collect();
        snapshots.sort_by_key(|snapshot| snapshot.session_id);
        snapshots
    }

    /// Deterministic session ids starting at 1000 (tests only).
    #[doc(hidden)]
    pub fn deterministic() -> Self {
        let mut manager = Self::new();
        manager
            .store
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next_deterministic = Some(1000);
        manager
    }

    /// Start a command and wait up to the clamped initial yield for output.
    pub async fn exec_command(
        &self,
        request: SpawnRequest,
        yield_time_ms: u64,
    ) -> Result<PollOutput, ExecError> {
        let session = self.spawn(request).await?;
        let yield_ms = clamp_initial_exec_yield(yield_time_ms);
        let yield_ms = self
            .foreground_limit_ms
            .map_or(yield_ms, |limit| yield_ms.min(limit));
        session.poll("", yield_ms).await
    }

    /// Start a managed command and return its session ID without waiting for initial output.
    /// Background supervisors use this so cancellation can target the child immediately.
    pub async fn start_command(&self, request: SpawnRequest) -> Result<PollOutput, ExecError> {
        let started = Instant::now();
        let session = self.spawn(request).await?;
        Ok(PollOutput {
            session_id: session.id,
            output: Vec::new(),
            omitted_bytes: 0,
            original_bytes: 0,
            wall_time: started.elapsed(),
            exit_code: None,
            running: true,
        })
    }

    /// Write to an existing session and wait up to the clamped yield for output.
    pub async fn write_stdin(
        &self,
        session_id: u32,
        input: &str,
        yield_time_ms: u64,
    ) -> Result<PollOutput, ExecError> {
        let session = self.session(session_id)?;
        let yield_ms = clamp_write_yield(yield_time_ms, input.is_empty(), self.max_empty_yield_ms);
        let yield_ms = self
            .foreground_limit_ms
            .map_or(yield_ms, |limit| yield_ms.min(limit));
        session.poll(input, yield_ms).await
    }

    /// Resize a PTY session's terminal. Pipe sessions return [`ExecError::NotTty`].
    ///
    /// Rows and columns must be positive; zero is rejected before it reaches the platform,
    /// where it can produce a unusable terminal.
    pub fn resize(&self, session_id: u32, rows: u16, cols: u16) -> Result<(), ExecError> {
        if rows == 0 || cols == 0 {
            return Err(ExecError::Resize(
                "rows and columns must be greater than zero".into(),
            ));
        }
        self.session(session_id)?.resize(rows, cols)
    }

    /// Read back the kernel's current PTY size. Primarily a diagnostic and a test hook for
    /// [`SessionManager::resize`]; pipe sessions return [`ExecError::NotTty`].
    pub fn pty_size(&self, session_id: u32) -> Result<(u16, u16), ExecError> {
        self.session(session_id)?.pty_size()
    }

    /// Terminate the child but keep the session's final output readable.
    pub async fn terminate(&self, session_id: u32) -> bool {
        match self.session(session_id) {
            Ok(session) => {
                session.terminate().await;
                true
            }
            Err(_) => false,
        }
    }

    /// Terminate every live session (shutdown path).
    pub async fn terminate_all(&self) {
        let sessions: Vec<Arc<Session>> = {
            let mut store = self
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ids: Vec<u32> = store.sessions.keys().copied().collect();
            ids.into_iter().filter_map(|id| store.take(id)).collect()
        };
        for session in sessions {
            session.terminate().await;
        }
    }

    /// The ids of the tracked sessions, live or exited.
    pub fn session_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sessions
            .keys()
            .copied()
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Number of tracked sessions (live or exited).
    pub fn len(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sessions
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn session(&self, id: u32) -> Result<Arc<Session>, ExecError> {
        self.store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sessions
            .get(&id)
            .cloned()
            .ok_or(ExecError::UnknownSession(id))
    }

    async fn spawn(&self, request: SpawnRequest) -> Result<Arc<Session>, ExecError> {
        let id = {
            let mut store = self
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            store.reserve_id()
        };
        tracing::debug!(
            session_id = id,
            tty = request.tty,
            program = %request.program,
            "starting managed process session"
        );
        let session = match Session::spawn(id, request).await {
            Ok(session) => Arc::new(session),
            Err(error) => {
                self.store
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .reserved
                    .remove(&id);
                return Err(error);
            }
        };
        let victim = {
            let mut store = self
                .store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let victim = if store.sessions.len() >= MAX_PROCESSES {
                let meta: Vec<(u32, Instant, bool)> = store
                    .sessions
                    .iter()
                    .map(|(id, session)| {
                        (
                            *id,
                            *session
                                .last_used
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()),
                            session.state.exit_info().is_some(),
                        )
                    })
                    .collect();
                select_process_to_prune(&meta).and_then(|id| store.take(id))
            } else {
                None
            };
            store.sessions.insert(id, Arc::clone(&session));
            victim
        };
        if let Some(victim) = victim {
            tracing::debug!(
                session_id = victim.id,
                "pruning the least-recently-used managed process session"
            );
            victim.terminate().await;
        }
        Ok(session)
    }
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        let store = self
            .store
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for session in store.sessions.values() {
            session.process.terminate_blocking(&session.state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_tail_buffer_keeps_the_head_and_the_newest_tail() {
        let mut buffer = HeadTailBuffer::<16>::default();
        buffer.push_chunk(b"0123456789");
        assert_eq!(buffer.retained_bytes(), 10);
        buffer.push_chunk(b"abcdefghij");
        // 8 bytes of head, 8 bytes of tail; the middle 4 bytes were dropped.
        assert_eq!(buffer.head, b"01234567");
        assert_eq!(buffer.to_bytes(), b"01234567cdefghij");
        assert_eq!(buffer.omitted_bytes(), 4);
        assert_eq!(buffer.total_bytes(), 20);
        let rendered = String::from_utf8(buffer.to_bytes_with_omission_marker()).unwrap();
        assert_eq!(rendered, "01234567\n... 4 bytes omitted ...\ncdefghij");
    }

    #[test]
    fn head_tail_buffer_merges_polls_without_losing_the_omission_count() {
        let mut first = HeadTailBuffer::<16>::default();
        first.push_chunk(b"abcdefghijklmnopq");
        let mut second = HeadTailBuffer::<16>::default();
        second.push_chunk(b"QRSTUVWXYZ012345");
        first.push_buffer(second);
        assert_eq!(first.omitted_bytes(), 17);
        assert_eq!(first.total_bytes(), 33);
        assert_eq!(first.to_bytes(), b"abcdefghYZ012345");
    }

    #[test]
    fn yield_clamps_match_codex_bounds() {
        assert_eq!(clamp_initial_exec_yield_for(0, false), MIN_YIELD_TIME_MS);
        assert_eq!(clamp_initial_exec_yield_for(5_000, false), 5_000);
        assert_eq!(
            clamp_initial_exec_yield_for(60_000, false),
            MAX_YIELD_TIME_MS
        );
        assert_eq!(clamp_initial_exec_yield_for(0, true), 10_000);
        assert_eq!(clamp_initial_exec_yield_for(15_000, true), 15_000);
        assert_eq!(
            clamp_initial_exec_yield_for(60_000, true),
            MAX_YIELD_TIME_MS
        );

        assert_eq!(clamp_write_yield(0, false, 300_000), MIN_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(60_000, false, 300_000), MAX_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(0, true, 300_000), MIN_EMPTY_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(30_000, true, 300_000), 30_000);
        assert_eq!(clamp_write_yield(999_999, true, 300_000), 300_000);
        assert_eq!(
            clamp_write_yield(999_999, true, 1_000),
            MIN_EMPTY_YIELD_TIME_MS
        );
    }

    #[test]
    fn pruning_prefers_exited_sessions_and_protects_the_newest_eight() {
        let base = Instant::now();
        let mut meta: Vec<(u32, Instant, bool)> = (0..10)
            .map(|id| (id, base + Duration::from_millis(id as u64), false))
            .collect();
        // The newest eight (ids 2..=9) are protected.
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[0].2 = true;
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[1].2 = true;
        // The oldest exited session wins even when a younger live one exists.
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[0].1 = base + Duration::from_millis(100);
        assert_eq!(select_process_to_prune(&meta), Some(1));
        assert_eq!(select_process_to_prune(&[]), None);
    }

    fn echo_request(output: &str, tty: bool) -> SpawnRequest {
        if cfg!(windows) {
            SpawnRequest {
                program: "cmd".into(),
                args: vec!["/C".into(), "echo".into(), output.into()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty,
            }
        } else {
            SpawnRequest {
                program: "echo".into(),
                args: vec![output.into()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty,
            }
        }
    }

    fn sleeper_request(seconds: u64) -> SpawnRequest {
        if cfg!(windows) {
            SpawnRequest {
                program: "ping".into(),
                args: vec!["-n".into(), (seconds + 1).to_string(), "127.0.0.1".into()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty: false,
            }
        } else {
            SpawnRequest {
                program: "sleep".into(),
                args: vec![seconds.to_string()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty: false,
            }
        }
    }

    fn pty_sleeper_request(seconds: u64) -> SpawnRequest {
        let mut request = sleeper_request(seconds);
        request.tty = true;
        request
    }

    #[tokio::test]
    async fn restricted_foreground_pool_tightens_waits_without_changing_legacy_clamps() {
        let manager = SessionManager::with_foreground_budget(25);
        let process = manager.start_command(sleeper_request(20)).await.unwrap();
        let started = Instant::now();
        let poll = manager
            .write_stdin(process.session_id, "", 30_000)
            .await
            .unwrap();
        assert!(poll.running);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(clamp_write_yield(0, true, 30_000), MIN_EMPTY_YIELD_TIME_MS);
        assert!(manager.terminate(process.session_id).await);
    }

    #[tokio::test]
    async fn snapshots_observe_process_state_without_taking_output() {
        let manager = SessionManager::with_foreground_budget(100);
        let process = manager
            .start_command(echo_request("snapshot-preserves-output", false))
            .await
            .unwrap();
        assert_eq!(manager.snapshots()[0].session_id, process.session_id);
        let output = manager
            .write_stdin(process.session_id, "", 5_000)
            .await
            .unwrap();
        assert!(String::from_utf8_lossy(&output.output).contains("snapshot-preserves-output"));
        assert_eq!(manager.snapshots()[0].exit_code, Some(0));
    }

    #[tokio::test]
    async fn cancelling_one_owned_pool_does_not_affect_another_pool() {
        let first = SessionManager::with_foreground_budget(100);
        let second = SessionManager::with_foreground_budget(100);
        let first_process = first.start_command(sleeper_request(20)).await.unwrap();
        let second_process = second.start_command(sleeper_request(20)).await.unwrap();
        first.terminate_all().await;
        assert!(first.is_empty());
        assert!(second
            .snapshots()
            .iter()
            .any(|snapshot| snapshot.session_id == second_process.session_id && snapshot.running));
        assert!(second.terminate(second_process.session_id).await);
        assert!(!first.terminate(first_process.session_id).await);
    }

    #[tokio::test]
    async fn pipe_session_returns_output_and_the_exit_code() {
        let manager = SessionManager::deterministic();
        let output = manager
            .exec_command(echo_request("unified-exec", false), 10_000)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&output.output);
        assert!(text.contains("unified-exec"), "{text}");
        assert_eq!(output.session_id, 1000);
        assert!(!output.running);
        assert_eq!(output.exit_code, Some(0));
        assert_eq!(output.omitted_bytes, 0);
    }

    #[tokio::test]
    async fn live_session_can_be_interrupted_and_polled_to_exit() {
        let manager = SessionManager::with_max_empty_yield(1_000);
        let output = manager
            .exec_command(sleeper_request(20), 250)
            .await
            .unwrap();
        assert!(output.running, "expected the sleeper to still be running");
        let session_id = output.session_id;
        assert_eq!(manager.len(), 1);

        // Pipes accept no text input, only the interrupt character.
        let rejected = manager
            .write_stdin(session_id, "hello\n", 250)
            .await
            .unwrap_err();
        assert!(matches!(rejected, ExecError::StdinClosed));

        let interrupted = manager
            .write_stdin(session_id, INTERRUPT, 250)
            .await
            .unwrap();
        assert!(!interrupted.running);
        let final_poll = manager.write_stdin(session_id, "", 5_000).await.unwrap();
        assert!(!final_poll.running);
    }

    #[tokio::test]
    async fn start_command_returns_a_cancellable_session_before_waiting_for_output() {
        let manager = SessionManager::deterministic();
        let started = manager.start_command(sleeper_request(20)).await.unwrap();
        assert!(started.running);
        assert_eq!(started.session_id, 1000);
        assert!(started.output.is_empty());
        assert_eq!(manager.len(), 1);
        assert!(manager.terminate(started.session_id).await);
    }

    #[tokio::test]
    async fn unknown_session_ids_are_rejected() {
        let manager = SessionManager::deterministic();
        let error = manager.write_stdin(999_999, "", 250).await.unwrap_err();
        assert!(matches!(error, ExecError::UnknownSession(999_999)));
    }

    #[tokio::test]
    async fn pty_session_returns_output_and_exit_status() {
        let manager = SessionManager::deterministic();
        let output = manager
            .exec_command(echo_request("pty-exec", true), 10_000)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&output.output);
        assert!(text.contains("pty-exec"), "{text}");
        assert!(!output.running);
        assert_eq!(output.exit_code, Some(0));
    }

    #[tokio::test]
    async fn pty_sessions_can_be_resized_and_report_their_dimensions() {
        let manager = SessionManager::with_max_empty_yield(1_000);
        let output = manager
            .exec_command(pty_sleeper_request(20), 250)
            .await
            .unwrap();
        assert!(output.running);
        let session_id = output.session_id;
        manager.resize(session_id, 40, 120).unwrap();
        assert_eq!(manager.pty_size(session_id).unwrap(), (40, 120));
        manager.resize(session_id, 24, 80).unwrap();
        assert_eq!(manager.pty_size(session_id).unwrap(), (24, 80));
        manager.terminate(session_id).await;
    }

    #[tokio::test]
    async fn resize_rejects_pipe_sessions_and_non_positive_dimensions() {
        let manager = SessionManager::with_max_empty_yield(1_000);
        let output = manager
            .exec_command(sleeper_request(20), 250)
            .await
            .unwrap();
        let session_id = output.session_id;
        assert!(matches!(
            manager.resize(session_id, 24, 80),
            Err(ExecError::NotTty)
        ));
        assert!(matches!(
            manager.pty_size(session_id),
            Err(ExecError::NotTty)
        ));
        assert!(matches!(
            manager.resize(999_999, 0, 80),
            Err(ExecError::Resize(_))
        ));
        assert!(matches!(
            manager.resize(999_999, 24, 80),
            Err(ExecError::UnknownSession(999_999))
        ));
        manager.terminate(session_id).await;
    }

    #[tokio::test]
    async fn dropping_the_manager_terminates_a_live_pty_session() {
        let manager = SessionManager::with_max_empty_yield(1_000);
        let output = manager
            .exec_command(pty_sleeper_request(20), 250)
            .await
            .unwrap();
        assert!(
            output.running,
            "expected the pty sleeper to still be running"
        );
        // Dropping the manager must terminate the client and close the ConPTY without
        // blocking; the bounded wait inside `terminate_blocking` guards the close path.
        drop(manager);
    }

    #[tokio::test]
    async fn graceful_shutdown_terminates_children() {
        let manager = SessionManager::deterministic();
        let output = manager
            .exec_command(sleeper_request(20), 250)
            .await
            .unwrap();
        assert!(output.running);
        manager.terminate_all().await;
        assert_eq!(manager.len(), 0);
    }
}
