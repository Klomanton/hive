use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use hive_ui::app::{
    App, Message, CONTEXT_PANEL_WIDTH, SESSION_HEADER_HEIGHT, SIDEBAR_WIDTH, STATUS_BAR_HEIGHT,
    TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT, WORKSPACE_CHROME,
};
use hive_ui::client::DaemonClient;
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
