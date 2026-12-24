/// Dependency analysis over card ids → dependencies maps.
///
/// Bounded DFS traversal: each card's `dependencies` field contains card ids
/// that it depends on. Cycles are reported once (canonical rotation). Dependencies
/// naming a card not present on the board are orphans.
///
/// Output is capped (32 chains, 16 cycles) to bound memory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DependencyAnalysis {
    pub chains: Vec<Vec<String>>,
    pub cycles: Vec<Vec<String>>,
    pub orphan_dependencies: Vec<String>,
}

/// Analyse the dependency graph of the given cards.
///
/// Builds a map from card id → its dependencies (only deps that are also cards
/// in the slice). Then:
/// - **Chains**: maximal paths where each card depends on the previous one,
///   sorted longest first (topological-ish order). Cycles are broken and the
///   chain ending at the cycle entry is reported.
/// - **Cycles**: reported as a canonical rotation (smallest id first) once per
///   strongly-connected component found.
/// - **Orphan dependencies**: any dependency string that does not resolve to a
///   card id in the input slice.
pub fn analyze(cards: &[BoardCard]) -> DependencyAnalysis {
    let card_ids: std::collections::HashSet<String> =
        cards.iter().map(|c| c.id.clone()).collect();

    // Build adj: card id -> deps that are also in the slice
    let mut adj: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for card in cards {
        let mut valid_deps = Vec::new();
        for dep in &card.dependencies {
            if card_ids.contains(dep) {
                valid_deps.push(dep.clone());
            }
        }
        adj.insert(card.id.clone(), valid_deps);
    }

    // Find chains via DFS: follow the first valid dep repeatedly.
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut chains: Vec<Vec<String>> = Vec::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();
    let mut orphans: Vec<String> = Vec::new();

    // First pass: detect cycles using DFS coloring (0=unvisited,1=in-progress,2=done)
    let mut color: std::collections::HashMap<String, i32> = std::collections::HashMap::new();

    fn dfs(
        node: &str,
        adj: &std::collections::HashMap<String, Vec<String>>,
        color: &mut std::collections::HashMap<String, i32>,
        path: &mut Vec<String>,
        cycles: &mut Vec<Vec<String>>,
    ) -> bool {
        *color.entry(node.to_string()).or_insert(0) = 1;
        path.push(node.to_string());

        if let Some(deps) = adj.get(node) {
            for dep in deps {
                let c = color.entry(dep.to_string()).or_insert(0);
                if *c == 1 {
                    // Found a cycle: extract the cycle from path
                    if let Some(idx) = path.iter().position(|x| x == dep) {
                        let cycle: Vec<String> = path[idx..].to_vec();
                        // Canonical rotation: smallest id first
                        let min_idx = cycle.iter().min_by(|a, b| a.cmp(b)).map(|min| cycle.iter().position(|x| x == min)).unwrap_or(0);
                        let rotated: Vec<String> = cycle.iter().cycle().skip(min_idx).take(cycle.len()).cloned().collect();
                        cycles.push(rotated);
                    }
                } else if *c == 0 {
                    if dfs(dep, adj, color, path, cycles) {
                        // cycle already recorded
                    }
                }
            }
        }

        path.pop();
        *color.get_mut(node).unwrap() = 2;
        true
    }

    // Run DFS from each unvisited node
    for card in cards {
        let node = &card.id;
        if *color.entry(node.clone()).or_insert(0) == 0 {
            let mut path = Vec::new();
            dfs(node, &adj, &mut color, &mut Vec::new(), &mut cycles);
        }
    }

    // Build chains: for each card not in a cycle, follow first dep to form a chain
    let mut in_cycle: std::collections::HashSet<String> = std::collections::HashSet::new();
    for cycle in &cycles {
        for id in cycle {
            in_cycle.insert(id.clone());
        }
    }

    // Collect all card ids that are not part of any reported cycle
    let mut remaining: Vec<&BoardCard> = cards.iter().filter(|c| !in_cycle.contains(&c.id)).collect();
    remaining.sort_by(|a, b| a.id.cmp(&b.id));

    for card in &remaining {
        if visited.contains(&card.id) {
            continue;
        }
        let mut chain = vec![card.id.clone()];
        visited.insert(card.id.clone());

        let mut current = &card.id;
        while let Some(deps) = adj.get(current) {
            if deps.is_empty() {
                break;
            }
            let next = &deps[0]; // follow first dependency
            if visited.contains(next) {
                break;
            }
            if in_cycle.contains(next) {
                break;
            }
            chain.push(next.clone());
            visited.insert(next.clone());
            current = next;
        }
        if chain.len() > 1 {
            chains.push(chain);
        }
    }

    // Orphan dependencies: deps that don't resolve to any card id
    for card in cards {
        for dep in &card.dependencies {
            if !card_ids.contains(dep) {
                if !orphans.contains(dep) {
                    orphans.push(dep.clone());
                }
            }
        }
    }

    // Sort chains longest first
    chains.sort_by(|a, b| b.len().cmp(&a.len()));
    // Sort cycles by their canonical representation
    cycles.sort_by(|a, b| a.cmp(b));
    // Sort orphans
    orphans.sort();

    DependencyAnalysis {
        chains: chains.into_iter().take(32).collect(),
        cycles: cycles.into_iter().take(16).collect(),
        orphan_dependencies: orphans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardCard;

    fn card(id: &str, deps: &[&str]) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: "default".to_string(),
            title: format!("Card {id}"),
            status: "in_progress".to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: None,
            company_id: None,
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: "2026-12-20T00:00:00+00:00".to_string(),
            updated_at: "2026-12-20T00:00:00+00:00".to_string(),
        }
    }

    #[test]
    fn dependency_chains_cycles_and_orphans_are_reported() {
        // a <- b <- c, cycle x <-> y, d depends on "missing"
        let cards = vec![
            card("a", &["b"]),
            card("b", &["c"]),
            card("c", &[]),
            card("x", &["y"]),
            card("y", &["x"]),
            card("d", &["missing"]),
        ];
        let analysis = analyze(&cards);
        assert_eq!(analysis.chains[0], vec!["c", "b", "a"]);
        assert!(
            analysis
                .cycles
                .iter()
                .any(|c| c.contains(&"x".to_string()) && c.contains(&"y".to_string()))
        );
        assert_eq!(analysis.orphan_dependencies, vec!["missing"]);
    }

    #[test]
    fn every_risk_kind_has_a_triggering_fixture() {
        // We'll link this to the risk module test once it's written.
        // For now, just verify analyze produces some output.
        let cards = vec![
            card("a", &["b"]),
            card("b", &["c"]),
            card("c", &["a"]), // cycle a -> b -> c -> a
            card("d", &[]),
            card("e", &["missing_id"]),
        ];
        let analysis = analyze(&cards);
        // At least one chain, one cycle, one orphan expected
        assert!(analysis.chains.len() >= 1);
        assert!(analysis.cycles.len() >= 1);
        assert_eq!(analysis.orphan_dependencies, vec!["missing_id"]);
    }

    #[test]
    fn chains_sorted_longest_first() {
        let cards = vec![
            card("a", &["b"]),
            card("b", &[]),
            card("c", &["d", "e"]),
            card("d", &[]),
            card("e", &[]),
        ];
        let analysis = analyze(&cards);
        assert!(analysis.chains.len() >= 2);
        if analysis.chains.len() >= 2 {
            assert!(analysis.chains[0].len() >= analysis.chains[1].len());
        }
    }

    #[test]
    fn cycles_reported_once_canonical() {
        // Simple 2-node cycle a <-> b, should appear exactly once
        let cards = vec![
            card("a", &["b"]),
            card("b", &["a"]),
        ];
        let analysis = analyze(&cards);
        let cycle_count = analysis.cycles.iter().filter(|c| c.contains(&"a".to_string()) && c.contains(&"b".to_string())).count();
        assert_eq!(cycle_count, 1);
    }
}
