//! Physical-input takeover: pause the session when a person uses the desktop.
//!
//! Only input this process injected itself is filtered, so the automation
//! never pauses itself. Input injected by another process is outside our
//! control, and events whose provenance the OS cannot establish are treated as
//! physical (fail closed). A lost input listener pauses the session and is
//! sticky: input stays unsafe until the desktop session is restarted.

use std::sync::Arc;

use phoenix_desktop_types::{Driver, InputEvent, InputKind, InputProvenance, InputSignal};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::owner::ControlHandle;

/// Watches the system input stream for physical takeover.
#[derive(Debug)]
pub struct Takeover;

impl Takeover {
    /// Spawn the listener that pauses the session behind `handle` on physical
    /// input.
    ///
    /// The task ends when the driver's input stream closes; a stream that
    /// closes while the session is live is treated as a lost listener.
    #[must_use]
    pub fn watch(driver: Arc<dyn Driver>, handle: ControlHandle) -> JoinHandle<()> {
        tokio::spawn(async move {
            // Keep the driver alive with the subscription: dropping it would
            // close the input stream under the watcher.
            let events = driver.input_events();
            monitor(events, handle).await;
        })
    }
}

/// Watch one input stream and pause `handle` on takeover or listener loss.
///
/// A lost listener is sticky: [`ControlHandle::listener_lost`] records it so
/// no later resume is accepted. The stream is never re-subscribed here - a
/// fresh subscription is the job of a restarted desktop session - so the
/// watcher stays a simple loop.
async fn monitor(mut events: mpsc::Receiver<InputSignal>, handle: ControlHandle) {
    let deadband = handle.takeover_deadband();
    let mut last_pointer = None;
    while let Some(signal) = events.recv().await {
        match signal {
            InputSignal::Event(event) => {
                if is_takeover(&event, deadband, &mut last_pointer) {
                    handle.pause();
                }
            }
            InputSignal::ListenerLost { reason } => {
                tracing::warn!(%reason, "input listener lost; pausing the desktop session");
                handle.listener_lost();
            }
        }
    }
    if !handle.status().state.is_terminal() {
        tracing::warn!("the input stream closed; pausing the desktop session");
        handle.listener_lost();
    }
}

/// True when `event` is input that should pause automation.
///
/// Only [`InputProvenance::SelfInjected`] - the automation's own synthetic
/// input - is ignored. [`InputProvenance::OtherInjected`] is input another
/// process injected and is treated as takeover, and [`InputProvenance::Unknown`]
/// is treated as physical because the OS could not prove otherwise. A key
/// press counts; a pointer move counts once it leaves the deadband around the
/// previous pointer position.
fn is_takeover(
    event: &InputEvent,
    deadband_px: i32,
    last_pointer: &mut Option<(i32, i32)>,
) -> bool {
    if event.provenance == InputProvenance::SelfInjected {
        return false;
    }
    match &event.kind {
        InputKind::Key { pressed, .. } => *pressed,
        InputKind::PointerMove { x, y } => match *last_pointer {
            None => {
                *last_pointer = Some((*x, *y));
                false
            }
            Some((last_x, last_y)) => {
                let dx = i64::from(*x) - i64::from(last_x);
                let dy = i64::from(*y) - i64::from(last_y);
                let deadband = i64::from(deadband_px);
                // Keep the anchor on small moves so a slow drift still adds up.
                let moved = dx * dx + dy * dy > deadband * deadband;
                if moved {
                    *last_pointer = Some((*x, *y));
                }
                moved
            }
        },
        InputKind::Button { .. } | InputKind::Wheel { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_desktop_types::testing::{FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        Action, ControlError, Envelope, InputEvent, InputKind, InputProvenance, Primitive,
        SafetyPolicy, SessionState,
    };
    use tokio::sync::mpsc;

    use super::{is_takeover, monitor, Takeover};
    use crate::support::{self, settle};

    fn event(kind: InputKind, provenance: InputProvenance) -> InputEvent {
        InputEvent {
            kind,
            provenance,
            at_ms: 1,
        }
    }

    fn key(provenance: InputProvenance) -> InputEvent {
        event(
            InputKind::Key {
                name: "a".into(),
                pressed: true,
            },
            provenance,
        )
    }

    #[test]
    fn pointer_moves_pause_only_past_the_deadband() {
        let mut last = None;
        let physical = InputProvenance::Physical;
        let first = event(InputKind::PointerMove { x: 100, y: 100 }, physical);
        assert!(
            !is_takeover(&first, 8, &mut last),
            "first move is the baseline"
        );
        let small = event(InputKind::PointerMove { x: 104, y: 103 }, physical);
        assert!(!is_takeover(&small, 8, &mut last), "inside the deadband");
        let large = event(InputKind::PointerMove { x: 120, y: 100 }, physical);
        assert!(is_takeover(&large, 8, &mut last), "past the deadband");
    }

    #[test]
    fn only_self_injected_input_is_ignored() {
        let cases = [
            (InputProvenance::Physical, true),
            (InputProvenance::SelfInjected, false),
            (InputProvenance::OtherInjected, true),
            (InputProvenance::Unknown, true),
        ];
        for (provenance, expected) in cases {
            let mut last = None;
            assert_eq!(
                is_takeover(&key(provenance), 8, &mut last),
                expected,
                "key press with {provenance:?}"
            );

            let mut last = None;
            let baseline = event(InputKind::PointerMove { x: 100, y: 100 }, provenance);
            assert!(
                !is_takeover(&baseline, 8, &mut last),
                "the first move is the baseline for {provenance:?}"
            );
            let moved = event(InputKind::PointerMove { x: 200, y: 100 }, provenance);
            assert_eq!(
                is_takeover(&moved, 8, &mut last),
                expected,
                "pointer move past the deadband with {provenance:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_physical_key_pauses_but_an_injected_key_does_not(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        assert!(driver.send_input(key(InputProvenance::SelfInjected)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Active);

        assert!(driver.send_input(key(InputProvenance::Physical)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);

        handle.resume().await?;
        assert_eq!(handle.status().state, SessionState::Active);
        Ok(())
    }

    #[tokio::test]
    async fn unknown_provenance_pauses_like_physical_input(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        assert!(driver.send_input(key(InputProvenance::Unknown)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        Ok(())
    }

    #[tokio::test]
    async fn a_lost_listener_pauses_the_session() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        assert!(driver.send_listener_lost("hook removed"));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        Ok(())
    }

    #[tokio::test]
    async fn a_lost_listener_blocks_resume_until_restart() -> Result<(), Box<dyn std::error::Error>>
    {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        assert!(driver.send_listener_lost("hook removed"));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);

        match handle.resume().await {
            Err(ControlError::InvalidRequest(message)) => {
                assert!(message.contains("listener"), "message `{message}`");
                assert!(message.contains("restart"), "message `{message}`");
            }
            other => return Err(format!("expected a typed refusal, got {other:?}").into()),
        }
        assert_eq!(
            handle.status().state,
            SessionState::Paused,
            "the unhealthy flag is sticky and never clears"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_closed_input_stream_while_live_blocks_resume_too(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver, hud, SafetyPolicy::default());
        // A driver whose input stream is already closed: the watcher sees the
        // close while the session is live.
        let (sender, receiver) = mpsc::channel(1);
        drop(sender);
        let watcher = tokio::spawn(monitor(receiver, handle.clone()));

        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        assert!(matches!(
            handle.resume().await,
            Err(ControlError::InvalidRequest(message)) if message.contains("restart")
        ));
        watcher.await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_session_without_listener_loss_resumes_normally(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        assert!(driver.send_input(key(InputProvenance::Physical)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        handle.resume().await?;
        assert_eq!(handle.status().state, SessionState::Active);
        Ok(())
    }

    #[tokio::test]
    async fn physical_takeover_pauses_and_releases_held_inputs(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let _takeover = Takeover::watch(driver.clone(), handle.clone());

        let observation = handle.capture().await?;
        handle.submit(
            Envelope {
                observation_id: observation.id,
                revision: 0,
            },
            Action::Key {
                chord: "ctrl".into(),
                down: true,
            },
        )?;
        settle().await;
        assert_eq!(
            driver.held_inputs(),
            vec![Primitive::Key {
                name: "ctrl".into(),
                pressed: true
            }]
        );

        assert!(driver.send_input(key(InputProvenance::Physical)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        assert_eq!(driver.held_inputs(), Vec::new());
        assert_eq!(
            driver.performed().last(),
            Some(&Primitive::Key {
                name: "ctrl".into(),
                pressed: false
            })
        );
        Ok(())
    }
}
