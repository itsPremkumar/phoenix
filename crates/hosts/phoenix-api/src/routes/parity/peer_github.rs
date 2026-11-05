//! Bounded GitHub Contents API adapter for public Alpha peer-card rendezvous.
//!
//! This is an on-demand adapter: it publishes only the public Agent Card, never
//! pairing credentials or conversation content. The configured token is supplied
//! only in the Authorization header and is never included in an error response.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use phoenix_config::{valid_peer_github_branch, PeerGitHubConfig};
use serde_json::{json, Value};
use url::Url;

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_CARD_BYTES: usize = 256 * 1024;

pub(crate) fn configured(config: &PeerGitHubConfig) -> bool {
    config.repo.as_deref().is_some_and(valid_repository)
}

pub(crate) fn writable(config: &PeerGitHubConfig) -> bool {
    configured(config) && config.token.as_ref().is_some_and(|token| !token.is_empty())
}

pub(crate) async fn list_cards(
    config: &PeerGitHubConfig,
    local_agent_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    if !configured(config) {
        return Ok(Vec::new());
    }
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        list_cards_bounded(config, local_agent_id),
    )
    .await
    .map_err(|_| "GitHub peer discovery exceeded its 20-second limit".to_owned())?
}

async fn list_cards_bounded(
    config: &PeerGitHubConfig,
    local_agent_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    if !(1..=30).contains(&config.request_timeout_seconds) {
        return Err("GitHub rendezvous request timeout must be between 1 and 30 seconds".into());
    }
    let repo = config.repo.as_deref().expect("configured above");
    let owner_repo: Vec<&str> = repo.split('/').collect();
    let directory = safe_relative_path(&config.directory)?;
    let directory_url = contents_url(owner_repo[0], owner_repo[1], &directory, &config.branch)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(
            config.request_timeout_seconds,
        ))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "could not construct the GitHub API client".to_owned())?;
    let listing = github_get(&client, directory_url, config.token.as_ref()).await?;
    let Some(Value::Array(entries)) = listing else {
        return Ok(Vec::new());
    };
    let directory_prefix = format!("{directory}/");
    let mut cards = Vec::new();
    for entry in entries.into_iter().take(256) {
        if entry.get("type").and_then(Value::as_str) != Some("file")
            || !entry
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| name.ends_with(".json"))
        {
            continue;
        }
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Ok(path) = safe_relative_path(path) else {
            continue;
        };
        if !path.starts_with(&directory_prefix) {
            continue;
        }
        let url = contents_url(owner_repo[0], owner_repo[1], &path, &config.branch)?;
        let record = match github_get(&client, url, config.token.as_ref()).await {
            Ok(Some(record)) => record,
            Ok(None) => continue,
            Err(error) => return Err(format!("could not read GitHub peer card {path}: {error}")),
        };
        let Some(content) = record.get("content").and_then(Value::as_str) else {
            continue;
        };
        let compact: String = content
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        if compact.len() > MAX_CARD_BYTES.saturating_mul(2) {
            continue;
        }
        let Ok(bytes) = STANDARD.decode(compact) else {
            continue;
        };
        if bytes.len() > MAX_CARD_BYTES {
            continue;
        }
        let Ok(raw) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if let Some(card) = super::peer_discovery::sanitize_card(&raw, local_agent_id, "github") {
            cards.push(card);
        }
    }
    Ok(cards)
}

async fn github_get(
    client: &reqwest::Client,
    url: Url,
    token: Option<&phoenix_security::Secret>,
) -> Result<Option<Value>, String> {
    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header(
            reqwest::header::USER_AGENT,
            concat!("phoenix/", env!("CARGO_PKG_VERSION")),
        );
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.bearer_auth(token.expose());
    }
    bounded_json(request.send().await.map_err(safe_transport_error)?, true).await
}

pub(crate) async fn publish_card(config: &PeerGitHubConfig, card: &Value) -> Result<Value, String> {
    if !configured(config) {
        return Err(
            "GitHub rendezvous requires peer_network.github.repo in Phoenix configuration".into(),
        );
    }
    let token = config
        .token
        .as_ref()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            "GitHub rendezvous publishing requires peer_network.github.token".to_owned()
        })?;
    if !(1..=30).contains(&config.request_timeout_seconds) {
        return Err("GitHub rendezvous request timeout must be between 1 and 30 seconds".into());
    }

    let repo = config.repo.as_deref().expect("validated above");
    let owner_repo: Vec<&str> = repo.split('/').collect();
    let directory = safe_relative_path(&config.directory)?;
    let agent_id = card
        .get("agent_id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty() && id.len() <= 128)
        .ok_or_else(|| "the local Agent Card has no valid agent_id".to_owned())?;
    let safe_id: String = agent_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let card_path = format!("{directory}/{safe_id}.json");
    let endpoint = contents_url(owner_repo[0], owner_repo[1], &card_path, &config.branch)?;
    let card_bytes =
        serde_json::to_vec(card).map_err(|_| "could not encode the local Agent Card".to_owned())?;
    if card_bytes.len() > MAX_CARD_BYTES {
        return Err("local Agent Card exceeds the 256 KiB GitHub record limit".into());
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(
            config.request_timeout_seconds,
        ))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "could not construct the GitHub API client".to_owned())?;
    let base_request = || {
        client
            .request(reqwest::Method::GET, endpoint.clone())
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header(
                reqwest::header::USER_AGENT,
                concat!("phoenix/", env!("CARGO_PKG_VERSION")),
            )
            .bearer_auth(token.expose())
    };

    let existing = match bounded_json(
        base_request().send().await.map_err(safe_transport_error)?,
        true,
    )
    .await?
    {
        Some(value) => value,
        None => Value::Null,
    };
    let mut payload = json!({
        "message": format!("Publish Phoenix peer card {agent_id}"),
        "content": STANDARD.encode(card_bytes),
        "branch": &config.branch,
    });
    if let Some(sha) = existing.get("sha").and_then(Value::as_str) {
        payload["sha"] = json!(sha);
    }

    let response = client
        .put(endpoint)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header(
            reqwest::header::USER_AGENT,
            concat!("phoenix/", env!("CARGO_PKG_VERSION")),
        )
        .bearer_auth(token.expose())
        .json(&payload)
        .send()
        .await
        .map_err(safe_transport_error)?;
    let result = bounded_json(response, false)
        .await?
        .ok_or_else(|| "GitHub accepted the request without a JSON result".to_owned())?;

    Ok(json!({
        "path": result.get("content").and_then(|content| content.get("path")),
        "sha": result.get("content").and_then(|content| content.get("sha")),
        "html_url": result.get("content").and_then(|content| content.get("html_url")),
        "commit_sha": result.get("commit").and_then(|commit| commit.get("sha")),
        "repository": repo,
        "branch": &config.branch,
    }))
}

fn valid_repository(repository: &str) -> bool {
    let mut parts = repository.split('/');
    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
            })
    };
    parts.next().is_some_and(|part| valid_part(part))
        && parts.next().is_some_and(|part| valid_part(part))
        && parts.next().is_none()
}

fn safe_relative_path(path: &str) -> Result<String, String> {
    let normalized = path.replace('\\', "/");
    if normalized.trim().is_empty()
        || normalized.starts_with('/')
        || normalized
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part.contains(':'))
    {
        return Err("GitHub rendezvous directory must be a safe relative path".into());
    }
    Ok(normalized
        .split('/')
        .filter(|part| *part != ".")
        .collect::<Vec<_>>()
        .join("/"))
}

fn contents_url(owner: &str, repository: &str, path: &str, branch: &str) -> Result<Url, String> {
    if !valid_peer_github_branch(branch) {
        return Err("GitHub rendezvous branch must be a valid non-empty branch name".into());
    }
    let mut url = Url::parse("https://api.github.com/")
        .map_err(|_| "GitHub API URL could not be constructed".to_owned())?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| "GitHub API URL cannot accept path segments".to_owned())?;
        segments.pop_if_empty();
        segments.extend(["repos", owner, repository, "contents"]);
        for segment in path.split('/') {
            segments.push(segment);
        }
    }
    url.query_pairs_mut().append_pair("ref", branch);
    Ok(url)
}

fn safe_transport_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "GitHub API request timed out".into()
    } else if error.is_connect() {
        "GitHub API could not be reached".into()
    } else {
        "GitHub API request failed before a response was received".into()
    }
}

async fn bounded_json(
    mut response: reqwest::Response,
    missing_is_empty: bool,
) -> Result<Option<Value>, String> {
    let status = response.status();
    if missing_is_empty && status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(format!(
            "GitHub Contents API returned HTTP {}",
            status.as_u16()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "could not read the GitHub API response".to_owned())?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err("GitHub API response exceeded the 1 MiB limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| "GitHub API returned invalid JSON".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_and_relative_path_validation_reject_traversal() {
        assert!(valid_repository("phoenix-network/peers"));
        for invalid in ["", "owner", "owner/repo/extra", "../repo/name", "owner/.."] {
            assert!(!valid_repository(invalid), "{invalid} must be rejected");
        }
        assert!(safe_relative_path(".alpha-network/peers").is_ok());
        for invalid in ["", "/absolute/path", "peers/../secrets", "C:/secrets"] {
            assert!(
                safe_relative_path(invalid).is_err(),
                "{invalid} must be rejected"
            );
        }
    }

    #[test]
    fn contents_url_encodes_path_segments_and_branch() {
        let url =
            contents_url("owner", "peer-repo", "peer cards/agent.json", "release/v1").unwrap();
        assert_eq!(url.host_str(), Some("api.github.com"));
        assert!(url.path().contains("peer%20cards/agent.json"));
        assert_eq!(
            url.query_pairs().find(|(key, _)| key == "ref").unwrap().1,
            "release/v1"
        );
    }
}
