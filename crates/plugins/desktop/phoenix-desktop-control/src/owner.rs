//! The single action owner: one serialized command loop per desktop session.
//!
//! Every action goes through one queue owned by one task, so no two driver
//! operations ever overlap. The owner validates observation envelopes, applies
//! the safety policy and repeat guard, parks destructive actions for local
//! review, tracks held inputs and releases them on stop or takeover.
//!
//! Rate limiting is a token bucket sized by
//! [`SafetyPolicy::max_actions_per_second`]: every executed action (a
//! confirmed review action included) costs one token, tokens refill by elapsed
//! time, and an empty bucket refuses the action instead of queueing it.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use phoenix_desktop_types::{
    Accessibility, Action, CaptureRequest, ControlError, CoordinateMapper, DesktopError, Driver,
    Envelope, Hud, HudContext, HudEvent, HudScene, MonitorInfo, MouseButton, NormPoint,
    Observation, ObservationId, ObservedElement, OverlayError, OverlayShape, Primitive, Rect,
    ReviewPrompt, SafetyPolicy, SessionState, Status, Target, Update, WindowInfo,
};
use phoenix_storage_facade::desktop::APPROVAL_CANCELLED;
use phoenix_storage_facade::DesktopRepository;
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::gate::RepeatGuard;
use crate::records::{
    RecordsHealth, SessionRecords, ACTION_OUTCOME_CANCELLED, ACTION_OUTCOME_EXECUTED,
    ACTION_OUTCOME_INTERRUPTED, ACTION_OUTCOME_REFUSED, SYSTEM_PRINCIPAL,
};
use crate::review::Pending;
use crate::{MAX_ANNOTATION_SHAPES, MAX_ANNOTATION_TEXT_CHARS};

/// Commands the control handle sends to the owner task.
#[derive(Debug)]
enum Command {
    /// Capture a fresh observation and answer with it.
    Capture {
        /// Where the observation is delivered.
        reply: oneshot::Sender<Result<Observation, ControlError>>,
    },
    /// Execute one validated action against the observation it was planned on.
    Submit {
        /// The action to execute.
        action: Action,
        /// Observation metadata the envelope was validated against.
        ///
        /// Frame bytes are stripped before queueing: the owner re-captures
        /// before acting and never needs the pixels. Boxed so one queued
        /// submission stays small next to the other commands.
        baseline: Box<Observation>,
        /// Resolved element target, when the action addresses one.
        binding: Option<ElementBinding>,
    },
    /// Resume a paused session.
    Resume {
        /// Where the transition result is delivered.
        reply: oneshot::Sender<Result<(), ControlError>>,
    },
    /// Record one HUD annotation batch.
    Annotate {
        /// Annotation shapes as the HUD draws them.
        shapes: Vec<OverlayShape>,
        /// Where the write result is delivered.
        reply: oneshot::Sender<Result<(), ControlError>>,
    },
}

/// The observation metadata a queued submission carries.
///
/// The owner validates the envelope against the id and re-captures before
/// acting, and the coordinate mapping only needs bounds, monitors and the
/// focused window, so the frame bytes are dropped here - the queue must never
/// hold a full frame. Every other field is preserved for that validation.
fn command_baseline(observation: &Observation) -> Observation {
    Observation {
        id: observation.id,
        at_ms: observation.at_ms,
        monitors: observation.monitors.clone(),
        bounds: observation.bounds,
        frame: None,
        pointer: observation.pointer,
        active_window: observation.active_window.clone(),
    }
}

/// State shared between every handle and the owner task.
#[derive(Debug)]
pub(crate) struct Shared {
    /// Externally visible session status, written only by the owner.
    status: Mutex<Status>,
    /// Most recent observation, written only by the owner.
    latest: Mutex<Option<Observation>>,
    /// Element identities of the last issued `computer_observe` sentinel.
    issued: Mutex<Option<IssuedSnapshot>>,
    /// Kill-switch signal.
    stop: StopSignal,
    /// Physical-takeover signal.
    pause: Signal,
    /// Sticky flag: the system input listener was lost.
    listener_lost: AtomicBool,
    /// Pointer deadband that counts as physical takeover.
    takeover_deadband_px: i32,
}

impl Shared {
    /// Build the shared state of a session that starts [`SessionState::Active`].
    fn new(takeover_deadband_px: i32) -> Self {
        Self {
            status: Mutex::new(Status {
                state: SessionState::Active,
                revision: 1,
                review_id: None,
            }),
            latest: Mutex::new(None),
            issued: Mutex::new(None),
            stop: StopSignal::default(),
            pause: Signal::default(),
            listener_lost: AtomicBool::new(false),
            takeover_deadband_px,
        }
    }

    /// Mark the input listener as lost for the rest of the session.
    ///
    /// The flag is sticky and never cleared: only restarting the desktop
    /// session can establish a healthy listener again.
    pub(crate) fn mark_listener_lost(&self) {
        self.listener_lost.store(true, Ordering::SeqCst);
    }

    /// True once the input listener was lost.
    pub(crate) fn listener_lost(&self) -> bool {
        self.listener_lost.load(Ordering::SeqCst)
    }

    /// Snapshot the current status.
    fn status(&self) -> Status {
        *lock(&self.status)
    }

    /// Apply a state transition, bumping the revision.
    pub(crate) fn transition(&self, next: SessionState) -> Result<(), ControlError> {
        lock(&self.status).transition(next)
    }

    /// Enter [`SessionState::Reviewing`] and return the assigned review id.
    pub(crate) fn enter_review(&self) -> Result<u64, ControlError> {
        let mut status = lock(&self.status);
        status.transition(SessionState::Reviewing)?;
        if let Some(review_id) = status.review_id {
            Ok(review_id)
        } else {
            // Defensive: never park without the id a confirm must carry.
            status.transition(SessionState::Active)?;
            Err(ControlError::InvalidRequest(
                "review id was not assigned".into(),
            ))
        }
    }

    /// The most recent observation, if any capture happened.
    fn latest(&self) -> Option<Observation> {
        lock(&self.latest).clone()
    }

    /// Record `observation` when it is newer than the stored one.
    pub(crate) fn set_latest(&self, observation: Observation) {
        let mut latest = lock(&self.latest);
        let is_newer = latest
            .as_ref()
            .is_none_or(|current| observation.id > current.id);
        if is_newer {
            *latest = Some(observation);
        }
    }

    /// Replace the issued snapshot with the one of a new observation.
    pub(crate) fn issue(&self, snapshot: IssuedSnapshot) {
        *lock(&self.issued) = Some(snapshot);
    }

    /// Take the issued snapshot when it belongs to `observation_id`.
    ///
    /// A token from another observation is refused without consuming the
    /// stored snapshot, so a stale act cannot deny the current one.
    pub(crate) fn take_issued(&self, observation_id: ObservationId) -> Option<IssuedSnapshot> {
        let mut issued = lock(&self.issued);
        match issued.as_ref() {
            Some(snapshot) if snapshot.observation_id == observation_id => issued.take(),
            _ => None,
        }
    }
}

/// One element identity an issued observation listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssuedElement {
    /// Position in the issued element list.
    pub(crate) index: usize,
    /// Accessibility role at issue time.
    pub(crate) role: String,
    /// Human-readable label at issue time.
    pub(crate) label: String,
    /// Title of the window the element belongs to.
    pub(crate) window: String,
    /// Bounds of that window at issue time.
    pub(crate) window_bounds: Rect,
}

/// The element identities one `computer_observe` sentinel was issued with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssuedSnapshot {
    /// Observation the sentinel names.
    pub(crate) observation_id: ObservationId,
    /// Elements listed by that observation.
    pub(crate) elements: Vec<IssuedElement>,
}

/// A carried element index resolved to the element it named.
///
/// The act tool re-identifies the index once against the fresh accessibility
/// tree and hands this binding to the owner, so execution never looks the
/// index up again: it addresses the window resolved here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ElementBinding {
    /// The carried element index.
    index: u32,
    /// The window the index named when it was resolved.
    window: WindowInfo,
    /// Accessibility role at resolution time.
    role: String,
    /// Accessibility label at resolution time.
    label: String,
}

impl ElementBinding {
    /// Bind `index` to the element identity resolved for it.
    pub(crate) fn new(index: u32, window: WindowInfo, role: String, label: String) -> Self {
        Self {
            index,
            window,
            role,
            label,
        }
    }

    /// True when `window`/`element` still are the bound element.
    ///
    /// The index is not compared: a reordered tree still holds the same
    /// element under another index, and execution addresses the bound window.
    /// The window is compared by title and bounds, so a same-title window at
    /// another position is refused; the focus flag is not part of the identity
    /// because it changes without the window moving.
    pub(crate) fn still_matches(&self, window: &WindowInfo, element: &ObservedElement) -> bool {
        self.window.title == window.title
            && self.window.bounds == window.bounds
            && self.role == element.role
            && self.label == element.label
    }
}

/// The kill-switch signal: a flag, a waker and an optional reply.
#[derive(Debug, Default)]
struct StopSignal {
    requested: AtomicBool,
    notify: Notify,
    reply: Mutex<Option<oneshot::Sender<Result<(), ControlError>>>>,
}

impl StopSignal {
    /// Request a stop and return the receiver that completes once the owner
    /// released held inputs and terminated.
    ///
    /// The reply sender is installed under the same lock [`Self::finish`]
    /// takes, and the stop flag is published only after it is installed: an
    /// owner that observes the stop always finds the sender, so the returned
    /// receiver can never be left unanswered.
    fn request(&self) -> Result<oneshot::Receiver<Result<(), ControlError>>, ControlError> {
        let mut reply = lock(&self.reply);
        if self.requested.load(Ordering::SeqCst) || reply.is_some() {
            return Err(ControlError::InvalidRequest(
                "a stop is already in progress".into(),
            ));
        }
        let (sender, receiver) = oneshot::channel();
        *reply = Some(sender);
        // Publish the flag while still holding the lock: finish() blocks on it
        // until the sender above is visible.
        self.requested.store(true, Ordering::SeqCst);
        drop(reply);
        self.notify.notify_one();
        Ok(receiver)
    }

    /// Request a stop without a caller to answer (HUD kill switch).
    fn trigger(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    /// True once a stop was requested.
    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// Complete when a stop is requested.
    async fn wait(&self) {
        if self.is_requested() {
            return;
        }
        self.notify.notified().await;
    }

    /// Answer the caller of [`Self::request`], if one is waiting.
    fn finish(&self, result: Result<(), ControlError>) {
        if let Some(reply) = lock(&self.reply).take() {
            if reply.send(result).is_err() {
                tracing::debug!("stop requester dropped before the reply");
            }
        }
    }
}

/// Lock `mutex`, recovering the guard if a previous holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Send one command result back, ignoring a requester that went away.
fn answer<T>(reply: oneshot::Sender<T>, result: T) {
    if reply.send(result).is_err() {
        tracing::debug!("command requester dropped before the reply");
    }
}

/// A level-triggered signal: a flag plus a waker, cleared by its handler.
#[derive(Debug, Default)]
struct Signal {
    requested: AtomicBool,
    notify: Notify,
}

impl Signal {
    /// Raise the signal and wake every waiter.
    fn request(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Lower the signal after it was handled.
    fn clear(&self) {
        self.requested.store(false, Ordering::SeqCst);
    }

    /// True while the signal is raised.
    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// Complete once the signal is raised.
    ///
    /// Interest is registered before the flag is checked, so a request that
    /// lands between the check and the await is never lost.
    async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_requested() {
                return;
            }
            notified.await;
        }
    }
}

/// Token units that make one action token.
const RATE_UNITS: u64 = 1000;

/// Deterministic token bucket for the action rate limit.
///
/// The bucket starts full with capacity `max_actions_per_second` and refills
/// from elapsed time, so a paused or idle session earns at most one second's
/// worth of burst back.
#[derive(Debug)]
struct RateLimiter {
    units: u64,
    capacity: u64,
    per_second: u32,
    last_refill: Instant,
}

impl RateLimiter {
    /// Start with a full bucket for `per_second` actions per second.
    fn new(per_second: u32) -> Self {
        let capacity = u64::from(per_second).saturating_mul(RATE_UNITS);
        Self {
            units: capacity,
            capacity,
            per_second,
            last_refill: Instant::now(),
        }
    }

    /// Take one token when the bucket has one.
    fn try_acquire(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last_refill);
        // Saturate rather than fail if a clock jumps by an absurd duration.
        let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        let refill = elapsed_ms.saturating_mul(u64::from(self.per_second));
        if refill > 0 {
            self.units = self.units.saturating_add(refill).min(self.capacity);
            self.last_refill = now;
        }
        if self.units >= RATE_UNITS {
            self.units -= RATE_UNITS;
            true
        } else {
            false
        }
    }
}

/// Capacity of the owner command queue.
///
/// Commands are small once the baseline observation is stripped of its frame
/// bytes, so a handful of queued actions is enough to keep the handle side
/// responsive while bounding the memory a stuck owner can hold. The synchronous
/// submit path refuses further actions when this many are queued instead of
/// growing without bound.
const COMMAND_QUEUE_CAPACITY: usize = 16;

/// A cloneable handle to one desktop control session.
#[derive(Debug, Clone)]
pub struct ControlHandle {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    records: Arc<Mutex<RecordsHealth>>,
    session_id: String,
}

impl ControlHandle {
    /// Snapshot the session status.
    #[must_use]
    pub fn status(&self) -> Status {
        self.shared.status()
    }

    /// Durable id of the session, also the row id when records are enabled.
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Health of the durable record sink.
    ///
    /// [`RecordsHealth::Disabled`] means the composition registered no desktop
    /// repository, so the session runs without recording.
    #[must_use]
    pub fn records_status(&self) -> RecordsHealth {
        lock(&self.records).clone()
    }

    /// Capture a fresh observation through the owner.
    ///
    /// The returned observation is the one an [`Envelope`] must reference to
    /// submit an action.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::Driver`] when the driver cannot capture,
    /// [`ControlError::Overlay`] when the HUD cannot be hidden or restored
    /// around the capture, or [`ControlError::InvalidRequest`] when the owner
    /// task is gone.
    pub async fn capture(&self) -> Result<Observation, ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.commands
            .send(Command::Capture { reply })
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task is gone".into()))?;
        receiver
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task ended".into()))?
    }

    /// Queue `action` for execution against `envelope`.
    ///
    /// The envelope must reference the latest observation; an action planned
    /// against an older screen is refused.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the session is not
    /// [`SessionState::Active`], no observation was captured yet, the
    /// envelope is stale, the command queue is full (the session is busy), or
    /// the owner task is gone, and [`ControlError::Driver`] when the action
    /// itself is malformed.
    pub fn submit(&self, envelope: Envelope, action: Action) -> Result<(), ControlError> {
        self.submit_with_binding(envelope, action, None)
    }

    /// Queue an element action bound to the window it was resolved to.
    ///
    /// The owner executes against `binding`'s window instead of looking the
    /// carried index up again, so a changed element list cannot redirect the
    /// action to another window.
    ///
    /// # Errors
    ///
    /// Same as [`Self::submit`].
    pub(crate) fn submit_bound(
        &self,
        envelope: Envelope,
        action: Action,
        binding: ElementBinding,
    ) -> Result<(), ControlError> {
        self.submit_with_binding(envelope, action, Some(binding))
    }

    /// Validate one action and envelope, then queue it with its binding.
    fn submit_with_binding(
        &self,
        envelope: Envelope,
        action: Action,
        binding: Option<ElementBinding>,
    ) -> Result<(), ControlError> {
        action.validate().map_err(ControlError::Driver)?;
        if let Some(binding) = binding.as_ref() {
            if element_target(&action) != Some(binding.index) {
                return Err(ControlError::InvalidRequest(format!(
                    "the element binding names index {} but the action addresses {:?}",
                    binding.index,
                    element_target(&action),
                )));
            }
        }
        let status = self.shared.status();
        if status.state != SessionState::Active {
            return Err(ControlError::InvalidRequest(format!(
                "cannot accept an action while the session is {:?}",
                status.state
            )));
        }
        let observation = self.shared.latest().ok_or_else(|| {
            ControlError::InvalidRequest("no observation captured yet; call capture first".into())
        })?;
        if envelope.observation_id != observation.id {
            return Err(ControlError::InvalidRequest(format!(
                "stale observation envelope {} (latest is {})",
                envelope.observation_id.0, observation.id.0
            )));
        }
        match self.commands.try_send(Command::Submit {
            action,
            baseline: Box::new(command_baseline(&observation)),
            binding,
        }) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => Err(ControlError::InvalidRequest(
                "the session is busy: its command queue is full; retry once earlier actions run"
                    .into(),
            )),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(ControlError::InvalidRequest(
                "the owner task is gone".into(),
            )),
        }
    }

    /// Resume a paused session.
    ///
    /// A review in progress is not clearable from here; only the local HUD can
    /// confirm or cancel it.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the session is not
    /// [`SessionState::Paused`], or when the input listener was lost: a
    /// session without a healthy listener cannot be resumed and must be
    /// restarted.
    pub async fn resume(&self) -> Result<(), ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.commands
            .send(Command::Resume { reply })
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task is gone".into()))?;
        receiver
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task ended".into()))?
    }

    /// Draw one annotation batch on the HUD and record it.
    ///
    /// An empty batch clears the annotations. The batch is recorded through the
    /// session's record sink; without a registered repository it is only
    /// displayed, which [`Self::records_status`] reports as
    /// [`RecordsHealth::Disabled`].
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the session is terminated
    /// or waiting for review, when no observation was captured yet, or when the
    /// owner task is gone, and [`ControlError::Overlay`] when the HUD cannot
    /// present the annotations.
    pub async fn annotate(&self, shapes: Vec<OverlayShape>) -> Result<(), ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.commands
            .send(Command::Annotate { shapes, reply })
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task is gone".into()))?;
        receiver
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task ended".into()))?
    }

    /// Store the element identities a new `computer_observe` sentinel was
    /// issued with, replacing the previous snapshot.
    pub(crate) fn issue_snapshot(&self, snapshot: IssuedSnapshot) {
        self.shared.issue(snapshot);
    }

    /// Take the issued snapshot of `observation_id`, if the sentinel names it.
    ///
    /// The snapshot is consumed here, so one sentinel can never replay even
    /// when the act is refused afterwards.
    pub(crate) fn take_issued(&self, observation_id: ObservationId) -> Option<IssuedSnapshot> {
        self.shared.take_issued(observation_id)
    }

    /// Stop the session: release held inputs, then terminate.
    ///
    /// The stop is processed with priority over queued and in-flight actions.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the session is already
    /// terminated or another stop is in progress.
    pub async fn stop(&self) -> Result<(), ControlError> {
        if self.shared.status().state.is_terminal() {
            return Err(ControlError::InvalidRequest(
                "the session is already terminated".into(),
            ));
        }
        self.shared
            .stop
            .request()?
            .await
            .map_err(|_| ControlError::InvalidRequest("the owner task ended".into()))?
    }

    /// Deadband that counts as physical takeover.
    pub(crate) fn takeover_deadband(&self) -> i32 {
        self.shared.takeover_deadband_px
    }

    /// Pause the session after physical takeover or listener loss.
    pub(crate) fn pause(&self) {
        self.shared.pause.request();
    }

    /// Mark the input listener lost and pause the session.
    ///
    /// The loss is sticky: a later [`Self::resume`] is refused until the
    /// desktop session is restarted.
    pub(crate) fn listener_lost(&self) {
        self.shared.mark_listener_lost();
        self.pause();
    }
}

/// The session owner: the only component allowed to call the driver.
pub struct Owner {
    driver: Arc<dyn Driver>,
    hud: Arc<dyn Hud>,
    policy: SafetyPolicy,
    accessibility: Option<Arc<dyn Accessibility>>,
    records: SessionRecords,
}

impl fmt::Debug for Owner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Owner")
            .field("policy", &self.policy)
            .field("has_accessibility", &self.accessibility.is_some())
            .field("records", &self.records)
            .finish_non_exhaustive()
    }
}

impl Owner {
    /// Build an owner for one desktop session.
    #[must_use]
    pub fn new(driver: Arc<dyn Driver>, hud: Arc<dyn Hud>, policy: SafetyPolicy) -> Self {
        Self {
            driver,
            hud,
            policy,
            accessibility: None,
            records: SessionRecords::new(None),
        }
    }

    /// Attach the accessibility backend element targets resolve through.
    ///
    /// Without it, actions addressing [`Target::Element`] are refused with
    /// [`DesktopError::Unsupported`].
    #[must_use]
    pub fn with_accessibility(mut self, accessibility: Arc<dyn Accessibility>) -> Self {
        self.accessibility = Some(accessibility);
        self
    }

    /// Attach the durable record repository of the session.
    ///
    /// Without it the session runs unchanged and records nothing; the handle
    /// reports that as [`RecordsHealth::Disabled`].
    #[must_use]
    pub fn with_records(mut self, repository: Arc<dyn DesktopRepository>) -> Self {
        self.records = SessionRecords::new(Some(repository));
        self
    }

    /// Start the owner task and return a handle to it.
    ///
    /// The session starts [`SessionState::Active`].
    #[must_use]
    pub fn spawn(self) -> (ControlHandle, JoinHandle<()>) {
        let (commands, command_queue) = mpsc::channel(COMMAND_QUEUE_CAPACITY);
        let rate = RateLimiter::new(self.policy.max_actions_per_second);
        let shared = Arc::new(Shared::new(self.policy.takeover_deadband_px));
        let hud_events = self.hud.events();
        let records = self.records;
        let session_id = records.session_id().to_owned();
        let records_health = records.health_handle();
        let session = Session {
            driver: self.driver,
            hud: self.hud,
            policy: self.policy,
            accessibility: self.accessibility,
            shared: Arc::clone(&shared),
            repeats: RepeatGuard::new(),
            rate,
            held: Vec::new(),
            pending: None,
            records,
        };
        let handle = ControlHandle {
            commands,
            shared,
            records: records_health,
            session_id,
        };
        let task = tokio::spawn(session.run(command_queue, hud_events));
        (handle, task)
    }
}

/// Runtime state of the owner task.
pub(crate) struct Session {
    /// The desktop driver every primitive goes through.
    pub(crate) driver: Arc<dyn Driver>,
    /// The HUD overlay review prompts are presented on.
    pub(crate) hud: Arc<dyn Hud>,
    /// Limits and confirmation rules for this session.
    pub(crate) policy: SafetyPolicy,
    /// Accessibility backend element targets resolve through.
    accessibility: Option<Arc<dyn Accessibility>>,
    /// State shared with every control handle.
    pub(crate) shared: Arc<Shared>,
    /// Repeat guard for identical actions.
    repeats: RepeatGuard,
    /// Token bucket for the action rate limit.
    rate: RateLimiter,
    /// Inputs pressed and not yet released, in press order.
    held: Vec<Primitive>,
    /// Destructive action waiting for local confirmation.
    pub(crate) pending: Option<Pending>,
    /// Durable record sink of the session.
    pub(crate) records: SessionRecords,
}

/// How one executed action ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionEnd {
    /// Every primitive ran.
    Executed,
    /// The action was refused before or during execution.
    Refused,
    /// Stop or takeover abandoned the remaining primitives.
    Interrupted,
}

impl Session {
    /// Drain commands, HUD events and the stop signal until the session ends.
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut hud_events: mpsc::Receiver<HudEvent>,
    ) {
        self.records.start().await;
        let mut hud_open = true;
        loop {
            if self.shared.stop.is_requested() {
                self.shutdown().await;
                return;
            }
            let shared = Arc::clone(&self.shared);
            tokio::select! {
                biased;
                // Stop is the kill switch and always wins.
                () = shared.stop.wait() => {
                    self.shutdown().await;
                    return;
                }
                // Physical takeover interrupts whatever is running.
                () = shared.pause.wait() => {
                    self.pause_session().await;
                }
                event = async {
                    if hud_open {
                        hud_events.recv().await
                    } else {
                        std::future::pending().await
                    }
                } => {
                    match event {
                        Some(event) => {
                            if self.hud_event(event).await {
                                self.shared.stop.trigger();
                                self.shutdown().await;
                                return;
                            }
                        }
                        None => hud_open = false,
                    }
                }
                command = commands.recv() => {
                    if let Some(command) = command {
                        self.command(command).await;
                    } else {
                        self.shutdown().await;
                        return;
                    }
                }
            }
        }
    }

    /// Handle one command from a control handle.
    async fn command(&mut self, command: Command) {
        match command {
            Command::Capture { reply } => self.capture_command(reply).await,
            Command::Submit {
                action,
                baseline,
                binding,
            } => self.submit(action, *baseline, binding).await,
            Command::Resume { reply } => {
                let result = self.resume().await;
                answer(reply, result);
            }
            Command::Annotate { shapes, reply } => {
                let result = self.annotate(&shapes).await;
                answer(reply, result);
            }
        }
    }

    /// Capture for a handle, remember the frame and answer the requester.
    async fn capture_command(&mut self, reply: oneshot::Sender<Result<Observation, ControlError>>) {
        let result = self.capture().await;
        if let Ok(observation) = &result {
            self.shared.set_latest(observation.clone());
        }
        answer(reply, result);
    }

    /// Draw one annotation batch on the HUD, or clear it when empty.
    ///
    /// The batch is bounded here as well as in the tool adapter: the session
    /// is reachable through [`ControlHandle`] directly, so a batch over the
    /// shape or label limit is refused before anything is presented or
    /// recorded.
    async fn annotate(&self, shapes: &[OverlayShape]) -> Result<(), ControlError> {
        let status = self.shared.status();
        if status.state.is_terminal() {
            return Err(ControlError::InvalidRequest(
                "the session is terminated".into(),
            ));
        }
        if status.state == SessionState::Reviewing {
            return Err(ControlError::InvalidRequest(
                "a review is pending on the HUD; only the local HUD can confirm or cancel it"
                    .into(),
            ));
        }
        if shapes.len() > MAX_ANNOTATION_SHAPES {
            return Err(ControlError::InvalidRequest(format!(
                "at most {MAX_ANNOTATION_SHAPES} annotation shapes fit one batch (got {})",
                shapes.len()
            )));
        }
        for (index, shape) in shapes.iter().enumerate() {
            if let OverlayShape::Label { text, .. } = shape {
                let chars = text.chars().count();
                if chars > MAX_ANNOTATION_TEXT_CHARS {
                    return Err(ControlError::InvalidRequest(format!(
                        "annotation {index} label text is {chars} characters; at most \
                         {MAX_ANNOTATION_TEXT_CHARS} are allowed"
                    )));
                }
            }
        }
        let Some(observation) = self.shared.latest() else {
            return Err(ControlError::InvalidRequest(
                "no observation captured yet; capture the desktop before annotating".into(),
            ));
        };
        self.hud
            .present(HudScene {
                bounds: observation.bounds,
                shapes: shapes.to_vec(),
                context: HudContext {
                    status_text: if shapes.is_empty() {
                        "Annotations cleared".into()
                    } else {
                        format!("Annotating ({} shapes)", shapes.len())
                    },
                    review: None,
                    review_target: None,
                },
            })
            .map_err(|error| ControlError::Overlay(error.to_string()))?;
        if shapes.is_empty() {
            return Ok(());
        }
        let recorded = serde_json::to_value(shapes).map_err(|error| {
            ControlError::InvalidRequest(format!("annotation shapes cannot be serialized: {error}"))
        })?;
        self.records.annotation(&recorded).await;
        Ok(())
    }

    /// Handle one HUD event; returns true when the session must terminate.
    async fn hud_event(&mut self, event: HudEvent) -> bool {
        match event {
            HudEvent::Confirm(review_id) => {
                self.confirm(review_id).await;
                false
            }
            HudEvent::Cancel(review_id) => {
                self.cancel(review_id).await;
                false
            }
            HudEvent::Stop => true,
        }
    }

    /// Capture with the HUD excluded from the frame and record its metadata.
    ///
    /// The observation's frame bytes are never handed to the record sink: only
    /// bounds, monitors and an optional artifact reference are stored. The
    /// focused window title is not recorded - it is treated as private content.
    pub(crate) async fn capture(&self) -> Result<Observation, ControlError> {
        self.hud
            .hide_for_capture()
            .map_err(|error| ControlError::Overlay(error.to_string()))?;
        let captured = self.driver.capture(CaptureRequest::default());
        let restored = self.hud.restore_after_capture();
        match (captured, restored) {
            (Err(error), _) => Err(ControlError::Driver(error)),
            (Ok(_), Err(error)) => Err(ControlError::Overlay(error.to_string())),
            (Ok(observation), Ok(())) => {
                self.records.observation(&observation).await;
                Ok(observation)
            }
        }
    }

    /// Validate, gate and execute one submitted action.
    async fn submit(
        &mut self,
        action: Action,
        baseline: Observation,
        binding: Option<ElementBinding>,
    ) {
        let started = Instant::now();
        if self.shared.status().state != SessionState::Active {
            self.refuse_action("the session is not active", &baseline, &action, started)
                .await;
            return;
        }
        // Capture before acting: the next envelope must reference this frame.
        match self.capture().await {
            Ok(fresh) => {
                // Coordinate mapping and allowed-window policy both depend on
                // the display layout and the focused window, not just bounds.
                let changed = fresh.bounds != baseline.bounds
                    || !same_monitors(&fresh.monitors, &baseline.monitors)
                    || window_title(&fresh) != window_title(&baseline);
                self.shared.set_latest(fresh);
                if changed {
                    self.refuse_action(
                        "the screen changed since the envelope was issued \
                         (bounds, monitors or focused window)",
                        &baseline,
                        &action,
                        started,
                    )
                    .await;
                    return;
                }
            }
            Err(error) => {
                self.refuse_action(
                    &format!("capture failed before the action: {error}"),
                    &baseline,
                    &action,
                    started,
                )
                .await;
                return;
            }
        }
        if self.repeats.blocks(&Update::Ready(action.clone())) {
            self.refuse_action(
                "repeated identical action blocked",
                &baseline,
                &action,
                started,
            )
            .await;
            return;
        }
        let label = action_label(&action);
        let window = match self.policy_window(&action, binding.as_ref(), &baseline) {
            Ok(window) => window,
            Err(error) => {
                self.refuse_action(&error.to_string(), &baseline, &action, started)
                    .await;
                return;
            }
        };
        match self.policy.gate(&label, window.as_deref()) {
            Ok(true) => self.propose(action, baseline, started, binding).await,
            Ok(false) => {
                let end = self
                    .perform(action.clone(), baseline.bounds, binding.as_ref())
                    .await;
                self.record_performed(baseline.id, &action, end, ACTION_OUTCOME_EXECUTED, started)
                    .await;
            }
            Err(error) => {
                self.refuse_action(&error.to_string(), &baseline, &action, started)
                    .await;
            }
        }
    }

    /// Refuse one submitted action and record the refusal.
    async fn refuse_action(
        &self,
        reason: &str,
        baseline: &Observation,
        action: &Action,
        started: Instant,
    ) {
        self.refuse(reason);
        self.record_action(baseline.id, action, ACTION_OUTCOME_REFUSED, started)
            .await;
    }

    /// Record one action's terminal outcome with its measured latency.
    pub(crate) async fn record_action(
        &self,
        observation_id: ObservationId,
        action: &Action,
        outcome: &str,
        started: Instant,
    ) {
        let latency_ms = i64::try_from(started.elapsed().as_millis()).ok();
        self.records
            .action(observation_id, action, outcome, latency_ms)
            .await;
    }

    /// Record the outcome of an executed action from its execution end.
    async fn record_performed(
        &self,
        observation_id: ObservationId,
        action: &Action,
        end: ActionEnd,
        executed: &'static str,
        started: Instant,
    ) {
        let outcome = match end {
            ActionEnd::Executed => executed,
            ActionEnd::Refused => ACTION_OUTCOME_REFUSED,
            ActionEnd::Interrupted => ACTION_OUTCOME_INTERRUPTED,
        };
        self.record_action(observation_id, action, outcome, started)
            .await;
    }

    /// Execute an action as driver primitives, checking for stop and takeover
    /// in between.
    ///
    /// When the action carries an element binding, the bound identity is
    /// re-checked against the fresh accessibility tree first: a substituted
    /// element is refused before any primitive runs, while a reordered tree
    /// still holds the same element and executes against the bound window.
    pub(crate) async fn perform(
        &mut self,
        action: Action,
        bounds: Rect,
        binding: Option<&ElementBinding>,
    ) -> ActionEnd {
        if self.shared.status().state != SessionState::Active {
            self.refuse("the session is not active");
            return ActionEnd::Refused;
        }
        if let Some(binding) = binding {
            if let Err(reason) = self.recheck_binding(binding) {
                self.refuse(&reason);
                return ActionEnd::Refused;
            }
        }
        if !self.rate.try_acquire(Instant::now()) {
            self.refuse(&format!(
                "rate limit reached: at most {} actions per second",
                self.policy.max_actions_per_second
            ));
            return ActionEnd::Refused;
        }
        if let Action::Wait { ms } = action {
            return if self.wait_ms(ms).await {
                ActionEnd::Executed
            } else {
                ActionEnd::Interrupted
            };
        }
        let primitives = match self.primitives(&action, bounds, binding) {
            Ok(primitives) => primitives,
            Err(error) => {
                self.refuse(&error.to_string());
                return ActionEnd::Refused;
            }
        };
        for primitive in primitives {
            // A stop or takeover landing mid-action abandons the rest.
            if self.shared.stop.is_requested()
                || self.shared.pause.is_requested()
                || self.shared.status().state != SessionState::Active
            {
                return ActionEnd::Interrupted;
            }
            match self.driver.perform(primitive.clone()) {
                Ok(()) => self.track(&primitive),
                Err(error) => {
                    self.refuse(&format!("driver failed: {error}"));
                    return ActionEnd::Refused;
                }
            }
            // Give a queued stop or takeover the chance to land between
            // primitives.
            tokio::task::yield_now().await;
        }
        ActionEnd::Executed
    }

    /// Sleep for `ms`, returning early when a stop or takeover lands.
    ///
    /// Returns whether the whole wait elapsed.
    async fn wait_ms(&self, ms: u64) -> bool {
        let sleep = tokio::time::sleep(Duration::from_millis(ms));
        tokio::pin!(sleep);
        tokio::select! {
            biased;
            () = self.shared.stop.wait() => false,
            () = self.shared.pause.wait() => false,
            () = &mut sleep => true,
        }
    }

    /// Mirror one performed primitive into the held-input list.
    fn track(&mut self, primitive: &Primitive) {
        match primitive {
            Primitive::Key { pressed: true, .. } | Primitive::Button { pressed: true, .. } => {
                self.held.push(primitive.clone());
            }
            Primitive::Key {
                name,
                pressed: false,
            } => remove_last(
                &mut self.held,
                |held| matches!(held, Primitive::Key { name: held_name, pressed: true } if held_name == name),
            ),
            Primitive::Button {
                button,
                pressed: false,
            } => remove_last(
                &mut self.held,
                |held| matches!(held, Primitive::Button { button: held_button, pressed: true } if held_button == button),
            ),
            Primitive::PointerMove { .. } | Primitive::Wheel { .. } | Primitive::Text { .. } => {}
        }
    }

    /// Pause after physical takeover and release whatever is held.
    ///
    /// A pause while a review is parked withdraws that review first, so a
    /// takeover never leaves a confirmable prompt behind. The repeat streak
    /// is reset on every pause: the takeover is a human interruption, not a
    /// continuation of the agent's loop.
    async fn pause_session(&mut self) {
        self.shared.pause.clear();
        match self.shared.status().state {
            SessionState::Active => self.pause_active().await,
            SessionState::Reviewing => self.withdraw_review_for_pause().await,
            _ => {}
        }
    }

    /// Bounds of the latest observation, or a zero rectangle before any
    /// capture.
    fn latest_bounds(&self) -> Rect {
        self.shared.latest().map_or(
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            |observation| observation.bounds,
        )
    }

    /// Pause an active session, reset the repeat streak and release held
    /// inputs.
    async fn pause_active(&mut self) {
        if let Err(error) = self.shared.transition(SessionState::Paused) {
            tracing::error!(%error, "failed to pause the session");
            return;
        }
        self.records.status(SessionState::Paused).await;
        tracing::info!("desktop session paused by physical input");
        self.repeats.reset();
        self.release_held();
    }

    /// Withdraw a parked review and pause the session.
    ///
    /// The approval is recorded as cancelled by the system (the human did not
    /// confirm or cancel the prompt) and the action as cancelled, so a later
    /// confirm for the withdrawn id finds no pending review. The state machine
    /// has no direct `Reviewing -> Paused` edge, so the withdrawal passes
    /// through `Active`, which is only observable inside the owner loop.
    async fn withdraw_review_for_pause(&mut self) {
        self.cancel_pending_for_pause().await;
        if !self.review_to_paused().await {
            return;
        }
        self.repeats.reset();
        self.release_held();
        self.show_paused();
    }

    /// Move a reviewing session through `Active` to `Paused`.
    ///
    /// Returns false when a transition failed, in which case the withdrawal
    /// stops there.
    async fn review_to_paused(&mut self) -> bool {
        if let Err(error) = self.shared.transition(SessionState::Active) {
            tracing::error!(%error, "failed to withdraw the pending review");
            return false;
        }
        self.records.status(SessionState::Active).await;
        if let Err(error) = self.shared.transition(SessionState::Paused) {
            tracing::error!(%error, "failed to pause after withdrawing the review");
            return false;
        }
        self.records.status(SessionState::Paused).await;
        tracing::info!(
            "desktop session paused by physical input; the pending review was withdrawn"
        );
        true
    }

    /// Present the paused status on the HUD, best-effort.
    fn show_paused(&self) {
        if let Err(error) = self.present(self.latest_bounds(), "Paused", None, None) {
            tracing::debug!(%error, "could not present the paused status on the HUD");
        }
    }

    /// Record the parked review as withdrawn and clear it.
    async fn cancel_pending_for_pause(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.records
                .approval_decided(pending.review_id, APPROVAL_CANCELLED, SYSTEM_PRINCIPAL)
                .await;
            self.record_action(
                pending.baseline.id,
                &pending.action,
                ACTION_OUTCOME_CANCELLED,
                pending.started,
            )
            .await;
        }
    }

    /// Resume a paused session.
    ///
    /// Refused while the input listener is marked lost: without a healthy
    /// listener a resumed session would accept actions it cannot watch for
    /// physical takeover.
    async fn resume(&mut self) -> Result<(), ControlError> {
        let state = self.shared.status().state;
        if state != SessionState::Paused {
            return Err(ControlError::InvalidRequest(format!(
                "cannot resume while the session is {state:?}"
            )));
        }
        if self.shared.listener_lost() {
            return Err(ControlError::InvalidRequest(
                "the desktop input listener was lost; the desktop session must be restarted".into(),
            ));
        }
        self.shared.transition(SessionState::Active)?;
        self.records.status(SessionState::Active).await;
        // A resume starts a fresh stretch: the streak of the previous one must
        // not block the first action after the human handed control back.
        self.repeats.reset();
        Ok(())
    }

    /// Release every held input in reverse press order, retrying once.
    pub(crate) fn release_held(&mut self) {
        // Two passes over the held list so one transient driver error retries.
        const RELEASE_ROUNDS: usize = 2;
        for round in 0..RELEASE_ROUNDS {
            if self.held.is_empty() {
                return;
            }
            let mut failed = Vec::new();
            while let Some(held) = self.held.pop() {
                let Some(release) = release_of(&held) else {
                    continue;
                };
                match self.driver.perform(release) {
                    Ok(()) => {}
                    Err(error) => {
                        tracing::warn!(%error, round, "held input release failed; keeping it for retry");
                        failed.push(held);
                    }
                }
            }
            // Restore press order for the next pass.
            self.held = failed.into_iter().rev().collect();
        }
        if !self.held.is_empty() {
            tracing::error!(
                remaining = self.held.len(),
                "held inputs could not be released"
            );
        }
    }

    /// Release held inputs, terminate the session and answer a pending stop.
    ///
    /// The final HUD scene is neutral - no review prompt, no review target, no
    /// shapes, a stopped status line - and is presented after the state
    /// transition so a parked prompt is cleared once the session is terminal.
    /// It is best-effort: a HUD failure is logged at debug and never blocks
    /// termination.
    async fn shutdown(&mut self) {
        self.release_held();
        if let Some(pending) = self.pending.take() {
            self.records
                .approval_decided(pending.review_id, APPROVAL_CANCELLED, SYSTEM_PRINCIPAL)
                .await;
            self.record_action(
                pending.baseline.id,
                &pending.action,
                ACTION_OUTCOME_CANCELLED,
                pending.started,
            )
            .await;
        }
        if self.shared.status().state != SessionState::Terminated {
            if let Err(error) = self.shared.transition(SessionState::Terminated) {
                tracing::error!(%error, "failed to terminate the session");
            }
        }
        if let Err(error) = self.present(self.latest_bounds(), "Session stopped", None, None) {
            tracing::debug!(%error, "could not present the final scene on the HUD");
        }
        self.records.end().await;
        self.shared.stop.finish(Ok(()));
    }

    /// Record and present a refusal; the action is not executed.
    pub(crate) fn refuse(&self, reason: &str) {
        tracing::warn!(reason, "desktop action refused");
        if let Some(observation) = self.shared.latest() {
            if let Err(error) = self.present(
                observation.bounds,
                &format!("Refused: {reason}"),
                None,
                None,
            ) {
                tracing::debug!(%error, "could not present the refusal on the HUD");
            }
        }
    }

    /// Present a status scene on the HUD.
    pub(crate) fn present(
        &self,
        bounds: Rect,
        status_text: &str,
        review: Option<ReviewPrompt>,
        review_target: Option<NormPoint>,
    ) -> Result<(), OverlayError> {
        self.hud.present(HudScene {
            bounds,
            shapes: Vec::new(),
            context: HudContext {
                status_text: status_text.to_owned(),
                review,
                review_target,
            },
        })
    }

    /// The window title the safety gate checks for `action`.
    ///
    /// An element action is governed by the window it addresses - the carried
    /// binding when it names the action's index, otherwise the index resolved
    /// in the current accessibility tree - so the allowlist follows the window
    /// the action actually reaches. Every other action is governed by the
    /// focused window of `observation`.
    pub(crate) fn policy_window(
        &self,
        action: &Action,
        binding: Option<&ElementBinding>,
        observation: &Observation,
    ) -> Result<Option<String>, ControlError> {
        match element_target(action) {
            Some(index) => {
                let window = self.bound_window(index, binding)?;
                Ok(Some(window.title))
            }
            None => Ok(observation
                .active_window
                .as_ref()
                .map(|window| window.title.clone())),
        }
    }

    /// The window an element index names.
    ///
    /// A carried binding wins when it names the same index: the act tool
    /// resolved it against the fresh tree, so it is not looked up again.
    /// Without a binding (the host dispatch path) the index is resolved in the
    /// current accessibility tree.
    fn bound_window(
        &self,
        index: u32,
        binding: Option<&ElementBinding>,
    ) -> Result<WindowInfo, ControlError> {
        match binding {
            Some(binding) if binding.index == index => Ok(binding.window.clone()),
            Some(binding) => Err(ControlError::InvalidRequest(format!(
                "the element binding names index {} but the action addresses {index}",
                binding.index
            ))),
            None => self.element_window(index),
        }
    }

    /// The window an element index names in the current accessibility tree.
    fn element_window(&self, index: u32) -> Result<WindowInfo, ControlError> {
        let accessibility = self.accessibility.as_ref().ok_or_else(|| {
            ControlError::Driver(DesktopError::Unsupported(
                "element targets require an accessibility backend".into(),
            ))
        })?;
        let windows = accessibility.windows().map_err(ControlError::Driver)?;
        let position = usize::try_from(index).map_err(|_| {
            ControlError::InvalidRequest(format!(
                "element index {index} does not fit this platform"
            ))
        })?;
        windows.get(position).cloned().ok_or_else(|| {
            ControlError::InvalidRequest(format!("element {index} is gone from the fresh capture"))
        })
    }

    /// Check that a bound element still exists in the fresh accessibility tree.
    ///
    /// The element may have moved to another index - the binding addresses it
    /// by identity - but a substituted element, a changed label or a vanished
    /// window is refused. Returns the refusal reason.
    fn recheck_binding(&self, binding: &ElementBinding) -> Result<(), String> {
        let accessibility = self
            .accessibility
            .as_ref()
            .ok_or_else(|| "element targets require an accessibility backend".to_owned())?;
        let fresh = crate::tools::list_elements(accessibility.as_ref())
            .map_err(|error| error.to_string())?;
        let present = fresh
            .iter()
            .any(|(window, element)| binding.still_matches(window, element));
        if present {
            Ok(())
        } else {
            Err(format!(
                "the bound element {} `{}` in window `{}` is gone or was replaced; \
                 call computer_observe again",
                binding.role, binding.label, binding.window.title
            ))
        }
    }

    /// Translate an action into the driver primitives it executes.
    fn primitives(
        &self,
        action: &Action,
        bounds: Rect,
        binding: Option<&ElementBinding>,
    ) -> Result<Vec<Primitive>, ControlError> {
        let mut primitives = Vec::new();
        match action {
            Action::Move { to } => primitives.push(self.pointer_move(to, bounds, binding)?),
            Action::Click {
                target,
                button,
                count,
            } => {
                primitives.push(self.pointer_move(target, bounds, binding)?);
                for _ in 0..*count {
                    primitives.push(Primitive::Button {
                        button: *button,
                        pressed: true,
                    });
                    primitives.push(Primitive::Button {
                        button: *button,
                        pressed: false,
                    });
                }
            }
            Action::Drag { from, to } => {
                primitives.push(self.pointer_move(from, bounds, binding)?);
                primitives.push(Primitive::Button {
                    button: MouseButton::Left,
                    pressed: true,
                });
                primitives.push(self.pointer_move(to, bounds, binding)?);
                primitives.push(Primitive::Button {
                    button: MouseButton::Left,
                    pressed: false,
                });
            }
            Action::Scroll { target, notches } => {
                primitives.push(self.pointer_move(target, bounds, binding)?);
                if *notches != 0 {
                    primitives.push(Primitive::Wheel { delta: *notches });
                }
            }
            Action::Key { chord, down } => {
                let keys = chord_keys(chord);
                if *down {
                    for key in keys {
                        primitives.push(Primitive::Key {
                            name: key.to_owned(),
                            pressed: true,
                        });
                    }
                } else {
                    for key in keys.into_iter().rev() {
                        primitives.push(Primitive::Key {
                            name: key.to_owned(),
                            pressed: false,
                        });
                    }
                }
            }
            Action::Type { text } => primitives.push(Primitive::Text { text: text.clone() }),
            Action::Wait { .. } => {}
        }
        Ok(primitives)
    }

    /// The pointer move that puts the cursor on `target`.
    ///
    /// Element targets resolve to the center of the window they name,
    /// mirroring `phoenix-computer`'s window-center behavior: a carried
    /// binding supplies that window directly, otherwise it is looked up in the
    /// current accessibility tree.
    fn pointer_move(
        &self,
        target: &Target,
        bounds: Rect,
        binding: Option<&ElementBinding>,
    ) -> Result<Primitive, ControlError> {
        match target {
            Target::Point(point) => {
                let (x, y) = CoordinateMapper::to_pixels(**point, bounds)?;
                Ok(Primitive::PointerMove { x, y })
            }
            Target::Element(index) => {
                let window = self.bound_window(*index, binding)?;
                let (center_x, center_y) = window_center(&window);
                let point = CoordinateMapper::to_norm(center_x, center_y, bounds)?;
                let (x, y) = CoordinateMapper::to_pixels(point, bounds)?;
                Ok(Primitive::PointerMove { x, y })
            }
        }
    }
}

/// Remove the most recent held entry matching `matches`.
fn remove_last(held: &mut Vec<Primitive>, matches: impl Fn(&Primitive) -> bool) {
    if let Some(index) = held.iter().rposition(matches) {
        held.remove(index);
    }
}

/// True when both captures report the same monitors, ignoring order.
pub(crate) fn same_monitors(a: &[MonitorInfo], b: &[MonitorInfo]) -> bool {
    a.len() == b.len() && a.iter().all(|monitor| b.contains(monitor))
}

/// The focused window title, when the platform reports one.
pub(crate) fn window_title(observation: &Observation) -> Option<&str> {
    observation
        .active_window
        .as_ref()
        .map(|window| window.title.as_str())
}

/// The release primitive for a held press, if it has one.
fn release_of(held: &Primitive) -> Option<Primitive> {
    match held {
        Primitive::Key { name, .. } => Some(Primitive::Key {
            name: name.clone(),
            pressed: false,
        }),
        Primitive::Button { button, .. } => Some(Primitive::Button {
            button: *button,
            pressed: false,
        }),
        _ => None,
    }
}

/// A short human-readable label for safety classification.
pub(crate) fn action_label(action: &Action) -> String {
    match action {
        Action::Move { .. } => "move pointer".into(),
        Action::Click { button, count, .. } => format!("click {button:?} {count}x"),
        Action::Drag { .. } => "drag".into(),
        Action::Scroll { notches, .. } => format!("scroll {notches}"),
        Action::Key { chord, .. } => format!("key {chord}"),
        Action::Type { text } => format!("type {text}"),
        Action::Wait { ms } => format!("wait {ms} ms"),
    }
}

/// The keys a chord presses, in press order.
///
/// The non-empty `+`-separated segments are the keys. This is the one split of
/// a chord: the driver primitives press and release them in order, and the
/// sanitized record projection counts them without storing their names.
pub(crate) fn chord_keys(chord: &str) -> Vec<&str> {
    chord
        .split('+')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .collect()
}

/// The normalized point an action targets, when it has one.
pub(crate) fn point_target(action: &Action) -> Option<NormPoint> {
    let target = match action {
        Action::Move { to }
        | Action::Scroll { target: to, .. }
        | Action::Drag { to, .. }
        | Action::Click { target: to, .. } => to,
        Action::Key { .. } | Action::Type { .. } | Action::Wait { .. } => return None,
    };
    match target {
        Target::Point(point) => Some(**point),
        Target::Element(_) => None,
    }
}

/// The accessibility element index an action targets, when it has one.
fn element_target(action: &Action) -> Option<u32> {
    match action {
        Action::Move { to } | Action::Scroll { target: to, .. } => element_index(to),
        Action::Click { target, .. } | Action::Drag { from: target, .. } => element_index(target),
        Action::Key { .. } | Action::Type { .. } | Action::Wait { .. } => None,
    }
}

/// The element index of a target, when it names one.
fn element_index(target: &Target) -> Option<u32> {
    match target {
        Target::Point(_) => None,
        Target::Element(index) => Some(*index),
    }
}

/// Center pixel of a window rectangle.
fn window_center(window: &WindowInfo) -> (i32, i32) {
    // `>> 1` is exact halving for the non-negative `u32` extents.
    let half_width = i64::from(window.bounds.width >> 1);
    let half_height = i64::from(window.bounds.height >> 1);
    (
        clamp_to_i32(i64::from(window.bounds.x) + half_width),
        clamp_to_i32(i64::from(window.bounds.y) + half_height),
    )
}

/// Clamp an `i64` into the `i32` pixel range.
fn clamp_to_i32(value: i64) -> i32 {
    match i32::try_from(value) {
        Ok(value) => value,
        Err(_) if value < 0 => i32::MIN,
        Err(_) => i32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use phoenix_desktop_types::testing::{FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        Action, Capabilities, CaptureRequest, ControlError, DesktopError, Driver, Envelope, Hud,
        HudEvent, HudScene, InputSignal, MonitorInfo, MouseButton, NormPoint, Observation,
        ObservationId, ObservedElement, OverlayError, OverlayShape, PointerState, Primitive, Rect,
        SafetyPolicy, SessionState, Target, WindowInfo,
    };
    use tokio::sync::mpsc;

    use super::{
        command_baseline, lock, ElementBinding, Owner, StopSignal, COMMAND_QUEUE_CAPACITY,
    };
    use crate::support::{self, point, settle, ScriptedAccessibility};
    use crate::{MAX_ANNOTATION_SHAPES, MAX_ANNOTATION_TEXT_CHARS};

    /// Driver wrapper that fails one scripted primitive once and records
    /// release attempts.
    struct FailOnceDriver {
        inner: Arc<FakeDriver>,
        fail_next: Mutex<Option<Primitive>>,
        release_attempts: Mutex<Vec<Primitive>>,
    }

    impl FailOnceDriver {
        fn new(inner: Arc<FakeDriver>, fail_next: Primitive) -> Self {
            Self {
                inner,
                fail_next: Mutex::new(Some(fail_next)),
                release_attempts: Mutex::new(Vec::new()),
            }
        }

        fn release_attempts(&self) -> Vec<Primitive> {
            lock(&self.release_attempts).clone()
        }
    }

    impl Driver for FailOnceDriver {
        fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
            self.inner.monitors()
        }

        fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
            self.inner.capture(request)
        }

        fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
            self.inner.active_window()
        }

        fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
            self.inner.pointer()
        }

        fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
            let is_release = matches!(
                primitive,
                Primitive::Key { pressed: false, .. } | Primitive::Button { pressed: false, .. }
            );
            if is_release {
                lock(&self.release_attempts).push(primitive.clone());
            }
            let mut fail_next = lock(&self.fail_next);
            if fail_next.as_ref() == Some(&primitive) {
                *fail_next = None;
                return Err(DesktopError::Io(std::io::Error::other(
                    "scripted driver failure",
                )));
            }
            drop(fail_next);
            self.inner.perform(primitive)
        }

        fn input_events(&self) -> mpsc::Receiver<InputSignal> {
            self.inner.input_events()
        }

        fn capabilities(&self) -> Capabilities {
            self.inner.capabilities()
        }
    }

    /// Driver wrapper whose reported monitors can change between captures.
    struct ScriptedDriver {
        inner: Arc<FakeDriver>,
        monitors: Mutex<Vec<MonitorInfo>>,
    }

    impl ScriptedDriver {
        fn new(inner: Arc<FakeDriver>, monitors: Vec<MonitorInfo>) -> Self {
            Self {
                inner,
                monitors: Mutex::new(monitors),
            }
        }

        fn set_monitors(&self, monitors: Vec<MonitorInfo>) {
            *lock(&self.monitors) = monitors;
        }
    }

    impl Driver for ScriptedDriver {
        fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
            Ok(lock(&self.monitors).clone())
        }

        fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
            let mut observation = self.inner.capture(request)?;
            observation.monitors = lock(&self.monitors).clone();
            Ok(observation)
        }

        fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
            self.inner.active_window()
        }

        fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
            self.inner.pointer()
        }

        fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
            self.inner.perform(primitive)
        }

        fn input_events(&self) -> mpsc::Receiver<InputSignal> {
            self.inner.input_events()
        }

        fn capabilities(&self) -> Capabilities {
            self.inner.capabilities()
        }
    }

    fn envelope(observation_id: u64) -> Envelope {
        Envelope {
            observation_id: ObservationId(observation_id),
            revision: 0,
        }
    }

    fn window(title: &str, bounds: Rect) -> WindowInfo {
        WindowInfo {
            title: title.into(),
            bounds,
            focused: false,
        }
    }

    #[tokio::test]
    async fn a_stale_envelope_is_refused_without_touching_the_driver(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let first = handle.capture().await?;
        let _second = handle.capture().await?;
        let result = handle.submit(
            envelope(first.id.0),
            Action::Move {
                to: point(0.5, 0.5),
            },
        );
        assert!(matches!(result, Err(ControlError::InvalidRequest(_))));
        settle().await;
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn a_fresh_envelope_executes_the_action_once() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: point(0.5, 0.5),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed(),
            vec![
                Primitive::PointerMove { x: 960, y: 540 },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: true
                },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: false
                },
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn stop_releases_held_inputs_in_reverse_press_order(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inner = Arc::new(FakeDriver::new());
        let driver = Arc::new(FailOnceDriver::new(
            inner.clone(),
            Primitive::Button {
                button: MouseButton::Left,
                pressed: false,
            },
        ));
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver, hud, SafetyPolicy::default());

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Key {
                chord: "ctrl".into(),
                down: true,
            },
        )?;
        settle().await;

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: point(0.5, 0.5),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert_eq!(
            inner.held_inputs(),
            vec![
                Primitive::Key {
                    name: "ctrl".into(),
                    pressed: true
                },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: true
                },
            ]
        );

        handle.stop().await?;
        let performed = inner.performed();
        let released: Vec<Primitive> = performed.iter().rev().take(2).rev().cloned().collect();
        assert_eq!(
            released,
            vec![
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: false
                },
                Primitive::Key {
                    name: "ctrl".into(),
                    pressed: false
                },
            ]
        );
        assert_eq!(inner.held_inputs(), Vec::new());
        assert_eq!(handle.status().state, SessionState::Terminated);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn stop_interrupts_an_in_flight_wait_before_the_next_action(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = support::spawn(driver.clone(), hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;
        // Both are enqueued before the owner runs: no await in between.
        handle.submit(envelope(observation.id.0), Action::Wait { ms: 60_000 })?;
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.25, 0.25),
            },
        )?;
        settle().await;
        // The wait parked on the paused clock, so the move is still queued;
        // the capture pair proves the wait started.
        assert_eq!(hud.capture_steps().len(), 4);

        handle.stop().await?;
        assert_eq!(handle.status().state, SessionState::Terminated);
        assert!(
            driver.performed().is_empty(),
            "the queued move must not run after a stop"
        );
        task.await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_release_stays_tracked_and_is_retried(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inner = Arc::new(FakeDriver::new());
        let key_release = Primitive::Key {
            name: "ctrl".into(),
            pressed: false,
        };
        let driver = Arc::new(FailOnceDriver::new(inner.clone(), key_release.clone()));
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Key {
                chord: "ctrl".into(),
                down: true,
            },
        )?;
        settle().await;

        handle.stop().await?;
        assert_eq!(
            driver.release_attempts(),
            vec![key_release.clone(), key_release]
        );
        assert_eq!(inner.held_inputs(), Vec::new());
        let successful_releases = inner
            .performed()
            .iter()
            .filter(|primitive| matches!(primitive, Primitive::Key { pressed: false, .. }))
            .count();
        assert_eq!(successful_releases, 1);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn the_rate_limit_refuses_actions_over_the_budget(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let policy = SafetyPolicy {
            max_actions_per_second: 2,
            ..SafetyPolicy::default()
        };
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), policy);

        // Two actions fit in the full bucket.
        for text in ["first", "second"] {
            let observation = handle.capture().await?;
            handle.submit(
                envelope(observation.id.0),
                Action::Type { text: text.into() },
            )?;
            settle().await;
        }
        assert_eq!(driver.performed().len(), 2);

        // A third, different action within the same second is refused.
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "third".into(),
            },
        )?;
        settle().await;
        assert_eq!(driver.performed().len(), 2);
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("rate")));

        // Half a second at two actions per second earns one token.
        tokio::time::advance(Duration::from_millis(500)).await;
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "fourth".into(),
            },
        )?;
        settle().await;
        assert_eq!(driver.performed().len(), 3);
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_monitor_layout_refuses_the_envelope(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inner = Arc::new(FakeDriver::new());
        let driver = Arc::new(ScriptedDriver::new(inner.clone(), Vec::new()));
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;

        driver.set_monitors(vec![MonitorInfo {
            id: "hdmi".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            scale: 1.0,
        }]);
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.5, 0.5),
            },
        )?;
        settle().await;
        assert_eq!(inner.performed(), Vec::new());
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("changed")));
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_active_window_refuses_the_envelope() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;

        driver.set_active_window(Some(WindowInfo {
            title: "Terminal".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        }));
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.5, 0.5),
            },
        )?;
        settle().await;
        assert_eq!(driver.performed(), Vec::new());
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("changed")));
        Ok(())
    }

    #[tokio::test]
    async fn allowed_windows_govern_the_element_target_over_the_focused_window(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        driver.set_active_window(Some(WindowInfo {
            focused: true,
            ..window(
                "Terminal",
                Rect {
                    x: 1200,
                    y: 0,
                    width: 700,
                    height: 600,
                },
            )
        }));
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
        )]));
        let policy = SafetyPolicy {
            allowed_windows: vec!["Editor".into()],
            ..SafetyPolicy::default()
        };
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = Owner::new(driver.clone(), hud.clone(), policy)
            .with_accessibility(accessibility)
            .spawn();

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert!(
            !driver.performed().is_empty(),
            "the element action reaches Editor, which the allowlist names"
        );

        let before = driver.performed().len();
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.5, 0.5),
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed().len(),
            before,
            "the point action is governed by the focused Terminal, which is denied"
        );
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("allowed window list")));
        Ok(())
    }

    #[tokio::test]
    async fn allowed_windows_govern_the_focused_window_for_point_actions(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        driver.set_active_window(Some(WindowInfo {
            focused: true,
            ..window(
                "Terminal",
                Rect {
                    x: 1200,
                    y: 0,
                    width: 700,
                    height: 600,
                },
            )
        }));
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Editor",
            Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
        )]));
        let policy = SafetyPolicy {
            allowed_windows: vec!["Terminal".into()],
            ..SafetyPolicy::default()
        };
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = Owner::new(driver.clone(), hud.clone(), policy)
            .with_accessibility(accessibility)
            .spawn();

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed(),
            Vec::new(),
            "the element action reaches Editor, which the allowlist does not name"
        );
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("Editor")));

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.5, 0.5),
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed(),
            vec![Primitive::PointerMove { x: 960, y: 540 }],
            "the point action is governed by the focused Terminal, which is allowed"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_bound_element_is_gated_by_its_binding_window(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![window(
            "Terminal",
            Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
        )]));
        let policy = SafetyPolicy {
            allowed_windows: vec!["Editor".into()],
            ..SafetyPolicy::default()
        };
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = Owner::new(driver.clone(), hud.clone(), policy)
            .with_accessibility(accessibility)
            .spawn();

        let observation = handle.capture().await?;
        handle.submit_bound(
            envelope(observation.id.0),
            Action::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1,
            },
            ElementBinding::new(
                0,
                window(
                    "Editor",
                    Rect {
                        x: 100,
                        y: 100,
                        width: 400,
                        height: 300,
                    },
                ),
                "window".into(),
                "Editor".into(),
            ),
        )?;
        settle().await;
        assert_eq!(
            driver.performed(),
            Vec::new(),
            "the bound identity is gone from the fresh tree"
        );
        let scenes = hud.presented();
        assert!(scenes
            .iter()
            .any(|scene| scene.context.status_text.contains("replaced")));
        assert!(
            !scenes
                .iter()
                .any(|scene| scene.context.status_text.contains("allowed window list")),
            "the gate follows the binding window, not the resolved or focused one"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_paste_named_window_does_not_classify_a_click_as_paste(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        driver.set_active_window(Some(WindowInfo {
            focused: true,
            ..window(
                "Paste",
                Rect {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 600,
                },
            )
        }));
        let hud = Arc::new(FakeHud::new());
        let policy = SafetyPolicy {
            allow_paste: false,
            ..SafetyPolicy::default()
        };
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), policy);

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: point(0.5, 0.5),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed().len(),
            3,
            "a click on a window titled `Paste` is not itself a paste"
        );

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "paste".into(),
            },
        )?;
        settle().await;
        assert_eq!(
            driver.performed().len(),
            3,
            "an action that really is a paste stays denied"
        );
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("paste")));
        Ok(())
    }

    #[test]
    fn a_binding_refuses_a_same_title_window_at_another_position() {
        let bound = WindowInfo {
            title: "Editor".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        };
        let element = ObservedElement {
            index: 0,
            role: "window".into(),
            label: "Editor".into(),
            actionable: true,
        };
        let binding = ElementBinding::new(
            0,
            bound.clone(),
            element.role.clone(),
            element.label.clone(),
        );
        assert!(
            binding.still_matches(&bound, &element),
            "an unchanged identity matches"
        );

        let moved = WindowInfo {
            bounds: Rect {
                x: 50,
                y: 0,
                ..bound.bounds
            },
            ..bound.clone()
        };
        assert!(
            !binding.still_matches(&moved, &element),
            "a same-title window at another position is another target"
        );

        let refocused = WindowInfo {
            focused: false,
            ..bound
        };
        assert!(
            binding.still_matches(&refocused, &element),
            "the focus flag is not part of the identity"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_ends_early_on_takeover() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver, hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.submit(envelope(observation.id.0), Action::Wait { ms: 60_000 })?;
        settle().await;
        // The capture pair proves the wait started on the paused clock.
        assert_eq!(hud.capture_steps().len(), 4);

        handle.pause();
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn a_queued_action_does_not_run_after_takeover() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.submit(envelope(observation.id.0), Action::Wait { ms: 60_000 })?;
        handle.submit(
            envelope(observation.id.0),
            Action::Move {
                to: point(0.25, 0.25),
            },
        )?;
        settle().await;

        handle.pause();
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn a_stop_request_is_answered_by_finish() -> Result<(), Box<dyn std::error::Error>> {
        let signal = StopSignal::default();
        let receiver = signal.request()?;
        signal.finish(Ok(()));
        receiver.await??;
        Ok(())
    }

    #[tokio::test]
    async fn a_second_stop_request_while_pending_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let signal = StopSignal::default();
        let first = signal.request()?;
        match signal.request() {
            Err(ControlError::InvalidRequest(message)) => {
                assert!(
                    message.contains("already in progress"),
                    "message `{message}` must name the pending stop"
                );
            }
            other => {
                return Err(format!("expected an InvalidRequest refusal, got {other:?}").into())
            }
        }
        signal.finish(Ok(()));
        first.await??;
        Ok(())
    }

    #[tokio::test]
    async fn a_stop_request_racing_finish_always_resolves() -> Result<(), Box<dyn std::error::Error>>
    {
        // The owner observes the stop flag and finishes concurrently with the
        // request still installing its reply. Without the reply lock held
        // across check-and-install, finish() can run first and the receiver
        // hangs; the timeout turns that regression into a failure.
        for iteration in 0..100 {
            let signal = Arc::new(StopSignal::default());
            let requester = {
                let signal = Arc::clone(&signal);
                std::thread::spawn(move || signal.request())
            };
            while !signal.is_requested() {
                std::hint::spin_loop();
            }
            signal.finish(Ok(()));
            let receiver = requester
                .join()
                .map_err(|_| "the requester thread panicked")??;
            let reply = tokio::time::timeout(Duration::from_secs(1), receiver)
                .await
                .map_err(|_| {
                    format!("iteration {iteration}: the stop reply was never answered")
                })??;
            reply?;
        }
        Ok(())
    }

    #[test]
    fn a_queued_baseline_carries_no_frame_and_keeps_metadata() {
        let observation = Observation {
            id: ObservationId(7),
            at_ms: 11,
            monitors: vec![MonitorInfo {
                id: "main".into(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                scale: 1.0,
            }],
            bounds: Rect {
                x: 10,
                y: 20,
                width: 800,
                height: 600,
            },
            frame: Some(vec![0xde, 0xad, 0xbe, 0xef]),
            pointer: Some(PointerState {
                x: 3,
                y: 4,
                left: true,
                right: false,
            }),
            active_window: Some(WindowInfo {
                title: "Editor".into(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 640,
                    height: 480,
                },
                focused: true,
            }),
        };
        let baseline = command_baseline(&observation);
        assert_eq!(baseline.frame, None, "the frame must never be queued");
        assert_eq!(baseline.id, observation.id);
        assert_eq!(baseline.bounds, observation.bounds);
        assert_eq!(baseline.monitors, observation.monitors);
        assert_eq!(baseline.active_window, observation.active_window);
        assert_eq!(baseline.pointer, observation.pointer);
    }

    #[tokio::test]
    async fn a_full_command_queue_refuses_submissions_with_a_busy_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        // Capture before spawning so the observation exists without the owner
        // task ever running.
        let observation = driver.capture(CaptureRequest::default())?;
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver, hud, SafetyPolicy::default());
        handle.shared.set_latest(observation.clone());
        let envelope = Envelope {
            observation_id: observation.id,
            revision: 0,
        };
        // The owner is never polled between these sends, so all queued
        // commands are still waiting and the queue fills exactly.
        for _ in 0..COMMAND_QUEUE_CAPACITY {
            handle.submit(
                envelope,
                Action::Move {
                    to: point(0.5, 0.5),
                },
            )?;
        }
        match handle.submit(
            envelope,
            Action::Move {
                to: point(0.25, 0.25),
            },
        ) {
            Err(ControlError::InvalidRequest(message)) => {
                assert!(
                    message.contains("busy"),
                    "message `{message}` must say the session is busy"
                );
            }
            other => {
                return Err(
                    format!("expected a busy refusal from the full queue, got {other:?}").into(),
                );
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_pause_and_resume_reset_the_repeat_streak() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let click = || Action::Click {
            target: point(0.5, 0.5),
            button: MouseButton::Left,
            count: 1,
        };
        for _ in 0..3 {
            let observation = handle.capture().await?;
            handle.submit(envelope(observation.id.0), click())?;
            settle().await;
        }
        // Three clicks, each three primitives.
        assert_eq!(driver.performed().len(), 9);

        handle.pause();
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        handle.resume().await?;
        assert_eq!(handle.status().state, SessionState::Active);

        let observation = handle.capture().await?;
        handle.submit(envelope(observation.id.0), click())?;
        settle().await;
        assert_eq!(
            driver.performed().len(),
            12,
            "the fourth identical click after a takeover must run"
        );
        Ok(())
    }

    #[tokio::test]
    async fn identical_clicks_are_blocked_on_the_fourth_without_a_pause(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), SafetyPolicy::default());
        let click = || Action::Click {
            target: point(0.5, 0.5),
            button: MouseButton::Left,
            count: 1,
        };
        for _ in 0..4 {
            let observation = handle.capture().await?;
            handle.submit(envelope(observation.id.0), click())?;
            settle().await;
        }
        assert_eq!(driver.performed().len(), 9, "the fourth click is blocked");
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("repeated")));
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_presents_a_neutral_final_scene() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = support::spawn(driver, hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.stop().await?;
        task.await?;

        let scenes = hud.presented();
        let last = scenes.last().ok_or("the final scene was not presented")?;
        assert_eq!(last.bounds, observation.bounds);
        assert_eq!(last.shapes, Vec::new());
        assert!(last.context.review.is_none());
        assert!(last.context.review_target.is_none());
        assert!(
            last.context.status_text.contains("stopped"),
            "status `{}` must report the stop",
            last.context.status_text
        );
        Ok(())
    }

    /// HUD that records every scene but always fails to present it.
    struct FailingHud {
        inner: FakeHud,
        presented: Mutex<Vec<HudScene>>,
    }

    impl FailingHud {
        fn new() -> Self {
            Self {
                inner: FakeHud::new(),
                presented: Mutex::new(Vec::new()),
            }
        }

        fn presented(&self) -> Vec<HudScene> {
            lock(&self.presented).clone()
        }
    }

    impl Hud for FailingHud {
        fn present(&self, scene: HudScene) -> Result<(), OverlayError> {
            lock(&self.presented).push(scene);
            Err(OverlayError::Platform("scripted HUD failure".into()))
        }

        fn events(&self) -> mpsc::Receiver<HudEvent> {
            self.inner.events()
        }

        fn hide_for_capture(&self) -> Result<(), OverlayError> {
            self.inner.hide_for_capture()
        }

        fn restore_after_capture(&self) -> Result<(), OverlayError> {
            self.inner.restore_after_capture()
        }
    }

    #[tokio::test]
    async fn annotate_refuses_unbounded_batches_at_the_owner(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver, hud.clone(), SafetyPolicy::default());
        let _observation = handle.capture().await?;
        let presented_before = hud.presented().len();

        let label = |text: String| OverlayShape::Label {
            at: NormPoint { x: 0.5, y: 0.5 },
            text,
        };

        let too_many = vec![label("ok".into()); MAX_ANNOTATION_SHAPES + 1];
        match handle.annotate(too_many).await {
            Err(ControlError::InvalidRequest(message)) => {
                assert!(message.contains("annotation shapes"), "message `{message}`");
            }
            other => return Err(format!("expected a shape-limit refusal, got {other:?}").into()),
        }

        let too_long = vec![label("x".repeat(MAX_ANNOTATION_TEXT_CHARS + 1))];
        match handle.annotate(too_long).await {
            Err(ControlError::InvalidRequest(message)) => {
                assert!(message.contains("label text"), "message `{message}`");
            }
            other => return Err(format!("expected a label-limit refusal, got {other:?}").into()),
        }

        assert_eq!(
            hud.presented().len(),
            presented_before,
            "a refused batch is never presented"
        );

        // The exact limits are still accepted and presented.
        let at_limit = vec![label("x".repeat(MAX_ANNOTATION_TEXT_CHARS)); MAX_ANNOTATION_SHAPES];
        handle.annotate(at_limit).await?;
        let presented = hud.presented();
        let Some(scene) = presented.last() else {
            return Err("the HUD presented no scene".into());
        };
        assert_eq!(scene.shapes.len(), MAX_ANNOTATION_SHAPES);
        Ok(())
    }

    #[tokio::test]
    async fn a_failing_hud_cannot_prevent_termination() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FailingHud::new());
        let (handle, task) = Owner::new(driver, hud.clone(), SafetyPolicy::default()).spawn();
        handle.stop().await?;
        task.await?;

        assert_eq!(handle.status().state, SessionState::Terminated);
        let scenes = hud.presented();
        let last = scenes.last().ok_or("the final scene was attempted")?;
        assert_eq!(
            last.bounds,
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            },
            "no capture happened, so the final scene uses the zero rectangle"
        );
        assert!(last.context.review.is_none());
        Ok(())
    }
}
