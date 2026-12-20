//! End-to-end owner loop: observe, act, review, takeover and stop against the
//! deterministic driver and HUD fakes.

use std::sync::Arc;

use phoenix_desktop_control::{Owner, Takeover};
use phoenix_desktop_types::testing::{CaptureStep, FakeDriver, FakeHud};
use phoenix_desktop_types::{
    Action, Envelope, HudEvent, InputEvent, InputKind, InputProvenance, MouseButton, NormPoint,
    Primitive, SafetyPolicy, SessionState, Target,
};

/// Let the owner and takeover tasks run until they park again.
async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

fn point(x: f64, y: f64) -> Target {
    Target::Point(Box::new(NormPoint { x, y }))
}

#[tokio::test]
async fn observe_click_verify_stop_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    // 0. One owner and one takeover listener over the fakes.
    let driver = Arc::new(FakeDriver::new());
    let hud = Arc::new(FakeHud::new());
    let (handle, owner_task) =
        Owner::new(driver.clone(), hud.clone(), SafetyPolicy::default()).spawn();
    let _takeover = Takeover::watch(driver.clone(), handle.clone());

    // 1. Capture an observation and build the envelope the planner would use.
    let observation = handle.capture().await?;
    assert_eq!(handle.status().state, SessionState::Active);
    let first_envelope = Envelope {
        observation_id: observation.id,
        revision: 0,
    };

    // 2. A benign click executes once, in primitive order.
    handle.submit(
        first_envelope,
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

    // 3. A destructive action parks in Reviewing and runs only after the HUD
    //    confirms its review id.
    let observation = handle.capture().await?;
    handle.submit(
        Envelope {
            observation_id: observation.id,
            revision: 1,
        },
        Action::Type {
            text: "delete draft".into(),
        },
    )?;
    settle().await;
    assert_eq!(handle.status().state, SessionState::Reviewing);
    let Some(review_id) = handle.status().review_id else {
        return Err("the review prompt has no id".into());
    };
    assert_eq!(driver.performed().len(), 3);
    assert!(hud.send_event(HudEvent::Confirm(review_id)));
    settle().await;
    assert_eq!(handle.status().state, SessionState::Active);
    assert_eq!(
        driver.performed().last(),
        Some(&Primitive::Text {
            text: "delete draft".into()
        })
    );

    // 4. Injected input never pauses; physical input does; resume recovers.
    let key = |provenance| InputEvent {
        kind: InputKind::Key {
            name: "a".into(),
            pressed: true,
        },
        provenance,
        at_ms: 1,
    };
    assert!(driver.send_input(key(InputProvenance::SelfInjected)));
    settle().await;
    assert_eq!(handle.status().state, SessionState::Active);
    assert!(driver.send_input(key(InputProvenance::Physical)));
    settle().await;
    assert_eq!(handle.status().state, SessionState::Paused);
    handle.resume().await?;
    assert_eq!(handle.status().state, SessionState::Active);

    // 5. Stop terminates the session and releases the held key.
    let observation = handle.capture().await?;
    handle.submit(
        Envelope {
            observation_id: observation.id,
            revision: 2,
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
    handle.stop().await?;
    assert_eq!(handle.status().state, SessionState::Terminated);
    assert_eq!(driver.held_inputs(), Vec::new());
    assert_eq!(
        driver.performed().last(),
        Some(&Primitive::Key {
            name: "ctrl".into(),
            pressed: false
        })
    );

    // The HUD was hidden before and restored after every capture.
    let steps = hud.capture_steps();
    assert_ne!(steps, Vec::new());
    assert_eq!(steps.len() % 2, 0);
    assert!(steps
        .chunks(2)
        .all(|pair| matches!(pair, [CaptureStep::Hidden, CaptureStep::Restored])));

    owner_task.await?;
    Ok(())
}
