use crate::discover_skills;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use thiserror::Error;

const MAX_SKILL_BYTES: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("invalid skill name")]
    InvalidName,
    #[error("skill `{0}` already exists")]
    AlreadyExists(String),
    #[error("skill `{0}` was not found")]
    NotFound(String),
    #[error("skill `{0}` is pinned; unpin it before archiving")]
    Pinned(String),
    #[error("skill `{0}` is not marked agent-managed; adopt it before pinning or archiving")]
    NotAgentManaged(String),
    #[error("skill changed since it was read; reload it and retry")]
    StaleVersion,
    #[error("invalid SKILL.md: {0}")]
    InvalidContent(String),
    #[error("archive entry `{0}` was not found")]
    ArchiveNotFound(String),
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("state file is invalid: {0}")]
    State(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedSkill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub sha256: String,
    pub pinned: bool,
    pub agent_created: bool,
    pub use_count: u64,
    pub last_used: Option<DateTime<Utc>>,
    pub modified_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct LibraryState {
    #[serde(default)]
    skills: BTreeMap<String, SkillState>,
    #[serde(default)]
    archives: BTreeMap<String, ArchiveState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SkillState {
    agent_created: bool,
    pinned: bool,
    use_count: u64,
    last_used: Option<DateTime<Utc>>,
    modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArchiveState {
    name: String,
    archived_at: DateTime<Utc>,
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum PendingAction {
    Create {
        name: String,
        content: String,
        project: bool,
    },
    Update {
        name: String,
        content: String,
        expected_sha256: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingSkillChange {
    pub id: String,
    pub action: String,
    pub name: String,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingEnvelope {
    metadata: PendingSkillChange,
    change: PendingAction,
}

#[derive(Debug, Clone)]
pub struct SkillLibrary {
    user_root: PathBuf,
    project_root: Option<PathBuf>,
}

impl SkillLibrary {
    pub fn new(user_root: impl Into<PathBuf>, project_root: Option<PathBuf>) -> Self {
        Self {
            user_root: user_root.into(),
            project_root,
        }
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "public API; dropping Option ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn user_root(&self) -> Option<&Path> {
        Some(self.user_root.as_path())
    }

    #[must_use]
    pub fn project_root(&self) -> Option<&Path> {
        self.project_root.as_deref()
    }

    /// # Errors
    ///
    /// Returns an error when a skill directory or its state file cannot be read.
    pub fn list(&self) -> Result<Vec<ManagedSkill>, LibraryError> {
        let mut result = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for root in self.roots() {
            let state = read_state(root)?;
            for skill in discover_skills(&[root.to_path_buf()]) {
                if !seen.insert(skill.name.clone()) {
                    continue;
                }
                let path = fs::canonicalize(&skill.path)?;
                if !path.starts_with(fs::canonicalize(root)?) {
                    continue;
                }
                let content = fs::read(&path)?;
                let meta = state.skills.get(&skill.name).cloned().unwrap_or_default();
                let modified_at = meta
                    .modified_at
                    .or_else(|| {
                        fs::metadata(&path)
                            .ok()?
                            .modified()
                            .ok()
                            .map(DateTime::<Utc>::from)
                    })
                    .unwrap_or_else(Utc::now);
                result.push(ManagedSkill {
                    name: skill.name,
                    description: skill.description,
                    path,
                    sha256: hash(&content),
                    pinned: meta.pinned,
                    agent_created: meta.agent_created,
                    use_count: meta.use_count,
                    last_used: meta.last_used,
                    modified_at,
                });
            }
        }
        result.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(result)
    }

    /// # Errors
    ///
    /// Returns an error when the name or content is invalid, the skill already
    /// exists, or it cannot be written.
    pub fn create(
        &self,
        name: &str,
        content: &str,
        project: bool,
    ) -> Result<ManagedSkill, LibraryError> {
        validate_name(name)?;
        validate_content(content, name)?;
        let root = self.target_root(project)?;
        fs::create_dir_all(root)?;
        let root = fs::canonicalize(root)?;
        let dir = root.join(name);
        if self
            .roots()
            .iter()
            .any(|candidate| candidate.join(name).exists())
        {
            return Err(LibraryError::AlreadyExists(name.into()));
        }
        if dir.exists() {
            return Err(LibraryError::AlreadyExists(name.into()));
        }
        fs::create_dir(&dir)?;
        let file = dir.join("SKILL.md");
        if let Err(error) = fs::write(&file, content) {
            drop(fs::remove_dir_all(&dir));
            return Err(error.into());
        }
        let mut state = read_state(&root)?;
        state.skills.insert(
            name.into(),
            SkillState {
                agent_created: true,
                modified_at: Some(Utc::now()),
                ..Default::default()
            },
        );
        write_state(&root, &state)?;
        self.list()?
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| LibraryError::NotFound(name.into()))
    }

    /// # Errors
    ///
    /// Returns an error when the name or content is invalid, the skill already
    /// exists, or the proposal cannot be written.
    pub fn stage_create(
        &self,
        name: &str,
        content: &str,
        project: bool,
        reason: &str,
    ) -> Result<PendingSkillChange, LibraryError> {
        validate_name(name)?;
        validate_content(content, name)?;
        if self.roots().iter().any(|root| root.join(name).exists()) {
            return Err(LibraryError::AlreadyExists(name.into()));
        }
        self.write_pending(
            PendingAction::Create {
                name: name.into(),
                content: content.into(),
                project,
            },
            reason,
        )
    }

    /// # Errors
    ///
    /// Returns an error when the name or content is invalid, the skill is
    /// missing, or its hash changed since it was read.
    pub fn stage_update(
        &self,
        name: &str,
        content: &str,
        expected_sha256: &str,
        reason: &str,
    ) -> Result<PendingSkillChange, LibraryError> {
        validate_name(name)?;
        validate_content(content, name)?;
        let (_, file) = self.find_file(name)?;
        if hash(&fs::read(file)?) != expected_sha256 {
            return Err(LibraryError::StaleVersion);
        }
        self.write_pending(
            PendingAction::Update {
                name: name.into(),
                content: content.into(),
                expected_sha256: expected_sha256.into(),
            },
            reason,
        )
    }

    fn write_pending(
        &self,
        change: PendingAction,
        reason: &str,
    ) -> Result<PendingSkillChange, LibraryError> {
        let (action, name) = match &change {
            PendingAction::Create { name, .. } => ("create", name.clone()),
            PendingAction::Update { name, .. } => ("update", name.clone()),
        };
        let project = matches!(&change, PendingAction::Create { project: true, .. });
        let root = if project {
            self.project_root
                .as_deref()
                .ok_or(LibraryError::InvalidName)?
        } else {
            &self.user_root
        };
        fs::create_dir_all(root)?;
        let root = fs::canonicalize(root)?;
        let pending_dir = root.join(".pending");
        fs::create_dir_all(&pending_dir)?;
        if !fs::canonicalize(&pending_dir)?.starts_with(&root) {
            return Err(LibraryError::InvalidName);
        }
        let metadata = PendingSkillChange {
            id: uuid::Uuid::now_v7().to_string(),
            action: action.into(),
            name,
            reason: reason.chars().take(1000).collect(),
            created_at: Utc::now(),
        };
        let envelope = PendingEnvelope {
            metadata: metadata.clone(),
            change,
        };
        let bytes =
            serde_json::to_vec(&envelope).map_err(|e| LibraryError::State(e.to_string()))?;
        atomic_write(&pending_dir.join(format!("{}.json", metadata.id)), &bytes)?;
        Ok(metadata)
    }

    /// # Errors
    ///
    /// Returns an error when a pending directory or a proposal inside it
    /// cannot be read or parsed.
    pub fn pending(&self) -> Result<Vec<PendingSkillChange>, LibraryError> {
        let mut result = Vec::new();
        for root in self.roots() {
            let dir = root.join(".pending");
            let entries = match fs::read_dir(dir) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|v| v.to_str()) != Some("json") {
                    continue;
                }
                let bytes = fs::read(&path)?;
                if bytes.len() > MAX_SKILL_BYTES + 4096 {
                    return Err(LibraryError::State(format!(
                        "pending proposal {} exceeds the size limit",
                        path.display()
                    )));
                }
                let envelope: PendingEnvelope =
                    serde_json::from_slice(&bytes).map_err(|error| {
                        LibraryError::State(format!(
                            "pending proposal {} is invalid: {error}",
                            path.display()
                        ))
                    })?;
                result.push(envelope.metadata);
            }
        }
        result.sort_by_key(|item| item.created_at);
        Ok(result)
    }

    /// # Errors
    ///
    /// Returns an error when the proposal is unknown or its change cannot be
    /// applied.
    pub fn approve_pending(&self, id: &str) -> Result<ManagedSkill, LibraryError> {
        validate_name(id)?;
        for root in self.roots() {
            let path = root.join(".pending").join(format!("{id}.json"));
            if !path.is_file() {
                continue;
            }
            let canonical = fs::canonicalize(&path)?;
            let pending_root = fs::canonicalize(root.join(".pending"))?;
            if !canonical.starts_with(pending_root) {
                return Err(LibraryError::InvalidName);
            }
            let bytes = fs::read(&canonical)?;
            if bytes.len() > MAX_SKILL_BYTES + 4096 {
                return Err(LibraryError::State(
                    "pending proposal exceeds size limit".into(),
                ));
            }
            let envelope: PendingEnvelope =
                serde_json::from_slice(&bytes).map_err(|e| LibraryError::State(e.to_string()))?;
            let result = match envelope.change {
                PendingAction::Create {
                    name,
                    content,
                    project,
                } => self.create(&name, &content, project),
                PendingAction::Update {
                    name,
                    content,
                    expected_sha256,
                } => self.update(&name, &content, &expected_sha256),
            }?;
            fs::remove_file(canonical)?;
            return Ok(result);
        }
        Err(LibraryError::NotFound(format!("pending proposal {id}")))
    }

    /// # Errors
    ///
    /// Returns an error when the proposal is unknown or cannot be removed.
    pub fn reject_pending(&self, id: &str) -> Result<(), LibraryError> {
        validate_name(id)?;
        for root in self.roots() {
            let path = root.join(".pending").join(format!("{id}.json"));
            if !path.is_file() {
                continue;
            }
            let canonical = fs::canonicalize(&path)?;
            let pending_root = fs::canonicalize(root.join(".pending"))?;
            if !canonical.starts_with(pending_root) {
                return Err(LibraryError::InvalidName);
            }
            fs::remove_file(canonical)?;
            return Ok(());
        }
        Err(LibraryError::NotFound(format!("pending proposal {id}")))
    }

    /// # Errors
    ///
    /// Returns an error when the name or content is invalid, the skill is
    /// missing, or its hash changed since it was read.
    pub fn update(
        &self,
        name: &str,
        content: &str,
        expected_sha256: &str,
    ) -> Result<ManagedSkill, LibraryError> {
        validate_name(name)?;
        validate_content(content, name)?;
        let (root, file) = self.find_file(name)?;
        let current = fs::read(&file)?;
        if hash(&current) != expected_sha256 {
            return Err(LibraryError::StaleVersion);
        }
        atomic_write(&file, content.as_bytes())?;
        let mut state = read_state(&root)?;
        state.skills.entry(name.into()).or_default().modified_at = Some(Utc::now());
        write_state(&root, &state)?;
        self.list()?
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| LibraryError::NotFound(name.into()))
    }

    /// # Errors
    ///
    /// Returns an error when the skill is missing or its state cannot be written.
    pub fn record_use(&self, name: &str) -> Result<(), LibraryError> {
        validate_name(name)?;
        let (root, _) = self.find_file(name)?;
        let mut state = read_state(&root)?;
        let meta = state.skills.entry(name.into()).or_default();
        meta.use_count = meta.use_count.saturating_add(1);
        meta.last_used = Some(Utc::now());
        write_state(&root, &state)
    }

    /// # Errors
    ///
    /// Returns an error when the skill is missing, not agent-managed, or its
    /// state cannot be written.
    pub fn set_pinned(&self, name: &str, pinned: bool) -> Result<(), LibraryError> {
        let (root, _) = self.find_file(name)?;
        let mut state = read_state(&root)?;
        let meta = state.skills.entry(name.into()).or_default();
        if !meta.agent_created {
            return Err(LibraryError::NotAgentManaged(name.into()));
        }
        meta.pinned = pinned;
        write_state(&root, &state)
    }

    /// # Errors
    ///
    /// Returns an error when the skill is missing or its state cannot be written.
    pub fn adopt(&self, name: &str) -> Result<(), LibraryError> {
        let (root, _) = self.find_file(name)?;
        let mut state = read_state(&root)?;
        state.skills.entry(name.into()).or_default().agent_created = true;
        write_state(&root, &state)
    }

    /// Names this library's ledger knows, including skills whose `SKILL.md`
    /// no longer exists on disk. A recorded name absent from [`Self::list`] is
    /// a missing skill, not an absent one.
    ///
    /// # Errors
    ///
    /// Returns an error when a state file cannot be read.
    pub fn recorded_names(&self) -> Result<BTreeSet<String>, LibraryError> {
        let mut names = BTreeSet::new();
        for root in self.roots() {
            names.extend(read_state(root)?.skills.into_keys());
        }
        Ok(names)
    }

    /// # Errors
    ///
    /// Returns an error when the skill is missing, not agent-managed, pinned, or
    /// cannot be moved into the archive.
    pub fn archive(&self, name: &str) -> Result<String, LibraryError> {
        self.archive_with(name, true)
    }

    /// Archive `name` even when the agent did not create it.
    ///
    /// A per-bot workspace owns every skill under its root, so the
    /// agent-managed gate that protects the shared library does not apply
    /// there; pinned skills are still refused.
    ///
    /// # Errors
    ///
    /// Returns an error when the skill is missing, pinned, or cannot be moved
    /// into the archive.
    pub fn archive_owned(&self, name: &str) -> Result<String, LibraryError> {
        self.archive_with(name, false)
    }

    fn archive_with(&self, name: &str, require_managed: bool) -> Result<String, LibraryError> {
        let (root, file) = self.find_file(name)?;
        let mut state = read_state(&root)?;
        if require_managed && !state.skills.get(name).is_some_and(|s| s.agent_created) {
            return Err(LibraryError::NotAgentManaged(name.into()));
        }
        if state.skills.get(name).is_some_and(|s| s.pinned) {
            return Err(LibraryError::Pinned(name.into()));
        }
        let id = format!(
            "{}-{}",
            Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
            &hash(name.as_bytes())[..8]
        );
        let archive_root = root.join(".archive");
        fs::create_dir_all(&archive_root)?;
        let canonical_root = fs::canonicalize(&root)?;
        if !fs::canonicalize(&archive_root)?.starts_with(&canonical_root) {
            return Err(LibraryError::InvalidName);
        }
        let target = archive_root.join(&id).join(name);
        fs::create_dir_all(&target)?;
        if !fs::canonicalize(&target)?.starts_with(&canonical_root) {
            return Err(LibraryError::InvalidName);
        }
        let dest = target.join("SKILL.md");
        fs::rename(&file, &dest)?;
        if let Some(parent) = file.parent() {
            drop(fs::remove_dir(parent));
        }
        state.skills.remove(name);
        state.archives.insert(
            id.clone(),
            ArchiveState {
                name: name.into(),
                archived_at: Utc::now(),
                path: PathBuf::from(".archive")
                    .join(&id)
                    .join(name)
                    .join("SKILL.md"),
            },
        );
        if let Err(error) = write_state(&root, &state) {
            if let Some(parent) = file.parent() {
                drop(fs::create_dir_all(parent));
            }
            drop(fs::rename(&dest, &file));
            return Err(error);
        }
        Ok(id)
    }

    /// # Errors
    ///
    /// Returns an error when the archive entry is unknown or cannot be restored.
    pub fn restore(&self, id: &str) -> Result<String, LibraryError> {
        validate_archive_id(id)?;
        for root in self.roots() {
            let mut state = read_state(root)?;
            let Some(archive) = state.archives.get(id).cloned() else {
                continue;
            };
            let source = root.join(&archive.path);
            let canonical =
                fs::canonicalize(&source).map_err(|_| LibraryError::ArchiveNotFound(id.into()))?;
            let archive_root = fs::canonicalize(root.join(".archive"))?;
            if !canonical.starts_with(archive_root) {
                return Err(LibraryError::InvalidName);
            }
            let target = root.join(&archive.name);
            if target.exists() {
                return Err(LibraryError::AlreadyExists(archive.name));
            }
            fs::create_dir_all(&target)?;
            fs::rename(&source, target.join("SKILL.md"))?;
            if let Some(parent) = source.parent() {
                drop(fs::remove_dir(parent));
            }
            state.archives.remove(id);
            state.skills.insert(
                archive.name.clone(),
                SkillState {
                    agent_created: true,
                    modified_at: Some(Utc::now()),
                    ..Default::default()
                },
            );
            if let Err(error) = write_state(root, &state) {
                drop(fs::create_dir_all(source.parent().unwrap_or(root)));
                drop(fs::rename(target.join("SKILL.md"), &source));
                return Err(error);
            }
            return Ok(archive.name);
        }
        Err(LibraryError::ArchiveNotFound(id.into()))
    }

    /// # Errors
    ///
    /// Returns an error when the listing or an archive operation fails.
    pub fn archive_stale(
        &self,
        stale_after: Duration,
        now: DateTime<Utc>,
    ) -> Result<Vec<(String, String)>, LibraryError> {
        let stale: Vec<_> = self
            .list()?
            .into_iter()
            .filter(|s| {
                s.agent_created
                    && !s.pinned
                    && s.last_used.unwrap_or(s.modified_at) < now - stale_after
            })
            .map(|s| s.name)
            .collect();
        let mut archived = Vec::new();
        for name in stale {
            let id = self.archive(&name)?;
            archived.push((name, id));
        }
        Ok(archived)
    }

    fn roots(&self) -> Vec<&Path> {
        let mut roots = Vec::new();
        if let Some(root) = self.project_root.as_deref() {
            roots.push(root);
        }
        roots.push(self.user_root.as_path());
        roots
    }
    fn target_root(&self, project: bool) -> Result<&Path, LibraryError> {
        if project {
            self.project_root
                .as_deref()
                .ok_or(LibraryError::InvalidName)
        } else {
            Ok(&self.user_root)
        }
    }
    fn find_file(&self, name: &str) -> Result<(PathBuf, PathBuf), LibraryError> {
        validate_name(name)?;
        for root in self.roots() {
            let file = root.join(name).join("SKILL.md");
            if file.is_file() {
                let canonical_root = fs::canonicalize(root)?;
                let canonical_file = fs::canonicalize(&file)?;
                if !canonical_file.starts_with(&canonical_root) {
                    return Err(LibraryError::InvalidName);
                }
                return Ok((canonical_root, canonical_file));
            }
        }
        Err(LibraryError::NotFound(name.into()))
    }
}

fn validate_name(name: &str) -> Result<(), LibraryError> {
    // The catalogue walk reserves the bot-workspace directory at the top of
    // every skills root, so a skill with that name could never be listed or
    // loaded: a write would be followed by `NotFound` from the listing.
    if name == crate::workspace::BOT_SKILLS_DIR {
        return Err(LibraryError::InvalidName);
    }
    if name.is_empty()
        || name.len() > 80
        || name.starts_with('.')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(LibraryError::InvalidName);
    }
    Ok(())
}
fn validate_archive_id(id: &str) -> Result<(), LibraryError> {
    if id.is_empty()
        || id.len() > 100
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(LibraryError::InvalidName);
    }
    Ok(())
}
fn validate_content(content: &str, expected_name: &str) -> Result<(), LibraryError> {
    if content.len() > MAX_SKILL_BYTES {
        return Err(LibraryError::InvalidContent(format!(
            "exceeds {MAX_SKILL_BYTES} bytes"
        )));
    }
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join(expected_name);
    fs::create_dir(&dir)?;
    fs::write(dir.join("SKILL.md"), content)?;
    let skill = discover_skills(&[temp.path().to_path_buf()])
        .into_iter()
        .next()
        .ok_or_else(|| {
            LibraryError::InvalidContent(
                "frontmatter requires non-empty name and description".into(),
            )
        })?;
    if skill.name != expected_name {
        return Err(LibraryError::InvalidContent(
            "frontmatter name must match the requested name".into(),
        ));
    }
    if skill.body.trim().is_empty() {
        return Err(LibraryError::InvalidContent(
            "instructions body is empty".into(),
        ));
    }
    Ok(())
}
fn read_state(root: &Path) -> Result<LibraryState, LibraryError> {
    let path = root.join(".phoenix-skill-library.json");
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| LibraryError::State(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LibraryState::default()),
        Err(e) => Err(e.into()),
    }
}
fn write_state(root: &Path, state: &LibraryState) -> Result<(), LibraryError> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| LibraryError::State(e.to_string()))?;
    atomic_write(&root.join(".phoenix-skill-library.json"), &bytes)
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), LibraryError> {
    let parent = path.parent().ok_or(LibraryError::InvalidName)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.persist(path).map_err(|e| LibraryError::Io(e.error))?;
    Ok(())
}
fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, body: &str) -> String {
        format!("---\nname: {name}\ndescription: Test skill\n---\n\n{body}\n")
    }

    #[test]
    fn create_update_checks_version_and_tracks_usage() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let created = library
            .create("sample", &skill("sample", "first"), false)
            .unwrap();
        assert!(created.agent_created);
        assert_eq!(created.use_count, 0);
        assert!(matches!(
            library.update("sample", &skill("sample", "second"), "wrong"),
            Err(LibraryError::StaleVersion)
        ));
        let updated = library
            .update("sample", &skill("sample", "second"), &created.sha256)
            .unwrap();
        assert_ne!(updated.sha256, created.sha256);
        library.record_use("sample").unwrap();
        let used = library.list().unwrap().remove(0);
        assert_eq!(used.use_count, 1);
        assert!(used.last_used.is_some());
    }

    #[test]
    fn pin_archive_restore_and_stale_curation_respect_ownership() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        library
            .create("managed", &skill("managed", "instructions"), false)
            .unwrap();
        library.set_pinned("managed", true).unwrap();
        assert!(matches!(
            library.archive("managed"),
            Err(LibraryError::Pinned(_))
        ));
        library.set_pinned("managed", false).unwrap();

        let manual = temp.path().join("manual");
        fs::create_dir_all(&manual).unwrap();
        fs::write(manual.join("SKILL.md"), skill("manual", "instructions")).unwrap();
        let future = Utc::now() + Duration::days(400);
        let archived = library.archive_stale(Duration::days(180), future).unwrap();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].0, "managed");
        assert_eq!(library.restore(&archived[0].1).unwrap(), "managed");
        assert!(library
            .list()
            .unwrap()
            .iter()
            .any(|s| s.name == "manual" && !s.agent_created));
        library.adopt("manual").unwrap();
        assert!(library.archive("manual").is_ok());
    }

    #[test]
    fn pending_skill_changes_require_explicit_approval_or_can_be_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let proposal = library
            .stage_create(
                "proposed",
                &skill("proposed", "safe instructions"),
                false,
                "observed repeated workflow",
            )
            .unwrap();
        assert_eq!(library.pending().unwrap().len(), 1);
        assert!(!temp.path().join("proposed/SKILL.md").exists());
        let approved = library.approve_pending(&proposal.id).unwrap();
        assert_eq!(approved.name, "proposed");
        assert!(library.pending().unwrap().is_empty());

        let rejected = library
            .stage_create(
                "discarded",
                &skill("discarded", "instructions"),
                false,
                "low confidence",
            )
            .unwrap();
        library.reject_pending(&rejected.id).unwrap();
        assert!(library.pending().unwrap().is_empty());
        assert!(!temp.path().join("discarded/SKILL.md").exists());
    }

    #[test]
    fn a_corrupt_pending_proposal_is_reported_not_hidden() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let pending = temp.path().join(".pending");
        fs::create_dir_all(&pending).unwrap();
        let id = "0193b0e6-0000-7000-8000-000000000000";
        fs::write(pending.join(format!("{id}.json")), b"{ not an envelope").unwrap();

        // Listing and approving must agree about the same file: it is
        // invalid, not absent.
        assert!(matches!(library.pending(), Err(LibraryError::State(_))));
        assert!(matches!(
            library.approve_pending(id),
            Err(LibraryError::State(_))
        ));
    }

    #[test]
    fn an_oversized_pending_proposal_is_reported_not_hidden() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let pending = temp.path().join(".pending");
        fs::create_dir_all(&pending).unwrap();
        fs::write(
            pending.join("0193b0e6-0000-7000-8000-000000000001.json"),
            vec![b'x'; MAX_SKILL_BYTES + 4097],
        )
        .unwrap();

        assert!(matches!(library.pending(), Err(LibraryError::State(_))));
    }
}
