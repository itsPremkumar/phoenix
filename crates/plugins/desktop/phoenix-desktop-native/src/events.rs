//! The bounded input-event stream shared by the platform backends.

use phoenix_desktop_types::InputSignal;
use tokio::sync::mpsc;

/// Capacity of the bounded input-event channel.
///
/// The hook producer never blocks: when the consumer falls behind, the channel
/// fills and the producer reports the overflow instead of stalling input.
pub(crate) const INPUT_EVENT_BUFFER: usize = 64;

/// Build an input-event stream that reports the listener as lost.
///
/// Used when the platform cannot deliver input events at all and when a
/// subscription could not be established; the consumer sees one
/// [`InputSignal::ListenerLost`] and treats input as unsafe.
pub(crate) fn lost_listener(reason: &str) -> mpsc::Receiver<InputSignal> {
    let (sender, receiver) = mpsc::channel(INPUT_EVENT_BUFFER);
    let signal = InputSignal::ListenerLost {
        reason: reason.to_string(),
    };
    match sender.try_send(signal) {
        Ok(()) => {}
        Err(error) => tracing::warn!(?error, "the input listener could not report its state"),
    }
    receiver
}

#[cfg(test)]
mod tests {
    use super::lost_listener;
    use phoenix_desktop_types::InputSignal;

    #[tokio::test]
    async fn a_lost_listener_is_reported_as_the_first_signal() {
        let mut stream = lost_listener("the hook is unavailable");
        assert!(matches!(
            stream.recv().await,
            Some(InputSignal::ListenerLost { reason }) if reason == "the hook is unavailable"
        ));
        assert!(stream.recv().await.is_none());
    }
}
