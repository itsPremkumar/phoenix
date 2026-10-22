//! The whole method, end to end, with no model and no network.
//!
//! The demo adapter stands in for a benchmark: it runs a rollout, produces a deliverable, and
//! scores it. The scoring is *harness-dependent* on purpose -- a harness that carries the
//! `doc_review` skill produces a complete deliverable, and one that does not produces a
//! partial one. That is what lets the test check that the loop actually rewards a better
//! harness rather than merely running.
//!
//! The offline proposer stands in for the model: it writes a fixed tree and replies with
//! fixed notes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_harness::library::Library;
use phoenix_harness::proposer::{CallOptions, OfflineProposer, Proposer};
use phoenix_harness::report::Namespace;
use phoenix_harness::selection::assign_ids;
use phoenix_harness::spec::{BenchPrompts, BenchSpec, ChannelSpec, Score, Substrate};
use phoenix_harness::surface::phoenix_surface;
use phoenix_harness::tree::HarnessTree;
use phoenix_harness::{
    BenchmarkAdapter, HarnessError, HarnessRunSettings, HarnessService, Result, SurfaceSpec,
};

/// The base harness the demo benchmark starts from.
fn base_tree() -> HarnessTree {
    HarnessTree::from([(
        "systemprompt.md".to_string(),
        "You are Phoenix.".to_string(),
    )])
}

/// The tree a proposer produces: the same harness, plus one triggered skill.
fn improved_tree() -> HarnessTree {
    HarnessTree::from([
        (
            "systemprompt.md".to_string(),
            "You are Phoenix. When reviewing a document, load the `doc_review` skill.".to_string(),
        ),
        (
            "skills/doc_review/SKILL.md".to_string(),
            "---\nname: doc_review\ndescription: Review a document\n---\nReview the document \
             against the source, then report what is missing."
                .to_string(),
        ),
    ])
}

/// A substrate that does nothing: the demo adapter does the running itself.
struct DemoSubstrate;

#[async_trait]
impl Substrate for DemoSubstrate {
    fn name(&self) -> &str {
        "phoenix"
    }

    fn surface(&self) -> &SurfaceSpec {
        // The surface is a value, so it is built once and leaked to keep the trait object
        // `Sync`. It is immutable, so this is safe.
        static SURFACE: std::sync::OnceLock<SurfaceSpec> = std::sync::OnceLock::new();
        SURFACE.get_or_init(phoenix_surface)
    }

    async fn materialise(
        &self,
        _tree: &HarnessTree,
    ) -> Result<phoenix_harness::spec::Install> {
        Err(HarnessError::Substrate(
            "the demo substrate does not materialise".to_string(),
        ))
    }

    async fn execute(
        &self,
        _request: &phoenix_harness::spec::RunRequest,
        _install: &phoenix_harness::spec::Install,
    ) -> Result<phoenix_harness::spec::RunOutcome> {
        Err(HarnessError::Substrate(
            "the demo substrate does not execute".to_string(),
        ))
    }

    fn read_trajectory(&self, _run_dir: &Path, _obs_trunc: usize) -> Result<String> {
        Ok(String::new())
    }
}

/// The demo benchmark.
struct DemoAdapter {
    spec: BenchSpec,
    substrate: DemoSubstrate,
    base_dir: PathBuf,
    runs_root: PathBuf,
}

impl DemoAdapter {
    fn new(base_dir: PathBuf, runs_root: PathBuf) -> Self {
        let mut channels = BTreeMap::new();
        channels.insert(
            "proposer".to_string(),
            ChannelSpec::new("phoenix", "demo-model").unwrap(),
        );
        channels.insert(
            "selector".to_string(),
            ChannelSpec::new("phoenix", "demo-model").unwrap(),
        );
        let spec = BenchSpec {
            name: "demo".to_string(),
            runs_root: runs_root.clone(),
            install_mode: phoenix_harness::spec::InstallMode::PhoenixNative,
            prompts: BenchPrompts {
                work: "Review the document and report what is missing.".to_string(),
                domain_word: "legal".to_string(),
                deliverable_word: "review".to_string(),
                ..Default::default()
            },
            channels,
            domain_word: "legal".to_string(),
            leak_globs: vec!["answers/*.md".to_string()],
            allow_subagents: true,
            reserved_scripts: Vec::new(),
            proposer_deliverables: "contents".to_string(),
            state_deliverable: false,
            obs_trunc: 50_000,
        };
        Self {
            spec,
            substrate: DemoSubstrate,
            base_dir,
            runs_root,
        }
    }
}

#[async_trait]
impl BenchmarkAdapter for DemoAdapter {
    fn spec(&self) -> &BenchSpec {
        &self.spec
    }

    fn substrate(&self) -> &dyn Substrate {
        &self.substrate
    }

    fn tasks(&self, _split: &str) -> Vec<String> {
        vec!["legal/task-1".to_string(), "legal/task-2".to_string()]
    }

    fn domain_of(&self, task_id: &str) -> String {
        task_id.split('/').next().unwrap_or("legal").to_string()
    }

    fn task_prompt(&self, task_id: &str) -> String {
        format!("Review the document for {task_id} and report what is missing.")
    }

    fn task_files(&self, _task_id: &str) -> Option<PathBuf> {
        None
    }

    async fn execute(
        &self,
        task_id: &str,
        harness_dir: Option<&Path>,
        run_id: &str,
        _timeout: Option<u64>,
    ) -> Result<PathBuf> {
        let run_dir = self.runs_root.join(sanitize(run_id));
        std::fs::create_dir_all(&run_dir)?;

        // The deliverable depends on the harness: this is the whole point of the test.
        let has_skill = harness_dir
            .map(|dir| dir.join("skills").join("doc_review").join("SKILL.md").is_file())
            .unwrap_or(false);
        let body = if has_skill {
            "# Review\n\n## Coverage\nEvery requested section is present.\n\n## Findings\nNone.\n"
        } else {
            "# Review\n\n## Coverage\n\n"
        };
        std::fs::write(run_dir.join("deliverable.md"), body)?;
        std::fs::write(
            run_dir.join("trajectory.md"),
            format!(
                "[ACTION] fs_write(deliverable.md)\n[OBSERVATION] wrote {} for {task_id}\n",
                body.len()
            ),
        )?;
        Ok(run_dir)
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

    fn base_harness(&self) -> PathBuf {
        self.base_dir.clone()
    }

    fn score(&self, run_dir: &Path, _task_id: &str) -> Option<Score> {
        let body = std::fs::read_to_string(run_dir.join("deliverable.md")).ok()?;
        let complete = body.contains("## Findings");
        Some(Score {
            n_passed: Some(if complete { 2 } else { 1 }),
            n_criteria: Some(2),
            all_pass: complete,
            raw: serde_json::json!({ "complete": complete }),
        })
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

/// The offline proposer: it writes the improved tree and replies with the notes.
fn proposer(choice: &str) -> Arc<dyn Proposer> {
    let mut trees: BTreeMap<String, HarnessTree> = BTreeMap::new();
    for prefix in ["inv", "dom", "agg", "c"] {
        trees.insert(prefix.to_string(), improved_tree());
    }
    let mut replies: BTreeMap<String, String> = BTreeMap::new();
    replies.insert(
        "select.".to_string(),
        format!("<why>\nThe complete review names every requested section.\n</why>\n\n```choice\n{choice}\n```"),
    );
    replies.insert(
        "experience.".to_string(),
        "<edits>\ncomponent: skills/doc_review/SKILL.md\ncandidates: inv1, dom1\nchange: added a \
         reusable review skill\nobserved: the rollout produced a complete review\nverdict: helped\n\
         </edits>\n\n<experience>\ncue: when a review must cover every requested section\nlesson: ship a \
         skill for the review and name it in the always-on text\nevidence: the rollout produced a \
         complete review where the base produced a partial one\nconfidence: high: the contrast is \
         in every run\n</experience>"
            .to_string(),
    );
    Arc::new(OfflineProposer {
        trees,
        replies,
        default_reply: "<notes>\nkept -> skills/doc_review/SKILL.md -> the rollout covered every \
                        section\n</notes>"
            .to_string(),
    })
}

/// The anonymous id the chooser will see for a given label.
fn anon_for(labels: &[&str], label: &str, task_id: &str, k: usize, mode: &str) -> String {
    let owned: Vec<String> = labels.iter().map(|value| value.to_string()).collect();
    let map = assign_ids(&owned, task_id, k, mode);
    map.iter()
        .find(|(_, mapped)| mapped.as_str() == label)
        .map(|(anon, _)| anon.clone())
        .unwrap_or_default()
}

#[tokio::test]
async fn the_parallel_mode_improves_the_harness_and_closes_its_budget() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["agg1", "agg2"], "agg1", "legal/task-1", 2, "agg");
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["agg".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    );

    let result = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(result.status, "ok", "errors: {:?}", result.errors);

    // The budget identity closed: R = 4k = 8 rollouts, P = 3k = 6 sessions.
    let mode = result.modes.get("agg").unwrap();
    let ledger = mode.get("ledger").unwrap();
    assert_eq!(ledger.get("R").unwrap().as_u64(), Some(8));
    assert_eq!(ledger.get("P").unwrap().as_u64(), Some(6));

    // The selection committed to a composed final.
    let selection = result.selections.get("agg").unwrap();
    assert_eq!(selection.get("ok").unwrap().as_bool(), Some(true));
    let chosen = selection.get("chosen_label").unwrap().as_str().unwrap();
    assert!(chosen.starts_with("agg"), "chose {chosen:?}");

    // The adopted harness carries the skill, and the base does not.
    let chosen_dir = Namespace {
        benchmark: "demo".to_string(),
        substrate: "phoenix".to_string(),
        mode: "agg".to_string(),
        k: 2,
        seed: None,
        tag: String::new(),
    }
    .task_dir(&runs_root, "legal/task-1")
    .join("harnesses")
    .join(chosen);
    assert!(chosen_dir.join("skills").join("doc_review").join("SKILL.md").is_file());

    // The reflection produced a lesson, and the library stored it.
    let experience = selection.get("experience").unwrap();
    assert!(!experience.get("cue").unwrap().as_str().unwrap().is_empty());
    let mut library = Library::new(
        dir.path().join("library").join("agg"),
        "legal",
        phoenix_surface(),
    );
    assert_eq!(library.entries(), vec!["legal__task-1".to_string()]);
    let index = std::fs::read_to_string(library.index()).unwrap();
    assert!(index.contains("legal__task-1"));
    assert!(index.contains("cue:"));
}

#[tokio::test]
async fn the_sequential_mode_produces_k_checkpoints_and_a_selection() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["c1", "c2"], "c1", "legal/task-1", 2, "seq");
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["seq".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    );

    let result = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(result.status, "ok", "errors: {:?}", result.errors);

    let mode = result.modes.get("seq").unwrap();
    let ledger = mode.get("ledger").unwrap();
    assert_eq!(ledger.get("R").unwrap().as_u64(), Some(8));
    assert_eq!(ledger.get("P").unwrap().as_u64(), Some(6));
    let finals = mode.get("finals").unwrap().as_array().unwrap();
    assert_eq!(finals.len(), 2);
    assert_eq!(finals[0].as_str(), Some("c1"));

    let selection = result.selections.get("seq").unwrap();
    assert_eq!(selection.get("ok").unwrap().as_bool(), Some(true));
    let chosen = selection.get("chosen_label").unwrap().as_str().unwrap();
    assert!(chosen.starts_with('c'), "chose {chosen:?}");
}

#[tokio::test]
async fn a_second_task_reads_the_library_the_first_task_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["agg1", "agg2"], "agg1", "legal/task-1", 2, "agg");
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["agg".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    );

    service.run_task("legal/task-1").await.unwrap();
    let second = service.run_task("legal/task-2").await.unwrap();
    assert_eq!(second.status, "ok", "errors: {:?}", second.errors);

    // The library holds both tasks, and the second one's evidence tree carried the first
    // task's entry: that is the harnessing-level recursion.
    let mut library = Library::new(
        dir.path().join("library").join("agg"),
        "legal",
        phoenix_surface(),
    );
    assert_eq!(
        library.entries(),
        vec!["legal__task-1".to_string(), "legal__task-2".to_string()]
    );
}

#[tokio::test]
async fn a_base_rollout_is_scored_lower_than_an_adapted_one() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();
    let runs_root = dir.path().join("runs");
    let adapter = DemoAdapter::new(base_dir, runs_root.clone());

    let base_run = adapter
        .execute("legal/task-1", None, "demo/base1", None)
        .await
        .unwrap();
    let base_score = adapter.score(&base_run, "legal/task-1").unwrap();

    let adapted_dir = dir.path().join("adapted");
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &improved_tree(),
        &adapted_dir,
        true,
    )
    .unwrap();
    let adapted_run = adapter
        .execute("legal/task-1", Some(&adapted_dir), "demo/agg1", None)
        .await
        .unwrap();
    let adapted_score = adapter.score(&adapted_run, "legal/task-1").unwrap();

    assert_eq!(base_score.n_passed, Some(1));
    assert_eq!(adapted_score.n_passed, Some(2));
    assert!(adapted_score.frac().unwrap() > base_score.frac().unwrap());
}

#[tokio::test]
async fn a_completed_task_is_resumed_rather_than_run_again() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["agg1", "agg2"], "agg1", "legal/task-1", 2, "agg");
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["agg".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    );

    // The first run does the work.
    let first = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(first.status, "ok", "errors: {:?}", first.errors);

    // The second run finds the cached summary and does not repeat the work.
    let second = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(second.status, "skipped", "errors: {:?}", second.errors);
    assert_eq!(second.selections.get("agg").unwrap()["chosen_label"], "agg1");
    assert_eq!(second.modes.get("agg").unwrap()["ok"], true);

    // The library is restored from the cached selection, so the next task in this domain
    // still sees the first task's lesson.
    let mut library = Library::new(
        dir.path().join("library").join("agg"),
        "legal",
        phoenix_surface(),
    );
    assert_eq!(library.entries(), vec!["legal__task-1".to_string()]);
}

#[tokio::test]
async fn a_task_is_run_again_when_its_adopted_harness_changed() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["agg1", "agg2"], "agg1", "legal/task-1", 2, "agg");
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["agg".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    );

    let first = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(first.status, "ok");

    // The adopted harness is edited behind the run's back. The cached selection can no
    // longer be verified, so the task must run again rather than reuse it.
    let adopted = runs_root
        .join("demo-phoenix-agg2")
        .join("legal__task-1")
        .join("harnesses")
        .join("agg1")
        .join("systemprompt.md");
    std::fs::write(&adopted, "You are Phoenix. Something else.").unwrap();

    let second = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(second.status, "ok", "the task must run again: {:?}", second.errors);
}

#[tokio::test]
async fn a_run_is_recorded_in_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let base_dir = dir.path().join("base");
    std::fs::create_dir_all(&base_dir).unwrap();
    phoenix_harness::tree::write_tree(
        &phoenix_surface(),
        &base_tree(),
        &base_dir,
        true,
    )
    .unwrap();

    let runs_root = dir.path().join("runs");
    let adapter = Arc::new(DemoAdapter::new(base_dir, runs_root.clone()));
    let choice = anon_for(&["agg1", "agg2"], "agg1", "legal/task-1", 2, "agg");
    let store = Arc::new(
        phoenix_storage::Store::new(&dir.path().join("phoenix.db")).expect("a store"),
    );
    let service = HarnessService::new(
        adapter.clone(),
        proposer(&choice),
        HarnessRunSettings {
            k: 2,
            modes: vec!["agg".to_string()],
            runs_root: runs_root.clone(),
            library_root: dir.path().join("library"),
            ..Default::default()
        },
    )
    .with_store(store.clone());

    let result = service.run_task("legal/task-1").await.unwrap();
    assert_eq!(result.status, "ok", "errors: {:?}", result.errors);

    // The run is in the database, with its budget ledger.
    let runs = store.list_harness_runs(None, None, 50).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].task_id, "legal/task-1");
    assert_eq!(runs[0].domain, "legal");
    assert_eq!(runs[0].mode, "agg");
    assert_eq!(runs[0].k, 2);
    let ledger: serde_json::Value =
        serde_json::from_str(runs[0].ledger_json.as_deref().unwrap()).unwrap();
    assert_eq!(ledger["R"], 8);
    assert_eq!(ledger["P"], 6);

    // The selection is in the database, with its reason and its experience.
    let selections = store
        .list_harness_selections(&runs[0].id)
        .await
        .unwrap();
    assert_eq!(selections.len(), 1);
    assert_eq!(selections[0].chosen_label, "agg1");
    assert!(!selections[0].chosen_is_base);
    assert!(selections[0].why.contains("complete review"));
    let experience: serde_json::Value =
        serde_json::from_str(selections[0].experience_json.as_deref().unwrap()).unwrap();
    assert_eq!(
        experience["cue"],
        "when a review must cover every requested section"
    );

    // The lesson is in the database, with its evidence and the adopted tree.
    let lessons = store.list_harness_lessons("legal", "agg").await.unwrap();
    assert_eq!(lessons.len(), 1);
    assert_eq!(
        lessons[0].lesson,
        "ship a skill for the review and name it in the always-on text"
    );
    assert!(lessons[0].evidence.contains("complete review"));
    let tree: serde_json::Value =
        serde_json::from_str(lessons[0].harness_json.as_deref().unwrap()).unwrap();
    assert!(tree
        .get("skills/doc_review/SKILL.md")
        .is_some_and(|body| body.as_str().unwrap().contains("doc_review")));
}

#[tokio::test]
async fn an_offline_proposer_honours_the_harvest_path() {
    let dir = tempfile::tempdir().unwrap();
    let context = dir.path().join("context");
    std::fs::create_dir_all(&context).unwrap();
    let offline = OfflineProposer {
        trees: BTreeMap::from([("inv".to_string(), improved_tree())]),
        replies: BTreeMap::new(),
        default_reply: "<notes>ok</notes>".to_string(),
    };
    let reply = offline
        .call(
            "mission",
            Some(&context),
            "inv1.a1",
            CallOptions {
                harvest: Some("harness".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(reply.ok);
    let workspace = reply.workspace.expect("a harvested workspace");
    assert!(workspace
        .join("skills")
        .join("doc_review")
        .join("SKILL.md")
        .is_file());
}
