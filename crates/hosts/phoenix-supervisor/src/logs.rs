use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn open_for_append(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_SHARE_WRITE: u32 = 0x0000_0002;
        const FILE_SHARE_DELETE: u32 = 0x0000_0004;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    }
    options.open(path)
}

#[derive(Debug, Clone)]
pub struct RotatingLog {
    pub path: PathBuf,
    pub max_bytes: u64,
    pub max_files: u32,
}

impl RotatingLog {
    pub fn new(path: PathBuf, max_bytes: u64, max_files: u32) -> Self {
        Self {
            path,
            max_bytes,
            max_files,
        }
    }

    pub fn current(&self) -> &Path {
        &self.path
    }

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
        open_for_append(&self.path)
    }

    pub fn rotate(&self) -> std::io::Result<()> {
        if !self.path.is_file() {
            return Ok(());
        }
        if self.max_files == 0 {
            return Ok(());
        }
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

    fn rotated_path(&self, index: u32) -> PathBuf {
        let mut name = self
            .path
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default();
        name.push(format!(".{index}"));
        self.path.with_file_name(name)
    }

    pub fn append_line(&self, line: &str) -> std::io::Result<()> {
        let mut file = self.open()?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()
    }
}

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
