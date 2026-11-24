use serde::{Deserialize, Serialize};

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBundle {
    pub version: u32,
    pub owner_id: String,
    pub scope: String,
    pub exported_at: String,
    pub graph: crate::cognition_engine::types::GraphSnapshot,
    pub skills: Vec<crate::cognition_engine::types::SkillRecord>,
    pub hierarchy: Vec<crate::cognition_engine::types::HierarchyNode>,
    pub profiles: Vec<crate::cognition_engine::types::ProfileRecord>,
    pub reflections: Vec<crate::cognition_engine::types::ReflectionRecord>,
    pub unknowns: Vec<crate::cognition_engine::types::UnknownRecord>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub skipped: usize,
    pub imported: usize,
}

pub const BUNDLE_VERSION: u32 = 1;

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

pub async fn import(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    bundle_json: &str,
) -> CognitionResult<ImportReport> {
    let bundle: MemoryBundle = serde_json::from_str(bundle_json).map_err(|error| {
        crate::cognition_engine::types::CognitionError::Record(error.to_string())
    })?;
    let mut report = ImportReport::default();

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
