//! The bundled organization blueprints, ported from Alpha's
//! `alpha/company_os/blueprints.py`.
//!
//! A blueprint is a *proposal*: it is previewed before anything exists, and
//! applying one is what mints roles, units, duties and objectives and hires the
//! planned workforce. The bot template slugs here are the real Phoenix
//! specialist roles where one exists, so a hire lands on a profile with a
//! sensible role instead of a blank generic agent.

use phoenix_storage_surrealdb::company_os::{
    new_id, now_ts, Accountability, Charter, KeyResult, Objective, OrgUnit, Role,
};
use serde_json::{json, Value};

/// The bundled organization archetypes an operator can start from.
pub(crate) const ARCHETYPE_CATALOGUE: [(&str, &str, &str); 5] = [
    (
        "company",
        "Autonomous AI Company & Startup",
        "A full enterprise company: executive, product & engineering, security & SRE, and research & growth.",
    ),
    (
        "open_source",
        "Open Source Maintainer Collective",
        "Continuous repository maintenance, issue triage, PR review, SemVer releases, and documentation.",
    ),
    (
        "security_soc",
        "24/7 Security Operations Center & Red/Blue Swarm",
        "Continuous telemetry monitoring, CVE hunting, automated patch synthesis, and penetration testing.",
    ),
    (
        "research_lab",
        "Autonomous Scientific & Discovery Lab",
        "Literature crawling, hypothesis generation, simulation execution, and paper synthesis.",
    ),
    (
        "custom",
        "Dynamic Custom Collective",
        "A perpetual organization synthesized from any prompt — a game studio, data pipeline, newsroom, or trading desk.",
    ),
];

/// The archetype vocabulary, as Alpha's `detect_archetype_from_prompt` resolves it.
pub(crate) const KNOWN_ARCHETYPES: [&str; 5] = [
    "company",
    "open_source",
    "security_soc",
    "research_lab",
    "custom",
];

// --------------------------------------------------------------------------- #
// Handles
// --------------------------------------------------------------------------- #

/// Build a bot-handle-shaped slug from arbitrary text.
///
/// Handles become real bot profile names, so they satisfy the registry's own
/// expectations: lowercase, alphanumeric with dashes, no leading or trailing
/// separator, and a leading letter (a name made entirely of punctuation still
/// needs a stable handle rather than a crash, because this is derived from
/// operator input).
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

/// A department-shaped slug: `a-z 0-9 _ -`, at most 64 characters, which is
/// what the bot registry accepts.
pub(crate) fn slugify_department(raw: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for character in raw.trim().to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            pending_dash = false;
        } else if character == '_' {
            slug.push('_');
            pending_dash = false;
        } else if !slug.is_empty() && !pending_dash {
            slug.push('-');
            pending_dash = true;
        }
    }
    while slug.ends_with('-') || slug.ends_with('_') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("operations");
    }
    slug.chars().take(64).collect()
}

/// A display name derived from a handle: `product-manager` → `Product Manager`.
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

// --------------------------------------------------------------------------- #
// Planned employees
// --------------------------------------------------------------------------- #

/// A proposed hire, before any bot profile exists.
#[derive(Clone)]
pub(crate) struct Planned {
    /// Slug that becomes the real bot profile name.
    pub handle: String,
    pub display_name: String,
    pub role_title: String,
    pub unit_name: String,
    pub reports_to_handle: Option<String>,
    /// `executive` | `manager` | `employee` | `contractor`.
    pub employment_type: String,
    /// `L1_WORKER` … `L5_EXECUTIVE`.
    pub clearance: String,
    pub responsibilities: Vec<String>,
    /// The real bot template slug to hire against, when one exists.
    pub bot_template: Option<String>,
    /// Free-form **domain tags** used to match this role to work. Deliberately
    /// never sent to the registry's capability grant.
    pub domain_tags: Vec<String>,
    /// An optional authority grant from the real capability vocabulary. `None`
    /// means "let the registry default apply", the right answer for an ordinary
    /// hire.
    pub authority_grant: Option<Vec<String>>,
    pub decision_authority: Vec<String>,
    pub max_concurrent_assignments: u32,
    /// Filled in by `build_blueprint` once unit and role ids are minted.
    pub role_id: Option<String>,
    pub unit_id: Option<String>,
}

impl Planned {
    fn new(
        handle: &str,
        role: &str,
        unit: &str,
        template: Option<&str>,
        reports_to: Option<&str>,
        clearance: &str,
        employment_type: &str,
        max_assignments: u32,
        responsibilities: &[&str],
        capabilities: &[&str],
        authority: &[&str],
    ) -> Self {
        Self {
            handle: handle.to_string(),
            display_name: display_from_handle(handle),
            role_title: role.to_string(),
            unit_name: unit.to_string(),
            reports_to_handle: reports_to.map(str::to_string),
            employment_type: employment_type.to_string(),
            clearance: clearance.to_string(),
            responsibilities: responsibilities.iter().map(|s| s.to_string()).collect(),
            bot_template: template.map(str::to_string),
            domain_tags: capabilities.iter().map(|s| s.to_string()).collect(),
            authority_grant: None,
            decision_authority: authority.iter().map(|s| s.to_string()).collect(),
            max_concurrent_assignments: max_assignments,
            role_id: None,
            unit_id: None,
        }
    }

    /// The preview projection the onboarding wizard renders.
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

// --------------------------------------------------------------------------- #
// Bundled rosters
// --------------------------------------------------------------------------- #

/// Executive → Product & Engineering → Security & SRE → Research & Growth.
fn company_roster() -> Vec<Planned> {
    vec![
        Planned::new(
            "ceo",
            "Executive Director",
            "Executive",
            Some("ceo"),
            None,
            EXEC,
            "executive",
            4,
            &[
                "Company strategy",
                "Budget allocation",
                "Governance",
                "Hiring and restructuring",
            ],
            &["planning", "delegation", "governance"],
            &[
                "budget_approval",
                "department_synthesis",
                "strategic_pivot",
                "hire_terminate",
                "restructure",
                "emergency_halt",
            ],
        ),
        Planned::new(
            "cto",
            "Lead Architect",
            "Product & Engineering",
            Some("architect"),
            Some("ceo"),
            DIRECTOR,
            "employee",
            5,
            &[
                "System architecture",
                "Technical standards",
                "Code review sign-off",
                "Tech stack selection",
            ],
            &["planning", "code_review", "documentation"],
            &[
                "architecture_sign_off",
                "rfc_approval",
                "tech_stack_selection",
            ],
        ),
        Planned::new(
            "product-manager",
            "Product Manager",
            "Product & Engineering",
            Some("researcher"),
            Some("cto"),
            LEAD,
            "employee",
            3,
            &[
                "Requirements",
                "Prioritization",
                "Acceptance criteria",
                "Stakeholder synthesis",
            ],
            &["research", "planning", "documentation"],
            &["backlog_prioritization"],
        ),
        Planned::new(
            "backend-lead",
            "Senior Backend Engineer",
            "Product & Engineering",
            Some("coder"),
            Some("cto"),
            SPECIALIST,
            "employee",
            3,
            &["Backend services", "APIs", "Data layer"],
            &["coding", "testing"],
            &[],
        ),
        Planned::new(
            "frontend-lead",
            "Frontend Engineer",
            "Product & Engineering",
            Some("coder"),
            Some("cto"),
            SPECIALIST,
            "employee",
            3,
            &["Web workspace", "Interaction design", "Accessibility"],
            &["coding", "frontend"],
            &[],
        ),
        Planned::new(
            "qa-lead",
            "QA & Verification Lead",
            "Security & SRE",
            Some("tester"),
            Some("cto"),
            LEAD,
            "employee",
            3,
            &[
                "Test strategy",
                "Regression verification",
                "Definition-of-Done enforcement",
            ],
            &["testing", "code_review"],
            &["work_acceptance"],
        ),
        Planned::new(
            "security-lead",
            "Security Lead",
            "Security & SRE",
            Some("security"),
            Some("ceo"),
            DIRECTOR,
            "employee",
            3,
            &["Threat modeling", "Vulnerability triage", "Security review"],
            &["security", "code_review"],
            &["security_sign_off", "release_block"],
        ),
        Planned::new(
            "sre-lead",
            "Site Reliability Engineer",
            "Security & SRE",
            Some("sre"),
            Some("cto"),
            LEAD,
            "employee",
            3,
            &["Deployment", "Observability", "Incident response"],
            &["devops", "monitoring"],
            &[],
        ),
        Planned::new(
            "research-lead",
            "Research Lead",
            "Research & Growth",
            Some("researcher"),
            Some("ceo"),
            LEAD,
            "employee",
            3,
            &["Deep research", "Market intelligence", "Synthesis"],
            &["research", "documentation"],
            &[],
        ),
        Planned::new(
            "support-lead",
            "Customer Support Lead",
            "Research & Growth",
            Some("support"),
            Some("cto"),
            SPECIALIST,
            "employee",
            3,
            &["Inbound triage", "Customer questions", "Issue reproduction"],
            &["support", "documentation"],
            &[],
        ),
    ]
}

fn open_source_roster() -> Vec<Planned> {
    vec![
        Planned::new(
            "maintainer-lead",
            "Maintainer Lead",
            "Leadership",
            Some("ceo"),
            None,
            EXEC,
            "executive",
            3,
            &["Roadmap", "Release policy", "Escalation"],
            &["planning", "governance"],
            &["release_approval", "hire_terminate", "restructure"],
        ),
        Planned::new(
            "issue-triage",
            "Issue Triage Engineer",
            "Issue Triage",
            Some("support"),
            Some("maintainer-lead"),
            SPECIALIST,
            "employee",
            3,
            &["Issue ingestion", "Reproduction", "Labeling"],
            &["support", "testing"],
            &[],
        ),
        Planned::new(
            "core-maintainer",
            "Core Maintainer",
            "Core Development",
            Some("coder"),
            Some("maintainer-lead"),
            LEAD,
            "employee",
            3,
            &["Feature work", "Bug fixes", "Refactoring"],
            &["coding", "testing"],
            &["code_merge"],
        ),
        Planned::new(
            "pr-reviewer",
            "Code Reviewer",
            "Review & Security",
            Some("reviewer"),
            Some("maintainer-lead"),
            LEAD,
            "employee",
            3,
            &["PR review", "Static analysis", "Upstream CVE audit"],
            &["code_review", "security"],
            &["work_acceptance"],
        ),
        Planned::new(
            "security-scanner",
            "Security Scanner",
            "Review & Security",
            Some("security"),
            Some("pr-reviewer"),
            SPECIALIST,
            "employee",
            3,
            &["Dependency audit", "Secret scanning"],
            &["security"],
            &[],
        ),
        Planned::new(
            "release-manager",
            "Release Manager",
            "Release & Docs",
            Some("technical-writer"),
            Some("maintainer-lead"),
            LEAD,
            "employee",
            3,
            &["Semantic versioning", "Changelog synthesis", "Packaging"],
            &["documentation", "devops"],
            &["release_approval"],
        ),
        Planned::new(
            "doc-writer",
            "Technical Writer",
            "Release & Docs",
            Some("technical-writer"),
            Some("release-manager"),
            WORKER,
            "employee",
            3,
            &["Documentation", "Examples", "Migration guides"],
            &["documentation"],
            &[],
        ),
    ]
}

fn soc_roster() -> Vec<Planned> {
    vec![
        Planned::new(
            "soc-lead",
            "SOC Chief",
            "Command",
            Some("ceo"),
            None,
            EXEC,
            "executive",
            3,
            &["Detection policy", "Escalation policy", "Incident command"],
            &["security", "governance"],
            &["incident_command", "hire_terminate"],
        ),
        Planned::new(
            "telemetry-analyst",
            "Telemetry Analyst",
            "Blue Team",
            Some("security"),
            Some("soc-lead"),
            SPECIALIST,
            "employee",
            3,
            &[
                "Log analysis",
                "Anomaly detection",
                "Threat feed monitoring",
            ],
            &["security", "monitoring"],
            &[],
        ),
        Planned::new(
            "red-lead",
            "Red Team Lead",
            "Red Team",
            Some("security"),
            Some("soc-lead"),
            LEAD,
            "employee",
            3,
            &["Penetration testing", "Exploit surface mapping"],
            &["security"],
            &["penetration_authorization"],
        ),
        Planned::new(
            "cve-hunter",
            "Vulnerability Researcher",
            "Patch Engineering",
            Some("researcher"),
            Some("soc-lead"),
            LEAD,
            "employee",
            3,
            &["CVE triage", "Patch synthesis", "Regression testing"],
            &["security", "coding", "research"],
            &["patch_sign_off"],
        ),
        Planned::new(
            "sandbox-verifier",
            "Patch Verifier",
            "Patch Engineering",
            Some("tester"),
            Some("cve-hunter"),
            SPECIALIST,
            "employee",
            3,
            &["Isolated patch verification"],
            &["testing", "security"],
            &[],
        ),
        Planned::new(
            "compliance-officer",
            "Compliance Officer",
            "Command",
            Some("technical-writer"),
            Some("soc-lead"),
            SPECIALIST,
            "employee",
            3,
            &["SOC2 evidence", "Audit trails", "Policy documentation"],
            &["documentation", "compliance"],
            &[],
        ),
    ]
}

fn research_lab_roster() -> Vec<Planned> {
    vec![
        Planned::new(
            "chief-scientist",
            "Chief Scientist",
            "Leadership",
            Some("ceo"),
            None,
            EXEC,
            "executive",
            3,
            &[
                "Research direction",
                "Publication standards",
                "Funding narrative",
            ],
            &["research", "governance"],
            &["publication_approval", "hire_terminate"],
        ),
        Planned::new(
            "literature-crawler",
            "Literature Researcher",
            "Ingestion",
            Some("researcher"),
            Some("chief-scientist"),
            SPECIALIST,
            "employee",
            3,
            &["Preprint ingestion", "Citation mapping", "SOTA tracking"],
            &["research", "web_search"],
            &[],
        ),
        Planned::new(
            "hypothesis-engine",
            "Hypothesis Engineer",
            "Theory",
            Some("architect"),
            Some("chief-scientist"),
            LEAD,
            "employee",
            3,
            &["Hypothesis formulation", "Experiment design"],
            &["research", "planning"],
            &["experiment_approval"],
        ),
        Planned::new(
            "simulation-runner",
            "Simulation Engineer",
            "Experimentation",
            Some("coder"),
            Some("chief-scientist"),
            SPECIALIST,
            "employee",
            3,
            &["Simulation code", "Job execution", "Reproducibility"],
            &["coding", "testing"],
            &[],
        ),
        Planned::new(
            "paper-writer",
            "Paper Writer",
            "Publication",
            Some("technical-writer"),
            Some("chief-scientist"),
            LEAD,
            "employee",
            3,
            &[
                "Manuscript preparation",
                "Figures",
                "Supplementary material",
            ],
            &["documentation", "research"],
            &["manuscript_sign_off"],
        ),
        Planned::new(
            "peer-reviewer",
            "Internal Reviewer",
            "Publication",
            Some("reviewer"),
            Some("chief-scientist"),
            SPECIALIST,
            "employee",
            3,
            &["Blind internal review", "Validity checks"],
            &["code_review", "research"],
            &[],
        ),
    ]
}

/// (keywords, archetype label, default unit theme, template hint).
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

/// Synthesize a plausible org for any prompt. This is keyword-derived and makes
/// no claim of understanding the domain; the blueprint is a proposal, so being
/// roughly right is acceptable and pretending to be exactly right would not be.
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

    let employees = vec![
        Planned::new(
            &lead,
            &format!("{label} Lead"),
            &unit_theme,
            Some("ceo"),
            None,
            EXEC,
            "executive",
            3,
            &["Direction", "Prioritization", "Escalation"],
            &["planning", "governance"],
            &["hire_terminate", "restructure", "strategic_pivot"],
        ),
        Planned::new(
            &architect,
            "Solutions Architect",
            &unit_theme,
            Some("architect"),
            Some(&lead),
            LEAD,
            "employee",
            3,
            &["Design", "Interface contracts"],
            &["planning", "code_review"],
            &["architecture_sign_off"],
        ),
        Planned::new(
            &builder,
            "Implementation Engineer",
            &unit_theme,
            Some(&template_hint),
            Some(&architect),
            SPECIALIST,
            "employee",
            3,
            &["Implementation", "Iteration"],
            &["coding", "testing"],
            &[],
        ),
        Planned::new(
            &quality,
            "Quality Lead",
            "Quality & Risk",
            Some("tester"),
            Some(&lead),
            LEAD,
            "employee",
            3,
            &["Verification", "Acceptance"],
            &["testing", "code_review"],
            &["work_acceptance"],
        ),
        Planned::new(
            &ops,
            "Operations Lead",
            "Operations",
            Some("sre"),
            Some(&lead),
            SPECIALIST,
            "employee",
            3,
            &["Scheduling", "Monitoring", "Incident response"],
            &["devops", "monitoring"],
            &[],
        ),
    ];
    (label, unit_theme, employees)
}

// --------------------------------------------------------------------------- #
// Archetype detection
// --------------------------------------------------------------------------- #

/// Detect the most appropriate archetype from prompt keywords — the same
/// vocabulary as Alpha's `detect_archetype_from_prompt`, so there is exactly one
/// definition of the keyword sets.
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

// --------------------------------------------------------------------------- #
// Blueprint assembly
// --------------------------------------------------------------------------- #

/// A complete proposed organization, ready to preview and then apply.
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
    /// The preview projection: what the operator sees before anything exists.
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

/// Mint one role per distinct job title, sharing a role across holders: several
/// people genuinely share a job, so a role is a job, not a person. This is what
/// makes "who is accountable for this?" answerable — the role carries the
/// authority, the employment carries the holder.
fn make_roles(employees: &mut [Planned]) -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    for employee in employees.iter_mut() {
        let key = employee.role_title.trim().to_lowercase();
        let mut matched = None;
        for (index, role) in roles.iter_mut().enumerate() {
            if role.title.trim().to_lowercase() == key {
                // Merge so a role shared by two holders keeps both scopes.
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

/// One org unit per distinct unit name, with its lead resolved from the plan:
/// the first planner listed for a unit is its lead.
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

/// Build failover chains from `(duty, primary handle, backup handle)`.
///
/// The escalation contact is the top of the reporting chain, so a duty can
/// never end with nobody responsible even if both named holders fail. When the
/// duty's primary *is* the executive there is nobody above them, so the chain
/// falls to any other employee — a duty held only by the CEO with no backup is
/// a single point of failure, not a valid roster.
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

/// Seed failover chains from each unit lead and their most senior report.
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

/// Seed objectives whose key results are declared targets, not measurements.
///
/// `baseline` and `target` are operator intent. The resulting key results
/// report `current=None` until the loop measures something, so a brand-new
/// company never opens with invented progress.
fn default_objectives(archetype: &str) -> Vec<(String, Vec<(String, Option<f64>, Option<f64>)>)> {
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

/// Assemble a complete proposed org chart.
///
/// Key results start with `current = None` and `current_basis = unmeasured`:
/// baselines and targets are operator-declared, and a declared target is not a
/// measurement.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_blueprint(
    name: String,
    mission: String,
    archetype: String,
    description: String,
    vision: String,
    values: Vec<String>,
    autonomy_tier: String,
    budget_total_usd: Option<f64>,
    budget_daily_usd: Option<f64>,
    currency: String,
    mut employees: Vec<Planned>,
    accountabilities: Vec<(String, String, Option<String>)>,
    objectives: Vec<(String, Vec<(String, Option<f64>, Option<f64>)>)>,
) -> Blueprint {
    let roles = make_roles(&mut employees);
    let units = make_units(&mut employees, &[]);

    // An objective is owned by a unit that contains a non-employee (a manager or
    // an executive); failing that, by the first unit.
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

    // The failover chains need the finished roster (the escalation contact is
    // the top of the reporting chain), so they are wired before the roster moves
    // into the blueprint.
    let accountabilities = wire_accountabilities(&employees, accountabilities);

    Blueprint {
        name,
        archetype,
        description,
        charter: Charter {
            mission,
            vision,
            values,
            constraints: Vec::new(),
            autonomy_tier,
            budget_total_usd,
            budget_daily_usd,
            currency,
        },
        roles,
        units,
        employees,
        accountabilities,
        objectives: built_objectives,
    }
}

/// Build the bundled blueprint for an archetype, auto-detecting when the
/// archetype is absent or unknown.
#[allow(clippy::too_many_arguments)]
pub(crate) fn blueprint_for(
    name: String,
    mission: String,
    archetype: Option<&str>,
    description: String,
    vision: String,
    values: Vec<String>,
    autonomy_tier: String,
    budget_total_usd: Option<f64>,
    budget_daily_usd: Option<f64>,
    currency: String,
) -> Blueprint {
    let requested = archetype.unwrap_or_default().trim().to_lowercase();
    let mut resolved = if KNOWN_ARCHETYPES.contains(&requested.as_str()) {
        requested
    } else {
        detect_archetype(&mission).to_string()
    };

    let catalogue = |key: &str| -> (String, String, String) {
        ARCHETYPE_CATALOGUE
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
        mission,
        resolved,
        description,
        vision,
        values,
        autonomy_tier,
        budget_total_usd,
        budget_daily_usd,
        currency,
        employees,
        duties,
        objectives_spec,
    )
}
