//! Windows overlay window: a winit 0.30 event loop on a dedicated thread
//! feeding a softbuffer surface.
//!
//! The event loop owns the window; the [`HudSurface`] handle only posts
//! commands to it and waits bounded for their answers. One event loop exists
//! per process, so the handle is created once by the composing application.

use std::num::NonZeroU32;
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
use phoenix_desktop_types::hud::{Hud, HudEvent, HudScene};
use tokio::sync::mpsc;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::platform::windows::{EventLoopBuilderExtWindows, WindowAttributesExtWindows};
use winit::window::{Window, WindowLevel};

use super::events::EventSubscription;
use super::HideReport;
use crate::input::{click_action, map_key, HudKey, KeyState, ReviewButtons};
use crate::paint::paint;
use crate::render::{self, DrawCommand, LayoutOptions};

/// How long a HUD call waits for the window thread before failing.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// How long dropping the surface waits for the window thread to stop.
///
/// The event loop is asked to shut down first; when it is wedged (for example
/// blocked in a platform call), the thread is detached after this deadline
/// with an error log instead of hanging plugin deactivation forever.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the window thread waits for the platform to report a hide.
///
/// Windows emits no occlusion event for a hidden overlay, so this wait
/// normally elapses in full; it bounds the wait instead of hanging on it.
const HIDE_CONFIRM_TIMEOUT: Duration = Duration::from_millis(250);

/// How long opening the overlay waits for the window to exist.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Bit position of red in softbuffer's `0RGB` word.
const RED_SHIFT: u32 = 16;

/// Bit position of green in softbuffer's `0RGB` word.
const GREEN_SHIFT: u32 = 8;

/// One command the window thread executes.
enum SurfaceCommand {
    /// Replace the shown scene.
    Present {
        /// Desktop region the scene covers.
        bounds: Rect,
        /// Laid-out commands in surface pixels.
        commands: Vec<DrawCommand>,
        /// Review shown by the scene, if any.
        review_id: Option<u64>,
        /// Answer sent once the frame is presented.
        ack: SyncSender<Result<(), OverlayError>>,
    },
    /// Hide the window for a capture.
    Hide {
        /// Answer sent once the hide is requested (and confirmed if the
        /// platform reports it).
        ack: SyncSender<Result<HideReport, OverlayError>>,
    },
    /// Show the window again after a capture.
    Restore {
        /// Answer sent once the scene is presented again.
        ack: SyncSender<Result<(), OverlayError>>,
    },
    /// Stop the event loop.
    Shutdown,
}

/// Native HUD window backed by a winit event loop on its own thread.
pub struct HudSurface {
    proxy: Mutex<EventLoopProxy<SurfaceCommand>>,
    events: Arc<EventSubscription>,
    thread: Mutex<Option<WindowThread>>,
}

impl std::fmt::Debug for HudSurface {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("HudSurface").finish_non_exhaustive()
    }
}

impl HudSurface {
    /// Open the overlay window covering `bounds`.
    ///
    /// The window is created on a dedicated thread with its event loop, so
    /// this may be called from any thread. It starts hidden, click-through,
    /// undecorated, transparent and always on top; the first [`Hud::present`]
    /// shows it.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::Platform`] when `bounds` has no area, when the
    /// window thread cannot be started, when the event loop or window cannot
    /// be created (for example in a session without an interactive desktop),
    /// or when the window does not come up within the bounded startup wait.
    pub fn open(bounds: Rect) -> Result<Self, OverlayError> {
        if !bounds.is_valid() {
            return Err(OverlayError::Platform(format!(
                "the HUD window needs a non-empty bounds, got {bounds:?}"
            )));
        }
        let events = Arc::new(EventSubscription::default());
        let (startup_sender, startup) =
            sync_channel::<Result<EventLoopProxy<SurfaceCommand>, String>>(1);
        let thread_events = Arc::clone(&events);
        let (finished_sender, finished) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("phoenix-hud".into())
            .spawn(move || {
                run_window_thread(bounds, thread_events, startup_sender);
                if finished_sender.send(()).is_err() {
                    tracing::debug!("the HUD surface stopped waiting for the window thread");
                }
            })
            .map_err(|error| {
                OverlayError::Platform(format!("cannot spawn the HUD window thread: {error}"))
            })?;
        let thread = WindowThread { handle, finished };
        match startup.recv_timeout(STARTUP_TIMEOUT) {
            Ok(Ok(proxy)) => Ok(Self {
                proxy: Mutex::new(proxy),
                events,
                thread: Mutex::new(Some(thread)),
            }),
            Ok(Err(message)) => {
                if !thread.join(SHUTDOWN_TIMEOUT) {
                    tracing::error!(
                        "the HUD window thread did not stop after a startup failure; detaching it"
                    );
                }
                Err(OverlayError::Platform(message))
            }
            Err(RecvTimeoutError::Timeout) => Err(OverlayError::Platform(format!(
                "the HUD window did not come up within {STARTUP_TIMEOUT:?}"
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(OverlayError::Platform(
                "the HUD window thread stopped before the window came up".into(),
            )),
        }
    }

    /// Whether the window thread is still running.
    ///
    /// A surface whose thread has stopped can no longer present a scene or
    /// receive input; its remaining methods then fail with
    /// [`OverlayError::Platform`].
    #[must_use]
    pub fn is_running(&self) -> bool {
        lock(&self.thread)
            .as_ref()
            .is_some_and(WindowThread::is_running)
    }

    /// Hide the overlay for a capture and report what the platform confirmed.
    ///
    /// The window is made invisible before this returns; the bounded wait only
    /// adds the platform's occlusion report when there is one. See
    /// [`HideReport`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::Platform`] when the window thread does not
    /// answer in time or the frame cannot be cleared.
    pub fn hide_for_capture_reported(&self) -> Result<HideReport, OverlayError> {
        let (ack, wait) = sync_channel(1);
        self.send(SurfaceCommand::Hide { ack })?;
        wait_for(&wait, "hide")
    }

    /// Post one command to the window thread.
    fn send(&self, command: SurfaceCommand) -> Result<(), OverlayError> {
        lock(&self.proxy)
            .send_event(command)
            .map_err(|_| OverlayError::Platform("the HUD window is closed".into()))
    }
}

impl Hud for HudSurface {
    fn present(&self, scene: HudScene) -> Result<(), OverlayError> {
        let commands = render::layout_scene(&scene, LayoutOptions::default())?;
        let review_id = scene.context.review.as_ref().map(|prompt| prompt.review_id);
        let (ack, wait) = sync_channel(1);
        self.send(SurfaceCommand::Present {
            bounds: scene.bounds,
            commands,
            review_id,
            ack,
        })?;
        wait_for(&wait, "present")
    }

    fn events(&self) -> mpsc::Receiver<HudEvent> {
        // The first subscriber keeps the stream; a later call gets a closed
        // one. See the `events` module for the documented contract deviation.
        self.events.subscribe()
    }

    fn hide_for_capture(&self) -> Result<(), OverlayError> {
        let report = self.hide_for_capture_reported()?;
        tracing::debug!(
            platform_confirmed = report.platform_confirmed,
            "the HUD is hidden for a capture"
        );
        Ok(())
    }

    fn restore_after_capture(&self) -> Result<(), OverlayError> {
        let (ack, wait) = sync_channel(1);
        self.send(SurfaceCommand::Restore { ack })?;
        wait_for(&wait, "restore")
    }
}

/// Handle to the window thread, joined with a bounded wait.
struct WindowThread {
    /// The thread running the winit event loop.
    handle: JoinHandle<()>,
    /// Signals that the thread returned from the event loop.
    finished: std::sync::mpsc::Receiver<()>,
}

impl WindowThread {
    /// Whether the thread is still running.
    fn is_running(&self) -> bool {
        !self.handle.is_finished()
    }

    /// Wait up to `deadline` for the thread to stop.
    ///
    /// Returns `false` when the thread did not stop in time. The handle is
    /// then dropped - detaching the thread - so a wedged event loop can never
    /// hang the caller; the detached thread is reclaimed when the process
    /// exits.
    fn join(self, deadline: Duration) -> bool {
        match self.finished.recv_timeout(deadline) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                if self.handle.join().is_err() {
                    tracing::error!("the HUD window thread panicked");
                }
                true
            }
            Err(RecvTimeoutError::Timeout) => false,
        }
    }
}

impl Drop for HudSurface {
    fn drop(&mut self) {
        let proxy = self
            .proxy
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if proxy.send_event(SurfaceCommand::Shutdown).is_err() {
            tracing::debug!("the HUD window already stopped");
        }
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread {
            if !thread.join(SHUTDOWN_TIMEOUT) {
                tracing::error!(
                    deadline = ?SHUTDOWN_TIMEOUT,
                    "the HUD window thread did not stop within the shutdown deadline; detaching it"
                );
            }
        }
    }
}

/// Entry point of the window thread: build the event loop and run it.
fn run_window_thread(
    bounds: Rect,
    events: Arc<EventSubscription>,
    startup: SyncSender<Result<EventLoopProxy<SurfaceCommand>, String>>,
) {
    let mut builder = EventLoop::<SurfaceCommand>::with_user_event();
    // The event loop runs on this dedicated thread instead of the process
    // main thread; winit allows it explicitly on Windows.
    builder.with_any_thread(true);
    let event_loop = match builder.build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            if startup
                .send(Err(format!("cannot create the HUD event loop: {error}")))
                .is_err()
            {
                tracing::debug!("the HUD opener stopped waiting for startup");
            }
            return;
        }
    };
    let proxy = event_loop.create_proxy();
    let mut app = OverlayApp::new(bounds, events, startup, proxy);
    match event_loop.run_app(&mut app) {
        Ok(()) => {}
        Err(error) => tracing::error!(%error, "the HUD event loop stopped with an error"),
    }
}

/// Waits for one bounded command answer.
fn wait_for<T>(
    wait: &std::sync::mpsc::Receiver<Result<T, OverlayError>>,
    operation: &str,
) -> Result<T, OverlayError> {
    match wait.recv_timeout(COMMAND_TIMEOUT) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(OverlayError::Platform(format!(
            "the HUD window did not answer the {operation} request within {COMMAND_TIMEOUT:?}"
        ))),
        Err(RecvTimeoutError::Disconnected) => Err(OverlayError::Platform(format!(
            "the HUD window stopped while handling the {operation} request"
        ))),
    }
}

/// Lock a mutex, recovering the value if a previous holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Send one command answer, ignoring a caller that stopped waiting.
fn reply<T>(sender: &SyncSender<Result<T, OverlayError>>, result: Result<T, OverlayError>) {
    if sender.send(result).is_err() {
        tracing::debug!("the HUD caller stopped waiting for its answer");
    }
}

/// One scene waiting for its frame to be presented.
struct PendingPresent {
    /// Answer sent after the frame is presented.
    ack: SyncSender<Result<(), OverlayError>>,
    /// Window size the laid-out commands were computed for.
    expected: PhysicalSize<u32>,
}

/// One hide waiting for the platform's occlusion report or the deadline.
struct PendingHide {
    /// Answer sent when the wait ends.
    ack: SyncSender<Result<HideReport, OverlayError>>,
    /// Instant the bounded wait ends.
    deadline: Instant,
}

/// The event-loop half of the overlay.
struct OverlayApp {
    bounds: Rect,
    events: Arc<EventSubscription>,
    startup: Option<SyncSender<Result<EventLoopProxy<SurfaceCommand>, String>>>,
    startup_proxy: Option<EventLoopProxy<SurfaceCommand>>,
    window: Option<Arc<Window>>,
    context: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    commands: Vec<DrawCommand>,
    shown_review: Option<u64>,
    keys: KeyState,
    hidden: bool,
    visible: bool,
    cursor: Option<(f64, f64)>,
    started: Instant,
    pending_present: Option<PendingPresent>,
    pending_hide: Option<PendingHide>,
    pending_restore: Option<SyncSender<Result<(), OverlayError>>>,
}

impl OverlayApp {
    fn new(
        bounds: Rect,
        events: Arc<EventSubscription>,
        startup: SyncSender<Result<EventLoopProxy<SurfaceCommand>, String>>,
        proxy: EventLoopProxy<SurfaceCommand>,
    ) -> Self {
        Self {
            bounds,
            events,
            startup: Some(startup),
            startup_proxy: Some(proxy),
            window: None,
            context: None,
            surface: None,
            commands: Vec::new(),
            shown_review: None,
            keys: KeyState::default(),
            hidden: false,
            visible: false,
            cursor: None,
            started: Instant::now(),
            pending_present: None,
            pending_hide: None,
            pending_restore: None,
        }
    }

    /// Create the window and its drawing surface.
    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<(), OverlayError> {
        let attributes = Window::default_attributes()
            .with_title("Phoenix HUD")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            // winit has no no-activate attribute: start inactive and never
            // focus the window from this crate.
            .with_active(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(PhysicalSize::new(
                self.bounds.width.max(1),
                self.bounds.height.max(1),
            ))
            .with_position(PhysicalPosition::new(self.bounds.x, self.bounds.y))
            .with_skip_taskbar(true);
        let window = event_loop.create_window(attributes).map_err(|error| {
            OverlayError::Platform(format!("cannot create the HUD window: {error}"))
        })?;
        let window = Arc::new(window);
        let context = softbuffer::Context::new(Arc::clone(&window))
            .map_err(|error| OverlayError::Platform(format!("HUD drawing context: {error}")))?;
        let surface = softbuffer::Surface::new(&context, Arc::clone(&window))
            .map_err(|error| OverlayError::Platform(format!("HUD drawing surface: {error}")))?;
        if let Err(error) = window.set_cursor_hittest(false) {
            tracing::warn!(%error, "the HUD window cannot start click-through");
        }
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
        Ok(())
    }

    /// Hand the proxy to the opener, or stop when it stopped waiting.
    fn offer_startup(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(startup), Some(proxy)) = (self.startup.take(), self.startup_proxy.take()) else {
            return;
        };
        if startup.send(Ok(proxy)).is_err() {
            tracing::debug!("the HUD opener stopped waiting; closing the window");
            event_loop.exit();
        }
    }

    /// Tell the opener the window could not come up.
    fn fail_startup(&mut self, message: &str) {
        if let Some(startup) = self.startup.take() {
            if startup.send(Err(message.to_string())).is_err() {
                tracing::debug!("the HUD opener stopped waiting for startup");
            }
        }
    }

    /// Replace the shown scene and request its frame.
    fn present(
        &mut self,
        bounds: Rect,
        commands: Vec<DrawCommand>,
        review_id: Option<u64>,
        ack: SyncSender<Result<(), OverlayError>>,
    ) {
        self.supersede_present();
        self.bounds = bounds;
        self.commands = commands;
        self.shown_review = review_id;
        self.keys.review_id = review_id;
        let Some(window) = self.window.clone() else {
            reply(
                &ack,
                Err(OverlayError::Platform("the HUD window is gone".into())),
            );
            return;
        };
        apply_bounds(&window, bounds);
        // Interactive hit-testing only while a review prompt is shown, so the
        // Confirm and Cancel buttons can be clicked; click-through otherwise.
        if let Err(error) = window.set_cursor_hittest(review_id.is_some()) {
            tracing::warn!(%error, "the HUD window cannot change its hit-testing");
        }
        if self.hidden {
            // Keep the scene for the restore; nothing is drawn during a capture.
            reply(&ack, Ok(()));
            return;
        }
        if !self.visible {
            window.set_visible(true);
            self.visible = true;
        }
        self.pending_present = Some(PendingPresent {
            ack,
            expected: PhysicalSize::new(bounds.width.max(1), bounds.height.max(1)),
        });
        window.request_redraw();
    }

    /// Hide the window for a capture and arm the bounded platform wait.
    fn hide(&mut self, ack: SyncSender<Result<HideReport, OverlayError>>) {
        if self.hidden {
            reply(
                &ack,
                Ok(HideReport {
                    platform_confirmed: true,
                }),
            );
            return;
        }
        let Some(window) = self.window.clone() else {
            reply(
                &ack,
                Err(OverlayError::Platform("the HUD window is gone".into())),
            );
            return;
        };
        self.supersede_present();
        self.supersede_hide();
        // Clear the presented frame first: a restore must never show stale
        // content, and the empty frame is never visible because the window
        // hides immediately afterwards.
        let cleared = self.paint_frame(&[]);
        window.set_visible(false);
        self.visible = false;
        self.hidden = true;
        if let Err(error) = window.set_cursor_hittest(false) {
            tracing::warn!(%error, "the HUD window cannot disable hit-testing");
        }
        match cleared {
            Err(error) => reply(&ack, Err(error)),
            Ok(()) => {
                self.pending_hide = Some(PendingHide {
                    ack,
                    deadline: Instant::now() + HIDE_CONFIRM_TIMEOUT,
                });
            }
        }
    }

    /// Show the window again and repaint the stored scene.
    fn restore(&mut self, ack: SyncSender<Result<(), OverlayError>>) {
        if !self.hidden {
            reply(
                &ack,
                Err(OverlayError::Platform(
                    "restore requested before hide".into(),
                )),
            );
            return;
        }
        let Some(window) = self.window.clone() else {
            reply(
                &ack,
                Err(OverlayError::Platform("the HUD window is gone".into())),
            );
            return;
        };
        self.supersede_restore();
        window.set_visible(true);
        self.visible = true;
        self.hidden = false;
        if let Err(error) = window.set_cursor_hittest(self.shown_review.is_some()) {
            tracing::warn!(%error, "the HUD window cannot restore its hit-testing");
        }
        self.pending_restore = Some(ack);
        window.request_redraw();
    }

    /// Paint the stored commands into the window's buffer and present it.
    fn paint_current(&mut self) -> Result<(), OverlayError> {
        let commands = self.commands.clone();
        self.paint_frame(&commands)
    }

    /// Paint `commands` into the window's buffer and present it.
    fn paint_frame(&mut self, commands: &[DrawCommand]) -> Result<(), OverlayError> {
        let Some(window) = self.window.as_ref() else {
            return Err(OverlayError::Platform("the HUD window is gone".into()));
        };
        let size = window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Err(OverlayError::Platform(format!(
                "the HUD window has no drawable area ({}x{})",
                size.width, size.height
            )));
        };
        let Some(surface) = self.surface.as_mut() else {
            return Err(OverlayError::Platform(
                "the HUD drawing surface is gone".into(),
            ));
        };
        surface.resize(width, height).map_err(platform_error)?;
        let pixmap = paint(commands, size.width, size.height)?;
        let mut buffer = surface.buffer_mut().map_err(platform_error)?;
        for (destination, source) in buffer.iter_mut().zip(pixmap.pixels()) {
            // softbuffer expects 0RGB words; the pixmap alpha has nowhere to go.
            *destination = (u32::from(source.red()) << RED_SHIFT)
                | (u32::from(source.green()) << GREEN_SHIFT)
                | u32::from(source.blue());
        }
        buffer.present().map_err(platform_error)
    }

    /// Handle a `RedrawRequested` event.
    fn redraw(&mut self) {
        if self.hidden {
            self.complete_present(Ok(()));
            self.complete_restore(Ok(()));
            return;
        }
        if let Some(pending) = &self.pending_present {
            if self
                .window
                .as_ref()
                .is_some_and(|window| window.inner_size() != pending.expected)
            {
                // Wait for the resize to land; `resized` requests the redraw again.
                return;
            }
        }
        match self.paint_current() {
            Ok(()) => {
                self.complete_present(Ok(()));
                self.complete_restore(Ok(()));
            }
            Err(error) => {
                let message = error.to_string();
                self.complete_present(Err(OverlayError::Platform(message.clone())));
                self.complete_restore(Err(OverlayError::Platform(message)));
            }
        }
    }

    /// Handle a `Resized` event.
    fn resized(&mut self) {
        if let Some(pending) = &self.pending_present {
            if let Some(window) = &self.window {
                if window.inner_size() == pending.expected {
                    window.request_redraw();
                }
            }
        }
    }

    /// Handle a real key press: no synthetic event may reach the mapping.
    fn keyboard(&mut self, event: &KeyEvent, is_synthetic: bool) {
        if is_synthetic || event.state != ElementState::Pressed || event.repeat {
            return;
        }
        let key = match &event.logical_key {
            Key::Named(NamedKey::Enter) => HudKey::Enter,
            Key::Named(NamedKey::Escape) => HudKey::Escape,
            _ => return,
        };
        let at_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (action, state) = map_key(key, at_ms, self.keys);
        self.keys = state;
        if let Some(event) = action.event() {
            self.emit(event);
        }
    }

    /// Handle a left click on the review buttons.
    fn click(&mut self) {
        let Some(review_id) = self.shown_review else {
            return;
        };
        let Some(card) = render::review_card(self.bounds) else {
            return;
        };
        let Some((x, y)) = self.cursor else {
            return;
        };
        let buttons = ReviewButtons::layout(card);
        if let Some(button) = buttons.hit_test(x, y) {
            if let Some(event) = click_action(button, Some(review_id)) {
                self.emit(event);
            }
        }
    }

    /// Send one event to the current subscriber, if any.
    ///
    /// Delivery is non-blocking: the bounded channel applies backpressure to
    /// the consumer, while the subscription keeps one slot for a stop and
    /// collapses repeated review decisions (see [`super::events`]).
    fn emit(&self, event: HudEvent) {
        self.events.deliver(event);
    }

    /// Finish a pending present with `result`.
    fn complete_present(&mut self, result: Result<(), OverlayError>) {
        if let Some(pending) = self.pending_present.take() {
            reply(&pending.ack, result);
        }
    }

    /// Finish a pending restore with `result`.
    fn complete_restore(&mut self, result: Result<(), OverlayError>) {
        if let Some(ack) = self.pending_restore.take() {
            reply(&ack, result);
        }
    }

    /// Finish a pending hide with the platform report.
    fn complete_hide(&mut self, platform_confirmed: bool) {
        if let Some(pending) = self.pending_hide.take() {
            reply(&pending.ack, Ok(HideReport { platform_confirmed }));
        }
    }

    /// Fail every pending answer because the surface is going away.
    fn fail_pending(&mut self, message: &str) {
        self.complete_present(Err(OverlayError::Platform(message.into())));
        self.complete_restore(Err(OverlayError::Platform(message.into())));
        if let Some(pending) = self.pending_hide.take() {
            reply(&pending.ack, Err(OverlayError::Platform(message.into())));
        }
    }

    /// Fail a pending present because a newer scene arrived.
    fn supersede_present(&mut self) {
        if let Some(pending) = self.pending_present.take() {
            reply(
                &pending.ack,
                Err(OverlayError::Platform(
                    "a newer HUD scene replaced the pending one".into(),
                )),
            );
        }
    }

    /// Fail a pending hide because a newer hide arrived.
    fn supersede_hide(&mut self) {
        if let Some(pending) = self.pending_hide.take() {
            reply(
                &pending.ack,
                Err(OverlayError::Platform(
                    "a newer hide replaced the pending one".into(),
                )),
            );
        }
    }

    /// Fail a pending restore because a newer restore arrived.
    fn supersede_restore(&mut self) {
        if let Some(ack) = self.pending_restore.take() {
            reply(
                &ack,
                Err(OverlayError::Platform(
                    "a newer restore replaced the pending one".into(),
                )),
            );
        }
    }

    /// The window was destroyed: no further drawing is possible.
    fn destroyed(&mut self) {
        self.window = None;
        self.surface = None;
        self.context = None;
        self.visible = false;
        self.fail_pending("the HUD window was destroyed");
    }
}

impl ApplicationHandler<SurfaceCommand> for OverlayApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        match self.open_window(event_loop) {
            Ok(()) => self.offer_startup(event_loop),
            Err(error) => {
                tracing::error!(%error, "the HUD window could not be opened");
                self.fail_startup(&error.to_string());
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, command: SurfaceCommand) {
        match command {
            SurfaceCommand::Present {
                bounds,
                commands,
                review_id,
                ack,
            } => self.present(bounds, commands, review_id, ack),
            SurfaceCommand::Hide { ack } => self.hide(ack),
            SurfaceCommand::Restore { ack } => self.restore(ack),
            SurfaceCommand::Shutdown => {
                self.fail_pending("the HUD window is shutting down");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::Resized(_) => self.resized(),
            WindowEvent::ScaleFactorChanged {
                mut inner_size_writer,
                ..
            } => {
                // The overlay covers a physical-desktop rectangle, so a DPI
                // change must not rescale its physical size.
                let size = PhysicalSize::new(self.bounds.width.max(1), self.bounds.height.max(1));
                if let Err(error) = inner_size_writer.request_inner_size(size) {
                    tracing::warn!(%error, "the HUD window cannot keep its physical size across a DPI change");
                }
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x, position.y));
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.click(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => self.keyboard(&event, is_synthetic),
            WindowEvent::Occluded(true) => self.complete_hide(true),
            WindowEvent::Destroyed => self.destroyed(),
            // The overlay's lifetime belongs to the control session; a close
            // request from the window manager is not obeyed here.
            WindowEvent::CloseRequested => {
                tracing::debug!("ignoring a close request: the control session owns the HUD");
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(deadline) = self.pending_hide.as_ref().map(|pending| pending.deadline) else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        if Instant::now() >= deadline {
            self.complete_hide(false);
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        }
    }
}

/// Position and size the window on the scene bounds.
fn apply_bounds(window: &Window, bounds: Rect) {
    let target = PhysicalPosition::new(bounds.x, bounds.y);
    let position_matches = matches!(window.outer_position(), Ok(current) if current == target);
    if !position_matches {
        window.set_outer_position(target);
    }
    let size = PhysicalSize::new(bounds.width.max(1), bounds.height.max(1));
    if window.inner_size() != size {
        if let Some(applied) = window.request_inner_size(size) {
            tracing::debug!(?applied, "the HUD window resized immediately");
        } else {
            tracing::debug!("the HUD window resize is pending");
        }
    }
}

/// Map a platform failure into the overlay's typed error.
fn platform_error(error: impl std::fmt::Display) -> OverlayError {
    OverlayError::Platform(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::{WindowThread, SHUTDOWN_TIMEOUT};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_finished_window_thread_is_joined() {
        let (finished_sender, finished) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            if let Err(error) = finished_sender.send(()) {
                tracing::debug!(%error, "the test finished signal was not received");
            }
        });
        let thread = WindowThread { handle, finished };
        assert!(thread.join(SHUTDOWN_TIMEOUT));
    }

    #[test]
    fn a_wedged_window_thread_is_detached_at_the_deadline() -> TestResult {
        let (finished_sender, finished) = mpsc::channel();
        let (release_sender, release) = mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            // A wedged worker: it only stops when the test releases it.
            if release.recv().is_err() {
                return;
            }
            if let Err(error) = finished_sender.send(()) {
                tracing::debug!(%error, "the test finished signal was not received");
            }
        });
        let thread = WindowThread { handle, finished };
        let started = Instant::now();
        assert!(!thread.join(Duration::from_millis(20)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the bounded join took {:?}",
            started.elapsed()
        );
        // The handle was detached; release the worker so it does not linger.
        release_sender.send(())?;
        Ok(())
    }
}
