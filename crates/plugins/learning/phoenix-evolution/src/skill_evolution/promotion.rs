use std::path::Path;

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::skill_evolution::registry::{PromotionEvidence, RegistryError};
use crate::skill_evolution::{
    resolve_skill_file, validate_skill_candidate, CandidateRecord, EvolutionRegistry,
};

#[derive(Debug, Error)]
pub enum PromotionError {
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Safety(#[from] crate::skill_evolution::safety::SkillValidationError),
    #[error("current skill changed since this candidate was evaluated; run a new evolution job")]
    Stale,
    #[error("candidate did not meet the configured evaluation improvement threshold")]
    NotImproved,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "registry update failed after the skill file was replaced: {mark}; \
         restoring the previous content also failed: {restore}"
    )]
    RestoreFailed { mark: String, restore: String },
}

/// Keeps the error contract of the promotion entry points: a candidate that
/// changed after evaluation is stale, and one the run did not accept did not
/// improve. Every other registry refusal stays typed.
fn promotion_error(error: RegistryError) -> PromotionError {
    match error {
        RegistryError::CandidateChanged(_) => PromotionError::Stale,
        RegistryError::CandidateNotAccepted(_) => PromotionError::NotImproved,
        error => PromotionError::Registry(error),
    }
}

pub async fn approve_candidate(
    registry: &EvolutionRegistry,
    candidate_id: &str,
) -> Result<(), PromotionError> {
    // `approve` is the one checked approval path (digest, run report,
    // acceptance, quality and stored constraints); the wrapper adds no
    // unchecked shortcut.
    registry
        .approve(candidate_id)
        .await
        .map_err(promotion_error)
}

pub async fn promote_candidate(
    registry: &EvolutionRegistry,
    skill_root: &Path,
    candidate_id: &str,
) -> Result<(), PromotionError> {
    let candidate = registry.candidate(candidate_id).await?;
    let run = registry.run(&candidate.run_id).await?;
    let evidence = PromotionEvidence::checked(&candidate, &run).map_err(promotion_error)?;
    if !candidate.approved {
        return Err(RegistryError::NotApproved.into());
    }
    let (file, _) = resolve_skill_file(skill_root, &candidate.target)?;
    let current = std::fs::read_to_string(&file)?;
    let current_hash = hex::encode(Sha256::digest(current.as_bytes()));
    if current_hash != candidate.baseline_sha256 {
        return Err(PromotionError::Stale);
    }
    validate_skill_candidate(
        &candidate.target,
        &current,
        &candidate.content,
        &evidence.constraints,
    )?;
    replace_with_backup(
        skill_root,
        &file,
        candidate_id,
        &candidate.target,
        &current,
        &candidate.content,
    )?;
    mark_promoted_after_swap(registry, skill_root, &file, &candidate, &current).await
}

/// Marks the candidate promoted after its file swap, restoring the previous
/// content if the registry refuses the mark. The restore outcome is part of
/// the returned error: a discarded restore error would hide a live file that
/// matches neither the registry nor the candidate.
async fn mark_promoted_after_swap(
    registry: &EvolutionRegistry,
    skill_root: &Path,
    file: &Path,
    candidate: &CandidateRecord,
    previous: &str,
) -> Result<(), PromotionError> {
    if let Err(mark_error) = registry.mark_promoted(&candidate.id, previous).await {
        tracing::warn!(
            candidate_id = %candidate.id,
            error = %mark_error,
            "registry mark failed after the skill file was replaced; restoring the previous content"
        );
        return match replace_with_backup(
            skill_root,
            file,
            &format!("restore-{}", candidate.id),
            &candidate.target,
            &candidate.content,
            previous,
        ) {
            Ok(()) => Err(mark_error.into()),
            Err(restore_error) => {
                tracing::warn!(
                    candidate_id = %candidate.id,
                    error = %restore_error,
                    "restoring the previous skill content also failed; the live skill may no longer match the registry"
                );
                Err(PromotionError::RestoreFailed {
                    mark: mark_error.to_string(),
                    restore: restore_error.to_string(),
                })
            }
        };
    }
    Ok(())
}

pub async fn rollback_promotion(
    registry: &EvolutionRegistry,
    skill_root: &Path,
    candidate_id: &str,
) -> Result<(), PromotionError> {
    let candidate = registry.candidate(candidate_id).await?;
    if !candidate.promoted {
        return Err(
            crate::skill_evolution::registry::RegistryError::CandidateNotFound(candidate_id.into())
                .into(),
        );
    }
    let (file, _) = resolve_skill_file(skill_root, &candidate.target)?;
    let current = std::fs::read_to_string(&file)?;
    if hex::encode(Sha256::digest(current.as_bytes())) != candidate.sha256 {
        return Err(PromotionError::Stale);
    }
    let previous = registry.rollback_content(candidate_id).await?;
    replace_with_backup(
        skill_root,
        &file,
        &format!("rollback-{candidate_id}"),
        &candidate.target,
        &current,
        &previous,
    )?;
    Ok(())
}

fn replace_with_backup(
    root: &Path,
    target: &Path,
    id: &str,
    skill_name: &str,
    old: &str,
    new: &str,
) -> Result<(), PromotionError> {
    let root = std::fs::canonicalize(root)?;
    let parent = target.parent().ok_or_else(|| {
        crate::skill_evolution::safety::SkillValidationError::UnsafePath(
            target.display().to_string(),
        )
    })?;
    let parent = std::fs::canonicalize(parent)?;
    if !parent.starts_with(&root) {
        return Err(
            crate::skill_evolution::safety::SkillValidationError::UnsafePath(
                parent.display().to_string(),
            )
            .into(),
        );
    }
    let id_path = Path::new(id);
    if id_path.components().count() != 1
        || !id_path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(
            crate::skill_evolution::safety::SkillValidationError::UnsafePath(id.into()).into(),
        );
    }
    let mut backup = root.clone();
    for component in [".phoenix", "evolution", "backups"] {
        backup.push(component);
        ensure_directory_without_symlink(&backup)?;
    }
    backup.push(id_path);
    ensure_directory_without_symlink(&backup)?;
    if !std::fs::canonicalize(&backup)?.starts_with(&root) {
        return Err(
            crate::skill_evolution::safety::SkillValidationError::UnsafePath(
                backup.display().to_string(),
            )
            .into(),
        );
    }
    std::fs::write(backup.join(format!("{skill_name}.md")), old)?;
    let temp = parent.join(format!(".SKILL.md.{id}.tmp"));
    std::fs::write(&temp, new)?;
    let displaced = parent.join(format!(".SKILL.md.{id}.previous"));
    std::fs::rename(target, &displaced)?;
    match std::fs::read_to_string(&displaced) {
        Ok(contents) if contents == old => {}
        Ok(_) => {
            restore_displaced(&displaced, target);
            let _ = std::fs::remove_file(temp);
            return Err(PromotionError::Stale);
        }
        Err(error) => {
            restore_displaced(&displaced, target);
            let _ = std::fs::remove_file(temp);
            return Err(error.into());
        }
    }
    match std::fs::rename(&temp, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(displaced);
            Ok(())
        }
        Err(error) => {
            restore_displaced(&displaced, target);
            let _ = std::fs::remove_file(temp);
            Err(error.into())
        }
    }
}

/// Puts the displaced live file back after a failed swap.
///
/// A failed rollback is logged, never silent: the skill file would be missing
/// while the registry still points at it, so the caller's error alone would
/// misstate the on-disk state.
fn restore_displaced(displaced: &Path, target: &Path) {
    if let Err(error) = std::fs::rename(displaced, target) {
        tracing::warn!(
            displaced = %displaced.display(),
            target = %target.display(),
            %error,
            "could not restore the original skill file after a failed promotion; the live skill may be missing"
        );
    }
}

fn ensure_directory_without_symlink(path: &Path) -> Result<(), PromotionError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(
            crate::skill_evolution::safety::SkillValidationError::UnsafePath(
                path.display().to_string(),
            )
            .into(),
        ),
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(
            crate::skill_evolution::safety::SkillValidationError::UnsafePath(
                path.display().to_string(),
            )
            .into(),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(path)?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::skill_evolution::registry::RegistryError;
    use crate::skill_evolution::{MetricScore, SkillConstraints};

    const BASELINE: &str =
        "---\nname: demo\ndescription: a demo skill\n---\n\n# Demo\nFollow the requested procedure.\n";
    const CANDIDATE: &str = "---\nname: demo\ndescription: a demo skill\n---\n\n# Demo\nFollow the requested procedure and check it.\n";

    struct Fixture {
        // Keeps the skill root alive for the whole test.
        _dir: TempDir,
        root: std::path::PathBuf,
        file: std::path::PathBuf,
        registry: EvolutionRegistry,
    }

    async fn fixture() -> Fixture {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(root.join("demo")).unwrap();
        let file = root.join("demo").join("SKILL.md");
        fs::write(&file, BASELINE).unwrap();
        let registry = EvolutionRegistry::open(":memory:").await.unwrap();
        Fixture {
            _dir: dir,
            root,
            file,
            registry,
        }
    }

    async fn run_and_candidate(fixture: &Fixture) -> (String, String) {
        let run = fixture.registry.create_run("demo", 1).await.unwrap();
        let candidate = fixture
            .registry
            .insert_candidate(
                &run,
                "demo",
                CANDIDATE,
                &hex::encode(Sha256::digest(BASELINE.as_bytes())),
                &MetricScore {
                    quality: 0.8,
                    examples: 1,
                    ..Default::default()
                },
                "more specific verification",
            )
            .await
            .unwrap();
        (run, candidate)
    }

    fn accepted_report(candidate: &str, max_growth_ratio: f64) -> serde_json::Value {
        serde_json::json!({
            "accepted": true,
            "best_candidate_id": candidate,
            "max_skill_bytes": 15_000,
            "max_growth_ratio": max_growth_ratio,
        })
    }

    #[tokio::test]
    async fn a_run_without_a_report_cannot_be_promoted() {
        let fixture = fixture().await;
        let (_run, candidate) = run_and_candidate(&fixture).await;

        let error = promote_candidate(&fixture.registry, &fixture.root, &candidate)
            .await
            .unwrap_err();

        assert!(
            matches!(
                error,
                PromotionError::Registry(RegistryError::MissingRunReport(_))
            ),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&fixture.file).unwrap(), BASELINE);
    }

    #[tokio::test]
    async fn promotion_revalidates_with_the_run_constraints() {
        let fixture = fixture().await;
        let (run, candidate) = run_and_candidate(&fixture).await;
        assert!(
            validate_skill_candidate("demo", BASELINE, CANDIDATE, &SkillConstraints::default())
                .is_ok(),
            "the candidate must pass the default limits for this test to prove anything"
        );
        fixture
            .registry
            .finish_run(&run, "candidate_ready", &accepted_report(&candidate, 0.0))
            .await
            .unwrap();
        approve_candidate(&fixture.registry, &candidate)
            .await
            .unwrap();

        let error = promote_candidate(&fixture.registry, &fixture.root, &candidate)
            .await
            .unwrap_err();

        assert!(
            matches!(
                error,
                PromotionError::Safety(
                    crate::skill_evolution::safety::SkillValidationError::GrowthExceeded { .. }
                )
            ),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&fixture.file).unwrap(), BASELINE);
    }

    #[tokio::test]
    async fn a_failed_registry_mark_reports_the_restore_result() {
        let fixture = fixture().await;
        let (run, candidate_id) = run_and_candidate(&fixture).await;
        fixture
            .registry
            .finish_run(
                &run,
                "candidate_ready",
                &accepted_report(&candidate_id, 0.20),
            )
            .await
            .unwrap();
        approve_candidate(&fixture.registry, &candidate_id)
            .await
            .unwrap();
        let approved = fixture.registry.candidate(&candidate_id).await.unwrap();

        // Reproduce the post-swap state, then make both the registry mark and
        // the compensating restore fail: an operator edit no longer matches
        // the content the restore expects to displace.
        replace_with_backup(
            &fixture.root,
            &fixture.file,
            &candidate_id,
            "demo",
            BASELINE,
            CANDIDATE,
        )
        .unwrap();
        fs::write(&fixture.file, "operator edit\n").unwrap();
        let missing = CandidateRecord {
            id: "missing-candidate".into(),
            ..approved
        };

        let error = mark_promoted_after_swap(
            &fixture.registry,
            &fixture.root,
            &fixture.file,
            &missing,
            BASELINE,
        )
        .await
        .unwrap_err();

        let message = error.to_string();
        assert!(
            matches!(error, PromotionError::RestoreFailed { .. }),
            "{message}"
        );
        assert!(
            message.contains("restoring the previous content also failed"),
            "{message}"
        );
        assert!(
            message.contains("changed since this candidate was evaluated"),
            "{message}"
        );
        assert_eq!(
            fs::read_to_string(&fixture.file).unwrap(),
            "operator edit\n"
        );
    }

    #[tokio::test]
    async fn a_failed_registry_mark_restores_the_previous_content() {
        let fixture = fixture().await;
        let (run, candidate_id) = run_and_candidate(&fixture).await;
        fixture
            .registry
            .finish_run(
                &run,
                "candidate_ready",
                &accepted_report(&candidate_id, 0.20),
            )
            .await
            .unwrap();
        approve_candidate(&fixture.registry, &candidate_id)
            .await
            .unwrap();
        let approved = fixture.registry.candidate(&candidate_id).await.unwrap();

        // Reproduce the post-swap state: the live file holds the candidate,
        // and the mark fails because the candidate row does not exist.
        replace_with_backup(
            &fixture.root,
            &fixture.file,
            &candidate_id,
            "demo",
            BASELINE,
            CANDIDATE,
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&fixture.file).unwrap(), CANDIDATE);
        let missing = CandidateRecord {
            id: "missing-candidate".into(),
            ..approved
        };

        let error = mark_promoted_after_swap(
            &fixture.registry,
            &fixture.root,
            &fixture.file,
            &missing,
            BASELINE,
        )
        .await
        .unwrap_err();

        assert!(
            matches!(
                error,
                PromotionError::Registry(RegistryError::CandidateNotFound(_))
            ),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&fixture.file).unwrap(), BASELINE);
    }
}
