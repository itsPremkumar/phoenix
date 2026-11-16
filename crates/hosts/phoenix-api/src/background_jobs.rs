use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering},
    Arc,
};

use tokio::sync::{oneshot, Mutex, Notify, OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(crate) struct BackgroundJobDispatcher {
    inner: Arc<Inner>,
}

struct Inner {
    waiting: Mutex<BinaryHeap<Ticket>>,
    notify: Notify,
    active_slots: Arc<Semaphore>,
    sequence: AtomicU64,
    worker_started: AtomicBool,
}

struct Ticket {
    priority: u8,
    sequence: u64,
    cancellation: CancellationToken,
    response: oneshot::Sender<OwnedSemaphorePermit>,
}

impl PartialEq for Ticket {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.sequence == other.sequence
    }
}

impl Eq for Ticket {}

impl PartialOrd for Ticket {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ticket {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl BackgroundJobDispatcher {
    pub(crate) fn new(active_slots: Arc<Semaphore>) -> Self {
        Self {
            inner: Arc::new(Inner {
                waiting: Mutex::new(BinaryHeap::new()),
                notify: Notify::new(),
                active_slots,
                sequence: AtomicU64::new(0),
                worker_started: AtomicBool::new(false),
            }),
        }
    }

    pub(crate) async fn acquire(
        &self,
        priority: &str,
        cancellation: CancellationToken,
    ) -> Option<OwnedSemaphorePermit> {
        self.ensure_worker();
        let (response, receiver) = oneshot::channel();
        let ticket = Ticket {
            priority: priority_rank(priority),
            sequence: self.inner.sequence.fetch_add(1, AtomicOrdering::Relaxed),
            cancellation: cancellation.clone(),
            response,
        };
        self.inner.waiting.lock().await.push(ticket);
        self.inner.notify.notify_one();

        tokio::select! {
            biased;
            _ = cancellation.cancelled() => {
                self.inner.notify.notify_one();
                None
            }
            result = receiver => result.ok(),
        }
    }

    fn ensure_worker(&self) {
        if self
            .inner
            .worker_started
            .compare_exchange(false, true, AtomicOrdering::AcqRel, AtomicOrdering::Acquire)
            .is_ok()
        {
            let inner = self.inner.clone();
            tokio::spawn(dispatch(inner));
        }
    }
}

fn priority_rank(priority: &str) -> u8 {
    match priority {
        "critical" => 3,
        "high" => 2,
        "normal" => 1,
        _ => 0,
    }
}

async fn dispatch(inner: Arc<Inner>) {
    loop {
        let ticket = loop {
            let notified = inner.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let next = {
                let mut waiting = inner.waiting.lock().await;
                waiting.retain(|ticket| {
                    !ticket.cancellation.is_cancelled() && !ticket.response.is_closed()
                });
                waiting.pop()
            };
            if let Some(ticket) = next {
                break ticket;
            }
            notified.await;
        };

        if ticket.cancellation.is_cancelled() || ticket.response.is_closed() {
            continue;
        }

        let notified = inner.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        tokio::select! {
            biased;
            permit = inner.active_slots.clone().acquire_owned() => {
                let Ok(permit) = permit else { return; };
                if ticket.cancellation.is_cancelled() || ticket.response.is_closed() {
                    drop(permit);
                } else if ticket.response.send(permit).is_err() {
                }
            }
            _ = notified => {
                if !ticket.cancellation.is_cancelled() && !ticket.response.is_closed() {
                    inner.waiting.lock().await.push(ticket);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{priority_rank, Ticket};
    use std::collections::BinaryHeap;
    use tokio::sync::oneshot;
    use tokio_util::sync::CancellationToken;

    fn ticket(priority: &str, sequence: u64) -> Ticket {
        let (response, _receiver) = oneshot::channel();
        Ticket {
            priority: priority_rank(priority),
            sequence,
            cancellation: CancellationToken::new(),
            response,
        }
    }

    #[test]
    fn higher_priority_precedes_lower_priority() {
        let mut waiting = BinaryHeap::new();
        waiting.push(ticket("low", 0));
        waiting.push(ticket("normal", 1));
        waiting.push(ticket("critical", 2));
        waiting.push(ticket("high", 3));

        let priorities: Vec<u8> =
            std::iter::from_fn(|| waiting.pop().map(|item| item.priority)).collect();
        assert_eq!(priorities, vec![3, 2, 1, 0]);
    }

    #[test]
    fn equal_priority_is_fifo() {
        let mut waiting = BinaryHeap::new();
        waiting.push(ticket("normal", 8));
        waiting.push(ticket("normal", 3));
        waiting.push(ticket("normal", 5));

        let sequence: Vec<u64> =
            std::iter::from_fn(|| waiting.pop().map(|item| item.sequence)).collect();
        assert_eq!(sequence, vec![3, 5, 8]);
    }
}
