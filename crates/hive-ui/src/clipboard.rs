//! Wayland clipboard access for console copy and terminal paste.
//!
//! Reading goes through `wl-paste` and writing through `wl-copy` (both from `wl-clipboard`).
//! Images are saved to a private `0600` file under the configured directory (`/tmp` by default)
//! and represented by their path; text is returned as-is and written verbatim to `wl-copy`
//! stdin. All process invocations are bounded by a timeout and a hung `wl-paste` or `wl-copy`
//! is killed.
//!
//! The binary paths can be overridden for tests and unusual setups with the `HIVE_WL_PASTE`
//! (`wl-paste`) and `HIVE_WL_COPY` (`wl-copy`) environment variables; the ones read by
//! [`Clipboard::from_env`] are [`WL_PASTE_ENV`] and [`WL_COPY_ENV`].

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Environment variable overriding the `wl-paste` binary path (used by tests).
pub const WL_PASTE_ENV: &str = "HIVE_WL_PASTE";
/// Environment variable overriding the `wl-copy` binary path (used by tests).
pub const WL_COPY_ENV: &str = "HIVE_WL_COPY";
/// Default directory where pasted images are saved.
pub const DEFAULT_PASTE_DIR: &str = "/tmp";
/// Default timeout for a single `wl-paste` invocation.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);
/// Prefix of the bracketed paste sequence expected by bracketed-paste-aware terminals.
pub const BRACKETED_PASTE_START: &[u8] = b"\x1b[200~";
/// Suffix of the bracketed paste sequence.
pub const BRACKETED_PASTE_END: &[u8] = b"\x1b[201~";

/// Serializes clipboard writes process-wide so rapid successive copies reach `wl-copy` in call
/// order and cannot overwrite each other out of order.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn write_lock() -> MutexGuard<'static, ()> {
    WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Result of reading the current Wayland clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardContent {
    /// Plain text from the clipboard.
    Text(String),
    /// Path of a saved clipboard image file.
    Image(PathBuf),
    /// Clipboard is empty or contains nothing we can paste.
    Empty,
}

impl ClipboardContent {
    /// Text payload to paste as terminal input.
    ///
    /// Text is returned unchanged (line endings are not rewritten); an image becomes its
    /// absolute file path followed by a space; [`ClipboardContent::Empty`] has no payload.
    pub fn payload_text(&self) -> Option<String> {
        match self {
            Self::Text(text) if !text.is_empty() => Some(text.clone()),
            Self::Image(path) => Some(format!("{} ", path.display())),
            _ => None,
        }
    }
}

/// Error of one clipboard read or write. Deliberately carries no clipboard contents or command
/// output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardError {
    /// `wl-paste` or `wl-copy` could not be spawned (usually not installed).
    Unavailable,
    /// `wl-paste` or `wl-copy` did not finish before the timeout and was killed.
    Timeout,
    /// `wl-paste` or `wl-copy` failed, produced unreadable output or the image could not be
    /// saved.
    Failed,
}

/// Injectable clipboard access: reader/writer binary paths, output directory and process
/// timeout.
#[derive(Debug, Clone)]
pub struct Clipboard {
    binary: PathBuf,
    copy_binary: PathBuf,
    directory: PathBuf,
    timeout: Duration,
}

impl Clipboard {
    /// Builds the clipboard from the environment: `HIVE_WL_PASTE` (or `wl-paste` from `PATH`),
    /// `HIVE_WL_COPY` (or `wl-copy` from `PATH`) and `/tmp` as the image directory.
    pub fn from_env() -> Self {
        Self {
            binary: binary_from_env(WL_PASTE_ENV, "wl-paste"),
            copy_binary: binary_from_env(WL_COPY_ENV, "wl-copy"),
            directory: PathBuf::from(DEFAULT_PASTE_DIR),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Builds a clipboard with an explicit `wl-paste` binary and image output directory; the
    /// write side defaults to `wl-copy` from `PATH` until overridden with
    /// [`Clipboard::with_copy_binary`].
    pub fn new(binary: impl Into<PathBuf>, directory: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            copy_binary: PathBuf::from("wl-copy"),
            directory: directory.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Overrides the `wl-copy` binary used by [`Clipboard::write_text`].
    pub fn with_copy_binary(mut self, binary: impl Into<PathBuf>) -> Self {
        self.copy_binary = binary.into();
        self
    }

    /// Overrides the per-process timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Reads the clipboard: an `image/*` entry is saved to a private file, otherwise text is
    /// read with `--no-newline`. An empty clipboard yields [`ClipboardContent::Empty`].
    pub fn read(&self) -> Result<ClipboardContent, ClipboardError> {
        let Some(types) = self.run(&["--list-types"])? else {
            return Ok(ClipboardContent::Empty);
        };
        let types_text = String::from_utf8_lossy(&types);
        if let Some(mime) = select_image_type(&types_text) {
            let Some(bytes) = self.run(&["--type", mime])? else {
                return Ok(ClipboardContent::Empty);
            };
            if bytes.is_empty() {
                return Ok(ClipboardContent::Empty);
            }
            let extension = image_extension(mime);
            let path = self.save_image(&bytes, extension)?;
            return Ok(ClipboardContent::Image(path));
        }
        let Some(text) = self.run(&["--no-newline"])? else {
            return Ok(ClipboardContent::Empty);
        };
        if text.is_empty() {
            return Ok(ClipboardContent::Empty);
        }
        Ok(ClipboardContent::Text(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }

    /// Writes `text` to the clipboard through `wl-copy` (or the `HIVE_WL_COPY` override) on
    /// stdin, bounded by the clipboard timeout. Writes are serialized process-wide so rapid
    /// successive copies finish in call order.
    ///
    /// Returns `Ok(())` when `wl-copy` exits successfully (even if the stdin writer thread is
    /// still draining after the child exits), [`ClipboardError::Unavailable`] when the binary
    /// cannot be spawned, [`ClipboardError::Timeout`] when it does not finish in time (the child
    /// is killed), and [`ClipboardError::Failed`] otherwise. Errors never carry the clipboard
    /// text.
    pub fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        let _guard = write_lock();
        let mut child = Command::new(&self.copy_binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(spawn_error)?;
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ClipboardError::Failed);
        };
        // Feed stdin from a background thread so a child that never drains its input cannot
        // block the timeout loop below.
        let bytes = text.as_bytes().to_vec();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = stdin
                .write_all(&bytes)
                .and_then(|()| stdin.flush())
                .map_err(|_| ());
            // `stdin` is dropped here, closing the pipe so `wl-copy` sees EOF.
            let _ = sender.send(result);
        });

        let deadline = Instant::now() + self.timeout;
        let status = wait_for_child(&mut child, deadline)?;
        if !status.success() {
            return Err(ClipboardError::Failed);
        }
        // Give the stdin writer only the remaining budget (never overshooting the deadline),
        // but do not turn a successful child into a timeout/failure if the writer thread is
        // still draining or hit a closed pipe after the child exited 0.
        let remaining = deadline.saturating_duration_since(Instant::now());
        let _ = receiver.recv_timeout(remaining);
        Ok(())
    }

    fn save_image(&self, bytes: &[u8], extension: &str) -> Result<PathBuf, ClipboardError> {
        let stamp = format_timestamp(SystemTime::now());
        let base = format!("hive-paste-{stamp}-{}", std::process::id());
        for attempt in 0..10_000u32 {
            let name = if attempt == 0 {
                format!("{base}.{extension}")
            } else {
                format!("{base}-{attempt}.{extension}")
            };
            let path = self.directory.join(name);
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true).mode(0o600);
            match options.open(&path) {
                Ok(mut file) => {
                    let result = file
                        .write_all(bytes)
                        .and_then(|_| file.set_permissions(fs::Permissions::from_mode(0o600)));
                    if result.is_err() {
                        let _ = fs::remove_file(&path);
                        return Err(ClipboardError::Failed);
                    }
                    return Ok(path);
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(ClipboardError::Failed),
            }
        }
        Err(ClipboardError::Failed)
    }

    /// Runs one `wl-paste` invocation. Returns `Ok(None)` when the command failed because the
    /// Wayland selection is empty (`wl-paste` prints "Nothing is copied" and exits non-zero),
    /// which callers treat as [`ClipboardContent::Empty`] rather than an error.
    fn run(&self, args: &[&str]) -> Result<Option<Vec<u8>>, ClipboardError> {
        let mut child = Command::new(&self.binary)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(spawn_error)?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ClipboardError::Failed);
        };
        let stdout_receiver = spawn_reader(stdout);
        let stderr_receiver = spawn_reader(stderr);

        let deadline = Instant::now() + self.timeout;
        let status = wait_for_child(&mut child, deadline)?;
        let remaining = remaining_until(deadline)?;
        let output = receive_output(&stdout_receiver, remaining)?;
        let remaining = remaining_until(deadline)?;
        let error_output = receive_output(&stderr_receiver, remaining)?;
        if status.success() {
            return Ok(Some(output));
        }
        if is_nothing_copied(&output) || is_nothing_copied(&error_output) {
            return Ok(None);
        }
        Err(ClipboardError::Failed)
    }
}

/// Waits for `child` until `deadline`, killing it and returning [`ClipboardError::Timeout`]
/// when the deadline is reached; sleeps at most the remaining time so the wait never overshoots.
fn wait_for_child(child: &mut Child, deadline: Instant) -> Result<ExitStatus, ClipboardError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ClipboardError::Timeout);
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(5)));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ClipboardError::Failed);
            }
        }
    }
}

/// Remaining time until `deadline`, or [`ClipboardError::Timeout`] once the deadline passed.
fn remaining_until(deadline: Instant) -> Result<Duration, ClipboardError> {
    let now = Instant::now();
    if now >= deadline {
        Err(ClipboardError::Timeout)
    } else {
        Ok(deadline - now)
    }
}

fn binary_from_env(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}

fn spawn_error(err: io::Error) -> ClipboardError {
    if err.kind() == io::ErrorKind::NotFound {
        ClipboardError::Unavailable
    } else {
        ClipboardError::Failed
    }
}

fn spawn_reader<R>(mut reader: R) -> mpsc::Receiver<io::Result<Vec<u8>>>
where
    R: Read + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let result = reader.read_to_end(&mut buffer).map(|_| buffer);
        let _ = sender.send(result);
    });
    receiver
}

fn receive_output(
    receiver: &mpsc::Receiver<io::Result<Vec<u8>>>,
    remaining: Duration,
) -> Result<Vec<u8>, ClipboardError> {
    match receiver.recv_timeout(remaining) {
        Ok(Ok(buffer)) => Ok(buffer),
        Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => Err(ClipboardError::Failed),
        Err(RecvTimeoutError::Timeout) => Err(ClipboardError::Timeout),
    }
}

fn is_nothing_copied(output: &[u8]) -> bool {
    String::from_utf8_lossy(output).contains("Nothing is copied")
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::from_env()
    }
}

/// Encodes pasted text for the PTY, wrapping it in bracketed-paste markers when the terminal
/// enabled bracketed paste mode. Line endings are passed through unchanged.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if !bracketed {
        return text.as_bytes().to_vec();
    }
    // Pasting text that contains the closing marker would end bracketed paste early and let
    // the rest of the clipboard content be interpreted as terminal input; strip every copy
    // before wrapping the payload.
    let sanitized = text.replace("\x1b[201~", "");
    let mut bytes = Vec::with_capacity(
        BRACKETED_PASTE_START.len() + sanitized.len() + BRACKETED_PASTE_END.len(),
    );
    bytes.extend_from_slice(BRACKETED_PASTE_START);
    bytes.extend_from_slice(sanitized.as_bytes());
    bytes.extend_from_slice(BRACKETED_PASTE_END);
    bytes
}

fn select_image_type(types: &str) -> Option<&str> {
    let mut first_image = None;
    for line in types.lines() {
        let mime = line.split(';').next().unwrap_or("").trim();
        if mime.is_empty() {
            continue;
        }
        if mime.eq_ignore_ascii_case("image/png") {
            return Some(mime);
        }
        if first_image.is_none()
            && mime
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
        {
            first_image = Some(mime);
        }
    }
    first_image
}

fn image_extension(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        _ => "png",
    }
}

fn format_timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let second_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = second_of_day / 3600;
    let minute = (second_of_day % 3600) / 60;
    let second = second_of_day % 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

/// Converts days since 1970-01-01 into a civil `(year, month, day)` date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (year + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_formats_utc_filename_stamp() {
        let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        assert_eq!(format_timestamp(time), "20231114-221320");
    }

    #[test]
    fn image_type_prefers_png_and_falls_back_to_first_image() {
        assert_eq!(
            select_image_type("text/plain\nimage/jpeg\nimage/png\n"),
            Some("image/png")
        );
        assert_eq!(
            select_image_type("text/plain;charset=utf-8\nimage/webp\nimage/jpeg\n"),
            Some("image/webp")
        );
        assert_eq!(select_image_type("text/plain\n"), None);
    }
}
