// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\background_jobs.rs
// original inline module name: tests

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

        let priorities: Vec<u8> = std::iter::from_fn(|| waiting.pop().map(|item| item.priority)).collect();
        assert_eq!(priorities, vec![3, 2, 1, 0]);
    }

    #[test]
    fn equal_priority_is_fifo() {
        let mut waiting = BinaryHeap::new();
        waiting.push(ticket("normal", 8));
        waiting.push(ticket("normal", 3));
        waiting.push(ticket("normal", 5));

        let sequence: Vec<u64> = std::iter::from_fn(|| waiting.pop().map(|item| item.sequence)).collect();
        assert_eq!(sequence, vec![3, 5, 8]);
    }
