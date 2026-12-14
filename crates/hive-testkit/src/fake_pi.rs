//! Spawns the `fake-pi` binary and talks JSONL with it.

use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};

use serde_json::Value;
use tempfile::TempDir;

use crate::fixtures::scenario_path;

/// A running fake-pi process with its scenario and session paths.
#[derive(Debug)]
pub struct FakePi {
    pub child: Child,
    pub scenario: PathBuf,
    pub session_file: PathBuf,
    pub session_id: String,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    _dir: TempDir,
}

impl FakePi {
    /// Spawns fake-pi with the scenario file at `scenario`.
    pub fn spawn(scenario: impl AsRef<Path>) -> io::Result<Self> {
        let binary = locate_binary()?;
        let scenario = scenario.as_ref().to_path_buf();
        let dir = tempfile::tempdir()?;
        let session_file = dir.path().join("session.jsonl");
        let session_id = "fake-session-id".to_owned();
        std::fs::write(&session_file, b"")?;

        let mut child = Command::new(&binary)
            .arg("--scenario")
            .arg(&scenario)
            .env("FAKE_PI_SESSION_FILE", &session_file)
            .env("FAKE_PI_SESSION_ID", &session_id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;

        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("fake-pi stdout is not piped"))?;

        Ok(Self {
            child,
            scenario,
            session_file,
            session_id,
            stdin,
            stdout: BufReader::new(stdout),
            _dir: dir,
        })
    }

    /// Spawns fake-pi with a named scenario from `fixtures/scenarios/<name>.json`.
    pub fn spawn_named(name: &str) -> io::Result<Self> {
        Self::spawn(scenario_path(name))
    }

    /// Writes one JSONL command to fake-pi stdin.
    pub fn send_command(&mut self, command: &Value) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::new(ErrorKind::BrokenPipe, "fake-pi stdin is closed"))?;
        let line = serde_json::to_string(command)
            .map_err(|err| io::Error::new(ErrorKind::InvalidData, err))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    /// Reads the next JSONL record from fake-pi stdout.
    pub fn read_record(&mut self) -> io::Result<Value> {
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line)?;
        if read == 0 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "fake-pi closed stdout",
            ));
        }
        serde_json::from_str(line.trim_end_matches(['\r', '\n']))
            .map_err(|err| io::Error::new(ErrorKind::InvalidData, err))
    }

    /// Reads records until the response to `command` arrives.
    pub fn response_for(&mut self, command: &str) -> io::Result<Value> {
        for _ in 0..100 {
            let record = self.read_record()?;
            if record.get("type").and_then(Value::as_str) == Some("response")
                && record.get("command").and_then(Value::as_str) == Some(command)
            {
                return Ok(record);
            }
        }
        Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("fake-pi did not answer `{command}`"),
        ))
    }

    /// Closes stdin (orderly shutdown request) and waits for the process.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        drop(self.stdin.take());
        self.child.wait()
    }

    /// Kills the process.
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }
}

impl Drop for FakePi {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Path to the fake-pi binary, resolved the same way as [`FakePi::spawn`].
pub fn binary_path() -> io::Result<PathBuf> {
    locate_binary()
}

fn locate_binary() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("FAKE_PI_BIN") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("CARGO_BIN_EXE_fake-pi") {
        return Ok(PathBuf::from(path));
    }

    // Test executables live under `target/<profile>/`, possibly nested in `deps/` or a cargo
    // build-script directory. Walk up until the sibling fake-pi binary is found.
    let exe = std::env::current_exe()?;
    for ancestor in exe.ancestors().skip(1).take(6) {
        for candidate in [
            ancestor.join("fake-pi"),
            ancestor.join("deps").join("fake-pi"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(io::Error::new(
        ErrorKind::NotFound,
        "fake-pi binary not found; build the workspace or set FAKE_PI_BIN",
    ))
}
