//! Company blueprints.
//!
//! A blueprint turns one archetype key into a staffing and workspace plan: the
//! departments, the roles inside them, the board, and the rooms every company of
//! that kind starts with. Provisioning applies the plan; it never invents a
//! structure at runtime.

use serde::{Deserialize, Serialize};

/// One role inside a department.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintRole {
    /// Job title.
    pub title: String,
    /// Short seniority label.
    pub seniority: String,
    /// Capabilities the role is expected to have.
    pub capabilities: Vec<String>,
    /// Day-one responsibilities.
    pub responsibilities: Vec<String>,
}

/// One department and its roles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintDepartment {
    /// Department name.
    pub name: String,
    /// Why the department exists.
    pub purpose: String,
    /// Roles inside it.
    pub roles: Vec<BlueprintRole>,
}

/// One room every company of this kind starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintRoom {
    /// Room name inside the company.
    pub name: String,
    /// What the room is for.
    pub purpose: String,
    /// Room mode: mention, moderated, quorum, parallel or round_robin.
    pub mode: String,
}

/// A complete staffing and workspace plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyBlueprint {
    /// Archetype key, matching phoenix-company's catalogue.
    pub key: String,
    /// Display name.
    pub display_name: String,
    /// One-line tagline used as the company description.
    pub tagline: String,
    /// Departments.
    pub departments: Vec<BlueprintDepartment>,
    /// Board name.
    pub board_name: String,
    /// Rooms.
    pub rooms: Vec<BlueprintRoom>,
    /// Seed project names.
    pub seed_projects: Vec<String>,
}

fn role(
    title: &str,
    seniority: &str,
    capabilities: &[&str],
    responsibilities: &[&str],
) -> BlueprintRole {
    BlueprintRole {
        title: title.to_string(),
        seniority: seniority.to_string(),
        capabilities: capabilities.iter().map(|value| value.to_string()).collect(),
        responsibilities: responsibilities
            .iter()
            .map(|value| value.to_string())
            .collect(),
    }
}

fn department(name: &str, purpose: &str, roles: Vec<BlueprintRole>) -> BlueprintDepartment {
    BlueprintDepartment {
        name: name.to_string(),
        purpose: purpose.to_string(),
        roles,
    }
}

fn room(name: &str, purpose: &str, mode: &str) -> BlueprintRoom {
    BlueprintRoom {
        name: name.to_string(),
        purpose: purpose.to_string(),
        mode: mode.to_string(),
    }
}

/// Every shipped blueprint.
pub fn blueprints() -> Vec<CompanyBlueprint> {
    vec![
        CompanyBlueprint {
            key: "software_agency".into(),
            display_name: "Software Engineering Agency".into(),
            tagline: "A full-stack delivery org with platform, product and quality teams.".into(),
            departments: vec![
                department(
                    "Platform",
                    "Owns the runtime, storage and delivery pipeline.",
                    vec![
                        role(
                            "Platform Lead",
                            "lead",
                            &["rust", "architecture", "review"],
                            &["own the platform roadmap", "review platform changes"],
                        ),
                        role(
                            "Backend Engineer",
                            "senior",
                            &["rust", "surrealdb", "api"],
                            &["build services", "own migrations"],
                        ),
                    ],
                ),
                department(
                    "Product",
                    "Owns scope, sequencing and customer outcomes.",
                    vec![
                        role(
                            "Product Lead",
                            "lead",
                            &["planning", "spec", "triage"],
                            &["own scope", "sequence the backlog"],
                        ),
                        role(
                            "Product Engineer",
                            "mid",
                            &["react", "ux", "testing"],
                            &["ship the surface", "cover it with tests"],
                        ),
                    ],
                ),
                department(
                    "Quality",
                    "Owns verification, evidence and release gates.",
                    vec![
                        role(
                            "QA Lead",
                            "lead",
                            &["testing", "evals", "release"],
                            &["own the gate", "sign off releases"],
                        ),
                        role(
                            "Automation Engineer",
                            "mid",
                            &["rust", "playwright", "ci"],
                            &["keep CI green", "automate regressions"],
                        ),
                    ],
                ),
            ],
            board_name: "Delivery board".into(),
            rooms: vec![
                room(
                    "general",
                    "Company-wide announcements and standups.",
                    "mention",
                ),
                room(
                    "delivery",
                    "Ship-room for active delivery work.",
                    "round_robin",
                ),
                room(
                    "leadership",
                    "Leads only: scope, risk and staffing.",
                    "moderated",
                ),
            ],
            seed_projects: vec!["Workspace shell".into(), "Plugin host hardening".into()],
        },
        CompanyBlueprint {
            key: "research_lab".into(),
            display_name: "Autonomous Research Lab".into(),
            tagline: "Hypothesis-driven research with experiment tracking and peer review.".into(),
            departments: vec![
                department(
                    "Discovery",
                    "Finds questions worth answering.",
                    vec![
                        role(
                            "Research Lead",
                            "lead",
                            &["synthesis", "prioritisation"],
                            &["own the research agenda", "chair review"],
                        ),
                        role(
                            "Literature Analyst",
                            "senior",
                            &["retrieval", "citations"],
                            &["map prior work", "keep evidence honest"],
                        ),
                    ],
                ),
                department(
                    "Experimentation",
                    "Runs the experiments and records what happened.",
                    vec![
                        role(
                            "Experiment Engineer",
                            "senior",
                            &["python", "statistics", "pipelines"],
                            &["run experiments", "record results"],
                        ),
                        role(
                            "Data Steward",
                            "mid",
                            &["datasets", "provenance"],
                            &["curate datasets", "track provenance"],
                        ),
                    ],
                ),
                department(
                    "Publishing",
                    "Turns results into readable output.",
                    vec![
                        role(
                            "Editor",
                            "lead",
                            &["writing", "review"],
                            &["own the report", "enforce the citation contract"],
                        ),
                        role(
                            "Figure Designer",
                            "mid",
                            &["dataviz", "svg"],
                            &["produce figures", "keep them readable"],
                        ),
                    ],
                ),
            ],
            board_name: "Experiment board".into(),
            rooms: vec![
                room("general", "Lab-wide coordination.", "mention"),
                room("lab-notes", "Running notes per experiment.", "parallel"),
                room("peer-review", "Structured review of claims.", "quorum"),
            ],
            seed_projects: vec![
                "Retrieval quality study".into(),
                "Compaction recall benchmark".into(),
            ],
        },
        CompanyBlueprint {
            key: "design_studio".into(),
            display_name: "Creative Design Studio".into(),
            tagline: "Product design, brand systems and critique-driven iteration.".into(),
            departments: vec![
                department(
                    "Design",
                    "Owns interaction and visual design.",
                    vec![
                        role(
                            "Design Lead",
                            "lead",
                            &["systems", "critique"],
                            &["own the design system", "run critique"],
                        ),
                        role(
                            "Product Designer",
                            "senior",
                            &["figma", "flows"],
                            &["design flows", "hand off specs"],
                        ),
                    ],
                ),
                department(
                    "Brand",
                    "Owns voice, identity and marketing surfaces.",
                    vec![
                        role(
                            "Brand Strategist",
                            "lead",
                            &["positioning", "voice"],
                            &["own the brand", "review every surface"],
                        ),
                        role(
                            "Motion Designer",
                            "mid",
                            &["motion", "svg"],
                            &["produce motion specs", "keep them light"],
                        ),
                    ],
                ),
                department(
                    "Insight",
                    "Owns customer evidence.",
                    vec![
                        role(
                            "User Researcher",
                            "senior",
                            &["interviews", "synthesis"],
                            &["run studies", "publish findings"],
                        ),
                        role(
                            "Design Engineer",
                            "mid",
                            &["react", "css"],
                            &["prototype", "prove the handoff"],
                        ),
                    ],
                ),
            ],
            board_name: "Studio board".into(),
            rooms: vec![
                room("general", "Studio-wide coordination.", "mention"),
                room("critique", "Weekly design critique.", "round_robin"),
                room(
                    "client-helios",
                    "Shared room for the Helios engagement.",
                    "moderated",
                ),
            ],
            seed_projects: vec!["Design system v2".into(), "Helios brand refresh".into()],
        },
        CompanyBlueprint {
            key: "growth_team".into(),
            display_name: "Growth and Lifecycle Team".into(),
            tagline: "Acquisition experiments, lifecycle messaging and revenue analysis.".into(),
            departments: vec![
                department(
                    "Acquisition",
                    "Finds and converts new users.",
                    vec![
                        role(
                            "Growth Lead",
                            "lead",
                            &["experiments", "funnel"],
                            &["own the funnel", "prioritise tests"],
                        ),
                        role(
                            "Lifecycle Marketer",
                            "senior",
                            &["email", "segments"],
                            &["own lifecycle messaging", "measure lift"],
                        ),
                    ],
                ),
                department(
                    "Analytics",
                    "Measures what happened and why.",
                    vec![
                        role(
                            "Analyst",
                            "senior",
                            &["sql", "dashboards"],
                            &["own the metric definitions", "publish weekly readouts"],
                        ),
                        role(
                            "Data Engineer",
                            "mid",
                            &["pipelines", "dbt"],
                            &["keep the pipeline correct", "document lineage"],
                        ),
                    ],
                ),
                department(
                    "Revenue",
                    "Owns pricing and expansion.",
                    vec![
                        role(
                            "Revenue Lead",
                            "lead",
                            &["pricing", "forecast"],
                            &["own pricing", "report forecast"],
                        ),
                        role(
                            "Customer Success Engineer",
                            "mid",
                            &["onboarding", "support"],
                            &["own onboarding", "close the loop on issues"],
                        ),
                    ],
                ),
            ],
            board_name: "Growth board".into(),
            rooms: vec![
                room("general", "Team-wide coordination.", "mention"),
                room("experiments", "Live experiment log.", "parallel"),
                room("revenue", "Pricing and expansion decisions.", "moderated"),
            ],
            seed_projects: vec!["Activation lift".into(), "Pricing study".into()],
        },
    ]
}

/// Look one blueprint up by key.
pub fn blueprint(key: &str) -> Option<CompanyBlueprint> {
    blueprints().into_iter().find(|plan| plan.key == key)
}

/// The total number of roles a blueprint staffs.
pub fn headcount(plan: &CompanyBlueprint) -> usize {
    plan.departments.iter().map(|dept| dept.roles.len()).sum()
}
