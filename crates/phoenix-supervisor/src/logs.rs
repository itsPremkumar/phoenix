//! The service's log files.
//!
//! A service that runs for months writes a log that grows for months. A log that fills
//! the disk takes the database with it, so the log is rotated: when the current file
//! passes the size bound it is renamed and a fresh one is started, and the old ones
//! beyond the retention count are removed.
//!
//! The rotation happens between restarts rather than while the file is open, because a
//! file that is being written to cannot be renamed on every platform Phoenix runs on.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// A log file that is rotated when it grows past a bound.
#[derive(Debug, Clone)]
pub struct RotatingLog {
    /// The file that is being written to.
    pub path: PathBuf,
    /// How large the file may grow before it is rotated, in bytes.
    pub max_bytes: u64,
    /// How many rotated files are kept.
    pub max_files: u32,
}

impl RotatingLog {
    /// Build a rotating log.
    pub fn new(path: PathBuf, max_bytes: u64, max_files: u32) -> Self {
        Self {
            path,
            max_bytes,
            max_files,
        }
    }

    /// The file that is currently being written to.
    pub fn current(&self) -> &Path {
        &self.path
    }

    /// The rotated files, newest first.
    pub fn rotated(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for index in 1..=self.max_files {
            let candidate = self.rotated_path(index);
            if candidate.is_file() {
                files.push(candidate);
            }
        }
        files
    }

    /// Open the log for appending, rotating it first when it has grown too large.
    pub fn open(&self) -> std::io::Result<File> {
        if self.max_bytes > 0 {
            if let Ok(metadata) = std::fs::metadata(&self.path) {
                if metadata.len() >= self.max_bytes {
                    self.rotate()?;
                }
            }
        }
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
    }

    /// Move the current file aside and start a new one.
    pub fn rotate(&self) -> std::io::Result<()> {
        if !self.path.is_file() {
            return Ok(());
        }
        if self.max_files == 0 {
            // Nothing is kept, so nothing is rotated. The current file stays where it
            // is: a rotation that keeps nothing must not destroy the log.
            return Ok(());
        }
        // The oldest file goes first, then everything shifts down by one.
        let oldest = self.rotated_path(self.max_files);
        let _ = std::fs::remove_file(&oldest);
        for index in (1..self.max_files).rev() {
            let from = self.rotated_path(index);
            let to = self.rotated_path(index + 1);
            if from.is_file() {
                let _ = std::fs::rename(&from, &to);
            }
        }
        let first = self.rotated_path(1);
        let _ = std::fs::remove_file(&first);
        std::fs::rename(&self.path, &first)?;
        Ok(())
    }

    /// The path of the rotated file at an index.
    fn rotated_path(&self, index: u32) -> PathBuf {
        let mut name = self
            .path
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default();
        name.push(format!(".{index}"));
        self.path.with_file_name(name)
    }

    /// Write one line to the log, creating the file when it is missing.
    pub fn append_line(&self, line: &str) -> std::io::Result<()> {
        let mut file = self.open()?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()
    }
}

/// The log files of a service, newest first.
pub fn list_logs(log_dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    files
}
