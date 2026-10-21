use phoenix_skill_evolution::{
    approve_candidate, promote_candidate, rollback_promotion, validate_skill_candidate,
    EvolutionRegistry, MetricScore, SkillConstraints,
};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use tempfile::TempDir;

const BASELINE: &str =
    "---\nname: demo\ndescription: a demo skill\n---\n\n# Demo\nFollow the requested procedure.\n";
const CANDIDATE: &str = "---\nname: demo\ndescription: a demo skill\n---\n\n# Demo\nFollow the requested procedure. Check it.\n";

fn setup() -> (TempDir, TempDir, std::path::PathBuf) {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("skills");
    fs::create_dir_all(root.join("demo")).unwrap();
    let file = root.join("demo").join("SKILL.md");
    fs::write(&file, BASELINE).unwrap();
    (tmp, TempDir::new().unwrap(), file)
}

#[test]
fn skill_constraints_reject_growth_and_metadata_changes() {
    let default = SkillConstraints {
        max_bytes: 10_000,
        max_growth_ratio: 0.20,
    };
    assert!(validate_skill_candidate("demo", BASELINE, CANDIDATE, &default).is_ok());
    let oversized = SkillConstraints {
        max_bytes: 4,
        max_growth_ratio: 1.0,
    };
    assert!(validate_skill_candidate("demo", BASELINE, CANDIDATE, &oversized).is_err());
    let changed = CANDIDATE.replace(
        "description: a demo skill",
        "description: a different skill",
    );
    assert!(validate_skill_candidate("demo", BASELINE, &changed, &default).is_err());
}

#[tokio::test]
async fn candidate_requires_approval_and_promotes_with_backup_and_rollback() {
    let (_tmp, db, file) = setup();
    let root = file.parent().unwrap().parent().unwrap();
    let registry = EvolutionRegistry::open(db.path().join("phoenix.db")).unwrap();
    let run = registry.create_run("demo", 1).await.unwrap();
    let baseline_hash = format!("{:x}", Sha256::digest(BASELINE.as_bytes()));
    let score = MetricScore {
        quality: 0.8,
        correctness: 0.8,
        procedure_following: 0.8,
        conciseness: 0.8,
        examples: 1,
        ..Default::default()
    };
    let candidate = registry
        .insert_candidate(
            &run,
            "demo",
            CANDIDATE,
            &baseline_hash,
            &score,
            "more specific verification",
        )
        .await
        .unwrap();
    let db_file = db.path().join("phoenix.db");
    let connection = rusqlite::Connection::open(db_file).unwrap();
    assert!(connection
        .execute(
            "UPDATE evolution_candidates SET content='changed' WHERE id=?1",
            [&candidate]
        )
        .is_err());
    assert!(connection
        .execute("DELETE FROM evolution_candidates WHERE id=?1", [&candidate])
        .is_err());
    registry
        .finish_run(
            &run,
            "candidate_ready",
            &serde_json::json!({"accepted":true,"best_candidate_id":candidate}),
        )
        .await
        .unwrap();
    assert!(promote_candidate(&registry, root, &candidate)
        .await
        .is_err());
    approve_candidate(&registry, &candidate).await.unwrap();
    promote_candidate(&registry, root, &candidate)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), CANDIDATE);
    assert!(root
        .join(".phoenix/evolution/backups")
        .join(&candidate)
        .join("demo.md")
        .exists());
    rollback_promotion(&registry, root, &candidate)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), BASELINE);
}

#[tokio::test]
async fn stale_candidates_cannot_replace_an_updated_skill() {
    let (_tmp, db, file) = setup();
    let root = file.parent().unwrap().parent().unwrap();
    let registry = EvolutionRegistry::open(db.path().join("phoenix.db")).unwrap();
    let run = registry.create_run("demo", 1).await.unwrap();
    let hash = format!("{:x}", Sha256::digest(BASELINE.as_bytes()));
    let score = MetricScore {
        quality: 0.9,
        ..Default::default()
    };
    let candidate = registry
        .insert_candidate(&run, "demo", CANDIDATE, &hash, &score, "")
        .await
        .unwrap();
    registry
        .finish_run(
            &run,
            "candidate_ready",
            &serde_json::json!({"accepted":true,"best_candidate_id":candidate}),
        )
        .await
        .unwrap();
    approve_candidate(&registry, &candidate).await.unwrap();
    fs::write(&file, "operator update\n").unwrap();
    assert!(promote_candidate(&registry, root, &candidate)
        .await
        .is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "operator update\n");
}

#[tokio::test]
async fn concurrent_jobs_share_the_configured_sqlite_limit() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("phoenix.db");
    let first = EvolutionRegistry::open(&db_path).unwrap();
    let second = EvolutionRegistry::open(&db_path).unwrap();
    first.create_run("one", 1).await.unwrap();
    assert!(second.create_run("two", 1).await.is_err());
}

#[test]
fn database_file_is_not_required_to_be_under_skill_root() {
    let (tmp, db, file) = setup();
    assert!(!db.path().starts_with(tmp.path()));
    assert!(Path::new(&file).starts_with(tmp.path()));
}
