use std::collections::{HashMap, HashSet};

use crate::config::SwarmConfig;
use crate::types::*;

pub const MAX_NODES: usize = 1024;
pub const MAX_EDGES: usize = 4096;

const BUILTIN_ROLES: &[&str] = &["any"];

pub fn validate_proposal(
    p: &PlanProposal,
    config: &SwarmConfig,
) -> std::result::Result<(), (String, String)> {
    let pid = p.id.clone();
    let err = |reason: String| Err((pid.clone(), reason));

    if p.tasks.is_empty() {
        return err("plan must contain at least one task".into());
    }
    if p.tasks.len() > config.task_limit {
        return err(format!(
            "task count {} exceeds configured limit {}",
            p.tasks.len(),
            config.task_limit
        ));
    }
    if p.tasks.len() > MAX_NODES {
        return err(format!(
            "task count {} exceeds hard bound {}",
            p.tasks.len(),
            MAX_NODES
        ));
    }
    if p.edges.len() > MAX_EDGES {
        return err(format!(
            "edge count {} exceeds hard bound {}",
            p.edges.len(),
            MAX_EDGES
        ));
    }

    let ids: HashSet<&str> = p.tasks.iter().map(|t| t.id.as_str()).collect();
    for e in &p.edges {
        if !ids.contains(e.from.as_str()) {
            return err(format!("edge from `{}` references a missing task", e.from));
        }
        if !ids.contains(e.to.as_str()) {
            return err(format!("edge to `{}` references a missing task", e.to));
        }
    }

    if let Some(cycle) = find_cycle(p, &ids) {
        return err(format!("dependency cycle detected: {}", cycle.join(" -> ")));
    }

    let requested: HashSet<String> = p.requested_roles.iter().map(|r| r.role.clone()).collect();
    for t in &p.tasks {
        if let Some(role) = &t.required_role {
            let is_builtin = BUILTIN_ROLES.contains(&role.as_str());
            if !is_builtin && !requested.contains(role) {
                return err(format!(
                    "task `{}` requires role `{}` not present in requested_roles",
                    t.id, role
                ));
            }
        }
    }

    if p.budget.max_tokens == 0 {
        return err("budget.max_tokens must be > 0".into());
    }
    let cap = (config.task_limit as u64).saturating_mul(1_000_000);
    if p.budget.max_tokens > cap {
        return err(format!(
            "budget.max_tokens {} exceeds sanity cap {}",
            p.budget.max_tokens, cap
        ));
    }

    let c = p.acceptance.min_confidence;
    if c < 0.0 || c > 1.0 {
        return err(format!(
            "acceptance.min_confidence {} is not in [0.0, 1.0]",
            c
        ));
    }

    for t in &p.tasks {
        if !(1..=10).contains(&t.priority) {
            return err(format!(
                "task `{}` priority {} is not within 1..=10",
                t.id, t.priority
            ));
        }
    }

    Ok(())
}

fn find_cycle<'a>(p: &'a PlanProposal, ids: &HashSet<&'a str>) -> Option<Vec<String>> {
    let mut adj: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    for e in &p.edges {
        match e.kind {
            EdgeKind::DependsOn | EdgeKind::Blocks => {
                adj.entry(e.from.as_str()).or_default().push(e.to.as_str());
            }
            EdgeKind::Enables => {  }
        }
    }

    let mut color: HashMap<&'a str, u8> = ids.iter().map(|i| (*i, 0u8)).collect();
    let mut stack: Vec<&'a str> = Vec::new();

    for &start in ids {
        if color[&start] == 0 {
            if let Some(path) = dfs(start, &adj, &mut color, &mut stack) {
                return Some(path.into_iter().map(|s| s.to_string()).collect());
            }
        }
    }
    None
}

fn dfs<'a>(
    node: &'a str,
    adj: &HashMap<&'a str, Vec<&'a str>>,
    color: &mut HashMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
) -> Option<Vec<&'a str>> {
    color.insert(node, 1);
    stack.push(node);

    if let Some(neighbors) = adj.get(node) {
        for &nxt in neighbors {
            match color.get(&nxt).copied().unwrap_or(0) {
                1 => {
                    if let Some(pos) = stack.iter().position(|&s| s == nxt) {
                        return Some(stack[pos..].to_vec());
                    }
                    return Some(stack.clone());
                }
                0 => {
                    if let Some(path) = dfs(nxt, adj, color, stack) {
                        return Some(path);
                    }
                }
                _ => {  }
            }
        }
    }

    color.insert(node, 2);
    stack.pop();
    None
}
