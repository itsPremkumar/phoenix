use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::tools::brain_file_safety;

const TEMPLATE_BASE_URL: &str = "https://raw.githubusercontent.com/opencrabs/opencrabs/main";

const TEMPLATE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const TEMPLATE_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

const TEMPLATE_MAX_ATTEMPTS: u8 = 2;

fn template_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(TEMPLATE_CONNECT_TIMEOUT)
        .timeout(TEMPLATE_REQUEST_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to build template sync client: {e}"))
}

macro_rules! md {
    ($name:literal) => {
        TrackedTemplate {
            local: $name,
            upstream: concat!("src/docs/reference/templates/", $name),
            kind: TemplateKind::Markdown,
        }
    };
}

macro_rules! toml_example {
    ($name:literal) => {
        TrackedTemplate {
            local: $name,
            upstream: concat!($name, ".example"),
            kind: TemplateKind::Toml,
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateKind {
    Markdown,
    Toml,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackedTemplate {
    pub local: &'static str,
    pub upstream: &'static str,
    pub kind: TemplateKind,
}

const TRACKED: &[TrackedTemplate] = &[
    md!("AGENTS.md"),
    md!("TOOLS.md"),
    md!("CODE.md"),
    md!("SECURITY.md"),
    md!("BOOT.md"),
    md!("HEARTBEAT.md"),
    toml_example!("usage_pricing.toml"),
    toml_example!("config.toml"),
    toml_example!("commands.toml"),
    toml_example!("tools.toml"),
    toml_example!("rtk_filters.toml"),
];

pub const TRACKED_FOR_TEST: &[TrackedTemplate] = TRACKED;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncState {
    pub last_synced_version: String,
    pub last_sync_date: String,
    pub file_dates: HashMap<String, String>,
    pub file_hashes: HashMap<String, String>,
}

pub fn content_fingerprint(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

impl SyncState {
    pub fn load() -> Self {
        let path = Self::state_path();
        if !path.exists() {
            return Self::default();
        }
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("RSI sync: failed to read state.toml: {e}");
                return Self::default();
            }
        };

        let mut state = Self::default();
        let mut in_files_section = false;
        let mut in_hashes_section = false;

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed == "[files]" {
                in_files_section = true;
                in_hashes_section = false;
                continue;
            }
            if trimmed == "[hashes]" {
                in_hashes_section = true;
                in_files_section = false;
                continue;
            }
            if trimmed.starts_with('[') {
                in_files_section = false;
                in_hashes_section = false;
                continue;
            }

            if let Some((key, value)) = trimmed.split_once('=') {
                let key = key.trim();
                let value = value.trim().trim_matches('"');
                if in_hashes_section {
                    state.file_hashes.insert(key.to_string(), value.to_string());
                } else if in_files_section {
                    state.file_dates.insert(key.to_string(), value.to_string());
                } else if key == "last_synced_version" {
                    state.last_synced_version = value.to_string();
                } else if key == "last_sync_date" {
                    state.last_sync_date = value.to_string();
                }
            }
        }

        state
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::state_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut content = format!(
            "last_synced_version = \"{}\"\nlast_sync_date = \"{}\"\n\n[files]\n",
            self.last_synced_version, self.last_sync_date
        );

        for (file, date) in &self.file_dates {
            content.push_str(&format!("{file} = \"{date}\"\n"));
        }

        content.push_str("\n[hashes]\n");
        for (file, hash) in &self.file_hashes {
            content.push_str(&format!("{file} = \"{hash}\"\n"));
        }

        std::fs::write(&path, content)
    }

    fn state_path() -> PathBuf {
        crate::config::opencrabs_home().join("rsi/state.toml")
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileSyncResult {
    pub filename: String,
    pub synced: bool,
    pub sections_added: usize,
    pub error: Option<String>,
    pub bailed_for_cap: Option<CapBailReport>,
}

pub(crate) fn summarize_sync_failures(results: &[FileSyncResult]) -> Option<String> {
    let mut causes: Vec<&str> = Vec::new();
    let mut files_by_cause: Vec<Vec<&str>> = Vec::new();
    let mut failed = 0usize;

    for result in results {
        let Some(cause) = result.error.as_deref() else {
            continue;
        };
        failed += 1;
        match causes.iter().position(|seen| *seen == cause) {
            Some(idx) => files_by_cause[idx].push(result.filename.as_str()),
            None => {
                causes.push(cause);
                files_by_cause.push(vec![result.filename.as_str()]);
            }
        }
    }

    if failed == 0 {
        return None;
    }

    if failed == 1 {
        return Some(format!("{} failed: {}", files_by_cause[0][0], causes[0]));
    }

    if causes.len() == 1 {
        return Some(format!("all {failed} tracked files failed: {}", causes[0]));
    }

    let clauses: Vec<String> = causes
        .iter()
        .zip(files_by_cause.iter())
        .map(|(cause, files)| format!("{} ({}) failed: {cause}", files.len(), files.join(", ")))
        .collect();
    Some(clauses.join("; "))
}

#[derive(Debug, Clone, Default)]
pub struct CapBailReport {
    pub filename: String,
    pub local_lines: usize,
    pub upstream_lines: usize,
    pub merged_lines: usize,
    pub cap: usize,
    pub top_new_sections: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapBailState {
    Permanent,
    Transient,
}

const CAP_BAIL_BUCKET_LINES: usize = 25;

impl CapBailReport {
    pub fn state(&self) -> CapBailState {
        if self.local_lines > self.cap {
            CapBailState::Permanent
        } else {
            CapBailState::Transient
        }
    }

    pub fn permanent_fingerprint(&self) -> String {
        cap_bail_fingerprint(&self.filename, self.cap, self.local_lines)
    }
}

pub fn cap_bail_fingerprint(filename: &str, cap: usize, local_lines: usize) -> String {
    content_fingerprint(&format!(
        "{filename}|{cap}|{}",
        local_lines / CAP_BAIL_BUCKET_LINES
    ))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CapBailLedger {
    pub emitted_fingerprints: HashMap<String, String>,
}

impl CapBailLedger {
    pub fn load() -> Self {
        let path = Self::ledger_path();
        if !path.exists() {
            return Self::default();
        }
        match std::fs::read_to_string(&path) {
            Ok(c) => Self::parse(&c),
            Err(e) => {
                tracing::warn!(
                    "RSI sync cap-bail ledger: failed to read {}: {e}",
                    path.display()
                );
                Self::default()
            }
        }
    }

    pub(crate) fn parse(content: &str) -> Self {
        let mut emitted_fingerprints = HashMap::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((file, fingerprint)) = trimmed.split_once('=') {
                emitted_fingerprints.insert(
                    file.trim().trim_matches('"').to_string(),
                    fingerprint.trim().trim_matches('"').to_string(),
                );
            }
        }
        Self {
            emitted_fingerprints,
        }
    }

    pub(crate) fn render(&self) -> String {
        let mut out = String::from(
            "# Last-emitted permanent cap-bail fingerprint per file (#1583).\n\
             # Identical fingerprints are suppressed; a changed one re-emits.\n",
        );
        let mut files: Vec<&String> = self.emitted_fingerprints.keys().collect();
        files.sort();
        for file in files {
            out.push_str(&format!(
                "\"{file}\" = \"{}\"\n",
                self.emitted_fingerprints[file]
            ));
        }
        out
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::ledger_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, self.render())
    }

    fn ledger_path() -> PathBuf {
        crate::config::opencrabs_home().join("rsi/cap_bail_state.toml")
    }

    pub fn gate(&mut self, report: &CapBailReport) -> bool {
        let fingerprint = report.permanent_fingerprint();
        if self.emitted_fingerprints.get(&report.filename) == Some(&fingerprint) {
            return false;
        }
        self.emitted_fingerprints
            .insert(report.filename.clone(), fingerprint);
        true
    }
}

pub fn version_changed(state: &SyncState) -> bool {
    state.last_synced_version != crate::VERSION
}

pub fn upstream_changed(state: &SyncState, local_name: &str, upstream_content: &str) -> bool {
    match state.file_hashes.get(local_name) {
        Some(seen) => seen != &content_fingerprint(upstream_content),
        None => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FetchError {
    Transport { detail: String },
    Status { code: u16 },
    Body { detail: String },
}

impl FetchError {
    pub(crate) fn is_retryable(&self) -> bool {
        matches!(self, FetchError::Transport { .. } | FetchError::Body { .. })
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            FetchError::Transport { detail } => format!(
                "could not reach the template host ({detail}) after \
                 {TEMPLATE_MAX_ATTEMPTS} attempts; check the network or proxy, the next \
                 RSI cycle retries"
            ),
            FetchError::Status { code } => format!(
                "upstream answered HTTP {code}; the tracked path is stale, \
                 which needs a code fix rather than a retry"
            ),
            FetchError::Body { detail } => format!(
                "template body did not arrive ({detail}); the next RSI \
                 cycle retries"
            ),
        }
    }
}

pub(crate) fn cause_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = current {
        let text = e.to_string();
        if parts.last() != Some(&text) {
            parts.push(text);
        }
        current = e.source();
    }
    match parts.len() {
        0 => String::new(),
        1 => parts.pop().unwrap_or_default(),
        _ => parts.join(": "),
    }
}

pub(crate) fn classify_send_error(err: &reqwest::Error) -> FetchError {
    if let Some(status) = err.status() {
        return FetchError::Status {
            code: status.as_u16(),
        };
    }
    if err.is_body() {
        return FetchError::Body {
            detail: cause_chain(err),
        };
    }
    FetchError::Transport {
        detail: cause_chain(err),
    }
}

async fn fetch_once(path: &str) -> Result<String, FetchError> {
    let url = format!("{TEMPLATE_BASE_URL}/{path}");
    let client = template_client().map_err(|e| FetchError::Transport { detail: e })?;

    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| classify_send_error(&e))?;

    let status = response.status();
    if !status.is_success() {
        return Err(FetchError::Status {
            code: status.as_u16(),
        });
    }

    response.text().await.map_err(|e| FetchError::Body {
        detail: cause_chain(&e),
    })
}

pub(crate) async fn retry_fetch<F, Fut>(path: &str, mut attempt: F) -> Result<String, FetchError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<String, FetchError>>,
{
    let attempts = TEMPLATE_MAX_ATTEMPTS.max(1);
    let mut tries = 0u8;
    loop {
        tries += 1;
        match attempt().await {
            Ok(body) => return Ok(body),
            Err(err) => {
                if !err.is_retryable() || tries >= attempts {
                    return Err(err);
                }
                tracing::debug!(
                    "RSI sync: {} attempt {}/{} failed, retrying: {}",
                    path,
                    tries,
                    attempts,
                    err.describe()
                );
            }
        }
    }
}

pub(crate) async fn fetch_template(path: &str) -> Result<String, FetchError> {
    retry_fetch(path, || fetch_once(path)).await
}

pub fn extract_new_sections(local: &str, upstream: &str) -> String {
    let local_headers: std::collections::HashSet<String> =
        extract_section_headers(local).into_iter().collect();

    let mut blocks: Vec<(usize, String, Vec<String>)> = Vec::new();
    let mut current_level = 0;
    let mut current_header = String::new();
    let mut current_content = Vec::new();

    for line in upstream.lines() {
        let level = if line.starts_with("## ") {
            2
        } else if line.starts_with("### ") {
            3
        } else {
            0
        };

        if level >= 2 {
            if !current_header.is_empty() {
                blocks.push((
                    current_level,
                    current_header.clone(),
                    current_content.clone(),
                ));
            }
            current_level = level;
            current_header = line.to_string();
            current_content = vec![line.to_string()];
        } else if !current_header.is_empty() {
            current_content.push(line.to_string());
        }
    }
    if !current_header.is_empty() {
        blocks.push((current_level, current_header, current_content));
    }

    let mut new_sections = Vec::new();

    for (level, header, content) in &blocks {
        if *level == 2 {
            if !local_headers.contains(header) {
                new_sections.push(content.join("\n"));
            }
        } else if *level == 3 {
            if !local_headers.contains(header) {
                new_sections.push(content.join("\n"));
            }
        }
    }

    if new_sections.is_empty() {
        String::new()
    } else {
        format!("\n{}\n", new_sections.join("\n\n"))
    }
}

pub(crate) fn extract_section_headers(content: &str) -> Vec<String> {
    content
        .lines()
        .filter(|line| line.starts_with("## ") || line.starts_with("### "))
        .map(|line| line.to_string())
        .collect()
}

fn sync_toml_file(
    local_path: &Path,
    filename: &str,
    local_content: &str,
    upstream_content: &str,
) -> FileSyncResult {
    let (merged, report) =
        match crate::toml_merge::merge_additive(local_content, upstream_content) {
            Ok(v) => v,
            Err(e) => {
                return FileSyncResult {
                    filename: filename.to_string(),
                    synced: false,
                    sections_added: 0,
                    error: Some(format!("{filename}: {e}")),
                    bailed_for_cap: None,
                };
            }
        };

    if report.is_empty() {
        tracing::debug!("RSI sync: {filename} has no new keys, skipping");
        return FileSyncResult {
            filename: filename.to_string(),
            synced: true,
            sections_added: 0,
            error: None,
            bailed_for_cap: None,
        };
    }

    let backup = backups_dir().join(format!("{filename}.bak"));
    if let Err(e) = std::fs::write(&backup, local_content) {
        return FileSyncResult {
            filename: filename.to_string(),
            synced: false,
            sections_added: 0,
            error: Some(format!("{filename}: failed to back up before merge: {e}")),
            bailed_for_cap: None,
        };
    }

    if let Err(e) = std::fs::write(local_path, &merged) {
        return FileSyncResult {
            filename: filename.to_string(),
            synced: false,
            sections_added: 0,
            error: Some(format!("{filename}: failed to write merge: {e}")),
            bailed_for_cap: None,
        };
    }

    tracing::info!(
        "RSI sync: {filename} gained {} key(s): {}",
        report.added.len(),
        report.added.join(", ")
    );
    log_toml_merge_to_improvements(filename, &report);

    FileSyncResult {
        filename: filename.to_string(),
        synced: true,
        sections_added: report.added.len(),
        error: None,
        bailed_for_cap: None,
    }
}

fn log_toml_merge_to_improvements(filename: &str, report: &crate::toml_merge::MergeReport) {
    let path = crate::config::opencrabs_home().join("rsi/improvements.md");
    if let Some(parent) = path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        tracing::warn!("RSI sync: failed to create rsi dir for improvements log: {e}");
        return;
    }
    let entry = format!(
        "\n## {} — {filename} config sync\n\nAdded {} key(s) from the upstream example:\n{}\n",
        chrono::Utc::now().format("%Y-%m-%d %H:%M UTC"),
        report.added.len(),
        report
            .added
            .iter()
            .map(|k| format!("- `{k}`"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(entry.as_bytes()) {
                tracing::warn!("RSI sync: failed to append config merge to improvements: {e}");
            }
        }
        Err(e) => tracing::warn!("RSI sync: failed to open improvements log: {e}"),
    }
}

fn backups_dir() -> PathBuf {
    crate::config::opencrabs_home().join("rsi/backups")
}

fn ensure_backups_dir() -> std::io::Result<()> {
    std::fs::create_dir_all(backups_dir())
}

pub async fn sync_templates() -> Vec<FileSyncResult> {
    let home = crate::config::opencrabs_home();
    let mut state = SyncState::load();

    if version_changed(&state) {
        tracing::info!(
            "RSI sync: version changed from {} to {}.",
            state.last_synced_version,
            crate::VERSION
        );
    }

    if let Err(e) = ensure_backups_dir() {
        tracing::warn!("RSI sync: failed to create backups dir: {e}");
        return vec![FileSyncResult {
            filename: "_setup".to_string(),
            synced: false,
            sections_added: 0,
            error: Some(format!("Failed to create backups dir: {e}")),
            bailed_for_cap: None,
        }];
    }

    let mut results = Vec::new();
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    seed_missing_templates_if_blank(&home);

    for tracked in TRACKED {
        let local_path = home.join(tracked.local);

        if !local_path.exists() {
            tracing::debug!(
                "RSI sync: {} does not exist locally, skipping",
                tracked.local
            );
            continue;
        }

        let upstream = fetch_template(tracked.upstream).await;

        let result = sync_single_file(&local_path, tracked, &upstream, &now);
        if result.synced {
            state
                .file_dates
                .insert(tracked.local.to_string(), now.clone());
            if let Ok(ref content) = upstream {
                state
                    .file_hashes
                    .insert(tracked.local.to_string(), content_fingerprint(content));
            }
        }
        results.push(result);
    }

    state.last_synced_version = crate::VERSION.to_string();
    state.last_sync_date = now;
    if let Err(e) = state.save() {
        tracing::warn!("RSI sync: failed to save state.toml: {e}");
    }

    results
}

fn seed_missing_templates_if_blank(home: &std::path::Path) {
    const CORE: &[&str] = &[
        "SOUL.md",
        "USER.md",
        "AGENTS.md",
        "TOOLS.md",
        "MEMORY.md",
        "CODE.md",
        "SECURITY.md",
    ];
    let missing = CORE.iter().filter(|f| !home.join(f).exists()).count();
    if missing * 2 <= CORE.len() {
        return;
    }
    tracing::info!(
        "RSI sync: home '{}' is missing {}/{} core brain files — re-seeding from templates",
        home.display(),
        missing,
        CORE.len(),
    );
    crate::config::profile::seed_brain_templates(home);
}

pub fn top_new_sections_by_size_for_test(new_sections: &str, n: usize) -> Vec<String> {
    top_new_sections_by_size(new_sections, n)
}

fn top_new_sections_by_size(new_sections: &str, n: usize) -> Vec<String> {
    let mut by_header: Vec<(String, usize)> = Vec::new();
    let mut current_header: Option<String> = None;
    let mut current_count: usize = 0;
    for line in new_sections.lines() {
        if line.starts_with("## ") {
            if let Some(h) = current_header.take() {
                by_header.push((h, current_count));
            }
            current_header = Some(line.to_string());
            current_count = 1;
        } else if current_header.is_some() {
            current_count += 1;
        }
    }
    if let Some(h) = current_header {
        by_header.push((h, current_count));
    }
    by_header.sort_by_key(|b| std::cmp::Reverse(b.1));
    by_header
        .into_iter()
        .take(n)
        .map(|(h, c)| format!("{h} ({c} lines)"))
        .collect()
}

pub(crate) fn cap_bail_entry(report: &CapBailReport) -> String {
    let top_list = if report.top_new_sections.is_empty() {
        "(none detected)".to_string()
    } else {
        report
            .top_new_sections
            .iter()
            .map(|s| format!("  - {s}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match report.state() {
        CapBailState::Transient => format!(
            "\n## [Bailed] Sync cap exceeded for {filename}\n\n\
             **Date:** {date}\n\
             **Cap:** {cap} lines\n\
             **Local file size:** {local} lines\n\
             **Upstream template size:** {upstream} lines\n\
             **Merged would be:** {merged} lines\n\
             **Top new sections that would have been added:**\n{top}\n\n\
             To resolve: raise `[brain.caps].{filename}` in config.toml, prune \
             the file, or add the offending headers to your `rsi/pruned.toml`.\n",
            filename = report.filename,
            date = chrono::Utc::now().format("%Y-%m-%d %H:%M UTC"),
            cap = report.cap,
            local = report.local_lines,
            upstream = report.upstream_lines,
            merged = report.merged_lines,
            top = top_list,
        ),
        CapBailState::Permanent => format!(
            "\n## [Bailed] Sync permanently capped for {filename}\n\n\
             **Date:** {date}\n\
             **Cap:** {cap} lines\n\
             **Local file size:** {local} lines — over the cap on its own\n\
             **Upstream template size:** {upstream} lines\n\
             **Merged would be:** {merged} lines\n\
             **Top new sections withheld:**\n{top}\n\n\
             {filename} is over the cap on its own: no merge can fit under \
             {cap} lines, so template sync cannot fix this and upstream \
             sections stay withheld until the cap or the file changes.\n\n\
             To resolve (either):\n\
             - raise `[brain.caps].{filename}` in config.toml, or\n\
             - run an owner-approved cleanup pass (`write_opencrabs_file` with \
             `cleanup_intent`, or a `/compact`-style prune) to bring the file \
             back under the cap.\n\n\
             Pruning upstream headers in `rsi/pruned.toml` will NOT unstick \
             this — the local file alone is over the cap.\n\n\
             (Reported once per state change — file size bucket + cap — not \
             on every sync cycle.)\n",
            filename = report.filename,
            date = chrono::Utc::now().format("%Y-%m-%d %H:%M UTC"),
            cap = report.cap,
            local = report.local_lines,
            upstream = report.upstream_lines,
            merged = report.merged_lines,
            top = top_list,
        ),
    }
}

fn log_cap_bail_to_improvements(report: &CapBailReport) {
    let home = crate::config::opencrabs_home();
    let improvements_path = home.join("rsi/improvements.md");
    if let Some(parent) = improvements_path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        tracing::warn!("RSI sync cap-bail: failed to create rsi dir for improvements log: {e}");
        return;
    }
    let entry = cap_bail_entry(report);
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&improvements_path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(entry.as_bytes()) {
                tracing::warn!("RSI sync cap-bail: failed to append entry to improvements.md: {e}");
            }
        }
        Err(e) => {
            tracing::warn!("RSI sync cap-bail: failed to open improvements.md for append: {e}");
        }
    }
}

fn sync_single_file(
    local_path: &Path,
    tracked: &TrackedTemplate,
    upstream: &Result<String, FetchError>,
    _timestamp: &str,
) -> FileSyncResult {
    let filename = tracked.local;
    let local_content = match std::fs::read_to_string(local_path) {
        Ok(c) => c,
        Err(e) => {
            return FileSyncResult {
                filename: filename.to_string(),
                synced: false,
                sections_added: 0,
                error: Some(format!("Failed to read local {filename}: {e}")),
                bailed_for_cap: None,
            };
        }
    };

    let upstream_content = match upstream {
        Ok(c) => c,
        Err(e) => {
            return FileSyncResult {
                filename: filename.to_string(),
                synced: false,
                sections_added: 0,
                error: Some(e.describe()),
                bailed_for_cap: None,
            };
        }
    };

    {
        let state = SyncState::load();
        if !upstream_changed(&state, filename, upstream_content) {
            return FileSyncResult {
                filename: filename.to_string(),
                synced: true,
                sections_added: 0,
                error: None,
                bailed_for_cap: None,
            };
        }
    }

    if tracked.kind == TemplateKind::Toml {
        return sync_toml_file(local_path, filename, &local_content, upstream_content);
    }

    let new_sections = extract_new_sections(&local_content, upstream_content);
    if new_sections.trim().is_empty() {
        tracing::info!("RSI sync: {filename} has no new sections, skipping");
        return FileSyncResult {
            filename: filename.to_string(),
            synced: true,
            sections_added: 0,
            error: None,
            bailed_for_cap: None,
        };
    }

    let pruned_state = crate::rsi_pruned::PrunedState::load();
    let new_sections =
        crate::rsi_pruned::filter_pruned_sections(&new_sections, &pruned_state, filename);
    if new_sections.trim().is_empty() {
        tracing::info!("RSI sync: {filename} — all new sections were pruned by user, skipping");
        return FileSyncResult {
            filename: filename.to_string(),
            synced: true,
            sections_added: 0,
            error: None,
            bailed_for_cap: None,
        };
    }

    let sections_count = new_sections
        .lines()
        .filter(|l| l.starts_with("## "))
        .count();

    let brain_cfg = crate::config::Config::current().brain.clone();
    let cap = brain_cfg.cap_for(filename);
    let merged_line_count = local_content.lines().count() + new_sections.lines().count();
    if merged_line_count > cap {
        let report = CapBailReport {
            filename: filename.to_string(),
            local_lines: local_content.lines().count(),
            upstream_lines: upstream_content.lines().count(),
            merged_lines: merged_line_count,
            cap,
            top_new_sections: top_new_sections_by_size(&new_sections, 3),
        };
        if report.state() == CapBailState::Permanent {
            let mut ledger = CapBailLedger::load();
            if ledger.gate(&report) {
                tracing::warn!(
                    "RSI sync: {filename} BAILED — local file is {local} lines, over \
                     the {cap}-line cap on its own. Sync cannot help; raise \
                     [brain.caps].{filename} or run an owner-approved cleanup pass. \
                     Identical bails are suppressed until the state changes.",
                    local = report.local_lines,
                    cap = report.cap,
                );
                log_cap_bail_to_improvements(&report);
                if let Err(e) = ledger.save() {
                    tracing::warn!(
                        "RSI sync cap-bail: failed to persist dedup ledger: {e} \
                         (the permanent bail will re-emit next cycle)"
                    );
                }
            } else {
                tracing::debug!(
                    "RSI sync: {filename} still permanently over the {}-line cap \
                     (state fingerprint unchanged) — duplicate bail suppressed",
                    report.cap
                );
            }
        } else {
            tracing::warn!(
                "RSI sync: {filename} BAILED — merged would be {merged} lines, cap is {cap}. \
                 Top new sections: {top:?}. Raise [brain.caps].{filename} or prune sections.",
                merged = report.merged_lines,
                cap = report.cap,
                top = report.top_new_sections,
            );
            log_cap_bail_to_improvements(&report);
        }
        return FileSyncResult {
            filename: filename.to_string(),
            synced: false,
            sections_added: 0,
            error: None,
            bailed_for_cap: Some(report),
        };
    }

    match brain_file_safety::backup_before_write(local_path) {
        Ok(Some(backup_path)) => {
            tracing::info!(
                "RSI sync: backed up {filename} to {}",
                backup_path.display()
            );
        }
        Ok(None) => {
            tracing::debug!("RSI sync: {filename} has no existing backup (file is new)");
        }
        Err(e) => {
            tracing::warn!("RSI sync: failed to backup {filename}: {e}");
        }
    }

    let updated = format!("{}{}", local_content, new_sections);

    if updated.trim().is_empty() {
        return FileSyncResult {
            filename: filename.to_string(),
            synced: false,
            sections_added: 0,
            error: Some("Sanity check failed: merged content is empty".to_string()),
            bailed_for_cap: None,
        };
    }

    if let Err(e) = std::fs::write(local_path, &updated) {
        return FileSyncResult {
            filename: filename.to_string(),
            synced: false,
            sections_added: 0,
            error: Some(format!("Failed to write {filename}: {e}")),
            bailed_for_cap: None,
        };
    }

    let home = crate::config::opencrabs_home();
    let improvements_path = home.join("rsi/improvements.md");
    let entry = format!(
        "\n## [Synced] Upstream template sync for {filename}\n\n\
         **Date:** {}\n\
         **Version:** {}\n\
         **Sections added:** {sections_count}\n\
         **Status:** Applied (upstream sync)\n",
        chrono::Utc::now().format("%Y-%m-%d %H:%M UTC"),
        crate::VERSION,
    );
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&improvements_path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(entry.as_bytes()) {
                tracing::warn!(
                    "RSI sync: failed to append synced-entry for {filename} to improvements.md: {e}"
                );
            }
        }
        Err(e) => {
            tracing::warn!(
                "RSI sync: failed to open improvements.md for synced-entry append on {filename}: {e}"
            );
        }
    }

    tracing::info!(
        "RSI sync: synced {filename} (+{sections_count} sections from upstream v{})",
        crate::VERSION
    );

    FileSyncResult {
        filename: filename.to_string(),
        synced: true,
        sections_added: sections_count,
        error: None,
        bailed_for_cap: None,
    }
}
