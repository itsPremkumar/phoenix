use std::path::Path;

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::skill_evolution::{
    resolve_skill_file, validate_skill_candidate, EvolutionRegistry, SkillConstraints,
};

#[derive(Debug, Error)]
pub enum PromotionError {
    #[error(transparent)]
    Registry(#[from] crate::skill_evolution::registry::RegistryError),
    #[error(transparent)]
    Safety(#[from] crate::skill_evolution::safety::SkillValidationError),
    #[error("current skill changed since this candidate was evaluated; run a new evolution job")]
    Stale,
    #[error("candidate did not meet the configured evaluation improvement threshold")]
    NotImproved,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub async fn approve_candidate(
    registry: &EvolutionRegistry,
    candidate_id: &str,
) -> Result<(), PromotionError> {
    let candidate = registry.candidate(candidate_id).await?;
    if format!("{:x}", Sha256::digest(candidate.content.as_bytes())) != candidate.sha256 {
        return Err(PromotionError::Stale);
    }
    let report = registry
        .run(&candidate.run_id)
        .await?
        .report_json
        .unwrap_or_default();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap_or_default();
    if report.get("accepted").and_then(|v| v.as_bool()) != Some(true)
        || report.get("best_candidate_id").and_then(|v| v.as_str()) != Some(candidate_id)
    {
        return Err(PromotionError::NotImproved);
    }
    if !candidate.score.quality.is_finite() {
        return Err(PromotionError::NotImproved);
    }
    registry.approve(candidate_id).await?;
    Ok(())
}

pub async fn promote_candidate(
    registry: &EvolutionRegistry,
    skill_root: &Path,
    candidate_id: &str,
) -> Result<(), PromotionError> {
    let candidate = registry.candidate(candidate_id).await?;
    if format!("{:x}", Sha256::digest(candidate.content.as_bytes())) != candidate.sha256 {
        return Err(PromotionError::Stale);
    }
    if !candidate.approved {
        return Err(crate::skill_evolution::registry::RegistryError::NotApproved.into());
    }
    let (file, _) = resolve_skill_file(skill_root, &candidate.target)?;
    let current = std::fs::read_to_string(&file)?;
    let current_hash = format!("{:x}", Sha256::digest(current.as_bytes()));
    if current_hash != candidate.baseline_sha256 {
        return Err(PromotionError::Stale);
    }
    if let Some(run) = registry.run(&candidate.run_id).await?.report_json {
        let report: serde_json::Value = serde_json::from_str(&run).unwrap_or_default();
        if report.get("accepted").and_then(|v| v.as_bool()) != Some(true)
            || report.get("best_candidate_id").and_then(|v| v.as_str()) != Some(candidate_id)
        {
            return Err(PromotionError::NotImproved);
        }
    }
    validate_skill_candidate(
        &candidate.target,
        &current,
        &candidate.content,
        &SkillConstraints::default(),
    )?;
    replace_with_backup(
        skill_root,
        &file,
        candidate_id,
        &candidate.target,
        &current,
        &candidate.content,
    )?;
    if let Err(error) = registry.mark_promoted(candidate_id, &current).await {
        let _ = replace_with_backup(
            skill_root,
            &file,
            &format!("restore-{candidate_id}"),
            &candidate.target,
            &candidate.content,
            &current,
        );
        return Err(error.into());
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
    if format!("{:x}", Sha256::digest(current.as_bytes())) != candidate.sha256 {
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
            let _ = std::fs::rename(&displaced, target);
            let _ = std::fs::remove_file(temp);
            return Err(PromotionError::Stale);
        }
        Err(error) => {
            let _ = std::fs::rename(&displaced, target);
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
            let _ = std::fs::rename(displaced, target);
            let _ = std::fs::remove_file(temp);
            Err(error.into())
        }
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
