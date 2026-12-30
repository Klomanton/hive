use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use hive_ui::app::{
    App, AppPage, Message, CONTEXT_PANEL_WIDTH, SESSION_HEADER_HEIGHT, SIDEBAR_WIDTH,
    STATUS_BAR_HEIGHT, TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT, WORKSPACE_CHROME,
};
use hive_ui::client::{ClientEvent, DaemonClient, EventSubscription};
use hive_ui::clipboard::ClipboardError;
use hive_ui::console;
use hive_ui::i18n;
use hive_ui::sessions::StatusBadge;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

fn start_daemon() -> (
    SandboxEnv,
    std::path::PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(console_binary_path().expect("fake-console binary")),
        pi_extra_args: Vec::new(),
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
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn pressed(key: Key, text: Option<&str>, modifiers: Modifiers) -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(Code::KeyA),
        location: Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        let text = character.to_string();
        let _ = app.update(pressed(
            Key::Character(text.clone().into()),
            Some(&text),
            Modifiers::empty(),
        ));
    }
    let _ = app.update(pressed(Key::Named(Named::Enter), None, Modifiers::empty()));
}

fn connect_and_create(app: &mut App, project_path: &std::path::Path) -> String {
    let _ = app.update(Message::BeginAddProject);
    let _ = app.update(Message::FolderPickerNavigate(project_path.to_path_buf()));
    let _ = app.update(Message::FolderPickerConfirm);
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
    app.session_tabs()
        .tabs()
        .last()
        .expect("created session tab")
        .id
        .clone()
}

fn shutdown_daemon(socket_path: &std::path::Path, handle: JoinHandle<Result<(), DaemonError>>) {
    let mut client = DaemonClient::connect(socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn wait_for_subscription_output(
    subscription: &EventSubscription,
    needle: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match subscription.recv_timeout(Duration::from_millis(200)) {
            Ok(ClientEvent::SessionEvent { event }) => {
                if event.event == hive_ipc::event_names::SESSION_OUTPUT {
                    if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                        if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                            if String::from_utf8_lossy(&bytes).contains(needle) {
                                return true;
                            }
                        }
                    }
                }
            }
            Ok(ClientEvent::ResyncRequired) => panic!("unexpected resync_required signal"),
            Ok(ClientEvent::Closed) => panic!("subscription closed before output arrived"),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(err) => panic!("subscription channel failed: {err}"),
        }
    }
    false
}

fn sgr_wheel_report(raw: &[u8]) -> Option<(u16, u16)> {
    for line in raw.split(|byte| *byte == b'\n') {
        let mut line = line;
        while let Some(stripped) = line.strip_suffix(b"\r") {
            line = stripped;
        }
        let Some(hex) = line.strip_prefix(b"raw:") else {
            continue;
        };
        let Ok(hex) = std::str::from_utf8(hex) else {
            continue;
        };
        if hex.is_empty() || hex.len() % 2 != 0 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            continue;
        }
        let mut decoded = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair).expect("ASCII hex pair");
            if let Ok(byte) = u8::from_str_radix(pair, 16) {
                decoded.push(byte);
            }
        }
        let Ok(text) = std::str::from_utf8(&decoded) else {
            continue;
        };
        let Some(rest) = text.strip_prefix("\x1b[<64;") else {
            continue;
        };
        let Some(rest) = rest.strip_suffix('M') else {
            continue;
        };
        let Some((x, y)) = rest.split_once(';') else {
            continue;
        };
        if let (Ok(x), Ok(y)) = (x.parse::<u16>(), y.parse::<u16>()) {
            return Some((x, y));
        }
    }
    None
}

#[test]
fn hidden_session_output_does_not_tick_and_is_replayed_on_switch() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_a = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_a).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "active console did not attach with the banner; status={:?}",
        app.status()
    );

    let mut client = DaemonClient::connect(&socket_path).expect("connect to daemon");
    let session_b = client
        .sessions_create(
            &project_path,
            Some("hidden session"),
            None,
            None,
            None,
            None,
        )
        .expect("create second session")
        .id
        .as_str()
        .to_owned();
    let b_tab_open = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_b)
            && app.session_tabs().active() == Some(session_a.as_str())
    });
    assert!(
        b_tab_open,
        "second session tab did not open while keeping first session active: {:?}, active={:?}",
        app.session_tabs().tabs(),
        app.session_tabs().active()
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snapshot = client
            .sessions_terminal(&session_b, None, None)
            .expect("second session snapshot");
        if snapshot.alive {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "second session did not become alive: {snapshot:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Let startup events settle, then clear any pending wake from them.
    std::thread::sleep(Duration::from_millis(150));
    let wake = app.tick_wake_handle();
    while wake.wait_timeout(Duration::from_millis(10)) {}

    let mut observer = DaemonClient::connect(&socket_path).expect("observer connect");
    let observer_seq = observer
        .state_snapshot()
        .expect("observer snapshot")
        .get("seq")
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    let observer_subscription = observer
        .subscribe(Some(observer_seq))
        .expect("observer subscribe");

    // Output of the inactive session B arrives from the daemon, but must not wake the UI.
    client
        .sessions_input(&session_b, b"echo:missed-hidden\r")
        .expect("input to inactive session");
    assert!(
        wait_for_subscription_output(
            &observer_subscription,
            "missed-hidden",
            Duration::from_secs(10)
        ),
        "inactive session output was not produced"
    );
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        !wake.wait_timeout(Duration::from_millis(300)),
        "output of the inactive session must not schedule a UI tick"
    );
    assert!(
        app.session_console(&session_b)
            .is_none_or(|console| !console.attached),
        "inactive console must stay detached"
    );
    assert!(
        app.session_console(&session_a)
            .is_some_and(|console| console.attached),
        "active console must stay attached"
    );

    // Switching to B detaches A and re-attaches B from the daemon replay snapshot, which
    // contains the output missed while B was hidden.
    let _ = app.update(Message::ActivateTab(session_b.clone()));
    assert_eq!(app.session_tabs().active(), Some(session_b.as_str()));
    assert!(
        app.session_console(&session_a)
            .is_some_and(|console| !console.attached),
        "previous active console must be detached after switching"
    );
    let replayed = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_b).is_some_and(|console| {
            console.attached && console.screen_text().contains("echo:missed-hidden")
        })
    });
    assert!(
        replayed,
        "console replay after switching must contain the missed output; screen={:?}, status={:?}",
        app.session_console(&session_b).map(|c| c.screen_text()),
        app.status()
    );

    // Switching back to A also replays its banner and detaches B.
    let _ = app.update(Message::ActivateTab(session_a.clone()));
    let reattached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_a).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        reattached,
        "switching back must re-attach the first console from replay"
    );
    assert!(
        app.session_console(&session_b)
            .is_some_and(|console| !console.attached),
        "second console must be detached after switching back"
    );

    drop(observer_subscription);
    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn app_creates_console_session_attaches_and_sends_keyboard_input() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );
    assert_eq!(app.session_tabs().active(), None);

    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "console did not attach with the banner; status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );
    assert!(app.status().is_none());
    let tab = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == session_id)
        .expect("session tab still open");
    assert_eq!(tab.badge, StatusBadge::Running);
    assert_eq!(tab.state, SessionState::Running);

    type_text(&mut app, "echo:from-ui");
    assert!(
        app.status().is_none(),
        "sessions.input failed: {:?}",
        app.status()
    );
    let echoed = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id)
            .is_some_and(|console| console.screen_text().contains("echo:from-ui"))
    });
    assert!(
        echoed,
        "terminal did not echo keyboard input; screen={:?}, status={:?}",
        app.session_console(&session_id).map(|c| c.screen_text()),
        app.status()
    );

    let _ = app.update(Message::RequestCloseTab(session_id.clone()));
    let _ = app.update(Message::ConfirmCloseTab);
    assert!(
        !app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "closing the tab must remove it"
    );
    assert!(
        app.status().is_none(),
        "sessions.close failed: {:?}",
        app.status()
    );
    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn app_tab_badge_follows_console_program_status() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "console did not attach with the banner; status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );
    let badge_and_state = |app: &App| {
        app.session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .map(|tab| (tab.badge, tab.state))
    };
    assert_eq!(
        badge_and_state(&app),
        Some((StatusBadge::Running, SessionState::Running))
    );

    // fake-console emits OSC 7501 without echoing `status:` lines.
    type_text(&mut app, "status:done");
    let waiting = pump_until(&mut app, Duration::from_secs(5), |app| {
        badge_and_state(app) == Some((StatusBadge::WaitingUser, SessionState::WaitingUser))
    });
    assert!(
        waiting,
        "tab did not switch to waiting_user: tab={:?}, status={:?}",
        badge_and_state(&app),
        app.status()
    );
    assert!(app.status().is_none());

    type_text(&mut app, "status:working");
    let running = pump_until(&mut app, Duration::from_secs(5), |app| {
        badge_and_state(app) == Some((StatusBadge::Running, SessionState::Running))
    });
    assert!(
        running,
        "tab did not return to running: tab={:?}, status={:?}",
        badge_and_state(&app),
        app.status()
    );
    assert!(app.status().is_none());

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn app_without_daemon_opens_locally_with_status_line() {
    let env = SandboxEnv::new();
    std::fs::write(
        env.config_dir().join("config.toml"),
        "[general]\nproject_roots = []\n",
    )
    .expect("write sandbox config");

    let mut app = App::new();
    let status = app.status().expect("daemon-unavailable status line");
    assert!(
        status.contains(i18n::daemon_unavailable()),
        "unexpected status line: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(
        !status.to_ascii_lowercase().contains("panic"),
        "status must not contain a stack trace: {status:?}"
    );

    let _ = app.update(Message::NewSession);
    assert_eq!(app.session_tabs().tabs().len(), 1);
    assert_eq!(app.session_tabs().tabs()[0].id, "session-1");
    assert!(app.active_console().is_none());
    let element = app.view();
    let tree = iced::advanced::widget::Tree::new(&element);
    assert!(1 + tree.children.len() > 0);
}

#[test]
fn window_resize_updates_console_parser_and_daemon_pty() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id)
            .is_some_and(|console| console.attached)
    });
    assert!(attached, "console did not attach");

    let size = iced::Size::new(1400.0, 900.0);
    let _ = app.update(Message::WindowResized(size));
    assert!(app.status().is_none(), "resize failed: {:?}", app.status());
    let expected = console::grid_size(
        1400.0 - SIDEBAR_WIDTH - CONTEXT_PANEL_WIDTH - WORKSPACE_CHROME,
        900.0
            - TOOLBAR_HEIGHT
            - SESSION_HEADER_HEIGHT
            - TAB_STRIP_HEIGHT
            - STATUS_BAR_HEIGHT
            - WORKSPACE_CHROME,
    );
    let console = app.session_console(&session_id).expect("console");
    assert_eq!((console.cols, console.rows), expected);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for snapshot");
    let snapshot = client
        .sessions_terminal(&session_id, None, None)
        .expect("terminal snapshot");
    assert_eq!((snapshot.cols, snapshot.rows), expected);

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn resize_after_natural_exit_does_not_send_for_dead_console_or_set_error() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "console did not attach: status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );
    type_text(&mut app, "exit");
    let exited = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && !console.alive && console.state == SessionState::Stopped
        })
    });
    assert!(
        exited,
        "session did not exit: status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );

    let size = iced::Size::new(1400.0, 900.0);
    let _ = app.update(Message::WindowResized(size));
    assert!(
        app.status().is_none(),
        "window resize after natural exit must not set status error: {:?}",
        app.status()
    );
    let expected = console::grid_size(
        1400.0 - SIDEBAR_WIDTH - CONTEXT_PANEL_WIDTH - WORKSPACE_CHROME,
        900.0
            - TOOLBAR_HEIGHT
            - SESSION_HEADER_HEIGHT
            - TAB_STRIP_HEIGHT
            - STATUS_BAR_HEIGHT
            - WORKSPACE_CHROME,
    );
    let console = app.session_console(&session_id).expect("console");
    assert_eq!((console.cols, console.rows), expected);

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

/// Failing request retains ClientError details and renders the status toggle headlessly.
#[test]
fn failing_request_keeps_error_details_and_renders_headlessly() {
    use iced::advanced::widget::Tree;

    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let _session_id = connect_and_create(&mut app, &project_path);
    shutdown_daemon(&socket_path, handle);

    let _ = app.update(Message::NewSession);
    let status = app.status().expect("failure status line");
    assert!(
        status.contains(i18n::request_failed()) || status.contains(i18n::daemon_unavailable()),
        "unexpected status: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    let details = app.error_details().expect("error details retained");
    assert!(!details.trim().is_empty(), "details must not be empty");
    assert!(
        !details.contains('\n'),
        "details must be one line: {details:?}"
    );
    assert!(!app.details_open());

    let _ = app.update(Message::ToggleDetails);
    assert!(app.details_open());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(1 + tree.children.len() > 0);
    }
    let _ = app.update(Message::ToggleDetails);
    assert!(!app.details_open());

    drop(app);
    drop(env);
}

#[test]
fn app_sends_long_keyboard_burst_in_order() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    type_text(&mut app, "burst-coalesce-123");
    assert!(
        app.status().is_none(),
        "keyboard burst must not block or report errors: {:?}",
        app.status()
    );
    let echoed = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id)
            .is_some_and(|console| console.screen_text().contains("echo:burst-coalesce-123"))
    });
    assert!(
        echoed,
        "terminal did not echo the whole burst in order; screen={:?}, status={:?}",
        app.session_console(&session_id).map(|c| c.screen_text()),
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn app_reports_pump_error_when_session_is_not_live() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");
    assert!(app.status().is_none());

    // Close the session directly in the daemon while the app has not processed the event yet,
    // so the pane still believes it is alive and forwards one key through the pump.
    let mut client = DaemonClient::connect(&socket_path).expect("connect for close");
    client
        .sessions_close(&session_id, true)
        .expect("close live session");
    type_text(&mut app, "x");

    let reported = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.status()
            .is_some_and(|status| status.starts_with(i18n::request_failed()))
            && app
                .error_details()
                .is_some_and(|details| details.contains("is not live"))
    });
    assert!(
        reported,
        "pump error was not reported on the status line; status={:?}, details={:?}",
        app.status(),
        app.error_details()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn console_scroll_messages_and_shift_keys_move_history_and_input_resets() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    // Generate enough output to fill the scrollback history.
    for index in 0..60 {
        type_text(&mut app, &format!("line-{index:02}"));
    }
    let filled = pump_until(&mut app, Duration::from_secs(10), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.screen_text().contains("echo:line-59") && console.screen().scrollback_len() > 0
        })
    });
    assert!(
        filled,
        "console did not accumulate history: screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );

    let offset = |app: &App| {
        app.session_console(&session_id)
            .map(|console| console.scrollback_offset())
            .unwrap_or(usize::MAX)
    };
    let history = app
        .session_console(&session_id)
        .expect("console")
        .screen()
        .scrollback_len();
    assert!(
        history >= 3,
        "expected at least 3 history lines, got {history}"
    );

    let _ = app.update(Message::ConsoleScroll(3));
    assert_eq!(offset(&app), 3);
    let _ = app.update(Message::ConsoleScroll(-1));
    assert_eq!(offset(&app), 2);
    let _ = app.update(Message::ConsoleScroll(-1000));
    assert_eq!(offset(&app), 0);
    let _ = app.update(Message::ConsoleScroll(i32::MAX));
    assert_eq!(offset(&app), history);
    let _ = app.update(Message::ConsoleScroll(i32::MIN));
    assert_eq!(offset(&app), 0);

    // Observe raw daemon output to make sure scroll shortcuts never reach the PTY.
    let mut observer = DaemonClient::connect(&socket_path).expect("observer client");
    let subscription = observer.subscribe(None).expect("observer subscribe");
    while subscription.try_recv().is_ok() {}

    let shift = Modifiers::SHIFT;
    let _ = app.update(pressed(Key::Named(Named::PageUp), None, shift));
    assert!(offset(&app) > 0);
    let _ = app.update(pressed(Key::Named(Named::PageDown), None, shift));
    assert_eq!(offset(&app), 0);
    let _ = app.update(pressed(Key::Named(Named::PageUp), None, shift));
    assert!(offset(&app) > 0);
    let _ = app.update(pressed(Key::Named(Named::Home), None, shift));
    assert_eq!(offset(&app), history);
    let _ = app.update(pressed(Key::Named(Named::End), None, shift));
    assert_eq!(offset(&app), 0);
    let _ = app.update(pressed(Key::Named(Named::PageUp), None, shift));
    assert!(offset(&app) > 0);

    // A plain key resets the scroll and reaches the PTY as part of the typed command.
    let _ = app.update(pressed(
        Key::Character("p".into()),
        Some("p"),
        Modifiers::empty(),
    ));
    assert_eq!(offset(&app), 0);
    for character in "robe".chars() {
        let text = character.to_string();
        let _ = app.update(pressed(
            Key::Character(text.clone().into()),
            Some(&text),
            Modifiers::empty(),
        ));
    }
    let _ = app.update(pressed(Key::Named(Named::Enter), None, Modifiers::empty()));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut raw = Vec::new();
    let mut echoed = false;
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        while let Ok(hive_ui::client::ClientEvent::SessionEvent { event }) = subscription.try_recv()
        {
            if event.event == hive_ipc::event_names::SESSION_OUTPUT
                && event
                    .data
                    .get("session_id")
                    .and_then(|value| value.as_str())
                    == Some(session_id.as_str())
            {
                if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                    if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                        raw.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if app
            .session_console(&session_id)
            .is_some_and(|console| console.screen_text().contains("echo:probe"))
            && raw
                .windows(b"echo:probe".len())
                .any(|window| window == b"echo:probe")
        {
            echoed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        echoed,
        "console did not echo the probe command; status={:?}, raw={:?}",
        app.status(),
        String::from_utf8_lossy(&raw)
    );
    for forbidden in [
        &b"\x1b[5~"[..],
        &b"\x1b[6~"[..],
        &b"\x1b[H"[..],
        &b"\x1b[F"[..],
    ] {
        assert!(
            !raw.windows(forbidden.len())
                .any(|window| window == forbidden),
            "scroll shortcut leaked into PTY input: raw={:?}",
            String::from_utf8_lossy(&raw)
        );
    }
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}
#[test]
fn console_mouse_wheel_reaches_pty_when_child_enables_mouse_reporting() {
    struct HeadlessClipboard;

    impl iced::advanced::Clipboard for HeadlessClipboard {
        fn read(&self, _kind: iced::advanced::clipboard::Kind) -> Option<String> {
            None
        }

        fn write(&mut self, _kind: iced::advanced::clipboard::Kind, _contents: String) {}
    }

    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    // Fill the scrollback history so a local-scroll regression would move the offset.
    for index in 0..60 {
        type_text(&mut app, &format!("line-{index:02}"));
    }
    let filled = pump_until(&mut app, Duration::from_secs(10), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.screen_text().contains("echo:line-59") && console.screen().scrollback_len() > 0
        })
    });
    assert!(
        filled,
        "console did not accumulate history: screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );

    type_text(&mut app, "mouse:on");
    let mouse_on = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            hive_ui::console::encode_mouse_wheel(console.screen(), 0, 0, true).is_some()
        })
    });
    assert!(
        mouse_on,
        "fake-console did not enable mouse reporting: screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );

    type_text(&mut app, "raw:on");

    let mut observer = DaemonClient::connect(&socket_path).expect("observer client");
    let subscription = observer.subscribe(None).expect("observer subscribe");
    while subscription.try_recv().is_ok() {}

    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut messages = Vec::new();
    {
        let mut interface =
            iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
                app.view(),
                iced::Size::new(1600.0, 900.0),
                iced_runtime::user_interface::Cache::new(),
                &mut renderer,
            );
        let event = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
        });
        let mut clipboard = HeadlessClipboard;
        interface.update(
            &[event],
            iced::mouse::Cursor::Available(iced::Point::new(900.0, 500.0)),
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
    }
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleMouseWheel { up: true, .. })),
        "wheel over the console with mouse tracking must publish a mouse report: {messages:?}"
    );
    for message in messages {
        let _ = app.update(message);
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut raw = Vec::new();
    let mut report: Option<(u16, u16)> = None;
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        while let Ok(ClientEvent::SessionEvent { event }) = subscription.try_recv() {
            if event.event == hive_ipc::event_names::SESSION_OUTPUT
                && event
                    .data
                    .get("session_id")
                    .and_then(|value| value.as_str())
                    == Some(session_id.as_str())
            {
                if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                    if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                        raw.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if let Some(found) = sgr_wheel_report(&raw) {
            report = Some(found);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (x, y) = report.unwrap_or_else(|| {
        panic!(
            "no SGR wheel-up report in raw output: raw={:?}",
            String::from_utf8_lossy(&raw)
        )
    });
    let console = app.session_console(&session_id).expect("console");
    assert!(
        (1..=console.cols).contains(&x),
        "report x={x} outside 1..={}",
        console.cols
    );
    assert!(
        (1..=console.rows).contains(&y),
        "report y={y} outside 1..={}",
        console.rows
    );
    assert_eq!(
        console.scrollback_offset(),
        0,
        "wheel report must not scroll local history"
    );
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

/// Drives the re-attach + wheel flow after the 512 KiB output ring evicted the setup sequences,
/// on the primary screen or (with `alternate_screen`) on the alternate screen pi's TUI uses.
fn run_console_mouse_wheel_survives_reattach(alternate_screen: bool) {
    struct HeadlessClipboard;

    impl iced::advanced::Clipboard for HeadlessClipboard {
        fn read(&self, _kind: iced::advanced::clipboard::Kind) -> Option<String> {
            None
        }

        fn write(&mut self, _kind: iced::advanced::clipboard::Kind, _contents: String) {}
    }

    const SPAM_LINES: usize = 12_000;
    let last_spam = format!("spam-{:04}", SPAM_LINES - 1);

    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    if alternate_screen {
        type_text(&mut app, "alt:on");
        let switched = pump_until(&mut app, Duration::from_secs(5), |app| {
            app.session_console(&session_id)
                .is_some_and(|console| console.screen().alternate_screen())
        });
        assert!(
            switched,
            "fake-console did not switch to the alternate screen: screen={:?}, status={:?}",
            app.session_console(&session_id)
                .map(|console| console.screen_text()),
            app.status()
        );
    }

    type_text(&mut app, "mouse:on");
    let mouse_on = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            hive_ui::console::encode_mouse_wheel(console.screen(), 0, 0, true).is_some()
        })
    });
    assert!(
        mouse_on,
        "fake-console did not enable mouse reporting: screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );

    // Push well over the 512 KiB daemon output ring through the PTY so the earlier mouse-mode
    // escape sequence is evicted from the raw replay tail.
    type_text(&mut app, &format!("spam:{SPAM_LINES}"));
    let filled = pump_until(&mut app, Duration::from_secs(30), |app| {
        app.session_console(&session_id)
            .is_some_and(|console| console.screen_text().contains(&last_spam))
    });
    assert!(
        filled,
        "console did not receive the spam tail {last_spam}: screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );

    // Open a second session tab so the active tab can be switched away and back.
    let mut client = DaemonClient::connect(&socket_path).expect("connect to daemon");
    let session_b = client
        .sessions_create(
            &project_path,
            Some("reattach helper session"),
            None,
            None,
            None,
            None,
        )
        .expect("create second session")
        .id
        .as_str()
        .to_owned();
    let b_tab_open = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_b)
            && app.session_tabs().active() == Some(session_id.as_str())
    });
    assert!(
        b_tab_open,
        "second session tab did not open while keeping first session active: {:?}, active={:?}",
        app.session_tabs().tabs(),
        app.session_tabs().active()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snapshot = client
            .sessions_terminal(&session_b, None, None)
            .expect("second session snapshot");
        if snapshot.alive {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "second session did not become alive: {snapshot:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Switch the active tab away and back, the same path a tab switch or window reopen takes:
    // the inactive console is detached and re-attached from the daemon `sessions.terminal`
    // replay snapshot.
    let _ = app.update(Message::ActivateTab(session_b.clone()));
    assert_eq!(app.session_tabs().active(), Some(session_b.as_str()));
    assert!(
        app.session_console(&session_id)
            .is_some_and(|console| !console.attached),
        "previous active console must be detached after switching away"
    );
    let _ = app.update(Message::ActivateTab(session_id.clone()));
    assert_eq!(app.session_tabs().active(), Some(session_id.as_str()));
    {
        let console = app
            .session_console(&session_id)
            .expect("reattached console");
        assert!(
            console.attached,
            "console must be attached after switching back"
        );
        assert_eq!(
            console.screen().alternate_screen(),
            alternate_screen,
            "reattached console snapshot changed screen mode: screen={:?}, status={:?}",
            console.screen_text(),
            app.status()
        );
        assert!(
            console.screen_text().contains(&last_spam),
            "reattached console did not replay the recent output: screen={:?}",
            console.screen_text()
        );
        assert!(
            hive_ui::console::encode_mouse_wheel(console.screen(), 0, 0, true).is_some(),
            "reattached console snapshot lost mouse reporting mode: screen={:?}, status={:?}",
            console.screen_text(),
            app.status()
        );
    }

    type_text(&mut app, "raw:on");

    let mut observer = DaemonClient::connect(&socket_path).expect("observer client");
    let subscription = observer.subscribe(None).expect("observer subscribe");
    while subscription.try_recv().is_ok() {}

    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut messages = Vec::new();
    {
        let mut interface =
            iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
                app.view(),
                iced::Size::new(1600.0, 900.0),
                iced_runtime::user_interface::Cache::new(),
                &mut renderer,
            );
        let event = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
        });
        let mut clipboard = HeadlessClipboard;
        interface.update(
            &[event],
            iced::mouse::Cursor::Available(iced::Point::new(900.0, 500.0)),
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
    }
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleMouseWheel { up: true, .. })),
        "wheel over the console with mouse tracking must publish a mouse report: {messages:?}"
    );
    for message in messages {
        let _ = app.update(message);
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut raw = Vec::new();
    let mut report: Option<(u16, u16)> = None;
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        while let Ok(ClientEvent::SessionEvent { event }) = subscription.try_recv() {
            if event.event == hive_ipc::event_names::SESSION_OUTPUT
                && event
                    .data
                    .get("session_id")
                    .and_then(|value| value.as_str())
                    == Some(session_id.as_str())
            {
                if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                    if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                        raw.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if let Some(found) = sgr_wheel_report(&raw) {
            report = Some(found);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let raw_text = String::from_utf8_lossy(&raw).into_owned();
    assert!(
        raw_text.contains("1b5b3c3634"),
        "no SGR wheel-up hex in raw output: raw={raw_text:?}"
    );
    let (x, y) =
        report.unwrap_or_else(|| panic!("no SGR wheel-up report in raw output: raw={raw_text:?}"));
    let console = app.session_console(&session_id).expect("console");
    assert!(
        (1..=console.cols).contains(&x),
        "report x={x} outside 1..={}",
        console.cols
    );
    assert!(
        (1..=console.rows).contains(&y),
        "report y={y} outside 1..={}",
        console.rows
    );
    assert_eq!(
        console.scrollback_offset(),
        0,
        "wheel report must not scroll local history"
    );
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn console_mouse_wheel_survives_reattach_after_ring_eviction() {
    run_console_mouse_wheel_survives_reattach(false);
}

#[test]
fn console_mouse_wheel_survives_reattach_on_alternate_screen() {
    run_console_mouse_wheel_survives_reattach(true);
}

#[test]
fn clipboard_paste_text_reaches_console_and_ctrl_v_does_not_send_0x16() {
    use std::os::unix::fs::PermissionsExt;

    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();
    let clipboard_dir = tempfile::tempdir().expect("clipboard tempdir");
    let script = clipboard_dir.path().join("wl-paste");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$1\" in\n  --list-types) printf 'text/plain;charset=utf-8\\n' ;;\n  --no-newline) printf 'echo:from-paste\\n' ;;\n  *) exit 9 ;;\nesac\n",
    )
    .expect("write fake wl-paste");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake wl-paste");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config).with_clipboard(
        hive_ui::clipboard::Clipboard::new(&script, clipboard_dir.path().to_path_buf()),
    );
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "console did not attach with the banner; status={:?}",
        app.status()
    );

    let mut observer = DaemonClient::connect(&socket_path).expect("observer client");
    let subscription = observer.subscribe(None).expect("observer subscribe");
    while subscription.try_recv().is_ok() {}

    let _ = app.update(pressed(
        Key::Character("v".into()),
        Some("v"),
        Modifiers::CTRL,
    ));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut raw = Vec::new();
    let mut echoed = false;
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        while let Ok(hive_ui::client::ClientEvent::SessionEvent { event }) = subscription.try_recv()
        {
            if event.event == hive_ipc::event_names::SESSION_OUTPUT
                && event
                    .data
                    .get("session_id")
                    .and_then(|value| value.as_str())
                    == Some(session_id.as_str())
            {
                if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                    if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                        raw.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if app
            .session_console(&session_id)
            .is_some_and(|console| console.screen_text().contains("echo:from-paste"))
        {
            echoed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        echoed,
        "pasted text did not reach fake-console; screen={:?}, status={:?}",
        app.session_console(&session_id)
            .map(|console| console.screen_text()),
        app.status()
    );
    assert!(
        app.status().is_none(),
        "unexpected status after paste: {:?}",
        app.status()
    );
    assert!(
        !raw.contains(&0x16),
        "Ctrl+V leaked 0x16 into the PTY: raw={:?}",
        String::from_utf8_lossy(&raw)
    );
    assert!(
        !raw.windows(2).any(|window| window == b"^V"),
        "Ctrl+V leaked an echoed ^V into the PTY: raw={:?}",
        String::from_utf8_lossy(&raw)
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}
#[test]
fn console_selection_drag_reads_cells_and_clipboard_error_sets_status() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    let _ = app.update(Message::ConsoleSelectionStart { row: 0, col: 0 });
    let _ = app.update(Message::ConsoleSelectionUpdate { row: 0, col: 11 });
    let selected = app
        .session_console(&session_id)
        .and_then(|console| console.selection_text());
    assert_eq!(
        selected.as_deref(),
        Some("FAKE-CONSOLE"),
        "drag over the banner cells must select their text"
    );
    let _ = app.update(Message::ConsoleSelectionEnd);
    // Copying keeps the highlight: the selection is still readable afterwards.
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection_text())
            .as_deref(),
        Some("FAKE-CONSOLE")
    );

    // Clipboard write errors update the status line through i18n, without contents.
    let _ = app.update(Message::ConsoleCopied(Err(ClipboardError::Unavailable)));
    assert_eq!(app.status(), Some(i18n::clipboard_write_unavailable()));
    assert!(app.error_details().is_none());
    let _ = app.update(Message::ConsoleCopied(Err(ClipboardError::Timeout)));
    assert_eq!(app.status(), Some(i18n::clipboard_write_timeout()));
    let _ = app.update(Message::ConsoleCopied(Err(ClipboardError::Failed)));
    assert_eq!(app.status(), Some(i18n::clipboard_write_failed()));
    assert!(app.error_details().is_none());

    // A single-cell click must not leave a permanent highlight after release.
    let _ = app.update(Message::ConsoleSelectionStart { row: 0, col: 2 });
    let _ = app.update(Message::ConsoleSelectionEnd);
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection()),
        None,
        "zero-length selection must be cleared on ConsoleSelectionEnd"
    );

    // Local scrollback scrolling drops the selection (the screen cells change).
    let _ = app.update(Message::ConsoleScroll(1));
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection()),
        None
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn console_mouse_messages_are_ignored_and_selection_cleared_while_overlay_open() {
    let (env, socket_path, handle) = start_daemon();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let session_id = connect_and_create(&mut app, &project_path);
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(attached, "console did not attach");

    // Enable mouse reporting and raw echo so a leaked wheel report would come back visible.
    type_text(&mut app, "mouse:on");
    let mouse_on = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            hive_ui::console::encode_mouse_wheel(console.screen(), 0, 0, true).is_some()
        })
    });
    assert!(mouse_on, "fake-console did not enable mouse reporting");
    type_text(&mut app, "raw:on");
    std::thread::sleep(Duration::from_millis(100));

    // A selection made before the overlay opens is cleared when the palette appears.
    let _ = app.update(Message::ConsoleSelectionStart { row: 0, col: 0 });
    let _ = app.update(Message::ConsoleSelectionUpdate { row: 0, col: 11 });
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection_text())
            .as_deref(),
        Some("FAKE-CONSOLE")
    );
    let _ = app.update(Message::OpenCommandPalette);
    assert!(app.command_palette_open());
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection()),
        None,
        "opening an overlay must clear the console selection"
    );

    // Mouse selection messages are dropped while the overlay is open.
    let _ = app.update(Message::ConsoleSelectionStart { row: 0, col: 0 });
    let _ = app.update(Message::ConsoleSelectionUpdate { row: 0, col: 11 });
    let _ = app.update(Message::ConsoleSelectionEnd);
    assert_eq!(
        app.session_console(&session_id)
            .and_then(|console| console.selection()),
        None,
        "selection messages must be ignored while an overlay is open"
    );

    let mut observer = DaemonClient::connect(&socket_path).expect("observer client");
    let subscription = observer.subscribe(None).expect("observer subscribe");
    while subscription.try_recv().is_ok() {}

    let _ = app.update(Message::ConsoleMouseWheel {
        col: 0,
        row: 0,
        up: true,
    });
    let deadline = Instant::now() + Duration::from_millis(400);
    let mut raw = Vec::new();
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        while let Ok(ClientEvent::SessionEvent { event }) = subscription.try_recv() {
            if event.event == hive_ipc::event_names::SESSION_OUTPUT
                && event
                    .data
                    .get("session_id")
                    .and_then(|value| value.as_str())
                    == Some(session_id.as_str())
            {
                if let Some(data) = event.data.get("data").and_then(|value| value.as_str()) {
                    if let Ok(bytes) = hive_ipc::decode_bytes(data) {
                        raw.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if String::from_utf8_lossy(&raw).contains("raw:1b5b3c") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = String::from_utf8_lossy(&raw);
    assert!(
        !output.contains("raw:1b5b3c"),
        "wheel over an open overlay must not reach the PTY: {output:?}"
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn generated_title_updates_open_tab_header_and_history() {
    let (env, socket_path, handle) = start_daemon();
    let project_path = env.root().join("project");
    std::fs::create_dir_all(&project_path).expect("create project dir");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);

    let session_id = connect_and_create(&mut app, &project_path);
    let tab_title = |app: &App| {
        app.session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .map(|tab| tab.title.clone())
    };
    let history_title = |app: &App| {
        app.history()
            .entries()
            .iter()
            .find(|entry| entry.id.as_str() == session_id)
            .and_then(|entry| entry.title.clone())
    };

    let placeholder = format!("{} 1", i18n::session_default_title());
    assert_eq!(tab_title(&app).as_deref(), Some(placeholder.as_str()));

    // Open History before the pi session file appears so the test covers an already open view.
    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    assert!(
        app.status().is_none(),
        "sessions.list failed: {:?}",
        app.status()
    );
    assert_eq!(history_title(&app).as_deref(), Some(placeholder.as_str()));

    let sessions_dir = env.root().join(".pi/agent/sessions/--title-test--");
    std::fs::create_dir_all(&sessions_dir).expect("create pi session dir");
    let session_file = sessions_dir.join(format!("2026-12-29T00-00-00-000Z_{session_id}.jsonl"));
    let jsonl = concat!(
        r#"{"type":"session","version":3,"id":"x","timestamp":"2026-12-29T00:00:00.000Z","cwd":"/tmp/p"}"#,
        "\n",
        r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-12-29T00:00:01.000Z","message":{"role":"user","content":"Please fix the login bug","timestamp":1}}"#,
        "\n",
    );
    std::fs::write(&session_file, jsonl).expect("write pi session file");

    let updated = pump_until(&mut app, Duration::from_secs(8), |app| {
        tab_title(app).as_deref() == Some("Fake generated title")
    });
    assert!(
        updated,
        "tab title did not update: {:?}, status={:?}",
        tab_title(&app),
        app.status()
    );
    assert_eq!(app.active_pane_title(), Some("Fake generated title"));

    let history_updated = pump_until(&mut app, Duration::from_secs(2), |app| {
        history_title(app).as_deref() == Some("Fake generated title")
    });
    assert!(
        history_updated,
        "open history entry did not update: {:?}",
        history_title(&app)
    );
    assert_eq!(app.page(), AppPage::History);

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}
