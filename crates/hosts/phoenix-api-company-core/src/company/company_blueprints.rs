use phoenix_storage_surrealdb::company_os::{
    new_id, now_ts, Accountability, Charter, KeyResult, Objective, OrgUnit, Role,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

pub(crate) type ArchetypeRow = (String, String, String);

/// Core archetypes can be installed at startup from persisted catalog data.
static ARCHETYPES: OnceLock<Vec<ArchetypeRow>> = OnceLock::new();

pub fn install_archetypes(rows: Vec<ArchetypeRow>) {
    let _ = ARCHETYPES.set(rows);
}

pub(crate) fn archetype_catalogue_rows() -> Vec<ArchetypeRow> {
    ARCHETYPES.get().cloned().unwrap_or_default()
}

pub(crate) fn known_archetypes() -> Vec<String> {
    archetype_catalogue_rows()
        .into_iter()
        .map(|row| row.0)
        .collect()
}

pub(crate) fn slugify_handle(raw: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for character in raw.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            pending_dash = false;
        } else if !slug.is_empty() && !pending_dash {
            slug.push('-');
            pending_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("unit");
    }
    if slug.starts_with(|c: char| c.is_ascii_digit()) {
        slug.insert_str(0, "x-");
    }
    slug.chars().take(64).collect()
}

pub(crate) fn display_from_handle(handle: &str) -> String {
    handle
        .replace('-', " ")
        .split_whitespace()
        .map(|word| {
            let mut characters = word.chars();
            match characters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone)]
pub(crate) struct Planned {
    pub handle: String,
    pub display_name: String,
    pub role_title: String,
    pub unit_name: String,
    pub reports_to_handle: Option<String>,
    pub employment_type: String,
    pub clearance: String,
    pub responsibilities: Vec<String>,
    pub bot_template: Option<String>,
    pub domain_tags: Vec<String>,
    pub authority_grant: Option<Vec<String>>,
    pub decision_authority: Vec<String>,
    pub max_concurrent_assignments: u32,
    pub role_id: Option<String>,
    pub unit_id: Option<String>,
}

struct BlueprintRoleSpec<'a> {
    handle: &'a str,
    role: &'a str,
    unit: &'a str,
    template: Option<&'a str>,
    reports_to: Option<&'a str>,
    clearance: &'a str,
    employment_type: &'a str,
    max_assignments: u32,
    responsibilities: &'a [&'a str],
    capabilities: &'a [&'a str],
    authority: &'a [&'a str],
}

impl Planned {
    fn new(spec: BlueprintRoleSpec<'_>) -> Self {
        Self {
            handle: spec.handle.to_string(),
            display_name: display_from_handle(spec.handle),
            role_title: spec.role.to_string(),
            unit_name: spec.unit.to_string(),
            reports_to_handle: spec.reports_to.map(str::to_string),
            employment_type: spec.employment_type.to_string(),
            clearance: spec.clearance.to_string(),
            responsibilities: spec
                .responsibilities
                .iter()
                .map(|s| s.to_string())
                .collect(),
            bot_template: spec.template.map(str::to_string),
            domain_tags: spec.capabilities.iter().map(|s| s.to_string()).collect(),
            authority_grant: None,
            decision_authority: spec.authority.iter().map(|s| s.to_string()).collect(),
            max_concurrent_assignments: spec.max_assignments,
            role_id: None,
            unit_id: None,
        }
    }

    pub fn preview(&self) -> Value {
        json!({
            "handle": self.handle,
            "display_name": self.display_name,
            "role": self.role_title,
            "unit": self.unit_name,
            "reports_to": self.reports_to_handle,
            "employment_type": self.employment_type,
            "clearance": self.clearance,
            "bot_template": self.bot_template,
            "domain_tags": self.domain_tags,
            "authority_grant": self.authority_grant,
            "decision_authority": self.decision_authority,
        })
    }
}

const EXEC: &str = "L5_EXECUTIVE";
const DIRECTOR: &str = "L4_DIRECTOR";
const LEAD: &str = "L3_LEAD";
const SPECIALIST: &str = "L2_SPECIALIST";
const WORKER: &str = "L1_WORKER";

fn company_roster() -> Vec<Planned> {
    vec![
        Planned::new(BlueprintRoleSpec {
            handle: "ceo",
            role: "Executive Director",
            unit: "Executive",
            template: Some("ceo"),
            reports_to: None,
            clearance: EXEC,
            employment_type: "executive",
            max_assignments: 4,
            responsibilities: &[
                "Company strategy",
                "Budget allocation",
                "Governance",
                "Hiring and restructuring",
            ],
            capabilities: &["planning", "delegation", "governance"],
            authority: &[
                "budget_approval",
                "department_synthesis",
                "strategic_pivot",
                "hire_terminate",
                "restructure",
                "emergency_halt",
            ],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "cto",
            role: "Lead Architect",
            unit: "Product & Engineering",
            template: Some("architect"),
            reports_to: Some("ceo"),
            clearance: DIRECTOR,
            employment_type: "employee",
            max_assignments: 5,
            responsibilities: &[
                "System architecture",
                "Technical standards",
                "Code review sign-off",
                "Tech stack selection",
            ],
            capabilities: &["planning", "code_review", "documentation"],
            authority: &[
                "architecture_sign_off",
                "rfc_approval",
                "tech_stack_selection",
            ],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "product-manager",
            role: "Product Manager",
            unit: "Product & Engineering",
            template: Some("researcher"),
            reports_to: Some("cto"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &[
                "Requirements",
                "Prioritization",
                "Acceptance criteria",
                "Stakeholder synthesis",
            ],
            capabilities: &["research", "planning", "documentation"],
            authority: &["backlog_prioritization"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "backend-lead",
            role: "Senior Backend Engineer",
            unit: "Product & Engineering",
            template: Some("coder"),
            reports_to: Some("cto"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Backend services", "APIs", "Data layer"],
            capabilities: &["coding", "testing"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "frontend-lead",
            role: "Frontend Engineer",
            unit: "Product & Engineering",
            template: Some("coder"),
            reports_to: Some("cto"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Web workspace", "Interaction design", "Accessibility"],
            capabilities: &["coding", "frontend"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "qa-lead",
            role: "QA & Verification Lead",
            unit: "Security & SRE",
            template: Some("tester"),
            reports_to: Some("cto"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &[
                "Test strategy",
                "Regression verification",
                "Definition-of-Done enforcement",
            ],
            capabilities: &["testing", "code_review"],
            authority: &["work_acceptance"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "security-lead",
            role: "Security Lead",
            unit: "Security & SRE",
            template: Some("security"),
            reports_to: Some("ceo"),
            clearance: DIRECTOR,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Threat modeling", "Vulnerability triage", "Security review"],
            capabilities: &["security", "code_review"],
            authority: &["security_sign_off", "release_block"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "sre-lead",
            role: "Site Reliability Engineer",
            unit: "Security & SRE",
            template: Some("sre"),
            reports_to: Some("cto"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Deployment", "Observability", "Incident response"],
            capabilities: &["devops", "monitoring"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "research-lead",
            role: "Research Lead",
            unit: "Research & Growth",
            template: Some("researcher"),
            reports_to: Some("ceo"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Deep research", "Market intelligence", "Synthesis"],
            capabilities: &["research", "documentation"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "support-lead",
            role: "Customer Support Lead",
            unit: "Research & Growth",
            template: Some("support"),
            reports_to: Some("cto"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Inbound triage", "Customer questions", "Issue reproduction"],
            capabilities: &["support", "documentation"],
            authority: &[],
        }),
    ]
}

fn open_source_roster() -> Vec<Planned> {
    vec![
        Planned::new(BlueprintRoleSpec {
            handle: "maintainer-lead",
            role: "Maintainer Lead",
            unit: "Leadership",
            template: Some("ceo"),
            reports_to: None,
            clearance: EXEC,
            employment_type: "executive",
            max_assignments: 3,
            responsibilities: &["Roadmap", "Release policy", "Escalation"],
            capabilities: &["planning", "governance"],
            authority: &["release_approval", "hire_terminate", "restructure"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "issue-triage",
            role: "Issue Triage Engineer",
            unit: "Issue Triage",
            template: Some("support"),
            reports_to: Some("maintainer-lead"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Issue ingestion", "Reproduction", "Labeling"],
            capabilities: &["support", "testing"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "core-maintainer",
            role: "Core Maintainer",
            unit: "Core Development",
            template: Some("coder"),
            reports_to: Some("maintainer-lead"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Feature work", "Bug fixes", "Refactoring"],
            capabilities: &["coding", "testing"],
            authority: &["code_merge"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "pr-reviewer",
            role: "Code Reviewer",
            unit: "Review & Security",
            template: Some("reviewer"),
            reports_to: Some("maintainer-lead"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["PR review", "Static analysis", "Upstream CVE audit"],
            capabilities: &["code_review", "security"],
            authority: &["work_acceptance"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "security-scanner",
            role: "Security Scanner",
            unit: "Review & Security",
            template: Some("security"),
            reports_to: Some("pr-reviewer"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Dependency audit", "Secret scanning"],
            capabilities: &["security"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "release-manager",
            role: "Release Manager",
            unit: "Release & Docs",
            template: Some("technical-writer"),
            reports_to: Some("maintainer-lead"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Semantic versioning", "Changelog synthesis", "Packaging"],
            capabilities: &["documentation", "devops"],
            authority: &["release_approval"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "doc-writer",
            role: "Technical Writer",
            unit: "Release & Docs",
            template: Some("technical-writer"),
            reports_to: Some("release-manager"),
            clearance: WORKER,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Documentation", "Examples", "Migration guides"],
            capabilities: &["documentation"],
            authority: &[],
        }),
    ]
}

fn soc_roster() -> Vec<Planned> {
    vec![
        Planned::new(BlueprintRoleSpec {
            handle: "soc-lead",
            role: "SOC Chief",
            unit: "Command",
            template: Some("ceo"),
            reports_to: None,
            clearance: EXEC,
            employment_type: "executive",
            max_assignments: 3,
            responsibilities: &["Detection policy", "Escalation policy", "Incident command"],
            capabilities: &["security", "governance"],
            authority: &["incident_command", "hire_terminate"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "telemetry-analyst",
            role: "Telemetry Analyst",
            unit: "Blue Team",
            template: Some("security"),
            reports_to: Some("soc-lead"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &[
                "Log analysis",
                "Anomaly detection",
                "Threat feed monitoring",
            ],
            capabilities: &["security", "monitoring"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "red-lead",
            role: "Red Team Lead",
            unit: "Red Team",
            template: Some("security"),
            reports_to: Some("soc-lead"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Penetration testing", "Exploit surface mapping"],
            capabilities: &["security"],
            authority: &["penetration_authorization"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "cve-hunter",
            role: "Vulnerability Researcher",
            unit: "Patch Engineering",
            template: Some("researcher"),
            reports_to: Some("soc-lead"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["CVE triage", "Patch synthesis", "Regression testing"],
            capabilities: &["security", "coding", "research"],
            authority: &["patch_sign_off"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "sandbox-verifier",
            role: "Patch Verifier",
            unit: "Patch Engineering",
            template: Some("tester"),
            reports_to: Some("cve-hunter"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Isolated patch verification"],
            capabilities: &["testing", "security"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "compliance-officer",
            role: "Compliance Officer",
            unit: "Command",
            template: Some("technical-writer"),
            reports_to: Some("soc-lead"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["SOC2 evidence", "Audit trails", "Policy documentation"],
            capabilities: &["documentation", "compliance"],
            authority: &[],
        }),
    ]
}

fn research_lab_roster() -> Vec<Planned> {
    vec![
        Planned::new(BlueprintRoleSpec {
            handle: "chief-scientist",
            role: "Chief Scientist",
            unit: "Leadership",
            template: Some("ceo"),
            reports_to: None,
            clearance: EXEC,
            employment_type: "executive",
            max_assignments: 3,
            responsibilities: &[
                "Research direction",
                "Publication standards",
                "Funding narrative",
            ],
            capabilities: &["research", "governance"],
            authority: &["publication_approval", "hire_terminate"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "literature-crawler",
            role: "Literature Researcher",
            unit: "Ingestion",
            template: Some("researcher"),
            reports_to: Some("chief-scientist"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Preprint ingestion", "Citation mapping", "SOTA tracking"],
            capabilities: &["research", "web_search"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "hypothesis-engine",
            role: "Hypothesis Engineer",
            unit: "Theory",
            template: Some("architect"),
            reports_to: Some("chief-scientist"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Hypothesis formulation", "Experiment design"],
            capabilities: &["research", "planning"],
            authority: &["experiment_approval"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "simulation-runner",
            role: "Simulation Engineer",
            unit: "Experimentation",
            template: Some("coder"),
            reports_to: Some("chief-scientist"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Simulation code", "Job execution", "Reproducibility"],
            capabilities: &["coding", "testing"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "paper-writer",
            role: "Paper Writer",
            unit: "Publication",
            template: Some("technical-writer"),
            reports_to: Some("chief-scientist"),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &[
                "Manuscript preparation",
                "Figures",
                "Supplementary material",
            ],
            capabilities: &["documentation", "research"],
            authority: &["manuscript_sign_off"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: "peer-reviewer",
            role: "Internal Reviewer",
            unit: "Publication",
            template: Some("reviewer"),
            reports_to: Some("chief-scientist"),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Blind internal review", "Validity checks"],
            capabilities: &["code_review", "research"],
            authority: &[],
        }),
    ]
}

const CUSTOM_DOMAIN_PROFILES: [(&[&str], &str, &str, &str); 5] = [
    (
        &["game", "rpg", "engine", "physics", "graphics", "gameplay"],
        "Game Studio",
        "Game Development",
        "coder",
    ),
    (
        &[
            "trading",
            "finance",
            "crypto",
            "arbitrage",
            "portfolio",
            "market",
        ],
        "Trading Desk",
        "Trading",
        "coder",
    ),
    (
        &["data", "etl", "pipeline", "analytics", "streaming"],
        "Data Platform",
        "Data Engineering",
        "researcher",
    ),
    (
        &["news", "newsroom", "journalism", "media"],
        "Newsroom",
        "Editorial",
        "technical-writer",
    ),
    (
        &["ngo", "nonprofit", "charity", "non-profit"],
        "NGO",
        "Programs",
        "researcher",
    ),
];

fn custom_roster(prompt: &str) -> (String, String, Vec<Planned>) {
    let lowered = prompt.to_lowercase();
    let mut label = "Custom Collective".to_string();
    let mut unit_theme = "Operations".to_string();
    let mut template_hint = "coder".to_string();
    for (keywords, candidate_label, candidate_unit, candidate_template) in CUSTOM_DOMAIN_PROFILES {
        if keywords.iter().any(|word| lowered.contains(word)) {
            label = candidate_label.to_string();
            unit_theme = candidate_unit.to_string();
            template_hint = candidate_template.to_string();
            break;
        }
    }

    let mut stem: String = slugify_handle(prompt).chars().take(24).collect();
    if stem.is_empty() {
        stem = "collective".to_string();
    }
    let lead = format!("{stem}-lead");
    let architect = format!("{stem}-architect");
    let builder = format!("{stem}-builder");
    let quality = format!("{stem}-quality");
    let ops = format!("{stem}-ops");

    let lead_role = format!("{label} Lead");
    let employees = vec![
        Planned::new(BlueprintRoleSpec {
            handle: &lead,
            role: &lead_role,
            unit: &unit_theme,
            template: Some("ceo"),
            reports_to: None,
            clearance: EXEC,
            employment_type: "executive",
            max_assignments: 3,
            responsibilities: &["Direction", "Prioritization", "Escalation"],
            capabilities: &["planning", "governance"],
            authority: &["hire_terminate", "restructure", "strategic_pivot"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: &architect,
            role: "Solutions Architect",
            unit: &unit_theme,
            template: Some("architect"),
            reports_to: Some(&lead),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Design", "Interface contracts"],
            capabilities: &["planning", "code_review"],
            authority: &["architecture_sign_off"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: &builder,
            role: "Implementation Engineer",
            unit: &unit_theme,
            template: Some(&template_hint),
            reports_to: Some(&architect),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Implementation", "Iteration"],
            capabilities: &["coding", "testing"],
            authority: &[],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: &quality,
            role: "Quality Lead",
            unit: "Quality & Risk",
            template: Some("tester"),
            reports_to: Some(&lead),
            clearance: LEAD,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Verification", "Acceptance"],
            capabilities: &["testing", "code_review"],
            authority: &["work_acceptance"],
        }),
        Planned::new(BlueprintRoleSpec {
            handle: &ops,
            role: "Operations Lead",
            unit: "Operations",
            template: Some("sre"),
            reports_to: Some(&lead),
            clearance: SPECIALIST,
            employment_type: "employee",
            max_assignments: 3,
            responsibilities: &["Scheduling", "Monitoring", "Incident response"],
            capabilities: &["devops", "monitoring"],
            authority: &[],
        }),
    ];
    (label, unit_theme, employees)
}

pub(crate) fn detect_archetype(prompt: &str) -> &'static str {
    let p = prompt.to_lowercase();
    const OPEN_SOURCE: [&str; 8] = [
        "open source",
        "github",
        "pull request",
        "pr review",
        "repo maintainer",
        "semver",
        "changelog",
        "foss",
    ];
    const SOC: [&str; 9] = [
        "soc",
        "cyber",
        "security operations",
        "red team",
        "blue team",
        "pentest",
        "cve",
        "zero-day",
        "vulnerability",
    ];
    const RESEARCH: [&str; 7] = [
        "research lab",
        "scientific",
        "hypothesis",
        "arxiv",
        "paper",
        "simulation",
        "patent",
    ];
    const CUSTOM: [&str; 5] = [
        "game",
        "rpg",
        "custom collective",
        "newsroom",
        "data pipeline",
    ];

    if OPEN_SOURCE.iter().any(|w| p.contains(*w)) {
        return "open_source";
    }
    if SOC.iter().any(|w| p.contains(*w)) {
        return "security_soc";
    }
    if RESEARCH.iter().any(|w| p.contains(*w)) {
        return "research_lab";
    }
    if CUSTOM.iter().any(|w| p.contains(*w)) {
        return "custom";
    }
    "company"
}

pub(crate) struct Blueprint {
    pub name: String,
    pub archetype: String,
    pub description: String,
    pub charter: Charter,
    pub roles: Vec<Role>,
    pub units: Vec<OrgUnit>,
    pub employees: Vec<Planned>,
    pub accountabilities: Vec<Accountability>,
    pub objectives: Vec<Objective>,
}

impl Blueprint {
    pub fn preview(&self) -> Value {
        json!({
            "name": self.name,
            "archetype": self.archetype,
            "description": self.description,
            "headcount": self.employees.len(),
            "units": self.units.iter().map(|unit| json!({
                "name": unit.name,
                "kind": unit.kind,
                "lead": unit.lead_agent_handle,
            })).collect::<Vec<_>>(),
            "employees": self.employees.iter().map(Planned::preview).collect::<Vec<_>>(),
            "accountabilities": self.accountabilities.iter().map(|duty| json!({
                "title": duty.title,
                "primary": duty.primary_agent_handle,
                "backup": duty.backup_agent_handle,
                "escalation": duty.escalation_agent_handle,
            })).collect::<Vec<_>>(),
            "objectives": self.objectives.iter().map(|objective| json!({
                "title": objective.title,
                "key_results": objective.key_results.iter().map(|kr| kr.title.clone()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

fn make_roles(employees: &mut [Planned]) -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    for employee in employees.iter_mut() {
        let key = employee.role_title.trim().to_lowercase();
        let mut matched = None;
        for (index, role) in roles.iter_mut().enumerate() {
            if role.title.trim().to_lowercase() == key {
                for responsibility in &employee.responsibilities {
                    if !role.responsibilities.contains(responsibility) {
                        role.responsibilities.push(responsibility.clone());
                    }
                }
                for capability in &employee.domain_tags {
                    if !role.capabilities.contains(capability) {
                        role.capabilities.push(capability.clone());
                    }
                }
                for authority in &employee.decision_authority {
                    if !role.decision_authority.contains(authority) {
                        role.decision_authority.push(authority.clone());
                    }
                }
                matched = Some(index);
                break;
            }
        }
        let index = match matched {
            Some(index) => index,
            None => {
                roles.push(Role {
                    role_id: new_id("role"),
                    title: employee.role_title.clone(),
                    clearance: employee.clearance.clone(),
                    responsibilities: employee.responsibilities.clone(),
                    capabilities: employee.domain_tags.clone(),
                    decision_authority: employee.decision_authority.clone(),
                    max_concurrent_assignments: employee.max_concurrent_assignments,
                    bot_template: employee.bot_template.clone(),
                });
                roles.len() - 1
            }
        };
        employee.role_id = Some(roles[index].role_id.clone());
    }
    roles
}

fn make_units(employees: &mut [Planned], unit_kinds: &[(&str, &str)]) -> Vec<OrgUnit> {
    let mut units: Vec<OrgUnit> = Vec::new();
    for employee in employees.iter_mut() {
        let name = employee.unit_name.trim().to_string();
        let mut matched = None;
        for (index, unit) in units.iter().enumerate() {
            if unit.name == name {
                matched = Some(index);
                break;
            }
        }
        let index = match matched {
            Some(index) => index,
            None => {
                let kind = unit_kinds
                    .iter()
                    .find(|(unit_name, _)| unit_name.eq_ignore_ascii_case(&name))
                    .map(|(_, kind)| (*kind).to_string())
                    .unwrap_or_else(|| "department".to_string());
                units.push(OrgUnit {
                    unit_id: new_id("unit"),
                    name: name.clone(),
                    kind,
                    parent_unit_id: None,
                    lead_agent_handle: None,
                    purpose: String::new(),
                    room_id: None,
                    board_id: None,
                    role_id: None,
                });
                units.len() - 1
            }
        };
        employee.unit_id = Some(units[index].unit_id.clone());
        if units[index].lead_agent_handle.is_none() {
            units[index].lead_agent_handle = Some(employee.handle.clone());
        }
    }
    units
}

fn wire_accountabilities(
    employees: &[Planned],
    duties: Vec<(String, String, Option<String>)>,
) -> Vec<Accountability> {
    let executive = employees
        .iter()
        .find(|employee| employee.employment_type == "executive")
        .map(|employee| employee.handle.clone())
        .or_else(|| employees.first().map(|employee| employee.handle.clone()))
        .unwrap_or_default();
    let mut out = Vec::new();
    for (title, primary, backup) in duties {
        if primary.is_empty() {
            continue;
        }
        let mut escalation = if !executive.is_empty() && executive != primary {
            Some(executive.clone())
        } else {
            None
        };
        if escalation.is_none() {
            escalation = employees
                .iter()
                .find(|employee| employee.handle != primary)
                .map(|employee| employee.handle.clone());
        }
        out.push(Accountability {
            accountability_id: new_id("acct"),
            title,
            unit_id: None,
            active_agent_handle: Some(primary.clone()),
            primary_agent_handle: primary,
            backup_agent_handle: backup,
            escalation_agent_handle: escalation,
            status: "active".to_string(),
            scope: Vec::new(),
            last_reviewed_at: None,
            failover_reason: String::new(),
            failover_at: None,
        });
    }
    out
}

fn default_duties(employees: &[Planned]) -> Vec<(String, String, Option<String>)> {
    let mut duties = Vec::new();
    let mut seen_units: Vec<&str> = Vec::new();
    for employee in employees {
        if employee.unit_name.is_empty() || seen_units.contains(&employee.unit_name.as_str()) {
            continue;
        }
        seen_units.push(&employee.unit_name);
        let backup = employees
            .iter()
            .find(|peer| peer.unit_name == employee.unit_name && peer.handle != employee.handle)
            .map(|peer| peer.handle.clone());
        duties.push((
            format!("{} delivery", employee.unit_name),
            employee.handle.clone(),
            backup,
        ));
    }
    duties
}

pub(crate) type KeyResultSpec = (String, Option<f64>, Option<f64>);
pub(crate) type ObjectiveSpec = (String, Vec<KeyResultSpec>);

fn default_objectives(archetype: &str) -> Vec<ObjectiveSpec> {
    match archetype {
        "company" => vec![
            (
                "Ship a reliable core platform".to_string(),
                vec![
                    ("Deployment frequency".to_string(), None, Some(5.0)),
                    ("Core availability".to_string(), None, Some(99.5)),
                ],
            ),
            (
                "Maintain a secure, reviewable codebase".to_string(),
                vec![
                    (
                        "Open high-severity findings".to_string(),
                        Some(0.0),
                        Some(0.0),
                    ),
                    (
                        "Work accepted on first review".to_string(),
                        None,
                        Some(80.0),
                    ),
                ],
            ),
        ],
        "open_source" => vec![
            (
                "Keep contributor turnaround fast".to_string(),
                vec![("PR review turnaround (hours)".to_string(), None, Some(24.0))],
            ),
            (
                "Hold quality above a floor".to_string(),
                vec![
                    ("Test coverage".to_string(), None, Some(85.0)),
                    (
                        "Unresolved high-severity CVEs".to_string(),
                        Some(0.0),
                        Some(0.0),
                    ),
                ],
            ),
        ],
        "security_soc" => vec![(
            "Detect and contain quickly".to_string(),
            vec![
                ("Mean time to detect (minutes)".to_string(), None, Some(5.0)),
                (
                    "Mean time to remediate (minutes)".to_string(),
                    None,
                    Some(30.0),
                ),
            ],
        )],
        "research_lab" => vec![(
            "Produce reproducible empirical results".to_string(),
            vec![
                ("Hypotheses validated per week".to_string(), None, Some(5.0)),
                ("Simulation reproducibility".to_string(), None, Some(95.0)),
            ],
        )],
        _ => vec![(
            "Deliver the stated objective continuously".to_string(),
            vec![("Accepted work per week".to_string(), None, Some(5.0))],
        )],
    }
}

pub(crate) fn build_blueprint(
    name: String,
    archetype: String,
    description: String,
    charter: Charter,
    mut employees: Vec<Planned>,
    accountabilities: Vec<(String, String, Option<String>)>,
    objectives: Vec<ObjectiveSpec>,
) -> Blueprint {
    let roles = make_roles(&mut employees);
    let units = make_units(&mut employees, &[]);

    let owner_unit_id = units
        .iter()
        .find(|unit| {
            employees.iter().any(|employee| {
                employee.unit_id.as_deref() == Some(unit.unit_id.as_str())
                    && employee.employment_type != "employee"
            })
        })
        .or_else(|| units.first())
        .map(|unit| unit.unit_id.clone());

    let mut built_objectives = Vec::new();
    for (title, key_results) in objectives {
        let key_results = key_results
            .into_iter()
            .map(|(kr_title, baseline, target)| KeyResult {
                key_result_id: new_id("kr"),
                title: kr_title,
                unit: "%".to_string(),
                baseline,
                target,
                current: None,
                current_basis: "unmeasured".to_string(),
                higher_is_better: true,
                measured_at: None,
                source_kpi_id: None,
                source_board_id: None,
                source_column: None,
            })
            .collect();
        built_objectives.push(Objective {
            objective_id: new_id("obj"),
            title,
            rationale: String::new(),
            key_results,
            status: "active".to_string(),
            owner_unit_id: owner_unit_id.clone(),
            project_ids: Vec::new(),
            created_at: now_ts(),
        });
    }

    let accountabilities = wire_accountabilities(&employees, accountabilities);

    Blueprint {
        name,
        archetype,
        description,
        charter,
        roles,
        units,
        employees,
        accountabilities,
        objectives: built_objectives,
    }
}

pub(crate) struct BlueprintSpec {
    pub name: String,
    pub mission: String,
    pub archetype: Option<String>,
    pub description: String,
    pub vision: String,
    pub values: Vec<String>,
    pub autonomy_tier: String,
    pub budget_total_usd: Option<f64>,
    pub budget_daily_usd: Option<f64>,
    pub currency: String,
}

pub(crate) fn blueprint_for(spec: BlueprintSpec) -> Blueprint {
    let BlueprintSpec {
        name,
        mission,
        archetype,
        description,
        vision,
        values,
        autonomy_tier,
        budget_total_usd,
        budget_daily_usd,
        currency,
    } = spec;
    let requested = archetype.unwrap_or_default().trim().to_lowercase();
    let mut resolved = if known_archetypes().iter().any(|value| value == &requested) {
        requested
    } else {
        detect_archetype(&mission).to_string()
    };

    let catalogue = |key: &str| -> (String, String, String) {
        archetype_catalogue_rows()
            .iter()
            .find(|(archetype, ..)| *archetype == key)
            .map(|(_, display_name, blurb)| {
                (display_name.to_string(), blurb.to_string(), String::new())
            })
            .unwrap_or_default()
    };
    let mut name = name;
    let mut description = description;
    let (employees, blurb) = match resolved.as_str() {
        "open_source" => (open_source_roster(), catalogue("open_source").1),
        "security_soc" => (soc_roster(), catalogue("security_soc").1),
        "research_lab" => (research_lab_roster(), catalogue("research_lab").1),
        "custom" => {
            let (label, _unit_theme, employees) = custom_roster(&mission);
            let blurb = format!("{label} synthesized from the supplied mission.");
            if name.trim().is_empty() {
                name = label;
            }
            (employees, blurb)
        }
        _ => {
            resolved = "company".to_string();
            (company_roster(), catalogue("company").1)
        }
    };

    if description.trim().is_empty() {
        description = blurb;
    }

    let duties = default_duties(&employees);
    let objectives_spec = default_objectives(&resolved);

    build_blueprint(
        name,
        resolved,
        description,
        Charter {
            mission,
            vision,
            values,
            constraints: Vec::new(),
            autonomy_tier,
            budget_total_usd,
            budget_daily_usd,
            currency,
        },
        employees,
        duties,
        objectives_spec,
    )
}
