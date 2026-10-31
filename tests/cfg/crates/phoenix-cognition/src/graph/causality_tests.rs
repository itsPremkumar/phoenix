// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\graph\causality.rs
// original inline module name: tests

    use super::*;

    fn entity_named(name: &str) -> EntityRecord {
        EntityRecord {
            record_id: name.to_string(),
            name: name.to_string(),
            name_normalized: name.to_lowercase(),
            entity_type: crate::types::EntityType::Concept,
            summary: None,
            aliases: vec![],
            observation_count: 1,
            salience: 0.5,
            first_seen_at: String::new(),
            last_seen_at: String::new(),
        }
    }

    fn fact(from: &str, to: &str) -> FactRecord {
        FactRecord {
            fact_id: format!("{from}->{to}"),
            from_entity: from.to_string(),
            to_entity: to.to_string(),
            kind: FactKind::Causes,
            fact_text: format!("{from} causes {to}"),
            confidence: 0.8,
            t_valid: String::new(),
            t_invalid: None,
            observed_at: String::new(),
            invalidated_by: None,
            source_refs: vec![],
        }
