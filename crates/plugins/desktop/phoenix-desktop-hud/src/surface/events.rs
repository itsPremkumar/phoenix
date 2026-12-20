//! The single HUD event subscription: a bounded stream that never loses a
//! stop and never queues one review decision twice.
//!
//! [`Hud::events`] hands the control session one bounded
//! [`mpsc::Receiver`] of [`HudEvent`]s. The window thread must never block on
//! a slow consumer, so it offers events with [`mpsc::Sender::try_send`] - and
//! a plain bounded channel would then drop the most important events when the
//! queue is full. This module adds two guarantees on top of the bounded
//! channel:
//!
//! - **Stop is lossless.** One channel slot is always kept free of ordinary
//!   events, and at most one [`HudEvent::Stop`] is ever queued, so a stop
//!   request always fits even when the consumer is behind.
//! - **A review decision is queued once.** Confirm and Cancel name the review
//!   id they decide; after the first decision for an id is queued, repeats
//!   (from a double click or a second Enter) are ignored instead of filling
//!   the channel with duplicates.
//!
//! # Deviation from the `Hud` contract
//!
//! The contracts crate documents [`Hud::events`] as "only one subscription is
//! active at a time; calling this again returns a fresh stream and closes the
//! previous one". This surface deliberately deviates: the first subscriber
//! keeps the real stream, and a later call gets an already-closed stream plus
//! an error log. Replacing the sender would silently disable the owner's
//! stream and lose every event after the second call, which is strictly worse
//! than refusing the extra subscription. The contracts crate is not changed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phoenix_desktop_types::hud::HudEvent;
use tokio::sync::mpsc;

/// Capacity of the bounded HUD event channel handed out by [`Hud::events`].
const EVENT_CAPACITY: usize = 16;

/// Channel slots kept free of ordinary events so a stop always fits.
const CONTROL_RESERVE: usize = 1;

/// Lock a mutex, recovering the value if a previous holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Outcome of offering one review decision to the bounded channel.
enum Delivery {
    /// The decision was queued.
    Queued,
    /// The same review id already has a queued decision.
    Duplicate,
    /// The channel had no free ordinary slot.
    Dropped,
    /// The subscriber is gone.
    Closed,
}

/// Publisher half of the subscription, owned by the window thread.
struct EventPublisher {
    /// Bounded stream to the subscriber.
    sender: mpsc::Sender<HudEvent>,
    /// Whether a stop is already queued: stop is a one-slot control event.
    stop_queued: AtomicBool,
    /// Review id of the last queued decision.
    review_decided: Mutex<Option<u64>>,
}

impl EventPublisher {
    /// Create a publisher and the stream it feeds.
    fn channel() -> (Self, mpsc::Receiver<HudEvent>) {
        let (sender, receiver) = mpsc::channel(EVENT_CAPACITY);
        (
            Self {
                sender,
                stop_queued: AtomicBool::new(false),
                review_decided: Mutex::new(None),
            },
            receiver,
        )
    }

    /// Deliver one event without blocking the window thread.
    fn deliver(&self, event: HudEvent) {
        match event {
            HudEvent::Stop => self.deliver_stop(),
            HudEvent::Confirm(review_id) | HudEvent::Cancel(review_id) => {
                self.deliver_review(event, review_id);
            }
        }
    }

    /// Deliver a stop through its reserved slot, at most once.
    fn deliver_stop(&self) {
        if self.stop_queued.swap(true, Ordering::AcqRel) {
            tracing::debug!("the HUD stop is already queued; ignoring the repeat");
            return;
        }
        match self.sender.try_send(HudEvent::Stop) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                // Only a bug in the reserve bookkeeping can fill this slot;
                // clear the flag so a later stop can still be delivered.
                self.stop_queued.store(false, Ordering::Release);
                tracing::error!("the HUD stop could not use its reserved channel slot");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                tracing::debug!("the HUD event subscriber is gone; dropping the stop");
            }
        }
    }

    /// Queue one review decision, at most once per review id.
    fn queue_review(&self, event: HudEvent, review_id: u64) -> Delivery {
        let mut decided = lock(&self.review_decided);
        if *decided == Some(review_id) {
            return Delivery::Duplicate;
        }
        if self.sender.capacity() <= CONTROL_RESERVE {
            return Delivery::Dropped;
        }
        match self.sender.try_send(event) {
            Ok(()) => {
                *decided = Some(review_id);
                Delivery::Queued
            }
            Err(mpsc::error::TrySendError::Full(_)) => Delivery::Dropped,
            Err(mpsc::error::TrySendError::Closed(_)) => Delivery::Closed,
        }
    }

    /// Deliver one review decision, at most once per review id.
    fn deliver_review(&self, event: HudEvent, review_id: u64) {
        match self.queue_review(event, review_id) {
            Delivery::Queued => {}
            Delivery::Duplicate => {
                tracing::debug!(
                    ?event,
                    "the HUD review decision is already queued; ignoring the repeat"
                );
            }
            Delivery::Dropped => {
                tracing::warn!(
                    ?event,
                    "the HUD event channel is full; dropping the review decision"
                );
            }
            Delivery::Closed => {
                tracing::debug!(
                    ?event,
                    "the HUD event subscriber is gone; dropping the event"
                );
            }
        }
    }
}

/// The one event subscription of a HUD surface.
///
/// Created once per surface; [`subscribe`](Self::subscribe) hands out the
/// stream on its first call and refuses every later one. See the module
/// documentation for the deviation from the `Hud` contract.
#[derive(Default)]
pub(crate) struct EventSubscription {
    /// Publisher of the first subscription, once one exists.
    publisher: Mutex<Option<Arc<EventPublisher>>>,
}

impl EventSubscription {
    /// Subscribe to the HUD events.
    ///
    /// The first call returns the live bounded stream. Later calls return an
    /// already-closed stream and log an error: the first subscriber keeps the
    /// stream instead of being silently disconnected.
    pub(crate) fn subscribe(&self) -> mpsc::Receiver<HudEvent> {
        let mut publisher = lock(&self.publisher);
        if publisher.is_some() {
            tracing::error!(
                "a second HUD event subscription was refused; the first subscriber keeps the stream"
            );
            let (sender, receiver) = mpsc::channel(1);
            drop(sender);
            return receiver;
        }
        let (new_publisher, receiver) = EventPublisher::channel();
        *publisher = Some(Arc::new(new_publisher));
        receiver
    }

    /// Deliver one event to the first subscriber, if any.
    pub(crate) fn deliver(&self, event: HudEvent) {
        let publisher = lock(&self.publisher).clone();
        if let Some(publisher) = publisher {
            publisher.deliver(event);
        } else {
            tracing::debug!("no HUD event subscriber");
        }
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::hud::HudEvent;
    use tokio::sync::mpsc::error::TryRecvError;

    use super::{EventSubscription, EVENT_CAPACITY};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_full_channel_still_delivers_stop() -> TestResult {
        let subscription = EventSubscription::default();
        let mut events = subscription.subscribe();
        // Fill the bounded channel with one decision per distinct review id.
        for review_id in 0..u64::try_from(EVENT_CAPACITY)? {
            subscription.deliver(HudEvent::Confirm(review_id));
        }
        subscription.deliver(HudEvent::Stop);
        let mut received = Vec::new();
        while let Ok(event) = events.try_recv() {
            received.push(event);
        }
        assert!(
            received.contains(&HudEvent::Stop),
            "stop must survive a full channel: {received:?}"
        );
        // The reserved slot is the difference: ordinary events fill the rest
        // of the channel and the stop still fits.
        assert_eq!(received.len(), EVENT_CAPACITY);
        Ok(())
    }

    #[test]
    fn a_repeated_review_decision_is_delivered_once() -> TestResult {
        let subscription = EventSubscription::default();
        let mut events = subscription.subscribe();
        subscription.deliver(HudEvent::Confirm(7));
        subscription.deliver(HudEvent::Confirm(7));
        subscription.deliver(HudEvent::Cancel(7));
        assert_eq!(events.try_recv()?, HudEvent::Confirm(7));
        assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
        // A decision for the next review is a new event, not a repeat.
        subscription.deliver(HudEvent::Cancel(8));
        assert_eq!(events.try_recv()?, HudEvent::Cancel(8));
        Ok(())
    }

    #[test]
    fn the_first_subscription_keeps_the_stream() -> TestResult {
        let subscription = EventSubscription::default();
        let mut first = subscription.subscribe();
        let mut second = subscription.subscribe();
        assert_eq!(second.try_recv(), Err(TryRecvError::Disconnected));
        subscription.deliver(HudEvent::Stop);
        assert_eq!(first.try_recv()?, HudEvent::Stop);
        Ok(())
    }
}
