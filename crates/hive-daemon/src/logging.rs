//! File logger of the daemon: `logs/hived.log` with rotation 10 MB × 5, see spec §8.1.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum size of one log file before rotation.
pub const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;
/// How many rotated files are kept (`hived.log.1` … `hived.log.5`).
pub const ROTATED_FILES: usize = 5;

/// Append-only logger with size-based rotation.
#[derive(Debug)]
pub struct Logger {
    path: PathBuf,
    file: Mutex<File>,
}

impl Logger {
    pub fn new(logs_dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(logs_dir)?;
        let path = logs_dir.join("hived.log");
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            path,
            file: Mutex::new(file),
        })
    }

    /// Writes one `[timestamp] level message` line, rotating when the file exceeds 10 MB.
    pub fn log(&self, level: &str, message: &str) {
        let line = format!("[{}] {level} {message}\n", unix_seconds());
        let mut file = self
            .file
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if file.write_all(line.as_bytes()).is_err() {
            return;
        }
        let _ = file.flush();
        if file.metadata().map(|meta| meta.len()).unwrap_or(0) > MAX_LOG_BYTES {
            self.rotate(&mut file);
        }
    }

    fn rotate(&self, file: &mut File) {
        let path = &self.path;
        let oldest = rotated_path(path, ROTATED_FILES);
        let _ = fs::remove_file(oldest);
        for index in (1..ROTATED_FILES).rev() {
            let from = rotated_path(path, index);
            let to = rotated_path(path, index + 1);
            if from.exists() {
                let _ = fs::rename(&from, &to);
            }
        }
        let first = rotated_path(path, 1);
        if fs::rename(path, &first).is_ok() {
            if let Ok(fresh) = OpenOptions::new().create(true).append(true).open(path) {
                *file = fresh;
            }
        }
    }
}

fn rotated_path(path: &Path, index: usize) -> PathBuf {
    let mut rotated = path.as_os_str().to_os_string();
    rotated.push(format!(".{index}"));
    PathBuf::from(rotated)
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
