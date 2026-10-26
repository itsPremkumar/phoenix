//! Compile a phase/lane/item plan into the durable task DAG used by Phoenix.
//!
//! Phases form barriers; lanes in a phase run independently, and items in a lane
//! run in order. Only the final item of each lane is a prerequisite for the next
//! phase, which keeps fan-in bounded while preserving the barrier semantics.

use std::collections::{BTreeMap, BTreeSet};

use phoenix_core::{PhoenixError, Result, SpecialistRole};
use serde::{Deserialize, Serialize};

pub const MAX_PHASES: usize = 16;
pub const MAX_LANES_PER_PHASE: usize = 16;
pub const MAX_ITEMS: usize = 64;
pub const MAX_ID_BYTES: usize = 48;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HierarchicalItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub acceptance: Option<String>,
    #[serde(default)]
    pub priority: i64,
    /// Additional dependencies expressed as canonical `phase.lane.item` task keys.
    /// References must point to items declared earlier in the plan.
    #[serde(default)]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HierarchicalLane {
    pub id: String,
    pub title: String,
    pub items: Vec<HierarchicalItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HierarchicalPhase {
    pub id: String,
    pub title: String,
    pub lanes: Vec<HierarchicalLane>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HierarchicalPlan {
    pub summary: String,
    pub phases: Vec<HierarchicalPhase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HierarchicalTask {
    pub key: String,
    pub title: String,
    pub description: Option<String>,
    pub role: Option<String>,
    pub acceptance: Option<String>,
    pub priority: i64,
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HierarchicalTaskLink {
    pub phase_id: String,
    pub phase_title: String,
    pub lane_id: String,
    pub lane_title: String,
    pub item_id: String,
    pub task_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledHierarchicalPlan {
    pub summary: String,
    pub tasks: Vec<HierarchicalTask>,
    pub links: Vec<HierarchicalTaskLink>,
}

/// Validate and compile the hierarchy into a deterministic DAG.
pub fn compile_hierarchical_plan(plan: &HierarchicalPlan) -> Result<CompiledHierarchicalPlan> {
    if plan.summary.trim().is_empty() || plan.summary.len() > 16 * 1024 {
        return Err(invalid("summary must be 1..16384 bytes"));
    }
    if plan.phases.is_empty() || plan.phases.len() > MAX_PHASES {
        return Err(invalid(format!("plan must contain 1..{MAX_PHASES} phases")));
    }

    let mut ids = BTreeSet::new();
    let mut total = 0usize;
    let mut tasks = Vec::new();
    let mut links = Vec::new();
    let mut defined_task_keys = BTreeSet::new();
    let mut previous_phase_terminals = Vec::<String>::new();

    for phase in &plan.phases {
        validate_id(&phase.id, "phase")?;
        validate_title(&phase.title, "phase")?;
        if !ids.insert(format!("p:{}", phase.id)) {
            return Err(invalid(format!("duplicate phase id `{}`", phase.id)));
        }
        if phase.lanes.is_empty() || phase.lanes.len() > MAX_LANES_PER_PHASE {
            return Err(invalid(format!(
                "phase `{}` must contain 1..{MAX_LANES_PER_PHASE} lanes",
                phase.id
            )));
        }

        let mut phase_terminals = Vec::new();
        for lane in &phase.lanes {
            validate_id(&lane.id, "lane")?;
            validate_title(&lane.title, "lane")?;
            if !ids.insert(format!("l:{}:{}", phase.id, lane.id)) {
                return Err(invalid(format!(
                    "duplicate lane id `{}` in phase `{}`",
                    lane.id, phase.id
                )));
            }
            if lane.items.is_empty() {
                return Err(invalid(format!("lane `{}` cannot be empty", lane.id)));
            }

            let mut previous_item: Option<String> = None;
            for item in &lane.items {
                total += 1;
                if total > MAX_ITEMS {
                    return Err(invalid(format!("plan exceeds {MAX_ITEMS} items")));
                }
                validate_id(&item.id, "item")?;
                validate_title(&item.title, "item")?;
                if !ids.insert(format!("i:{}:{}:{}", phase.id, lane.id, item.id)) {
                    return Err(invalid(format!("duplicate item id `{}`", item.id)));
                }
                if item
                    .description
                    .as_ref()
                    .is_some_and(|value| value.len() > 16 * 1024)
                    || item
                        .acceptance
                        .as_ref()
                        .is_some_and(|value| value.len() > 16 * 1024)
                {
                    return Err(invalid(format!(
                        "item `{}` text exceeds 16384 bytes",
                        item.id
                    )));
                }
                if !(-100..=100).contains(&item.priority) {
                    return Err(invalid(format!(
                        "item `{}` priority must be -100..100",
                        item.id
                    )));
                }
                if item
                    .role
                    .as_deref()
                    .is_some_and(|role| SpecialistRole::parse(role).is_none())
                {
                    return Err(invalid(format!("item `{}` has an unknown role", item.id)));
                }

                let key = format!("{}.{}.{}", phase.id, lane.id, item.id);
                if key.len() > 64 {
                    return Err(invalid(format!(
                        "generated task key for `{}` exceeds 64 bytes",
                        item.id
                    )));
                }
                let mut depends_on = Vec::new();
                let mut dependency_set = BTreeSet::new();
                if let Some(previous) = &previous_item {
                    depends_on.push(previous.clone());
                    dependency_set.insert(previous.clone());
                } else {
                    for prerequisite in &previous_phase_terminals {
                        if dependency_set.insert(prerequisite.clone()) {
                            depends_on.push(prerequisite.clone());
                        }
                    }
                }
                if item.depends_on.len() > 50 {
                    return Err(invalid(format!(
                        "item `{}` exceeds 50 explicit dependencies",
                        item.id
                    )));
                }
                for dependency in &item.depends_on {
                    if dependency == &key || !defined_task_keys.contains(dependency) {
                        return Err(invalid(format!(
                            "item `{}` dependency `{dependency}` must name an earlier canonical task key",
                            item.id
                        )));
                    }
                    if dependency_set.insert(dependency.clone()) {
                        depends_on.push(dependency.clone());
                    }
                }
                tasks.push(HierarchicalTask {
                    key: key.clone(),
                    title: item.title.trim().to_owned(),
                    description: item.description.clone(),
                    role: item.role.clone(),
                    acceptance: item.acceptance.clone(),
                    priority: item.priority,
                    depends_on,
                });
                links.push(HierarchicalTaskLink {
                    phase_id: phase.id.clone(),
                    phase_title: phase.title.trim().to_owned(),
                    lane_id: lane.id.clone(),
                    lane_title: lane.title.trim().to_owned(),
                    item_id: item.id.clone(),
                    task_key: key.clone(),
                });
                defined_task_keys.insert(key.clone());
                previous_item = Some(key);
            }
            if let Some(terminal) = previous_item {
                phase_terminals.push(terminal);
            }
        }
        if phase_terminals.len() > 50 {
            return Err(invalid("phase barrier would exceed 50 prerequisites"));
        }
        previous_phase_terminals = phase_terminals;
    }

    // The hierarchy is also persisted verbatim in the goal plan document. This
    // compile-time check keeps its serialized form within a safe API/storage bound.
    let encoded = serde_json::to_vec(plan)
        .map_err(|error| PhoenixError::Invalid(format!("cannot serialize plan: {error}")))?;
    if encoded.len() > 256 * 1024 {
        return Err(invalid("serialized hierarchy exceeds 256 KiB"));
    }
    Ok(CompiledHierarchicalPlan {
        summary: plan.summary.trim().to_owned(),
        tasks,
        links,
    })
}

/// Return the stable hierarchy metadata to persist beside a flat task plan.
pub fn hierarchy_metadata(
    plan: &HierarchicalPlan,
    compiled: &CompiledHierarchicalPlan,
) -> Result<serde_json::Value> {
    let mut links = BTreeMap::new();
    for link in &compiled.links {
        links.insert(
            link.task_key.clone(),
            serde_json::to_value(link).map_err(|error| {
                PhoenixError::Invalid(format!("cannot serialize hierarchy link: {error}"))
            })?,
        );
    }
    let phases: Vec<_> = plan
        .phases
        .iter()
        .map(|phase| {
            serde_json::json!({
                "id": phase.id,
                "title": phase.title,
                "lanes": phase.lanes.iter().map(|lane| serde_json::json!({
                    "id": lane.id,
                    "title": lane.title,
                    "items": lane.items.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "kind": "phase_lane_v1",
        "phases": phases,
        "task_links": links,
    }))
}

fn validate_id(value: &str, kind: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > MAX_ID_BYTES
        || !value.as_bytes()[0].is_ascii_lowercase()
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
    {
        return Err(invalid(format!(
            "{kind} id must be 1..{MAX_ID_BYTES} lowercase ASCII letters, digits, `_` or `-`"
        )));
    }
    Ok(())
}

fn validate_title(value: &str, kind: &str) -> Result<()> {
    if value.trim().is_empty() || value.len() > 512 {
        return Err(invalid(format!("{kind} title must be 1..512 bytes")));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> PhoenixError {
    PhoenixError::Invalid(format!("invalid hierarchical plan: {}", message.into()))
}
