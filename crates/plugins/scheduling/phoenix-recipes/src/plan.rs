use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::manifest::{Recipe, RecipeOutput, RecipeResponse, RetryConfig, SubRecipe};

pub const MAX_PLAN_STEPS: usize = 64;

pub const MAX_PLAN_EDGES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub title: String,
    pub description: String,
    pub role: Option<String>,
    pub depends_on: Vec<String>,
    pub acceptance: Option<String>,
    pub sub_recipe: Option<String>,
    pub priority: i64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanSettings {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub max_turns: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RecipePlan {
    pub summary: String,
    pub steps: Vec<PlanStep>,
    pub settings: PlanSettings,
    pub tools: Vec<String>,
    pub agents: Vec<String>,
    pub outputs: Vec<RecipeOutput>,
    pub retry: Option<RetryConfig>,
    pub response: Option<RecipeResponse>,
    pub sub_recipes: Vec<SubRecipe>,
    pub base_dir: Option<std::path::PathBuf>,
}

impl RecipePlan {
    pub fn from_recipe(recipe: &Recipe) -> Result<Self, crate::RecipeError> {
        Self::from_recipe_in(recipe, None)
    }

    pub fn from_recipe_in(
        recipe: &Recipe,
        base_dir: Option<std::path::PathBuf>,
    ) -> Result<Self, crate::RecipeError> {
        let mut steps = match &recipe.steps {
            Some(steps) if !steps.is_empty() => steps
                .iter()
                .map(|step| PlanStep {
                    id: step.id.clone(),
                    title: step.title.clone().unwrap_or_else(|| step.id.clone()),
                    description: step
                        .prompt
                        .clone()
                        .unwrap_or_else(|| step.title.clone().unwrap_or_default()),
                    role: step.role.clone(),
                    depends_on: step.depends_on.clone().unwrap_or_default(),
                    acceptance: step.acceptance.clone(),
                    sub_recipe: step.sub_recipe.clone(),
                    priority: step.priority.unwrap_or(0),
                })
                .collect::<Vec<_>>(),
            _ => steps_from_instructions(recipe),
        };
        if steps.is_empty() {
            steps.push(PlanStep {
                id: "run".to_string(),
                title: recipe.title.clone(),
                description: recipe
                    .effective_prompt()
                    .unwrap_or_else(|| recipe.description.clone()),
                role: None,
                depends_on: Vec::new(),
                acceptance: None,
                sub_recipe: None,
                priority: 0,
            });
        }
        validate_steps(&steps)?;
        let settings = recipe
            .settings
            .as_ref()
            .map(|settings| PlanSettings {
                provider: settings.provider.clone(),
                model: settings.model.clone(),
                temperature: settings.temperature,
                max_turns: settings.max_turns,
            })
            .unwrap_or_default();
        Ok(RecipePlan {
            summary: recipe.description.clone(),
            steps,
            settings,
            tools: recipe.tools.clone().unwrap_or_default(),
            agents: recipe.agents.clone().unwrap_or_default(),
            outputs: recipe.outputs.clone().unwrap_or_default(),
            retry: recipe.retry.clone(),
            response: recipe.response.clone(),
            sub_recipes: recipe.sub_recipes.clone().unwrap_or_default(),
            base_dir,
        })
    }

    pub fn sub_recipe(&self, name: &str) -> Option<&SubRecipe> {
        self.sub_recipes.iter().find(|sub| sub.name == name)
    }

    pub fn ready_steps(&self, finished: &BTreeSet<String>) -> Vec<&PlanStep> {
        self.steps
            .iter()
            .filter(|step| !finished.contains(&step.id))
            .filter(|step| {
                step.depends_on
                    .iter()
                    .all(|dependency| finished.contains(dependency))
            })
            .collect()
    }

    pub fn layers(&self) -> Vec<Vec<&PlanStep>> {
        let mut finished: BTreeSet<String> = BTreeSet::new();
        let mut layers = Vec::new();
        while finished.len() < self.steps.len() {
            let ready = self.ready_steps(&finished);
            if ready.is_empty() {
                break;
            }
            for step in &ready {
                finished.insert(step.id.clone());
            }
            layers.push(ready);
        }
        layers
    }

    pub fn to_plan_json(&self) -> Value {
        json!({
            "summary": self.summary,
            "tasks": self
                .steps
                .iter()
                .map(|step| {
                    json!({
                        "key": step.id,
                        "title": step.title,
                        "description": step.description,
                        "role": step.role,
                        "depends_on": step.depends_on,
                        "acceptance": step.acceptance,
                        "priority": step.priority,
                    })
                })
                .collect::<Vec<_>>(),
        })
    }

    pub fn to_graph_json(&self) -> Value {
        let mut nodes = serde_json::Map::new();
        let mut edges = Vec::new();
        for step in &self.steps {
            nodes.insert(
                step.id.clone(),
                json!({
                    "title": step.title,
                    "description": step.description,
                    "role": step.role,
                    "acceptance": step.acceptance,
                    "priority": step.priority,
                }),
            );
            for dependency in &step.depends_on {
                edges.push(json!({"from": dependency, "to": step.id}));
            }
        }
        json!({"nodes": nodes, "edges": edges})
    }

    pub fn layer_summary(&self) -> Vec<Vec<String>> {
        self.layers()
            .into_iter()
            .map(|layer| {
                layer
                    .into_iter()
                    .map(|step| step.id.clone())
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

fn steps_from_instructions(recipe: &Recipe) -> Vec<PlanStep> {
    let Some(instructions) = recipe.instructions.as_deref() else {
        return Vec::new();
    };
    let mut steps: Vec<PlanStep> = Vec::new();
    let mut preamble = String::new();
    let mut current: Option<(String, String, String)> = None;

    let flush = |current: &mut Option<(String, String, String)>, steps: &mut Vec<PlanStep>| {
        if let Some((id, title, body)) = current.take() {
            let body = body.trim().to_string();
            if body.is_empty() {
                return;
            }
            steps.push(PlanStep {
                id,
                title,
                description: body,
                role: None,
                depends_on: Vec::new(),
                acceptance: None,
                sub_recipe: None,
                priority: 0,
            });
        }
    };

    for line in instructions.lines() {
        let trimmed = line.trim_start();
        let heading = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("### "));
        let Some(heading) = heading else {
            match &mut current {
                Some((_, _, body)) => {
                    body.push('\n');
                    body.push_str(line);
                }
                None => {
                    preamble.push_str(line);
                    preamble.push('\n');
                }
            }
            continue;
        };
        let after_step = if heading.len() >= 4 && heading[..4].eq_ignore_ascii_case("step") {
            Some(&heading[4..])
        } else {
            None
        };
        let Some(after_step) = after_step else {
            match &mut current {
                Some((_, _, body)) => {
                    body.push('\n');
                    body.push_str(line);
                }
                None => {
                    preamble.push_str(line);
                    preamble.push('\n');
                }
            }
            continue;
        };
        let after_step_trimmed = after_step.trim_start();
        let title_part = match after_step_trimmed
            .chars()
            .next()
            .filter(|ch| matches!(ch, ':' | '-' | '–' | '.' | ')'))
        {
            Some(separator) => after_step_trimmed[separator.len_utf8()..].trim_start(),
            None => after_step_trimmed,
        };
        let (number, title) = split_number(title_part);
        flush(&mut current, &mut steps);
        let id = number
            .map(|number| format!("step{number}"))
            .unwrap_or_else(|| format!("step{}", steps.len() + 1));
        let title = title.unwrap_or_else(|| format!("Step {}", steps.len() + 1));
        current = Some((id, title, String::new()));
    }
    flush(&mut current, &mut steps);

    if steps.is_empty() {
        return Vec::new();
    }
    let preamble = preamble.trim();
    if !preamble.is_empty() {
        steps[0].description = format!("{preamble}\n\n{}", steps[0].description);
    }
    for index in 1..steps.len() {
        steps[index].depends_on = vec![steps[index - 1].id.clone()];
    }
    steps
}

fn split_number(text: &str) -> (Option<String>, Option<String>) {
    let text = text.trim();
    let digits: String = text.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        return (None, Some(text.to_string()));
    }
    let rest = text[digits.len()..].trim_start();
    let title = rest
        .trim_start_matches([':', '-', '–', '.', ')'])
        .trim()
        .to_string();
    (
        Some(digits),
        if title.is_empty() { None } else { Some(title) },
    )
}

fn validate_steps(steps: &[PlanStep]) -> Result<(), crate::RecipeError> {
    if steps.is_empty() {
        return Err(crate::RecipeError::Invalid(
            "a plan must have at least one step".into(),
        ));
    }
    if steps.len() > MAX_PLAN_STEPS {
        return Err(crate::RecipeError::Invalid(format!(
            "a plan may have at most {MAX_PLAN_STEPS} steps, this one has {}",
            steps.len()
        )));
    }
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    for step in steps {
        if step.id.trim().is_empty() {
            return Err(crate::RecipeError::Invalid(
                "a step's id cannot be empty".into(),
            ));
        }
        if !ids.insert(step.id.as_str()) {
            return Err(crate::RecipeError::Invalid(format!(
                "duplicate step id `{}`",
                step.id
            )));
        }
    }
    let mut edges = 0usize;
    for step in steps {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for dependency in &step.depends_on {
            if !ids.contains(dependency.as_str()) {
                return Err(crate::RecipeError::Invalid(format!(
                    "step `{}` depends on `{}`, which is not a step of this plan",
                    step.id, dependency
                )));
            }
            if dependency == &step.id {
                return Err(crate::RecipeError::Invalid(format!(
                    "step `{}` depends on itself",
                    step.id
                )));
            }
            if !seen.insert(dependency.as_str()) {
                return Err(crate::RecipeError::Invalid(format!(
                    "step `{}` depends on `{}` twice",
                    step.id, dependency
                )));
            }
            edges += 1;
        }
    }
    if edges > MAX_PLAN_EDGES {
        return Err(crate::RecipeError::Invalid(format!(
            "a plan may have at most {MAX_PLAN_EDGES} dependency edges, this one has {edges}"
        )));
    }
    let mut incoming: BTreeMap<&str, usize> = steps
        .iter()
        .map(|step| (step.id.as_str(), 0usize))
        .collect();
    for step in steps {
        for _ in &step.depends_on {
            *incoming.get_mut(step.id.as_str()).expect("the step exists") += 1;
        }
    }
    let mut resolved: BTreeSet<&str> = BTreeSet::new();
    let mut frontier: Vec<&str> = steps
        .iter()
        .filter(|step| step.depends_on.is_empty())
        .map(|step| step.id.as_str())
        .collect();
    while let Some(id) = frontier.pop() {
        if !resolved.insert(id) {
            continue;
        }
        for step in steps {
            if step.depends_on.iter().any(|dep| dep == id) {
                let remaining = incoming.get_mut(step.id.as_str()).expect("the step exists");
                *remaining -= 1;
                if *remaining == 0 {
                    frontier.push(step.id.as_str());
                }
            }
        }
    }
    if resolved.len() != steps.len() {
        let cyclic: Vec<&str> = steps
            .iter()
            .map(|step| step.id.as_str())
            .filter(|id| !resolved.contains(id))
            .collect();
        return Err(crate::RecipeError::Invalid(format!(
            "the plan's steps contain a cycle: {}",
            cyclic.join(", ")
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(body: &str) -> Recipe {
        Recipe::from_content(&format!("title: T\ndescription: D\n{body}")).expect("parses")
    }

    #[test]
    fn explicit_steps_are_used() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: collect\n    title: Collect\n    prompt: gather\n  - id: write\n    title: Write\n    prompt: write it\n    depends_on: [collect]\n",
        ))
        .expect("compiles");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[1].depends_on, vec!["collect".to_string()]);
    }

    #[test]
    fn instructions_are_split_on_step_headings() {
        let plan = RecipePlan::from_recipe(&recipe(
            "instructions: |\n  ## Step 1: Collect\n  gather the data\n  ## Step 2: Write\n  write the report\n",
        ))
        .expect("compiles");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].title, "Collect");
        assert_eq!(plan.steps[1].depends_on, vec!["step1".to_string()]);
    }

    #[test]
    fn the_preamble_is_kept_with_the_first_step() {
        let plan = RecipePlan::from_recipe(&recipe(
            "instructions: |\n  Shared context here.\n  ## Step 1: Collect\n  gather the data\n",
        ))
        .expect("compiles");
        assert!(plan.steps[0].description.contains("Shared context here."));
    }

    #[test]
    fn a_recipe_without_steps_becomes_one_step() {
        let plan = RecipePlan::from_recipe(&recipe("prompt: do the thing\n")).expect("compiles");
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].description, "do the thing");
    }

    #[test]
    fn a_duplicate_step_id_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: a\n    prompt: y\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("duplicate step id"));
    }

    #[test]
    fn an_unresolvable_dependency_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n    depends_on: [missing]\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("not a step of this plan"));
    }

    #[test]
    fn a_cycle_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n    depends_on: [b]\n  - id: b\n    prompt: y\n    depends_on: [a]\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("cycle"));
    }

    #[test]
    fn parallel_steps_share_a_layer() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: b\n    prompt: y\n  - id: c\n    prompt: z\n    depends_on: [a, b]\n",
        ))
        .expect("compiles");
        assert_eq!(
            plan.layer_summary(),
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string()]
            ]
        );
    }

    #[test]
    fn the_plan_json_matches_phoenixs_plan_shape() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    title: A\n    prompt: does a\n",
        ))
        .expect("compiles");
        let json = plan.to_plan_json();
        let tasks = json["tasks"].as_array().expect("tasks");
        assert_eq!(tasks[0]["key"], "a");
        assert_eq!(tasks[0]["title"], "A");
        assert_eq!(tasks[0]["description"], "does a");
    }

    #[test]
    fn the_graph_json_lists_nodes_and_edges() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: b\n    prompt: y\n    depends_on: [a]\n",
        ))
        .expect("compiles");
        let graph = plan.to_graph_json();
        assert_eq!(graph["nodes"].as_object().expect("nodes").len(), 2);
        assert_eq!(graph["edges"].as_array().expect("edges").len(), 1);
    }
}
