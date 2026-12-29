//! External module process adapter, see ADR 0017 and `docs/module-protocol.md`.
//!
//! External modules are separate executables speaking UTF-8 JSON-lines on stdin/stdout. Each
//! module process is started lazily on the first call, performs a `hello` handshake and is then
//! driven with request/response messages. Every call has a single deadline: a hung process is
//! killed (whole process group) and the connection is dropped so the next call can start a fresh
//! process.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, RwLock, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::config::ExternalModuleConfig;
use hive_mod_api::{
    ActionResult, ActionSpec, Capabilities, FetchResult, Filter, Health, Item, ItemDetail, Module,
    ModuleError,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::modules::host::DEFAULT_TIMEOUT;

/// Protocol API version spoken by this daemon.
pub const EXTERNAL_API_VERSION: u32 = 1;

/// Margin subtracted from the host deadline so the adapter can kill a hung child and produce its
/// own clear error before `ModuleHost`'s outer watchdog fires.
const TIMEOUT_MARGIN: Duration = Duration::from_millis(200);

/// Upper bound for joining reader/writer threads when dropping a connection. Keeps
/// `Drop for Connection` from hanging forever (for example when a grandchild keeps the stdout
/// pipe open); the remaining threads are detached.
const JOIN_TIMEOUT: Duration = Duration::from_millis(100);

/// Poll interval while waiting for the per-module state mutex within the call deadline.
const LOCK_POLL: Duration = Duration::from_millis(2);

/// One external tracker module running as a child process.
#[derive(Debug)]
pub struct ExternalModule {
    id: String,
    config: ExternalModuleConfig,
    state: Mutex<State>,
    meta: RwLock<HandshakeMeta>,
}

#[derive(Debug, Default)]
struct State {
    connection: Option<Connection>,
    last_error: Option<String>,
    /// Set when the process started but its handshake was a protocol validation failure; the
    /// module is considered permanently incompatible until the daemon restarts. Transport
    /// failures during the handshake are not sticky and retry on the next call.
    fatal_error: Option<String>,
}

/// Latest successful handshake metadata, shared and refreshed on every (re)spawn.
///
/// `Module::version`/`display_name` return `&str`, so the strings are leaked once per successful
/// handshake (a tiny, bounded leak per process restart) to keep the references valid.
#[derive(Debug, Clone)]
struct HandshakeMeta {
    id: &'static str,
    version: &'static str,
    display_name: &'static str,
    capabilities: Capabilities,
}

impl HandshakeMeta {
    fn initial(id: &str) -> Self {
        let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
        Self {
            id,
            version: "0.0.0",
            display_name: id,
            capabilities: Capabilities::default(),
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedHello {
    id: String,
    version: String,
    display_name: String,
    capabilities: Capabilities,
}

#[derive(Debug)]
struct HandshakeFailure {
    reason: String,
    sticky: bool,
}

impl HandshakeFailure {
    fn protocol(reason: String) -> Self {
        Self {
            reason,
            sticky: true,
        }
    }

    fn transport(reason: String) -> Self {
        Self {
            reason,
            sticky: false,
        }
    }
}

#[derive(Debug)]
struct Connection {
    child: Child,
    /// Set once `try_wait`/`wait` has collected the exit status: the pid may then be recycled, so
    /// the process group must not be signaled anymore.
    reaped: bool,
    writer: Option<Sender<WriteCommand>>,
    writer_thread: Option<JoinHandle<()>>,
    receiver: Receiver<ReaderMessage>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
}

#[derive(Debug)]
enum WriteCommand {
    Line {
        bytes: Vec<u8>,
        done: Sender<Result<(), String>>,
    },
}

#[derive(Debug)]
enum ReaderMessage {
    Line(String),
    Error(String),
    Eof,
}

#[derive(Debug)]
enum RpcError {
    Timeout,
    Eof(Option<String>),
    Io(String),
    Module { code: String, message: String },
    Protocol(String),
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Stop accepting writes, then kill the whole process group (including grandchildren) and
        // reap the direct child. Thread joins are bounded so a grandchild holding stdout/stderr
        // pipes open cannot hang the drop under the module state mutex.
        self.writer.take();
        kill_process_group(&mut self.child, self.reaped);
        let mut handles = Vec::new();
        if let Some(handle) = self.writer_thread.take() {
            handles.push(handle);
        }
        if let Some(handle) = self.reader.take() {
            handles.push(handle);
        }
        join_bounded(handles, JOIN_TIMEOUT);
    }
}

impl ExternalModule {
    /// Creates an adapter for module `id` launched with `config`; no process is started yet.
    pub fn new(id: impl Into<String>, config: ExternalModuleConfig) -> Self {
        let id = id.into();
        let meta = HandshakeMeta::initial(&id);
        Self {
            id,
            config,
            state: Mutex::new(State::default()),
            meta: RwLock::new(meta),
        }
    }

    fn read_meta(&self) -> std::sync::RwLockReadGuard<'_, HandshakeMeta> {
        self.meta
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn update_meta(&self, hello: ParsedHello) {
        let meta = HandshakeMeta {
            id: Box::leak(hello.id.into_boxed_str()),
            version: Box::leak(hello.version.into_boxed_str()),
            display_name: Box::leak(hello.display_name.into_boxed_str()),
            capabilities: hello.capabilities,
        };
        *self
            .meta
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = meta;
    }

    fn spawn_process(&self, deadline: Instant, timeout: Duration) -> Result<Connection, String> {
        if Instant::now() >= deadline {
            return Err(format!(
                "module `{}` timed out after {timeout:?} before starting process",
                self.id
            ));
        }
        let mut command = Command::new(&self.config.command);
        command.args(&self.config.args);
        for entry in &self.config.env {
            let Some((key, value)) = entry.split_once('=') else {
                return Err(format!(
                    "module `{}` has invalid env entry: expected KEY=VALUE",
                    self.id
                ));
            };
            if key.is_empty() {
                return Err(format!(
                    "module `{}` has invalid env entry: key must not be empty",
                    self.id
                ));
            }
            if key.contains('\0') || value.contains('\0') {
                return Err(format!(
                    "module `{}` has invalid env entry: NUL is not allowed",
                    self.id
                ));
            }
            command.env(key, value);
        }
        command.process_group(0);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        let mut child = command
            .spawn()
            .map_err(|err| format!("module `{}` cannot start: {err}", self.id))?;
        let Some(stdin) = child.stdin.take() else {
            kill_process_group(&mut child, false);
            return Err(format!("module `{}` stdin is not piped", self.id));
        };
        let Some(stdout) = child.stdout.take() else {
            kill_process_group(&mut child, false);
            return Err(format!("module `{}` stdout is not piped", self.id));
        };

        let (sender, receiver) = mpsc::channel();
        let thread_name = format!("hive-mod-stdout-{}", self.id);
        let reader = match std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            if sender.send(ReaderMessage::Line(line)).is_err() {
                                return;
                            }
                        }
                        Err(err) => {
                            let _ = sender.send(ReaderMessage::Error(err.to_string()));
                            return;
                        }
                    }
                }
                let _ = sender.send(ReaderMessage::Eof);
            }) {
            Ok(handle) => handle,
            Err(err) => {
                kill_process_group(&mut child, false);
                return Err(format!(
                    "module `{}` cannot start reader thread: {err}",
                    self.id
                ));
            }
        };

        let (writer, writer_rx) = mpsc::channel::<WriteCommand>();
        let writer_name = format!("hive-mod-stdin-{}", self.id);
        let writer_thread = match std::thread::Builder::new()
            .name(writer_name)
            .spawn(move || {
                let mut stdin = stdin;
                while let Ok(WriteCommand::Line { bytes, done }) = writer_rx.recv() {
                    let result = stdin
                        .write_all(&bytes)
                        .and_then(|_| stdin.flush())
                        .map_err(|err| err.to_string());
                    let failed = result.is_err();
                    let _ = done.send(result);
                    if failed {
                        break;
                    }
                }
            }) {
            Ok(handle) => handle,
            Err(err) => {
                kill_process_group(&mut child, false);
                join_bounded(vec![reader], JOIN_TIMEOUT);
                return Err(format!(
                    "module `{}` cannot start stdin writer thread: {err}",
                    self.id
                ));
            }
        };

        Ok(Connection {
            child,
            reaped: false,
            writer: Some(writer),
            writer_thread: Some(writer_thread),
            receiver,
            reader: Some(reader),
            next_id: 1,
        })
    }

    fn spawn_and_handshake(
        &self,
        deadline: Instant,
        timeout: Duration,
    ) -> Result<(Connection, ParsedHello), HandshakeFailure> {
        let mut connection = self
            .spawn_process(deadline, timeout)
            .map_err(HandshakeFailure::transport)?;
        match connection.handshake(&self.id, deadline, timeout) {
            Ok(hello) => Ok((connection, hello)),
            Err(failure) => {
                drop(connection);
                Err(failure)
            }
        }
    }

    fn lock_state_until(
        &self,
        deadline: Instant,
        timeout: Duration,
    ) -> Result<MutexGuard<'_, State>, ModuleError> {
        loop {
            match self.state.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::Poisoned(poisoned)) => return Ok(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(ModuleError::Unavailable(format!(
                            "module `{}` timed out after {timeout:?} waiting for module lock",
                            self.id
                        )));
                    }
                    std::thread::sleep((deadline - now).min(LOCK_POLL));
                }
            }
        }
    }

    fn prepare(
        &self,
        state: &mut State,
        deadline: Instant,
        timeout: Duration,
    ) -> Result<(), ModuleError> {
        if let Some(reason) = &state.fatal_error {
            return Err(ModuleError::Unavailable(reason.clone()));
        }
        if state.connection.is_none() {
            match self.spawn_and_handshake(deadline, timeout) {
                Ok((connection, hello)) => {
                    self.update_meta(hello);
                    state.connection = Some(connection);
                    state.last_error = None;
                }
                Err(failure) => {
                    if failure.sticky {
                        state.fatal_error = Some(failure.reason.clone());
                    }
                    state.last_error = Some(failure.reason.clone());
                    return Err(ModuleError::Unavailable(failure.reason));
                }
            }
        }
        Ok(())
    }

    fn call_typed<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, ModuleError> {
        let value = self.call_value(method, params)?;
        serde_json::from_value::<T>(value).map_err(|err| {
            ModuleError::Failed(format!(
                "module `{}` returned invalid `{method}` result: {err}",
                self.id
            ))
        })
    }

    fn call_value(&self, method: &str, params: Value) -> Result<Value, ModuleError> {
        let timeout = effective_timeout(DEFAULT_TIMEOUT);
        let deadline = Instant::now() + timeout;
        let mut guard = self.lock_state_until(deadline, timeout)?;
        let state = &mut *guard;
        self.prepare(state, deadline, timeout)?;
        let outcome = {
            let connection = state
                .connection
                .as_mut()
                .expect("connection prepared before request");
            connection.request(method, params, deadline)
        };
        match outcome {
            Ok(value) => {
                state.last_error = None;
                Ok(value)
            }
            Err(err) => {
                let (error, drop_connection) = map_rpc_error(&self.id, err, timeout);
                if drop_connection {
                    state.connection = None;
                }
                state.last_error = Some(error.to_string());
                Err(error)
            }
        }
    }
}

impl Module for ExternalModule {
    fn id(&self) -> &str {
        let id: &'static str = { self.read_meta().id };
        id
    }

    fn version(&self) -> &str {
        let version: &'static str = { self.read_meta().version };
        version
    }

    fn display_name(&self) -> &str {
        let display_name: &'static str = { self.read_meta().display_name };
        display_name
    }

    fn capabilities(&self) -> Capabilities {
        self.read_meta().capabilities
    }

    fn fetch(&self, filter: &Filter) -> Result<FetchResult, ModuleError> {
        self.call_typed("fetch", json!({ "filter": filter }))
    }

    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError> {
        self.call_typed("describe", json!({ "itemId": item_id }))
    }

    fn actions(&self, item: &Item) -> Vec<ActionSpec> {
        self.describe(&item.id)
            .map(|detail| detail.actions)
            .unwrap_or_default()
    }

    fn perform(
        &self,
        action: &str,
        payload: &Value,
        dry_run: bool,
    ) -> Result<ActionResult, ModuleError> {
        self.call_typed(
            "execute",
            json!({
                "action": action,
                "payload": payload,
                "dryRun": dry_run,
            }),
        )
    }

    fn configure(&self, config: &toml::Value) -> Result<(), ModuleError> {
        let value = serde_json::to_value(config).map_err(|err| {
            ModuleError::Failed(format!(
                "module `{}` config cannot be serialized: {err}",
                self.id
            ))
        })?;
        let _: Value = self.call_typed("configure", json!({ "config": value }))?;
        Ok(())
    }

    fn health(&self) -> Health {
        let timeout = effective_timeout(DEFAULT_TIMEOUT);
        let deadline = Instant::now() + timeout;
        let mut guard = match self.lock_state_until(deadline, timeout) {
            Ok(guard) => guard,
            Err(err) => return Health::Unavailable(health_reason(err)),
        };
        let state = &mut *guard;
        if let Some(reason) = &state.fatal_error {
            return Health::Unavailable(reason.clone());
        }
        if let Err(err) = self.prepare(state, deadline, timeout) {
            return Health::Unavailable(health_reason(err));
        }
        let outcome = {
            let connection = state
                .connection
                .as_mut()
                .expect("connection prepared before health check");
            connection.request("health", json!({}), deadline)
        };
        match outcome {
            Ok(value) => {
                let status = value.get("status").and_then(Value::as_str);
                match status {
                    Some("ready") => {
                        state.last_error = None;
                        Health::Ready
                    }
                    Some("unavailable") => {
                        let reason = value
                            .get("reason")
                            .and_then(Value::as_str)
                            .filter(|reason| !reason.trim().is_empty())
                            .unwrap_or("module reported unavailable")
                            .to_owned();
                        state.last_error = Some(reason.clone());
                        Health::Unavailable(reason)
                    }
                    other => {
                        let reason = format!(
                            "module `{}` returned invalid health status: {other:?}",
                            self.id
                        );
                        state.last_error = Some(reason.clone());
                        Health::Unavailable(reason)
                    }
                }
            }
            Err(err) => {
                let (error, drop_connection) = map_rpc_error(&self.id, err, timeout);
                if drop_connection {
                    state.connection = None;
                }
                let reason = health_reason(error);
                state.last_error = Some(reason.clone());
                Health::Unavailable(reason)
            }
        }
    }
}

impl Connection {
    fn handshake(
        &mut self,
        module_id: &str,
        deadline: Instant,
        timeout: Duration,
    ) -> Result<ParsedHello, HandshakeFailure> {
        loop {
            let line = match self.read_line_until(deadline) {
                Ok(line) => line,
                Err(RpcError::Timeout) => {
                    return Err(HandshakeFailure::transport(format!(
                        "module `{module_id}` timed out after {timeout:?} waiting for hello"
                    )));
                }
                Err(RpcError::Eof(status)) => {
                    return Err(HandshakeFailure::transport(exited_message(
                        module_id,
                        status,
                        "during handshake",
                    )));
                }
                Err(RpcError::Io(message)) => {
                    return Err(HandshakeFailure::transport(format!(
                        "module `{module_id}` handshake i/o error: {message}"
                    )));
                }
                Err(RpcError::Module { message, .. }) => {
                    return Err(HandshakeFailure::transport(format!(
                        "module `{module_id}` handshake failed: {message}"
                    )));
                }
                Err(RpcError::Protocol(message)) => {
                    return Err(HandshakeFailure::transport(format!(
                        "module `{module_id}` handshake protocol error: {message}"
                    )));
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(trimmed).map_err(|err| {
                HandshakeFailure::protocol(format!(
                    "module `{module_id}` sent invalid hello JSON: {err}"
                ))
            })?;
            let method = value.get("method").and_then(Value::as_str);
            if method != Some("hello") {
                return Err(HandshakeFailure::protocol(format!(
                    "module `{module_id}` handshake expected `hello` notification, got {method:?}"
                )));
            }
            let params = value
                .get("params")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    HandshakeFailure::protocol(format!(
                        "module `{module_id}` hello is missing params"
                    ))
                })?;
            match params.get("apiVersion").and_then(Value::as_u64) {
                Some(version) if version == u64::from(EXTERNAL_API_VERSION) => {}
                Some(version) => {
                    return Err(HandshakeFailure::protocol(format!(
                        "module `{module_id}` speaks incompatible api_version {version}, daemon expects {EXTERNAL_API_VERSION}"
                    )));
                }
                None => {
                    return Err(HandshakeFailure::protocol(format!(
                        "module `{module_id}` hello is missing numeric apiVersion"
                    )));
                }
            }
            let reported_id = params.get("id").and_then(Value::as_str).unwrap_or("");
            if reported_id != module_id {
                return Err(HandshakeFailure::protocol(format!(
                    "module `{module_id}` hello reported id `{reported_id}`, expected `{module_id}`"
                )));
            }
            let version = params.get("version").and_then(Value::as_str).unwrap_or("");
            if !hive_mod_api::is_valid_semver(version) {
                return Err(HandshakeFailure::protocol(format!(
                    "module `{module_id}` hello reported invalid semver version `{version}`"
                )));
            }
            let display_name = params
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("");
            if display_name.trim().is_empty() {
                return Err(HandshakeFailure::protocol(format!(
                    "module `{module_id}` hello reported an empty displayName"
                )));
            }
            let capabilities = match params.get("capabilities") {
                Some(raw) => {
                    serde_json::from_value::<Capabilities>(raw.clone()).map_err(|err| {
                        HandshakeFailure::protocol(format!(
                            "module `{module_id}` hello reported invalid capabilities: {err}"
                        ))
                    })?
                }
                None => Capabilities::default(),
            };
            return Ok(ParsedHello {
                id: reported_id.to_owned(),
                version: version.to_owned(),
                display_name: display_name.to_owned(),
                capabilities,
            });
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        deadline: Instant,
    ) -> Result<Value, RpcError> {
        if Instant::now() >= deadline {
            return Err(RpcError::Timeout);
        }
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&request)
            .map_err(|err| RpcError::Protocol(format!("cannot serialize request: {err}")))?;
        line.push('\n');

        let (done, done_rx) = mpsc::channel();
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| RpcError::Io("module stdin is closed".to_owned()))?;
        writer
            .send(WriteCommand::Line {
                bytes: line.into_bytes(),
                done,
            })
            .map_err(|_| RpcError::Io("module stdin writer stopped".to_owned()))?;

        let remaining = deadline.saturating_duration_since(Instant::now());
        match done_rx.recv_timeout(remaining) {
            Ok(Ok(())) => {}
            Ok(Err(message)) => return Err(RpcError::Io(message)),
            Err(RecvTimeoutError::Timeout) => return Err(RpcError::Timeout),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(RpcError::Io("module stdin writer stopped".to_owned()));
            }
        }

        loop {
            if Instant::now() >= deadline {
                return Err(RpcError::Timeout);
            }
            let line = self.read_line_until(deadline)?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if value.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                let code = error
                    .get("code")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| "module returned an error".to_owned());
                return Err(RpcError::Module { code, message });
            }
            if let Some(result) = value.get("result") {
                return Ok(result.clone());
            }
            return Err(RpcError::Protocol(
                "response contains neither `result` nor `error`".to_owned(),
            ));
        }
    }

    fn read_line_until(&mut self, deadline: Instant) -> Result<String, RpcError> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match self.receiver.recv_timeout(remaining) {
            Ok(ReaderMessage::Line(line)) => Ok(line),
            Ok(ReaderMessage::Error(message)) => Err(RpcError::Io(message)),
            Ok(ReaderMessage::Eof) => Err(RpcError::Eof(self.exit_status())),
            Err(RecvTimeoutError::Timeout) => Err(RpcError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Err(RpcError::Eof(self.exit_status())),
        }
    }

    fn exit_status(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.reaped = true;
                Some(status.to_string())
            }
            _ => None,
        }
    }
}

fn kill_process_group(child: &mut Child, reaped: bool) {
    if reaped {
        // The child was already collected by `try_wait`/`wait`, so its pid may have been recycled
        // by an unrelated process: never signal the process group in that case.
        return;
    }
    let pid = child.id();
    if pid != 0 {
        let _ = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn join_bounded(handles: Vec<JoinHandle<()>>, timeout: Duration) {
    if handles.is_empty() {
        return;
    }
    let (sender, receiver) = mpsc::channel();
    let spawn_result = std::thread::Builder::new()
        .name("hive-mod-reap".to_owned())
        .spawn(move || {
            for handle in handles {
                let _ = handle.join();
            }
            let _ = sender.send(());
        });
    if spawn_result.is_ok() {
        let _ = receiver.recv_timeout(timeout);
    }
}

fn effective_timeout(timeout: Duration) -> Duration {
    timeout.saturating_sub(TIMEOUT_MARGIN)
}

fn exited_message(module_id: &str, status: Option<String>, context: &str) -> String {
    let suffix = if context.is_empty() {
        String::new()
    } else {
        format!(" {context}")
    };
    match status {
        Some(status) => {
            format!("module `{module_id}` exited unexpectedly{suffix} ({status})")
        }
        None => format!("module `{module_id}` exited unexpectedly{suffix}"),
    }
}

fn map_rpc_error(module_id: &str, error: RpcError, timeout: Duration) -> (ModuleError, bool) {
    match error {
        RpcError::Timeout => (
            ModuleError::Unavailable(format!("module `{module_id}` timed out after {timeout:?}")),
            true,
        ),
        RpcError::Eof(status) => (
            ModuleError::Unavailable(exited_message(module_id, status, "")),
            true,
        ),
        RpcError::Io(message) => (
            ModuleError::Unavailable(format!("module `{module_id}` i/o error: {message}")),
            true,
        ),
        RpcError::Module { code, message } => (map_module_error_code(&code, message), false),
        RpcError::Protocol(message) => (
            ModuleError::Failed(format!("module `{module_id}` protocol error: {message}")),
            false,
        ),
    }
}

fn map_module_error_code(code: &str, message: String) -> ModuleError {
    match code {
        "invalid" => ModuleError::Invalid(message),
        "not_found" => ModuleError::NotFound(message),
        "rejected" => ModuleError::Rejected(message),
        "failed" => ModuleError::Failed(message),
        "unavailable" => ModuleError::Unavailable(message),
        _ => ModuleError::Failed(message),
    }
}

fn health_reason(error: ModuleError) -> String {
    match error {
        ModuleError::Unavailable(reason) => reason,
        other => other.to_string(),
    }
}
