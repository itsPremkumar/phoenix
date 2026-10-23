//! The expert panel.
//!
//! An expert is a specialist with a domain and a set of strengths. The panel routes a
//! task to the experts whose strengths match it, and the operator manages the panel:
//! adding an expert, taking one away, enabling one and disabling one.
//!
//! The routing is deterministic and explainable: the score is the number of the task's
//! words that the expert's domain or strengths name, and the report says which words
//! matched. A task that matches nothing is routed to nobody, because an expert who is
//! chosen for no reason is worse than no expert.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// One expert of the panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expert {
    /// The expert's identifier.
    pub id: String,
    /// The expert's name.
    pub name: String,
    /// The domain the expert works in.
    pub domain: String,
    /// The things the expert is good at.
    pub strengths: Vec<String>,
    /// How urgently this expert's answer is needed when it matches at all:
    /// a higher priority is reported before a lower one, whatever the word
    /// scores say, so a task that names an audit reaches the security
    /// reviewer before it reaches a faster, weaker match.
    #[serde(default)]
    pub priority: u8,
    /// Whether the expert may be routed to.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl Expert {
    /// An expert.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        domain: impl Into<String>,
        strengths: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            domain: domain.into(),
            strengths,
            priority: 0,
            enabled: true,
        }
    }
}

/// One expert's routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routing {
    /// The expert's identifier.
    pub expert_id: String,
    /// The expert's name.
    pub name: String,
    /// How well the expert matches the task.
    pub score: usize,
    /// What matched, for the explanation: the expert's own domain tag, then
    /// each of the expert's words that a task word named.
    pub matched: Vec<String>,
}

/// The panel of experts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpertPanel {
    /// The experts, in the order they were added.
    pub experts: Vec<Expert>,
}

impl ExpertPanel {
    /// An empty panel.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an expert.
    ///
    /// An identifier that is already on the panel replaces the expert: a panel that
    /// held two experts under one name would route on whichever was added last.
    pub fn add(&mut self, expert: Expert) -> Result<(), String> {
        if expert.id.trim().is_empty() {
            return Err("an expert needs an identifier".into());
        }
        if expert.name.trim().is_empty() {
            return Err("an expert needs a name".into());
        }
        if let Some(existing) = self.experts.iter_mut().find(|held| held.id == expert.id) {
            *existing = expert;
            return Ok(());
        }
        self.experts.push(expert);
        Ok(())
    }

    /// Take an expert off the panel.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.experts.len();
        self.experts.retain(|expert| expert.id != id);
        self.experts.len() != before
    }

    /// Enable or disable an expert.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self.experts.iter_mut().find(|expert| expert.id == id) {
            Some(expert) => {
                expert.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// The expert with an identifier.
    pub fn expert(&self, id: &str) -> Option<&Expert> {
        self.experts.iter().find(|expert| expert.id == id)
    }

    /// Route a task to the experts that match it.
    ///
    /// The experts come back best first: an expert with a higher priority is
    /// reported before one with a lower priority whenever both match, and
    /// between equal priorities the better score wins, with the identifiers as
    /// the last tiebreak, so the routing never depends on the order the
    /// experts were added in.
    pub fn route(&self, task: &str) -> Vec<Routing> {
        let words: BTreeSet<String> = task
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| word.len() > 2)
            .map(|word| word.to_lowercase())
            .collect();
        let mut scored: Vec<(u8, Routing)> = self
            .experts
            .iter()
            .filter(|expert| expert.enabled)
            .filter_map(|expert| {
                // The report opens with the expert's own tag, so an operator
                // reading one line knows whose question this was.
                let mut matched: Vec<String> = vec![expert.domain.trim().to_lowercase()];
                let mut score = 0usize;
                let domain = expert.domain.trim().to_lowercase();
                if !domain.is_empty() && words.contains(&domain) {
                    score += 1;
                    matched.push(domain);
                }
                for strength in &expert.strengths {
                    let strength = strength.trim().to_lowercase();
                    if strength.is_empty() {
                        continue;
                    }
                    if words.contains(&strength) {
                        score += 1;
                        matched.push(strength);
                    }
                }
                if score == 0 {
                    return None;
                }
                Some((
                    expert.priority,
                    Routing {
                        expert_id: expert.id.clone(),
                        name: expert.name.clone(),
                        score,
                        matched,
                    },
                ))
            })
            .collect();
        scored.sort_by(|(left_priority, left), (right_priority, right)| {
            right_priority
                .cmp(left_priority)
                .then_with(|| right.score.cmp(&left.score))
                .then_with(|| left.expert_id.cmp(&right.expert_id))
        });
        scored.into_iter().map(|(_, routing)| routing).collect()
    }
}

/// The panel Alpha ships with.
pub fn default_panel() -> ExpertPanel {
    let mut panel = ExpertPanel::new();
    for expert in [
        Expert::new(
            "compilers",
            "Compiler Engineer",
            "compilers",
            vec![
                "rust".into(),
                "llvm".into(),
                "codegen".into(),
                "assembly".into(),
            ],
        ),
        Expert::new(
            "security",
            "Security Reviewer",
            "security",
            vec![
                "vulnerability".into(),
                "audit".into(),
                "crypto".into(),
                "sandbox".into(),
            ],
        ),
        Expert::new(
            "data",
            "Data Engineer",
            "data",
            vec![
                "pipeline".into(),
                "sql".into(),
                "warehouse".into(),
                "analytics".into(),
            ],
        ),
        Expert::new(
            "frontend",
            "Interface Engineer",
            "frontend",
            vec![
                "react".into(),
                "css".into(),
                "accessibility".into(),
                "design".into(),
            ],
        ),
    ] {
        let _ = panel.add(expert);
    }
    // The security reviewer reads first: a task that so much as names an
    // audit is a security question before it is a data question, whatever
    // else the task names along the way.
    if let Some(security) = panel
        .experts
        .iter_mut()
        .find(|expert| expert.id == "security")
    {
        security.priority = 100;
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_routed_to_the_expert_that_matches_it() {
        let panel = default_panel();
        let routings = panel.route("audit the sql pipeline for vulnerabilities");
        assert!(!routings.is_empty());
        assert_eq!(routings[0].expert_id, "security");
        assert!(routings[0].matched.contains(&"security".to_string()));
    }

    #[test]
    fn a_task_that_matches_nobody_is_routed_to_nobody() {
        let panel = default_panel();
        assert!(panel.route("zzz").is_empty());
    }

    #[test]
    fn a_disabled_expert_is_not_routed_to() {
        let mut panel = default_panel();
        assert!(panel.set_enabled("security", false));
        let routings = panel.route("audit the security of the compiler");
        assert!(routings
            .iter()
            .all(|routing| routing.expert_id != "security"));
    }

    #[test]
    fn an_expert_that_is_added_twice_replaces_the_first() {
        let mut panel = ExpertPanel::new();
        panel.add(Expert::new("a", "A", "one", vec![])).unwrap();
        panel
            .add(Expert::new("a", "A again", "two", vec![]))
            .unwrap();
        assert_eq!(panel.experts.len(), 1);
        assert_eq!(panel.expert("a").unwrap().domain, "two");
    }

    #[test]
    fn an_expert_without_a_name_is_refused() {
        let mut panel = ExpertPanel::new();
        assert!(panel.add(Expert::new("a", "  ", "one", vec![])).is_err());
    }

    #[test]
    fn the_routing_does_not_depend_on_the_order_the_experts_were_added() {
        let mut panel = default_panel();
        panel.experts.reverse();
        let routings = panel.route("audit the sql pipeline");
        let ids: Vec<&str> = routings.iter().map(|r| r.expert_id.as_str()).collect();
        assert_eq!(ids[0], "security");
    }
}
