use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BP_FULL: u64 = 10_000;

pub const SCOPE_ALL: &str = "all";
pub const SCOPE_TOP_TIER: &str = "top_tier";

pub const PAYMENT_PAUSE_REASONS: [&str; 1] = ["payment_past_due"];

const RESET_MAX_AHEAD_MS: i64 = 366 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowGauge {
    pub id: String,
    pub scope: String,
    pub label: String,
    pub used_bp: u64,
    #[serde(default)]
    pub resets_at_ms: Option<i64>,
}

impl WindowGauge {
    pub fn full(&self) -> bool {
        self.used_bp >= BP_FULL
    }

    pub fn used_fraction(&self) -> f64 {
        (self.used_bp as f64 / BP_FULL as f64).clamp(0.0, 1.0)
    }
}

pub fn paused_for_payment(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| PAYMENT_PAUSE_REASONS.contains(&reason))
}

pub fn parse_gauges(value: &Value) -> Option<Vec<WindowGauge>> {
    let entries: Vec<Value> = match value {
        Value::Array(entries) => entries.clone(),
        Value::String(text) => {
            let parsed: Value = serde_json::from_str(text).ok()?;
            parsed.as_array().cloned()?
        }
        _ => return None,
    };
    let mut gauges = Vec::new();
    for entry in &entries {
        let Some(object) = entry.as_object() else {
            continue;
        };
        let Some(id) = object
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        if gauges.iter().any(|gauge: &WindowGauge| gauge.id == id) {
            continue;
        }
        let scope = match object.get("scope").and_then(Value::as_str) {
            Some(SCOPE_ALL) | None => SCOPE_ALL,
            Some(SCOPE_TOP_TIER) => SCOPE_TOP_TIER,
            Some(_) => continue,
        };
        let Some(used_bp) = object
            .get("used_bp")
            .and_then(Value::as_i64)
            .filter(|used_bp| (0..=BP_FULL as i64).contains(used_bp))
        else {
            continue;
        };
        let resets_at_ms = match object.get("resets_at_ms").and_then(Value::as_i64) {
            None | Some(0) => None,
            Some(reset) => {
                let now_ms = now_millis();
                (reset <= now_ms.saturating_add(RESET_MAX_AHEAD_MS)).then_some(reset)
            }
        };
        let label = object
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .unwrap_or(id)
            .to_string();
        gauges.push(WindowGauge {
            id: id.to_string(),
            scope: scope.to_string(),
            label,
            used_bp: used_bp as u64,
            resets_at_ms,
        });
    }
    (!gauges.is_empty()).then_some(gauges)
}

pub fn all_scope(gauges: &[WindowGauge]) -> Vec<&WindowGauge> {
    gauges.iter().filter(|g| g.scope == SCOPE_ALL).collect()
}

pub fn top_tier_gauge(gauges: &[WindowGauge]) -> Option<&WindowGauge> {
    gauges.iter().find(|g| g.scope == SCOPE_TOP_TIER)
}

pub fn binding_gauge(gauges: &[WindowGauge]) -> Option<&WindowGauge> {
    let all = all_scope(gauges);
    let full = all.iter().copied().filter(|g| g.full());
    full.max_by_key(|g| g.resets_at_ms.unwrap_or(0))
        .or_else(|| all.iter().copied().max_by_key(|g| g.used_bp))
}

pub fn gauge_title(gauge: &WindowGauge) -> &str {
    match gauge.id.as_str() {
        "day" => "Today",
        "week" => "This week",
        "month" => "This month",
        "top_tier" => "Large models (monthly)",
        _ => gauge.label.as_str(),
    }
}

pub fn gauge_limit_name(gauge: &WindowGauge) -> &str {
    match gauge.id.as_str() {
        "day" => "daily",
        "week" => "weekly",
        "month" => "monthly",
        "top_tier" => "monthly large-model",
        _ => gauge.label.as_str(),
    }
}

pub fn gauge_short(gauge: &WindowGauge) -> &str {
    match gauge.id.as_str() {
        "day" => "today",
        "week" => "week",
        "month" => "month",
        "top_tier" => "large models (monthly)",
        _ => gauge.label.as_str(),
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wire_list_parses_with_its_rules() {
        let now = now_millis();
        let value = json!([
            {"id": "day", "used_bp": 2500, "resets_at_ms": now + 3_600_000},
            {"id": "week", "scope": "all", "used_bp": 7000},
            {"id": "top_tier", "scope": "top_tier", "used_bp": 10000},
            {"id": "day", "used_bp": 1},
            {"id": "odd", "scope": "galactic", "used_bp": 1},
            {"id": "over", "used_bp": 10001},
            {"id": "floaty", "used_bp": 12.5},
            {"used_bp": 1},
            "nonsense",
            {"id": "future", "used_bp": 1, "resets_at_ms": now + 400 * 24 * 60 * 60 * 1000}
        ]);
        let gauges = parse_gauges(&value).expect("the list parses");
        assert_eq!(gauges.len(), 4);
        assert_eq!(gauges[0].scope, "all");
        assert!(gauges[0].resets_at_ms.is_some());
        assert!(gauges[2].full());
        assert!(!gauges[0].full());
        assert_eq!(gauges[0].used_fraction(), 0.25);
        let future = gauges
            .iter()
            .find(|g| g.id == "future")
            .expect("the gauge survives with its reset dropped");
        assert_eq!(future.resets_at_ms, None);
    }

    #[test]
    fn unreadable_input_yields_none_and_strings_parse() {
        assert!(parse_gauges(&json!(null)).is_none());
        assert!(parse_gauges(&json!([])).is_none());
        assert!(parse_gauges(&json!({})).is_none());
        let as_string = serde_json::to_string(&json!([{"id": "day", "used_bp": 1000}])).unwrap();
        let gauges = parse_gauges(&Value::String(as_string)).expect("the string form parses");
        assert_eq!(gauges[0].id, "day");
    }

    #[test]
    fn the_binding_gauge_is_the_full_one_that_frees_last() {
        let gauges = vec![
            WindowGauge {
                id: "day".into(),
                scope: SCOPE_ALL.into(),
                label: "Day".into(),
                used_bp: 9_000,
                resets_at_ms: Some(1_000),
            },
            WindowGauge {
                id: "month".into(),
                scope: SCOPE_ALL.into(),
                label: "Month".into(),
                used_bp: 10_000,
                resets_at_ms: Some(9_000),
            },
        ];
        assert_eq!(binding_gauge(&gauges).map(|g| g.id.as_str()), Some("month"));

        let calm = vec![WindowGauge {
            id: "week".into(),
            scope: SCOPE_ALL.into(),
            label: "Week".into(),
            used_bp: 4_000,
            resets_at_ms: None,
        }];
        assert_eq!(binding_gauge(&calm).map(|g| g.id.as_str()), Some("week"));

        let top = vec![WindowGauge {
            id: "top_tier".into(),
            scope: SCOPE_TOP_TIER.into(),
            label: "Top".into(),
            used_bp: 10_000,
            resets_at_ms: None,
        }];
        assert!(binding_gauge(&top).is_none());
        assert!(top_tier_gauge(&top).is_some());
    }

    #[test]
    fn the_words_table_names_the_known_ids_and_falls_back() {
        let day = WindowGauge {
            id: "day".into(),
            scope: SCOPE_ALL.into(),
            label: "Whatever".into(),
            used_bp: 0,
            resets_at_ms: None,
        };
        assert_eq!(gauge_title(&day), "Today");
        assert_eq!(gauge_limit_name(&day), "daily");
        assert_eq!(gauge_short(&day), "today");
        let custom = WindowGauge {
            id: "custom-x".into(),
            scope: SCOPE_ALL.into(),
            label: "Custom Window".into(),
            used_bp: 0,
            resets_at_ms: None,
        };
        assert_eq!(gauge_title(&custom), "Custom Window");
    }

    #[test]
    fn payment_pauses_are_recognised() {
        assert!(paused_for_payment(Some("payment_past_due")));
        assert!(!paused_for_payment(Some("rate_limited")));
        assert!(!paused_for_payment(None));
    }
}
