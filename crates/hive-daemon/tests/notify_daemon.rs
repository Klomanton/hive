use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hive_core::SessionState;
use hive_daemon::notify::StatusFile;
use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path, subs_fixture, SandboxEnv};
use serde_json::{json, Value};

struct TestConn {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl TestConn {
    fn connect(socket_path: &Path) -> Self {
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

    fn send_raw(&mut self, line: &str) {
        self.writer
            .write_all(line.as_bytes())
            .expect("write raw line");
        self.writer.flush().expect("flush raw line");
    }

    fn call(&mut self, method: &str, params: Value) -> Response {
        self.next_id += 1;
        let request = Request::new(format!("req-{}", self.next_id), method, params);
        let line = encode_line(&request).expect("encode request");
        self.send_raw(&line);
        self.read_response()
    }

    fn call_ok(&mut self, method: &str, params: Value) -> Value {
        let response = self.call(method, params);
        assert!(response.is_ok(), "`{method}` failed: {:?}", response.error);
        response.result.unwrap_or(Value::Null)
    }

    fn hello(&mut self) -> Value {
        self.call_ok(
            "hello",
            json!({
                "client": "hive-notify-daemon-test",
                "version": "0.1.0",
                "protocol": PROTOCOL_VERSION,
            }),
        )
    }

    fn read_response(&mut self) -> Response {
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
}

fn start_daemon(
    env: &SandboxEnv,
    scenario: &str,
) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path(scenario).to_string_lossy().into_owned(),
        ],
    };

    let handle = std::thread::spawn(move || hive_daemon::run(options));

    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        socket_path.exists(),
        "hived did not create {}",
        socket_path.display()
    );
    (socket_path, handle)
}

fn stop_daemon(mut conn: TestConn, handle: JoinHandle<Result<(), DaemonError>>) {
    let request = Request::new("shutdown-1", "daemon.shutdown", json!({}));
    let line = encode_line(&request).expect("encode shutdown");
    conn.send_raw(&line);

    let mut response_line = String::new();
    if let Ok(read) = conn.reader.read_line(&mut response_line) {
        if read > 0 {
            let response: Response = decode_line(&response_line).expect("decode shutdown response");
            assert!(
                response.is_ok(),
                "daemon.shutdown failed: {:?}",
                response.error
            );
        }
    }

    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn write_config(env: &SandboxEnv, status_file: &Path, agent_dir: Option<&Path>) {
    let mut text = format!("[bar]\nstatus_file = \"{}\"\n", status_file.display());
    if let Some(agent_dir) = agent_dir {
        text.push_str(&format!("[pi]\nagent_dir = \"{}\"\n", agent_dir.display()));
    }
    fs::write(env.config_dir().join("config.toml"), text).expect("write config");
}

fn read_status(path: &Path) -> Option<StatusFile> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn wait_for_status(
    path: &Path,
    timeout: Duration,
    condition: impl FnMut(&StatusFile) -> bool,
) -> StatusFile {
    let deadline = Instant::now() + timeout;
    let mut condition = condition;
    loop {
        if let Some(status) = read_status(path) {
            if condition(&status) {
                return status;
            }
        }
        assert!(
            Instant::now() < deadline,
            "status.json at {} did not reach the expected state",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read_log(env: &SandboxEnv) -> String {
    fs::read_to_string(env.data_dir().join("logs").join("hived.log")).unwrap_or_default()
}

fn wait_for_log(env: &SandboxEnv, needle: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if read_log(env).contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "log did not contain `{needle}`:\n{}",
            read_log(env)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// T13: a finished session is reflected in status.json with daemon info and missing subs.
#[test]
fn basic_run_writes_status_json_with_done_session() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    let missing_agent = env.root().join("missing-agent");
    write_config(&env, &status_file, Some(&missing_agent));
    let (socket_path, handle) = start_daemon(&env, "basic_run");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    let project = tempfile::tempdir().expect("project tempdir");
    let project_name = project
        .path()
        .file_name()
        .expect("project dir name")
        .to_string_lossy()
        .into_owned();
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Say hello",
            "name": "basic run",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let status = wait_for_status(&status_file, Duration::from_secs(8), |status| {
        status
            .sessions
            .iter()
            .any(|session| session.id.as_str() == session_id && session.state == SessionState::Done)
    });
    assert!(status.updated_at > 0, "updated_at = {}", status.updated_at);
    assert_eq!(status.daemon.pid, std::process::id());
    assert_eq!(status.daemon.version, hive_ipc::DAEMON_VERSION);
    let session = status
        .sessions
        .iter()
        .find(|session| session.id.as_str() == session_id)
        .expect("session in status.json");
    assert_eq!(session.state, SessionState::Done);
    assert_eq!(session.project, project_name);
    assert_eq!(session.title, "basic run");
    assert!(session.since > 0, "since = {}", session.since);
    assert_eq!(status.counts.running, 0);
    assert_eq!(status.counts.waiting, 0);
    assert_eq!(status.counts.error, 0);
    assert_eq!(status.counts.queued, 0);
    assert!(status.subs.active.is_none(), "subs = {:?}", status.subs);
    assert!(status.subs.fallback.is_none(), "subs = {:?}", status.subs);
    assert_eq!(status.subs.checked_at, 0);

    stop_daemon(conn, handle);
    assert!(
        !socket_path.exists(),
        "socket must be removed on clean shutdown"
    );
}

/// T13 / spec §11: waiting_user notifies while unfocused, then focus on another active tab
/// suppresses the notification for that session.
#[test]
fn ask_user_notifies_when_unfocused_and_focus_suppresses_active_session() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &status_file, None);
    let (socket_path, handle) = start_daemon(&env, "ask_user");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    let project = tempfile::tempdir().expect("project tempdir");

    let first = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Ask first",
        }),
    );
    let first_id = first["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let status = wait_for_status(&status_file, Duration::from_secs(8), |status| {
        status.counts.waiting == 1
            && status.sessions.iter().any(|session| {
                session.id.as_str() == first_id && session.state == SessionState::WaitingUser
            })
    });
    assert_eq!(status.counts.waiting, 1);
    let notification = format!("notification waiting_user session={first_id}");
    wait_for_log(&env, &notification, Duration::from_secs(5));

    // Create the second session while idle, focus its tab, then trigger its dialog. This makes
    // the focused-active-tab condition deterministic before the waiting_user transition.
    let second = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
        }),
    );
    let second_id = second["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();
    fs::write(
        env.state_dir().join("focus.json"),
        json!({"focused": true, "session": second_id}).to_string(),
    )
    .expect("write focus.json");
    conn.call_ok(
        "sessions.prompt",
        json!({"session_id": second_id, "text": "Ask second"}),
    );

    let status = wait_for_status(&status_file, Duration::from_secs(8), |status| {
        status.sessions.iter().any(|session| {
            session.id.as_str() == second_id && session.state == SessionState::WaitingUser
        })
    });
    assert!(
        status.counts.waiting >= 1,
        "second waiting session missing from counts: {:?}",
        status.counts
    );
    let suppressed = format!("notification waiting_user session={second_id}");
    assert!(
        !read_log(&env).contains(&suppressed),
        "focused active session must not notify:\n{}",
        read_log(&env)
    );
    let log = read_log(&env);
    assert!(
        log.contains(&notification),
        "first notification missing: {log}"
    );

    stop_daemon(conn, handle);
}

/// T13: `notify.test` logs the test notification and writes status.json immediately.
#[test]
fn notify_test_writes_status_file() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &status_file, None);
    let (socket_path, handle) = start_daemon(&env, "basic_run");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    assert!(
        !status_file.exists(),
        "status.json should not exist before any transition or notify.test"
    );
    let result = conn.call_ok("notify.test", json!({}));
    assert_eq!(result, json!({}));

    let status = wait_for_status(&status_file, Duration::from_secs(3), |_| true);
    assert!(status.updated_at > 0);
    assert_eq!(status.daemon.pid, std::process::id());
    assert_eq!(status.daemon.version, hive_ipc::DAEMON_VERSION);
    assert!(status.sessions.is_empty());
    wait_for_log(&env, "notification test", Duration::from_secs(2));

    stop_daemon(conn, handle);
}

/// T13 / T14 fixture contract: status.json maps a valid pi agent dir to active/fallback subs.
#[test]
fn status_json_includes_subscriptions_from_agent_dir() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    write_config(&env, &status_file, Some(&agent_dir));
    let (socket_path, handle) = start_daemon(&env, "basic_run");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    conn.call_ok("notify.test", json!({}));

    let status = wait_for_status(&status_file, Duration::from_secs(3), |_| true);
    let active = status.subs.active.expect("active subscription");
    assert_eq!(active.provider, "opencode-go");
    assert_eq!(active.model, "deepseek-v4.1-flash");
    let fallback = status.subs.fallback.expect("fallback subscription");
    assert_eq!(fallback.provider, "qwen-token-plan-individual");
    assert_eq!(fallback.model, "deepseek-v4.1-flash-1017");
    assert_eq!(status.subs.checked_at, 1_764_999_000);

    stop_daemon(conn, handle);
}

/// T13: a crashed session stays in status.json with its terminal error state and count.
#[test]
fn crashed_session_appears_in_status_json_with_error_state() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &status_file, None);
    let (socket_path, handle) = start_daemon(&env, "crash");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    let project = tempfile::tempdir().expect("project tempdir");
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Crash now",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let status = wait_for_status(&status_file, Duration::from_secs(8), |status| {
        status.counts.error >= 1
            && status.sessions.iter().any(|session| {
                session.id.as_str() == session_id && session.state == SessionState::Error
            })
    });
    assert!(status.counts.error >= 1, "counts = {:?}", status.counts);
    let session = status
        .sessions
        .iter()
        .find(|session| session.id.as_str() == session_id)
        .expect("crashed session in status.json");
    assert_eq!(session.state, SessionState::Error);
    assert!(session.since > 0, "since = {}", session.since);

    stop_daemon(conn, handle);
}

/// T22 review finding: hived heartbeats status.json so the bar widget's 10 s staleness check
/// keeps a live daemon visible during a waiting session with no further state changes.
#[test]
fn status_json_heartbeat_advances_updated_at_without_state_change() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &status_file, None);
    let (socket_path, handle) = start_daemon(&env, "basic_run");

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    // Initial write without any session transition; there are no further state changes below.
    conn.call_ok("notify.test", json!({}));
    let initial = wait_for_status(&status_file, Duration::from_secs(3), |status| {
        status.updated_at > 0
    });
    let initial_updated_at = initial.updated_at;
    let started_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_secs();
    assert!(initial_updated_at > 0 && initial.daemon.pid == std::process::id());

    let deadline = Instant::now() + Duration::from_secs(8);
    let heartbeat = loop {
        if let Some(status) = read_status(&status_file) {
            if status.updated_at > initial_updated_at {
                break status;
            }
        }
        assert!(
            Instant::now() < deadline,
            "status.json at {} stayed at updated_at={initial_updated_at} (now {started_secs})",
            status_file.display()
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(heartbeat.updated_at > initial_updated_at);
    assert_eq!(heartbeat.daemon, initial.daemon);
    assert_eq!(heartbeat.counts, initial.counts);
    assert_eq!(heartbeat.sessions, initial.sessions);
    assert_eq!(heartbeat.subs, initial.subs);

    let raw = fs::read_to_string(&status_file).expect("read status.json after heartbeat");
    let parsed: StatusFile =
        serde_json::from_str(&raw).expect("status.json still parses with the spec schema");
    assert_eq!(parsed.updated_at, heartbeat.updated_at);

    stop_daemon(conn, handle);
}
