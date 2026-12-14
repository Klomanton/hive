//! Spawning `pi --mode rpc`, see spec §5.1.
//!
//! The supervisor owns the process group; this module only builds the command line, sets the
//! project directory and hands out the JSONL pipes.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};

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

impl SpawnOptions {
    /// Full argument vector after the binary, in the order of spec §5.1.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec!["--mode".to_owned(), "rpc".to_owned()];
        match (&self.session_file, &self.session_id) {
            (Some(file), _) => {
                args.push("--session".to_owned());
                args.push(file.to_string_lossy().into_owned());
            }
            (None, Some(id)) => {
                args.push("--session-id".to_owned());
                args.push(id.clone());
            }
            (None, None) => {}
        }
        if let Some(name) = &self.name {
            args.push("--name".to_owned());
            args.push(name.clone());
        }
        if let Some(model) = &self.model {
            args.push("--model".to_owned());
            args.push(model.clone());
        }
        if let Some(provider) = &self.provider {
            args.push("--provider".to_owned());
            args.push(provider.clone());
        }
        if let Some(thinking) = &self.thinking {
            args.push("--thinking".to_owned());
            args.push(thinking.clone());
        }
        if let Some(preset) = &self.preset {
            args.push("--preset".to_owned());
            args.push(preset.clone());
        }
        if let Some(dir) = &self.session_dir {
            args.push("--session-dir".to_owned());
            args.push(dir.to_string_lossy().into_owned());
        }
        args.extend(self.extra_args.iter().cloned());
        args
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

    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, PiError> {
        Ok(self.child.try_wait()?)
    }

    pub fn wait(&mut self) -> Result<ExitStatus, PiError> {
        Ok(self.child.wait()?)
    }

    pub fn kill(&mut self) -> Result<(), PiError> {
        Ok(self.child.kill()?)
    }
}

/// Spawns `pi --mode rpc` for one hive session.
pub fn spawn(options: &SpawnOptions) -> Result<PiProcess, PiError> {
    let mut command = Command::new(&options.binary);
    command.args(options.args());
    command.current_dir(&options.cwd);
    command.stdin(Stdio::piped());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    // Own process group: killing the group on `hived` shutdown leaves no orphaned pi.
    command.process_group(0);
    let child = command.spawn()?;
    Ok(PiProcess::from_child(child))
}
