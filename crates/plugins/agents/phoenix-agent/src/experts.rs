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
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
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

/// Lifecycle-managed expert catalog shared by API and agent integrations.
///
/// The selected host repository owns durable state. A shared mutation lock also serializes
/// catalog updates made through clones of this service inside one process.
#[derive(Clone)]
pub struct ExpertPanelService {
    repository: Arc<dyn phoenix_storage_surrealdb::ExpertRepository>,
    mutation_lock: Arc<tokio::sync::Mutex<()>>,
}

impl ExpertPanelService {
    pub fn new(repository: Arc<dyn phoenix_storage_surrealdb::ExpertRepository>) -> Self {
        Self {
            repository,
            mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// Seed the legacy defaults once when the durable catalog is empty. Existing operator
    /// edits are never overwritten on startup.
    pub async fn initialize(&self, defaults: ExpertPanel) -> phoenix_core::Result<()> {
        let _guard = self.mutation_lock.lock().await;
        let rows = defaults
            .experts
            .iter()
            .enumerate()
            .map(|(ordinal, expert)| Self::to_row(expert, ordinal as u32))
            .collect::<Vec<_>>();
        self.repository.initialize_experts(&rows).await
    }

    pub async fn snapshot(&self) -> phoenix_core::Result<ExpertPanel> {
        let rows = self.repository.list_experts().await?;
        let mut panel = ExpertPanel::new();
        for row in rows {
            panel
                .add(Expert {
                    id: row.id,
                    name: row.name,
                    domain: row.domain,
                    strengths: row.strengths,
                    priority: row.priority,
                    enabled: row.enabled,
                })
                .map_err(phoenix_core::PhoenixError::Invalid)?;
        }
        Ok(panel)
    }

    pub async fn add(&self, expert: Expert) -> phoenix_core::Result<ExpertPanel> {
        let _guard = self.mutation_lock.lock().await;
        let rows = self.repository.list_experts().await?;
        let mut candidate = self.snapshot().await?;
        let existing_ordinal = rows
            .iter()
            .find(|held| held.id == expert.id)
            .map(|held| held.ordinal);
        candidate
            .add(expert.clone())
            .map_err(phoenix_core::PhoenixError::Invalid)?;
        let ordinal = existing_ordinal.unwrap_or_else(|| {
            rows.iter()
                .map(|row| row.ordinal)
                .max()
                .unwrap_or(0)
                .saturating_add(1)
        });
        self.repository
            .upsert_expert(&Self::to_row(&expert, ordinal))
            .await?;
        self.snapshot().await
    }

    pub async fn remove(&self, id: &str) -> phoenix_core::Result<Option<ExpertPanel>> {
        let _guard = self.mutation_lock.lock().await;
        if self.repository.remove_expert(id).await? {
            self.snapshot().await.map(Some)
        } else {
            Ok(None)
        }
    }

    pub async fn route(&self, task: &str) -> phoenix_core::Result<Vec<Routing>> {
        Ok(self.snapshot().await?.route(task))
    }

    fn to_row(expert: &Expert, ordinal: u32) -> phoenix_storage_surrealdb::ExpertCatalogRow {
        phoenix_storage_surrealdb::ExpertCatalogRow {
            id: expert.id.clone(),
            name: expert.name.clone(),
            domain: expert.domain.clone(),
            strengths: expert.strengths.clone(),
            priority: expert.priority,
            enabled: expert.enabled,
            ordinal,
        }
    }
}

/// Lifecycle adapter for the durable expert catalog and its one-time defaults.
pub struct ExpertPanelPlugin {
    manifest: PluginManifest,
    service: Arc<ExpertPanelService>,
    defaults: ExpertPanel,
}

impl ExpertPanelPlugin {
    pub const ID: &'static str = "phoenix.experts.panel";
    pub const SERVICE: &'static str = "phoenix.experts.panel";

    pub fn new(service: Arc<ExpertPanelService>, defaults: ExpertPanel) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("experts", "routing_catalog"));
        manifest.capabilities.push("experts.routing_catalog".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            service,
            defaults,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for ExpertPanelPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        self.service
            .initialize(self.defaults.clone())
            .await
            .map_err(|error| error.to_string())?;
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())
    }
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

    #[tokio::test]
    async fn the_managed_catalog_shares_mutations_across_service_clones() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("experts.db")).unwrap(),
        );
        let service = ExpertPanelService::new(store);
        service.initialize(default_panel()).await.unwrap();
        let clone = service.clone();
        clone
            .add(Expert::new(
                "surreal",
                "SurrealDB Specialist",
                "surrealdb",
                vec!["database".into()],
            ))
            .await
            .unwrap();
        let panel = service.snapshot().await.unwrap();
        assert!(panel.expert("surreal").is_some());
        assert!(service
            .route("review the surrealdb database schema")
            .await
            .unwrap()
            .iter()
            .any(|route| route.expert_id == "surreal"));
        assert!(service.remove("surreal").await.unwrap().is_some());
        assert!(clone.snapshot().await.unwrap().expert("surreal").is_none());
    }

    #[tokio::test]
    async fn initializing_an_existing_catalog_never_overwrites_operator_edits() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("expert-restart.db");
        let store = Arc::new(phoenix_storage_surrealdb::Store::new(&database).unwrap());
        let first_process = ExpertPanelService::new(store.clone());
        first_process.initialize(default_panel()).await.unwrap();
        first_process
            .add(Expert::new(
                "custom",
                "Custom Expert",
                "custom",
                vec!["specialty".into()],
            ))
            .await
            .unwrap();

        let next_process = ExpertPanelService::new(store);
        next_process.initialize(default_panel()).await.unwrap();
        let restored = next_process.snapshot().await.unwrap();
        assert!(restored.expert("custom").is_some());
        assert_eq!(restored.expert("security").unwrap().priority, 100);
    }

    #[tokio::test]
    async fn an_operator_can_remove_every_expert_without_startup_reseeding_them() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("empty.db")).unwrap(),
        );
        let service = ExpertPanelService::new(store.clone());
        service.initialize(default_panel()).await.unwrap();
        for expert in service.snapshot().await.unwrap().experts {
            service.remove(&expert.id).await.unwrap();
        }

        let restarted = ExpertPanelService::new(store);
        restarted.initialize(default_panel()).await.unwrap();
        assert!(restarted.snapshot().await.unwrap().experts.is_empty());
    }
}
