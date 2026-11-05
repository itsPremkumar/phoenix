//! Filesystem adapter for the learning graph, used by the plugin HTTP surface.

use std::path::Path;

use crate::{build_learning_graph, MemoryCard, MemoryStore, SkillCard, StoreTarget};
use phoenix_skills::SkillLibrary;

/// Build the current learning graph from agent-owned skills and curated memory files.
///
/// The function intentionally reads only the workspace's `.phoenix` directory and does not
/// expose file paths or contents outside the graph's existing content contract.
pub fn from_workspace(root: &Path) -> crate::LearningGraph {
    let library = SkillLibrary::new(root.join(".phoenix").join("skills"), None);
    let skills: Vec<SkillCard> = library
        .list()
        .unwrap_or_default()
        .into_iter()
        .map(|skill| SkillCard {
            name: skill.name,
            category: "skills".to_string(),
            agent_created: skill.agent_created,
            use_count: skill.use_count,
            related: Vec::new(),
            body: std::fs::read_to_string(skill.path).unwrap_or_default(),
        })
        .collect();

    let store = MemoryStore::new(root.join(".phoenix").join("memories"));
    let mut memories: Vec<MemoryCard> = Vec::new();
    for target in [StoreTarget::Memory, StoreTarget::User] {
        for entry in store.read(target).unwrap_or_default() {
            memories.push(MemoryCard {
                source: target.file_name().to_string(),
                content: entry.content,
                kind: entry.kind,
            });
        }
    }

    build_learning_graph(&skills, &memories)
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_workspace_state_produces_an_empty_graph() {
        let root = tempfile::tempdir().unwrap();
        let graph = super::from_workspace(root.path());

        assert!(graph.nodes.is_empty());
        assert!(graph.edges.is_empty());
        assert_eq!(graph.stats.nodes, 0);
        assert_eq!(graph.stats.edges, 0);
    }
}
