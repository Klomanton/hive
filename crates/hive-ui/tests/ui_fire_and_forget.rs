//! Fire-and-forget extension UI requests: `notify`, `setStatus`, `setTitle` and
//! `set_editor_text` are displayed without sending `sessions.ui_response` (spec §5.4).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_ipc::{
    decode_line, encode_line, event_names, Event as IpcEvent, Request, Response, PROTOCOL_VERSION,
};
use hive_ui::app::{App, Message};
use iced::advanced::widget::Tree;
use serde_json::{json, Value};
use tempfile::TempDir;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn session_summary(id: &str, title: &str) -> Value {
    json!({
        "id": id,
        "project_path": "/tmp/project",
        "title": title,
        "preset": null,
        "model": "fake/model",
        "thinking": "high",
        "state": "done",
        "pi_session_id": id,
        "pi_session_file": format!("/tmp/pi-sessions/{id}.jsonl"),
        "created_at": 1765000000,
        "updated_at": 1765000100,
        "ended_at": null,
        "last_error": null
    })
}

fn ui_request_event(seq: u64, session_id: &str, request: Value) -> IpcEvent {
    IpcEvent::with_seq(
        event_names::SESSION_UI_REQUEST,
        json!({
            "session_id": session_id,
            "request": request,
        }),
        seq,
    )
}

/// Minimal daemon stub: handshakes, returns two snapshot sessions and publishes the queued
/// events right after `events.subscribe`. Any `sessions.ui_response` is recorded as a failure.
struct StubDaemon {
    _dir: TempDir,
    socket: PathBuf,
    ui_responses: Arc<Mutex<Vec<Value>>>,
    subscription: Arc<Mutex<Option<UnixStream>>>,
    streams: Arc<Mutex<Vec<UnixStream>>>,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl StubDaemon {
    fn start(events: Vec<IpcEvent>) -> Self {
        let dir = tempfile::tempdir().expect("stub daemon tempdir");
        let socket = dir.path().join("stub.sock");
        let listener = UnixListener::bind(&socket).expect("bind stub socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking stub listener");
        let ui_responses = Arc::new(Mutex::new(Vec::new()));
        let subscription = Arc::new(Mutex::new(None));
        let streams = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_responses = Arc::clone(&ui_responses);
        let accept_subscription = Arc::clone(&subscription);
        let accept_streams = Arc::clone(&streams);
        let accept_stop = Arc::clone(&stop);
        let accept = thread::spawn(move || {
            while !accept_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Ok(clone) = stream.try_clone() {
                            lock(&accept_streams).push(clone);
                        }
                        let responses = Arc::clone(&accept_responses);
                        let subscription = Arc::clone(&accept_subscription);
                        let events = events.clone();
                        thread::spawn(move || {
                            handle_connection(stream, responses, subscription, events)
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            _dir: dir,
            socket,
            ui_responses,
            subscription,
            streams,
            stop,
            accept: Some(accept),
        }
    }

    fn ui_responses(&self) -> Vec<Value> {
        lock(&self.ui_responses).clone()
    }

    fn send_event(&self, event: &IpcEvent) {
        if let Some(stream) = lock(&self.subscription).as_mut() {
            write_line(stream, event);
        }
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let streams: Vec<UnixStream> = std::mem::take(&mut *lock(&self.streams));
        for stream in streams {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for StubDaemon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn handle_connection(
    mut stream: UnixStream,
    ui_responses: Arc<Mutex<Vec<Value>>>,
    subscription: Arc<Mutex<Option<UnixStream>>>,
    events: Vec<IpcEvent>,
) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = decode_line::<Request>(&line) else {
            return;
        };
        match request.method.as_str() {
            "hello" => {
                let response = Response::ok(
                    request.id,
                    json!({
                        "protocol": PROTOCOL_VERSION,
                        "daemon_version": "stub",
                    }),
                );
                write_line(&mut stream, &response);
            }
            "state.snapshot" => {
                let response = Response::ok(
                    request.id,
                    json!({
                        "seq": 0,
                        "sessions": [
                            session_summary("s-1", "First session"),
                            session_summary("s-2", "Second session")
                        ]
                    }),
                );
                write_line(&mut stream, &response);
            }
            "events.subscribe" => {
                if let Ok(writer) = stream.try_clone() {
                    *lock(&subscription) = Some(writer);
                }
                let response = Response::ok(request.id, json!({}));
                write_line(&mut stream, &response);
                for event in &events {
                    write_line(&mut stream, event);
                }
            }
            "sessions.ui_response" => {
                lock(&ui_responses).push(request.params.clone());
                let response = Response::ok(request.id, json!({}));
                write_line(&mut stream, &response);
            }
            _ => {
                let response = Response::ok(request.id, json!({}));
                write_line(&mut stream, &response);
            }
        }
    }
}

fn write_line<T: serde::Serialize>(stream: &mut UnixStream, value: &T) {
    let Ok(line) = encode_line(value) else {
        return;
    };
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.flush();
}

fn config_without_projects() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
}

fn pump_until(app: &mut App, timeout: Duration, mut done: impl FnMut(&App) -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = app.update(Message::Tick);
        if done(app) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn push_request(events: &mut Vec<IpcEvent>, session_id: &str, request: Value) {
    let seq = events.len() as u64 + 1;
    events.push(ui_request_event(seq, session_id, request));
}

/// All four fire-and-forget methods are displayed; no `sessions.ui_response` is sent.
#[test]
fn fire_and_forget_requests_update_ui_without_response() {
    let mut events = Vec::new();
    push_request(
        &mut events,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-notify",
            "method": "notify",
            "message": "Build finished"
        }),
    );
    push_request(
        &mut events,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-status-1",
            "method": "setStatus",
            "statusKey": "ext",
            "status": "scanning"
        }),
    );
    push_request(
        &mut events,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-title",
            "method": "setTitle",
            "title": "Renamed session"
        }),
    );
    push_request(
        &mut events,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-editor",
            "method": "set_editor_text",
            "text": "prefilled prompt"
        }),
    );
    let daemon = StubDaemon::start(events);
    let mut app = App::with_socket(daemon.socket.clone(), config_without_projects());
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let applied = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.status() == Some("Build finished")
            && app.session_extension_status("s-1") == Some("scanning")
            && app
                .session_tabs()
                .tabs()
                .iter()
                .find(|tab| tab.id == "s-1")
                .is_some_and(|tab| tab.title == "Renamed session")
            && app.active_input() == Some("prefilled prompt")
    });
    assert!(
        applied,
        "fire-and-forget requests were not applied; status={:?}, tabs={:?}, input={:?}",
        app.status(),
        app.session_tabs().tabs(),
        app.active_input()
    );
    assert_eq!(app.active_pane_title(), Some("Renamed session"));
    assert_eq!(app.session_extension_status("s-1"), Some("scanning"));
    assert_eq!(app.active_input(), Some("prefilled prompt"));
    assert_eq!(app.pending_dialog(), None);
    assert!(
        daemon.ui_responses().is_empty(),
        "fire-and-forget requests must not send sessions.ui_response: {:?}",
        daemon.ui_responses()
    );
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }
    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}

/// `setStatus` with an empty status clears the marker, and `set_editor_text` for an inactive
/// session does not clobber the active composer.
#[test]
fn set_status_clears_and_editor_text_only_touches_active_session() {
    let daemon = StubDaemon::start(Vec::new());
    let mut app = App::with_socket(daemon.socket.clone(), config_without_projects());
    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.session_tabs().tabs().iter().any(|tab| tab.id == "s-2")
    });
    assert!(loaded, "snapshot sessions did not load");
    assert_eq!(app.session_tabs().active(), Some("s-1"));

    daemon.send_event(&ui_request_event(
        1,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-status-set",
            "method": "setStatus",
            "statusText": "working"
        }),
    ));
    let set = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.session_extension_status("s-1") == Some("working")
    });
    assert!(set, "setStatus was not applied");

    daemon.send_event(&ui_request_event(
        2,
        "s-1",
        json!({
            "type": "extension_ui_request",
            "id": "ui-status-clear",
            "method": "setStatus",
            "status": ""
        }),
    ));
    let cleared = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.session_extension_status("s-1").is_none()
    });
    assert!(cleared, "empty setStatus did not clear the marker");

    daemon.send_event(&ui_request_event(
        3,
        "s-2",
        json!({
            "type": "extension_ui_request",
            "id": "ui-editor-inactive",
            "method": "set_editor_text",
            "text": "should not appear"
        }),
    ));
    let _ = pump_until(&mut app, Duration::from_millis(150), |_| false);
    assert_eq!(app.active_input(), Some(""));
    assert!(daemon.ui_responses().is_empty());
    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}
