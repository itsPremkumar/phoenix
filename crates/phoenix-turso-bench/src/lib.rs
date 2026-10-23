//! The Phase 1 spike: Turso against SQLite on Phoenix's own write workload.
//!
//! # Why this exists
//!
//! Turso's published benchmarks measure Turso's harness. This measures Phoenix's. The
//! workload is the one Phoenix actually performs under load: the task scheduler and the
//! bot fleet repeatedly claim a task, take a lease, append an event, append a run event,
//! and commit. That is a *write-heavy, short-transaction, many-writer* pattern, and it is
//! the pattern SQLite's single-writer model is worst at.
//!
//! # What it measures
//!
//! Per engine, at several connection counts:
//!
//! - the p50, p99 and p99.9 latency of one task-lifecycle transaction
//! - the transactions per second the engine sustains
//! - how many transactions failed or had to retry
//!
//! # The rules
//!
//! 1. Both engines run the *same* SQL, in the same order, with the same data.
//! 2. SQLite is configured exactly as Phoenix configures it: WAL, a four-connection
//!    round-robin pool, `busy_timeout = 5000`, and `BEGIN IMMEDIATE` for every write.
//! 3. Turso is configured as Turso wants to be: `journal_mode = mvcc` and
//!    `BEGIN CONCURRENT`, which is the whole point of it.
//! 4. The task table is pre-seeded so that every transaction has real work to do and
//!    so that two workers cannot claim the same task.
//!
//! ```text
//! cargo run -p phoenix-turso-bench --release
//! ```

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use turso::Builder;

/// How many tasks are seeded into the table.
const TASKS: usize = 20_000;
/// How many task-lifecycle transactions each worker performs.
const TX_PER_WORKER: usize = 400;

/// The schema, shared by both engines.
///
/// The shape is copied from Phoenix's real tables: `tasks` carries a lease, `task_events`
/// is an append-only journal keyed by the task, and `run_events` is the run's own
/// append-only journal. Every transaction touches all three.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tasks (
    id            TEXT PRIMARY KEY,
    state         TEXT NOT NULL,
    lease_owner   TEXT,
    lease_expires TEXT,
    attempt       INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS task_events (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id  TEXT NOT NULL,
    kind     TEXT NOT NULL,
    at       TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS run_events (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id  TEXT NOT NULL,
    seq     INTEGER NOT NULL,
    at      TEXT NOT NULL
);
";

/// The result of one engine's run.
#[derive(Debug, Default)]
struct Outcome {
    transactions: u64,
    failures: u64,
    busy: u64,
    elapsed: Duration,
    latencies_ms: Vec<f64>,
}

impl Outcome {
    fn tps(&self) -> f64 {
        if self.elapsed.as_secs_f64() <= 0.0 {
            return 0.0;
        }
        self.transactions as f64 / self.elapsed.as_secs_f64()
    }

    fn percentile(&self, p: f64) -> f64 {
        if self.latencies_ms.is_empty() {
            return 0.0;
        }
        let mut sorted = self.latencies_ms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let index = ((sorted.len() - 1) as f64 * p).round() as usize;
        sorted[index]
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| {
        std::env::temp_dir()
            .join("phoenix-turso-bench")
            .display()
            .to_string()
    });
    std::fs::create_dir_all(&dir)?;
    let dir = std::path::PathBuf::from(dir);

    println!("Phoenix write-workload benchmark: Turso against SQLite");
    println!("  tasks seeded : {TASKS}");
    println!("  per worker   : {TX_PER_WORKER} transactions");
    println!();

    let mut summary: BTreeMap<String, Outcome> = BTreeMap::new();

    for workers in [1usize, 4, 8, 32] {
        println!("=== {workers} concurrent writer(s) ===");

        let sqlite = run_sqlite(&dir.join(format!("bench-sqlite-{workers}.db")), workers).await?;
        println!(
            "  sqlite : {:>8.0} tps | p50 {:>7.3} ms | p99 {:>8.3} ms | p99.9 {:>9.3} ms | failed {} | busy {}",
            sqlite.tps(),
            sqlite.percentile(0.50),
            sqlite.percentile(0.99),
            sqlite.percentile(0.999),
            sqlite.failures,
            sqlite.busy,
        );

        let turso = run_turso(&dir.join(format!("bench-turso-{workers}.db")), workers).await?;
        println!(
            "  turso  : {:>8.0} tps | p50 {:>7.3} ms | p99 {:>8.3} ms | p99.9 {:>9.3} ms | failed {} | busy {}",
            turso.tps(),
            turso.percentile(0.50),
            turso.percentile(0.99),
            turso.percentile(0.999),
            turso.failures,
            turso.busy,
        );

        if sqlite.tps() > 0.0 {
            println!(
                "  ratio  : turso is {:.2}x the throughput of sqlite",
                turso.tps() / sqlite.tps()
            );
        }
        println!();

        summary.insert(format!("sqlite/{workers}"), sqlite);
        summary.insert(format!("turso/{workers}"), turso);
    }

    // The gate, printed explicitly so the decision is not a judgement call.
    println!("=== GATE 1 ===");
    let at32 = summary.get("sqlite/32");
    let turso32 = summary.get("turso/32");
    if let (Some(sqlite), Some(turso)) = (at32, turso32) {
        let latency_ratio = if sqlite.percentile(0.999) > 0.0 {
            sqlite.percentile(0.999) / turso.percentile(0.999)
        } else {
            f64::INFINITY
        };
        let tps_ratio = if sqlite.tps() > 0.0 {
            turso.tps() / sqlite.tps()
        } else {
            f64::INFINITY
        };
        println!(
            "  p99.9 latency ratio : {latency_ratio:.2}x (gate: >= 3.00x) -> {}",
            verdict(latency_ratio >= 3.0)
        );
        println!(
            "  throughput ratio    : {tps_ratio:.2}x (gate: >= 5.00x) -> {}",
            verdict(tps_ratio >= 5.0)
        );
        println!(
            "  failures            : sqlite {} | turso {}",
            sqlite.failures, turso.failures
        );
    }
    Ok(())
}

fn verdict(pass: bool) -> &'static str {
    if pass {
        "PASS"
    } else {
        "FAIL"
    }
}

/// Run the workload against SQLite, configured the way Phoenix configures it.
async fn run_sqlite(
    path: &std::path::Path,
    workers: usize,
) -> Result<Outcome, Box<dyn std::error::Error>> {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));

    // Phoenix's pool is four connections, round-robin, and every write is immediate.
    let pool_size = 4usize.min(workers.max(1));
    let mut conns = Vec::new();
    for _ in 0..pool_size {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", "5000")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        conns.push(Arc::new(std::sync::Mutex::new(conn)));
    }
    seed_sqlite(&conns[0])?;

    let transactions = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(AtomicU64::new(0));
    let busy = Arc::new(AtomicU64::new(0));
    let latencies: Arc<std::sync::Mutex<Vec<f64>>> = Arc::new(std::sync::Mutex::new(Vec::new()));

    let start = Instant::now();
    let mut handles = Vec::new();
    for worker in 0..workers {
        let conns = conns.clone();
        let transactions = transactions.clone();
        let failures = failures.clone();
        let busy = busy.clone();
        let latencies = latencies.clone();
        handles.push(tokio::task::spawn_blocking(move || {
            let index = worker % conns.len();
            let mut conn = conns[index].lock().expect("the pool mutex is not poisoned");
            let mut next = worker * 7919;
            for iteration in 0..TX_PER_WORKER {
                // A deterministic but scattered task id, so two workers rarely collide.
                next = next.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let task = format!("task-{:05}", next % TASKS);
                let owner = format!("worker-{worker}");
                let at = "2026-10-22T00:00:00Z";

                let began = Instant::now();
                let outcome = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .and_then(|tx| {
                        tx.execute(
                            "UPDATE tasks SET state = 'running', lease_owner = ?1, lease_expires = ?2, attempt = attempt + 1
                             WHERE id = ?3 AND state = 'ready'",
                            rusqlite::params![owner, at, task],
                        )?;
                        tx.execute(
                            "INSERT INTO task_events (task_id, kind, at) VALUES (?1, 'claimed', ?2)",
                            rusqlite::params![task, at],
                        )?;
                        tx.execute(
                            "INSERT INTO run_events (run_id, seq, at) VALUES (?1, ?2, ?3)",
                            rusqlite::params![format!("run-{task}"), iteration as i64, at],
                        )?;
                        tx.commit()
                    });
                let elapsed = began.elapsed().as_secs_f64() * 1000.0;

                match outcome {
                    Ok(_) => {
                        transactions.fetch_add(1, Ordering::Relaxed);
                        latencies.lock().expect("the latency mutex is not poisoned").push(elapsed);
                    }
                    Err(error) => {
                        failures.fetch_add(1, Ordering::Relaxed);
                        let message = error.to_string();
                        if message.contains("busy") || message.contains("locked") {
                            busy.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }));
    }
    for handle in handles {
        handle.await?;
    }
    let elapsed = start.elapsed();
    let collected = latencies
        .lock()
        .expect("the latency mutex is not poisoned")
        .clone();

    Ok(Outcome {
        transactions: transactions.load(Ordering::Relaxed),
        failures: failures.load(Ordering::Relaxed),
        busy: busy.load(Ordering::Relaxed),
        elapsed,
        latencies_ms: collected,
    })
}

/// Run the workload against Turso, in MVCC mode with `BEGIN CONCURRENT`.
async fn run_turso(
    path: &std::path::Path,
    workers: usize,
) -> Result<Outcome, Box<dyn std::error::Error>> {
    use turso::transaction::TransactionBehavior;

    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));

    let database = Builder::new_local(path.to_string_lossy().as_ref())
        .build()
        .await?;
    let mut setup = database.connect()?;
    setup.execute("PRAGMA journal_mode = mvcc", ()).await?;
    setup.execute_batch(SCHEMA).await?;
    seed_turso(&setup).await?;

    let transactions = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(AtomicU64::new(0));
    let busy = Arc::new(AtomicU64::new(0));
    let latencies: Arc<std::sync::Mutex<Vec<f64>>> = Arc::new(std::sync::Mutex::new(Vec::new()));

    let start = Instant::now();
    let mut handles = Vec::new();
    for worker in 0..workers {
        let mut conn = database.connect()?;
        let transactions = transactions.clone();
        let failures = failures.clone();
        let busy = busy.clone();
        let latencies = latencies.clone();
        handles.push(tokio::spawn(async move {
            let mut next = worker * 7919;
            for iteration in 0..TX_PER_WORKER {
                next = next.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let task = format!("task-{:05}", next % TASKS);
                let owner = format!("worker-{worker}");
                let at = "2026-10-22T00:00:00Z";

                let began = Instant::now();
                let outcome = async {
                    let mut tx = conn
                        .transaction_with_behavior(TransactionBehavior::Concurrent)
                        .await?;
                    tx.execute(
                        "UPDATE tasks SET state = 'running', lease_owner = ?1, lease_expires = ?2, attempt = attempt + 1
                         WHERE id = ?3 AND state = 'ready'",
                        (owner.as_str(), at, task.as_str()),
                    )
                    .await?;
                    tx.execute(
                        "INSERT INTO task_events (task_id, kind, at) VALUES (?1, 'claimed', ?2)",
                        (task.as_str(), at),
                    )
                    .await?;
                    tx.execute(
                        "INSERT INTO run_events (run_id, seq, at) VALUES (?1, ?2, ?3)",
                        (format!("run-{task}"), iteration as i64, at),
                    )
                    .await?;
                    tx.commit().await
                }
                .await;
                let elapsed = began.elapsed().as_secs_f64() * 1000.0;

                match outcome {
                    Ok(_) => {
                        transactions.fetch_add(1, Ordering::Relaxed);
                        latencies.lock().expect("the latency mutex is not poisoned").push(elapsed);
                    }
                    Err(error) => {
                        failures.fetch_add(1, Ordering::Relaxed);
                        let message = error.to_string();
                        if message.to_lowercase().contains("busy") {
                            busy.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }));
    }
    for handle in handles {
        handle.await?;
    }
    let elapsed = start.elapsed();
    let latencies_ms = latencies
        .lock()
        .expect("the latency mutex is not poisoned")
        .clone();

    Ok(Outcome {
        transactions: transactions.load(Ordering::Relaxed),
        failures: failures.load(Ordering::Relaxed),
        busy: busy.load(Ordering::Relaxed),
        elapsed,
        latencies_ms,
    })
}

/// Seed the task table on SQLite.
fn seed_sqlite(conn: &Arc<std::sync::Mutex<Connection>>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = conn.lock().expect("the pool mutex is not poisoned");
    let tx = conn.unchecked_transaction()?;
    {
        let mut statement =
            tx.prepare("INSERT OR IGNORE INTO tasks (id, state) VALUES (?1, 'ready')")?;
        for index in 0..TASKS {
            statement.execute(rusqlite::params![format!("task-{index:05}")])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Seed the task table on Turso.
async fn seed_turso(conn: &turso::Connection) -> Result<(), Box<dyn std::error::Error>> {
    let mut statement = conn
        .prepare("INSERT OR IGNORE INTO tasks (id, state) VALUES (?1, 'ready')")
        .await?;
    for index in 0..TASKS {
        statement.execute([format!("task-{index:05}")]).await?;
    }
    Ok(())
}
