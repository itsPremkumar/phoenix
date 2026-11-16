use crate::shim::db::models::Session;

pub fn resolve_one_by_prefix(sessions: &[Session], prefix: &str) -> anyhow::Result<String> {
    if let Some(exact) = sessions.iter().find(|s| s.id.to_string() == prefix) {
        return Ok(exact.id.to_string());
    }
    let matches: Vec<&Session> = sessions
        .iter()
        .filter(|s| s.id.to_string().starts_with(prefix))
        .collect();
    match matches.len() {
        1 => Ok(matches[0].id.to_string()),
        0 => anyhow::bail!("no session matches '{prefix}'"),
        _ => {
            let titles: Vec<String> = matches
                .iter()
                .take(5)
                .map(|s| {
                    s.title
                        .clone()
                        .unwrap_or_else(|| "(untitled)".to_string())
                })
                .collect();
            anyhow::bail!(
                "'{prefix}' matches {} sessions: {}",
                matches.len(),
                titles.join("; ")
            )
        }
    }
}
