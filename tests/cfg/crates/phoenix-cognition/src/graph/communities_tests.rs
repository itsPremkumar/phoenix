// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\graph\communities.rs
// original inline module name: tests

    use super::*;
    use crate::types::{FactKind, GraphEdge, GraphNode};

    fn node(id: &str) -> GraphNode {
        GraphNode {
            id: id.to_string(),
            name_normalized: id.to_string(),
            salience: 0.5,
        }
    }

    fn edge(from: &str, to: &str) -> GraphEdge {
        GraphEdge {
            from: from.to_string(),
            to: to.to_string(),
            kind: FactKind::Related,
            weight: 1.0,
            fact_id: format!("{from}->{to}"),
        }
