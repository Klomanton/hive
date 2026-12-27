//! Locates the `fake-console` test binary that stands in for interactive `pi` in a PTY.

use std::io;
use std::path::PathBuf;

/// Deterministic banner printed by `fake-console` on startup (text without ANSI escapes).
pub const CONSOLE_BANNER: &str = "FAKE-CONSOLE READY";

/// Path to the fake-console binary, resolved the same way as [`crate::binary_path`].
pub fn console_binary_path() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("FAKE_CONSOLE_BIN") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("CARGO_BIN_EXE_fake-console") {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe()?;
    for ancestor in exe.ancestors().skip(1).take(6) {
        for candidate in [
            ancestor.join("fake-console"),
            ancestor.join("deps").join("fake-console"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "fake-console binary not found; build the workspace or set FAKE_CONSOLE_BIN",
    ))
}
