//! The production backend: one `computer-use serve` child per session.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::backend::{ActionResult, CapabilityState, DesktopBackend, DoctorReport, Observation};
use crate::error::ComputerError;
use crate::policy::{ActionPolicy, ComputerAction, Target};
use crate::protocol::{Request, RequestAction, Response};
use crate::session::{
    bound_screenshot, bound_tree, secure_elements, Limits, SessionClock, MAX_REQUEST_BYTES,
};

/// One running driver process and its protocol pipes.
#[derive(Debug)]
struct NativeSession {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
    closed: bool,
    next_id: u64,
    clock: SessionClock,
    /// Password-field indices from the most recent observation.
    secure: BTreeSet<u64>,
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        self.stdin = None;
        if !self.closed {
            if let Err(error) = self.child.kill() {
                tracing::debug!(%error, "computer-use child already exited");
            }
        }
        if let Err(error) = self.child.wait() {
            tracing::debug!(%error, "computer-use child could not be reaped");
        }
    }
}

impl NativeSession {
    fn request(
        &mut self,
        action: RequestAction,
        limits: &Limits,
    ) -> Result<Response, ComputerError> {
        if self.closed {
            return Err(ComputerError::SessionClosed);
        }
        if self.clock.is_expired(Instant::now()) {
            self.close();
            return Err(ComputerError::SessionClosed);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut line = serde_json::to_vec(&Request::new(id, action)).map_err(|error| {
            ComputerError::Protocol {
                reason: error.to_string(),
            }
        })?;
        line.push(b'\n');
        if line.len() > MAX_REQUEST_BYTES {
            return Err(ComputerError::InvalidArguments {
                reason: format!(
                    "the serialized request is {} bytes; the limit is {MAX_REQUEST_BYTES}",
                    line.len()
                ),
            });
        }
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(ComputerError::SessionClosed);
        };
        let Some(stdout) = self.stdout.as_mut() else {
            return Err(ComputerError::SessionClosed);
        };
        let outcome = round_trip(
            &mut self.child,
            stdin,
            stdout,
            &line,
            limits.max_response_bytes(),
            limits.per_action_deadline,
        );
        match outcome {
            Ok(bytes) => {
                self.clock.record(Instant::now());
                match serde_json::from_slice::<Response>(&bytes) {
                    Ok(response) => {
                        if response.id.is_some_and(|response_id| response_id != id) {
                            self.closed = true;
                            return Err(ComputerError::Protocol {
                                reason: format!(
                                    "the driver answered request {id} with a different id"
                                ),
                            });
                        }
                        Ok(response)
                    }
                    Err(error) => {
                        self.closed = true;
                        Err(ComputerError::Protocol {
                            reason: error.to_string(),
                        })
                    }
                }
            }
            Err(error) => {
                if error.closes_session() {
                    self.close();
                }
                Err(error)
            }
        }
    }

    /// Kill the driver and close the pipes. Safe to call twice.
    fn close(&mut self) {
        self.closed = true;
        self.stdin = None;
        if let Err(error) = self.child.kill() {
            tracing::debug!(%error, "computer-use child already exited");
        }
        if let Err(error) = self.child.wait() {
            tracing::debug!(%error, "computer-use child could not be reaped");
        }
    }
}

/// A `computer-use` process driven over newline-delimited JSON.
#[derive(Debug)]
pub struct NativeBackend {
    session: Mutex<NativeSession>,
    policy: ActionPolicy,
    limits: Limits,
}

impl NativeBackend {
    /// Start `computer-use serve` for one session.
    ///
    /// # Errors
    ///
    /// Returns [`ComputerError::NotInstalled`] when `binary` is not a file and
    /// [`ComputerError::Spawn`] when the process cannot be started.
    pub fn spawn(
        binary: &Path,
        policy: &ActionPolicy,
        limits: &Limits,
    ) -> Result<Self, ComputerError> {
        if !binary.is_file() {
            return Err(ComputerError::NotInstalled {
                binary: binary.display().to_string(),
            });
        }
        let mut child = Command::new(binary)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| ComputerError::Spawn {
                reason: format!("{}: {error}", binary.display()),
            })?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().map(BufReader::new);
        Ok(Self {
            session: Mutex::new(NativeSession {
                child,
                stdin,
                stdout,
                closed: false,
                next_id: 0,
                clock: SessionClock::new(limits.session_idle_timeout, Instant::now()),
                secure: BTreeSet::new(),
            }),
            policy: policy.clone(),
            limits: limits.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, NativeSession> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn request(&self, action: RequestAction) -> Result<Response, ComputerError> {
        self.lock().request(action, &self.limits)
    }
}

impl DesktopBackend for NativeBackend {
    fn doctor(&self) -> Result<DoctorReport, ComputerError> {
        let response = self.request(RequestAction::Doctor)?.into_result()?;
        let permissions_ok = response.permissions_ok.unwrap_or(false);
        Ok(DoctorReport {
            state: if permissions_ok {
                CapabilityState::Available
            } else {
                CapabilityState::PermissionDenied
            },
            permissions_ok,
            accessibility: response.accessibility,
            missing: response.missing.unwrap_or_default(),
            fixes: response.fixes.or(response.fix).unwrap_or_default(),
            text: response.text,
            identity: response.identity,
            note: response.note,
        })
    }

    fn observe(&self, target: &Target) -> Result<Observation, ComputerError> {
        self.policy.check_observe(target)?;
        let state = self
            .request(RequestAction::observe(target))?
            .into_result()?;
        let secure = secure_elements(state.tree.as_deref().unwrap_or_default());
        let (screenshot_response, screenshot_note) = if target.include_screenshot {
            let response = self
                .request(RequestAction::screenshot(target))?
                .into_result()?;
            (Some(response), None)
        } else {
            (None, None)
        };
        {
            let mut session = self.lock();
            session.secure.clone_from(&secure);
        }
        let tree = bound_tree(
            state.tree.as_deref().unwrap_or_default(),
            self.limits.max_tree_nodes,
            self.limits.max_tree_depth,
        );
        let (screenshot, screenshot_note) = match screenshot_response {
            Some(response) => {
                let (shot, note) = bound_screenshot(
                    response.data.as_deref(),
                    response.content_width,
                    response.content_height,
                    response.capture_source.as_deref(),
                    self.limits.max_screenshot_bytes,
                );
                (shot, note.or(screenshot_note))
            }
            None => (None, screenshot_note),
        };
        Ok(Observation {
            app: target.app.clone(),
            window: target.window.clone(),
            frontmost_app: state.frontmost_app,
            frontmost_window: state.frontmost_window,
            platform: state.platform,
            source: state.source,
            tree,
            screenshot,
            screenshot_note,
            secure_elements: secure,
            displays: state.displays.unwrap_or_default(),
            pid: state.pid,
            window_id: state.window_id,
            note: state.note,
        })
    }

    fn act(&self, action: &ComputerAction) -> Result<ActionResult, ComputerError> {
        let secure = self.lock().secure.clone();
        self.policy.check_action(action, &secure, Instant::now())?;
        let verb = action.verb.name();
        let response = self
            .request(RequestAction::from_action(action))?
            .into_result()?;
        let tree = response.tree.map(|tree| {
            bound_tree(
                &tree,
                self.limits.max_tree_nodes,
                self.limits.max_tree_depth,
            )
        });
        Ok(ActionResult {
            action: verb.to_owned(),
            app: action.target.app.clone(),
            ok: true,
            waited_ms: response.waited_ms,
            tree,
            note: response.note,
        })
    }
}

/// Why one protocol line could not be produced.
#[derive(Debug)]
enum LineError {
    Io(std::io::Error),
    TooLarge,
}

/// Write one request and read one bounded response line, under a deadline.
///
/// The write and read run on a scoped thread so the deadline is enforced even
/// when the driver is wedged; on expiry only this child is killed, which closes
/// the pipes and unblocks the thread before it is joined.
fn round_trip(
    child: &mut Child,
    stdin: &mut ChildStdin,
    stdout: &mut BufReader<ChildStdout>,
    line: &[u8],
    max_response_bytes: usize,
    deadline: Duration,
) -> Result<Vec<u8>, ComputerError> {
    let (sender, receiver) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let outcome = write_request(stdin, line)
                .and_then(|()| read_bounded_line(stdout, max_response_bytes));
            if sender.send(outcome).is_err() {
                // The caller stopped waiting on the deadline; nothing to report.
            }
        });
        match receiver.recv_timeout(deadline) {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(LineError::TooLarge)) => {
                kill_child(child);
                Err(ComputerError::ResponseTooLarge {
                    limit_bytes: max_response_bytes,
                })
            }
            Ok(Err(LineError::Io(error))) => match child.try_wait() {
                Ok(Some(status)) => Err(ComputerError::ProcessExited {
                    status: status.to_string(),
                }),
                Ok(None) => Err(ComputerError::Protocol {
                    reason: error.to_string(),
                }),
                Err(wait_error) => Err(ComputerError::Protocol {
                    reason: format!("{error}; the process state is unknown: {wait_error}"),
                }),
            },
            Err(RecvTimeoutError::Timeout) => {
                kill_child(child);
                Err(ComputerError::Timeout {
                    deadline_ms: u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX),
                })
            }
            Err(RecvTimeoutError::Disconnected) => {
                kill_child(child);
                Err(ComputerError::Protocol {
                    reason: "the response reader stopped without an answer".into(),
                })
            }
        }
    })
}

fn kill_child(child: &mut Child) {
    if let Err(error) = child.kill() {
        tracing::debug!(%error, "computer-use child already exited");
    }
    if let Err(error) = child.wait() {
        tracing::debug!(%error, "computer-use child could not be reaped");
    }
}

fn write_request(stdin: &mut ChildStdin, line: &[u8]) -> Result<(), LineError> {
    stdin.write_all(line).map_err(LineError::Io)?;
    stdin.flush().map_err(LineError::Io)
}

/// Read one newline-terminated line without ever buffering more than `limit`.
fn read_bounded_line<R: BufRead>(reader: &mut R, limit: usize) -> Result<Vec<u8>, LineError> {
    let mut out = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(LineError::Io)?;
        if available.is_empty() {
            return if out.is_empty() {
                Err(LineError::Io(std::io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "the driver closed its output before answering",
                )))
            } else {
                Ok(out)
            };
        }
        if let Some(position) = available.iter().position(|byte| *byte == b'\n') {
            if let Some((head, _)) = available.split_at_checked(position) {
                out.extend_from_slice(head);
            }
            reader.consume(position.saturating_add(1));
            return Ok(out);
        }
        let length = available.len();
        if out.len().saturating_add(length) > limit {
            return Err(LineError::TooLarge);
        }
        out.extend_from_slice(available);
        reader.consume(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::ActionVerb;
    use std::path::PathBuf;

    fn installed_binary() -> Option<PathBuf> {
        let local = std::env::var_os("LOCALAPPDATA")?;
        let binary = PathBuf::from(local)
            .join("phoenix")
            .join("computer-use")
            .join("0.3.2")
            .join(format!("computer-use{}", std::env::consts::EXE_SUFFIX));
        binary.is_file().then_some(binary)
    }

    fn backend_with_child(child: Child, deadline: Duration) -> NativeBackend {
        let mut child = child;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().map(BufReader::new);
        NativeBackend {
            session: Mutex::new(NativeSession {
                child,
                stdin,
                stdout,
                closed: false,
                next_id: 0,
                clock: SessionClock::new(None, Instant::now()),
                secure: BTreeSet::new(),
            }),
            policy: ActionPolicy::default(),
            limits: Limits {
                per_action_deadline: deadline,
                ..Limits::default()
            },
        }
    }

    #[test]
    fn one_bounded_line_is_read_without_the_newline() {
        let input = b"{\"ok\":true}\nnext".to_vec();
        let mut reader = BufReader::new(input.as_slice());
        assert_eq!(
            read_bounded_line(&mut reader, 1024).unwrap(),
            b"{\"ok\":true}"
        );
        assert_eq!(read_bounded_line(&mut reader, 1024).unwrap(), b"next");
    }

    #[test]
    fn a_line_over_the_bound_is_refused_before_it_is_buffered() {
        let input = vec![b'x'; 4096];
        let mut reader = BufReader::new(input.as_slice());
        assert!(matches!(
            read_bounded_line(&mut reader, 128),
            Err(LineError::TooLarge)
        ));
    }

    #[test]
    fn eof_without_an_answer_is_an_io_error() {
        let input: Vec<u8> = Vec::new();
        let mut reader = BufReader::new(input.as_slice());
        assert!(matches!(
            read_bounded_line(&mut reader, 128),
            Err(LineError::Io(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_hung_child_is_killed_at_the_deadline_and_the_session_closes() {
        let child = match Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                println!("UNRUN: powershell could not be started: {error}");
                return;
            }
        };
        let backend = backend_with_child(child, Duration::from_millis(300));
        let started = Instant::now();
        let outcome = backend.doctor();
        assert!(matches!(outcome, Err(ComputerError::Timeout { .. })));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the deadline must return promptly, not after the child's sleep"
        );
        assert!(
            backend.lock().closed,
            "the session is closed after a timeout"
        );
        assert!(matches!(
            backend.doctor(),
            Err(ComputerError::SessionClosed)
        ));
    }

    #[test]
    fn native_doctor_reports_permissions_when_the_binary_is_installed() {
        let Some(binary) = installed_binary() else {
            println!("UNRUN: computer-use 0.3.2 is not installed on this host");
            return;
        };
        let policy = ActionPolicy::new(vec!["explorer.exe".into()], 10);
        let backend = NativeBackend::spawn(&binary, &policy, &Limits::default()).unwrap();
        let report = backend.doctor().unwrap();
        assert!(
            report.state == CapabilityState::Available
                || report.state == CapabilityState::PermissionDenied,
            "unexpected doctor state {:?}",
            report.state
        );
        assert!(report.note.is_some() || report.text.is_some());
    }

    #[test]
    fn a_session_closes_on_drop() {
        let Some(binary) = installed_binary() else {
            println!("UNRUN: computer-use 0.3.2 is not installed on this host");
            return;
        };
        let backend =
            NativeBackend::spawn(&binary, &ActionPolicy::default(), &Limits::default()).unwrap();
        let started = Instant::now();
        drop(backend);
        // Drop kills and waits for the child, so a prompt return means the
        // process was reaped rather than left behind.
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_request_never_exceeds_the_request_bound() {
        let oversized = ActionVerb::Type {
            text: "x".repeat(MAX_REQUEST_BYTES),
            element: None,
        };
        let action = ComputerAction::new(Target::new("notepad.exe"), oversized);
        // The verb itself is bounded at 64 KiB, well below the request bound;
        // the serialized envelope check is the second line of defense.
        assert!(action.validate().is_err());
    }
}
