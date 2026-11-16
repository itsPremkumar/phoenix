use crate::types::*;

pub fn scoped(notes: &[BlackboardNote], scope: &str, task_id: Option<&str>) -> Vec<BlackboardNote> {
    notes
        .iter()
        .filter(|n| scope == "*" || n.tags.iter().any(|t| t == scope))
        .filter(|n| task_id.map_or(true, |t| n.task_id.as_deref() == Some(t)))
        .cloned()
        .collect()
}

pub fn detect_conflicts(notes: &[BlackboardNote]) -> Vec<(NoteId, Vec<NoteId>)> {
    use std::collections::HashMap;

    let mut groups: HashMap<(Option<TaskId>, String), Vec<&BlackboardNote>> = HashMap::new();
    for n in notes {
        let key = (n.task_id.clone(), claim_key(&n.body));
        groups.entry(key).or_default().push(n);
    }

    let mut conflicts = Vec::new();
    for (_key, group) in groups {
        if group.len() < 2 {
            continue;
        }
        let trusts: std::collections::HashSet<_> = group.iter().map(|n| n.trust).collect();
        let confs: std::collections::HashSet<_> = group
            .iter()
            .map(|n| (n.confidence * 100.0) as i32)
            .collect();
        let disagreeing = trusts.len() > 1 || confs.len() > 1;
        if disagreeing {
            let ids: Vec<NoteId> = group.iter().map(|n| n.id.clone()).collect();
            if let Some((head, rest)) = ids.split_first() {
                conflicts.push((head.clone(), rest.to_vec()));
            }
        }
    }
    conflicts
}

pub fn suggest_trust(candidate: &BlackboardNote, existing: &[BlackboardNote]) -> TrustClass {
    let same_claim: Vec<&BlackboardNote> = existing
        .iter()
        .filter(|n| {
            n.task_id == candidate.task_id && claim_key(&n.body) == claim_key(&candidate.body)
        })
        .collect();

    if same_claim.iter().any(|n| n.trust == TrustClass::Attested) {
        return TrustClass::Attested;
    }
    if same_claim.len() >= 2
        && same_claim
            .iter()
            .map(|n| &n.author)
            .collect::<std::collections::HashSet<_>>()
            .len()
            >= 2
    {
        return TrustClass::Corroborated;
    }
    let contested = same_claim.iter().any(|n| {
        n.trust != candidate.trust || (n.confidence - candidate.confidence).abs() > f32::EPSILON
    });
    if contested {
        TrustClass::Contested
    } else {
        TrustClass::Unverified
    }
}

pub fn revision_chain(start: &BlackboardNote, all: &[BlackboardNote]) -> Vec<BlackboardNote> {
    let by_id: std::collections::HashMap<&NoteId, &BlackboardNote> =
        all.iter().map(|n| (&n.id, n)).collect();
    let mut chain = vec![start.clone()];
    let mut cursor = start.revision_of.as_ref();
    while let Some(id) = cursor {
        match by_id.get(id) {
            Some(n) => {
                chain.push((*n).clone());
                cursor = n.revision_of.as_ref();
            }
            None => break,
        }
    }
    chain
}

fn claim_key(body: &str) -> String {
    let bytes = body.as_bytes();
    let len = bytes.len().min(64);
    format!("{}", String::from_utf8_lossy(&bytes[..len]))
}
