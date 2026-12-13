//! Test-only graph fixtures shared across cognition engine test modules.

use crate::cognition_engine::types::{FactKind, GraphEdge, GraphNode};

pub(crate) fn node(id: &str) -> GraphNode {
    GraphNode {
        id: id.to_string(),
        name_normalized: id.to_string(),
        salience: 0.5,
    }
}

pub(crate) fn edge(from: &str, to: &str) -> GraphEdge {
    GraphEdge {
        from: from.to_string(),
        to: to.to_string(),
        kind: FactKind::Related,
        weight: 1.0,
        fact_id: format!("{from}->{to}"),
    }
}
