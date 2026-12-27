//! Terminal pane support for the shell tab (T21).
//!
//! This crate isolates the terminal emulator and PTY backend from the rest of
//! hive. The backend is a small Linux-only PTY implementation on top of
//! `libc::forkpty`: the shell becomes a session leader with its own
//! controlling terminal, so its process group and session can be terminated as
//! a whole. Dropping a pane terminates the shell and all of its descendants so
//! nothing leaks.

use std::cell::Cell;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::RawFd;
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;

pub mod console;
pub use console::{RawExit, RawPty, RawReader};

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

/// Default terminal size used when the pane is spawned.
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;

/// How long `close` waits for the session to die after `SIGTERM`.
const TERM_GRACE: Duration = Duration::from_millis(500);
/// How long `close` waits for the session to die after `SIGKILL`.
const KILL_GRACE: Duration = Duration::from_millis(500);
/// How long `write` waits for the PTY to become writable.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time a single `poll` call blocks while waiting for output.
const POLL_SLICE: Duration = Duration::from_millis(50);
/// Upper bound on accumulated raw and screen text; older bytes are dropped.
const MAX_BUFFER_BYTES: usize = 64 * 1024;

/// A terminal pane running a shell in a project directory.
///
/// The pane owns a PTY master file descriptor and the shell child, which is a
/// session leader with its own controlling terminal. Dropping a pane closes it
/// and kills the whole session, so neither the shell nor its descendants leak.
pub struct TerminalPane {
    master: Option<RawFd>,
    pid: u32,
    closed: bool,
    eof: bool,
    reaped: Cell<bool>,
    raw: String,
    screen: ScreenFilter,
    pending: Vec<u8>,
}

impl TerminalPane {
    /// Spawns a shell in `cwd`.
    ///
    /// `shell` defaults to `$SHELL`, falling back to `/bin/sh`. `cwd` is the
    /// project directory the shell starts in. The PTY and the child live in
    /// their own process group.
    pub fn spawn(cwd: &Path, shell: Option<&str>) -> Result<TerminalPane, TerminalError> {
        let shell = shell
            .map(str::to_owned)
            .or_else(|| std::env::var("SHELL").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "/bin/sh".to_string());

        if !cwd.is_dir() {
            return Err(TerminalError::Spawn(format!(
                "working directory {} is not a directory",
                cwd.display()
            )));
        }

        // Everything the child needs is prepared before `forkpty`: in the
        // child we only perform async-signal-safe calls (`chdir`, `execve`,
        // `_exit`), with both argv and the full environment already built.
        let shell_path = resolve_shell(&shell);
        let c_shell = CString::new(shell_path.as_os_str().as_bytes())
            .map_err(|_| TerminalError::Spawn("shell path contains a NUL byte".to_string()))?;
        let c_cwd = CString::new(cwd.as_os_str().as_bytes()).map_err(|_| {
            TerminalError::Spawn("working directory path contains a NUL byte".to_string())
        })?;
        let env_strings = build_child_env()?;
        let envp: Vec<*const libc::c_char> = env_strings
            .iter()
            .map(|entry| entry.as_ptr())
            .chain(std::iter::once(ptr::null()))
            .collect();
        let argv: [*const libc::c_char; 2] = [c_shell.as_ptr(), ptr::null()];
        let winsize = libc::winsize {
            ws_row: DEFAULT_ROWS,
            ws_col: DEFAULT_COLS,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        let mut master: libc::c_int = -1;
        let pid = unsafe {
            libc::forkpty(
                &mut master,
                ptr::null_mut(),
                ptr::null(),
                &winsize as *const libc::winsize,
            )
        };
        if pid < 0 {
            return Err(TerminalError::Spawn(format!(
                "forkpty failed: {}",
                io::Error::last_os_error()
            )));
        }

        if pid == 0 {
            // Child: `forkpty` already called `setsid` and made the PTY slave
            // our controlling terminal and stdin/stdout/stderr. Only
            // async-signal-safe calls run here: no allocation and no locks.
            unsafe {
                if libc::chdir(c_cwd.as_ptr()) != 0 {
                    libc::_exit(126);
                }
                libc::execve(c_shell.as_ptr(), argv.as_ptr(), envp.as_ptr());
                libc::_exit(127);
            }
        }

        if master < 0 {
            // Defensive: forkpty reported a child but no master descriptor.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                let mut status: libc::c_int = 0;
                libc::waitpid(pid, &mut status, 0);
            }
            return Err(TerminalError::Spawn(
                "forkpty returned no master descriptor".to_string(),
            ));
        }

        // Parent: non-blocking reads plus close-on-exec so other panes' shells
        // do not inherit this master descriptor.
        unsafe {
            let flags = libc::fcntl(master, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
            let fd_flags = libc::fcntl(master, libc::F_GETFD);
            if fd_flags >= 0 {
                libc::fcntl(master, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
            }
        }

        Ok(TerminalPane {
            master: Some(master),
            pid: pid as u32,
            closed: false,
            eof: false,
            reaped: Cell::new(false),
            raw: String::new(),
            screen: ScreenFilter::default(),
            pending: Vec::new(),
        })
    }

    /// Returns the shell process id.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Writes raw bytes to the PTY input.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), TerminalError> {
        if self.closed {
            return Err(TerminalError::Closed);
        }
        let Some(fd) = self.master else {
            return Err(TerminalError::Closed);
        };

        let deadline = Instant::now() + WRITE_TIMEOUT;
        let mut written = 0usize;
        while written < bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    bytes[written..].as_ptr().cast::<libc::c_void>(),
                    bytes.len() - written,
                )
            };
            if n > 0 {
                written += n as usize;
                continue;
            }
            if n == 0 {
                return Err(TerminalError::Io(
                    "write to PTY returned zero bytes".to_string(),
                ));
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(code) if code == libc::EAGAIN || code == libc::EWOULDBLOCK => {
                    if Instant::now() >= deadline {
                        return Err(TerminalError::Io("timed out writing to PTY".to_string()));
                    }
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    let rc = unsafe { libc::poll(&mut pfd, 1, POLL_SLICE.as_millis() as i32) };
                    if rc < 0 {
                        let poll_err = io::Error::last_os_error();
                        if poll_err.raw_os_error() == Some(libc::EINTR) {
                            continue;
                        }
                        return Err(TerminalError::Io(format!(
                            "poll for PTY write failed: {poll_err}"
                        )));
                    }
                }
                Some(libc::EIO) | Some(libc::EPIPE) => return Err(TerminalError::Closed),
                _ => return Err(TerminalError::Io(format!("write to PTY failed: {err}"))),
            }
        }
        Ok(())
    }

    /// Sends one line to the shell, appending a newline.
    pub fn send_line(&mut self, line: &str) -> Result<(), TerminalError> {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        self.write(&bytes)
    }

    /// Reads PTY output or the terminal snapshot until `needle` appears or
    /// `timeout` expires, returning the accumulated text.
    pub fn wait_for_output(
        &mut self,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, TerminalError> {
        if self.closed {
            return Err(TerminalError::Closed);
        }
        let deadline = Instant::now() + timeout;
        loop {
            self.drain()?;
            if self.screen.text.contains(needle) {
                return Ok(self.screen.text.clone());
            }
            if self.eof {
                return Err(TerminalError::Closed);
            }
            if !self.is_alive() {
                // The shell exited: pick up whatever it wrote before exiting.
                self.drain()?;
                if self.screen.text.contains(needle) {
                    return Ok(self.screen.text.clone());
                }
                return Err(TerminalError::Closed);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TerminalError::Timeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            let slice = remaining.min(POLL_SLICE);
            self.poll_readable(slice)?;
        }
    }

    /// Returns the current terminal screen text.
    pub fn screen_text(&self) -> String {
        self.screen.text.clone()
    }

    /// Resizes the terminal to `cols` by `rows` cells.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        if self.closed {
            return Err(TerminalError::Closed);
        }
        let Some(fd) = self.master else {
            return Err(TerminalError::Closed);
        };
        let winsize = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &winsize) };
        if rc < 0 {
            return Err(TerminalError::Io(format!(
                "resize PTY failed: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(())
    }

    /// Kills the PTY and all child processes in the shell's process group.
    ///
    /// Idempotent: closing an already closed pane succeeds.
    pub fn close(&mut self) -> Result<(), TerminalError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;

        signal_session(self.pid, libc::SIGTERM, self.reaped.get());
        if !self.wait_for_session_exit(TERM_GRACE) {
            signal_session(self.pid, libc::SIGKILL, self.reaped.get());
            let _ = self.wait_for_session_exit(KILL_GRACE);
        }
        self.try_reap();

        if let Some(fd) = self.master.take() {
            unsafe {
                libc::close(fd);
            }
        }
        Ok(())
    }

    /// Reports whether the shell process is still alive.
    pub fn is_alive(&self) -> bool {
        if self.closed {
            return false;
        }
        !self.try_reap()
    }

    /// Reaps the shell if it has exited; returns whether it is gone.
    fn try_reap(&self) -> bool {
        if self.reaped.get() {
            return true;
        }
        let mut status: libc::c_int = 0;
        loop {
            let rc = unsafe { libc::waitpid(self.pid as libc::pid_t, &mut status, libc::WNOHANG) };
            if rc == 0 {
                return false;
            }
            if rc == self.pid as libc::pid_t {
                self.reaped.set(true);
                return true;
            }
            let err = io::Error::last_os_error().raw_os_error();
            if err == Some(libc::EINTR) {
                continue;
            }
            // ECHILD: the child is gone (already reaped or not ours).
            self.reaped.set(true);
            return true;
        }
    }

    /// Waits up to `grace` for the shell session to disappear.
    fn wait_for_session_exit(&self, grace: Duration) -> bool {
        let deadline = Instant::now() + grace;
        loop {
            self.try_reap();
            if !self.session_has_live_members() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Reports whether any process of the shell's session is still running.
    fn session_has_live_members(&self) -> bool {
        let me = std::process::id();
        session_pids(self.pid).into_iter().any(|pid| {
            if pid == me {
                return false;
            }
            if pid == self.pid && self.reaped.get() {
                return false;
            }
            true
        })
    }

    /// Reads all currently available PTY output into the buffers.
    fn drain(&mut self) -> Result<usize, TerminalError> {
        let Some(fd) = self.master else {
            return Ok(0);
        };
        let mut total = 0usize;
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len()) };
            if n > 0 {
                let n = n as usize;
                total += n;
                let text = decode_utf8(&mut self.pending, &buf[..n]);
                self.raw.push_str(&text);
                self.screen.feed(&text);
                cap_tail(&mut self.raw);
                cap_tail(&mut self.screen.text);
                continue;
            }
            if n == 0 {
                self.eof = true;
                break;
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(code) if code == libc::EAGAIN || code == libc::EWOULDBLOCK => break,
                // EIO on the master means the slave side was closed.
                Some(libc::EIO) => {
                    self.eof = true;
                    break;
                }
                _ => return Err(TerminalError::Io(format!("read from PTY failed: {err}"))),
            }
        }
        Ok(total)
    }

    /// Waits up to `timeout` for the master descriptor to become readable.
    fn poll_readable(&mut self, timeout: Duration) -> Result<(), TerminalError> {
        let Some(fd) = self.master else {
            return Ok(());
        };
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout.as_millis() as i32) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                return Ok(());
            }
            return Err(TerminalError::Io(format!("poll on PTY failed: {err}")));
        }
        if pfd.revents & libc::POLLNVAL != 0 {
            return Err(TerminalError::Io(
                "PTY file descriptor is invalid".to_string(),
            ));
        }
        Ok(())
    }
}

impl Drop for TerminalPane {
    /// Closes the pane and kills its process group so the PTY and children do
    /// not leak.
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Sends `sig` to the shell's process group and to every process in its
/// session.
///
/// The shell is a session leader, but an interactive shell with job control
/// puts background jobs into their own process groups inside the same session,
/// so signalling only `-pid` would leave them behind.
pub(crate) fn signal_session(sid: u32, sig: libc::c_int, reaped: bool) {
    // Once the leader has been reaped its pid may be reused by an unrelated
    // process, so neither the `-sid` group kill nor a direct kill of `sid` is
    // safe; surviving members are still found by the session-id scan.
    if !reaped {
        let pid = sid as libc::pid_t;
        unsafe {
            libc::kill(-pid, sig);
        }
    }
    let me = std::process::id();
    for member in session_pids(sid) {
        if member == me {
            continue;
        }
        if reaped && member == sid {
            continue;
        }
        unsafe {
            libc::kill(member as libc::pid_t, sig);
        }
    }
}

/// Lists the process ids that belong to session `sid`, including `sid` itself
/// while it still exists as that session's leader.
pub(crate) fn session_pids(sid: u32) -> Vec<u32> {
    let mut pids = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return pids;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let mut fields = stat[close + 1..].split_whitespace();
        // Fields after the command: state, ppid, pgrp, session.
        let _state = fields.next();
        let _ppid = fields.next();
        let _pgrp = fields.next();
        if let Some(session) = fields.next() {
            if let Ok(session) = session.parse::<u32>() {
                if session == sid {
                    pids.push(pid);
                }
            }
        }
    }
    pids
}

/// Resolves the requested shell to an absolute executable path before fork.
///
/// Falls back to `/bin/sh` when the requested shell is not found or not
/// executable.
fn resolve_shell(requested: &str) -> PathBuf {
    let fallback = PathBuf::from("/bin/sh");
    let candidate = if requested.contains('/') {
        Some(PathBuf::from(requested))
    } else {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(requested))
                .find(|candidate| is_executable_file(candidate))
        })
    };
    let Some(candidate) = candidate else {
        return fallback;
    };
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(candidate),
            Err(_) => return fallback,
        }
    };
    if is_executable_file(&absolute) {
        absolute
    } else {
        fallback
    }
}

/// Reports whether `path` is an executable regular file.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

/// Builds the child's complete environment, replacing `TERM` with
/// `xterm-256color` so the child never calls `setenv`.
fn build_child_env() -> Result<Vec<CString>, TerminalError> {
    let mut env = Vec::new();
    for (key, value) in std::env::vars_os() {
        if key.as_bytes() == b"TERM" {
            continue;
        }
        let mut entry = Vec::with_capacity(key.as_bytes().len() + value.as_bytes().len() + 1);
        entry.extend_from_slice(key.as_bytes());
        entry.push(b'=');
        entry.extend_from_slice(value.as_bytes());
        env.push(CString::new(entry).map_err(|_| {
            TerminalError::Spawn("environment variable contains a NUL byte".to_string())
        })?);
    }
    env.push(c"TERM=xterm-256color".to_owned());
    Ok(env)
}

/// Keeps only the last [`MAX_BUFFER_BYTES`] of `buf` on a char boundary.
fn cap_tail(buf: &mut String) {
    if buf.len() <= MAX_BUFFER_BYTES {
        return;
    }
    let mut cut = buf.len() - MAX_BUFFER_BYTES;
    while cut < buf.len() && !buf.is_char_boundary(cut) {
        cut += 1;
    }
    buf.drain(..cut);
}

/// Decodes `chunk` as UTF-8, keeping incomplete trailing sequences in
/// `pending` for the next chunk and replacing invalid bytes with U+FFFD.
fn decode_utf8(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(err) => {
                let valid = err.valid_up_to();
                if valid > 0 {
                    if let Ok(text) = std::str::from_utf8(&pending[..valid]) {
                        out.push_str(text);
                    }
                }
                match err.error_len() {
                    Some(len) => {
                        out.push('\u{fffd}');
                        pending.drain(..valid + len);
                    }
                    None => {
                        pending.drain(..valid);
                        break;
                    }
                }
            }
        }
    }
    out
}

/// State of the ANSI escape sequence stripper.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum FilterState {
    #[default]
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

/// Turns raw PTY output into readable screen text: strips ANSI escape
/// sequences, drops carriage returns and handles backspaces.
#[derive(Debug, Default)]
struct ScreenFilter {
    state: FilterState,
    text: String,
}

impl ScreenFilter {
    fn feed(&mut self, chunk: &str) {
        for ch in chunk.chars() {
            match self.state {
                FilterState::Ground => match ch {
                    '\u{1b}' => self.state = FilterState::Esc,
                    '\r' | '\u{7}' => {}
                    '\u{8}' => {
                        self.text.pop();
                    }
                    _ => self.text.push(ch),
                },
                FilterState::Esc => match ch {
                    '[' => self.state = FilterState::Csi,
                    ']' | 'P' | '^' | '_' => self.state = FilterState::Osc,
                    _ => self.state = FilterState::Ground,
                },
                FilterState::Csi => {
                    if ('\u{40}'..='\u{7e}').contains(&ch) {
                        self.state = FilterState::Ground;
                    }
                }
                FilterState::Osc => match ch {
                    '\u{7}' => self.state = FilterState::Ground,
                    '\u{1b}' => self.state = FilterState::OscEsc,
                    _ => {}
                },
                FilterState::OscEsc => {
                    if ch == '\\' {
                        self.state = FilterState::Ground;
                    } else {
                        self.state = FilterState::Osc;
                    }
                }
            }
        }
    }
}
