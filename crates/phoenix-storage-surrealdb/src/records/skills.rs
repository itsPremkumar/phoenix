//! Installed skill tiers, proposals, revisions, usage, and graph record types.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkillTier {
    Observed,
    Candidate,
    Loadable,
    Graduated,
    Quarantined,
}

impl SkillTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillTier::Observed => "observed",
            SkillTier::Candidate => "candidate",
            SkillTier::Loadable => "loadable",
            SkillTier::Graduated => "graduated",
            SkillTier::Quarantined => "quarantined",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "observed" => Some(SkillTier::Observed),
            "candidate" => Some(SkillTier::Candidate),
            "loadable" => Some(SkillTier::Loadable),
            "graduated" => Some(SkillTier::Graduated),
            "quarantined" => Some(SkillTier::Quarantined),
            _ => None,
        }
    }
    pub const ALL: &'static [SkillTier] = &[
        SkillTier::Observed,
        SkillTier::Candidate,
        SkillTier::Loadable,
        SkillTier::Graduated,
        SkillTier::Quarantined,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTierRow {
    pub skill_name: String,
    pub tier: String,
    pub reason: Option<String>,
    pub promoted_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillProposalRow {
    pub id: String,
    pub skill_name: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub rationale: String,
    pub evidence: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
    pub reviewed_by: Option<String>,
    pub review_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillUsageRow {
    pub skill_name: String,
    pub count: i64,
    pub last_used_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRevisionRow {
    pub id: String,
    pub skill_name: String,
    pub version: i64,
    pub body: String,
    pub checksum: Option<String>,
    pub source: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillGraphRow {
    pub from_skill: String,
    pub to_skill: String,
    pub relation: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillCuratorRow {
    pub id: String,
    pub action: String,
    pub skill_name: Option<String>,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub path: Option<String>,
    pub description: Option<String>,
    pub manifest: String,
    pub enabled: bool,
    pub installed_at: String,
    pub checksum: Option<String>,
}
