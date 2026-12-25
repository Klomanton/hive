//! Supervisor of `pi --mode rpc` processes: one process per session, JSONL pipes, correlation of
//! command responses and forwarding of session events to the daemon actor, see spec §4, §5.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::ChildStdin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use hive_core::config::UiPolicy;
use hive_core::{SessionId, SessionState};
use hive_pi::ui::{ExtensionUiRequest, ExtensionUiResponse};
use hive_pi::ui_bridge::{SubmitOutcome, UiBridge};
use hive_pi::{parse_record, Command, Event, FrameReader, PiError, Record, SpawnOptions};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

/// How many stderr lines are kept for the error details of a session (spec §5.5).
pub const STDERR_TAIL_LINES: usize = 50;

/// Updates sent by the pi reader/waiter threads to the daemon actor.
#[derive(Debug)]
pub enum Update {
    PiEvent {
        session_id: SessionId,
        pid: u32,
        event: Event,
    },
    UiRequest {
        session_id: SessionId,
        pid: u32,
        request: ExtensionUiRequest,
    },
    Exited {
        session_id: SessionId,
        pid: u32,
        code: Option<i32>,
        stderr_tail: Vec<String>,
    },
}

/// One live pi process owned by the daemon.
#[derive(Debug)]
pub struct Session {
    id: SessionId,
    pid: u32,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value, PiError>>>>,
    next_id: AtomicU64,
    state: Mutex<hive_core::SessionState>,
    last_error: Mutex<Option<String>>,
    ui_bridge: Mutex<UiBridge>,
}

impl Session {
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn state(&self) -> hive_core::SessionState {
        *lock(&self.state)
    }

    /// Stores the new state, returning `true` when it has changed.
    pub fn set_state(&self, next: hive_core::SessionState) -> bool {
        let mut current = lock(&self.state);
        if *current == next {
            false
        } else {
            *current = next;
            true
        }
    }

    /// Compare-and-set: moves `current` to `next` only when the state is still `current`.
    ///
    /// Returns `true` when the transition happened; a no-op (`current == next`) returns `false`.
    pub fn set_state_if(
        &self,
        current: hive_core::SessionState,
        next: hive_core::SessionState,
    ) -> bool {
        let mut state = lock(&self.state);
        if *state != current || current == next {
            return false;
        }
        *state = next;
        true
    }

    /// Atomically returns a `waiting_user` session to `running` when no dialog remains queued.
    pub fn set_running_if_ui_idle(&self) -> bool {
        let bridge = lock(&self.ui_bridge);
        if bridge.pending_len() != 0 {
            return false;
        }
        self.set_state_if(
            hive_core::SessionState::WaitingUser,
            hive_core::SessionState::Running,
        )
    }

    pub fn last_error(&self) -> Option<String> {
        lock(&self.last_error).clone()
    }

    pub fn set_last_error(&self, error: Option<String>) {
        *lock(&self.last_error) = error;
    }

    /// Submits an extension UI request; returns its outcome and, for a queued dialog, the
    /// absolute deadline in milliseconds derived from the request `timeout`.
    pub fn submit_ui_request(
        &self,
        request: ExtensionUiRequest,
        now_ms: u64,
        policy: UiPolicy,
    ) -> (SubmitOutcome, Option<u64>) {
        let deadline_ms = if request.is_blocking() {
            request
                .timeout_ms()
                .map(|timeout| now_ms.saturating_add(timeout))
        } else {
            None
        };
        let outcome = lock(&self.ui_bridge).submit(request, now_ms, policy);
        let deadline_ms = if outcome == SubmitOutcome::Dialog {
            deadline_ms
        } else {
            None
        };
        (outcome, deadline_ms)
    }

    /// Removes a pending dialog from the UI queue; `false` when it is unknown or already gone.
    pub fn answer_ui_request(&self, request_id: &str, response: ExtensionUiResponse) -> bool {
        lock(&self.ui_bridge).answer(request_id, response)
    }

    /// Expires queued dialogs whose deadline passed and returns the `cancelled` responses.
    pub fn expire_ui_requests(&self, now_ms: u64) -> Vec<ExtensionUiResponse> {
        lock(&self.ui_bridge).expire(now_ms)
    }

    pub fn ui_pending_len(&self) -> usize {
        lock(&self.ui_bridge).pending_len()
    }

    pub fn ui_state(&self, base: SessionState) -> SessionState {
        lock(&self.ui_bridge).state(base)
    }

    /// Sends one command, waits for the response with the same `id` and returns its `data`.
    pub async fn request(&self, command: Command, timeout: Duration) -> Result<Value, PiError> {
        let mut value = serde_json::to_value(&command)?;
        let id = format!("hive-{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        value
            .as_object_mut()
            .ok_or_else(|| PiError::Protocol("command is not a JSON object".to_owned()))?
            .insert("id".to_owned(), Value::String(id.clone()));
        let line = serde_json::to_string(&value)?;
        let (sender, receiver) = oneshot::channel();
        lock(&self.pending).insert(id.clone(), sender);
        if let Err(err) = self.write_line(&line) {
            lock(&self.pending).remove(&id);
            return Err(err);
        }
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(PiError::NotRunning),
            Err(_) => {
                lock(&self.pending).remove(&id);
                Err(PiError::Timeout)
            }
        }
    }

    /// Answers an extension UI request (no command response is expected).
    pub fn respond_ui(&self, response: &ExtensionUiResponse) -> Result<(), PiError> {
        let line = serde_json::to_string(response)?;
        self.write_line(&line)
    }

    /// Sends a signal to the whole process group of this session.
    pub fn signal_group(&self, signal: i32) {
        let pid = self.pid as i32;
        // SAFETY: `kill(-pid, signal)` only addresses the process group created at spawn time.
        unsafe {
            libc::kill(-pid, signal);
        }
    }

    fn write_line(&self, line: &str) -> Result<(), PiError> {
        let mut guard = lock(&self.stdin);
        let stdin = guard.as_mut().ok_or(PiError::NotRunning)?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }
}

/// Spawns `pi --mode rpc` and starts its reader, stderr and waiter threads.
pub fn start(
    id: SessionId,
    options: &SpawnOptions,
    updates: mpsc::UnboundedSender<Update>,
) -> Result<Arc<Session>, PiError> {
    let mut process = hive_pi::spawn(options)?;
    let pid = process.id();
    let stdin = process.take_stdin().ok_or(PiError::NotRunning)?;
    let stdout = process.take_stdout().ok_or(PiError::NotRunning)?;
    let stderr = process.take_stderr().ok_or(PiError::NotRunning)?;

    let session = Arc::new(Session {
        id: id.clone(),
        pid,
        stdin: Mutex::new(Some(stdin)),
        pending: Mutex::new(HashMap::new()),
        next_id: AtomicU64::new(0),
        state: Mutex::new(hive_core::SessionState::Starting),
        last_error: Mutex::new(None),
        ui_bridge: Mutex::new(UiBridge::new()),
    });

    // Reader thread: responses resolve pending requests, events go to the daemon actor.
    let reader_id = id.clone();
    let reader_pid = pid;
    let reader_session = Arc::clone(&session);
    let reader_updates = updates.clone();
    thread::Builder::new()
        .name(format!("pi-read-{pid}"))
        .spawn(move || {
            let mut frames = FrameReader::new(BufReader::new(stdout));
            loop {
                let line = match frames.read_frame() {
                    Ok(Some(line)) => line,
                    Ok(None) => break,
                    Err(_) => break,
                };
                match parse_record(&line) {
                    Ok(Record::Response(response)) => {
                        if let Some(response_id) = response.id.clone() {
                            if let Some(sender) = lock(&reader_session.pending).remove(&response_id)
                            {
                                let _ = sender.send(response.into_data());
                            }
                        }
                    }
                    Ok(Record::Event(event)) => {
                        let _ = reader_updates.send(Update::PiEvent {
                            session_id: reader_id.clone(),
                            pid: reader_pid,
                            event,
                        });
                    }
                    Ok(Record::UiRequest(request)) => {
                        let _ = reader_updates.send(Update::UiRequest {
                            session_id: reader_id.clone(),
                            pid: reader_pid,
                            request,
                        });
                    }
                    Err(_) => continue,
                }
            }
        })
        .map_err(PiError::Io)?;

    // Stderr thread: keeps the last 50 lines for error details.
    let stderr_tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
    let stderr_tail_thread = Arc::clone(&stderr_tail);
    let stderr_handle = thread::Builder::new()
        .name(format!("pi-err-{pid}"))
        .spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                let mut tail = lock(&stderr_tail_thread);
                if tail.len() == STDERR_TAIL_LINES {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        })
        .map_err(PiError::Io)?;

    // Waiter thread: reports the exit code with the complete stderr tail.
    thread::Builder::new()
        .name(format!("pi-wait-{pid}"))
        .spawn(move || {
            let status = process.wait();
            let _ = stderr_handle.join();
            let tail: Vec<String> = lock(&stderr_tail).iter().cloned().collect();
            let _ = updates.send(Update::Exited {
                session_id: id,
                pid,
                code: status.ok().and_then(|status| status.code()),
                stderr_tail: tail,
            });
        })
        .map_err(PiError::Io)?;

    Ok(session)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
