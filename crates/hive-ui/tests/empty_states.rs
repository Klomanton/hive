//! Wave U3a tests: the reusable empty-state card and the page empty states wired to it.

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionId, SessionState, SessionSummary};
use hive_mod_api::{Filter, Item, Module};
use hive_mod_demo::DemoModule;
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use hive_ui::history::HistoryView;
use hive_ui::i18n;
use hive_ui::modules::{ModuleTab, ModuleTabState};
use hive_ui::terminal::TerminalTabs;
use hive_ui::views::{
    console as console_view, empty, history as history_view, modules as modules_view,
    terminal as terminal_view,
};
use iced::advanced::widget::{Id as WidgetId, Operation, Tree};

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn render_nodes(element: iced::Element<'_, Message>) -> usize {
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

/// Collects the text of every text widget in a laid-out element tree.
struct CollectText {
    texts: Vec<String>,
}

impl Operation for CollectText {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&WidgetId>, _bounds: iced::Rectangle, text: &str) {
        self.texts.push(text.to_owned());
    }
}

fn rendered_texts(element: iced::Element<'_, Message>) -> Vec<String> {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            element,
            iced::Size::new(1280.0, 800.0),
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut collect = CollectText { texts: Vec::new() };
    interface.operate(&renderer, &mut collect);
    collect.texts
}

fn assert_contains(texts: &[String], expected: &str) {
    assert!(
        texts.iter().any(|text| text == expected),
        "expected rendered text {expected:?} in {texts:?}"
    );
}

fn assert_not_contains(texts: &[String], unexpected: &str) {
    assert!(
        !texts.iter().any(|text| text == unexpected),
        "unexpected rendered text {unexpected:?} in {texts:?}"
    );
}

/// Minimal history entry used to compare the empty page with a populated one.
fn sample_session() -> SessionSummary {
    SessionSummary {
        id: SessionId::new("s-1"),
        project_path: PathBuf::from("/work/alpha"),
        title: Some("Fix login".to_owned()),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state: SessionState::Done,
        pi_session_id: Some("s-1".to_owned()),
        pi_session_file: Some(PathBuf::from("/tmp/pi-sessions/s-1.jsonl")),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: None,
    }
}

fn demo_tab_with_single_item(item: Item) -> ModuleTab {
    let mut tab = ModuleTab::new("demo", "Demo tasks");
    tab.set_items(vec![item]);
    tab
}

#[test]
fn empty_card_renders_and_grows_with_buttons_and_hints() {
    let base = render_nodes(empty::view("Title", "Body", None, None, &[]));
    assert!(base > 0);

    let primary = render_nodes(empty::view(
        "Title",
        "Body",
        Some(("Create", Message::NewSession)),
        None,
        &[],
    ));
    assert!(
        primary > base,
        "primary button must add nodes: primary={primary}, base={base}"
    );

    let secondary = render_nodes(empty::view(
        "Title",
        "Body",
        None,
        Some(("Cancel", Message::CloseTerminal)),
        &[],
    ));
    assert!(
        secondary > base,
        "secondary button must add nodes: secondary={secondary}, base={base}"
    );

    let both = render_nodes(empty::view(
        "Title",
        "Body",
        Some(("Create", Message::NewSession)),
        Some(("Cancel", Message::CloseTerminal)),
        &[],
    ));
    assert!(both > primary && both > secondary);

    let one_hint = render_nodes(empty::view(
        "Title",
        "Body",
        None,
        None,
        &[("Ctrl+N", "New session")],
    ));
    assert!(
        one_hint > base,
        "shortcut hint must add nodes: one_hint={one_hint}, base={base}"
    );

    let three_hints = render_nodes(empty::view(
        "Title",
        "Body",
        None,
        None,
        &[
            ("Ctrl+N", "New session"),
            ("Ctrl+K", "Commands"),
            ("Ctrl+P", "Projects"),
        ],
    ));
    assert!(
        three_hints > one_hint,
        "each hint row must add nodes: three={three_hints}, one={one_hint}"
    );

    let full = render_nodes(empty::view(
        "Title",
        "Body",
        Some(("Create", Message::NewSession)),
        Some(("Cancel", Message::CloseTerminal)),
        &[("Ctrl+N", "New session")],
    ));
    assert!(full > both && full > one_hint);
}

#[test]
fn workspace_empty_state_renders_with_actions_and_hints() {
    let (primary_label, primary_message) = console_view::empty_primary();
    assert_eq!(primary_label, i18n::new_session_label());
    assert!(matches!(primary_message, Message::NewSession));

    let (secondary_label, secondary_message) = console_view::empty_secondary();
    assert_eq!(secondary_label, i18n::add_project());
    assert!(matches!(secondary_message, Message::BeginAddProject));

    let hints = console_view::empty_hints();
    assert_eq!(hints.len(), 3);
    assert_eq!(hints[0], ("Ctrl+N", i18n::new_session_label()));
    assert_eq!(hints[1], ("Ctrl+K", i18n::commands_hint()));
    assert_eq!(hints[2], ("Ctrl+P", i18n::projects_title()));

    // The placeholder is exactly the empty card with both actions and all three hints.
    let expected = render_nodes(empty::view(
        i18n::session_placeholder(),
        i18n::empty_no_sessions(),
        Some((primary_label, console_view::empty_primary().1)),
        Some((secondary_label, console_view::empty_secondary().1)),
        &hints,
    ));
    let base_card = render_nodes(empty::view(
        i18n::session_placeholder(),
        i18n::empty_no_sessions(),
        None,
        None,
        &[],
    ));
    let placeholder = render_nodes(console_view::placeholder());
    assert_eq!(placeholder, expected);
    assert!(placeholder > base_card);
    let placeholder_texts = rendered_texts(console_view::placeholder());
    assert_contains(&placeholder_texts, i18n::session_placeholder());
    assert_contains(&placeholder_texts, i18n::empty_no_sessions());
    assert_contains(&placeholder_texts, primary_label);
    assert_contains(&placeholder_texts, secondary_label);
    for (key, description) in hints {
        assert_contains(&placeholder_texts, key);
        assert_contains(&placeholder_texts, description);
    }

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    assert_eq!(app.page(), AppPage::Workspace);
    assert!(app.session_tabs().tabs().is_empty());
    assert!(render_nodes(app.view()) > placeholder);

    // Secondary action: Add project opens the folder picker.
    let _ = app.update(Message::BeginAddProject);
    assert!(app.folder_picker_open());
    let _ = app.update(Message::CancelAddProject);
    assert!(!app.folder_picker_open());

    // Primary action: New session opens a session tab for the selected project.
    let _ = app.update(Message::ProjectSelected(PathBuf::from("/work/alpha")));
    let _ = app.update(Message::NewSession);
    assert_eq!(app.session_tabs().tabs().len(), 1);
    assert!(app.active_pane_title().is_some());
    assert!(render_nodes(app.view()) > 0);
}

#[test]
fn history_empty_state_renders_text_and_actions() {
    let history = HistoryView::new(Vec::new());
    assert_eq!(history.empty_text(), i18n::history_empty());

    let (primary_label, primary_message) = history_view::empty_primary();
    assert_eq!(primary_label, i18n::new_session_label());
    assert!(matches!(primary_message, Message::NewSession));

    let (secondary_label, secondary_message) = history_view::empty_secondary();
    assert_eq!(secondary_label, i18n::history_clear_filters());
    assert!(matches!(secondary_message, Message::ClearHistoryFilters));

    let card_nodes = render_nodes(empty::view(
        i18n::empty_history_title(),
        history.empty_text(),
        Some((primary_label, primary_message)),
        Some((secondary_label, secondary_message)),
        &[],
    ));
    let base_card_nodes = render_nodes(empty::view(
        i18n::empty_history_title(),
        history.empty_text(),
        None,
        None,
        &[],
    ));
    assert!(card_nodes > base_card_nodes);

    let empty_page_nodes = render_nodes(history_view::view(&history, None));
    assert!(
        empty_page_nodes > card_nodes,
        "empty history page must render its chrome plus the empty card: page={empty_page_nodes}, card={card_nodes}"
    );

    let empty_texts = rendered_texts(history_view::view(&history, None));
    assert_contains(&empty_texts, i18n::empty_history_title());
    assert_contains(&empty_texts, history.empty_text());
    assert_contains(&empty_texts, primary_label);
    assert_contains(&empty_texts, secondary_label);

    let populated = HistoryView::new(vec![sample_session()]);
    let populated_page_nodes = render_nodes(history_view::view(&populated, None));
    assert_ne!(empty_page_nodes, populated_page_nodes);
    let populated_texts = rendered_texts(history_view::view(&populated, None));
    assert_contains(&populated_texts, "Fix login");
    assert_not_contains(&populated_texts, i18n::empty_history_title());

    // Secondary action: Clear filters resets search and both filters in the App.
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    let _ = app.update(Message::HistorySearchChanged("no-match".to_owned()));
    let _ = app.update(Message::HistoryProjectFilterChanged(Some(
        "/work/alpha".to_owned(),
    )));
    let _ = app.update(Message::HistoryStateFilterChanged(Some(SessionState::Done)));
    assert_eq!(app.history().search_query(), "no-match");
    assert_eq!(app.history().project_filter(), Some("/work/alpha"));
    assert_eq!(app.history().state_filter(), Some(SessionState::Done));
    let _ = app.update(Message::ClearHistoryFilters);
    assert_eq!(app.history().search_query(), "");
    assert_eq!(app.history().project_filter(), None);
    assert_eq!(app.history().state_filter(), None);
}

#[test]
fn modules_empty_states_render_text_and_actions() {
    let (empty_label, empty_message) = modules_view::empty_action();
    assert_eq!(empty_label, i18n::modules_refresh());
    assert!(matches!(empty_message, Message::RefreshModules));

    let empty_tabs_card = render_nodes(empty::view(
        i18n::empty_modules_title(),
        i18n::modules_empty(),
        Some((empty_label, empty_message)),
        None,
        &[],
    ));
    let empty_tabs_page = render_nodes(modules_view::view_tabs(&[], None, None, None, false, None));
    assert!(
        empty_tabs_page > empty_tabs_card,
        "empty modules page must render its heading plus the empty card: page={empty_tabs_page}, card={empty_tabs_card}"
    );
    let empty_tabs_texts =
        rendered_texts(modules_view::view_tabs(&[], None, None, None, false, None));
    assert_contains(&empty_tabs_texts, i18n::empty_modules_title());
    assert_contains(&empty_tabs_texts, i18n::modules_empty());
    assert_contains(&empty_tabs_texts, empty_label);

    let (refresh_label, refresh_message) = modules_view::tab_empty_action(true);
    assert_eq!(refresh_label, i18n::modules_refresh());
    assert!(matches!(refresh_message, Message::RefreshModules));

    let (clear_label, clear_message) = modules_view::tab_empty_action(false);
    assert_eq!(clear_label, i18n::modules_clear_filters());
    assert!(matches!(clear_message, Message::ClearModuleFilters));

    let mut disabled = ModuleTab::new("demo", "Demo tasks");
    disabled.set_disabled();
    assert_eq!(
        disabled.empty_text().as_deref(),
        Some(i18n::modules_disabled())
    );
    let disabled_card = render_nodes(empty::view(
        disabled.display_name.as_str(),
        i18n::modules_disabled(),
        Some((refresh_label, modules_view::tab_empty_action(true).1)),
        None,
        &[],
    ));
    let disabled_page = render_nodes(modules_view::view(&disabled));
    assert!(disabled_page > disabled_card);
    let disabled_texts = rendered_texts(modules_view::view(&disabled));
    assert_contains(&disabled_texts, i18n::modules_disabled());
    assert_contains(&disabled_texts, refresh_label);

    let mut no_items = ModuleTab::new("demo", "Demo tasks");
    no_items.set_items(Vec::new());
    assert_eq!(
        no_items.empty_text().as_deref(),
        Some(i18n::modules_no_items())
    );
    let no_items_card = render_nodes(empty::view(
        no_items.display_name.as_str(),
        i18n::modules_no_items(),
        Some((refresh_label, modules_view::tab_empty_action(true).1)),
        None,
        &[],
    ));
    let no_items_page = render_nodes(modules_view::view(&no_items));
    assert!(no_items_page > no_items_card);
    // Both tabs share the same header/filters chrome and card structure.
    assert_eq!(disabled_page - disabled_card, no_items_page - no_items_card);
    let no_items_texts = rendered_texts(modules_view::view(&no_items));
    assert_contains(&no_items_texts, i18n::modules_no_items());
    assert_contains(&no_items_texts, refresh_label);

    let module = DemoModule::new();
    let fetched = module
        .fetch(&Filter::default())
        .expect("demo fetch succeeds");
    let mut filtered = ModuleTab::new(module.id(), module.display_name());
    filtered.set_items(fetched.items);
    filtered.query = Some("no-such-title".to_owned());
    assert_eq!(
        filtered.empty_text().as_deref(),
        Some(i18n::modules_no_match())
    );
    let clear_card = render_nodes(empty::view(
        filtered.display_name.as_str(),
        i18n::modules_no_match(),
        Some((clear_label, modules_view::tab_empty_action(false).1)),
        None,
        &[],
    ));
    let filtered_page = render_nodes(modules_view::view(&filtered));
    assert!(filtered_page > clear_card);
    let filtered_texts = rendered_texts(modules_view::view(&filtered));
    assert_contains(&filtered_texts, i18n::modules_no_match());
    assert_contains(&filtered_texts, clear_label);
}

#[test]
fn open_link_action_is_rendered_only_for_items_with_urls() {
    let with_url = demo_tab_with_single_item(Item {
        id: "item-with-url".to_owned(),
        title: "Item with link".to_owned(),
        url: Some("https://example.com/items/1".to_owned()),
        ..Item::default()
    });
    let without_url = demo_tab_with_single_item(Item {
        id: "item-without-url".to_owned(),
        title: "Item with link".to_owned(),
        url: None,
        ..Item::default()
    });
    let blank_url = demo_tab_with_single_item(Item {
        id: "item-blank-url".to_owned(),
        title: "Item with link".to_owned(),
        url: Some("   ".to_owned()),
        ..Item::default()
    });

    let row_with = with_url.items().remove(0);
    let row_without = without_url.items().remove(0);
    let row_blank = blank_url.items().remove(0);
    assert_eq!(
        modules_view::open_link_url(&row_with),
        Some("https://example.com/items/1")
    );
    assert_eq!(modules_view::open_link_url(&row_without), None);
    assert_eq!(modules_view::open_link_url(&row_blank), None);

    let with_nodes = render_nodes(modules_view::view(&with_url));
    let without_nodes = render_nodes(modules_view::view(&without_url));
    let blank_nodes = render_nodes(modules_view::view(&blank_url));
    assert!(
        with_nodes > without_nodes,
        "Open link button must add nodes only when the item has a URL: with={with_nodes}, without={without_nodes}"
    );
    assert_eq!(
        blank_nodes, without_nodes,
        "blank URLs must render exactly like missing URLs"
    );

    let with_texts = rendered_texts(modules_view::view(&with_url));
    let without_texts = rendered_texts(modules_view::view(&without_url));
    let blank_texts = rendered_texts(modules_view::view(&blank_url));
    assert_contains(&with_texts, i18n::modules_open_link());
    assert_not_contains(&without_texts, i18n::modules_open_link());
    assert_not_contains(&blank_texts, i18n::modules_open_link());
}

#[test]
fn app_module_empty_state_clear_filters_action_resets_app_filters() {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(console_binary_path().expect("fake-console binary")),
        pi_extra_args: Vec::new(),
    };
    let handle: JoinHandle<Result<(), hive_daemon::DaemonError>> =
        std::thread::spawn(move || hive_daemon::run(options));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(socket_path.exists(), "hived did not create its socket");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let _ = app.update(Message::OpenModules);
    assert_eq!(app.page(), AppPage::Modules);
    let pump = |app: &mut App, done: &mut dyn FnMut(&App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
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
    };
    let loaded = pump(&mut app, &mut |app| {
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

    let _ = app.update(Message::ModuleQueryChanged("no-such-title".to_owned()));
    let _ = app.update(Message::ModuleStateFilterChanged("done".to_owned()));
    let _ = app.update(Message::ModuleLabelFilterChanged("core".to_owned()));
    let tab = app.active_module().expect("active module tab");
    assert!(tab.items().is_empty());
    assert_eq!(tab.empty_text().as_deref(), Some(i18n::modules_no_match()));
    assert!(tab.query.is_some());
    assert!(tab.state_filter.is_some());
    assert!(tab.label_filter.is_some());
    assert!(render_nodes(app.view()) > 0);

    let _ = app.update(Message::ClearModuleFilters);
    let tab = app.active_module().expect("active module tab");
    assert_eq!(tab.query, None);
    assert_eq!(tab.state_filter, None);
    assert_eq!(tab.label_filter, None);
    assert_eq!(tab.items().len(), 20);
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

#[test]
fn terminal_empty_state_renders_text_and_actions() {
    let tabs = TerminalTabs::new();
    assert_eq!(tabs.empty_text(), i18n::terminal_empty());

    let (primary_label, primary_message) = terminal_view::empty_primary();
    assert_eq!(primary_label, i18n::terminal_open());
    assert!(matches!(primary_message, Message::TerminalOpenTab));

    let (secondary_label, secondary_message) = terminal_view::empty_secondary();
    assert_eq!(secondary_label, i18n::terminal_back());
    assert!(matches!(secondary_message, Message::CloseTerminal));

    let card_nodes = render_nodes(empty::view(
        i18n::empty_terminal_title(),
        tabs.empty_text(),
        Some((primary_label, primary_message)),
        Some((secondary_label, secondary_message)),
        &[],
    ));
    let empty_page_nodes = render_nodes(terminal_view::view(&tabs, ""));
    assert!(
        empty_page_nodes > card_nodes,
        "terminal empty page must render its heading plus the empty card: page={empty_page_nodes}, card={card_nodes}"
    );
    let empty_texts = rendered_texts(terminal_view::view(&tabs, ""));
    assert_contains(&empty_texts, i18n::empty_terminal_title());
    assert_contains(&empty_texts, tabs.empty_text());
    assert_contains(&empty_texts, primary_label);
    assert_contains(&empty_texts, secondary_label);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    let _ = app.update(Message::OpenTerminal);
    assert_eq!(app.page(), AppPage::Terminal);
    assert!(render_nodes(app.view()) > 0);

    // Primary action without a project: reports the missing project and opens no tab.
    let _ = app.update(Message::TerminalOpenTab);
    assert_eq!(app.terminal_tabs().tab_count(), 0);
    assert_eq!(app.status(), Some(i18n::terminal_no_active_project()));

    // With a project selected the same action opens a terminal tab, and the empty card is gone.
    let project = tempfile::tempdir().expect("project tempdir");
    let _ = app.update(Message::ProjectSelected(project.path().to_path_buf()));
    let _ = app.update(Message::TerminalOpenTab);
    assert_eq!(app.terminal_tabs().tab_count(), 1);
    let tab_nodes = render_nodes(terminal_view::view(app.terminal_tabs(), ""));
    assert_ne!(tab_nodes, empty_page_nodes);

    // Secondary action: Back to workspace leaves the terminal page.
    let _ = app.update(Message::CloseTerminal);
    assert_eq!(app.page(), AppPage::Workspace);

    if let Some(id) = app.terminal_tabs().active() {
        let _ = app.update(Message::TerminalCloseTab(id));
    }
    assert_eq!(app.terminal_tabs().tab_count(), 0);
}
