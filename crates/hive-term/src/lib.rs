//! Terminal pane support for the shell tab (T21).
//!
//! This crate isolates the terminal emulator and PTY backend from the rest of
//! hive. The concrete backend is planned around `iced_term` and is filled in by
//! T21. Dropping a pane terminates its whole process group so neither the shell
//! nor its children leak.

use std::path::Path;
use std::time::Duration;

use thiserror::Error;

/// Errors produced by [`TerminalPane`] operations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TerminalError {
    /// The shell or the PTY backend could not be started.
    #[error("failed to spawn terminal: {0}")]
    Spawn(String),
    /// Reading from or writing to the PTY failed.
    #[error("terminal I/O failed: {0}")]
    Io(String),
    /// The terminal or its shell has already exited.
    #[error("terminal is closed")]
    Closed,
    /// Waiting for expected output timed out.
    #[error("timed out waiting for terminal output")]
    Timeout,
}

/// A terminal pane running a shell in a project directory.
///
/// The future implementation wraps `iced_term` and keeps the PTY and the shell
/// child in their own process group. Dropping a pane closes it and kills the
/// whole process group, so neither the shell nor its descendants leak.
pub struct TerminalPane {
    // T21 replaces this placeholder with the PTY, terminal backend and child handle.
    _private: (),
}

impl TerminalPane {
    /// Spawns a shell in `cwd`.
    ///
    /// `shell` defaults to `$SHELL`, falling back to `/bin/sh`. `cwd` is the
    /// project directory the shell starts in. The PTY and the child live in
    /// their own process group.
    pub fn spawn(_cwd: &Path, _shell: Option<&str>) -> Result<TerminalPane, TerminalError> {
        todo!("T21: spawn a shell in its own process group inside a PTY")
    }

    /// Returns the shell process id.
    pub fn pid(&self) -> u32 {
        todo!("T21: return the shell process id")
    }

    /// Writes raw bytes to the PTY input.
    pub fn write(&mut self, _bytes: &[u8]) -> Result<(), TerminalError> {
        todo!("T21: write raw bytes to the PTY")
    }

    /// Sends one line to the shell, appending a newline.
    pub fn send_line(&mut self, _line: &str) -> Result<(), TerminalError> {
        todo!("T21: send a line to the shell")
    }

    /// Reads PTY output or the terminal snapshot until `needle` appears or
    /// `timeout` expires, returning the accumulated text.
    pub fn wait_for_output(
        &mut self,
        _needle: &str,
        _timeout: Duration,
    ) -> Result<String, TerminalError> {
        todo!("T21: wait for output text in the terminal")
    }

    /// Returns the current terminal screen text.
    pub fn screen_text(&self) -> String {
        todo!("T21: return the terminal screen text")
    }

    /// Resizes the terminal to `cols` by `rows` cells.
    pub fn resize(&mut self, _cols: u16, _rows: u16) -> Result<(), TerminalError> {
        todo!("T21: resize the PTY and terminal screen")
    }

    /// Kills the PTY and all child processes in the shell's process group.
    ///
    /// Idempotent: closing an already closed pane succeeds.
    pub fn close(&mut self) -> Result<(), TerminalError> {
        todo!("T21: close the PTY and kill the shell's process group")
    }

    /// Reports whether the shell process is still alive.
    pub fn is_alive(&self) -> bool {
        todo!("T21: report whether the shell process is alive")
    }
}

impl Drop for TerminalPane {
    /// Closes the pane and kills its process group so the PTY and children do
    /// not leak.
    fn drop(&mut self) {
        todo!("T21: close the pane and kill its process group on drop")
    }
}
