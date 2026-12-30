//! Blocking client of the hive daemon over its unix socket, see spec §6.
//!
//! The client is independent of iced and of any async runtime: requests are synchronous and
//! event subscriptions use a small background reader thread that feeds a
//! [`std::sync::mpsc::Receiver`]. The GUI can drain the receiver from a tick subscription.

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::subs::{ProviderStatus, QuotaLog, Readiness, SubsStatus, Subscription};
use hive_core::SessionSummary;
use hive_ipc::{
    check_protocol, decode_bytes, decode_line, encode_bytes, encode_line, Event, HelloParams,
    HelloResult, IpcError, Request, Response, SeqGuard, METHOD_EVENTS_SUBSCRIBE, METHOD_HELLO,
    METHOD_MODULES_ACT, METHOD_MODULES_CONFIGURE, METHOD_MODULES_ITEM, METHOD_MODULES_ITEMS,
    METHOD_MODULES_LIST, METHOD_PROJECTS_ADD, METHOD_PROJECTS_LIST, METHOD_PROJECTS_REMOVE,
    METHOD_SESSIONS_CLOSE, METHOD_SESSIONS_CREATE, METHOD_SESSIONS_INPUT, METHOD_SESSIONS_LIST,
    METHOD_SESSIONS_RESIZE, METHOD_SESSIONS_RESUME, METHOD_SESSIONS_TERMINAL,
    METHOD_SETTINGS_APPLY, METHOD_STATE_SNAPSHOT, METHOD_SUBS_STATUS, PROTOCOL_VERSION,
};
use hive_mod_api::Filter;
use serde_json::{json, Value};

/// Timeout of a single synchronous request/response exchange.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// One console input job queued for the background input pump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputJob {
    /// Target session of the console input.
    pub session_id: String,
    /// Raw terminal bytes to write, in arrival order.
    pub data: Vec<u8>,
}

/// Merges consecutive jobs of the same session into one payload, preserving byte order.
///
/// Jobs of different sessions split the result, so a burst `A, B, A` stays three calls while
/// `A, A, B` becomes `[(A, bytes), (B, bytes)]`.
pub fn coalesce_jobs(jobs: Vec<InputJob>) -> Vec<(String, Vec<u8>)> {
    let mut merged: Vec<(String, Vec<u8>)> = Vec::new();
    for job in jobs {
        match merged.last_mut() {
            Some((session_id, data)) if *session_id == job.session_id => {
                data.extend_from_slice(&job.data);
            }
            _ => merged.push((job.session_id, job.data)),
        }
    }
    merged
}

/// Handle to the background thread that forwards console input to the daemon.
///
/// The pump owns its own [`DaemonClient`] connection and coalesces queued jobs per session, so
/// the UI thread only enqueues bytes and never blocks on `sessions.input`.
pub struct InputPump {
    jobs: mpsc::Sender<InputJob>,
    errors: Receiver<ClientError>,
}

impl InputPump {
    /// Spawns the pump thread for `socket`, reporting failures through the error channel.
    ///
    /// The daemon connection is established inside the pump thread; a connect failure is sent to
    /// the error receiver and wakes `wake` instead of panicking or blocking the UI.
    pub fn spawn(socket: PathBuf, wake: Arc<Wake>) -> Self {
        let (job_tx, job_rx) = mpsc::channel();
        let (error_tx, error_rx) = mpsc::channel();
        let spawn_errors = error_tx.clone();
        let spawn_wake = Arc::clone(&wake);
        let spawned = thread::Builder::new()
            .name("hive-ui-input".to_owned())
            .spawn(move || input_pump_loop(socket, job_rx, error_tx, wake));
        if let Err(err) = spawned {
            let _ = spawn_errors.send(ClientError::Io(err));
            spawn_wake.notify();
        }
        Self {
            jobs: job_tx,
            errors: error_rx,
        }
    }

    /// Queues console bytes for the pump; returns `false` when the pump thread has exited.
    pub fn enqueue(&self, session_id: String, data: Vec<u8>) -> bool {
        self.jobs.send(InputJob { session_id, data }).is_ok()
    }

    /// Returns the next pump error without blocking, if any.
    pub fn try_recv_error(&self) -> Option<ClientError> {
        self.errors.try_recv().ok()
    }
}

fn input_pump_loop(
    socket: PathBuf,
    jobs: Receiver<InputJob>,
    errors: mpsc::Sender<ClientError>,
    wake: Arc<Wake>,
) {
    let mut client = match DaemonClient::connect(&socket) {
        Ok(client) => client,
        Err(err) => {
            let _ = errors.send(err);
            wake.notify();
            return;
        }
    };
    loop {
        let Ok(first) = jobs.recv() else {
            return;
        };
        let mut batch = vec![first];
        while let Ok(job) = jobs.try_recv() {
            batch.push(job);
        }
        for (session_id, data) in coalesce_jobs(batch) {
            if let Err(err) = client.sessions_input(&session_id, &data) {
                let _ = errors.send(err);
                wake.notify();
            }
        }
    }
}

/// Event-driven wakeup handle for background threads and the UI tick thread.
///
/// [`Wake::notify`] sets a pending flag and wakes a waiter; [`Wake::wait_timeout`] blocks
/// until the flag is set or the timeout elapses and clears the flag when it was set.
#[derive(Debug, Default)]
pub struct Wake {
    flag: Mutex<bool>,
    condvar: Condvar,
}

impl Wake {
    /// Creates a wake handle with no pending notification.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a notification pending and wakes all waiters.
    pub fn notify(&self) {
        let mut flag = self
            .flag
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *flag = true;
        self.condvar.notify_all();
    }

    /// Blocks until notified or `timeout` elapses.
    ///
    /// Returns `true` when a notification was pending and clears it; `false` on timeout.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let mut flag = self
            .flag
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *flag {
            *flag = false;
            return true;
        }
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (guard, outcome) = self
                .condvar
                .wait_timeout(flag, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            flag = guard;
            if *flag {
                *flag = false;
                return true;
            }
            if outcome.timed_out() {
                return false;
            }
        }
    }
}

/// Errors of the daemon client, with a readable message and details for the UI (spec §12).
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The daemon socket is absent or refuses connections.
    #[error("daemon is not reachable: {0}")]
    Unavailable(String),
    /// The daemon closed the connection before answering.
    #[error("daemon closed the connection")]
    Eof,
    /// The daemon answered with a protocol error payload.
    #[error("daemon error: {0}")]
    Daemon(IpcError),
    /// The stream or the handshake violated the IPC protocol.
    #[error("protocol error: {0}")]
    Protocol(IpcError),
    /// Socket I/O failed.
    #[error("connection I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A JSON payload could not be converted to the expected type.
    #[error("invalid daemon response: {0}")]
    Json(#[from] serde_json::Error),
}

impl ClientError {
    /// One-line human-readable summary suitable for the UI status area.
    pub fn summary(&self) -> String {
        self.to_string()
    }

    /// Error details (protocol code, socket path, underlying I/O message) for the UI expansion.
    pub fn details(&self) -> String {
        match self {
            Self::Daemon(err) | Self::Protocol(err) => {
                format!("{}: {}", err.code, err.message)
            }
            Self::Unavailable(message) => message.clone(),
            Self::Eof => "the daemon closed the socket before sending a response".to_owned(),
            Self::Io(err) => err.to_string(),
            Self::Json(err) => err.to_string(),
        }
    }
}

/// Snapshot of a session console returned by `sessions.terminal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub session_id: String,
    pub state: String,
    pub alive: bool,
    pub cols: u16,
    pub rows: u16,
    pub seq: u64,
    /// Synthesized terminal replay bytes, decoded from the base64 payload.
    pub data: Vec<u8>,
}

#[derive(serde::Deserialize)]
struct TerminalSnapshotWire {
    session_id: String,
    state: String,
    alive: bool,
    cols: u16,
    rows: u16,
    seq: u64,
    data: String,
}

/// An item delivered by a daemon event subscription.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    /// One daemon event from the replay or the live stream (has `seq`).
    SessionEvent { event: Event },
    /// A `seq` gap was seen; fetch `state.snapshot` and subscribe again.
    ResyncRequired,
    /// The daemon closed the subscription connection.
    Closed,
}

/// Active event subscription with a background reader thread.
///
/// Dropping the subscription stops the reader thread and closes its socket.
pub struct EventSubscription {
    receiver: Receiver<ClientEvent>,
    stop: Arc<AtomicBool>,
    stream: UnixStream,
    handle: Option<JoinHandle<()>>,
}

impl EventSubscription {
    /// Borrows the channel receiver for draining on UI ticks.
    pub fn receiver(&self) -> &Receiver<ClientEvent> {
        &self.receiver
    }

    /// Non-blocking receive of the next event.
    pub fn try_recv(&self) -> Result<ClientEvent, TryRecvError> {
        self.receiver.try_recv()
    }

    /// Waits up to `timeout` for the next event.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<ClientEvent, RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Blocking JSONL client of `hived`.
pub struct DaemonClient {
    socket: PathBuf,
    conn: Connection,
}

impl DaemonClient {
    /// Connects to the daemon socket and performs the `hello` handshake.
    pub fn connect(socket: &Path) -> Result<Self, ClientError> {
        let mut conn = Connection::connect(socket)?;
        conn.hello()?;
        Ok(Self {
            socket: socket.to_path_buf(),
            conn,
        })
    }

    /// Path of the daemon socket this client is connected to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Sends one request and waits for the response with the same id.
    ///
    /// Daemon error payloads are returned as [`ClientError::Daemon`]; a closed connection is
    /// [`ClientError::Eof`].
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.conn.request(method, params)
    }

    /// `projects.list`: returns the daemon's project records.
    pub fn projects_list(&mut self) -> Result<Value, ClientError> {
        self.request(METHOD_PROJECTS_LIST, json!({}))
    }

    /// `projects.add`: registers a project directory and returns its record.
    pub fn projects_add(&mut self, path: &Path) -> Result<Value, ClientError> {
        self.request(
            METHOD_PROJECTS_ADD,
            json!({ "path": path.to_string_lossy() }),
        )
    }

    /// `projects.remove`: forgets a project directory.
    pub fn projects_remove(&mut self, path: &Path) -> Result<(), ClientError> {
        self.request_unit(
            METHOD_PROJECTS_REMOVE,
            json!({ "path": path.to_string_lossy() }),
        )
    }

    /// `sessions.list`: returns all known session summaries.
    pub fn sessions_list(&mut self) -> Result<Vec<SessionSummary>, ClientError> {
        let result = self.request(METHOD_SESSIONS_LIST, json!({}))?;
        Ok(serde_json::from_value(result)?)
    }

    /// `sessions.create`: creates a console session for `project_path`.
    ///
    /// Non-empty `model`, `thinking` and `preset` values are sent trimmed; empty or whitespace
    /// values are omitted so the daemon falls back to its own configuration defaults. `title` is
    /// sent as the daemon's `name` and `initial_prompt` optionally starts pi with a prompt.
    pub fn sessions_create(
        &mut self,
        project_path: &Path,
        title: Option<&str>,
        initial_prompt: Option<&str>,
        model: Option<&str>,
        thinking: Option<&str>,
        preset: Option<&str>,
    ) -> Result<SessionSummary, ClientError> {
        let trimmed = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let result = self.request(
            METHOD_SESSIONS_CREATE,
            json!({
                "project": project_path.to_string_lossy(),
                "name": title,
                "initial_prompt": initial_prompt,
                "model": trimmed(model),
                "thinking": trimmed(thinking),
                "preset": trimmed(preset),
            }),
        )?;
        Ok(serde_json::from_value(result)?)
    }

    /// `sessions.resume`: resumes a session by `session_id` or by `pi_session_file`.
    pub fn sessions_resume(
        &mut self,
        session_id: Option<&str>,
        pi_session_file: Option<&Path>,
    ) -> Result<SessionSummary, ClientError> {
        if session_id.is_none() && pi_session_file.is_none() {
            return Err(ClientError::Protocol(IpcError::invalid_request(
                "sessions.resume needs `session_id` or `pi_session_file`",
            )));
        }
        let result = self.request(
            METHOD_SESSIONS_RESUME,
            json!({
                "session_id": session_id,
                "pi_session_file": pi_session_file.map(|path| path.to_string_lossy().into_owned()),
            }),
        )?;
        Ok(serde_json::from_value(result)?)
    }

    /// `sessions.close`: closes a session; `kill_process` sends SIGKILL instead of SIGTERM.
    pub fn sessions_close(
        &mut self,
        session_id: &str,
        kill_process: bool,
    ) -> Result<(), ClientError> {
        self.request_unit(
            METHOD_SESSIONS_CLOSE,
            json!({ "session_id": session_id, "kill_process": kill_process }),
        )
    }

    /// `sessions.terminal`: fetches the console replay snapshot and optional resize.
    pub fn sessions_terminal(
        &mut self,
        session_id: &str,
        cols: Option<u16>,
        rows: Option<u16>,
    ) -> Result<TerminalSnapshot, ClientError> {
        let mut params = json!({ "session_id": session_id });
        if let Some(cols) = cols {
            params["cols"] = json!(cols);
        }
        if let Some(rows) = rows {
            params["rows"] = json!(rows);
        }
        let result = self.request(METHOD_SESSIONS_TERMINAL, params)?;
        let wire: TerminalSnapshotWire = serde_json::from_value(result)?;
        let data = decode_bytes(&wire.data).map_err(ClientError::Protocol)?;
        Ok(TerminalSnapshot {
            session_id: wire.session_id,
            state: wire.state,
            alive: wire.alive,
            cols: wire.cols,
            rows: wire.rows,
            seq: wire.seq,
            data,
        })
    }

    /// `sessions.input`: writes raw terminal bytes (base64 encoded on the wire) to a session.
    pub fn sessions_input(&mut self, session_id: &str, data: &[u8]) -> Result<(), ClientError> {
        self.request_unit(
            METHOD_SESSIONS_INPUT,
            json!({ "session_id": session_id, "data": encode_bytes(data) }),
        )
    }

    /// `sessions.resize`: resizes a live session console.
    pub fn sessions_resize(
        &mut self,
        session_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), ClientError> {
        self.request_unit(
            METHOD_SESSIONS_RESIZE,
            json!({ "session_id": session_id, "cols": cols, "rows": rows }),
        )
    }

    /// `modules.list`: returns the registered source modules with enabled flag and health.
    pub fn modules_list(&mut self) -> Result<Value, ClientError> {
        self.request(METHOD_MODULES_LIST, json!({}))
    }

    /// `modules.items`: fetches the universal item list of one module.
    pub fn modules_items(
        &mut self,
        module: &str,
        filter: Option<Filter>,
        refresh: bool,
    ) -> Result<Value, ClientError> {
        let mut params = json!({
            "module": module,
            "refresh": refresh,
        });
        if let Some(filter) = filter {
            params["filter"] = json!(filter);
        }
        self.request(METHOD_MODULES_ITEMS, params)
    }

    /// `modules.item`: returns one item with its description, fields and action specs.
    pub fn modules_item(&mut self, module: &str, id: &str) -> Result<Value, ClientError> {
        self.request(METHOD_MODULES_ITEM, json!({ "module": module, "id": id }))
    }

    /// `modules.act`: performs or dry-runs one action declared by a module.
    pub fn modules_act(
        &mut self,
        module: &str,
        id: &str,
        action: &str,
        payload: Value,
        dry_run: bool,
    ) -> Result<Value, ClientError> {
        self.request(
            METHOD_MODULES_ACT,
            json!({
                "module": module,
                "id": id,
                "action": action,
                "payload": payload,
                "dry_run": dry_run,
            }),
        )
    }

    /// `modules.configure`: validates and applies one module's config section.
    pub fn modules_configure(&mut self, module: &str, config: Value) -> Result<Value, ClientError> {
        self.request(
            METHOD_MODULES_CONFIGURE,
            json!({ "module": module, "config": config }),
        )
    }

    /// `settings.apply`: updates the daemon's `max_concurrent_sessions` at runtime.
    pub fn settings_apply(&mut self, max_concurrent_sessions: u32) -> Result<Value, ClientError> {
        self.request(
            METHOD_SETTINGS_APPLY,
            json!({ "max_concurrent_sessions": max_concurrent_sessions }),
        )
    }

    /// `state.snapshot`: returns projects, sessions, latest event `seq` and protocol info.
    pub fn state_snapshot(&mut self) -> Result<Value, ClientError> {
        self.request(METHOD_STATE_SNAPSHOT, json!({}))
    }

    /// `subs.status`: returns active/fallback subscriptions, provider readiness and optional
    /// quota errors from the daemon (spec §10, T14).
    pub fn subs_status(&mut self, refresh: bool) -> Result<(SubsStatus, QuotaLog), ClientError> {
        let result = self.request(METHOD_SUBS_STATUS, json!({ "refresh": refresh }))?;
        let wire: SubsStatusWire = serde_json::from_value(result)?;
        let status = SubsStatus {
            active: wire.active,
            fallback: wire.fallback,
            checked_at: wire.checked_at,
            readiness: wire
                .providers
                .into_iter()
                .map(|provider| ProviderStatus {
                    provider: provider.provider,
                    readiness: provider.readiness,
                    reason: provider.reason,
                })
                .collect(),
        };
        let mut quota = QuotaLog::default();
        for error in wire.quota_errors.unwrap_or_default() {
            quota.record(&error.provider, &error.reason, error.ts);
        }
        Ok((status, quota))
    }

    /// Subscribes to daemon events, optionally replaying after sequence `since`.
    ///
    /// The subscription uses its own connection, so the synchronous request methods of this
    /// client stay usable while events are consumed from the returned [`EventSubscription`].
    pub fn subscribe(&mut self, since: Option<u64>) -> Result<EventSubscription, ClientError> {
        self.subscribe_inner(since, None, None)
    }

    /// Subscribes to daemon events and notifies `wake` whenever a `ClientEvent` is queued.
    ///
    /// The wake handle lets an event-driven UI tick know immediately that the receiver needs
    /// draining.
    pub fn subscribe_with_wake(
        &mut self,
        since: Option<u64>,
        wake: Arc<Wake>,
    ) -> Result<EventSubscription, ClientError> {
        self.subscribe_inner(since, Some(wake), None)
    }

    /// Subscribes to daemon events and notifies `wake` for events relevant to the active console.
    ///
    /// `session.output` events of any other session (or of all sessions while
    /// `active_console` holds `None`) are dropped before they enter the channel and do not wake
    /// the UI tick thread. Non-output events are always queued and notify `wake`. The shared
    /// handle can be updated without resubscribing, so switching tabs never loses events.
    pub fn subscribe_with_wake_and_active(
        &mut self,
        since: Option<u64>,
        wake: Arc<Wake>,
        active_console: Arc<Mutex<Option<String>>>,
    ) -> Result<EventSubscription, ClientError> {
        self.subscribe_inner(since, Some(wake), Some(active_console))
    }

    fn subscribe_inner(
        &mut self,
        since: Option<u64>,
        wake: Option<Arc<Wake>>,
        active_console: Option<Arc<Mutex<Option<String>>>>,
    ) -> Result<EventSubscription, ClientError> {
        let mut conn = Connection::connect(&self.socket)?;
        conn.hello()?;
        let params = match since {
            Some(seq) => json!({ "since": seq }),
            None => json!({}),
        };
        conn.request(METHOD_EVENTS_SUBSCRIBE, params)?;

        // The background reader blocks until an event arrives or the socket is shut down.
        conn.stream.set_read_timeout(None)?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let (sender, receiver) = mpsc::channel();
        let reader = conn.reader;
        let guard = match since {
            Some(seq) => SeqGuard::from_last(seq),
            None => SeqGuard::new(),
        };
        let handle = thread::Builder::new()
            .name("hive-ui-events".to_owned())
            .spawn(move || {
                event_reader_loop(reader, sender, thread_stop, guard, wake, active_console)
            })
            .map_err(ClientError::Io)?;
        Ok(EventSubscription {
            receiver,
            stop,
            stream: conn.stream,
            handle: Some(handle),
        })
    }

    fn request_unit(&mut self, method: &str, params: Value) -> Result<(), ClientError> {
        self.request(method, params).map(|_| ())
    }
}

fn event_reader_loop(
    mut reader: BufReader<UnixStream>,
    sender: mpsc::Sender<ClientEvent>,
    stop: Arc<AtomicBool>,
    mut guard: SeqGuard,
    wake: Option<Arc<Wake>>,
    active_console: Option<Arc<Mutex<Option<String>>>>,
) {
    let notify = |wake: &Option<Arc<Wake>>| {
        if let Some(wake) = wake {
            wake.notify();
        }
    };
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => {
                if !stop.load(Ordering::Relaxed) {
                    let _ = sender.send(ClientEvent::Closed);
                    notify(&wake);
                }
                return;
            }
            Ok(_) => {}
            Err(_) => {
                if !stop.load(Ordering::Relaxed) {
                    let _ = sender.send(ClientEvent::Closed);
                    notify(&wake);
                }
                return;
            }
        }
        if line.trim().is_empty() {
            continue;
        }
        let event: Event = match decode_line(&line) {
            Ok(event) => event,
            Err(_) => {
                let _ = sender.send(ClientEvent::ResyncRequired);
                notify(&wake);
                return;
            }
        };
        if let Some(seq) = event.seq {
            if guard.accept(seq).is_err() {
                let _ = sender.send(ClientEvent::ResyncRequired);
                notify(&wake);
                return;
            }
        }
        if is_hidden_session_output(&event, active_console.as_ref()) {
            continue;
        }
        if sender.send(ClientEvent::SessionEvent { event }).is_err() {
            return;
        }
        notify(&wake);
    }
}

/// Returns true when `event` is console output of a session that is not the active console.
///
/// Hidden output is dropped inside the reader thread: queueing it would grow the channel
/// without bound while the UI is not draining it, and notifying `Wake` would schedule a full
/// window redraw for a session the user cannot see.
fn is_hidden_session_output(
    event: &Event,
    active_console: Option<&Arc<Mutex<Option<String>>>>,
) -> bool {
    if event.event != hive_ipc::event_names::SESSION_OUTPUT {
        return false;
    }
    let Some(active_console) = active_console else {
        return false;
    };
    let active = active_console
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    match active {
        Some(active) => {
            event.data.get("session_id").and_then(Value::as_str) != Some(active.as_str())
        }
        None => true,
    }
}

#[derive(serde::Deserialize)]
struct SubsStatusWire {
    #[serde(default)]
    active: Option<Subscription>,
    #[serde(default)]
    fallback: Option<Subscription>,
    checked_at: i64,
    providers: Vec<ProviderStatusWire>,
    #[serde(default)]
    quota_errors: Option<Vec<QuotaErrorWire>>,
}

#[derive(serde::Deserialize)]
struct ProviderStatusWire {
    provider: String,
    readiness: Readiness,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(serde::Deserialize)]
struct QuotaErrorWire {
    provider: String,
    reason: String,
    ts: i64,
}

struct Connection {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl Connection {
    fn connect(socket: &Path) -> Result<Self, ClientError> {
        let stream = UnixStream::connect(socket).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                ClientError::Unavailable(format!("daemon is not running at {}", socket.display()))
            }
            _ => ClientError::Io(err),
        })?;
        stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
        stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
        let reader = BufReader::new(stream.try_clone()?);
        Ok(Self {
            stream,
            reader,
            next_id: 0,
        })
    }

    fn hello(&mut self) -> Result<HelloResult, ClientError> {
        let params = HelloParams {
            client: "hive-ui".to_owned(),
            version: hive_core::VERSION.to_owned(),
            protocol: PROTOCOL_VERSION,
        };
        let result = self.request(METHOD_HELLO, serde_json::to_value(params)?)?;
        let hello: HelloResult = serde_json::from_value(result)?;
        check_protocol(hello.protocol).map_err(ClientError::Protocol)?;
        Ok(hello)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.next_id = self.next_id.wrapping_add(1);
        let id = format!("hive-ui-{}", self.next_id);
        let request = Request::new(id.clone(), method, params);
        let line = encode_line(&request).map_err(ClientError::Protocol)?;
        self.stream.write_all(line.as_bytes())?;
        self.stream.flush()?;

        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line)?;
            if read == 0 {
                return Err(ClientError::Eof);
            }
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = decode_line(&line).map_err(ClientError::Protocol)?;
            let response_id = value.get("id").and_then(Value::as_str);
            if response_id != Some(id.as_str()) {
                continue;
            }
            let response: Response = serde_json::from_value(value)?;
            if let Some(error) = response.error {
                return Err(ClientError::Daemon(error));
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(session_id: &str, data: &[u8]) -> InputJob {
        InputJob {
            session_id: session_id.to_owned(),
            data: data.to_vec(),
        }
    }

    #[test]
    fn coalesce_jobs_merges_consecutive_same_session_in_order() {
        let merged = coalesce_jobs(vec![
            job("a", b"he"),
            job("a", b"llo"),
            job("b", b"x"),
            job("b", b"y"),
            job("a", b"!"),
        ]);
        assert_eq!(
            merged,
            vec![
                ("a".to_owned(), b"hello".to_vec()),
                ("b".to_owned(), b"xy".to_vec()),
                ("a".to_owned(), b"!".to_vec()),
            ]
        );
    }

    #[test]
    fn coalesce_jobs_empty_input_gives_empty_output() {
        assert!(coalesce_jobs(Vec::new()).is_empty());
    }
}
