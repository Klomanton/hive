//! Blocking helpers to check, stop, start and restart the hive daemon.
//!
//! The client speaks the same JSONL protocol as `hive-cli`: it sends `hello` first and then
//! matches responses by request id, ignoring event lines that carry no matching `id`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use hive_ipc::{
    check_protocol, encode_line, HelloParams, HelloResult, Request, Response,
    METHOD_DAEMON_SHUTDOWN, METHOD_HELLO, PROTOCOL_VERSION,
};
use serde_json::Value;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(3);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const START_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const CLIENT_NAME: &str = "hive-updater";

struct Client {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl Client {
    fn connect(socket: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket)
            .map_err(|err| format!("cannot connect to {}: {err}", socket.display()))?;
        stream
            .set_read_timeout(Some(SOCKET_TIMEOUT))
            .map_err(|err| format!("cannot set read timeout on {}: {err}", socket.display()))?;
        stream
            .set_write_timeout(Some(SOCKET_TIMEOUT))
            .map_err(|err| format!("cannot set write timeout on {}: {err}", socket.display()))?;
        let reader = BufReader::new(
            stream
                .try_clone()
                .map_err(|err| format!("cannot clone daemon stream: {err}"))?,
        );
        Ok(Self {
            stream,
            reader,
            next_id: 0,
        })
    }

    fn hello(&mut self) -> Result<HelloResult, String> {
        let params = HelloParams {
            client: CLIENT_NAME.to_owned(),
            version: hive_core::VERSION.to_owned(),
            protocol: PROTOCOL_VERSION,
        };
        let params = serde_json::to_value(params)
            .map_err(|err| format!("cannot encode hello parameters: {err}"))?;
        let result = self.request(METHOD_HELLO, params)?;
        let hello: HelloResult = serde_json::from_value(result)
            .map_err(|err| format!("invalid hello response: {err}"))?;
        check_protocol(hello.protocol).map_err(|err| err.to_string())?;
        Ok(hello)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = format!("updater-{}", self.next_id);
        let request = Request::new(id.clone(), method, params);
        let line = encode_line(&request).map_err(|err| format!("cannot encode request: {err}"))?;
        self.stream
            .write_all(line.as_bytes())
            .map_err(|err| format!("cannot send {method} request: {err}"))?;
        self.stream
            .flush()
            .map_err(|err| format!("cannot flush {method} request: {err}"))?;

        let mut line = String::new();
        loop {
            line.clear();
            let read = self
                .reader
                .read_line(&mut line)
                .map_err(|err| format!("cannot read {method} response: {err}"))?;
            if read == 0 {
                return Err(format!(
                    "daemon closed the connection while waiting for {method} response"
                ));
            }
            let value: Value = match serde_json::from_str(line.trim_end_matches(['\r', '\n'])) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if value.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                continue; // an event pushed on the subscription stream
            }
            let response: Response = serde_json::from_value(value)
                .map_err(|err| format!("invalid {method} response: {err}"))?;
            if let Some(error) = response.error {
                return Err(format!("daemon error: {error}"));
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }
}

/// Returns `true` when the daemon accepts a connection on `socket` and answers `hello`.
pub fn daemon_alive(socket: &Path) -> bool {
    match Client::connect(socket) {
        Ok(mut client) => client.hello().is_ok(),
        Err(_) => false,
    }
}

/// Sends `daemon.shutdown` to the daemon at `socket` and waits up to 3 s for the socket
/// file to disappear.
pub fn stop_daemon(socket: &Path) -> Result<(), String> {
    let mut client = Client::connect(socket)?;
    client.hello()?;
    client.request(METHOD_DAEMON_SHUTDOWN, serde_json::json!({}))?;
    let deadline = Instant::now() + STOP_TIMEOUT;
    while socket.exists() && Instant::now() < deadline {
        std::thread::sleep(POLL_INTERVAL);
    }
    if socket.exists() {
        return Err(format!(
            "daemon did not remove its socket {} within {}s",
            socket.display(),
            STOP_TIMEOUT.as_secs()
        ));
    }
    Ok(())
}

/// Spawns `binary` detached (stdin/stdout/stderr null, own process group) and waits up to
/// 5 s until the daemon answers `hello` on `socket`.
pub fn start_daemon(binary: &Path, socket: &Path) -> Result<(), String> {
    let mut child = Command::new(binary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|err| format!("cannot start {}: {err}", binary.display()))?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if daemon_alive(socket) {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("{} exited early with {status}", binary.display()));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out after {}s waiting for the daemon socket {}",
                START_TIMEOUT.as_secs(),
                socket.display()
            ));
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// Stops the daemon at `socket` and starts `<prefix>/bin/hived`.
pub fn restart_daemon(prefix: &Path, socket: &Path) -> Result<(), String> {
    stop_daemon(socket)?;
    start_daemon(&prefix.join("bin").join("hived"), socket)
}

/// Best-effort `systemctl --user daemon-reload`; all errors and a missing `systemctl`
/// binary are ignored.
pub fn reload_user_manager() {
    let _ = Command::new("systemctl")
        .arg("--user")
        .arg("daemon-reload")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
