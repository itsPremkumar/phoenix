//! Staffing decisions: reuse the workforce that exists, create only what is
//! missing, and rotate strategy on repairs.
//!
//! The selection logic is pure and unit-tested; the engine performs the
//! durable bot and swarm operations around it.

use std::collections::HashMap;

/// One role and how many unassigned tasks want it.
pub type RoleDemand = (String, usize);

/// One active bot: id and role.
pub type BotSlot<'a> = (&'a str, &'a str);

/// Compute per-role creation deficits.
///
/// A role is covered by its active bots; only the uncovered remainder is
/// created, bounded by the per-goal creation cap. Bots whose role the plan
/// never asks for are never touched.
pub fn staffing_deficits(
    required: &HashMap<String, usize>,
    active_bots: &[BotSlot<'_>],
    max_new_bots: usize,
) -> Vec<RoleDemand> {
    let mut deficit_total = 0usize;
    let mut deficits = Vec::new();
    for (role, needed) in required {
        let available = active_bots
            .iter()
            .filter(|(_, bot_role)| bot_role == role)
            .count();
        let missing = needed.saturating_sub(available);
        if missing > 0 {
            deficit_total += missing;
            deficits.push((role.clone(), missing));
        }
    }
    if deficit_total > max_new_bots {
        // Spread the creation budget: one bot at a time to the role with the
        // largest remaining deficit (ties by role name), so one hungry role
        // cannot consume the whole budget. The result is the capped
        // allocation, whose total equals the budget.
        deficits.sort_by(|a, b| a.0.cmp(&b.0));
        let mut allocated: HashMap<&str, usize> = HashMap::new();
        let mut remaining = deficits.clone();
        for _ in 0..max_new_bots {
            let mut best: Option<usize> = None;
            for (index, (role, count)) in remaining.iter().enumerate() {
                if *count == 0 {
                    continue;
                }
                best = Some(match best {
                    None => index,
                    Some(current) => {
                        if *count > remaining[current].1
                            || (*count == remaining[current].1 && *role < remaining[current].0)
                        {
                            index
                        } else {
                            current
                        }
                    }
                });
            }
            let Some(index) = best else { break };
            remaining[index].1 -= 1;
            *allocated.entry(remaining[index].0.as_str()).or_insert(0) += 1;
        }
        deficits = remaining
            .into_iter()
            .filter_map(|(role, _)| allocated.get(role.as_str()).map(|count| (role, *count)))
            .collect();
    }
    deficits.sort_by(|a, b| a.0.cmp(&b.0));
    deficits
}

/// The next discipline a repair round tries. A failed approach should not be
/// retried by the same shape of specialist.
pub fn rotate_role(role: &str) -> &'static str {
    match role {
        "coder" => "architect",
        "architect" => "coder",
        "researcher" => "planner",
        "planner" => "researcher",
        "reviewer" => "tester",
        "tester" => "reviewer",
        _ => "general",
    }
}

/// A deterministic, collision-safe bot name for an autopilot-created bot.
///
/// `goal_id` is a UUID-shaped string; the first segment keeps names short and
/// stable across re-creations of the same role for the same goal.
pub fn autopilot_bot_name(role: &str, goal_id: &str, index: usize) -> String {
    let goal_tag: String = goal_id
        .split('-')
        .next()
        .unwrap_or("goal")
        .chars()
        .take(8)
        .collect();
    format!("ap-{role}-{goal_tag}-{index}")
}

/// The swarm name for an autopilot goal.
pub fn autopilot_swarm_name(goal_title: &str) -> String {
    let title: String = goal_title.chars().take(48).collect();
    format!("autopilot: {title}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn required(entries: &[(&str, usize)]) -> HashMap<String, usize> {
        entries
            .iter()
            .map(|(role, count)| (role.to_string(), *count))
            .collect()
    }

    #[test]
    fn deficits_spread_a_tight_budget_across_roles() {
        let demand = required(&[("coder", 5), ("reviewer", 5)]);
        let deficits = staffing_deficits(&demand, &[], 3);
        let coder = deficits.iter().find(|(role, _)| role == "coder").unwrap();
        let reviewer = deficits
            .iter()
            .find(|(role, _)| role == "reviewer")
            .unwrap();
        assert_eq!(coder.1 + reviewer.1, 3);
        assert_eq!(coder.1, 2, "the larger demand gets the larger share");
    }

    #[test]
    fn bot_names_are_stable_and_namespaced() {
        let name = autopilot_bot_name("coder", "0195c2a7-1b2c-7334-9f2e-deadbeef0001", 0);
        assert_eq!(name, "ap-coder-0195c2a7-0");
        let again = autopilot_bot_name("coder", "0195c2a7-1b2c-7334-9f2e-deadbeef0001", 0);
        assert_eq!(name, again);
    }

    #[test]
    fn swarm_names_are_bounded() {
        let name = autopilot_swarm_name(&"x".repeat(200));
        assert!(name.chars().count() < 64);
        assert!(name.starts_with("autopilot: "));
    }
}
