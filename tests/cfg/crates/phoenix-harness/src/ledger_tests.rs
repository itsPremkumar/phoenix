// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\ledger.rs
// original inline module name: tests

    use super::*;

    fn closed_ledger(k: usize) -> Ledger {
        let mut ledger = Ledger::new("agg", "task-1", k);
        for index in 1..=k {
            ledger.rollout(format!("base{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.rollout(format!("inv{index}"), 0.0, false);
            ledger.rollout(format!("dom{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.rollout(format!("agg{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.session(format!("inv{index}"), 0.0, false, 1);
            ledger.session(format!("dom{index}"), 0.0, false, 1);
            ledger.session(format!("agg{index}"), 0.0, false, 1);
        }
        ledger
