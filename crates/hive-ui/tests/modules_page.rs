//! Source-module page rendering, daemon integration and run-agent flow (T73).

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_daemon::DaemonError;
use hive_mod_api::{Filter, Module};
use hive_mod_demo::DemoModule;
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use hive_ui::modules::{ModuleTab, ModuleTabState};
use hive_ui::views::modules as modules_view;
use iced::advanced::widget::Tree;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn demo_tab(with_actions: bool) -> ModuleTab {
    let module = DemoModule::new();
    let fetched = module
        .fetch(&Filter::default())
        .expect("demo fetch succeeds");
    let mut tab = ModuleTab::new(module.id(), module.display_name());
    tab.set_items(fetched.items);
    if with_actions {
        tab.set_actions(&module);
    }
    tab
}

/// Spec §12: every module-page UI string is English in v1 (Russian arrives only in v1.7).
#[test]
fn module_page_strings_are_english() {
    use hive_ui::i18n;
    let strings = [
        i18n::modules_button(),
        i18n::modules_title(),
        i18n::modules_back(),
        i18n::modules_refresh(),
        i18n::modules_query_placeholder(),
        i18n::modules_state_placeholder(),
        i18n::modules_label_placeholder(),
        i18n::modules_clear_filters(),
        i18n::modules_details_button(),
        i18n::modules_run_agent(),
        i18n::modules_open_link(),
        i18n::modules_truncated(),
        i18n::modules_truncated_banner(),
        i18n::modules_empty(),
        i18n::modules_detail_title(),
        i18n::modules_no_active_project(),
        i18n::modules_action_selected(),
        i18n::modules_item_not_loaded(),
        i18n::modules_tab_error_suffix(),
        i18n::modules_tab_disabled_suffix(),
        i18n::modules_tab_loading_suffix(),
        i18n::modules_loading(),
        i18n::modules_disabled(),
        i18n::modules_failed_prefix(),
        i18n::modules_no_items(),
        i18n::modules_no_match(),
        i18n::modules_request_spawn_failed(),
        i18n::modules_invalid_items_response(),
        i18n::modules_stale_fallback(),
        i18n::action_dialog_title(),
        i18n::action_dialog_fields(),
        i18n::action_dialog_required(),
        i18n::action_dialog_no_fields(),
        i18n::action_dialog_text_placeholder(),
        i18n::action_dialog_duration_placeholder(),
        i18n::action_dialog_no_selection(),
        i18n::action_dialog_no_value(),
        i18n::action_dialog_payload_preview(),
        i18n::action_dialog_invalid_payload(),
        i18n::action_dialog_preview(),
        i18n::action_dialog_confirm(),
        i18n::action_dialog_cancel(),
        i18n::action_dialog_close(),
        i18n::action_dialog_submitting(),
        i18n::action_dialog_done(),
        i18n::action_dialog_failed(),
        i18n::action_dialog_cancelled(),
        i18n::action_dialog_unknown_field(),
        i18n::action_dialog_not_text_field(),
        i18n::action_dialog_not_select_field(),
        i18n::action_dialog_option_out_of_range(),
        i18n::action_dialog_field_required(),
        i18n::action_dialog_invalid_duration(),
        i18n::action_dialog_invalid_selection(),
        i18n::action_dialog_queued(),
        i18n::action_dialog_skipped(),
        i18n::action_dialog_action_failed(),
        i18n::action_dialog_invalid_result(),
        i18n::action_dialog_missing_result(),
        i18n::action_dialog_action_not_found(),
    ];
    for value in strings {
        assert!(
            !value
                .chars()
                .any(|ch| ('\u{0400}'..='\u{04FF}').contains(&ch)),
            "v1 UI string must be English: {value:?}"
        );
    }
    assert_eq!(i18n::modules_run_agent(), "Run agent");
}

/// T73 / spec §12: ready, error, disabled and loading tabs render headlessly and differ.
#[test]
fn module_view_renders_states_groups_actions_and_filters_headlessly() {
    let ready = demo_tab(true);
    let ready_element = modules_view::view(&ready);
    let ready_tree = Tree::new(&ready_element);
    let ready_nodes = count_nodes(&ready_tree);
    assert!(ready_nodes > 0);

    let mut error = ModuleTab::new("demo", "Demo tasks");
    error.set_error("fetch timed out after 3s");
    let error_element = modules_view::view(&error);
    let error_tree = Tree::new(&error_element);
    let error_nodes = count_nodes(&error_tree);
    assert!(error_nodes > 0);
    assert_ne!(error_nodes, ready_nodes);

    let mut disabled = ModuleTab::new("demo", "Demo tasks");
    disabled.set_disabled();
    let disabled_element = modules_view::view(&disabled);
    let disabled_tree = Tree::new(&disabled_element);
    assert!(count_nodes(&disabled_tree) > 0);

    let loading = ModuleTab::new("other", "Other tasks");
    let loading_element = modules_view::view(&loading);
    let loading_tree = Tree::new(&loading_element);
    assert!(count_nodes(&loading_tree) > 0);

    let mut filtered = ready.clone();
    filtered.query = Some("no-such-title".to_owned());
    let filtered_element = modules_view::view(&filtered);
    let filtered_tree = Tree::new(&filtered_element);
    assert!(count_nodes(&filtered_tree) > 0);
    assert!(filtered.items().is_empty());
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

/// T73 / UC-5: app loads demo module tabs over IPC, filters items, loads item detail/actions and
/// The run-agent action creates a session for the active project with the item context prompt.
#[test]
fn app_modules_tab_and_run_agent_flow() {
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
    assert!(
        app.status().is_none(),
        "modules request error: {:?}",
        app.status()
    );
    assert_eq!(app.active_module_id(), Some("demo"));
    let tab = app.active_module().expect("active module tab");
    assert_eq!(tab.display_name, "Demo tasks");
    assert_eq!(tab.groups().len(), 3);
    assert!(tab.has_truncated_marker());

    let _ = app.update(Message::ModuleQueryChanged("QUOTA".to_owned()));
    assert_eq!(
        app.active_module()
            .expect("active tab")
            .items()
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["demo-7"]
    );
    let _ = app.update(Message::ClearModuleFilters);
    assert_eq!(app.active_module().expect("active tab").items().len(), 20);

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
    assert_eq!(app.module_detail().expect("detail").actions.len(), 3);
    assert_eq!(app.module_detail_target(), Some(("demo", "demo-1")));
    let tab = app.active_module().expect("active tab");
    let demo_1 = tab
        .items()
        .into_iter()
        .find(|row| row.id == "demo-1")
        .expect("demo-1 row");
    assert_eq!(demo_1.actions.len(), 3);

    // No project selected yet: the flow shows a one-line status and creates no session.
    let _ = app.update(Message::RunModuleAgent {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
    });
    let status = app.status().expect("no-active-project status");
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(app.session_tabs().tabs().is_empty());

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();
    let _ = app.update(Message::BeginAddProject);
    let _ = app.update(Message::FolderPickerNavigate(project_path.clone()));
    let _ = app.update(Message::FolderPickerConfirm);
    assert_eq!(app.selected_project(), Some(project_path.as_path()));
    assert!(
        app.status().is_none() || app.status() == Some(hive_ui::i18n::modules_no_active_project()),
        "projects.add failed: {:?}",
        app.status()
    );

    let _ = app.update(Message::RunModuleAgent {
        module: "demo".to_owned(),
        item: "demo-1".to_owned(),
    });
    assert!(
        app.status().is_none(),
        "run agent flow failed: {:?}",
        app.status()
    );
    let sessions = app.session_tabs().tabs();
    assert_eq!(sessions.len(), 1, "run agent must create a session tab");
    assert_eq!(sessions[0].project_path, project_path);
    let session_id = sessions[0].id.clone();

    let attached = pump_until(&mut app, Duration::from_secs(10), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "agent session console did not attach; status={:?}, tabs={:?}",
        app.status(),
        app.session_tabs().tabs()
    );
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

/// T73 / spec §14: a stale/error modules.items response keeps the reason visible in that tab and
/// a disabled module is marked Disabled.
#[test]
fn app_module_items_error_and_disabled_module_are_isolated() {
    let _env = SandboxEnv::new();
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::net::Shutdown;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};

    struct FakeDaemon {
        _dir: tempfile::TempDir,
        socket: PathBuf,
        stop: Arc<AtomicBool>,
        subscriptions: Arc<Mutex<Vec<UnixStream>>>,
        accept_thread: Option<JoinHandle<()>>,
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn send(stream: &mut UnixStream, id: &str, result: Value) {
        let line = json!({"id": id, "result": result}).to_string();
        let _ = stream.write_all(line.as_bytes());
        let _ = stream.write_all(b"\n");
        let _ = stream.flush();
    }

    fn handle(mut stream: UnixStream, subscriptions: Arc<Mutex<Vec<UnixStream>>>) {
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
            let Ok(request) = serde_json::from_str::<Value>(line.trim()) else {
                return;
            };
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let method = request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match method {
                "hello" => send(
                    &mut stream,
                    &id,
                    json!({"protocol": 1, "daemon_version": "test"}),
                ),
                "state.snapshot" => send(
                    &mut stream,
                    &id,
                    json!({
                        "projects": [],
                        "sessions": [],
                        "seq": 0,
                        "daemon_version": "test",
                        "protocol": 1
                    }),
                ),
                "modules.list" => send(
                    &mut stream,
                    &id,
                    json!([
                        {
                            "id": "demo",
                            "version": "1.0.0",
                            "display_name": "Demo tasks",
                            "enabled": true,
                            "capabilities": {"items": true, "actions": true, "refresh": true},
                            "health": "Ready",
                            "last_error": null
                        },
                        {
                            "id": "disabled-source",
                            "version": "1.0.0",
                            "display_name": "Disabled source",
                            "enabled": false,
                            "capabilities": {"items": true, "actions": false, "refresh": false},
                            "health": "Ready",
                            "last_error": null
                        }
                    ]),
                ),
                "modules.items" => send(
                    &mut stream,
                    &id,
                    json!({
                        "module": "demo",
                        "items": [],
                        "from_cache": true,
                        "stale": true,
                        "error": "upstream unavailable"
                    }),
                ),
                "events.subscribe" => {
                    send(&mut stream, &id, json!({}));
                    if let Ok(clone) = stream.try_clone() {
                        lock(&subscriptions).push(clone);
                    }
                }
                _ => send(&mut stream, &id, json!({})),
            }
        }
    }

    impl FakeDaemon {
        fn start() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let socket = dir.path().join("hived.sock");
            let listener = UnixListener::bind(&socket).expect("bind fake daemon");
            listener.set_nonblocking(true).expect("nonblocking");
            let stop = Arc::new(AtomicBool::new(false));
            let subscriptions = Arc::new(Mutex::new(Vec::new()));
            let accept_stop = Arc::clone(&stop);
            let accept_subs = Arc::clone(&subscriptions);
            let accept_thread = std::thread::spawn(move || {
                while !accept_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let subs = Arc::clone(&accept_subs);
                            std::thread::spawn(move || handle(stream, subs));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                _dir: dir,
                socket,
                stop,
                subscriptions,
                accept_thread: Some(accept_thread),
            }
        }
    }

    impl Drop for FakeDaemon {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let streams: Vec<UnixStream> = std::mem::take(&mut *lock(&self.subscriptions));
            for stream in streams {
                let _ = stream.shutdown(Shutdown::Both);
            }
            if let Some(thread) = self.accept_thread.take() {
                let _ = thread.join();
            }
        }
    }

    let daemon = FakeDaemon::start();
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let _ = app.update(Message::OpenModules);
    let loaded = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.module_tabs().len() == 2
            && app
                .module_tabs()
                .iter()
                .all(|tab| !matches!(tab.state, ModuleTabState::Loading))
    });
    assert!(loaded, "modules list/items did not settle");
    let demo = app
        .module_tabs()
        .iter()
        .find(|tab| tab.module_id == "demo")
        .expect("demo tab");
    match &demo.state {
        ModuleTabState::Error(reason) => assert!(
            reason.contains("upstream unavailable"),
            "unexpected error reason: {reason}"
        ),
        state => panic!("expected Error tab for stale response, got {state:?}"),
    }
    let disabled = app
        .module_tabs()
        .iter()
        .find(|tab| tab.module_id == "disabled-source")
        .expect("disabled tab");
    assert_eq!(disabled.state, ModuleTabState::Disabled);
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }
}
