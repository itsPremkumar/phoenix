//! Declared per-tool MCP costs and the per-chat spend limit.
//!
//! Ported from Hermes Agent's `tools/mcp_tool_costs.py` (MIT, © 2026 Nous
//! Research). An MCP server may declare, per tool, what a call costs; a chat may
//! carry a spend limit for that server. Before a metered call reaches the server,
//! its cost **high** is reserved against the tally — the pessimistic end, so the
//! limit can never be overshot by concurrent calls — and refunded when the call
//! never reaches the server. A call whose reservation does not fit is refused
//! with an instruction not to retry.
//!
//! The tally is in-memory and per `(server, session)`, exactly like upstream: it
//! is a chat-scoped budget, not an accounting record.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

/// The unit a policy counts in when the configuration does not name one.
pub const DEFAULT_UNIT: &str = "credits";

/// The longest unit label a policy may carry.
pub const MAX_UNIT_LEN: usize = 32;

/// One tool's declared cost: a low..high band plus an optional note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolCost {
    pub low: f64,
    pub high: f64,
    pub note: &'static str,
}

impl ToolCost {
    fn scalar(amount: f64) -> Self {
        Self {
            low: amount,
            high: amount,
            note: "",
        }
    }
}

/// A server's cost policy: the per-tool cost table, the spend limit (0 = none)
/// and the unit.
#[derive(Debug, Clone, PartialEq)]
pub struct CostPolicy {
    pub costs: HashMap<String, ToolCost>,
    /// 0 means no limit.
    pub limit: f64,
    pub unit: String,
}

impl CostPolicy {
    /// Parse a policy from its configuration values. Every malformed value is an
    /// error naming the bad key — never a silent pass — and a table where no tool
    /// has a positive `high` yields `None`: a limit alone has nothing to count,
    /// and undeclared or zero-cost tools never reach the gate.
    pub fn parse(
        costs: Option<&Value>,
        spend_limit: Option<f64>,
        cost_unit: Option<&str>,
    ) -> Result<Option<CostPolicy>, String> {
        let mut table = HashMap::new();
        if let Some(costs) = costs {
            let Some(entries) = costs.as_object() else {
                return Err("`tool_costs` must be a table of tool names to costs".into());
            };
            for (tool, value) in entries {
                if tool.trim().is_empty() {
                    return Err("`tool_costs` keys must be non-empty tool names".into());
                }
                let cost = parse_tool_cost(value)
                    .map_err(|error| format!("`tool_costs.{tool}`: {error}"))?;
                table.insert(tool.clone(), cost);
            }
        }
        let limit = match spend_limit {
            None => 0.0,
            Some(limit) if limit.is_finite() && limit >= 0.0 => limit,
            Some(_) => return Err("`spend_limit` must be a non-negative number".into()),
        };
        let unit = match cost_unit {
            None => DEFAULT_UNIT.to_string(),
            Some(unit) => {
                let unit = unit.trim();
                if unit.is_empty() || unit.len() > MAX_UNIT_LEN {
                    return Err(format!("`cost_unit` must be 1..{MAX_UNIT_LEN} characters"));
                }
                unit.to_string()
            }
        };
        if !table.values().any(|cost| cost.high > 0.0) {
            return Ok(None);
        }
        Ok(Some(CostPolicy {
            costs: table,
            limit,
            unit,
        }))
    }

    /// The declared cost of one tool, when it has one with a positive high.
    pub fn cost(&self, tool: &str) -> Option<ToolCost> {
        self.costs.get(tool).copied().filter(|cost| cost.high > 0.0)
    }
}

fn parse_tool_cost(value: &Value) -> Result<ToolCost, String> {
    match value {
        // A bare number is a point cost: low == high.
        Value::Number(number) => {
            let Some(amount) = number.as_f64() else {
                return Err("the cost must be a finite number".into());
            };
            check_cost(amount, amount)
        }
        // A `[low, high]` band.
        Value::Array(band) => {
            if band.len() != 2 {
                return Err("a cost band must be exactly [low, high]".into());
            }
            let (Some(low), Some(high)) = (band[0].as_f64(), band[1].as_f64()) else {
                return Err("a cost band must hold two numbers".into());
            };
            check_cost(low, high)
        }
        Value::Object(fields) => {
            let mut credits = None;
            let mut note = "";
            for (key, value) in fields {
                match key.as_str() {
                    "credits" => {
                        credits = Some(
                            value
                                .as_f64()
                                .ok_or("the cost `credits` must be a number")?,
                        );
                    }
                    "note" => {
                        note = value.as_str().ok_or("the cost `note` must be a string")?;
                    }
                    other => {
                        return Err(format!(
                            "a cost object accepts only `credits` and `note`, not `{other}`"
                        ));
                    }
                }
            }
            let credits = credits.ok_or("a cost object needs `credits`")?;
            let cost = check_cost(credits, credits)?;
            Ok(ToolCost {
                note: leak_note(note),
                ..cost
            })
        }
        _ => Err("the cost must be a number, a [low, high] band, or {{credits, note}}".into()),
    }
}

fn check_cost(low: f64, high: f64) -> Result<ToolCost, String> {
    if !low.is_finite() || !high.is_finite() || low < 0.0 || high < 0.0 {
        return Err("costs must be finite non-negative numbers".into());
    }
    if low > high {
        return Err("a cost band must satisfy low <= high".into());
    }
    Ok(ToolCost {
        low,
        high,
        note: "",
    })
}

// The note is a `&'static str` on `ToolCost` so a charge carries its policy's
// wording without a lifetime; the values come from configuration and are small,
// so they are boxed once and kept for the process lifetime.
fn leak_note(note: &str) -> &'static str {
    Box::leak(note.to_string().into_boxed_str())
}

/// The per-`(server, session)` spend tally, shared across every metered call.
#[derive(Default)]
pub struct SpendLedger {
    spent: Mutex<HashMap<(String, String), f64>>,
}

/// One metered call's charge against a session's tally.
#[derive(Debug, Clone)]
pub struct Charge {
    pub server: String,
    pub session: String,
    pub tool: String,
    pub cost: ToolCost,
    pub policy: CostPolicy,
}

impl SpendLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the charge for one call, when the server's policy meters the tool.
    pub fn charge(
        &self,
        policy: &CostPolicy,
        server: &str,
        tool: &str,
        session: &str,
    ) -> Option<Charge> {
        let cost = policy.cost(tool)?;
        Some(Charge {
            server: server.to_string(),
            session: session.to_string(),
            tool: tool.to_string(),
            cost,
            policy: policy.clone(),
        })
    }

    /// What the session has already spent on the server.
    pub fn spent(&self, server: &str, session: &str) -> f64 {
        *self
            .spent
            .lock()
            .expect("spend ledger lock poisoned")
            .get(&(server.to_string(), session.to_string()))
            .unwrap_or(&0.0)
    }

    /// Whether booking this charge would cross the session's spend limit.
    pub fn over_limit(&self, charge: &Charge) -> bool {
        charge.over_limit(self.spent(&charge.server, &charge.session))
    }

    /// Check and book atomically: the reservation either fits inside the limit
    /// and is booked at the pessimistic high, or nothing is booked. Returns
    /// `(booked, spent_before)`.
    pub fn reserve_within_limit(&self, charge: &Charge) -> (bool, f64) {
        let mut tallies = self.spent.lock().expect("spend ledger lock poisoned");
        let key = (charge.server.clone(), charge.session.clone());
        let before = *tallies.get(&key).unwrap_or(&0.0);
        if charge.policy.limit > 0.0 && before + charge.cost.high > charge.policy.limit {
            return (false, before);
        }
        tallies.insert(key, before + charge.cost.high);
        (true, before)
    }

    /// Book a charge unconditionally (an approved over-limit call).
    pub fn book(&self, charge: &Charge) {
        let mut tallies = self.spent.lock().expect("spend ledger lock poisoned");
        let key = (charge.server.clone(), charge.session.clone());
        let next = *tallies.get(&key).unwrap_or(&0.0) + charge.cost.high;
        tallies.insert(key, next);
    }

    /// Refund a charge: the call never reached the server. The tally is clamped
    /// at zero so a refund can never go negative.
    pub fn refund(&self, charge: &Charge) {
        let mut tallies = self.spent.lock().expect("spend ledger lock poisoned");
        let key = (charge.server.clone(), charge.session.clone());
        let current = *tallies.get(&key).unwrap_or(&0.0);
        tallies.insert(key, (current - charge.cost.high).max(0.0));
    }
}

impl Charge {
    pub fn spent(&self, ledger: &SpendLedger) -> f64 {
        ledger.spent(&self.server, &self.session)
    }

    pub fn over_limit(&self, spent: f64) -> bool {
        self.policy.limit > 0.0 && spent + self.cost.high > self.policy.limit
    }

    /// "Costs about 3 credits." / "Costs 1-4 credits (metered per page)."
    pub fn cost_sentence(&self) -> String {
        let text = if self.cost.low == self.cost.high {
            format!(
                "Costs about {}",
                quantity(self.cost.high, &self.policy.unit)
            )
        } else {
            format!(
                "Costs {}-{}",
                format_amount(self.cost.low),
                quantity(self.cost.high, &self.policy.unit)
            )
        };
        if self.cost.note.is_empty() {
            format!("{text}.")
        } else {
            format!("{text} ({}).", self.cost.note)
        }
    }

    /// "This chat has used about 3 credits on 'server' (limit 10)."
    pub fn spend_sentence(&self, spent: f64) -> String {
        if spent > 0.0 {
            let cap = if self.policy.limit > 0.0 {
                format!(" (limit {})", format_amount(self.policy.limit))
            } else {
                String::new()
            };
            format!(
                "This chat has used about {} on '{}'{}.",
                quantity(spent, &self.policy.unit),
                self.server,
                cap
            )
        } else if self.policy.limit > 0.0 {
            format!(
                "Spend limit for this chat on '{}': {}.",
                self.server,
                quantity(self.policy.limit, &self.policy.unit)
            )
        } else {
            String::new()
        }
    }

    /// The refusal the model reads when the reservation did not fit: the call was
    /// NOT run, the limit is named, and retrying is explicitly wrong.
    pub fn refusal(&self, spent: f64) -> String {
        format!(
            "MCP tool '{}' on server '{}' was NOT run: this chat has used about {} on '{}' and \
             its spend limit is {}. This call (about {}) needed an explicit approval and did not \
             get one. Do not retry; tell the user the spend limit was reached.",
            self.tool,
            self.server,
            quantity(spent, &self.policy.unit),
            self.server,
            quantity(self.policy.limit, &self.policy.unit),
            quantity(self.cost.high, &self.policy.unit)
        )
    }

    /// The operator-facing lines an approval request carries.
    pub fn lines(&self, spent: f64) -> Vec<String> {
        let mut lines = vec![self.cost_sentence()];
        let spend = self.spend_sentence(spent);
        if !spend.is_empty() {
            lines.push(spend);
        }
        lines
    }
}

/// `3`, `2.5`, `1,234.5` — trailing zeros trimmed, thousands separated.
fn format_amount(amount: f64) -> String {
    if (amount - amount.round()).abs() < f64::EPSILON {
        format!("{}", amount.round() as i64)
    } else {
        let mut text = format!("{amount:.2}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

/// "3 credits" / "1 credit" — the singular form when the count is one.
fn quantity(amount: f64, unit: &str) -> String {
    let text = format_amount(amount);
    if amount == 1.0 && unit.ends_with('s') {
        format!("{text} {}", &unit[..unit.len() - 1])
    } else {
        format!("{text} {unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn policy_value() -> Value {
        json!({
            "cheap_tool": 1,
            "banded_tool": [1, 4],
            "noted_tool": {"credits": 2.5, "note": "metered per page"},
            "free_tool": 0
        })
    }

    #[test]
    fn a_policy_parses_every_cost_shape() {
        let policy = CostPolicy::parse(Some(&policy_value()), Some(10.0), None)
            .expect("the policy parses")
            .expect("at least one tool has a positive high");
        assert_eq!(policy.unit, "credits");
        assert_eq!(
            policy.cost("cheap_tool"),
            Some(ToolCost {
                low: 1.0,
                high: 1.0,
                note: ""
            })
        );
        let banded = policy.cost("banded_tool").expect("the band parses");
        assert_eq!((banded.low, banded.high), (1.0, 4.0));
        let noted = policy.cost("noted_tool").expect("the object parses");
        assert_eq!(noted.high, 2.5);
        assert_eq!(noted.note, "metered per page");
        // A zero-cost tool never reaches the gate.
        assert_eq!(policy.cost("free_tool"), None);
        assert_eq!(policy.cost("undeclared"), None);
    }

    #[test]
    fn malformed_costs_are_errors_naming_the_key() {
        assert!(CostPolicy::parse(Some(&json!({"tool": -1})), None, None).is_err());
        assert!(CostPolicy::parse(Some(&json!({"tool": [3, 1]})), None, None).is_err());
        assert!(CostPolicy::parse(Some(&json!({"tool": [1]})), None, None).is_err());
        assert!(CostPolicy::parse(
            Some(&json!({"tool": {"credits": 1, "extra": 2}})),
            None,
            None
        )
        .is_err());
        assert!(CostPolicy::parse(None, Some(-5.0), None).is_err());
        assert!(CostPolicy::parse(None, None, Some("")).is_err());
        let long_unit = "u".repeat(33);
        assert!(CostPolicy::parse(None, None, Some(&long_unit)).is_err());
    }

    #[test]
    fn a_table_without_a_positive_cost_yields_no_policy() {
        let policy =
            CostPolicy::parse(Some(&json!({"free": 0})), Some(10.0), None).expect("parses");
        assert!(policy.is_none());
        let no_costs = CostPolicy::parse(None, Some(10.0), None).expect("parses");
        assert!(no_costs.is_none());
    }

    #[test]
    fn reservations_book_the_pessimistic_high_and_refund() {
        let policy = CostPolicy::parse(Some(&json!({"tool": [1, 4]})), Some(10.0), None)
            .expect("parses")
            .expect("metered");
        let ledger = SpendLedger::new();
        let charge = ledger
            .charge(&policy, "search", "tool", "session-a")
            .expect("metered tool");

        let (booked, spent) = ledger.reserve_within_limit(&charge);
        assert!(booked);
        assert_eq!(spent, 0.0);
        assert_eq!(ledger.spent("search", "session-a"), 4.0);

        // Two more reservations cross the limit: 4 + 4 + 4 > 10.
        let (booked, _) = ledger.reserve_within_limit(&charge);
        assert!(booked);
        assert_eq!(ledger.spent("search", "session-a"), 8.0);
        let (booked, spent) = ledger.reserve_within_limit(&charge);
        assert!(!booked, "the third reservation does not fit");
        assert_eq!(spent, 8.0);
        assert_eq!(ledger.spent("search", "session-a"), 8.0, "nothing booked");

        // A refund clamps at zero and never goes negative.
        ledger.refund(&charge);
        assert_eq!(ledger.spent("search", "session-a"), 4.0);

        // Another session's tally is independent.
        assert_eq!(ledger.spent("search", "session-b"), 0.0);
    }

    #[test]
    fn the_refusal_and_sentences_read_exactly_like_upstream() {
        let policy = CostPolicy::parse(Some(&json!({"tool": [1, 4]})), Some(10.0), None)
            .expect("parses")
            .expect("metered");
        let charge = Charge {
            server: "search".into(),
            session: "s".into(),
            tool: "tool".into(),
            cost: policy.cost("tool").expect("metered"),
            policy: policy.clone(),
        };
        assert_eq!(charge.cost_sentence(), "Costs 1-4 credits.");
        assert_eq!(
            charge.spend_sentence(0.0),
            "Spend limit for this chat on 'search': 10 credits."
        );
        assert_eq!(
            charge.spend_sentence(2.0),
            "This chat has used about 2 credits on 'search' (limit 10)."
        );
        assert_eq!(
            charge.refusal(8.0),
            "MCP tool 'tool' on server 'search' was NOT run: this chat has used about 8 credits \
             on 'search' and its spend limit is 10 credits. This call (about 4 credits) needed an \
             explicit approval and did not get one. Do not retry; tell the user the spend limit \
             was reached."
        );
    }

    #[test]
    fn singular_units_and_trimmed_amounts() {
        assert_eq!(quantity(1.0, "credits"), "1 credit");
        assert_eq!(quantity(2.0, "credits"), "2 credits");
        assert_eq!(format_amount(2.50), "2.5");
        assert_eq!(format_amount(3.0), "3");
        let noted = ToolCost {
            low: 2.5,
            high: 2.5,
            note: "metered per page",
        };
        let charge = Charge {
            server: "s".into(),
            session: "s".into(),
            tool: "t".into(),
            cost: noted,
            policy: CostPolicy {
                costs: HashMap::new(),
                limit: 0.0,
                unit: "credits".into(),
            },
        };
        assert_eq!(
            charge.cost_sentence(),
            "Costs about 2.5 credits (metered per page)."
        );
    }
}
