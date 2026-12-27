#![allow(dead_code)]

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::{DaemonError, DaemonOptions};
use hive_ipc::{decode_line, encode_line, HelloParams, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use serde_json::{json, Value};

pub const WAIT: Duration = Duration::from_secs(8);

pub struct TestConn {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl TestConn {
    pub fn connect(socket_path: &Path) -> Self {
        let stream = UnixStream::connect(socket_path).expect("connect to daemon socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("set write timeout");
        let writer = stream.try_clone().expect("clone socket");
        Self {
            writer,
            reader: BufReader::new(stream),
            next_id: 0,
        }
    }

    pub fn send_raw(&mut self, line: &str) {
        self.writer
            .write_all(line.as_bytes())
            .expect("write raw line");
        self.writer.flush().expect("flush raw line");
    }

    pub fn call(&mut self, method: &str, params: Value) -> Response {
        self.next_id += 1;
        let request = Request::new(format!("req-{}", self.next_id), method, params);
        let line = encode_line(&request).expect("encode request");
        self.send_raw(&line);
        self.read_response()
    }

    pub fn call_ok(&mut self, method: &str, params: Value) -> Value {
        let response = self.call(method, params);
        assert!(response.is_ok(), "`{method}` failed: {:?}", response.error);
        response.result.unwrap_or(Value::Null)
    }

    pub fn hello(&mut self, client: &str) -> Value {
        self.call_ok(
            "hello",
            json!({
                "client": client,
                "version": "0.1.0",
                "protocol": PROTOCOL_VERSION,
            }),
        )
    }

    pub fn read_response(&mut self) -> Response {
        loop {
            let mut line = String::new();
            let read = self
                .reader
                .read_line(&mut line)
                .expect("read response line");
            assert!(
                read > 0,
                "daemon closed the connection while a response was expected"
            );
            if line.trim().is_empty() {
                continue;
            }
            return decode_line(&line).expect("decode response");
        }
    }

    pub fn read_event(&mut self) -> hive_ipc::Event {
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).expect("read event line");
            assert!(read > 0, "daemon closed the event stream");
            if line.trim().is_empty() {
                continue;
            }
            return decode_line(&line).expect("decode event");
        }
    }
}

pub struct DaemonRuntime {
    pub env: SandboxEnv,
    pub socket_path: PathBuf,
    handle: Option<JoinHandle<Result<(), DaemonError>>>,
}

impl DaemonRuntime {
    pub fn start(env: SandboxEnv, pi_extra_args: Vec<String>) -> Self {
        let pi_bin = console_binary_path().expect("fake-console binary");
        Self::start_with_pi(env, pi_bin, pi_extra_args)
    }

    pub fn start_with_pi(env: SandboxEnv, pi_bin: PathBuf, pi_extra_args: Vec<String>) -> Self {
        let socket_path = env.socket_file();
        let options = DaemonOptions {
            socket_path: Some(socket_path.clone()),
            db_path: Some(env.db_file()),
            pi_bin: Some(pi_bin),
            pi_extra_args,
        };
        let handle = std::thread::spawn(move || hive_daemon::run(options));
        let runtime = Self {
            env,
            socket_path,
            handle: Some(handle),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !runtime.socket_path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            runtime.socket_path.exists(),
            "hived did not create {}",
            runtime.socket_path.display()
        );
        runtime
    }

    pub fn connect(&self, client: &str) -> TestConn {
        let mut conn = TestConn::connect(&self.socket_path);
        conn.hello(client);
        conn
    }

    pub fn shutdown(&mut self) {
        self.stop(true);
    }

    pub fn stop(&mut self, assert_ok: bool) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        request_shutdown(&self.socket_path);
        let result = handle.join();
        if assert_ok {
            let result = result.expect("daemon thread panicked");
            assert!(result.is_ok(), "daemon exited with error: {result:?}");
        }
    }
}

impl Drop for DaemonRuntime {
    fn drop(&mut self) {
        if self.handle.is_some() {
            self.stop(false);
        }
    }
}

pub fn request_shutdown(socket_path: &Path) {
    let Ok(stream) = UnixStream::connect(socket_path) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let hello = Request::hello(
        "guard-hello",
        HelloParams {
            client: "hive-test-guard".to_owned(),
            version: "0.1.0".to_owned(),
            protocol: PROTOCOL_VERSION,
        },
    );
    send_request(&mut writer, &hello);
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    let shutdown = Request::new("guard-shutdown", "daemon.shutdown", json!({}));
    send_request(&mut writer, &shutdown);
    line.clear();
    let _ = reader.read_line(&mut line);
}

fn send_request(writer: &mut UnixStream, request: &Request) {
    if let Ok(line) = encode_line(request) {
        let _ = writer.write_all(line.as_bytes());
        let _ = writer.flush();
    }
}

pub struct EnvGuard {
    key: &'static str,
    previous: Option<OsString>,
}

impl EnvGuard {
    pub fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
        let previous = std::env::var_os(key);
        std::env::set_var(key, value);
        Self { key, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

pub fn write_config(env: &SandboxEnv, text: &str) {
    std::fs::create_dir_all(env.config_dir()).expect("create config dir");
    std::fs::write(env.config_dir().join("config.toml"), text).expect("write config.toml");
}

pub fn create_session(conn: &mut TestConn, project: &str, extra: Value) -> String {
    let mut params = json!({
        "project": project,
        "model": "fake/model",
        "thinking": "high",
    });
    if let (Some(base), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
    let created = conn.call_ok("sessions.create", params);
    created["id"]
        .as_str()
        .unwrap_or_else(|| panic!("session id missing from create response: {created}"))
        .to_owned()
}

pub fn session_state(conn: &mut TestConn, id: &str) -> String {
    let listed = conn.call_ok("sessions.list", json!({}));
    let sessions = listed
        .as_array()
        .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"));
    sessions
        .iter()
        .find(|session| session["id"] == id)
        .and_then(|session| session["state"].as_str())
        .unwrap_or_default()
        .to_owned()
}

pub fn wait_for_state(conn: &mut TestConn, id: &str, expected: &str) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let sessions = listed
            .as_array()
            .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"));
        if let Some(summary) = sessions.iter().find(|session| session["id"] == id) {
            if summary["state"] == expected {
                return summary.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not reach `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut condition: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Decoded snapshot from `sessions.terminal`.
pub fn terminal(conn: &mut TestConn, id: &str) -> (Value, Vec<u8>) {
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    let data = hive_ipc::decode_bytes(snapshot["data"].as_str().unwrap_or_default())
        .expect("decode terminal snapshot");
    (snapshot, data)
}

/// Polls `sessions.terminal` until the decoded ring bytes contain `needle`.
pub fn wait_for_terminal_output(conn: &mut TestConn, id: &str, needle: &str) -> Vec<u8> {
    let deadline = Instant::now() + WAIT;
    loop {
        let (_, data) = terminal(conn, id);
        if String::from_utf8_lossy(&data).contains(needle) {
            return data;
        }
        assert!(
            Instant::now() < deadline,
            "terminal output for `{id}` did not contain `{needle}`: {:?}",
            String::from_utf8_lossy(&data)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits for the deterministic fake-console banner in the terminal ring.
pub fn wait_for_banner(conn: &mut TestConn, id: &str) -> Vec<u8> {
    wait_for_terminal_output(conn, id, CONSOLE_BANNER)
}

pub fn read_argv_records(path: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("argv record JSON"))
        .collect()
}

pub fn wait_for_argv_record(path: &Path, timeout: Duration, count: usize) -> Vec<Value> {
    let deadline = Instant::now() + timeout;
    loop {
        let records = read_argv_records(path);
        if records.len() >= count {
            return records;
        }
        assert!(
            Instant::now() < deadline,
            "expected {count} argv records in {}, got {records:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn argv_contains_arg(record: &Value, arg: &str) -> bool {
    record["argv"]
        .as_array()
        .is_some_and(|args| args.iter().any(|value| value == arg))
}

pub fn arg_value(record: &Value, flag: &str) -> Option<String> {
    let args = record["argv"].as_array()?;
    let index = args.iter().position(|value| value == flag)?;
    args.get(index + 1)?.as_str().map(str::to_owned)
}

pub fn last_record(records: &[Value]) -> &Value {
    records.last().expect("at least one argv record")
}

/// PIDs whose `/proc/<pid>/cmdline` contains `needle`.
pub fn matching_processes(needle: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let cmdline_path = Path::new("/proc").join(&name).join("cmdline");
        let Ok(bytes) = std::fs::read(&cmdline_path) else {
            continue;
        };
        let cmdline = String::from_utf8_lossy(&bytes).replace('\0', " ");
        if cmdline.contains(needle) {
            found.push(pid);
        }
    }
    found
}
