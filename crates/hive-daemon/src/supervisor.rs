//! Console session supervisor: one interactive `pi` TUI process per session inside a PTY.
//!
//! The daemon owns the `RawPty`, keeps a 512 KiB output ring for late-joining clients and
//! forwards raw PTY chunks to the actor as `Update::Output`. There is no RPC framing: input is
//! written straight to the PTY and output is streamed as raw bytes. The reader thread also scans
//! output for pi's OSC 7501 Program Status Protocol reports and sends them as
//! `Update::ProgramStatus`, so the daemon tracks live session state instead of only spawn/exit.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use hive_core::{SessionId, SessionState};
use hive_term::{RawExit, RawPty, TerminalError};
use tokio::sync::mpsc;

use crate::program_status::{PiProgramStatus, ProgramStatusParser};

/// Capacity of the per-session output ring buffer (512 KiB).
pub const OUTPUT_RING_CAP: usize = 512 * 1024;
/// Default PTY dimensions for console sessions.
pub const DEFAULT_COLS: u16 = 200;
pub const DEFAULT_ROWS: u16 = 50;
/// Bounds for client-requested terminal sizes.
pub const MIN_COLS: u16 = 1;
pub const MAX_COLS: u16 = 500;
pub const MIN_ROWS: u16 = 1;
pub const MAX_ROWS: u16 = 200;
/// Raw read chunk size for the PTY reader thread.
const READ_CHUNK: usize = 8192;

/// Updates sent by the console reader thread to the daemon actor.
#[derive(Debug)]
pub enum Update {
    Output {
        session_id: SessionId,
        pid: u32,
        seq: u64,
        data: Vec<u8>,
    },
    Exited {
        session_id: SessionId,
        pid: u32,
        code: Option<i32>,
        signal: Option<i32>,
    },
    ProgramStatus {
        session_id: SessionId,
        pid: u32,
        status: PiProgramStatus,
        message: Option<String>,
    },
}

/// Parameters for spawning one console `pi` session.
#[derive(Debug, Clone)]
pub struct ConsoleSpawn {
    pub binary: PathBuf,
    pub cwd: PathBuf,
    pub session_id: SessionId,
    pub session_file: Option<PathBuf>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub preset: Option<String>,
    pub session_dir: Option<PathBuf>,
    pub extra_args: Vec<String>,
    pub initial_prompt: Option<String>,
}

impl ConsoleSpawn {
    /// Builds the `pi` console command line (never `--mode rpc`).
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        match self.session_file.as_ref().filter(|path| path.exists()) {
            Some(file) => {
                args.push("--session".to_owned());
                args.push(file.to_string_lossy().into_owned());
            }
            None => {
                args.push("--session-id".to_owned());
                args.push(self.session_id.as_str().to_owned());
            }
        }
        if let Some(name) = self.name.as_deref() {
            args.push("--name".to_owned());
            args.push(name.to_owned());
        }
        if let Some(model) = self.model.as_deref().filter(|value| !value.is_empty()) {
            args.push("--model".to_owned());
            args.push(model.to_owned());
        }
        if let Some(thinking) = self.thinking.as_deref().filter(|value| !value.is_empty()) {
            args.push("--thinking".to_owned());
            args.push(thinking.to_owned());
        }
        if let Some(preset) = self.preset.as_deref().filter(|value| !value.is_empty()) {
            args.push("--preset".to_owned());
            args.push(preset.to_owned());
        }
        if let Some(dir) = &self.session_dir {
            args.push("--session-dir".to_owned());
            args.push(dir.to_string_lossy().into_owned());
        }
        args.extend(self.extra_args.iter().cloned());
        if let Some(prompt) = self
            .initial_prompt
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            args.push("--".to_owned());
            args.push(prompt.to_owned());
        }
        args
    }
}

/// Output ring and dimensions protected by one lock so snapshots are consistent with `seq`.
#[derive(Debug)]
struct OutputState {
    seq: u64,
    ring: VecDeque<u8>,
    cols: u16,
    rows: u16,
}

impl OutputState {
    fn new(cols: u16, rows: u16) -> Self {
        Self {
            seq: 0,
            ring: VecDeque::new(),
            cols,
            rows,
        }
    }

    fn push(&mut self, chunk: &[u8]) -> u64 {
        self.ring.extend(chunk.iter().copied());
        if self.ring.len() > OUTPUT_RING_CAP {
            let excess = self.ring.len() - OUTPUT_RING_CAP;
            self.ring.drain(..excess);
        }
        self.seq += 1;
        self.seq
    }

    fn snapshot(&self) -> (u64, Vec<u8>, u16, u16) {
        (
            self.seq,
            self.ring.iter().copied().collect(),
            self.cols,
            self.rows,
        )
    }
}

/// One live console `pi` process owned by the daemon.
#[derive(Debug)]
pub struct ConsoleSession {
    id: SessionId,
    pid: u32,
    pty: RawPty,
    state: Mutex<SessionState>,
    /// Serializes state transitions with their persist/publish side effects.
    transition: Mutex<()>,
    last_error: Mutex<Option<String>>,
    output: Mutex<OutputState>,
}

impl ConsoleSession {
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn state(&self) -> SessionState {
        *lock(&self.state)
    }

    /// Serializes state transitions and their persist/publish side effects for this session.
    pub fn lock_transition(&self) -> MutexGuard<'_, ()> {
        lock(&self.transition)
    }

    /// Stores the new state, returning `true` when it has changed.
    pub fn set_state(&self, next: SessionState) -> bool {
        let mut current = lock(&self.state);
        if *current == next {
            false
        } else {
            *current = next;
            true
        }
    }

    /// Moves a live (non-terminal) session to `next`; refuses to leave a terminal state.
    ///
    /// Returns `false` without writing when the current state is already terminal. Callers must
    /// hold [`Self::lock_transition`] to serialize the check with persist/publish.
    pub fn transition_from_live(&self, next: SessionState) -> bool {
        transition_from_live(&self.state, next)
    }

    /// Compare-and-set: moves `current` to `next` only when the state is still `current`.
    pub fn set_state_if(&self, current: SessionState, next: SessionState) -> bool {
        let mut state = lock(&self.state);
        if *state != current || current == next {
            return false;
        }
        *state = next;
        true
    }

    pub fn last_error(&self) -> Option<String> {
        lock(&self.last_error).clone()
    }

    pub fn set_last_error(&self, error: Option<String>) {
        *lock(&self.last_error) = error;
    }

    /// Writes raw bytes to the console PTY.
    pub fn write(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        self.pty.write(bytes)
    }

    /// Clamps and applies a PTY resize, recording the new dimensions.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        let cols = cols.clamp(MIN_COLS, MAX_COLS);
        let rows = rows.clamp(MIN_ROWS, MAX_ROWS);
        self.pty.resize(cols, rows)?;
        let mut output = lock(&self.output);
        output.cols = cols;
        output.rows = rows;
        Ok(())
    }

    /// Returns `(out_seq, ring_bytes, cols, rows, alive)` for terminal snapshots.
    pub fn snapshot(&self) -> (u64, Vec<u8>, u16, u16, bool) {
        let output = lock(&self.output);
        let alive = self.pty.is_alive();
        let (seq, data, cols, rows) = output.snapshot();
        (seq, data, cols, rows, alive)
    }

    pub fn is_alive(&self) -> bool {
        self.pty.is_alive()
    }

    /// Sends a signal to the console process group/session.
    pub fn signal_group(&self, signal: i32) {
        self.pty.signal_group(signal);
    }

    /// Terminates surviving process-group/session members after the leader exited.
    pub fn terminate_remaining(&self, grace: std::time::Duration) {
        self.pty.terminate_remaining(grace);
    }

    /// Terminates and reaps the console child process group.
    pub fn kill(&self) -> Result<(), TerminalError> {
        self.pty.kill()
    }

    fn push_output(&self, chunk: &[u8]) -> u64 {
        lock(&self.output).push(chunk)
    }
}

/// Spawns a console `pi` process without starting its I/O threads yet.
///
/// The caller must register the returned session before calling [`start_io`], so an immediate
/// exit can never race ahead of the live-session map insertion.
///
/// `PI_PROGRAM_STATUS=1` forces pi to emit OSC 7501 program status reports (working, blocked,
/// done, error, idle) without waiting for a terminal support query/reply, since hive consumes
/// those sequences itself as the terminal.
pub fn start(spec: ConsoleSpawn) -> Result<Arc<ConsoleSession>, TerminalError> {
    let args = spec.args();
    let env = [
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("PI_PROGRAM_STATUS".to_owned(), "1".to_owned()),
    ];
    let binary = spec.binary.to_string_lossy().into_owned();
    let pty = RawPty::spawn(&spec.cwd, &binary, &args, &env, DEFAULT_COLS, DEFAULT_ROWS)?;
    let pid = pty.pid();
    let session = Arc::new(ConsoleSession {
        id: spec.session_id,
        pid,
        pty,
        state: Mutex::new(SessionState::Starting),
        transition: Mutex::new(()),
        last_error: Mutex::new(None),
        output: Mutex::new(OutputState::new(DEFAULT_COLS, DEFAULT_ROWS)),
    });
    Ok(session)
}

/// Starts the PTY reader thread and the dedicated leader waiter thread for `session`.
///
/// The reader ends on EOF/EIO; the waiter blocks until the session leader exits, sends exactly
/// one `Update::Exited`, and lets the daemon reap/kill trailing session members.
pub fn start_io(
    session: &Arc<ConsoleSession>,
    updates: mpsc::UnboundedSender<Update>,
) -> Result<(), TerminalError> {
    let mut reader = session.pty.reader()?;
    let pid = session.pid;
    let reader_session = Arc::clone(session);
    let reader_id = session.id.clone();
    let read_updates = updates.clone();
    thread::Builder::new()
        .name(format!("console-read-{pid}"))
        .spawn(move || {
            let mut buf = [0u8; READ_CHUNK];
            let mut parser = ProgramStatusParser::new();
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        let seq = reader_session.push_output(chunk);
                        if read_updates
                            .send(Update::Output {
                                session_id: reader_id.clone(),
                                pid,
                                seq,
                                data: chunk.to_vec(),
                            })
                            .is_err()
                        {
                            break;
                        }
                        let mut send_failed = false;
                        for report in parser.feed(chunk) {
                            if read_updates
                                .send(Update::ProgramStatus {
                                    session_id: reader_id.clone(),
                                    pid,
                                    status: report.status,
                                    message: report.message,
                                })
                                .is_err()
                            {
                                send_failed = true;
                                break;
                            }
                        }
                        if send_failed {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|err| TerminalError::Io(format!("cannot start console reader: {err}")))?;

    let waiter_session = Arc::clone(session);
    let waiter_id = session.id.clone();
    let waiter = thread::Builder::new()
        .name(format!("console-wait-{pid}"))
        .spawn(move || {
            let (code, signal) = match waiter_session.pty.wait() {
                Ok(RawExit::Exited(code)) => (Some(code), None),
                Ok(RawExit::Signaled(signal)) => (None, Some(signal)),
                Err(_) => (None, None),
            };
            let _ = updates.send(Update::Exited {
                session_id: waiter_id,
                pid,
                code,
                signal,
            });
        });
    if let Err(err) = waiter {
        let _ = session.kill();
        return Err(TerminalError::Io(format!(
            "cannot start console waiter: {err}"
        )));
    }
    Ok(())
}

/// Moves a non-terminal session state to `next`, refusing to leave a terminal state.
fn transition_from_live(state: &Mutex<SessionState>, next: SessionState) -> bool {
    let mut current = lock(state);
    if current.is_terminal() {
        return false;
    }
    *current = next;
    true
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_from_live_never_leaves_terminal_state_and_terminal_transition_wins() {
        for terminal in [SessionState::Stopped, SessionState::Error] {
            let state = Mutex::new(terminal);
            for next in [
                SessionState::Running,
                SessionState::WaitingUser,
                SessionState::Idle,
                SessionState::Starting,
            ] {
                assert!(
                    !transition_from_live(&state, next),
                    "must refuse {terminal:?} -> {next:?}"
                );
                assert_eq!(*lock(&state), terminal);
            }
        }

        // A terminal transition performed under the per-session transition lock wins: a later
        // live program-status transition is refused and leaves the terminal state intact.
        let state = Mutex::new(SessionState::Running);
        let transition = Mutex::new(());
        {
            let _guard = lock(&transition);
            *lock(&state) = SessionState::Stopped;
        }
        {
            let _guard = lock(&transition);
            assert!(!transition_from_live(&state, SessionState::WaitingUser));
        }
        assert_eq!(*lock(&state), SessionState::Stopped);

        // When the live transition runs first, the serialized terminal transition still wins.
        *lock(&state) = SessionState::Running;
        {
            let _guard = lock(&transition);
            assert!(transition_from_live(&state, SessionState::WaitingUser));
        }
        {
            let _guard = lock(&transition);
            assert!(!lock(&state).is_terminal());
            *lock(&state) = SessionState::Stopped;
        }
        assert_eq!(*lock(&state), SessionState::Stopped);
    }

    #[test]
    fn output_ring_and_seq_snapshot_are_atomic_under_concurrency() {
        const CHUNK_SIZE: usize = 8;
        const PUSHES: u64 = 2000;
        let state = Arc::new(Mutex::new(OutputState::new(DEFAULT_COLS, DEFAULT_ROWS)));
        let writer_state = Arc::clone(&state);
        let writer = thread::spawn(move || {
            for _ in 0..PUSHES {
                lock(&writer_state).push(&[b'x'; CHUNK_SIZE]);
            }
        });
        let mut saw_done = false;
        for _ in 0..200_000 {
            let (seq, data, _, _) = lock(&state).snapshot();
            assert_eq!(
                data.len() as u64,
                seq * CHUNK_SIZE as u64,
                "snapshot seq {seq} was paired with inconsistent ring bytes"
            );
            if seq == PUSHES {
                saw_done = true;
                break;
            }
            thread::yield_now();
        }
        writer.join().expect("writer thread");
        assert!(
            saw_done || lock(&state).snapshot().0 == PUSHES,
            "writer did not finish"
        );
    }
}
