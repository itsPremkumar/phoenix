use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;

const ALLOWED_HOSTS: &[&str] = &["github.com", "objects.githubusercontent.com"];

pub(crate) const FETCH_ATTEMPTS: u32 = 3;

pub(crate) const FETCH_BACKOFF: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VerifyFailure {
    Transient(String),
    Integrity(String),
}

impl VerifyFailure {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Transient(m) | Self::Integrity(m) => m,
        }
    }

    pub(crate) fn is_transient(&self) -> bool {
        matches!(self, Self::Transient(_))
    }
}

pub(crate) fn failure_message(failure: &VerifyFailure) -> String {
    match failure {
        VerifyFailure::Transient(msg) => format!(
            "Could not verify the download: {msg}. Nothing was changed, run /evolve again to retry."
        ),
        VerifyFailure::Integrity(msg) => {
            format!("Refusing to update: {msg}. Build from source instead.")
        }
    }
}

pub(crate) async fn get_with_retry(
    client: &reqwest::Client,
    url: &str,
) -> Result<reqwest::Response, String> {
    let mut last = String::new();
    for attempt in 1..=FETCH_ATTEMPTS {
        match client.get(url).send().await {
            Ok(resp)
                if resp.status().is_server_error()
                    || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS =>
            {
                last = format!("HTTP {}", resp.status());
            }
            Ok(resp) => return Ok(resp),
            Err(e) => last = e.to_string(),
        }
        if attempt < FETCH_ATTEMPTS {
            tokio::time::sleep(FETCH_BACKOFF).await;
        }
    }
    Err(format!(
        "request failed after {FETCH_ATTEMPTS} attempts (last error: {last})"
    ))
}

pub(crate) fn is_allowed_download_host(url: &str) -> bool {
    is_allowed_download_host_with(url, ALLOWED_HOSTS)
}

pub(crate) fn is_allowed_download_host_with(url: &str, allowed: &[&str]) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_ok = allowed
        .iter()
        .any(|a| host == *a || host.ends_with(&format!(".{a}")));
    if !host_ok {
        return false;
    }
    parsed.scheme() == "https" || is_loopback_host(host)
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]"
}

fn sha256sums_url(release: &Value) -> Option<String> {
    release["assets"].as_array()?.iter().find_map(|a| {
        if a["name"].as_str()? == "SHA256SUMS" {
            a["browser_download_url"].as_str().map(String::from)
        } else {
            None
        }
    })
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub(crate) fn expected_digest(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hex = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) && name == asset_name {
            return Some(hex.to_ascii_lowercase());
        }
    }
    None
}

pub(super) async fn verify_asset_checksum(
    client: &reqwest::Client,
    release: &Value,
    asset_name: &str,
    archive_bytes: &[u8],
) -> Result<(), VerifyFailure> {
    verify_asset_checksum_with_hosts(client, release, asset_name, archive_bytes, ALLOWED_HOSTS)
        .await
}

pub(crate) async fn verify_asset_checksum_with_hosts(
    client: &reqwest::Client,
    release: &Value,
    asset_name: &str,
    archive_bytes: &[u8],
    allowed_hosts: &[&str],
) -> Result<(), VerifyFailure> {
    let sums_url = sha256sums_url(release).ok_or_else(|| {
        VerifyFailure::Integrity(
            "release publishes no SHA256SUMS asset; refusing to swap an unverified binary (OC-03)"
                .to_string(),
        )
    })?;
    if !is_allowed_download_host_with(&sums_url, allowed_hosts) {
        return Err(VerifyFailure::Integrity(format!(
            "SHA256SUMS is served from an unexpected host, refusing: {sums_url}"
        )));
    }

    let response = get_with_retry(client, &sums_url)
        .await
        .map_err(VerifyFailure::Transient)?;
    let sums_text = response
        .error_for_status()
        .map_err(|e| {
            VerifyFailure::Integrity(format!("SHA256SUMS fetch returned an error status: {e}"))
        })?
        .text()
        .await
        .map_err(|e| VerifyFailure::Transient(format!("failed to read SHA256SUMS body: {e}")))?;

    let expected = expected_digest(&sums_text, asset_name).ok_or_else(|| {
        VerifyFailure::Integrity(format!(
            "SHA256SUMS has no entry for {asset_name}; refusing to swap (OC-03)"
        ))
    })?;

    let actual = hex_sha256(archive_bytes);
    if actual == expected {
        Ok(())
    } else {
        Err(VerifyFailure::Integrity(format!(
            "checksum mismatch for {asset_name}: SHA256SUMS says {expected}, downloaded asset is \
             {actual}; refusing to swap (OC-03)"
        )))
    }
}

pub(crate) fn asset_basename(url: &str) -> Option<String> {
    url.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(super) fn running_as_root() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}
