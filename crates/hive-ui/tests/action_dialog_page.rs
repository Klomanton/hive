//! Action confirmation dialog rendering and app flow tests (T74).

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_daemon::DaemonError;
use hive_mod_api::{ActionSpec, FieldKind, FieldSpec, SideEffect};
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::action_dialog::{ActionDialog, ActionDialogState};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use hive_ui::modules::ModuleTabState;
use hive_ui::views::action_dialog as dialog_view;
use iced::advanced::widget::Tree;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};
use serde_json::json;

fn escape() -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: Physical::Code(Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn dialog_nodes(dialog: &ActionDialog) -> usize {
    let element = dialog_view::view(dialog);
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn custom_spec() -> ActionSpec {
    ActionSpec {
        id: "log_time".to_owned(),
        label: "Log time".to_owned(),
        side_effect: SideEffect::Write,
        requires_confirmation: true,
        fields: vec![
            FieldSpec {
                id: "text".to_owned(),
                label: "Comment".to_owned(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                id: "duration".to_owned(),
                label: "Duration".to_owned(),
                kind: FieldKind::Duration,
                required: false,
            },
            FieldSpec {
                id: "choice".to_owned(),
                label: "Choice".to_owned(),
                kind: FieldKind::Select {
                    options: vec!["a".to_owned(), "b".to_owned()],
                },
                required: false,
            },
        ],
        idempotent_per: None,
        rate_limit_per_min: Some(5),
    }
}

/// Spec §9.1–9.2 / §12: the action dialog renders text, duration and select fields plus all
/// dialog states headlessly.
#[test]
fn action_dialog_view_renders_fields_preview_and_states() {
    let mut dialog = ActionDialog::from_spec(custom_spec());
    assert!(dialog.requires_confirmation());
    assert!(dialog_nodes(&dialog) > 0);

    dialog.set_text("text", "worked on it").expect("text field");
    dialog
        .set_text("duration", "1h30m")
        .expect("duration field");
    dialog.select("choice", 1).expect("select field");
    assert!(dialog_nodes(&dialog) > 0);
    assert_eq!(
        dialog.payload_preview().expect("payload"),
        json!({"text": "worked on it", "duration": 90, "choice": "b"})
    );

    let payload = dialog.request_dry_run().expect("dry-run preview");
    assert_eq!(
        payload,
        json!({"text": "worked on it", "duration": 90, "choice": "b"})
    );
    assert_eq!(dialog.state, ActionDialogState::Previewing);
    assert!(dialog_nodes(&dialog) > 0);

    assert_eq!(dialog.confirm(), ActionDialogState::Submitting);
    assert!(dialog_nodes(&dialog) > 0);

    assert_eq!(
        dialog.apply_result(Ok(hive_mod_api::ActionResult {
            message: "done".to_owned(),
            dry_run: false,
            payload_preview: None,
        })),
        ActionDialogState::Done("done".to_owned())
    );
    assert!(dialog_nodes(&dialog) > 0);

    let mut failed = ActionDialog::from_spec(custom_spec());
    failed.set_text("text", "boom").expect("text field");
    failed.request_dry_run().expect("dry-run preview");
    failed.confirm();
    failed.apply_result(Err(hive_mod_api::ModuleError::Failed(
        "module rejected the action".to_owned(),
    )));
    assert!(matches!(failed.state, ActionDialogState::Failed(_)));
    assert!(dialog_nodes(&failed) > 0);

    let mut cancelled = ActionDialog::from_spec(custom_spec());
    assert_eq!(cancelled.cancel(), ActionDialogState::Cancelled);
    assert!(dialog_nodes(&cancelled) > 0);
}

fn start_daemon(env: &SandboxEnv) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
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
    (socket_path, handle)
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

fn daemon_item_state(socket: &Path, item_id: &str) -> Option<String> {
    let mut client = DaemonClient::connect(socket).expect("connect daemon");
    let item = client
        .modules_item("demo", item_id)
        .expect("modules.item succeeds");
    item.get("item")
        .and_then(|item| item.get("state"))
        .and_then(|state| state.as_str())
        .map(str::to_owned)
}

/// UC-5 / spec §9.2: item action opens the dialog, dry-run previews without mutating, confirm
/// performs the write and refreshes the tab; cancel never performs the action.
#[test]
fn app_action_dialog_dry_run_confirm_done_and_cancel_flow() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenModules);
    assert_eq!(app.page(), AppPage::Modules);
    let loaded = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.module_tabs().iter().any(|tab| {
            tab.module_id == "demo"
                && matches!(&tab.state, ModuleTabState::Ready(items) if items.len() == 20)
        })
    });
    assert!(
        loaded,
        "demo module did not load; status={:?}",
        app.status()
    );

    let _ = app.update(Message::OpenModuleItem {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
    });
    let detail_loaded = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.module_detail().is_some()
    });
    assert!(
        detail_loaded,
        "modules.item did not load; status={:?}",
        app.status()
    );

    let _ = app.update(Message::ModuleActionSelected {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
        action: "status.in_progress".to_owned(),
    });
    let dialog = app.action_dialog().expect("action dialog opened");
    assert_eq!(dialog.state, ActionDialogState::Editing);
    assert_eq!(dialog.spec.id, "status.in_progress");
    assert_eq!(app.action_dialog_context(), Some(("demo", "demo-1")));
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    let _ = app.update(Message::ActionDialogPreview);
    assert_eq!(
        app.action_dialog().map(|dialog| &dialog.state),
        Some(&ActionDialogState::Previewing)
    );
    let dry_run_done = pump_until(&mut app, Duration::from_secs(5), |app| {
        !app.action_dialog_pending()
            && app
                .action_dialog()
                .is_some_and(|dialog| dialog.state == ActionDialogState::Previewing)
    });
    assert!(
        dry_run_done,
        "dry-run did not settle; status={:?}",
        app.status()
    );
    assert_eq!(
        daemon_item_state(&socket_path, "demo-1").as_deref(),
        Some("todo"),
        "dry-run must not mutate the item"
    );

    let _ = app.update(Message::ActionDialogConfirm);
    assert_eq!(
        app.action_dialog().map(|dialog| &dialog.state),
        Some(&ActionDialogState::Submitting)
    );
    let written = pump_until(&mut app, Duration::from_secs(5), |app| {
        let done = matches!(
            app.action_dialog().map(|dialog| &dialog.state),
            Some(ActionDialogState::Done(_))
        );
        let refreshed = app
            .module_tabs()
            .iter()
            .find(|tab| tab.module_id == "demo")
            .and_then(|tab| tab.items().into_iter().find(|row| row.id == "demo-1"))
            .and_then(|row| row.state)
            .as_deref()
            == Some("in_progress");
        done && !app.action_dialog_pending() && refreshed
    });
    assert!(
        written,
        "confirmed action did not finish and refresh items; status={:?}",
        app.status()
    );
    match app.action_dialog().map(|dialog| &dialog.state) {
        Some(ActionDialogState::Done(message)) => {
            assert!(
                message.contains("demo-1 moved to in_progress"),
                "unexpected done message: {message}"
            );
        }
        state => panic!("expected Done state, got {state:?}"),
    }
    assert_eq!(
        daemon_item_state(&socket_path, "demo-1").as_deref(),
        Some("in_progress")
    );
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::ActionDialogClose);
    assert!(app.action_dialog().is_none());

    let _ = app.update(Message::ModuleActionSelected {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
        action: "status.review".to_owned(),
    });
    assert!(app.action_dialog().is_some());
    let _ = app.update(Message::ActionDialogCancel);
    assert_eq!(
        app.action_dialog().map(|dialog| &dialog.state),
        Some(&ActionDialogState::Cancelled)
    );
    for _ in 0..5 {
        let _ = app.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        daemon_item_state(&socket_path, "demo-1").as_deref(),
        Some("in_progress"),
        "cancel must not perform the action"
    );
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

#[test]
fn action_dialog_replaces_and_is_replaced_without_overlay_stacking() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let _ = app.update(Message::OpenModules);
    assert_eq!(app.page(), AppPage::Modules);
    let loaded = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.module_tabs().iter().any(|tab| {
            tab.module_id == "demo"
                && matches!(&tab.state, ModuleTabState::Ready(items) if items.len() == 20)
        })
    });
    assert!(
        loaded,
        "demo module did not load; status={:?}",
        app.status()
    );
    let _ = app.update(Message::OpenModuleItem {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
    });
    let detail_loaded = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.module_detail().is_some()
    });
    assert!(
        detail_loaded,
        "modules.item did not load; status={:?}",
        app.status()
    );

    // Opening the action dialog replaces an open command palette.
    let _ = app.update(Message::OpenCommandPalette);
    assert!(app.command_palette_open());
    let _ = app.update(Message::ModuleActionSelected {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
        action: "status.in_progress".to_owned(),
    });
    assert!(app.action_dialog().is_some());
    assert!(!app.command_palette_open());

    // Esc on an editing dialog cancels it in place (old action-dialog semantics) ...
    let _ = app.update(escape());
    assert_eq!(
        app.action_dialog().map(|dialog| &dialog.state),
        Some(&ActionDialogState::Cancelled)
    );
    // ... and the next Esc closes the terminal dialog.
    let _ = app.update(escape());
    assert!(app.action_dialog().is_none());
    assert!(!app.overlay_open());

    // An explicit overlay opener replaces the action dialog; no stale dialog resurfaces.
    let _ = app.update(Message::ModuleActionSelected {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
        action: "status.in_progress".to_owned(),
    });
    assert!(app.action_dialog().is_some(), "status={:?}", app.status());
    let _ = app.update(Message::OpenProjectPalette);
    assert!(app.project_palette_open());
    assert!(app.action_dialog().is_none());
    let _ = app.update(escape());
    assert!(!app.project_palette_open());
    assert!(app.action_dialog().is_none());
    assert!(!app.overlay_open());
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}
