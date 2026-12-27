//! Raw console PTY backend used by `hived` to run an interactive `pi` TUI per session.
//!
//! Unlike [`crate::TerminalPane`], which decodes output into screen text for the shell tab,
//! [`RawPty`] exposes the raw PTY byte stream and keeps the process alive independently of any
//! GUI client.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::{is_executable_file, session_pids, signal_session, TerminalError};

/// How long `kill` waits for the child after `SIGTERM` before escalating to `SIGKILL`.
const KILL_GRACE: Duration = Duration::from_secs(2);
/// How long `kill` waits after `SIGKILL` before giving up on reaping.
const REAP_GRACE: Duration = Duration::from_millis(500);

/// Exit status of a console PTY child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawExit {
    /// The child exited normally with this code.
    Exited(i32),
    /// The child was terminated by this signal number.
    Signaled(i32),
}

impl RawExit {
    /// Exit code when the child exited normally (`None` for a signal).
    pub fn code(self) -> Option<i32> {
        match self {
            Self::Exited(code) => Some(code),
            Self::Signaled(_) => None,
        }
    }

    /// Signal number when the child was killed by a signal.
    pub fn signal(self) -> Option<i32> {
        match self {
            Self::Exited(_) => None,
            Self::Signaled(signal) => Some(signal),
        }
    }
}

/// One `pi` console process attached to a raw PTY master.
///
/// The child is a session leader with its own controlling terminal. The master descriptor is
/// shared by `write`/`resize`/`reader` (readers get an independent dup), so the struct can be
/// shared between the daemon actor and its reader thread.
pub struct RawPty {
    master: Mutex<Option<RawFd>>,
    pid: u32,
    closed: AtomicBool,
    exit: Mutex<Option<RawExit>>,
    exit_cv: Condvar,
    reap_lock: Mutex<()>,
}

impl std::fmt::Debug for RawPty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawPty")
            .field("pid", &self.pid)
            .field("closed", &self.closed.load(Ordering::Acquire))
            .finish()
    }
}

impl RawPty {
    /// Spawns `program` with `args` in `cwd` on a new PTY of `cols` × `rows`.
    ///
    /// The child inherits the parent environment; `env` entries override parent variables,
    /// `TERM=xterm-256color` and `COLORTERM=truecolor` are added unless overridden.
    pub fn spawn(
        cwd: &Path,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cols: u16,
        rows: u16,
    ) -> Result<RawPty, TerminalError> {
        if !cwd.is_dir() {
            return Err(TerminalError::Spawn(format!(
                "working directory {} is not a directory",
                cwd.display()
            )));
        }
        let program_path = resolve_program(program).ok_or_else(|| {
            TerminalError::Spawn(format!("program `{program}` not found or not executable"))
        })?;
        prepare_spawn(cwd, &program_path, args, env, cols, rows)
    }

    /// Process id of the child (also its session and process group id).
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Writes raw input bytes to the PTY master.
    ///
    /// The master descriptor is non-blocking; writes wait with `poll(POLLOUT)` up to 5 s so a
    /// stalled reader can never block the tokio worker indefinitely.
    pub fn write(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(TerminalError::Closed);
        }
        let guard = lock(&self.master);
        let Some(fd) = *guard else {
            return Err(TerminalError::Closed);
        };
        let deadline = Instant::now() + Duration::from_secs(5);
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
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(TerminalError::Io("timed out writing to PTY".to_string()));
                    }
                    let wait_ms = (deadline - now).as_millis().min(50) as libc::c_int;
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms.max(1)) };
                    if rc < 0 {
                        let poll_err = io::Error::last_os_error();
                        if poll_err.raw_os_error() != Some(libc::EINTR) {
                            return Err(TerminalError::Io(format!(
                                "poll for PTY write failed: {poll_err}"
                            )));
                        }
                    }
                }
                Some(libc::EIO) | Some(libc::EPIPE) => return Err(TerminalError::Closed),
                _ => return Err(TerminalError::Io(format!("write to PTY failed: {err}"))),
            }
        }
        Ok(())
    }

    /// Sets the PTY window size (`TIOCSWINSZ` on the master).
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(TerminalError::Closed);
        }
        let guard = lock(&self.master);
        let Some(fd) = *guard else {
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

    /// Duplicates the master descriptor into an independent owned reader.
    pub fn reader(&self) -> Result<RawReader, TerminalError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(TerminalError::Closed);
        }
        let guard = lock(&self.master);
        let Some(fd) = *guard else {
            return Err(TerminalError::Closed);
        };
        let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup < 0 {
            return Err(TerminalError::Io(format!(
                "cannot duplicate PTY master: {}",
                io::Error::last_os_error()
            )));
        }
        let file = unsafe { File::from_raw_fd(dup) };
        Ok(RawReader { file })
    }

    /// Non-blocking wait: returns `Some(exit)` once the child has exited and is reaped.
    ///
    /// `waitpid(WNOHANG)` is serialized by `reap_lock` but never held across a blocking wait, so
    /// other operations on the handle cannot stall on a reaper.
    pub fn try_wait(&self) -> Result<Option<RawExit>, TerminalError> {
        self.reap_now()
    }

    /// Blocking wait for the child to exit, reaping it.
    ///
    /// Polls `waitpid(WNOHANG)` and waits on a condition variable without holding the exit lock
    /// across a blocking wait, so concurrent `kill`/`close`/`snapshot` calls never block on it.
    pub fn wait(&self) -> Result<RawExit, TerminalError> {
        loop {
            if let Some(status) = *lock(&self.exit) {
                return Ok(status);
            }
            if let Some(status) = self.reap_now()? {
                return Ok(status);
            }
            let exit = lock(&self.exit);
            if let Some(status) = *exit {
                return Ok(status);
            }
            let (exit, _) = self
                .exit_cv
                .wait_timeout(exit, Duration::from_millis(10))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(status) = *exit {
                return Ok(status);
            }
        }
    }

    /// Reports whether the child process is still alive (and not reaped).
    pub fn is_alive(&self) -> bool {
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        matches!(self.try_wait(), Ok(None))
    }

    /// Sends `signal` to the child's process group and every process in its session.
    pub fn signal_group(&self, signal: i32) {
        let reaped = lock(&self.exit).is_some();
        signal_session(self.pid, signal, reaped);
    }

    /// Terminates any surviving process-group/session members after the leader was reaped.
    ///
    /// Sends `SIGTERM`, waits up to `grace` for them to disappear, then sends `SIGKILL`.
    pub fn terminate_remaining(&self, grace: Duration) {
        if !self.has_remaining_members() {
            return;
        }
        self.signal_group(libc::SIGTERM);
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if !self.has_remaining_members() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if self.has_remaining_members() {
            self.signal_group(libc::SIGKILL);
        }
    }

    /// Terminates the child process group/session: SIGTERM, then SIGKILL after ~2 s, reaping it.
    pub fn kill(&self) -> Result<(), TerminalError> {
        let reaped = lock(&self.exit).is_some();
        if reaped {
            return Ok(());
        }
        self.signal_group(libc::SIGTERM);
        let deadline = Instant::now() + KILL_GRACE;
        loop {
            if self.session_gone() {
                break;
            }
            if Instant::now() >= deadline {
                self.signal_group(libc::SIGKILL);
                let kill_deadline = Instant::now() + REAP_GRACE;
                while !self.session_gone() && Instant::now() < kill_deadline {
                    thread::sleep(Duration::from_millis(10));
                }
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.try_wait();
        Ok(())
    }

    /// Kills and reaps the child (if still running) and closes the master descriptor.
    ///
    /// Idempotent. `Drop` calls this automatically.
    pub fn close(&self) -> Result<(), TerminalError> {
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        if lock(&self.exit).is_none() {
            let _ = self.kill();
        }
        if let Some(fd) = lock(&self.master).take() {
            unsafe {
                libc::close(fd);
            }
        }
        Ok(())
    }

    fn reap_now(&self) -> Result<Option<RawExit>, TerminalError> {
        let _guard = lock(&self.reap_lock);
        if let Some(status) = *lock(&self.exit) {
            return Ok(Some(status));
        }
        let status = waitpid_nohang(self.pid as libc::pid_t)
            .map_err(|err| TerminalError::Io(format!("waitpid failed: {err}")))?;
        if let Some(status) = status {
            self.store_exit(status);
            return Ok(Some(status));
        }
        Ok(None)
    }

    fn store_exit(&self, status: RawExit) {
        let mut exit = lock(&self.exit);
        if exit.is_none() {
            *exit = Some(status);
        }
        self.exit_cv.notify_all();
    }

    fn has_remaining_members(&self) -> bool {
        let me = std::process::id();
        let reaped = lock(&self.exit).is_some();
        session_pids(self.pid).into_iter().any(|pid| {
            if pid == me {
                return false;
            }
            !(pid == self.pid && reaped)
        })
    }

    fn session_gone(&self) -> bool {
        let _ = self.try_wait();
        !self.has_remaining_members()
    }
}

impl Drop for RawPty {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Owned reader over a duplicated PTY master descriptor.
#[derive(Debug)]
pub struct RawReader {
    file: File,
}

impl RawReader {
    /// Reads raw PTY bytes. `EIO` (slave closed) is reported as EOF (`Ok(0)`).
    ///
    /// The duplicated master shares the non-blocking flag with the PTY master, so reads wait
    /// with `poll(POLLIN)` for blocking semantics.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use std::io::Read;
        loop {
            let mut pfd = libc::pollfd {
                fd: self.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, -1) };
            if rc < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            match self.file.read(buf) {
                Ok(n) => return Ok(n),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    if pfd.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                        return Ok(0);
                    }
                    continue;
                }
                Err(err) if err.raw_os_error() == Some(libc::EIO) => return Ok(0),
                Err(err) => return Err(err),
            }
        }
    }
}

fn prepare_spawn(
    cwd: &Path,
    program_path: &Path,
    args: &[String],
    env: &[(String, String)],
    cols: u16,
    rows: u16,
) -> Result<RawPty, TerminalError> {
    let c_program = CString::new(program_path.as_os_str().as_bytes())
        .map_err(|_| TerminalError::Spawn("program path contains a NUL byte".to_string()))?;
    let c_cwd = CString::new(cwd.as_os_str().as_bytes()).map_err(|_| {
        TerminalError::Spawn("working directory path contains a NUL byte".to_string())
    })?;
    let mut c_args = Vec::with_capacity(args.len() + 1);
    c_args.push(c_program.clone());
    for arg in args {
        c_args.push(
            CString::new(arg.as_str())
                .map_err(|_| TerminalError::Spawn("argument contains a NUL byte".to_string()))?,
        );
    }
    let argv: Vec<*const libc::c_char> = c_args
        .iter()
        .map(|arg| arg.as_ptr())
        .chain(std::iter::once(ptr::null()))
        .collect();
    let env_strings = build_env(env)?;
    let envp: Vec<*const libc::c_char> = env_strings
        .iter()
        .map(|entry| entry.as_ptr())
        .chain(std::iter::once(ptr::null()))
        .collect();
    let winsize = libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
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
        // Child: async-signal-safe calls only (no allocation, no locks).
        unsafe {
            if libc::chdir(c_cwd.as_ptr()) != 0 {
                libc::_exit(126);
            }
            libc::execve(c_program.as_ptr(), argv.as_ptr(), envp.as_ptr());
            libc::_exit(127);
        }
    }
    if master < 0 {
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            let mut status: libc::c_int = 0;
            libc::waitpid(pid, &mut status, 0);
        }
        return Err(TerminalError::Spawn(
            "forkpty returned no master descriptor".to_string(),
        ));
    }
    unsafe {
        let fd_flags = libc::fcntl(master, libc::F_GETFD);
        if fd_flags >= 0 {
            libc::fcntl(master, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
        }
        let status_flags = libc::fcntl(master, libc::F_GETFL);
        if status_flags >= 0 {
            libc::fcntl(master, libc::F_SETFL, status_flags | libc::O_NONBLOCK);
        }
    }
    Ok(RawPty {
        master: Mutex::new(Some(master)),
        pid: pid as u32,
        closed: AtomicBool::new(false),
        exit: Mutex::new(None),
        exit_cv: Condvar::new(),
        reap_lock: Mutex::new(()),
    })
}

fn build_env(env: &[(String, String)]) -> Result<Vec<CString>, TerminalError> {
    let overrides: BTreeMap<Vec<u8>, &[u8]> = env
        .iter()
        .map(|(key, value)| (key.as_bytes().to_vec(), value.as_bytes()))
        .collect();
    let has_override = |key: &[u8]| overrides.contains_key(key);
    let mut entries: Vec<CString> = Vec::new();
    for (key, value) in std::env::vars_os() {
        let key_bytes = key.as_bytes();
        if overrides.contains_key(key_bytes) {
            continue;
        }
        if (key_bytes == b"TERM" || key_bytes == b"COLORTERM") && !has_override(key_bytes) {
            continue;
        }
        let mut entry = Vec::with_capacity(key_bytes.len() + value.as_bytes().len() + 1);
        entry.extend_from_slice(key_bytes);
        entry.push(b'=');
        entry.extend_from_slice(value.as_bytes());
        entries.push(CString::new(entry).map_err(|_| {
            TerminalError::Spawn("environment variable contains a NUL byte".to_string())
        })?);
    }
    for (key, value) in &overrides {
        let mut entry = Vec::with_capacity(key.len() + value.len() + 1);
        entry.extend_from_slice(key);
        entry.push(b'=');
        entry.extend_from_slice(value);
        entries.push(CString::new(entry).map_err(|_| {
            TerminalError::Spawn("environment variable contains a NUL byte".to_string())
        })?);
    }
    if !has_override(b"TERM") {
        entries.push(c"TERM=xterm-256color".to_owned());
    }
    if !has_override(b"COLORTERM") {
        entries.push(c"COLORTERM=truecolor".to_owned());
    }
    Ok(entries)
}

fn resolve_program(program: &str) -> Option<PathBuf> {
    let candidate = if program.contains('/') {
        Some(PathBuf::from(program))
    } else {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(program))
                .find(|candidate| is_executable_file(candidate))
        })
    }?;
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir().ok()?.join(candidate)
    };
    is_executable_file(&absolute).then_some(absolute)
}

fn waitpid_nohang(pid: libc::pid_t) -> io::Result<Option<RawExit>> {
    let mut status: libc::c_int = 0;
    loop {
        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if rc == 0 {
            return Ok(None);
        }
        if rc == pid {
            return Ok(Some(decode_wait_status(status)));
        }
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if err.raw_os_error() == Some(libc::ECHILD) {
                return Ok(None);
            }
            return Err(err);
        }
    }
}

fn decode_wait_status(status: libc::c_int) -> RawExit {
    if libc::WIFEXITED(status) {
        RawExit::Exited(libc::WEXITSTATUS(status))
    } else if libc::WIFSIGNALED(status) {
        RawExit::Signaled(libc::WTERMSIG(status))
    } else {
        RawExit::Exited(-1)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
