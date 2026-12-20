//! Deterministic fakes for the production driver, HUD and accessibility
//! contracts, used only by tests.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::mpsc;

use crate::accessibility::{Accessibility, ObservedElement};
use crate::action::Primitive;
use crate::driver::{Capabilities, Driver, InputEvent, InputSignal};
use crate::error::{DesktopError, OverlayError};
use crate::geometry::{MonitorInfo, Rect};
use crate::hud::{Hud, HudEvent, HudScene};
use crate::observation::{CaptureRequest, Observation, ObservationId, PointerState, WindowInfo};

/// Capacity of the fake input and HUD event channels.
const EVENT_BUFFER: usize = 64;

/// Bounds used by the fake when no monitor is scripted.
const DEFAULT_BOUNDS: Rect = Rect {
    x: 0,
    y: 0,
    width: 1920,
    height: 1080,
};

/// Lock `mutex`, recovering the guard if a test panicked while holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Return the active event stream, or replace the sender with a fresh one.
fn resubscribe<T>(
    sender: &Mutex<mpsc::Sender<T>>,
    receiver: &Mutex<Option<mpsc::Receiver<T>>>,
) -> mpsc::Receiver<T> {
    if let Some(existing) = lock(receiver).take() {
        return existing;
    }
    let (new_sender, new_receiver) = mpsc::channel(EVENT_BUFFER);
    *lock(sender) = new_sender;
    new_receiver
}

/// Deterministic [`Driver`] for tests.
#[derive(Debug)]
pub struct FakeDriver {
    monitors: Vec<MonitorInfo>,
    capabilities: Capabilities,
    next_observation_id: AtomicU64,
    performed: Mutex<Vec<Primitive>>,
    held: Mutex<Vec<Primitive>>,
    pointer: Mutex<Option<PointerState>>,
    active_window: Mutex<Option<WindowInfo>>,
    input_tx: Mutex<mpsc::Sender<InputSignal>>,
    input_rx: Mutex<Option<mpsc::Receiver<InputSignal>>>,
}

impl Default for FakeDriver {
    fn default() -> Self {
        let (input_tx, input_rx) = mpsc::channel(EVENT_BUFFER);
        Self {
            monitors: Vec::new(),
            capabilities: Capabilities::ALL,
            next_observation_id: AtomicU64::new(0),
            performed: Mutex::new(Vec::new()),
            held: Mutex::new(Vec::new()),
            pointer: Mutex::new(None),
            active_window: Mutex::new(None),
            input_tx: Mutex::new(input_tx),
            input_rx: Mutex::new(Some(input_rx)),
        }
    }
}

impl FakeDriver {
    /// Create a fake with no monitors and every capability.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Script the monitors this fake reports.
    #[must_use]
    pub fn with_monitors(mut self, monitors: Vec<MonitorInfo>) -> Self {
        self.monitors = monitors;
        self
    }

    /// Script the capabilities this fake reports.
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Set the pointer state later calls report.
    pub fn set_pointer(&self, pointer: Option<PointerState>) {
        *lock(&self.pointer) = pointer;
    }

    /// Set the active window later calls report.
    pub fn set_active_window(&self, window: Option<WindowInfo>) {
        *lock(&self.active_window) = window;
    }

    /// Primitives performed so far, in order.
    #[must_use]
    pub fn performed(&self) -> Vec<Primitive> {
        lock(&self.performed).clone()
    }

    /// Inputs currently held down (keys and mouse buttons), in press order.
    #[must_use]
    pub fn held_inputs(&self) -> Vec<Primitive> {
        lock(&self.held).clone()
    }

    /// Queue one synthetic input event.
    ///
    /// Returns false when the event buffer is full or the receiver was
    /// dropped.
    #[must_use]
    pub fn send_input(&self, event: InputEvent) -> bool {
        lock(&self.input_tx)
            .try_send(InputSignal::Event(event))
            .is_ok()
    }

    /// Report that the input listener stopped delivering events.
    ///
    /// Returns false when the event buffer is full or the receiver was
    /// dropped.
    #[must_use]
    pub fn send_listener_lost(&self, reason: &str) -> bool {
        lock(&self.input_tx)
            .try_send(InputSignal::ListenerLost {
                reason: reason.to_string(),
            })
            .is_ok()
    }
}

impl Driver for FakeDriver {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        Ok(self.monitors.clone())
    }

    fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
        let bounds = if let Some(id) = request.monitor_id.as_deref() {
            let monitor = self
                .monitors
                .iter()
                .find(|monitor| monitor.id == id)
                .ok_or_else(|| DesktopError::InvalidInput(format!("unknown monitor `{id}`")))?;
            monitor.bounds
        } else {
            self.monitors
                .first()
                .map_or(DEFAULT_BOUNDS, |monitor| monitor.bounds)
        };
        let id = self.next_observation_id.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(Observation {
            id: ObservationId(id),
            at_ms: id,
            monitors: self.monitors.clone(),
            bounds,
            frame: None,
            pointer: *lock(&self.pointer),
            active_window: lock(&self.active_window).clone(),
        })
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
        Ok(lock(&self.active_window).clone())
    }

    fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
        Ok(*lock(&self.pointer))
    }

    fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
        track_held(&mut lock(&self.held), &primitive);
        lock(&self.performed).push(primitive);
        Ok(())
    }

    fn input_events(&self) -> mpsc::Receiver<InputSignal> {
        resubscribe(&self.input_tx, &self.input_rx)
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }
}

/// Mirror a primitive into the held-input list.
fn track_held(held: &mut Vec<Primitive>, primitive: &Primitive) {
    match primitive {
        Primitive::Button {
            button,
            pressed: false,
        } => release_matching(
            held,
            |entry| matches!(entry, Primitive::Button { button: held_button, pressed: true } if held_button == button),
        ),
        Primitive::Key {
            name,
            pressed: false,
        } => release_matching(
            held,
            |entry| matches!(entry, Primitive::Key { name: held_name, pressed: true } if held_name == name),
        ),
        Primitive::Button { pressed: true, .. } | Primitive::Key { pressed: true, .. } => {
            held.push(primitive.clone());
        }
        _ => {}
    }
}

/// Remove the most recent held entry matching `matches`.
fn release_matching(held: &mut Vec<Primitive>, matches: impl Fn(&Primitive) -> bool) {
    if let Some(index) = held.iter().rposition(matches) {
        held.remove(index);
    }
}

/// One recorded capture-exclusion step of [`FakeHud`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureStep {
    /// The HUD was hidden before a capture.
    Hidden,
    /// The HUD was restored after a capture.
    Restored,
}

/// Deterministic [`Hud`] for tests.
#[derive(Debug)]
pub struct FakeHud {
    presented: Mutex<Vec<HudScene>>,
    events_tx: Mutex<mpsc::Sender<HudEvent>>,
    events_rx: Mutex<Option<mpsc::Receiver<HudEvent>>>,
    capture_steps: Mutex<Vec<CaptureStep>>,
    hidden: AtomicBool,
}

impl Default for FakeHud {
    fn default() -> Self {
        let (events_tx, events_rx) = mpsc::channel(EVENT_BUFFER);
        Self {
            presented: Mutex::new(Vec::new()),
            events_tx: Mutex::new(events_tx),
            events_rx: Mutex::new(Some(events_rx)),
            capture_steps: Mutex::new(Vec::new()),
            hidden: AtomicBool::new(false),
        }
    }
}

impl FakeHud {
    /// Create an empty fake HUD.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Scenes presented so far, in order.
    #[must_use]
    pub fn presented(&self) -> Vec<HudScene> {
        lock(&self.presented).clone()
    }

    /// Capture-exclusion steps recorded so far, in order.
    #[must_use]
    pub fn capture_steps(&self) -> Vec<CaptureStep> {
        lock(&self.capture_steps).clone()
    }

    /// Queue one HUD event.
    ///
    /// Returns false when the event buffer is full or the receiver was
    /// dropped.
    #[must_use]
    pub fn send_event(&self, event: HudEvent) -> bool {
        lock(&self.events_tx).try_send(event).is_ok()
    }
}

impl Hud for FakeHud {
    fn present(&self, scene: HudScene) -> Result<(), OverlayError> {
        lock(&self.presented).push(scene);
        Ok(())
    }

    fn events(&self) -> mpsc::Receiver<HudEvent> {
        resubscribe(&self.events_tx, &self.events_rx)
    }

    fn hide_for_capture(&self) -> Result<(), OverlayError> {
        if self.hidden.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        lock(&self.capture_steps).push(CaptureStep::Hidden);
        Ok(())
    }

    fn restore_after_capture(&self) -> Result<(), OverlayError> {
        if !self.hidden.swap(false, Ordering::SeqCst) {
            return Err(OverlayError::Platform(
                "restore requested before hide".into(),
            ));
        }
        lock(&self.capture_steps).push(CaptureStep::Restored);
        Ok(())
    }
}

/// Deterministic [`Accessibility`] for tests.
#[derive(Debug, Default)]
pub struct FakeAccessibility {
    windows: Vec<WindowInfo>,
    elements: Vec<(WindowInfo, Vec<ObservedElement>)>,
    focused: Mutex<Vec<WindowInfo>>,
}

impl FakeAccessibility {
    /// Create a fake with no windows and no elements.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Script the windows this fake reports.
    #[must_use]
    pub fn with_windows(mut self, windows: Vec<WindowInfo>) -> Self {
        self.windows = windows;
        self
    }

    /// Script the elements of one window.
    ///
    /// Elements are re-indexed by position, so the reported indices are
    /// contiguous from zero whatever the scripted values carry.
    #[must_use]
    pub fn with_elements(mut self, window: WindowInfo, elements: Vec<ObservedElement>) -> Self {
        self.elements.push((window, index_elements(elements)));
        self
    }

    /// Windows focused so far, in request order.
    #[must_use]
    pub fn focused(&self) -> Vec<WindowInfo> {
        lock(&self.focused).clone()
    }
}

/// Rewrite element indices to their position in the list.
fn index_elements(elements: Vec<ObservedElement>) -> Vec<ObservedElement> {
    elements
        .into_iter()
        .enumerate()
        .map(|(index, element)| ObservedElement { index, ..element })
        .collect()
}

impl Accessibility for FakeAccessibility {
    fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        Ok(self.windows.clone())
    }

    fn elements(&self, window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError> {
        Ok(self
            .elements
            .iter()
            .find(|(scripted, _)| scripted == window)
            .map_or_else(Vec::new, |(_, elements)| elements.clone()))
    }

    fn focus(&self, window: &WindowInfo) -> Result<(), DesktopError> {
        lock(&self.focused).push(window.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureStep, FakeAccessibility, FakeDriver, FakeHud};
    use crate::accessibility::{Accessibility, ObservedElement};
    use crate::action::{MouseButton, Primitive};
    use crate::driver::{Driver, InputEvent, InputKind, InputProvenance, InputSignal};
    use crate::geometry::{MonitorInfo, Rect};
    use crate::hud::{Hud, HudContext, HudEvent, HudScene};
    use crate::observation::{CaptureRequest, WindowInfo};

    fn sample_window(title: &str) -> WindowInfo {
        WindowInfo {
            title: title.into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: false,
        }
    }

    #[test]
    fn capture_increments_ids_and_perform_records_in_order(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = FakeDriver::new();
        let first = driver.capture(CaptureRequest::default())?;
        let second = driver.capture(CaptureRequest::default())?;
        assert_eq!(first.id.0, 1);
        assert_eq!(second.id.0, 2);

        driver.perform(Primitive::PointerMove { x: 10, y: 20 })?;
        driver.perform(Primitive::Wheel { delta: -1 })?;
        assert_eq!(
            driver.performed(),
            vec![
                Primitive::PointerMove { x: 10, y: 20 },
                Primitive::Wheel { delta: -1 }
            ]
        );
        Ok(())
    }

    #[test]
    fn capture_uses_the_requested_monitor_bounds() -> Result<(), Box<dyn std::error::Error>> {
        let driver = FakeDriver::new().with_monitors(vec![MonitorInfo {
            id: "left".into(),
            bounds: Rect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
            scale: 1.0,
        }]);
        let observation = driver.capture(CaptureRequest {
            monitor_id: Some("left".into()),
            max_size: None,
        })?;
        assert_eq!(
            observation.bounds,
            Rect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080
            }
        );
        assert!(driver
            .capture(CaptureRequest {
                monitor_id: Some("missing".into()),
                max_size: None,
            })
            .is_err());
        Ok(())
    }

    #[test]
    fn held_inputs_are_tracked_until_released() -> Result<(), Box<dyn std::error::Error>> {
        let driver = FakeDriver::new();
        let key = Primitive::Key {
            name: "ctrl".into(),
            pressed: true,
        };
        let button = Primitive::Button {
            button: MouseButton::Left,
            pressed: true,
        };
        driver.perform(key.clone())?;
        driver.perform(button.clone())?;
        assert_eq!(driver.held_inputs(), vec![key.clone(), button]);

        driver.perform(Primitive::Button {
            button: MouseButton::Left,
            pressed: false,
        })?;
        assert_eq!(driver.held_inputs(), vec![key.clone()]);

        driver.perform(Primitive::Key {
            name: "ctrl".into(),
            pressed: false,
        })?;
        assert_eq!(driver.held_inputs(), Vec::new());
        Ok(())
    }

    #[test]
    fn input_events_reach_the_subscribed_receiver() -> Result<(), Box<dyn std::error::Error>> {
        let driver = FakeDriver::new();
        let mut events = driver.input_events();
        let event = InputEvent {
            kind: InputKind::PointerMove { x: 10, y: 20 },
            provenance: InputProvenance::Physical,
            at_ms: 7,
        };
        assert!(driver.send_input(event.clone()));
        assert_eq!(events.try_recv()?, InputSignal::Event(event));
        Ok(())
    }

    #[test]
    fn listener_loss_is_reported_as_a_signal() -> Result<(), Box<dyn std::error::Error>> {
        let driver = FakeDriver::new();
        let mut events = driver.input_events();
        assert!(driver.send_listener_lost("hook removed"));
        assert_eq!(
            events.try_recv()?,
            InputSignal::ListenerLost {
                reason: "hook removed".into()
            }
        );
        Ok(())
    }

    #[test]
    fn hud_hide_precedes_restore() -> Result<(), Box<dyn std::error::Error>> {
        let hud = FakeHud::new();
        assert!(hud.restore_after_capture().is_err());
        hud.hide_for_capture()?;
        hud.hide_for_capture()?;
        hud.restore_after_capture()?;
        assert_eq!(
            hud.capture_steps(),
            vec![CaptureStep::Hidden, CaptureStep::Restored]
        );
        Ok(())
    }

    #[test]
    fn hud_presents_scenes_and_emits_events() -> Result<(), Box<dyn std::error::Error>> {
        let hud = FakeHud::new();
        let mut events = hud.events();
        hud.present(HudScene {
            bounds: Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            shapes: vec![],
            context: HudContext::default(),
        })?;
        assert_eq!(hud.presented().len(), 1);
        assert!(hud.send_event(HudEvent::Stop));
        assert_eq!(events.try_recv()?, HudEvent::Stop);
        Ok(())
    }

    #[test]
    fn accessibility_elements_return_the_scripted_list() -> Result<(), Box<dyn std::error::Error>> {
        let window = sample_window("Editor");
        let accessibility = FakeAccessibility::new()
            .with_windows(vec![window.clone()])
            .with_elements(
                window.clone(),
                vec![
                    ObservedElement {
                        index: 9,
                        role: "button".into(),
                        label: "Save".into(),
                        actionable: true,
                    },
                    ObservedElement {
                        index: 9,
                        role: "edit".into(),
                        label: "Name".into(),
                        actionable: false,
                    },
                ],
            );
        assert_eq!(accessibility.windows()?, vec![window.clone()]);
        assert_eq!(
            accessibility.elements(&window)?,
            vec![
                ObservedElement {
                    index: 0,
                    role: "button".into(),
                    label: "Save".into(),
                    actionable: true,
                },
                ObservedElement {
                    index: 1,
                    role: "edit".into(),
                    label: "Name".into(),
                    actionable: false,
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn accessibility_unscripted_window_has_no_elements() -> Result<(), Box<dyn std::error::Error>> {
        let accessibility = FakeAccessibility::new();
        let window = sample_window("Missing");
        assert_eq!(accessibility.windows()?, Vec::new());
        assert_eq!(accessibility.elements(&window)?, Vec::new());
        Ok(())
    }

    #[test]
    fn accessibility_element_indices_are_contiguous_from_zero(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let window = sample_window("Editor");
        let scripted = ObservedElement {
            index: 4,
            role: "button".into(),
            label: "Save".into(),
            actionable: true,
        };
        let accessibility = FakeAccessibility::new().with_elements(
            window.clone(),
            vec![scripted.clone(), scripted.clone(), scripted],
        );
        let indices: Vec<usize> = accessibility
            .elements(&window)?
            .iter()
            .map(|element| element.index)
            .collect();
        assert_eq!(indices, vec![0, 1, 2]);
        Ok(())
    }

    #[test]
    fn accessibility_focus_requests_are_recorded_in_order() -> Result<(), Box<dyn std::error::Error>>
    {
        let first = sample_window("Editor");
        let second = sample_window("Terminal");
        let accessibility = FakeAccessibility::new();
        accessibility.focus(&first)?;
        accessibility.focus(&second)?;
        assert_eq!(accessibility.focused(), vec![first, second]);
        Ok(())
    }
}
