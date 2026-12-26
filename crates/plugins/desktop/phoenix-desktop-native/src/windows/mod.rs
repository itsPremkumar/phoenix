//! Windows backend built on the safe `xcap` capture and `enigo` input wrappers.
//!
//! Raw `Win32` work the wrappers do not cover is deliberately not implemented:
//! the repository ratchet forbids new `unsafe` sites while the equivalent FFI
//! still exists in `phoenix-computer`. Each affected operation returns a typed
//! [`phoenix_desktop_types::DesktopError::Unsupported`] instead.

mod accessibility;
mod capture;
mod hooks;
mod input;

use std::sync::atomic::AtomicU64;
use std::sync::Mutex;

use phoenix_desktop_types::{
    Capabilities, CaptureRequest, DesktopError, Driver, InputSignal, MonitorInfo, Observation,
    PointerState, Primitive, WindowInfo,
};
use tokio::sync::mpsc;

pub(crate) use accessibility::ElementSource;

/// The Windows implementation of the driver contracts.
#[derive(Debug)]
pub(crate) struct DesktopDriver {
    next_observation: AtomicU64,
    input: Mutex<Option<input::HeldState>>,
}

impl DesktopDriver {
    /// Create a driver with a fresh observation counter and no input state.
    pub(crate) fn new() -> Self {
        Self {
            next_observation: AtomicU64::new(1),
            input: Mutex::new(None),
        }
    }
}

impl Default for DesktopDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl Driver for DesktopDriver {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        capture::monitors()
    }

    fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
        capture::grab(&self.next_observation, &request)
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
        capture::foreground_window()
    }

    /// The pointer position is available but the button state is not.
    ///
    /// `enigo` exposes only the cursor location, and a [`PointerState`] with
    /// guessed button flags would make takeover decisions unsafe. The `Win32`
    /// key-state query needs an FFI boundary, so no state is reported until
    /// that boundary is approved.
    fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
        Ok(None)
    }

    fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
        input::perform(&self.input, primitive)
    }

    fn input_events(&self) -> mpsc::Receiver<InputSignal> {
        hooks::input_events()
    }

    fn capabilities(&self) -> Capabilities {
        // The HUD flag is not served by this driver: phoenix-desktop-hud owns
        // the overlay.
        Capabilities::CAPTURE
            .union(Capabilities::INPUT)
            .union(Capabilities::ACCESSIBILITY)
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::PoisonError;
    use std::time::{Duration, Instant};

    use enigo::{Coordinate, Enigo, Mouse, Settings};
    use phoenix_desktop_types::{
        CaptureRequest, DesktopError, Driver, InputSignal, MouseButton, Primitive, WindowInfo,
    };
    use serde::Deserialize;
    use thiserror::Error;
    use tokio::time::{sleep, timeout};

    use super::input::POINTER_LOCK;
    use super::{capture, DesktopDriver};

    /// Title of the one window the synthetic fixture opens.
    const FIXTURE_TITLE: &str = "Phoenix Synthetic Fixture";

    /// How long the fixture may take to open and focus its window.
    const WINDOW_DEADLINE: Duration = Duration::from_secs(30);

    /// How long one checkbox transition may take.
    const EFFECT_DEADLINE: Duration = Duration::from_secs(10);

    /// Poll interval while waiting on the fixture.
    const POLL_INTERVAL: Duration = Duration::from_millis(100);

    /// Time the fixture keeps running if the test dies before cleanup.
    const FIXTURE_LIFETIME_SECONDS: u32 = 120;

    /// How long the fixture may take to exit after the stop file appears.
    const STOP_DEADLINE: Duration = Duration::from_secs(10);

    /// Time allowed after an observed transition before it counts as final.
    const SETTLE_INTERVAL: Duration = Duration::from_millis(300);

    /// Accepted difference between requested and delivered pointer pixels.
    ///
    /// The OS rounds absolute coordinates and a person can move the physical
    /// pointer between two reads.
    const POINTER_TOLERANCE: i32 = 2;

    /// Suppresses the console window of the fixture's PowerShell host; the
    /// `WinForms` window of the fixture is unaffected.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// One rectangle the fixture reports in screen pixels.
    #[derive(Debug, Clone, Deserialize)]
    struct FixtureRect {
        /// Left edge in screen pixels.
        x: i32,
        /// Top edge in screen pixels.
        y: i32,
        /// Width in pixels.
        width: i32,
        /// Height in pixels.
        height: i32,
    }

    /// The fixture's own record of what changed in its window.
    #[derive(Debug, Clone, Deserialize)]
    struct FixtureState {
        /// Title of the fixture window.
        window_title: String,
        /// Whether the Wrap lines checkbox is checked.
        wrap_lines: bool,
        /// How many checkbox transitions the fixture has seen.
        wrap_changes: u32,
        /// How many times the fake Send button was clicked.
        send_clicks: u32,
        /// Horizontal position of the dragged panel.
        drag_x: i32,
        /// Screen rectangle of the Wrap lines checkbox.
        wrap_checkbox: FixtureRect,
    }

    /// Failures of the synthetic realtime acceptance case.
    #[derive(Debug, Error)]
    enum FixtureError {
        /// The fixture window never appeared and took focus.
        #[error("the fixture window `{0}` did not appear and take focus within the deadline")]
        WindowNotFocused(String),
        /// A fixture effect did not settle in time.
        #[error("the fixture did not reach `{expected}` within the deadline; last state: {last}")]
        EffectDeadline {
            /// What the test waited for.
            expected: String,
            /// The last state the fixture reported.
            last: String,
        },
        /// The fixture state file held invalid JSON.
        #[error("the fixture state file was not valid JSON: {0}")]
        StateJson(#[from] serde_json::Error),
        /// The fixture launcher script is missing.
        #[error("the synthetic fixture script is missing at {0}")]
        MissingScript(PathBuf),
        /// The pointer could not be read or moved.
        #[error("the pointer could not be read or moved: {0}")]
        Pointer(String),
        /// The fixture did not exit after being asked to.
        #[error("the fixture did not exit within the deadline after the stop file appeared")]
        StopDeadline,
        /// The fixture exited unsuccessfully.
        #[error("the fixture exited with {0}")]
        FixtureExit(String),
        /// A file operation failed.
        #[error(transparent)]
        Io(#[from] std::io::Error),
        /// The driver rejected an operation.
        #[error(transparent)]
        Desktop(#[from] DesktopError),
    }

    /// The running synthetic fixture and everything needed to clean it up.
    ///
    /// Dropping the guard restores the saved pointer position (best effort,
    /// logged when it fails) and stops the fixture process in bounded time, so
    /// an assertion failure never leaves either behind.
    #[derive(Debug)]
    struct Fixture {
        /// The PowerShell host, until it has been reaped.
        child: Option<Child>,
        /// Where the fixture writes its JSON state.
        state_path: PathBuf,
        /// Where the test asks the fixture to stop.
        stop_path: PathBuf,
        /// The pointer position to restore, when one was saved.
        pointer_origin: Option<(i32, i32)>,
    }

    impl Fixture {
        /// Start the fixture app in its own private temp directory.
        ///
        /// The directory is kept after the run so the fixture's JSON state
        /// remains inspectable as evidence; only the process is cleaned up.
        fn launch() -> Result<Self, FixtureError> {
            static NEXT_DIRECTORY: AtomicU32 = AtomicU32::new(0);
            let directory = std::env::temp_dir().join(format!(
                "phoenix-synthetic-fixture-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&directory)?;
            let state_path = directory.join("state.json");
            let stop_path = directory.join("stop");
            let script = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join("synthetic_app.ps1");
            if !script.is_file() {
                return Err(FixtureError::MissingScript(script));
            }
            let child = Command::new("powershell.exe")
                .arg("-NoProfile")
                .arg("-NonInteractive")
                .arg("-STA")
                .arg("-ExecutionPolicy")
                .arg("Bypass")
                .arg("-File")
                .arg(&script)
                .arg("-StatePath")
                .arg(&state_path)
                .arg("-StopPath")
                .arg(&stop_path)
                .arg("-LifetimeSeconds")
                .arg(FIXTURE_LIFETIME_SECONDS.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()?;
            Ok(Self {
                child: Some(child),
                state_path,
                stop_path,
                pointer_origin: None,
            })
        }

        /// Read the fixture's own state record.
        fn read_state(&self) -> Result<FixtureState, FixtureError> {
            let bytes = std::fs::read(&self.state_path)?;
            Ok(serde_json::from_slice(&bytes)?)
        }

        /// Wait until the fixture reports a state accepted by `accept`.
        ///
        /// A missing or half-written state file is retried: the fixture
        /// replaces it on every change.
        async fn wait_for_state(
            &self,
            expected: &str,
            deadline: Duration,
            mut accept: impl FnMut(&FixtureState) -> bool,
        ) -> Result<FixtureState, FixtureError> {
            let wait = async {
                loop {
                    match self.read_state() {
                        Ok(state) => {
                            if accept(&state) {
                                return Ok(state);
                            }
                        }
                        Err(FixtureError::Io(_) | FixtureError::StateJson(_)) => {}
                        Err(error) => return Err(error),
                    }
                    sleep(POLL_INTERVAL).await;
                }
            };
            if let Ok(result) = timeout(deadline, wait).await {
                result
            } else {
                let last = match self.read_state() {
                    Ok(state) => format!("{state:?}"),
                    Err(error) => format!("unreadable ({error})"),
                };
                Err(FixtureError::EffectDeadline {
                    expected: expected.to_string(),
                    last,
                })
            }
        }

        /// Save the pointer position so it is restored on every exit path.
        fn remember_pointer(&mut self) -> Result<(i32, i32), FixtureError> {
            let origin = pointer_location()?;
            self.pointer_origin = Some(origin);
            Ok(origin)
        }

        /// Restore the saved pointer position and report where it landed.
        fn restore_pointer(&mut self) -> Result<(i32, i32), FixtureError> {
            let Some((x, y)) = self.pointer_origin.take() else {
                return Err(FixtureError::Pointer(
                    "no pointer position was saved before restoring it".into(),
                ));
            };
            if let Err(error) = move_pointer(x, y) {
                self.pointer_origin = Some((x, y));
                return Err(error);
            }
            pointer_location()
        }

        /// Ask the fixture to close, wait for it, and return its final state.
        fn stop(&mut self) -> Result<FixtureState, FixtureError> {
            let final_state = self.read_state()?;
            std::fs::write(&self.stop_path, b"stop")?;
            let Some(mut child) = self.child.take() else {
                return Ok(final_state);
            };
            let deadline = Instant::now() + STOP_DEADLINE;
            loop {
                match child.try_wait()? {
                    Some(status) => {
                        if status.success() {
                            return Ok(final_state);
                        }
                        return Err(FixtureError::FixtureExit(status.to_string()));
                    }
                    None if Instant::now() >= deadline => {
                        if let Err(error) = child.kill() {
                            tracing::warn!(%error, "the fixture could not be killed");
                        }
                        child.wait()?;
                        return Err(FixtureError::StopDeadline);
                    }
                    None => std::thread::sleep(POLL_INTERVAL),
                }
            }
        }
        /// Best-effort pointer restoration for the drop guard.
        fn restore_pointer_best_effort(&mut self) {
            let Some((x, y)) = self.pointer_origin.take() else {
                return;
            };
            let restored = {
                let _guard = POINTER_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
                move_pointer(x, y)
            };
            if let Err(error) = restored {
                tracing::warn!(%error, "the pointer could not be restored after the fixture test");
            }
        }

        /// Best-effort fixture shutdown for the drop guard.
        fn stop_child_best_effort(&mut self) {
            if let Err(error) = std::fs::write(&self.stop_path, b"stop") {
                tracing::warn!(%error, "the fixture stop file could not be written");
            }
            if let Some(child) = self.child.take() {
                reap_child(child);
            }
        }
    }

    fn kill_and_reap(child: &mut Child) {
        if let Err(error) = child.kill() {
            tracing::warn!(%error, "the fixture could not be killed");
        }
        if let Err(error) = child.wait() {
            tracing::warn!(%error, "the fixture could not be reaped");
        }
    }

    fn reap_child(mut child: Child) {
        let deadline = Instant::now() + STOP_DEADLINE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(POLL_INTERVAL);
                }
                Ok(None) => {
                    kill_and_reap(&mut child);
                    break;
                }
                Err(error) => {
                    tracing::warn!(%error, "the fixture process state could not be read");
                    break;
                }
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.restore_pointer_best_effort();
            self.stop_child_best_effort();
        }
    }

    /// Wait until the fixture window exists and is the focused window.
    async fn wait_for_focused_window(deadline: Duration) -> Result<WindowInfo, FixtureError> {
        let wait = async {
            loop {
                match capture::foreground_window() {
                    Ok(Some(window)) if window.title == FIXTURE_TITLE => return Ok(window),
                    // A window that vanished while it was read is retried; the
                    // next poll sees the current desktop again.
                    Ok(_) | Err(DesktopError::Io(_)) => {}
                    Err(error) => return Err(error.into()),
                }
                sleep(POLL_INTERVAL).await;
            }
        };
        match timeout(deadline, wait).await {
            Ok(result) => result,
            Err(_) => Err(FixtureError::WindowNotFocused(FIXTURE_TITLE.to_string())),
        }
    }

    /// Titles of the windows the real driver enumerates.
    fn window_titles() -> Result<Vec<String>, FixtureError> {
        let mut titles = Vec::new();
        for candidate in capture::windows()? {
            match capture::window_info(&candidate) {
                Ok(info) => titles.push(info.title),
                // A window that closed during enumeration is expected on a
                // live desktop; only the fixture itself must be stable.
                Err(DesktopError::Io(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(titles)
    }

    /// Assert that a capture reports the fixture window as the active one.
    fn assert_capture_reports_the_fixture(driver: &DesktopDriver) -> Result<(), FixtureError> {
        // The observation carries the active window rather than a window
        // list, so the fixture is checked in both: as the captured active
        // window and in the driver's live window enumeration.
        let observation = driver.capture(CaptureRequest::default())?;
        let active = observation
            .active_window
            .as_ref()
            .ok_or_else(|| FixtureError::WindowNotFocused(FIXTURE_TITLE.to_string()))?;
        assert_eq!(
            active.title, FIXTURE_TITLE,
            "the capture must report the fixture as the active window"
        );
        assert!(
            observation
                .frame
                .as_ref()
                .is_some_and(|frame| frame.starts_with(b"BM")),
            "the capture must carry an encoded frame"
        );
        let titles = window_titles()?;
        assert!(
            titles.iter().any(|title| title == FIXTURE_TITLE),
            "the fixture window must appear in the driver's window list"
        );
        Ok(())
    }

    /// The current pointer position in the input backend's coordinate space.
    fn pointer_location() -> Result<(i32, i32), FixtureError> {
        let enigo = Enigo::new(&Settings::default()).map_err(|error| {
            FixtureError::Pointer(format!("the input backend is unavailable: {error}"))
        })?;
        enigo.location().map_err(|error| {
            FixtureError::Pointer(format!("the pointer location could not be read: {error}"))
        })
    }

    /// Move the pointer, used to restore the saved position.
    fn move_pointer(x: i32, y: i32) -> Result<(), FixtureError> {
        let mut enigo = Enigo::new(&Settings::default()).map_err(|error| {
            FixtureError::Pointer(format!("the input backend is unavailable: {error}"))
        })?;
        enigo.move_mouse(x, y, Coordinate::Abs).map_err(|error| {
            FixtureError::Pointer(format!("the pointer could not be moved: {error}"))
        })
    }

    /// Press and release the left button once through the driver.
    fn click_left(driver: &DesktopDriver) -> Result<(), DesktopError> {
        driver.perform(Primitive::Button {
            button: MouseButton::Left,
            pressed: true,
        })?;
        driver.perform(Primitive::Button {
            button: MouseButton::Left,
            pressed: false,
        })
    }

    /// Run one pointer transaction while holding the shared pointer lock.
    fn with_pointer<T>(
        operation: impl FnOnce() -> Result<T, FixtureError>,
    ) -> Result<T, FixtureError> {
        let _guard = POINTER_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        operation()
    }

    #[test]
    fn the_windows_driver_reports_its_capabilities() {
        let capabilities = DesktopDriver::new().capabilities();
        assert!(capabilities.capture());
        assert!(capabilities.input());
        assert!(capabilities.accessibility());
        assert!(
            !capabilities.hud(),
            "the overlay is a separate plugin, not this driver"
        );
    }

    #[test]
    fn the_pointer_state_is_not_guessed() -> Result<(), DesktopError> {
        assert!(DesktopDriver::new().pointer()?.is_none());
        Ok(())
    }

    #[test]
    fn the_foreground_window_query_is_typed() -> Result<(), DesktopError> {
        match capture::foreground_window() {
            Ok(Some(window)) => {
                assert!(window.focused);
                assert!(window.bounds.is_valid());
            }
            Ok(None) | Err(DesktopError::Unsupported(_)) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Drives the real Windows backend against the synthetic fixture window.
    ///
    /// The fixture reports its own control rectangle and its own effect
    /// counters, so the test never trusts the driver's return values as
    /// evidence of a change: it captures the desktop, clicks the checkbox at
    /// the reported coordinates, and asserts the fixture's independent JSON
    /// state flipped exactly once per click, then restored the pointer.
    ///
    /// Takeover: this driver has no takeover state machine (that lives in
    /// `phoenix-desktop-control`), and its low-level hook listener is not
    /// available in this build, so injected input cannot be mistaken for
    /// takeover here. The test still asserts the listener reports itself lost
    /// rather than producing any takeover signal.
    ///
    /// The case is only skipped (and then as an asserted typed error) when the
    /// session has no desktop at all, where the fixture cannot open a window.
    #[tokio::test]
    async fn the_synthetic_fixture_toggles_wrap_lines_exactly_once_per_click(
    ) -> Result<(), FixtureError> {
        // The fixture reports physical pixels; make this process physical too
        // so the injected pointer and the captured window bounds agree.
        enigo::set_dpi_awareness().map_err(|()| {
            FixtureError::Pointer("the test process could not become DPI aware".into())
        })?;

        match capture::monitors() {
            Ok(_) => {}
            Err(DesktopError::Unsupported(reason)) => {
                // No desktop: the fixture cannot open a window. The case is
                // unrun, but the bounded wait must still fail with its
                // documented typed error instead of hanging or passing.
                let _fixture = Fixture::launch()?;
                let window = wait_for_focused_window(Duration::from_secs(5)).await;
                let typed = matches!(
                    &window,
                    Err(FixtureError::WindowNotFocused(title)) if title == FIXTURE_TITLE
                ) || matches!(
                    &window,
                    Err(FixtureError::Desktop(DesktopError::Unsupported(_)))
                );
                assert!(
                    typed,
                    "a headless desktop must report a typed error, got {window:?} ({reason})"
                );
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        }

        let mut fixture = Fixture::launch()?;
        let window = wait_for_focused_window(WINDOW_DEADLINE).await?;
        assert!(window.focused, "the fixture window must be focused");

        let driver = DesktopDriver::new();
        assert_capture_reports_the_fixture(&driver)?;

        let baseline = fixture
            .wait_for_state("the initial fixture state", WINDOW_DEADLINE, |state| {
                state.wrap_checkbox.width > 0 && state.wrap_checkbox.height > 0
            })
            .await?;
        assert_eq!(baseline.window_title, FIXTURE_TITLE);
        assert!(
            !baseline.wrap_lines,
            "the fixture must start unchecked: {baseline:?}"
        );
        assert_eq!(
            baseline.wrap_changes, 0,
            "the fixture must start without transitions: {baseline:?}"
        );
        assert_eq!(
            baseline.send_clicks, 0,
            "the Send button must never be clicked: {baseline:?}"
        );
        assert_eq!(
            baseline.drag_x, 0,
            "the draggable panel must never be moved: {baseline:?}"
        );

        // The fixture owns the geometry: the checkbox center comes from its
        // state file, never from a hardcoded offset.
        let target_x =
            baseline.wrap_checkbox.x + baseline.wrap_checkbox.width.checked_div(2).unwrap_or(0);
        let target_y =
            baseline.wrap_checkbox.y + baseline.wrap_checkbox.height.checked_div(2).unwrap_or(0);
        assert!(
            window.bounds.contains(target_x, target_y),
            "the checkbox center ({target_x}, {target_y}) must lie inside the fixture window {:?}",
            window.bounds
        );

        let origin = fixture.remember_pointer()?;

        with_pointer(|| {
            driver.perform(Primitive::PointerMove {
                x: target_x,
                y: target_y,
            })?;
            let landed = pointer_location()?;
            // Never click unless the pointer is really over the fixture's
            // own control; a unit mismatch fails here instead.
            assert!(
                (landed.0 - target_x).abs() <= POINTER_TOLERANCE
                    && (landed.1 - target_y).abs() <= POINTER_TOLERANCE,
                "the injected pointer landed at {landed:?} instead of the checkbox ({target_x}, {target_y})"
            );
            click_left(&driver)?;
            Ok(())
        })?;

        let first = fixture
            .wait_for_state("the first Wrap lines toggle", EFFECT_DEADLINE, |state| {
                state.wrap_lines && state.wrap_changes == baseline.wrap_changes + 1
            })
            .await?;
        assert!(
            first.wrap_lines,
            "the first click must leave wrapping on: {first:?}"
        );
        sleep(SETTLE_INTERVAL).await;
        let settled_first = fixture.read_state()?;
        assert_eq!(
            settled_first.wrap_changes,
            baseline.wrap_changes + 1,
            "one click must produce exactly one transition: {settled_first:?}"
        );

        with_pointer(|| {
            driver.perform(Primitive::PointerMove {
                x: target_x,
                y: target_y,
            })?;
            click_left(&driver)?;
            Ok(())
        })?;

        let second = fixture
            .wait_for_state("the second Wrap lines toggle", EFFECT_DEADLINE, |state| {
                !state.wrap_lines && state.wrap_changes == baseline.wrap_changes + 2
            })
            .await?;
        assert!(
            !second.wrap_lines,
            "the second click must leave wrapping off: {second:?}"
        );
        sleep(SETTLE_INTERVAL).await;
        let settled_second = fixture.read_state()?;
        assert_eq!(
            settled_second.wrap_changes,
            baseline.wrap_changes + 2,
            "two clicks must produce exactly two transitions: {settled_second:?}"
        );
        assert_eq!(
            settled_second.send_clicks, 0,
            "the clicks must only reach the checkbox: {settled_second:?}"
        );
        assert_eq!(
            settled_second.drag_x, 0,
            "the clicks must not move the draggable panel: {settled_second:?}"
        );

        let restored = with_pointer(|| fixture.restore_pointer())?;
        assert!(
            (restored.0 - origin.0).abs() <= POINTER_TOLERANCE
                && (restored.1 - origin.1).abs() <= POINTER_TOLERANCE,
            "the pointer must be restored to {origin:?}, it landed at {restored:?}"
        );

        let final_state = fixture.stop()?;
        assert_eq!(
            final_state.wrap_changes,
            baseline.wrap_changes + 2,
            "the fixture must end with exactly two transitions: {final_state:?}"
        );
        assert!(
            !final_state.wrap_lines,
            "the second click must leave wrapping off: {final_state:?}"
        );

        let mut events = driver.input_events();
        assert!(
            matches!(events.recv().await, Some(InputSignal::ListenerLost { .. })),
            "the unavailable hook must report a lost listener, never a takeover signal"
        );
        Ok(())
    }
}
