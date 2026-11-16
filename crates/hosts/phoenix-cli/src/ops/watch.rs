use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;

const MAX_TRACKED_FILES: usize = 50_000;
const MAX_DEPTH: usize = 12;
const SKIPPED_DIRECTORIES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
];

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    entries: BTreeMap<PathBuf, std::time::SystemTime>,
}

impl Snapshot {
    pub fn capture(root: &Path) -> Snapshot {
        let mut entries = BTreeMap::new();
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if depth > MAX_DEPTH || entries.len() >= MAX_TRACKED_FILES {
                continue;
            }
            let Ok(read_dir) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in read_dir.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                        continue;
                    }
                    stack.push((path, depth + 1));
                    continue;
                }
                if entries.len() >= MAX_TRACKED_FILES {
                    break;
                }
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                let Ok(modified) = metadata.modified() else {
                    continue;
                };
                entries.insert(path, modified);
            }
        }
        Snapshot { entries }
    }

    pub fn changes_since(&self, other: &Snapshot) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = Vec::new();
        for (path, modified) in &self.entries {
            match other.entries.get(path) {
                Some(previous) if previous == modified => {}
                _ => changed.push(path.clone()),
            }
        }
        for path in other.entries.keys() {
            if !self.entries.contains_key(path) {
                changed.push(path.clone());
            }
        }
        changed.sort();
        changed
    }
}

pub fn watch<F>(roots: &[PathBuf], interval: Duration, mut on_change: F) -> Result<()>
where
    F: FnMut(&[PathBuf]),
{
    let mut previous: Vec<Snapshot> = roots.iter().map(|root| Snapshot::capture(root)).collect();
    loop {
        std::thread::sleep(interval);
        let current: Vec<Snapshot> = roots.iter().map(|root| Snapshot::capture(root)).collect();
        let mut changed: Vec<PathBuf> = Vec::new();
        for (index, snapshot) in current.iter().enumerate() {
            changed.extend(snapshot.changes_since(&previous[index]));
        }
        if !changed.is_empty() {
            changed.sort();
            changed.dedup();
            on_change(&changed);
        }
        previous = current;
    }
}

pub fn run(paths: &[PathBuf], interval: Duration) -> Result<()> {
    if paths.is_empty() {
        anyhow::bail!("at least one path to watch is required");
    }
    for path in paths {
        if !path.is_dir() {
            anyhow::bail!("`{}` is not a directory", path.display());
        }
    }
    println!(
        "watching {} path(s) every {} ms; press Ctrl-C to stop",
        paths.len(),
        interval.as_millis()
    );
    watch(paths, interval, |changed| {
        for path in changed {
            println!("changed: {}", path.display());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_snapshot_reports_new_changed_and_removed_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "one").unwrap();
        let first = Snapshot::capture(dir.path());
        assert_eq!(first.entries.len(), 1);

        assert!(first.changes_since(&first).is_empty());

        fs::write(dir.path().join("b.txt"), "two").unwrap();
        let second = Snapshot::capture(dir.path());
        let changes = second.changes_since(&first);
        assert_eq!(changes.len(), 1);
        assert!(changes[0].ends_with("b.txt"));

        fs::remove_file(&file).unwrap();
        let third = Snapshot::capture(dir.path());
        let changes = third.changes_since(&second);
        assert_eq!(changes.len(), 1);
        assert!(changes[0].ends_with("a.txt"));
    }

    #[test]
    fn the_watcher_skips_the_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("target/debug")).unwrap();
        fs::write(dir.path().join("target/debug/artifact.bin"), "noise").unwrap();
        fs::write(dir.path().join("keep.txt"), "keep").unwrap();
        let snapshot = Snapshot::capture(dir.path());
        assert_eq!(snapshot.entries.len(), 1);
    }
}
