//! The whole-codebase dependency map.
//!
//! The map reads the files of a workspace, takes out what each one imports, and resolves
//! those imports to the files they name. What comes out is the shape of the codebase: what
//! depends on what, which modules everything leans on, and which groups of files depend
//! on each other in a circle.
//!
//! The extraction is lexical rather than a full parse. It reads the import statements of
//! the five languages the index covers and it says which ones it could not resolve
//! instead of guessing: an import that names something outside the map is reported as
//! external, and an import that could name two files is reported as ambiguous.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::codeintel::code_index::Language;

/// The bounds of one map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapLimits {
    /// The maximum number of files that are read.
    pub max_files: usize,
    /// The maximum size of a file that is read, in bytes.
    pub max_file_bytes: u64,
}

impl Default for MapLimits {
    fn default() -> Self {
        Self {
            max_files: 2_000,
            max_file_bytes: 512 * 1024,
        }
    }
}

/// One file in the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoNode {
    /// The workspace-relative path.
    pub path: String,
    /// The language the file was read as.
    pub language: &'static str,
    /// The imports as they were written.
    pub imports: Vec<String>,
    /// The files in the map that the imports resolve to.
    pub depends_on: Vec<String>,
}

/// The map of a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoMap {
    /// The files, in path order.
    pub nodes: Vec<RepoNode>,
    /// The imports that name something outside the map: the file and what it named.
    pub external: Vec<(String, String)>,
    /// The groups of files that depend on each other in a circle.
    pub cycles: Vec<Vec<String>>,
    /// Whether the walk stopped at the file bound.
    pub truncated: bool,
}

impl RepoMap {
    /// The JSON shape of the map.
    pub fn to_json(&self) -> Value {
        json!({
            "files": self.nodes.len(),
            "edges": self
                .nodes
                .iter()
                .map(|node| node.depends_on.len())
                .sum::<usize>(),
            "truncated": self.truncated,
            "nodes": self
                .nodes
                .iter()
                .map(|node| json!({
                    "path": node.path,
                    "language": node.language,
                    "imports": node.imports,
                    "depends_on": node.depends_on,
                }))
                .collect::<Vec<_>>(),
            "external": self
                .external
                .iter()
                .map(|(path, import)| json!({"path": path, "import": import}))
                .collect::<Vec<_>>(),
            "cycles": self.cycles,
        })
    }

    /// The files that the most other files depend on.
    ///
    /// This is the fan-in: the modules a change is most likely to break.
    pub fn most_depended_on(&self, count: usize) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for node in &self.nodes {
            for dependency in &node.depends_on {
                *counts.entry(dependency.as_str()).or_insert(0) += 1;
            }
        }
        let mut ordered: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(path, count)| (path.to_string(), count))
            .collect();
        // The count decides; the path breaks the tie so the answer never depends on the
        // order the files were read in.
        ordered.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        ordered.truncate(count);
        ordered
    }
}

/// One file as the walk found it.
struct FileEntry {
    path: String,
    language: Language,
    imports: Vec<String>,
}

/// The directories that are never walked.
const SKIPPED_DIRECTORIES: &[&str] = &[
    "target",
    "node_modules",
    ".git",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    "coverage",
];

/// Build the dependency map of a workspace.
pub fn build(root: &Path, roots: &[PathBuf], limits: &MapLimits) -> Result<RepoMap, String> {
    let mut entries: Vec<FileEntry> = Vec::new();
    let mut files_read = 0usize;
    let mut truncated = false;
    for directory in roots {
        walk(
            root,
            directory,
            limits,
            &mut entries,
            &mut files_read,
            &mut truncated,
        )?;
        if truncated {
            break;
        }
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));

    // The index: every file under the keys it could be named by.
    let mut index: BTreeMap<String, String> = BTreeMap::new();
    for entry in &entries {
        for key in keys_for(&entry.path) {
            index.entry(key).or_insert_with(|| entry.path.clone());
        }
    }
    // The buckets make the suffix lookup cheap: only the files whose last segment
    // matches can be the answer.
    let mut buckets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for key in index.keys() {
        let last = key.rsplit('/').next().unwrap_or(key).to_string();
        buckets.entry(last).or_default().push(key.clone());
    }

    let mut nodes = Vec::with_capacity(entries.len());
    let mut external: Vec<(String, String)> = Vec::new();
    for entry in &entries {
        let mut depends_on: Vec<String> = Vec::new();
        for import in &entry.imports {
            match resolve(&entry, import, &index, &buckets) {
                Some(Resolved::File(path)) => {
                    if path != entry.path && !depends_on.contains(&path) {
                        depends_on.push(path);
                    }
                }
                Some(Resolved::Ambiguous) => {
                    external.push((entry.path.clone(), import.clone()));
                }
                None => {
                    external.push((entry.path.clone(), import.clone()));
                }
            }
        }
        depends_on.sort();
        nodes.push(RepoNode {
            path: entry.path.clone(),
            language: entry.language.as_str(),
            imports: entry.imports.clone(),
            depends_on,
        });
    }

    let cycles = find_cycles(&nodes);
    Ok(RepoMap {
        nodes,
        external,
        cycles,
        truncated,
    })
}

/// What an import resolved to.
enum Resolved {
    /// A file in the map.
    File(String),
    /// More than one file could answer.
    Ambiguous,
}

/// The keys a file may be named by.
fn keys_for(path: &str) -> Vec<String> {
    let without_extension = match path.rfind('.') {
        Some(index) if index > path.rfind('/').map(|slash| slash + 1).unwrap_or(0) => {
            &path[..index]
        }
        _ => path,
    };
    let mut keys = vec![without_extension.to_string()];
    let file_name = without_extension
        .rsplit('/')
        .next()
        .unwrap_or(without_extension);
    if file_name == "mod" || file_name == "index" {
        if let Some((parent, _)) = without_extension.rsplit_once('/') {
            keys.push(parent.to_string());
        }
    }
    keys
}

/// Walk one directory and read the files it holds.
fn walk(
    root: &Path,
    directory: &Path,
    limits: &MapLimits,
    entries: &mut Vec<FileEntry>,
    files_read: &mut usize,
    truncated: &mut bool,
) -> Result<(), String> {
    let listing = match std::fs::read_dir(directory) {
        Ok(listing) => listing,
        Err(error) => return Err(format!("cannot read {}: {error}", directory.display())),
    };
    let mut directories = Vec::new();
    for entry in listing.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            directories.push(path);
            continue;
        }
        let Some(language) = Language::of(&path) else {
            continue;
        };
        if *files_read >= limits.max_files {
            *truncated = true;
            return Ok(());
        }
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.len() > limits.max_file_bytes {
            continue;
        }
        *files_read += 1;
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            // A file that is not UTF-8 is skipped rather than failing the whole map.
            Err(_) => continue,
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        entries.push(FileEntry {
            path: relative,
            language,
            imports: extract_imports(&content, language),
        });
    }
    for directory in directories {
        walk(root, &directory, limits, entries, files_read, truncated)?;
        if *truncated {
            return Ok(());
        }
    }
    Ok(())
}

/// The imports a file makes.
///
/// A line that is not an import contributes nothing, and a string that happens to look
/// like an import inside a comment is not read as one: the reader only accepts a line
/// that starts the way an import starts.
pub fn extract_imports(content: &str, language: Language) -> Vec<String> {
    let mut imports = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with("//") || line.starts_with('#') || line.starts_with("*") {
            continue;
        }
        match language {
            Language::Rust => {
                if let Some(rest) = line.strip_prefix("use ") {
                    let spec = rest.trim_end_matches(';').trim();
                    let spec = spec.strip_prefix('{').unwrap_or(spec);
                    let spec = spec.split('{').next().unwrap_or(spec);
                    if !spec.is_empty() {
                        imports.push(spec.trim().to_string());
                    }
                } else if let Some(rest) = line.strip_prefix("mod ") {
                    let spec = rest.trim().trim_end_matches(';').trim();
                    if !spec.is_empty() && !spec.contains(' ') {
                        imports.push(format!("mod:{spec}"));
                    }
                }
            }
            Language::Python => {
                if let Some(rest) = line.strip_prefix("from ") {
                    if let Some((module, _)) = rest.split_once(" import ") {
                        let module = module.trim();
                        if !module.is_empty() {
                            imports.push(module.to_string());
                        }
                    }
                } else if let Some(rest) = line.strip_prefix("import ") {
                    let spec = rest.trim();
                    if !spec.is_empty() {
                        imports.push(spec.split(',').next().unwrap_or(spec).trim().to_string());
                    }
                }
            }
            Language::TypeScript | Language::JavaScript => {
                if let Some(spec) = quoted_after(line, " from ") {
                    imports.push(spec);
                } else if line.starts_with("import ") {
                    if let Some(spec) = quoted_after(line, "import ") {
                        imports.push(spec);
                    }
                } else if let Some(spec) = between(line, "require(", ")") {
                    imports.push(spec);
                }
            }
            Language::Go => {
                if let Some(rest) = line.strip_prefix("import ") {
                    let spec = rest.trim().trim_end_matches(';').trim();
                    let spec = spec.trim_matches('"');
                    if !spec.is_empty() && !spec.contains(' ') {
                        imports.push(spec.to_string());
                    }
                }
            }
        }
    }
    imports.dedup();
    imports
}

/// The quoted string after a marker.
fn quoted_after(line: &str, marker: &str) -> Option<String> {
    let rest = line.split(marker).nth(1)?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\''))?;
    let end = rest.find(['"', '\''])?;
    Some(rest[..end].to_string())
}

/// The text between two markers.
fn between(line: &str, open: &str, close: &str) -> Option<String> {
    let rest = line.split(open).nth(1)?;
    let end = rest.find(close)?;
    Some(rest[..end].trim().trim_matches(['"', '\'']).to_string())
}

/// Resolve an import to a file in the map.
fn resolve(
    entry: &FileEntry,
    import: &str,
    index: &BTreeMap<String, String>,
    buckets: &BTreeMap<String, Vec<String>>,
) -> Option<Resolved> {
    let import = import.trim();
    if import.is_empty() {
        return None;
    }
    let candidates = candidates_for(entry, import);
    let mut found: Vec<String> = Vec::new();
    for candidate in candidates {
        match lookup(&candidate, index, buckets) {
            Lookup::Exact(path) => return Some(Resolved::File(path)),
            Lookup::Ambiguous => return Some(Resolved::Ambiguous),
            Lookup::Suffix(path) => {
                if !found.contains(&path) {
                    found.push(path);
                }
            }
            Lookup::None => {}
        }
    }
    match found.len() {
        0 => None,
        1 => Some(Resolved::File(found[0].clone())),
        _ => Some(Resolved::Ambiguous),
    }
}

/// The candidate module paths an import could name.
fn candidates_for(entry: &FileEntry, import: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(module) = import.strip_prefix("mod:") {
        // A Rust `mod foo;` names a file next to the one that declares it.
        let directory = match entry.path.rfind('/') {
            Some(index) => entry.path[..index].to_string(),
            None => String::new(),
        };
        if directory.is_empty() {
            candidates.push(module.to_string());
        } else {
            candidates.push(format!("{directory}/{module}"));
        }
        return candidates;
    }
    if import.starts_with("./") || import.starts_with("../") {
        let directory = match entry.path.rfind('/') {
            Some(index) => entry.path[..index].to_string(),
            None => String::new(),
        };
        let mut base = String::new();
        let mut rest = import;
        while let Some(after) = rest.strip_prefix("../") {
            base = match base.rfind('/') {
                Some(index) => base[..index].to_string(),
                None => String::new(),
            };
            rest = after;
        }
        if let Some(after) = rest.strip_prefix("./") {
            rest = after;
        }
        let joined = if base.is_empty() {
            rest.to_string()
        } else if directory.is_empty() {
            rest.to_string()
        } else {
            format!("{directory}/{rest}")
        };
        candidates.push(joined);
        return candidates;
    }
    match entry.language {
        Language::Rust => {
            let spec = import
                .trim_start_matches("crate::codeintel::")
                .trim_start_matches("self::")
                .trim_start_matches("super::");
            let segments: Vec<&str> = spec.split("::").collect();
            // The last segment is usually the item; the module path is what is left.
            for take in (1..segments.len()).rev() {
                let candidate = segments[..take].join("/");
                if !candidate.is_empty() {
                    candidates.push(candidate);
                }
            }
            if segments.len() == 1 {
                candidates.push(segments[0].to_string());
            }
        }
        Language::Python => {
            let spec = import.trim_start_matches('.').replace('.', "/");
            if !spec.is_empty() {
                candidates.push(spec);
            }
        }
        Language::TypeScript | Language::JavaScript => {
            if !import.contains('/') {
                return Vec::new();
            }
            candidates.push(import.to_string());
        }
        Language::Go => {
            candidates.push(import.to_string());
        }
    }
    candidates
}

/// What a lookup found.
enum Lookup {
    /// The key is the candidate itself.
    Exact(String),
    /// A key ends with the candidate.
    Suffix(String),
    /// More than one file answers the candidate.
    Ambiguous,
    /// Nothing.
    None,
}

/// Look a candidate up.
fn lookup(
    candidate: &str,
    index: &BTreeMap<String, String>,
    buckets: &BTreeMap<String, Vec<String>>,
) -> Lookup {
    if let Some(path) = index.get(candidate) {
        return Lookup::Exact(path.clone());
    }
    let last = match candidate.rsplit('/').next() {
        Some(last) if !last.is_empty() => last,
        _ => return Lookup::None,
    };
    let Some(bucket) = buckets.get(last) else {
        return Lookup::None;
    };
    let needle = format!("/{candidate}");
    let mut found: Option<String> = None;
    for key in bucket {
        if key == candidate || key.ends_with(&needle) {
            match &found {
                Some(existing) if existing != key => {
                    // Two files answer the same candidate: the map says so rather than
                    // picking one.
                    return Lookup::Ambiguous;
                }
                _ => found = Some(key.clone()),
            }
        }
    }
    match found {
        Some(key) => Lookup::Suffix(index.get(&key).cloned().unwrap_or_default()),
        None => Lookup::None,
    }
}

/// The groups of files that depend on each other in a circle.
///
/// The algorithm is Tarjan's: the strongly connected components with more than one
/// member are the cycles, and a file that depends on itself is a cycle of one.
fn find_cycles(nodes: &[RepoNode]) -> Vec<Vec<String>> {
    let mut names: Vec<&str> = nodes.iter().map(|node| node.path.as_str()).collect();
    names.sort_unstable();
    let position: BTreeMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (*name, index))
        .collect();
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); names.len()];
    for node in nodes {
        let Some(from) = position.get(node.path.as_str()) else {
            continue;
        };
        for dependency in &node.depends_on {
            if let Some(to) = position.get(dependency.as_str()) {
                adjacency[*from].push(*to);
            }
        }
    }
    for edges in adjacency.iter_mut() {
        edges.sort_unstable();
        edges.dedup();
    }

    let mut index_of = vec![usize::MAX; names.len()];
    let mut low_link = vec![0usize; names.len()];
    let mut on_stack = vec![false; names.len()];
    let mut stack: Vec<usize> = Vec::new();
    let mut counter = 0usize;
    let mut components: Vec<Vec<String>> = Vec::new();

    for start in 0..names.len() {
        if index_of[start] != usize::MAX {
            continue;
        }
        // An explicit stack: the recursion would be a stack overflow on a large codebase.
        let mut work: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some((node, child)) = work.pop() {
            if child == 0 {
                index_of[node] = counter;
                low_link[node] = counter;
                counter += 1;
                stack.push(node);
                on_stack[node] = true;
            }
            if child < adjacency[node].len() {
                work.push((node, child + 1));
                let next = adjacency[node][child];
                if index_of[next] == usize::MAX {
                    work.push((next, 0));
                } else if on_stack[next] {
                    low_link[node] = low_link[node].min(index_of[next]);
                }
            } else {
                if low_link[node] == index_of[node] {
                    let mut component = Vec::new();
                    while let Some(member) = stack.pop() {
                        on_stack[member] = false;
                        component.push(names[member].to_string());
                        if member == node {
                            break;
                        }
                    }
                    if component.len() > 1 {
                        component.sort();
                        components.push(component);
                    } else if adjacency[node].contains(&node) {
                        components.push(vec![names[node].to_string()]);
                    }
                }
                if let Some((parent, _)) = work.last().copied() {
                    low_link[parent] = low_link[parent].min(low_link[node]);
                }
            }
        }
    }
    components.sort();
    components
}

/// The set of paths a node depends on, for callers that want the transitive view.
pub fn transitive_dependencies(nodes: &[RepoNode], start: &str) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pending = vec![start.to_string()];
    while let Some(current) = pending.pop() {
        let Some(node) = nodes.iter().find(|node| node.path == current) else {
            continue;
        };
        for dependency in &node.depends_on {
            if seen.insert(dependency.clone()) {
                pending.push(dependency.clone());
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write(root: &Path, path: &str, content: &str) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }

    #[test]
    fn the_imports_of_each_language_are_read() {
        let rust = extract_imports(
            "use crate::codeintel::quality::check_plan;\nmod helpers;\n",
            Language::Rust,
        );
        assert!(rust.contains(&"crate::codeintel::quality::check_plan".to_string()));
        assert!(rust.contains(&"mod:helpers".to_string()));

        let python = extract_imports("from a.b import c\nimport d.e\n", Language::Python);
        assert!(python.contains(&"a.b".to_string()));
        assert!(python.contains(&"d.e".to_string()));

        let script = extract_imports(
            "import { a } from './a.js';\nconst b = require('./b');\n",
            Language::JavaScript,
        );
        assert!(script.contains(&"./a.js".to_string()));
        assert!(script.contains(&"./b".to_string()));

        let go = extract_imports("import \"fmt\"\n", Language::Go);
        assert!(go.contains(&"fmt".to_string()));
    }

    #[test]
    fn a_comment_is_not_read_as_an_import() {
        let imports = extract_imports("// use crate::codeintel::nope::Nope;\n", Language::Rust);
        assert!(imports.is_empty());
    }

    #[test]
    fn the_map_resolves_the_dependencies_of_a_workspace() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "crates/a/src/lib.rs",
            "use crate::codeintel::b::thing;\n",
        );
        write(root, "crates/a/src/b.rs", "pub fn thing() {}\n");
        write(root, "crates/b/src/lib.rs", "pub fn other() {}\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.nodes.len(), 3);
        let a = map
            .nodes
            .iter()
            .find(|node| node.path == "crates/a/src/lib.rs")
            .unwrap();
        assert_eq!(a.depends_on, vec!["crates/a/src/b.rs".to_string()]);
    }

    #[test]
    fn a_cycle_is_reported() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "a.rs", "use crate::codeintel::b::thing;\n");
        write(root, "b.rs", "use crate::codeintel::a::thing;\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.cycles.len(), 1);
        assert_eq!(map.cycles[0], vec!["a.rs".to_string(), "b.rs".to_string()]);
    }

    #[test]
    fn an_import_that_names_nothing_in_the_map_is_external() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write(root, "a.rs", "use serde::Serialize;\n");
        let map = build(root, &[root.to_path_buf()], &MapLimits::default()).unwrap();
        assert_eq!(map.external.len(), 1);
        assert_eq!(map.external[0].1, "serde::Serialize");
    }
}
