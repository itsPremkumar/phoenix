//! Input-event classification and the (not yet available) takeover listener.
//!
//! The low-level hook (`WH_KEYBOARD_LL`/`WH_MOUSE_LL`) is raw `Win32` and would
//! add unsafe sites while the equivalent FFI still exists in `phoenix-computer`,
//! so the listener is isolated here and reports itself as lost. The pure
//! classifier the hook will feed is implemented and tested.

use phoenix_desktop_types::InputSignal;
use tokio::sync::mpsc;

use crate::events::lost_listener;

/// The `LLKHF_INJECTED` bit of `KBDLLHOOKSTRUCT::flags`.
///
/// Only the classifier below reads hook flags today: the low-level hook itself
/// is not available yet, so the constant is compiled for the classifier tests.
#[cfg(test)]
pub(crate) const KEYBOARD_INJECTED_FLAG: u32 = 0x10;

/// The `LLMHF_INJECTED` bit of `MSLLHOOKSTRUCT::flags`.
#[cfg(test)]
pub(crate) const MOUSE_INJECTED_FLAG: u32 = 0x01;

/// True when a low-level hook event was produced by software, not a person.
///
/// An event is injected when the OS sets one of its injected bits or when its
/// `dwExtraInfo` carries our session tag. The tag covers software that injects
/// without the OS flag; the OS bit covers other software's synthetic input.
///
/// The hook that will call this is not available yet, so the classifier is
/// compiled for its tests only.
#[cfg(test)]
pub(crate) fn classify_injected(flags: u32, extra_info: usize, session_tag: usize) -> bool {
    extra_info == session_tag || flags & (KEYBOARD_INJECTED_FLAG | MOUSE_INJECTED_FLAG) != 0
}

/// Subscribe to the system-wide input stream.
///
/// The stream reports [`InputSignal::ListenerLost`] immediately because the
/// low-level hook needs an FFI boundary that is not approved yet; no events
/// follow.
pub(crate) fn input_events() -> mpsc::Receiver<InputSignal> {
    lost_listener("the Windows low-level input hook is not available in this build")
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::InputSignal;

    use super::{classify_injected, input_events, KEYBOARD_INJECTED_FLAG, MOUSE_INJECTED_FLAG};

    const SESSION_TAG: usize = 0x0DE0_5001;

    #[test]
    fn our_session_tag_marks_an_event_as_injected() {
        assert!(classify_injected(0, SESSION_TAG, SESSION_TAG));
    }

    #[test]
    fn the_os_injected_flag_marks_an_event_as_injected() {
        assert!(classify_injected(KEYBOARD_INJECTED_FLAG, 0, SESSION_TAG));
        assert!(classify_injected(MOUSE_INJECTED_FLAG, 0, SESSION_TAG));
    }

    #[test]
    fn an_event_without_flags_or_tag_is_physical() {
        assert!(!classify_injected(0, 0, SESSION_TAG));
        assert!(!classify_injected(0, 99, SESSION_TAG));
    }

    #[tokio::test]
    async fn the_input_stream_reports_the_listener_as_lost() {
        let mut stream = input_events();
        assert!(matches!(
            stream.recv().await,
            Some(InputSignal::ListenerLost { .. })
        ));
    }
}
