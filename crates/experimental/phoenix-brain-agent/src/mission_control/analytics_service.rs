use super::types::{
    McAnalytics, McBrainFile, McBrainVerifyStats, McDecisionStat, McModelToolStat, McPhantomStats,
    McStreamingStats, McToolStat, TimeWindow,
};
use crate::shim::db::Pool;
use crate::shim::db::repository::{
    AnalyticsEventRepository, DecisionStatsRepository, FeedbackLedgerRepository,
    ToolExecutionRepository,
};

const TOP_N: usize = 10;
const FLAKY_MIN_CALLS: i64 = 5;

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub async fn summary(pool: Pool, window: TimeWindow) -> McAnalytics {
    let tools = tool_stats(pool.clone(), window).await;
    let phantom = phantom_stats(pool.clone(), window).await;
    let streaming = streaming_stats(pool.clone(), window).await;
    let brain_verify = brain_verify_stats(pool.clone(), window).await;
    let model_tools = tool_stats_by_model(pool.clone(), window).await;
    let (rsi_last_call_ts, tool_events_since_rsi) = rsi_staleness(pool.clone()).await;
    let decisions = decision_stats(pool.clone()).await;
    let (rsi_applied_total, rsi_top_dimensions) = rsi_stats(pool).await;
    let brain_files = collect_brain_sizes();
    let brain_total_kb = round1(brain_files.iter().map(|b| b.kb).sum::<f64>());

    let tool_total_calls = tools.iter().map(|t| t.total).sum();
    let tool_total_fails = tools.iter().map(|t| t.failures).sum();
    let top_tools = tools.iter().take(TOP_N).cloned().collect();

    let mut flakiest_tools: Vec<McToolStat> = tools
        .iter()
        .filter(|t| t.total >= FLAKY_MIN_CALLS && t.failures > 0)
        .cloned()
        .collect();
    flakiest_tools.sort_by(|a, b| {
        b.fail_rate
            .partial_cmp(&a.fail_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    flakiest_tools.truncate(TOP_N);

    McAnalytics {
        tool_total_calls,
        tool_total_fails,
        top_tools,
        flakiest_tools,
        rsi_applied_total,
        rsi_last_call_ts,
        tool_events_since_rsi,
        rsi_top_dimensions,
        brain_files,
        brain_total_kb,
        phantom,
        streaming,
        brain_verify,
        model_tools,
        decisions,
    }
}

async fn decision_stats(pool: Pool) -> Vec<McDecisionStat> {
    let rows = DecisionStatsRepository::new(pool)
        .all()
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: decision stats query failed: {e:#}");
            Vec::new()
        });
    rows.into_iter()
        .map(|r| McDecisionStat {
            tier_id: r.tier_id,
            calls: r.calls,
            would_hit: r.would_hit,
            live_hit: r.live_hit,
        })
        .collect()
}

async fn tool_stats(pool: Pool, window: TimeWindow) -> Vec<McToolStat> {
    let repo = ToolExecutionRepository::new(pool);
    let rows = repo
        .stats_with_failures(window.since_epoch())
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: tool stats query failed: {e:#}");
            Vec::new()
        });
    rows.into_iter()
        .map(|r| {
            let fail_rate = if r.total > 0 {
                round1((r.failures as f64 / r.total as f64) * 100.0)
            } else {
                0.0
            };
            McToolStat {
                name: r.tool_name,
                total: r.total,
                failures: r.failures,
                fail_rate,
            }
        })
        .collect()
}

pub async fn phantom_stats(pool: Pool, window: TimeWindow) -> McPhantomStats {
    let repo = AnalyticsEventRepository::new(pool);
    let stats = repo
        .phantom_stats(window.since_epoch())
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: phantom stats query failed: {e:#}");
            Default::default()
        });
    let resolved_pct = if stats.total > 0 {
        round1((stats.resolved as f64 / stats.total as f64) * 100.0)
    } else {
        0.0
    };
    McPhantomStats {
        total: stats.total,
        resolved: stats.resolved,
        resolved_pct,
        by_model: stats.by_model,
    }
}

pub async fn streaming_stats(pool: Pool, window: TimeWindow) -> McStreamingStats {
    let repo = AnalyticsEventRepository::new(pool);
    let stats = repo
        .streaming_stats(window.since_epoch())
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: streaming stats query failed: {e:#}");
            Default::default()
        });
    McStreamingStats {
        total: stats.total,
        total_tools: stats.total_tools,
        by_model: stats.by_model,
    }
}

pub async fn brain_verify_stats(pool: Pool, window: TimeWindow) -> McBrainVerifyStats {
    let repo = AnalyticsEventRepository::new(pool);
    let stats = repo
        .brain_verify_stats(window.since_epoch())
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: brain verify stats query failed: {e:#}");
            Default::default()
        });
    McBrainVerifyStats {
        passes: stats.passes,
        rollbacks: stats.rollbacks,
        fail_closed: stats.fail_closed,
    }
}

pub async fn tool_stats_by_model(pool: Pool, window: TimeWindow) -> Vec<McModelToolStat> {
    let repo = AnalyticsEventRepository::new(pool);
    let rows = repo
        .tool_stats_by_model(window.since_epoch())
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: model tool stats query failed: {e:#}");
            Vec::new()
        });
    let mut out: Vec<McModelToolStat> = rows
        .into_iter()
        .map(|r| {
            let fail_rate = if r.total > 0 {
                round1((r.failures as f64 / r.total as f64) * 100.0)
            } else {
                0.0
            };
            McModelToolStat {
                model: r.model,
                total: r.total,
                failures: r.failures,
                fail_rate,
            }
        })
        .collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.total));
    out.truncate(TOP_N);
    out
}

async fn rsi_staleness(pool: Pool) -> (Option<i64>, i64) {
    let repo = ToolExecutionRepository::new(pool);
    repo.rsi_staleness().await.unwrap_or_else(|e| {
        tracing::warn!("analytics_service: rsi staleness query failed: {e:#}");
        (None, 0)
    })
}

async fn rsi_stats(pool: Pool) -> (i64, Vec<(String, i64)>) {
    let repo = FeedbackLedgerRepository::new(pool);
    let dims = repo
        .stats_by_dimension("improvement_applied")
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("analytics_service: rsi stats query failed: {e:#}");
            Vec::new()
        });
    let total = dims.iter().map(|d| d.total_events).sum();
    let mut by_dim: Vec<(String, i64)> = dims
        .into_iter()
        .map(|d| (d.dimension, d.total_events))
        .collect();
    by_dim.sort_by_key(|d| std::cmp::Reverse(d.1));
    by_dim.truncate(TOP_N);
    (total, by_dim)
}

fn collect_brain_sizes() -> Vec<McBrainFile> {
    let dir = crate::config::opencrabs_home();
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("md")
                && let Ok(meta) = entry.metadata()
            {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                files.push(McBrainFile {
                    name,
                    kb: round1(meta.len() as f64 / 1024.0),
                });
            }
        }
    }
    files.sort_by(|a, b| b.kb.partial_cmp(&a.kb).unwrap_or(std::cmp::Ordering::Equal));
    files
}
