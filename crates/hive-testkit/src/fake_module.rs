//! Locates the `fake-module` test binary that implements the external module protocol.

use std::io;
use std::path::PathBuf;

/// Path to the fake-module binary, resolved the same way as [`crate::binary_path`].
pub fn module_binary_path() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("FAKE_MODULE_BIN") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("CARGO_BIN_EXE_fake-module") {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe()?;
    for ancestor in exe.ancestors().skip(1).take(6) {
        for candidate in [
            ancestor.join("fake-module"),
            ancestor.join("deps").join("fake-module"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "fake-module binary not found; build the workspace or set FAKE_MODULE_BIN",
    ))
}
