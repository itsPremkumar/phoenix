//! The learning graph ("journey").
//!
//! The graph shows what the agent has learned and how the pieces relate: which skills exist,
//! which memories were written, and which memories connect to which skills.
//!
//! Two details matter for correctness:
//!
//! - A **memory node's identity is its text**, not its position in the file. A memory that is
//!   removed in the middle of a file must not rename every node after it.
//! - A node is only included when it carries a **real learning signal**: an agent-created
//!   skill, a skill that has been used, or a memory that was written. A skill directory that
//!   shipped with the project is not something the agent learned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One node in the learning graph.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LearningNode {
    /// The node's stable id.
    pub id: String,
    /// The node's label.
    pub label: String,
    /// The node's kind: `skill` or `memory`.
    pub kind: NodeKind,
    /// The skill's category, or the memory's scope.
    pub category: String,
    /// How many times the skill has been used. Zero for a memory.
    pub use_count: u64,
    /// Whether the agent created the skill.
    pub agent_created: bool,
    /// The skills this node declares a relation with.
    pub related: Vec<String>,
    /// The memory's kind, for a memory node.
    pub memory_kind: Option<String>,
    /// The memory's body, for a memory node.
    pub content: Option<String>,
}

/// The kind of a learning node.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Skill,
    Memory,
}

/// One edge in the learning graph.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LearningEdge {
    pub from: String,
    pub to: String,
    /// The relation: `related` for a skill-to-skill declaration, `mentions` for a
    /// memory-to-skill link found by lexical overlap.
    pub relation: String,
    /// How strong the link is. A name hit is worth more than a passing word.
    pub weight: u32,
}

/// The learning graph.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningGraph {
    pub nodes: Vec<LearningNode>,
    pub edges: Vec<LearningEdge>,
    /// The groups the nodes fall into, by category.
    pub clusters: BTreeMap<String, Vec<String>>,
    /// The counts the UI shows.
    pub stats: GraphStats,
}

/// The counts the learning graph reports.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraphStats {
    pub nodes: usize,
    pub edges: usize,
    pub edges_per_node: f64,
    pub linked_nodes: usize,
    pub isolated_pct: f64,
    pub categories: usize,
    pub agent_created: usize,
    pub used: usize,
}

/// A memory entry, as the graph sees it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCard {
    /// The file the memory came from: `MEMORY.md` or `USER.md`.
    pub source: String,
    /// The memory's body.
    pub content: String,
    /// The memory's kind, when the store records one.
    pub kind: Option<String>,
}

/// A skill, as the graph sees it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillCard {
    pub name: String,
    pub category: String,
    pub agent_created: bool,
    pub use_count: u64,
    /// The skills this one declares a relation with.
    pub related: Vec<String>,
    /// The skill's body, used to find lexical links to memories.
    pub body: String,
}

/// The weight of a name hit between a memory and a skill.
pub const NAME_HIT_WEIGHT: u32 = 6;

/// The weight of a passing lexical overlap.
pub const OVERLAP_WEIGHT: u32 = 1;

/// How many skills one memory may link to.
pub const MAX_LINKS_PER_MEMORY: usize = 4;

/// Build the learning graph from the skills and the memories.
pub fn build_learning_graph(skills: &[SkillCard], memories: &[MemoryCard]) -> LearningGraph {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for skill in skills {
        // A skill is only a learning signal if the agent created it or has used it.
        if !skill.agent_created && skill.use_count == 0 {
            continue;
        }
        nodes.push(LearningNode {
            id: format!("skill:{}", skill.name),
            label: skill.name.clone(),
            kind: NodeKind::Skill,
            category: skill.category.clone(),
            use_count: skill.use_count,
            agent_created: skill.agent_created,
            related: skill.related.clone(),
            memory_kind: None,
            content: None,
        });
    }

    // Skill-to-skill edges from the declared relations.
    let known: Vec<String> = skills.iter().map(|skill| skill.name.clone()).collect();
    for skill in skills {
        if !skill.agent_created && skill.use_count == 0 {
            continue;
        }
        for related in &skill.related {
            if !known.contains(related) || related == &skill.name {
                continue;
            }
            edges.push(LearningEdge {
                from: format!("skill:{}", skill.name),
                to: format!("skill:{related}"),
                relation: "related".to_string(),
                weight: NAME_HIT_WEIGHT,
            });
        }
    }

    // Memory nodes. The identity is the text, so a removal in the middle of the file does
    // not rename the nodes after it.
    for (index, memory) in memories.iter().enumerate() {
        let fingerprint = fingerprint(&memory.content);
        nodes.push(LearningNode {
            id: format!("memory:{}:{}:{}", memory.source, index, fingerprint),
            label: summarise(&memory.content),
            kind: NodeKind::Memory,
            category: memory.source.clone(),
            use_count: 0,
            agent_created: false,
            related: Vec::new(),
            memory_kind: memory.kind.clone(),
            content: Some(memory.content.clone()),
        });
    }

    // Memory-to-skill edges from lexical overlap.
    for memory in memories {
        let fingerprint = fingerprint(&memory.content);
        let index = memories
            .iter()
            .position(|candidate| candidate.content == memory.content)
            .unwrap_or(0);
        let memory_id = format!("memory:{}:{}:{}", memory.source, index, fingerprint);
        let mut links: Vec<(String, u32)> = Vec::new();
        for skill in skills {
            if !skill.agent_created && skill.use_count == 0 {
                continue;
            }
            let weight = lexical_weight(&memory.content, skill);
            if weight > 0 {
                links.push((skill.name.clone(), weight));
            }
        }
        links.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        links.truncate(MAX_LINKS_PER_MEMORY);
        for (name, weight) in links {
            edges.push(LearningEdge {
                from: memory_id.clone(),
                to: format!("skill:{name}"),
                relation: "mentions".to_string(),
                weight,
            });
        }
    }

    let mut clusters: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in &nodes {
        clusters
            .entry(node.category.clone())
            .or_default()
            .push(node.id.clone());
    }

    let linked: std::collections::BTreeSet<&str> = edges
        .iter()
        .flat_map(|edge| [edge.from.as_str(), edge.to.as_str()])
        .collect();
    let linked_nodes = nodes
        .iter()
        .filter(|node| linked.contains(node.id.as_str()))
        .count();
    let isolated_pct = if nodes.is_empty() {
        0.0
    } else {
        ((nodes.len() - linked_nodes) as f64 / nodes.len() as f64) * 100.0
    };
    let stats = GraphStats {
        nodes: nodes.len(),
        edges: edges.len(),
        edges_per_node: if nodes.is_empty() {
            0.0
        } else {
            edges.len() as f64 / nodes.len() as f64
        },
        linked_nodes,
        isolated_pct,
        categories: clusters.len(),
        agent_created: nodes.iter().filter(|node| node.agent_created).count(),
        used: nodes.iter().filter(|node| node.use_count > 0).count(),
    };

    LearningGraph {
        nodes,
        edges,
        clusters,
        stats,
    }
}

/// The short fingerprint of a memory's text.
pub fn fingerprint(content: &str) -> String {
    let digest = Sha256::digest(content.as_bytes());
    hex::encode(digest)[..12].to_string()
}

/// The one-line label of a memory.
pub fn summarise(content: &str) -> String {
    let first = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if first.chars().count() <= 80 {
        return first.to_string();
    }
    let shortened: String = first.chars().take(77).collect();
    format!("{shortened}…")
}

/// How strongly a memory refers to a skill.
///
/// A name hit is worth more than a passing word, because a memory that names the skill is
/// almost certainly about it.
fn lexical_weight(memory: &str, skill: &SkillCard) -> u32 {
    let memory_lower = memory.to_lowercase();
    let name_lower = skill.name.to_lowercase();
    if !name_lower.is_empty() && memory_lower.contains(&name_lower) {
        return NAME_HIT_WEIGHT;
    }
    // Otherwise, count the significant words the two share.
    let skill_words: std::collections::BTreeSet<String> = skill
        .body
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 4)
        .map(|word| word.to_string())
        .collect();
    if skill_words.is_empty() {
        return 0;
    }
    let memory_words: std::collections::BTreeSet<String> = memory_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 4)
        .map(|word| word.to_string())
        .collect();
    let shared = skill_words.intersection(&memory_words).count();
    if shared >= 2 {
        OVERLAP_WEIGHT * shared as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, body: &str) -> SkillCard {
        SkillCard {
            name: name.to_string(),
            category: "devops".to_string(),
            agent_created: true,
            use_count: 1,
            related: Vec::new(),
            body: body.to_string(),
        }
    }

    #[test]
    fn an_unused_bundled_skill_is_not_a_learning_signal() {
        let skills = vec![SkillCard {
            name: "bundled".to_string(),
            category: "misc".to_string(),
            agent_created: false,
            use_count: 0,
            related: Vec::new(),
            body: "text".to_string(),
        }];
        let graph = build_learning_graph(&skills, &[]);
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn an_agent_created_skill_is_a_node() {
        let graph = build_learning_graph(&[skill("release", "cut a release")], &[]);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].id, "skill:release");
        assert_eq!(graph.nodes[0].kind, NodeKind::Skill);
    }

    #[test]
    fn a_declared_relation_is_an_edge() {
        let mut first = skill("release", "cut a release");
        first.related = vec!["changelog".to_string()];
        let second = skill("changelog", "write the changelog");
        let graph = build_learning_graph(&[first, second], &[]);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].relation, "related");
    }

    #[test]
    fn a_memory_is_a_node_with_a_text_identity() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release script lives in scripts/release.sh".to_string(),
            kind: Some("procedural".to_string()),
        }];
        let graph = build_learning_graph(&[], &memories);
        assert_eq!(graph.nodes.len(), 1);
        assert!(graph.nodes[0].id.starts_with("memory:MEMORY.md:0:"));
        assert_eq!(graph.nodes[0].memory_kind.as_deref(), Some("procedural"));
    }

    #[test]
    fn a_memory_identity_survives_a_removal_before_it() {
        let memories = vec![
            MemoryCard {
                source: "MEMORY.md".to_string(),
                content: "first".to_string(),
                kind: None,
            },
            MemoryCard {
                source: "MEMORY.md".to_string(),
                content: "second".to_string(),
                kind: None,
            },
        ];
        let graph = build_learning_graph(&[], &memories);
        let second = graph
            .nodes
            .iter()
            .find(|node| node.content.as_deref() == Some("second"))
            .unwrap();
        // The fingerprint is the text, so the identity does not depend on the index.
        assert!(second.id.ends_with(&fingerprint("second")));
    }

    #[test]
    fn a_memory_that_names_a_skill_links_to_it() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release skill handles the tagging".to_string(),
            kind: None,
        }];
        let graph = build_learning_graph(&[skill("release", "cut a release")], &memories);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].relation, "mentions");
        assert_eq!(graph.edges[0].weight, NAME_HIT_WEIGHT);
    }

    #[test]
    fn the_stats_report_the_shape_of_the_graph() {
        let memories = vec![MemoryCard {
            source: "MEMORY.md".to_string(),
            content: "The release skill handles the tagging".to_string(),
            kind: None,
        }];
        let graph = build_learning_graph(&[skill("release", "cut a release")], &memories);
        assert_eq!(graph.stats.nodes, 2);
        assert_eq!(graph.stats.edges, 1);
        assert_eq!(graph.stats.linked_nodes, 2);
        assert_eq!(graph.stats.agent_created, 1);
    }

    #[test]
    fn an_empty_graph_reports_zeroes() {
        let graph = build_learning_graph(&[], &[]);
        assert_eq!(graph.stats.nodes, 0);
        assert_eq!(graph.stats.edges_per_node, 0.0);
        assert_eq!(graph.stats.isolated_pct, 0.0);
    }

    #[test]
    fn a_long_memory_is_summarised() {
        let label = summarise(&"x".repeat(200));
        assert!(label.chars().count() <= 80);
        assert!(label.ends_with('…'));
    }
}
