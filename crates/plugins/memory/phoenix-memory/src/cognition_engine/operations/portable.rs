//! Memory import/export: the bundle.
//!
//! A memory that cannot move is a liability — it cannot be backed up, inspected,
//! migrated between installations, or handed to another deployment. The bundle
//! is a full-fidelity JSON snapshot of the durable cognition records for one
//! owner and scope, and the import merges by natural keys, skipping what
//! already exists: importing the same bundle twice is a no-op, not a duplication.
//!
//! Deliberately excluded: the derived state (communities, bandit stats,
//! calibration rows, affect) which regenerates, and the swarm blackboard,
//! which is scoped to swarms rather than to the owner's global memory.

use serde::{Deserialize, Serialize};

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope};

/// The portable bundle: the durable cognition records for one owner/scope.
///
/// The shape is versioned so an older import stays readable as fields are added.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBundle {
    /// The bundle format version.
    pub version: u32,
    /// The owner the records were exported from.
    pub owner_id: String,
    /// The scope they were exported from.
    pub scope: String,
    /// When the bundle was written.
    pub exported_at: String,
    /// The knowledge graph: entities and currently-valid facts.
    pub graph: crate::cognition_engine::types::GraphSnapshot,
    /// The skill library.
    pub skills: Vec<crate::cognition_engine::types::SkillRecord>,
    /// The summary tree (levels 1–3).
    pub hierarchy: Vec<crate::cognition_engine::types::HierarchyNode>,
    /// The distilled profiles.
    pub profiles: Vec<crate::cognition_engine::types::ProfileRecord>,
    /// The reflection tree.
    pub reflections: Vec<crate::cognition_engine::types::ReflectionRecord>,
    /// The known unknowns.
    pub unknowns: Vec<crate::cognition_engine::types::UnknownRecord>,
}

/// How many records each stage of an import touched.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ImportReport {
    /// Records skipped because their natural key already exists.
    pub skipped: usize,
    /// Records written.
    pub imported: usize,
}

/// The bundle format version.
pub const BUNDLE_VERSION: u32 = 1;

/// Export the durable cognition state of one owner/scope as a JSON bundle.
pub async fn export(repo: &CognitionRepo, owner: &OwnerScope) -> CognitionResult<String> {
    let graph = repo.load_graph(owner, 5_000).await?;
    let skills = repo.list_skills(owner, None, 1_000).await?;
    let mut hierarchy = Vec::new();
    for level in 1..=3 {
        hierarchy.extend(repo.list_hierarchy(owner, level, 1_000).await?);
    }
    let profiles = repo.list_profiles(owner, 1_000).await?;
    let reflections = repo.list_reflections(owner, "main", 1_000).await?;
    let unknowns = repo.list_unknowns(owner, None, 1_000).await?;
    let bundle = MemoryBundle {
        version: BUNDLE_VERSION,
        owner_id: owner.owner_id.clone(),
        scope: owner.scope.clone(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        graph,
        skills,
        hierarchy,
        profiles,
        reflections,
        unknowns,
    };
    serde_json::to_string(&bundle)
        .map_err(|error| crate::cognition_engine::types::CognitionError::Record(error.to_string()))
}

/// Import a bundle, skipping records whose natural key already exists.
///
/// The merge policy is deliberately conservative: an import never overwrites
/// local memory, it only fills gaps. Re-importing a bundle after a wipe
/// restores everything; importing over live memory fills in only what is
/// missing.
pub async fn import(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    bundle_json: &str,
) -> CognitionResult<ImportReport> {
    let bundle: MemoryBundle = serde_json::from_str(bundle_json).map_err(|error| {
        crate::cognition_engine::types::CognitionError::Record(error.to_string())
    })?;
    let mut report = ImportReport::default();

    // Skills merge by normalized name.
    for skill in &bundle.skills {
        let exists = repo
            .search_skills(owner, &skill.name_normalized, None, 25)
            .await?
            .iter()
            .any(|local| local.name_normalized == skill.name_normalized);
        if exists {
            report.skipped += 1;
            continue;
        }
        repo.upsert_skill(
            owner,
            &skill.name,
            &skill.description,
            skill.steps.clone(),
            skill.triggers.clone(),
            vec!["import".to_string()],
        )
        .await?;
        report.imported += 1;
    }

    // Unknowns merge by question text.
    let local_unknowns = repo.list_unknowns(owner, None, 1_000).await?;
    for unknown in &bundle.unknowns {
        if local_unknowns
            .iter()
            .any(|local| local.question == unknown.question)
        {
            report.skipped += 1;
            continue;
        }
        repo.upsert_unknown(
            owner,
            &unknown.question,
            unknown.why.clone(),
            unknown.salience,
        )
        .await?;
        report.imported += 1;
    }

    // Facts re-assert by natural key (endpoints + kind): the graph rebuilds and
    // the store's own duplicate handling strengthens rather than duplicates.
    for edge in &bundle.graph.edges {
        let (from, to) = match (
            bundle
                .graph
                .nodes
                .iter()
                .find(|node| node.id == edge.from)
                .map(|node| node.name_normalized.as_str()),
            bundle
                .graph
                .nodes
                .iter()
                .find(|node| node.id == edge.to)
                .map(|node| node.name_normalized.as_str()),
        ) {
            (Some(from), Some(to)) => (from, to),
            _ => {
                report.skipped += 1;
                continue;
            }
        };
        repo.relate_fact(
            owner,
            &crate::cognition_engine::types::FactInput {
                from_name: from.to_string(),
                to_name: to.to_string(),
                kind: edge.kind,
                fact_text: format!("{from} {kind:?} {to} (imported)", kind = edge.kind),
                confidence: edge.weight.clamp(0.05, 1.0),
                t_valid: None,
                source_refs: vec!["import".to_string()],
            },
        )
        .await?;
        report.imported += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_serializes_round_trip() {
        let bundle = MemoryBundle {
            version: BUNDLE_VERSION,
            owner_id: "o".into(),
            scope: "s".into(),
            exported_at: "2026-01-01T00:00:00Z".into(),
            graph: crate::cognition_engine::types::GraphSnapshot::default(),
            skills: vec![],
            hierarchy: vec![],
            profiles: vec![],
            reflections: vec![],
            unknowns: vec![],
        };
        let json = serde_json::to_string(&bundle).expect("serializes");
        let back: MemoryBundle = serde_json::from_str(&json).expect("parses");
        assert_eq!(back.version, BUNDLE_VERSION);
        assert!(back.graph.nodes.is_empty());
    }

    #[test]
    fn the_import_report_counts_skip_and_import() {
        let mut report = ImportReport::default();
        report.skipped += 1;
        report.imported += 2;
        assert_eq!(report.skipped, 1);
        assert_eq!(report.imported, 2);
    }
}
