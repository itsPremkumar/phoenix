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
        // Rotation renames the active path. Without FILE_SHARE_DELETE Windows
        // refuses that rename while the supervisor or child holds the file.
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

    /// Size-gated rotation: a small log is left exactly where it is. Callers
    /// that want a size check should prefer `rotate_if_needed`; this method is
    /// the single implementation both of them share.
    pub fn rotate(&self) -> std::io::Result<()> {
        if self.max_bytes == 0 || !self.path.is_file() {
            return Ok(());
        }
        let length = std::fs::metadata(&self.path)?.len();
        if length < self.max_bytes {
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

    /// The recovery-facing name for a size-gated rotation (SL-01).
    pub fn rotate_if_needed(&self) -> std::io::Result<()> {
        self.rotate()
    }

    /// Open for append, rotating first only when the size cap is reached.
    /// Rotation is safe here because this is called at process/child start,
    /// before a new writer handle is handed out.
    pub fn open(&self) -> std::io::Result<File> {
        self.rotate_if_needed()?;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        open_for_append(&self.path)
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

/// A writer that owns the active file handle and rotates it in place. Used for
/// `supervisor.log`, whose writer stays open for the process lifetime (SL-02).
#[derive(Debug)]
pub struct RotatingWriter {
    log: RotatingLog,
    file: Option<File>,
}

impl RotatingWriter {
    pub fn open(log: RotatingLog) -> std::io::Result<Self> {
        let file = log.open()?;
        Ok(Self {
            log,
            file: Some(file),
        })
    }

    fn rotate_if_full(&mut self) -> std::io::Result<()> {
        let full = self.log.max_bytes > 0
            && std::fs::metadata(&self.log.path)
                .map(|metadata| metadata.len() >= self.log.max_bytes)
                .unwrap_or(false);
        if !full {
            return Ok(());
        }
        // Drop our own handle before renaming. Other processes opened the file
        // with FILE_SHARE_DELETE, so their handles do not block the rotation.
        self.file.take();
        self.log.rotate_if_needed()?;
        self.file = Some(self.log.open()?);
        Ok(())
    }
}

impl Write for RotatingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.rotate_if_full()?;
        match self.file.as_mut() {
            Some(file) => file.write(buffer),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "the rotating writer has no open file",
            )),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_log() -> (tempfile::TempDir, RotatingLog) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let log = RotatingLog::new(dir.path().join("service.log"), 64, 2);
        (dir, log)
    }

    #[test]
    fn a_small_log_is_not_rotated() {
        let (_dir, log) = temp_log();
        log.append_line("small").expect("append");
        log.rotate().expect("rotate");
        assert!(log.current().is_file(), "small logs must stay in place");
        assert!(log.rotated().is_empty());
    }

    #[test]
    fn a_full_log_rotates_once_and_keeps_the_current_path() {
        let (_dir, log) = temp_log();
        log.append_line(&"x".repeat(64)).expect("append");
        log.rotate_if_needed().expect("rotate");
        assert!(!log.current().is_file());
        assert_eq!(log.rotated(), vec![log.path.with_extension("log.1")]);
        let mut file = log.open().expect("reopen");
        file.write_all(b"current").expect("write");
        drop(file);
        log.rotate_if_needed().expect("a second no-op rotation");
        assert!(log.current().is_file());
        assert!(std::fs::read_to_string(log.current())
            .expect("read")
            .contains("current"));
    }

    #[test]
    fn the_rotating_writer_replaces_its_handle_when_full() {
        let (_dir, log) = temp_log();
        let mut writer = RotatingWriter::open(log.clone()).expect("open");
        writer.write_all(b"0123456789").expect("write");
        writer.flush().expect("flush");
        writer
            .write_all("y".repeat(64).as_bytes())
            .expect("write past the cap");
        writer.flush().expect("flush");
        writer
            .write_all(b"z")
            .expect("a write after the cap rotates");
        writer.flush().expect("flush");
        assert!(log.path.is_file(), "the current log is recreated");
        let rotated = log.rotated();
        assert_eq!(rotated.len(), 1, "the old log was rotated");
        let rotated = std::fs::read_to_string(&rotated[0]).expect("read rotated");
        assert!(
            rotated.contains("yyyy"),
            "old output is preserved: {rotated}"
        );
        let current = std::fs::read_to_string(&log.path).expect("read current");
        assert_eq!(current, "z", "new output is in the current log: {current}");
    }
}
