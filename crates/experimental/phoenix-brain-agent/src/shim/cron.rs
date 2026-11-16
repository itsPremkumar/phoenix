use chrono::{DateTime, Utc};
use chrono_tz::Tz;

pub fn parse_timezone(name: &str) -> Option<Tz> {
    name.trim().parse::<Tz>().ok()
}

pub fn next_run_utc(cron_expr: &str, tz: Tz, now: DateTime<Utc>) -> DateTime<Utc> {
    next_runs_utc(cron_expr, tz, now, 1)
        .into_iter()
        .next()
        .unwrap_or(now)
}

pub fn format_upcoming(cron_expr: &str, tz: Tz, count: usize, now: DateTime<Utc>) -> Vec<String> {
    next_runs_utc(cron_expr, tz, now, count)
        .into_iter()
        .map(|t| t.to_rfc3339())
        .collect()
}

fn next_runs_utc(
    cron_expr: &str,
    tz: Tz,
    now: DateTime<Utc>,
    count: usize,
) -> Vec<DateTime<Utc>> {
    let schedule = match cron::Schedule::from_str(cron_expr) {
        Ok(schedule) => schedule,
        Err(_) => return Vec::new(),
    };
    let local_now = now.with_timezone(&tz);
    schedule
        .after(&local_now)
        .take(count)
        .map(|local| local.with_timezone(&Utc))
        .collect()
}

pub mod send_scope {
    use std::sync::LazyLock;

    struct Scope {
        channels: Vec<String>,
        chat_ids: Vec<String>,
    }

    fn load_scope() -> Scope {
        let path = crate::config::opencrabs_home().join("config.toml");
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut channels = Vec::new();
        let mut chat_ids = Vec::new();
        let mut in_table = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_table = trimmed == "[cron.send_scope]";
                continue;
            }
            if !in_table {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("channels") {
                channels = parse_list(rest);
            }
            if let Some(rest) = trimmed.strip_prefix("chat_ids") {
                chat_ids = parse_list(rest);
            }
        }
        Scope { channels, chat_ids }
    }

    fn parse_list(rest: &str) -> Vec<String> {
        let inner = rest.trim_start_matches('=').trim().trim_matches(|c| c == '[' || c == ']');
        inner
            .split(',')
            .map(|item| item.trim().trim_matches('"').to_string())
            .filter(|item| !item.is_empty())
            .collect()
    }

    static SCOPE: LazyLock<Scope> = LazyLock::new(load_scope);

    pub fn may_send(channel: &str, _raw_target: &str) -> bool {
        let scope = &*SCOPE;
        scope.channels.is_empty() || scope.channels.iter().any(|c| c == channel)
    }

    pub fn refusal_for(channel: &str, _raw_target: &str) -> String {
        format!(
            "channel '{channel}' is outside this installation's [cron.send_scope] allowlist"
        )
    }

    pub fn may_send_to(chat_id: i64) -> bool {
        let scope = &*SCOPE;
        scope.chat_ids.is_empty()
            || scope.chat_ids.iter().any(|c| c == &chat_id.to_string())
    }

    pub fn refusal(chat_id: i64) -> String {
        format!(
            "telegram chat {chat_id} is outside this installation's [cron.send_scope] allowlist"
        )
    }
}
