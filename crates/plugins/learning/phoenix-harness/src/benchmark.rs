use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::rubric_judge::TaskJudge;
use crate::spec::{
    BenchPrompts, BenchSpec, ChannelSpec, Install, RunExecution, RunOutcome, RunRequest, Score,
    Substrate,
};
use crate::surface::phoenix_surface;
use crate::tree::{self, HarnessTree, SurfaceSpec};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTask {
    pub id: String,
    pub domain: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileTaskSet {
    pub tasks: Vec<FileTask>,
}

impl FileTaskSet {
    pub fn load(path: &Path) -> Result<Self> {
        let body = std::fs::read_to_string(path).map_err(|error| {
            HarnessError::Config(format!(
                "could not read the task file {}: {error}",
                path.display()
            ))
        })?;
        if let Ok(set) = serde_json::from_str::<FileTaskSet>(&body) {
            return Ok(set);
        }
        let tasks: Vec<FileTask> = serde_json::from_str(&body).map_err(|error| {
            HarnessError::Config(format!(
                "the task file {} is neither a task list nor a task set: {error}",
                path.display()
            ))
        })?;
        Ok(Self { tasks })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FragmentRubric {
    #[serde(default)]
    pub required: BTreeMap<String, Vec<String>>,
}

impl FragmentRubric {
    pub fn load(path: &Path) -> Result<Self> {
        let body = std::fs::read_to_string(path).map_err(|error| {
            HarnessError::Config(format!(
                "could not read the rubric {}: {error}",
                path.display()
            ))
        })?;
        Ok(serde_json::from_str(&body)?)
    }

    pub fn score(&self, task_id: &str, deliverable: &str) -> Option<Score> {
        let fragments = self.required.get(task_id)?;
        if fragments.is_empty() {
            return None;
        }
        let passed = fragments
            .iter()
            .filter(|fragment| deliverable.contains(fragment.as_str()))
            .count() as u64;
        let total = fragments.len() as u64;
        Some(Score {
            n_passed: Some(passed),
            n_criteria: Some(total),
            all_pass: passed == total,
            raw: serde_json::json!({ "missing": fragments.iter().filter(|fragment| !deliverable.contains(fragment.as_str())).collect::<Vec<_>>() }),
        })
    }
}

pub struct FileTaskAdapter {
    spec: BenchSpec,
    substrate: Arc<dyn Substrate>,
    tasks: FileTaskSet,
    base_dir: PathBuf,
    rubric: Option<FragmentRubric>,
    judge: Option<Arc<dyn TaskJudge>>,
    rollout_timeout: u64,
}

impl FileTaskAdapter {
    pub fn new(
        name: &str,
        tasks: FileTaskSet,
        base_dir: PathBuf,
        substrate: Arc<dyn Substrate>,
        prompts: BenchPrompts,
        rubric: Option<FragmentRubric>,
    ) -> Result<Self> {
        let mut channels = BTreeMap::new();
        channels.insert(
            "proposer".to_string(),
            ChannelSpec::new(substrate.name(), "")?,
        );
        channels.insert(
            "selector".to_string(),
            ChannelSpec::new(substrate.name(), "")?,
        );
        let domain_word = prompts.domain_word.clone();
        let spec = BenchSpec {
            name: name.to_string(),
            runs_root: PathBuf::from("runs/harness"),
            install_mode: crate::spec::InstallMode::PhoenixNative,
            prompts,
            channels,
            domain_word,
            leak_globs: vec!["answers/*.md".to_string(), "grader/**".to_string()],
            allow_subagents: true,
            reserved_scripts: Vec::new(),
            proposer_deliverables: "contents".to_string(),
            state_deliverable: false,
            obs_trunc: 50_000,
        };
        spec.validate()?;
        Ok(Self {
            spec,
            substrate,
            tasks,
            base_dir,
            rubric,
            judge: None,
            rollout_timeout: 3_600,
        })
    }

    pub fn with_judge(mut self, judge: Arc<dyn TaskJudge>) -> Self {
        self.judge = Some(judge);
        self
    }

    pub fn with_rollout_timeout(mut self, seconds: u64) -> Self {
        self.rollout_timeout = seconds.max(1);
        self
    }

    pub fn surface(&self) -> SurfaceSpec {
        phoenix_surface()
    }

    pub fn tasks(&self) -> &FileTaskSet {
        &self.tasks
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    fn task(&self, task_id: &str) -> Option<&FileTask> {
        self.tasks.tasks.iter().find(|task| task.id == task_id)
    }
}

#[async_trait]
impl crate::spec::BenchmarkAdapter for FileTaskAdapter {
    fn spec(&self) -> &BenchSpec {
        &self.spec
    }

    fn substrate(&self) -> &dyn Substrate {
        self.substrate.as_ref()
    }

    fn tasks(&self, _split: &str) -> Vec<String> {
        self.tasks
            .tasks
            .iter()
            .map(|task| task.id.clone())
            .collect()
    }

    fn domain_of(&self, task_id: &str) -> String {
        self.task(task_id)
            .map(|task| task.domain.clone())
            .unwrap_or_else(|| "default".to_string())
    }

    fn task_prompt(&self, task_id: &str) -> String {
        self.task(task_id)
            .map(|task| task.prompt.clone())
            .unwrap_or_default()
    }

    fn task_files(&self, task_id: &str) -> Option<PathBuf> {
        self.task(task_id).and_then(|task| task.source.clone())
    }

    async fn execute(
        &self,
        task_id: &str,
        harness_dir: Option<&Path>,
        run_id: &str,
        timeout: Option<u64>,
    ) -> Result<RunExecution> {
        let task = self.task(task_id).ok_or_else(|| {
            HarnessError::Adapter(format!("there is no task {task_id:?} in this benchmark"))
        })?;
        let tree: HarnessTree = match harness_dir {
            Some(dir) => tree::read_tree(self.substrate.surface(), dir, None),
            None => tree::read_tree(self.substrate.surface(), &self.base_dir, None),
        };
        let fingerprint =
            crate::report::harness_fingerprint(harness_dir.unwrap_or(self.base_dir.as_path()));
        let run_dir = self.substrate.run_root(&run_id);

        if crate::runmark::is_complete(&run_dir, harness_dir) {
            // A cached rollout was not re-priced on this run; do not present
            // its missing cost as a measured zero (AL-06).
            return Ok(RunExecution {
                run_dir,
                cost_usd: 0.0,
                cost_unknown: true,
                wall_s: 0.0,
            });
        }

        let install: Install = self.substrate.materialise(&tree).await?;
        let request = RunRequest {
            task_ref: task.prompt.clone(),
            run_id: run_id.to_string(),
            timeout: timeout.unwrap_or(self.rollout_timeout),
        };
        let started = std::time::Instant::now();
        let outcome: RunOutcome = match tokio::time::timeout(
            std::time::Duration::from_secs(request.timeout),
            self.substrate.execute(&request, &install),
        )
        .await
        {
            Ok(result) => result?,
            Err(_) => {
                return Err(HarnessError::Adapter(format!(
                    "the rollout {} exceeded its wall-clock budget of {}s and was stopped",
                    run_id, request.timeout
                )));
            }
        };
        let wall_s = started.elapsed().as_secs_f64();
        crate::runmark::mark_complete(
            &outcome.run_dir,
            run_id,
            harness_dir,
            Some(serde_json::json!({ "harness_sha256": fingerprint })),
        )?;
        Ok(RunExecution {
            run_dir: outcome.run_dir,
            cost_usd: outcome.cost_usd,
            cost_unknown: outcome.cost_unknown,
            wall_s,
        })
    }

    fn delivered(&self, run_dir: &Path) -> bool {
        std::fs::read_to_string(run_dir.join("deliverable.md"))
            .map(|body| !body.trim().is_empty())
            .unwrap_or(false)
    }

    fn trajectory(&self, run_dir: &Path, _obs_trunc: usize) -> String {
        std::fs::read_to_string(run_dir.join("trajectory.md")).unwrap_or_default()
    }

    fn deliverable_text(&self, run_dir: &Path) -> String {
        std::fs::read_to_string(run_dir.join("deliverable.md")).unwrap_or_default()
    }

    fn deliverable_files(&self, run_dir: &Path) -> BTreeMap<String, String> {
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        let deliverable = self.deliverable_text(run_dir);
        if !deliverable.trim().is_empty() {
            files.insert("deliverable.md".to_string(), deliverable);
        }
        if let Ok(listing) = std::fs::read_to_string(run_dir.join("files.json")) {
            if let Ok(paths) = serde_json::from_str::<Vec<String>>(&listing) {
                for path in paths {
                    let Ok(body) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    let name = Path::new(&path)
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "file".to_string());
                    files.entry(name).or_insert(body);
                }
            }
        }
        files
    }

    fn deliverable_listing(&self, run_dir: &Path) -> Vec<String> {
        self.deliverable_files(run_dir).keys().cloned().collect()
    }

    fn deliverable_assets(&self, run_dir: &Path) -> Vec<PathBuf> {
        let mut assets: Vec<PathBuf> = Vec::new();
        if let Ok(listing) = std::fs::read_to_string(run_dir.join("files.json")) {
            if let Ok(paths) = serde_json::from_str::<Vec<String>>(&listing) {
                for path in paths {
                    let candidate = PathBuf::from(&path);
                    if candidate.is_file() {
                        assets.push(candidate);
                    }
                }
            }
        }
        assets
    }

    fn base_harness(&self) -> PathBuf {
        self.base_dir.clone()
    }

    fn score(&self, run_dir: &Path, task_id: &str) -> Option<Score> {
        let deliverable = self.deliverable_text(run_dir);
        if let Some(rubric) = &self.rubric {
            return rubric.score(task_id, &deliverable);
        }
        let judge = self.judge.as_ref()?;
        let task = self.task(task_id)?;
        if task.criteria.is_empty() {
            return None;
        }
        let judge = judge.clone();
        let prompt = task.prompt.clone();
        let criteria = task.criteria.clone();
        wait_for(async move { judge.score(&prompt, &criteria, &deliverable).await })
    }

    fn artifacts_intact(&self, run_dir: &Path) -> bool {
        let deliverable = run_dir.join("deliverable.md");
        let trajectory = run_dir.join("trajectory.md");
        deliverable.is_file() && trajectory.is_file()
    }

    fn preflight(&self) -> Result<()> {
        if !self.base_dir.is_dir() {
            return Err(HarnessError::Adapter(format!(
                "the base harness directory {} does not exist",
                self.base_dir.display()
            )));
        }
        if self.tasks.tasks.is_empty() {
            return Err(HarnessError::Adapter(
                "the task file holds no tasks".to_string(),
            ));
        }
        Ok(())
    }
}

fn wait_for<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
        Err(_) => {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a judge runtime");
            runtime.block_on(future)
        }
    }
}

pub struct DemoSubstrate {
    pub workspace: PathBuf,
    pub marker_skill: String,
    /// AL-06: `None` until a cost is explicitly supplied.
    pub cost_usd: Option<f64>,
}

impl DemoSubstrate {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self {
            workspace: workspace.into(),
            marker_skill: "doc_review".to_string(),
            cost_usd: None,
        }
    }

    pub fn with_cost(mut self, cost_usd: f64) -> Self {
        self.cost_usd = Some(cost_usd);
        self
    }
}

#[async_trait]
impl Substrate for DemoSubstrate {
    fn name(&self) -> &str {
        "demo"
    }

    fn surface(&self) -> &SurfaceSpec {
        static SURFACE: std::sync::OnceLock<SurfaceSpec> = std::sync::OnceLock::new();
        SURFACE.get_or_init(crate::surface::phoenix_surface)
    }

    async fn materialise(&self, tree: &HarnessTree) -> Result<Install> {
        let staging = self.workspace.join("staging").join("install");
        std::fs::create_dir_all(&staging)?;
        crate::tree::write_tree(self.surface(), tree, &staging, true)?;
        let mut skills = BTreeMap::new();
        for name in crate::tree::skill_names(self.surface(), tree) {
            if let Some(body) = tree.get(&format!("{}/{name}/SKILL.md", self.surface().skill_dir)) {
                skills.insert(name, body.clone());
            }
        }
        Ok(Install {
            fingerprint: crate::report::harness_fingerprint(&staging),
            staging_dir: staging,
            system_prompt: crate::tree::always_on_text(self.surface(), tree),
            skills,
            subagents: BTreeMap::new(),
            hooks: Vec::new(),
            extras: BTreeMap::new(),
        })
    }

    fn run_root(&self, run_id: &str) -> PathBuf {
        self.workspace.join("runs").join(sanitize(run_id))
    }

    async fn execute(&self, request: &RunRequest, _install: &Install) -> Result<RunOutcome> {
        let run_dir = self.run_root(&request.run_id);
        std::fs::create_dir_all(&run_dir)?;
        let complete = self
            .workspace
            .join("staging")
            .join("install")
            .join("skills")
            .join(&self.marker_skill)
            .join("SKILL.md")
            .is_file();
        let deliverable = if complete {
            format!(
                "# Review\n\n## Coverage\nEvery requested section is present.\n\n## Findings\nNone.\n\n\
                 (simulated rollout for {})\n",
                request.task_ref
            )
        } else {
            format!(
                "# Review\n\n## Coverage\n\n(simulated rollout for {})\n",
                request.task_ref
            )
        };
        std::fs::write(run_dir.join("deliverable.md"), &deliverable)?;
        let trajectory = format!(
            "[ACTION] fs_write(deliverable.md)\n[OBSERVATION] wrote {} chars for {}\n[ASSISTANT] \
             the review is written\n",
            deliverable.len(),
            request.task_ref
        );
        std::fs::write(run_dir.join("trajectory.md"), &trajectory)?;
        Ok(RunOutcome {
            run_dir,
            deliverable,
            trajectory,
            files: Vec::new(),
            cost_usd: self.cost_usd.unwrap_or(0.0),
            cost_unknown: self.cost_usd.is_none(),
            wall_s: 0.0,
        })
    }

    fn read_trajectory(&self, run_dir: &Path, _obs_trunc: usize) -> Result<String> {
        Ok(std::fs::read_to_string(run_dir.join("trajectory.md")).unwrap_or_default())
    }
}

fn sanitize(label: &str) -> String {
    label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_task_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tasks.json");
        let set = FileTaskSet {
            tasks: vec![FileTask {
                id: "legal/task-1".to_string(),
                domain: "legal".to_string(),
                prompt: "Review the contract.".to_string(),
                source: None,
                criteria: Vec::new(),
            }],
        };
        set.save(&path).unwrap();
        let loaded = FileTaskSet::load(&path).unwrap();
        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].domain, "legal");
    }

    #[test]
    fn a_bare_task_list_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tasks.json");
        std::fs::write(
            &path,
            r#"[{"id":"a/1","domain":"a","prompt":"do the thing"}]"#,
        )
        .unwrap();
        let loaded = FileTaskSet::load(&path).unwrap();
        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].id, "a/1");
    }

    #[test]
    fn the_rubric_scores_a_deliverable() {
        let rubric = FragmentRubric {
            required: BTreeMap::from([(
                "a/1".to_string(),
                vec!["Coverage".to_string(), "Findings".to_string()],
            )]),
        };
        let score = rubric
            .score("a/1", "# Review\n\n## Coverage\n\n## Findings\n")
            .unwrap();
        assert_eq!(score.n_passed, Some(2));
        assert_eq!(score.n_criteria, Some(2));
        assert!(score.all_pass);
        let partial = rubric.score("a/1", "# Review\n\n## Coverage\n").unwrap();
        assert_eq!(partial.n_passed, Some(1));
        assert!(!partial.all_pass);
        assert!(rubric.score("a/2", "x").is_none());
    }
}
