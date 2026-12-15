//! Extension UI prompt dialog rendering and app integration tests (T12, spec §5.4, §12).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_daemon::DaemonError;
use hive_ipc::{
    decode_line, encode_line, event_names, ErrorCode, Event as IpcEvent, IpcError, Request,
    Response, PROTOCOL_VERSION,
};
use hive_pi::ExtensionUiRequest;
use hive_testkit::{binary_path, scenario_path, SandboxEnv};
use hive_ui::app::{App, Message};
use hive_ui::client::DaemonClient;
use hive_ui::i18n;
use hive_ui::prompt_dialog::{DialogState, PromptDialog, PromptDialogKind};
use hive_ui::views::prompt_dialog as dialog_view;
use iced::advanced::widget::Tree;
use serde_json::{json, Value};

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn request_from_value(value: Value) -> ExtensionUiRequest {
    serde_json::from_value(value).expect("valid extension_ui_request")
}

fn dialog_nodes(dialog: &PromptDialog) -> usize {
    let element = dialog_view::view(dialog, 1, 2);
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn start_daemon(scenario: &str) -> (SandboxEnv, PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let env = SandboxEnv::new();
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

    let handle = thread::spawn(move || hive_daemon::run(options));

    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket_path.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        socket_path.exists(),
        "hived did not create {}",
        socket_path.display()
    );
    (env, socket_path, handle)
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
        thread::sleep(Duration::from_millis(20));
    }
}

fn shutdown_daemon(socket_path: &Path, handle: JoinHandle<Result<(), DaemonError>>) {
    let mut client = DaemonClient::connect(socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn create_session_with_prompt(app: &mut App, project: &Path, prompt: &str) -> String {
    let _ = app.update(Message::ProjectInputChanged(
        project.to_string_lossy().into_owned(),
    ));
    let _ = app.update(Message::SubmitProject);
    assert!(
        app.status().is_none(),
        "projects.add failed: {:?}",
        app.status()
    );

    let _ = app.update(Message::NewSession);
    let created = pump_until(app, Duration::from_secs(3), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id != "session-1" && tab.id.contains('-'))
    });
    assert!(
        created,
        "daemon session tab did not appear: {:?}",
        app.session_tabs().tabs()
    );
    let session_id = app
        .session_tabs()
        .tabs()
        .last()
        .expect("created session tab")
        .id
        .clone();
    let _ = app.update(Message::ComposerChanged(prompt.to_owned()));
    let _ = app.update(Message::SendPrompt);
    assert!(
        app.status().is_none(),
        "sessions.prompt failed: {:?}",
        app.status()
    );
    session_id
}

/// T12 / spec §5.4, §12: every prompt dialog kind renders headlessly, and the expired state is
/// visually distinct from an open confirm dialog.
#[test]
fn prompt_dialog_view_renders_all_kinds_and_expired_state() {
    let confirm = PromptDialog::from_request(&request_from_value(json!({
        "type": "extension_ui_request",
        "id": "ui-confirm",
        "method": "confirm",
        "title": "Clear session?",
        "message": "All messages will be lost."
    })));
    let confirm_nodes = dialog_nodes(&confirm);
    assert!(confirm_nodes > 0);

    let mut select = PromptDialog::from_request(&request_from_value(json!({
        "type": "extension_ui_request",
        "id": "ui-select",
        "method": "select",
        "title": "Pick an option",
        "options": ["Alpha", "Beta"]
    })));
    if let PromptDialogKind::Select { selected, .. } = &mut select.kind {
        *selected = Some(1);
    }
    assert!(dialog_nodes(&select) > 0);

    let input = PromptDialog::from_request(&request_from_value(json!({
        "type": "extension_ui_request",
        "id": "ui-input",
        "method": "input",
        "title": "Your name"
    })));
    assert!(dialog_nodes(&input) > 0);

    let editor = PromptDialog::from_request(&request_from_value(json!({
        "type": "extension_ui_request",
        "id": "ui-editor",
        "method": "editor",
        "title": "Notes",
        "value": "draft"
    })));
    assert!(dialog_nodes(&editor) > 0);

    let mut expired = confirm.clone();
    expired.mark_expired();
    assert_eq!(expired.state, DialogState::Expired);
    let expired_nodes = dialog_nodes(&expired);
    assert!(expired_nodes > 0);
    assert_ne!(
        expired_nodes, confirm_nodes,
        "expired and open confirm dialogs must render differently"
    );
}

/// T12 / UC-4: the app shows a confirm dialog from `session.ui_request`, submits the answer and
/// the run leaves `waiting_user` and finishes `done` with the assistant message in the chat.
#[test]
fn app_confirm_dialog_submits_answer_and_run_finishes_done() {
    let (env, socket_path, handle) = start_daemon("ask_user");
    let project_dir = tempfile::tempdir().expect("project tempdir");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let session_id = create_session_with_prompt(&mut app, project_dir.path(), "Go");

    let appeared = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.pending_dialog()
            .is_some_and(|dialog| dialog.id == "ui-1" && dialog.method == "confirm")
    });
    assert!(
        appeared,
        "confirm dialog did not appear: {:?}",
        app.pending_dialog()
    );
    assert!(
        app.session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state == SessionState::WaitingUser),
        "session must be waiting_user while the dialog is open: {:?}",
        app.session_tabs().tabs()
    );

    let _ = app.update(Message::DialogToggleConfirm);
    match &app.pending_dialog().expect("dialog still pending").kind {
        PromptDialogKind::Confirm { confirmed } => assert!(*confirmed),
        other => panic!("expected Confirm dialog, got {other:?}"),
    }
    let _ = app.update(Message::DialogSubmit);
    assert!(
        app.pending_dialog().is_none(),
        "dialog must be removed after a successful answer"
    );

    let settled = pump_until(&mut app, Duration::from_secs(10), |app| {
        let done = app
            .session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state == SessionState::Done);
        let has_message = app.session_chat(&session_id).is_some_and(|chat| {
            chat.messages()
                .iter()
                .any(|message| message.role == "assistant" && message.text == "Cancelled")
        });
        done && has_message
    });
    assert!(
        settled,
        "session did not leave waiting_user and finish done; status={:?}, tabs={:?}, chat={:?}",
        app.status(),
        app.session_tabs().tabs(),
        app.session_chat(&session_id)
            .map(|chat| chat.messages().to_vec())
    );
    assert!(
        app.status().is_none(),
        "unexpected status after successful answer: {:?}",
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

/// T12 / spec §5.4: cancelling a dialog sends a cancelled response, removes it and lets the run
/// continue to `done`.
#[test]
fn app_cancel_dialog_answers_cancelled_and_removes_dialog() {
    let (env, socket_path, handle) = start_daemon("ask_user");
    let project_dir = tempfile::tempdir().expect("project tempdir");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let session_id = create_session_with_prompt(&mut app, project_dir.path(), "Go");
    let appeared = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.pending_dialog()
            .is_some_and(|dialog| dialog.id == "ui-1")
    });
    assert!(
        appeared,
        "confirm dialog did not appear: {:?}",
        app.pending_dialog()
    );

    let _ = app.update(Message::DialogCancel);
    assert!(
        app.pending_dialog().is_none(),
        "dialog must be removed after cancelling"
    );

    let settled = pump_until(&mut app, Duration::from_secs(10), |app| {
        let done = app
            .session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state == SessionState::Done);
        let has_message = app.session_chat(&session_id).is_some_and(|chat| {
            chat.messages()
                .iter()
                .any(|message| message.role == "assistant" && message.text == "Cancelled")
        });
        done && has_message
    });
    assert!(
        settled,
        "run did not continue to done after cancel; status={:?}, tabs={:?}",
        app.status(),
        app.session_tabs().tabs()
    );
    assert!(
        app.status().is_none(),
        "unexpected status after cancel: {:?}",
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

/// T12 / spec §5.4: a dialog whose local deadline elapsed becomes expired on Tick, cannot be
/// submitted, and is dismissed by cancel.
#[test]
fn app_dialog_expires_after_local_timeout_and_dismisses_on_cancel() {
    let stub = StubDaemon::start(300);
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(stub.socket.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let appeared = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.pending_dialog()
            .is_some_and(|dialog| dialog.id == "ui-stub")
    });
    assert!(
        appeared,
        "stub dialog did not appear: {:?}",
        app.pending_dialog()
    );
    assert_eq!(
        app.pending_dialog().expect("dialog").state,
        DialogState::Open
    );

    thread::sleep(Duration::from_millis(350));
    let _ = app.update(Message::Tick);
    assert_eq!(
        app.pending_dialog().expect("dialog kept").state,
        DialogState::Expired
    );

    let _ = app.update(Message::DialogSubmit);
    assert_eq!(
        app.pending_dialog().expect("expired dialog kept").state,
        DialogState::Expired
    );
    let _ = app.update(Message::DialogCancel);
    assert!(
        app.pending_dialog().is_none(),
        "expired dialog must be dismissed by cancel"
    );
    drop(app);
}

/// T12 / spec §5.4: an unknown/already-expired request error from the daemon marks the dialog
/// expired and shows a readable one-line status without panicking.
#[test]
fn unknown_or_expired_answer_marks_dialog_expired_and_shows_status() {
    let stub = StubDaemon::start(5000);
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(stub.socket.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let appeared = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.pending_dialog()
            .is_some_and(|dialog| dialog.id == "ui-stub")
    });
    assert!(
        appeared,
        "stub dialog did not appear: {:?}",
        app.pending_dialog()
    );
    assert_eq!(
        app.pending_dialog().expect("dialog").state,
        DialogState::Open
    );

    let _ = app.update(Message::DialogSubmit);
    let dialog = app
        .pending_dialog()
        .expect("dialog kept after rejected answer");
    assert_eq!(dialog.state, DialogState::Expired);

    let status = app.status().expect("readable status after rejected answer");
    assert!(!status.trim().is_empty());
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(
        status.contains(i18n::DIALOG_EXPIRED_STATUS),
        "unexpected status line: {status:?}"
    );

    let _ = app.update(Message::DialogCancel);
    assert!(
        app.pending_dialog().is_none(),
        "expired dialog must be dismissible"
    );
    drop(app);
}

/// Minimal daemon stub: handshakes, emits one `session.ui_request`, rejects every
/// `sessions.ui_response` as an unknown/expired request.
struct StubDaemon {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl StubDaemon {
    fn start(timeout_ms: u64) -> Self {
        let dir = tempfile::tempdir().expect("stub daemon tempdir");
        let socket = dir.path().join("stub.sock");
        let listener = UnixListener::bind(&socket).expect("bind stub socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking stub listener");
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let accept = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        thread::spawn(move || handle_stub_connection(stream, timeout_ms));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            socket,
            stop,
            accept: Some(accept),
            _dir: dir,
        }
    }
}

impl Drop for StubDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

fn handle_stub_connection(mut stream: UnixStream, timeout_ms: u64) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return,
            Ok(_) => {}
            Err(_) => return,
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
                write_stub_line(&mut stream, &response);
            }
            "state.snapshot" => {
                let response = Response::ok(request.id, json!({ "seq": 0, "sessions": [] }));
                write_stub_line(&mut stream, &response);
            }
            "events.subscribe" => {
                let response = Response::ok(request.id, json!({}));
                write_stub_line(&mut stream, &response);
                let event = IpcEvent::with_seq(
                    event_names::SESSION_UI_REQUEST,
                    json!({
                        "session_id": "stub-session",
                        "request": {
                            "type": "extension_ui_request",
                            "id": "ui-stub",
                            "method": "confirm",
                            "title": "Stub confirm",
                            "message": "Answer over the stub socket?",
                            "timeout": timeout_ms,
                        }
                    }),
                    1,
                );
                write_stub_line(&mut stream, &event);
            }
            "sessions.ui_response" => {
                let response = Response::error(
                    request.id,
                    IpcError::new(
                        ErrorCode::Conflict,
                        "unknown or expired extension ui request `ui-stub`",
                    ),
                );
                write_stub_line(&mut stream, &response);
            }
            _ => {
                let response = Response::ok(request.id, json!({}));
                write_stub_line(&mut stream, &response);
            }
        }
    }
}

fn write_stub_line<T: serde::Serialize>(stream: &mut UnixStream, value: &T) {
    let Ok(line) = encode_line(value) else {
        return;
    };
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.flush();
}
