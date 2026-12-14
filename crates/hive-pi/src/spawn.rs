//! Spawning `pi --mode rpc`, see spec §5.1.
//!
//! T3 implements the supervisor side: process group, cwd, session id, pipes. The skeleton only
//! fixes the public shape.

use std::path::PathBuf;
use std::process::Child;

use crate::PiError;

/// Arguments of one pi process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnOptions {
    /// `pi.binary` from the config.
    pub binary: PathBuf,
    /// Project directory (`cwd` of the process).
    pub cwd: PathBuf,
    /// hive session UUID, passed as `--session-id`.
    pub session_id: Option<String>,
    /// Existing pi session file for resume, passed as `--session`.
    pub session_file: Option<PathBuf>,
    /// Display name, passed as `--name`.
    pub name: Option<String>,
    /// `provider/model`, passed as `--model`.
    pub model: Option<String>,
    /// Passed as `--provider`.
    pub provider: Option<String>,
    /// Passed as `--thinking`.
    pub thinking: Option<String>,
    /// Passed as `--preset`.
    pub preset: Option<String>,
    /// Passed as `--session-dir`.
    pub session_dir: Option<PathBuf>,
    /// `pi.extra_args` from the config.
    pub extra_args: Vec<String>,
}

impl Default for SpawnOptions {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("pi"),
            cwd: PathBuf::from("."),
            session_id: None,
            session_file: None,
            name: None,
            model: None,
            provider: None,
            thinking: None,
            preset: None,
            session_dir: None,
            extra_args: Vec::new(),
        }
    }
}

/// A running pi process. The supervisor owns the child process group.
#[derive(Debug)]
pub struct PiProcess {
    child: Child,
}

impl PiProcess {
    /// Wraps an already spawned child (used by tests with fake-pi).
    pub fn from_child(child: Child) -> Self {
        Self { child }
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

/// Spawns `pi --mode rpc` for one hive session.
pub fn spawn(_options: &SpawnOptions) -> Result<PiProcess, PiError> {
    todo!("T3: spawn pi --mode rpc with process group, cwd and JSONL pipes")
}
