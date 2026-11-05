//! `CronJob` (`swarms/structs/cron_job.py` port): schedule an agent on an
//! interval ("30s", "5m", "1h", "2d"), with consecutive-error budget, callback
//! hook, and a cancellable background handle.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::error::{Result, SwarmsError};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Parse an interval string ("45s", "10second", "5m", "3minutes", "1h", "2days").
pub fn parse_interval(spec: &str) -> Result<std::time::Duration> {
    let spec = spec.trim().to_lowercase();
    let (number, unit): (String, String) = {
        let split = spec
            .find(|c: char| !c.is_ascii_digit())
            .ok_or_else(|| SwarmsError::invalid(format!("interval '{spec}' has no unit")))?;
        (spec[..split].to_owned(), spec[split..].trim().to_owned())
    };
    let value: u64 = number
        .parse()
        .map_err(|_| SwarmsError::invalid(format!("invalid interval number in '{spec}'")))?;
    if value == 0 {
        return Err(SwarmsError::invalid("interval must be greater than zero"));
    }
    let seconds = match unit.as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => value,
        "m" | "min" | "mins" | "minute" | "minutes" => value * 60,
        "h" | "hr" | "hour" | "hours" => value * 3600,
        "d" | "day" | "days" => value * 86400,
        other => {
            return Err(SwarmsError::invalid(format!(
                "unknown interval unit '{other}'"
            )))
        }
    };
    Ok(std::time::Duration::from_secs(seconds))
}

/// Callback invoked after each run: (agent_output, task, metadata).
pub type CronCallback = Arc<dyn Fn(&str, &str, &Value) + Send + Sync>;

/// A scheduled agent job.
pub struct CronJob {
    agent: Arc<SwarmAgent>,
    interval: std::time::Duration,
    job_id: String,
    callback: Option<CronCallback>,
    max_consecutive_errors: Option<u32>,
    running: Arc<AtomicBool>,
    stop: CancellationToken,
    executions: Arc<AtomicU64>,
    errors: Arc<AtomicU64>,
}

impl CronJob {
    pub fn new(
        agent: Arc<SwarmAgent>,
        interval: std::time::Duration,
        callback: Option<CronCallback>,
        max_consecutive_errors: Option<u32>,
    ) -> Self {
        Self {
            agent,
            interval,
            job_id: crate::swarms::types::generate_id("cron"),
            callback,
            max_consecutive_errors,
            running: Arc::new(AtomicBool::new(false)),
            stop: CancellationToken::new(),
            executions: Arc::new(AtomicU64::new(0)),
            errors: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Convenience: parse the interval from a string ("30s", "5m", ...).
    pub fn every(agent: Arc<SwarmAgent>, interval: &str) -> Result<Self> {
        Ok(Self::new(agent, parse_interval(interval)?, None, None))
    }

    pub fn job_id(&self) -> &str {
        &self.job_id
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn execution_stats(&self) -> (u64, u64) {
        (
            self.executions.load(Ordering::Relaxed),
            self.errors.load(Ordering::Relaxed),
        )
    }

    /// Run the task once immediately.
    pub async fn run_once(&self, task: &str) -> Result<String> {
        self.agent.run(task).await
    }

    /// Start the scheduled loop in the background (`start()`).
    pub fn start(self: &Arc<Self>, task: impl Into<String>) {
        let job = self.clone();
        let task = task.into();
        self.running.store(true, Ordering::Relaxed);
        let stop = job.stop.clone();
        tokio::spawn(async move {
            let mut consecutive_errors: u32 = 0;
            let mut interval = tokio::time::interval(job.interval);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = interval.tick() => {
                        let result = job.agent.run(&task).await;
                        job.executions.fetch_add(1, Ordering::Relaxed);
                        match &result {
                            Ok(output) => {
                                consecutive_errors = 0;
                                if let Some(callback) = &job.callback {
                                    callback(output, &task, &serde_json::json!({
                                        "job_id": job.job_id,
                                        "agent": job.agent.name,
                                    }));
                                }
                            }
                            Err(_) => {
                                job.errors.fetch_add(1, Ordering::Relaxed);
                                consecutive_errors += 1;
                            }
                        }
                        if let Some(max) = job.max_consecutive_errors {
                            if consecutive_errors >= max {
                                tracing::error!(job = %job.job_id, consecutive_errors, "cron job exceeded consecutive error budget; stopping");
                                break;
                            }
                        }
                    }
                }
            }
            job.running.store(false, Ordering::Relaxed);
        });
    }

    /// Stop the scheduled loop (`stop()`).
    pub fn stop(&self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;

    #[test]
    fn interval_parsing() {
        assert_eq!(
            parse_interval("45s").unwrap(),
            std::time::Duration::from_secs(45)
        );
        assert_eq!(
            parse_interval("5m").unwrap(),
            std::time::Duration::from_secs(300)
        );
        assert_eq!(
            parse_interval("2hours").unwrap(),
            std::time::Duration::from_secs(7200)
        );
        assert_eq!(
            parse_interval("1d").unwrap(),
            std::time::Duration::from_secs(86400)
        );
        assert!(parse_interval("0m").is_err());
        assert!(parse_interval("5").is_err());
        assert!(parse_interval("5weeks").is_err());
    }

    #[tokio::test]
    async fn cron_executes_on_interval_and_stops() {
        let agent = Arc::new(SwarmAgent::new(
            "ticker",
            Arc::new(ScriptedLlm::from_texts(vec!["tick"])),
        ));
        let job = Arc::new(CronJob::new(
            agent,
            std::time::Duration::from_millis(50),
            None,
            Some(3),
        ));
        job.start("report the time");
        tokio::time::sleep(std::time::Duration::from_millis(180)).await;
        assert!(job.is_running());
        let (executions, _) = job.execution_stats();
        assert!(executions >= 1);
        job.stop();
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert!(!job.is_running());
    }
}
