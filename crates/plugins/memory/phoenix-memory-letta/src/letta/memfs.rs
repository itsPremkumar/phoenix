use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::letta::blocks::{character_count, MemoryBlock};
use crate::letta::error::{LettaError, LettaResult};
use crate::letta::frontmatter::{self, Format};
use crate::letta::glob::Glob;
use crate::letta::schema::{MEMFS_COMMIT_TABLE, MEMFS_FILE_TABLE};
use crate::letta::store::LettaStore;

pub const INDEX_FILE: &str = "MEMORY.md";

pub const SKILLS_DIR: &str = "skills";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFile {
    pub path: String,
    pub content: String,
    pub mode: String,
}

impl MemoryFile {
    pub fn new(path: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
            mode: "100644".to_string(),
        }
    }

    pub fn is_regular(&self) -> bool {
        self.mode.starts_with("100")
    }

    pub fn characters(&self) -> usize {
        character_count(&self.content)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryConstraints {
    pub version: u32,
    pub max_depth: Option<usize>,
    pub max_file_characters: Option<usize>,
    pub max_core_memory_characters: Option<usize>,
    pub file_character_limits: Vec<FileCharacterLimit>,
    pub read_only_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCharacterLimit {
    pub pattern: String,
    pub max_characters: Option<usize>,
}

impl Default for MemoryConstraints {
    fn default() -> Self {
        Self {
            version: 1,
            max_depth: Some(2),
            max_file_characters: Some(20_000),
            max_core_memory_characters: Some(65_536),
            file_character_limits: Vec::new(),
            read_only_files: Vec::new(),
        }
    }
}

impl MemoryConstraints {
    pub fn read_only_globs(&self) -> LettaResult<Vec<Glob>> {
        let mut globs = Vec::new();
        for pattern in &self.read_only_files {
            let glob = Glob::new(pattern)
                .map_err(|error| LettaError::Config(format!("read-only pattern: {error}")))?;
            globs.push(glob);
        }
        Ok(globs)
    }

    pub fn limit_for(&self, path: &str) -> Option<usize> {
        for override_limit in &self.file_character_limits {
            if let Ok(glob) = Glob::new(&override_limit.pattern) {
                if glob.matches(path) {
                    return override_limit.max_characters;
                }
            }
        }
        self.max_file_characters
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    RootMarker,
    LegacyOnly,
    SharedMemory,
}

impl Layout {
    pub fn as_str(self) -> &'static str {
        match self {
            Layout::RootMarker => "root-marker",
            Layout::LegacyOnly => "legacy-only",
            Layout::SharedMemory => "shared-memory",
        }
    }
}

pub fn project(blocks: &[MemoryBlock], layout: Layout) -> Vec<MemoryFile> {
    let mut files: Vec<MemoryFile> = Vec::new();
    let mut directories: BTreeSet<String> = BTreeSet::new();

    for block in blocks {
        let path = block_path(&block.label);
        if let Some((directory, _)) = path.rsplit_once('/') {
            let mut current = String::new();
            for segment in directory.split('/') {
                current = if current.is_empty() {
                    segment.to_string()
                } else {
                    format!("{current}/{segment}")
                };
                directories.insert(current.clone());
            }
        }
        let frontmatter = frontmatter::Frontmatter {
            name: Some(block.label.clone()),
            description: Some(block.description.clone()),
            read_only: Some(block.read_only).filter(|value| *value),
            limit: block.limit.map(|value| value as usize),
        };
        let content = format!(
            "---\n{}\n---\n{}\n",
            frontmatter.render(Format::Legacy),
            block.value.trim_end()
        );
        files.push(MemoryFile::new(path, content));
    }

    files.sort_by(|left, right| left.path.cmp(&right.path));

    if layout == Layout::RootMarker {
        for directory in directories {
            let index_path = format!("{directory}/{INDEX_FILE}");
            if files.iter().any(|file| file.path == index_path) {
                continue;
            }
            let mut index = format!("# {directory}\n\n");
            for file in files.iter().filter(|file| {
                file.path.starts_with(&format!("{directory}/"))
                    && !file.path[directory.len() + 1..].contains('/')
            }) {
                let name = file.path.rsplit('/').next().unwrap_or_default();
                let description = frontmatter::parse(&file.path, &file.content, Format::Legacy)
                    .frontmatter
                    .description
                    .unwrap_or_default();
                index.push_str(&format!("- [{name}]({name}) — {description}\n"));
            }
            files.push(MemoryFile::new(index_path, index));
        }
    }

    files.push(MemoryFile::new(INDEX_FILE, build_index(&files, layout)));
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

pub fn block_path(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.ends_with(".md") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.md")
    }
}

pub fn build_index(files: &[MemoryFile], layout: Layout) -> String {
    let mut index = String::from("# Memory\n\n");

    let root_files: Vec<&MemoryFile> = files
        .iter()
        .filter(|file| {
            file.path != INDEX_FILE
                && !file.path.contains('/')
                && file.path.ends_with(".md")
                && !file.path.starts_with(SKILLS_DIR)
        })
        .collect();

    if !root_files.is_empty() {
        index.push_str("## Memories\n\n");
        for file in root_files {
            let name = file.path.trim_end_matches(".md");
            let description = frontmatter::parse(&file.path, &file.content, Format::Legacy)
                .frontmatter
                .description
                .unwrap_or_default();
            index.push_str(&format!("- [{name}]({}) — {description}\n", file.path));
        }
        index.push('\n');
    }

    let mut directories: BTreeSet<String> = BTreeSet::new();
    for file in files {
        if let Some((directory, _)) = file.path.rsplit_once('/') {
            if directory != SKILLS_DIR && !directory.starts_with(&format!("{SKILLS_DIR}/")) {
                directories.insert(directory.to_string());
            }
        }
    }

    if !directories.is_empty() {
        index.push_str("## Directories\n\n");
        for directory in directories {
            index.push_str(&format!("- [{directory}/]({directory}/{INDEX_FILE})\n"));
        }
        index.push('\n');
    }

    if layout == Layout::LegacyOnly {
        index.push_str("## Layout\n\n");
        index.push_str("This memory tree uses the legacy layout. Only `system/` and `reference/` are memory.\n");
    }

    index
}

pub fn parse(files: &[MemoryFile], layout: Layout) -> (Vec<MemoryBlock>, Vec<String>) {
    let mut blocks = Vec::new();
    let mut errors = Vec::new();

    for file in files {
        if !is_memory_file(&file.path, layout) {
            continue;
        }
        let parsed = frontmatter::parse(&file.path, &file.content, Format::Legacy);
        errors.extend(parsed.errors.iter().cloned());
        let Some(name) = parsed.frontmatter.name.clone() else {
            continue;
        };
        let Some(description) = parsed.frontmatter.description.clone() else {
            continue;
        };
        blocks.push(MemoryBlock {
            label: name,
            value: parsed.body.trim().to_string(),
            description,
            limit: parsed.frontmatter.limit.map(|value| value as i64),
            read_only: parsed.frontmatter.read_only.unwrap_or(false),
            version: 1,
            owner_id: String::new(),
            scope: String::new(),
            metadata: None,
            created_at: String::new(),
            updated_at: String::new(),
        });
    }

    (blocks, errors)
}

pub fn is_memory_file(path: &str, layout: Layout) -> bool {
    if !path.ends_with(".md") {
        return false;
    }
    if path.starts_with(&format!("{SKILLS_DIR}/")) {
        return false;
    }
    if path == INDEX_FILE {
        return false;
    }
    match layout {
        Layout::RootMarker | Layout::SharedMemory => true,
        Layout::LegacyOnly => {
            let trimmed = path.strip_prefix("memory/").unwrap_or(path);
            trimmed.starts_with("system/") || trimmed.starts_with("reference/")
        }
    }
}

pub fn context_files(files: &[MemoryFile], layout: Layout) -> Vec<MemoryFile> {
    files
        .iter()
        .filter(|file| {
            if !is_memory_file(&file.path, layout) {
                return false;
            }
            match layout {
                Layout::RootMarker | Layout::SharedMemory => !file.path.contains('/'),
                Layout::LegacyOnly => true,
            }
        })
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub errors: Vec<String>,
}

impl ValidationReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

pub fn validate_tree(
    files: &[MemoryFile],
    constraints: &MemoryConstraints,
    layout: Layout,
    require_root_marker: bool,
    accepted: Option<&[MemoryFile]>,
) -> ValidationReport {
    let mut errors: Vec<String> = Vec::new();
    let paths: BTreeSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let v2 = layout == Layout::RootMarker && (require_root_marker || paths.contains(INDEX_FILE));

    if v2 && !paths.contains(INDEX_FILE) {
        errors.push(format!(
            "{INDEX_FILE}: root memory index is required for MemFS v2"
        ));
    }

    if v2 {
        for file in files
            .iter()
            .filter(|file| is_memory_file(&file.path, layout))
        {
            let Some((directory, _)) = file.path.rsplit_once('/') else {
                continue;
            };
            let mut current = String::new();
            for segment in directory.split('/') {
                current = if current.is_empty() {
                    segment.to_string()
                } else {
                    format!("{current}/{segment}")
                };
                let index = format!("{current}/{INDEX_FILE}");
                if !paths.contains(&index) {
                    errors.push(format!("{}: missing required index {index}", file.path));
                    break;
                }
            }
        }
    }

    let read_only_globs = constraints.read_only_globs().unwrap_or_default();
    if !read_only_globs.is_empty() {
        if let Some(accepted) = accepted {
            let previous: BTreeMap<&str, &str> = accepted
                .iter()
                .map(|file| (file.path.as_str(), file.content.as_str()))
                .collect();
            let proposed: BTreeMap<&str, &str> = files
                .iter()
                .map(|file| (file.path.as_str(), file.content.as_str()))
                .collect();
            let mut all: BTreeSet<&str> = BTreeSet::new();
            all.extend(previous.keys().copied());
            all.extend(proposed.keys().copied());
            for path in all {
                if !crate::letta::glob::any_match(&read_only_globs, path) {
                    continue;
                }
                let changed = previous.get(path) != proposed.get(path);
                if changed {
                    errors.push(format!(
                        "{path}: read-only file cannot be created, changed or removed"
                    ));
                }
            }
        } else {
            errors.push(
                "read-only files are configured, but no accepted memory tree was supplied to compare against"
                    .to_string(),
            );
        }
    }

    let mut core_characters = 0usize;
    for file in files
        .iter()
        .filter(|file| is_memory_file(&file.path, layout))
    {
        if !file.is_regular() {
            errors.push(format!(
                "{}: memory Markdown must be a regular file",
                file.path
            ));
            continue;
        }
        let depth = file.path.matches('/').count();
        if let Some(max_depth) = constraints.max_depth {
            if depth > max_depth {
                errors.push(format!(
                    "{}: depth {depth} exceeds maxDepth {max_depth}",
                    file.path
                ));
            }
        }
        let limit = constraints.limit_for(&file.path);
        let is_core = layout == Layout::RootMarker && !file.path.contains('/');
        let characters = file.characters();
        if is_core {
            core_characters += characters;
        }
        if let Some(limit) = limit {
            if characters > limit {
                errors.push(format!(
                    "{}: {characters} characters exceeds {limit}",
                    file.path
                ));
            }
        }
    }

    if layout == Layout::RootMarker {
        if let Some(max_core) = constraints.max_core_memory_characters {
            if core_characters > max_core {
                errors.push(format!(
                    "core memory: {core_characters} characters exceeds {max_core} from maxCoreMemoryCharacters"
                ));
            }
        }
    }

    ValidationReport { errors }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCommit {
    pub commit_id: String,
    pub revision: String,
    pub message: String,
    pub author: String,
    pub owner_id: String,
    pub scope: String,
    pub created_at: String,
}

#[derive(Clone)]
pub struct MemFsStore {
    store: LettaStore,
}

impl MemFsStore {
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    pub async fn write_file(
        &self,
        owner_id: &str,
        scope: &str,
        file: &MemoryFile,
    ) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, &file.path);
        let content_hash = sha2::Sha256::digest(file.content.as_bytes());
        let body = serde_json::json!({
            "path": file.path,
            "content": file.content,
            "mode": file.mode,
            "content_hash": hex::encode(content_hash),
            "owner_id": owner_id,
            "scope": scope,
            "updated_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(MEMFS_FILE_TABLE, &key, body)
            .await
    }

    pub async fn write_tree(
        &self,
        owner_id: &str,
        scope: &str,
        files: &[MemoryFile],
    ) -> LettaResult<()> {
        for file in files {
            self.write_file(owner_id, scope, file).await?;
        }
        Ok(())
    }

    pub async fn read_tree(&self, owner_id: &str, scope: &str) -> LettaResult<Vec<MemoryFile>> {
        #[derive(Deserialize)]
        struct Row {
            path: String,
            content: String,
            #[serde(default = "default_mode")]
            mode: String,
        }

        fn default_mode() -> String {
            "100644".to_string()
        }

        let rows: Vec<Row> = self
            .store
            .engine()
            .query_with(
                "SELECT path, content, mode FROM memfs_file \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY path ASC;",
                serde_json::json!({ "owner": owner_id, "scope": scope }),
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| MemoryFile {
                path: row.path,
                content: row.content,
                mode: row.mode,
            })
            .collect())
    }

    pub async fn remove_file(&self, owner_id: &str, scope: &str, path: &str) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, path);
        self.store.engine().delete(MEMFS_FILE_TABLE, &key).await
    }

    pub async fn record_commit(
        &self,
        owner_id: &str,
        scope: &str,
        revision: &str,
        message: &str,
        author: &str,
    ) -> LettaResult<()> {
        let commit_id = uuid::Uuid::new_v4().to_string();
        let key = crate::letta::blocks::block_key(owner_id, scope, &commit_id);
        let body = serde_json::json!({
            "commit_id": commit_id,
            "revision": revision,
            "message": message,
            "author": author,
            "owner_id": owner_id,
            "scope": scope,
            "created_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(MEMFS_COMMIT_TABLE, &key, body)
            .await
    }

    pub async fn commits(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> LettaResult<Vec<MemoryCommit>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM memfs_commit \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY created_at DESC LIMIT $limit;",
                serde_json::json!({
                    "owner": owner_id,
                    "scope": scope,
                    "limit": limit.clamp(1, 256) as i64,
                }),
            )
            .await
    }

    pub async fn sync(
        &self,
        owner_id: &str,
        scope: &str,
        blocks: &[MemoryBlock],
        layout: Layout,
        revision: &str,
        message: &str,
        author: &str,
    ) -> LettaResult<Vec<MemoryFile>> {
        let files = project(blocks, layout);
        self.write_tree(owner_id, scope, &files).await?;
        self.record_commit(owner_id, scope, revision, message, author)
            .await?;
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(label: &str, description: &str, value: &str) -> MemoryBlock {
        MemoryBlock {
            label: label.into(),
            value: value.into(),
            description: description.into(),
            limit: Some(1_000),
            read_only: false,
            version: 1,
            owner_id: "owner".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_block_projects_to_a_file_with_a_header() {
        let files = project(
            &[block("persona", "Who I am.", "I am Phoenix.")],
            Layout::RootMarker,
        );
        let persona = files
            .iter()
            .find(|file| file.path == "persona.md")
            .expect("the persona file exists");
        assert!(persona.content.starts_with("---\nname: persona\n"));
        assert!(persona.content.contains("I am Phoenix."));
    }

    #[test]
    fn the_index_is_always_present_and_never_has_a_header() {
        let files = project(
            &[block("persona", "Who I am.", "I am Phoenix.")],
            Layout::RootMarker,
        );
        let index = files
            .iter()
            .find(|file| file.path == INDEX_FILE)
            .expect("the index exists");
        assert!(!index.content.starts_with("---"));
        assert!(index.content.contains("persona"));
    }

    #[test]
    fn a_nested_block_gets_its_own_directory_index() {
        let files = project(
            &[block("reference/notes", "Project notes.", "Some notes.")],
            Layout::RootMarker,
        );
        assert!(files.iter().any(|file| file.path == "reference/MEMORY.md"));
        assert!(files.iter().any(|file| file.path == "reference/notes.md"));
    }

    #[test]
    fn a_tree_round_trips_through_the_projection() {
        let original = vec![
            block("persona", "Who I am.", "I am Phoenix."),
            block("human", "Who I work for.", "A person."),
        ];
        let files = project(&original, Layout::RootMarker);
        let (parsed, errors) = parse(&files, Layout::RootMarker);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(parsed.len(), 2);
        let persona = parsed
            .iter()
            .find(|entry| entry.label == "persona")
            .expect("the persona block survived");
        assert_eq!(persona.value, "I am Phoenix.");
        assert_eq!(persona.description, "Who I am.");
    }

    #[test]
    fn the_root_files_are_the_context_and_the_rest_is_not() {
        let files = project(
            &[
                block("persona", "Who I am.", "I am Phoenix."),
                block("reference/notes", "Project notes.", "Some notes."),
            ],
            Layout::RootMarker,
        );
        let context = context_files(&files, Layout::RootMarker);
        assert_eq!(context.len(), 1);
        assert_eq!(context[0].path, "persona.md");
    }

    #[test]
    fn a_tree_without_an_index_is_refused() {
        let files = vec![MemoryFile::new(
            "persona.md",
            "---\nname: persona\ndescription: d\n---\nbody",
        )];
        let report = validate_tree(
            &files,
            &MemoryConstraints::default(),
            Layout::RootMarker,
            true,
            None,
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("root memory index is required"));
    }

    #[test]
    fn a_file_over_its_limit_is_refused() {
        let constraints = MemoryConstraints {
            max_file_characters: Some(10),
            ..Default::default()
        };
        let files = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "0123456789012345678901234567890"),
        ];
        let report = validate_tree(&files, &constraints, Layout::RootMarker, true, None);
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("exceeds 10"));
    }

    #[test]
    fn a_read_only_file_may_not_change() {
        let constraints = MemoryConstraints {
            read_only_files: vec!["persona.md".to_string()],
            ..Default::default()
        };
        let accepted = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "original"),
        ];
        let proposed = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "changed"),
        ];
        let report = validate_tree(
            &proposed,
            &constraints,
            Layout::RootMarker,
            true,
            Some(&accepted),
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("read-only file cannot be created"));
    }

    #[test]
    fn a_read_only_file_may_not_be_removed() {
        let constraints = MemoryConstraints {
            read_only_files: vec!["persona.md".to_string()],
            ..Default::default()
        };
        let accepted = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "original"),
        ];
        let proposed = vec![MemoryFile::new(INDEX_FILE, "# Memory\n")];
        let report = validate_tree(
            &proposed,
            &constraints,
            Layout::RootMarker,
            true,
            Some(&accepted),
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("cannot be created, changed or removed"));
    }
}
