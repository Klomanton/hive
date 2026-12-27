//! Wave U3b tests: session header, right-hand session context panel, frame math and the pure
//! `SessionContextData` builder.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::{Config, SessionState};
use hive_testkit::subs_fixture;
use hive_ui::app::{
    App, Message, CONTEXT_PANEL_MIN_WINDOW_WIDTH, CONTEXT_PANEL_WIDTH, SESSION_HEADER_HEIGHT,
    SIDEBAR_WIDTH, STATUS_BAR_HEIGHT, TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT, WORKSPACE_CHROME,
};
use hive_ui::console;
use hive_ui::i18n;
use hive_ui::icons;
use hive_ui::sessions::{SessionTabs, StatusBadge};
use hive_ui::views::session_context::{
    shorten_home, ContextAction, SessionContextData, SessionContextFields,
};
use hive_ui::views::{session_context, session_header, session_tabs, status_badge};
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

/// A laid-out text widget with the bounds assigned by the real iced layout engine.
struct TextBounds {
    text: String,
    bounds: iced::Rectangle,
}

/// Collects text widget bounds and container bounds from a headless iced layout.
#[derive(Default)]
struct LayoutProbe {
    texts: Vec<TextBounds>,
    containers: Vec<iced::Rectangle>,
}

impl Operation for LayoutProbe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, _id: Option<&WidgetId>, bounds: iced::Rectangle) {
        self.containers.push(bounds);
    }

    fn text(&mut self, _id: Option<&WidgetId>, bounds: iced::Rectangle, text: &str) {
        self.texts.push(TextBounds {
            text: text.to_owned(),
            bounds,
        });
    }
}

fn probe_layout(element: iced::Element<'_, Message>, size: iced::Size) -> LayoutProbe {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            element,
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut probe = LayoutProbe::default();
    interface.operate(&renderer, &mut probe);
    probe
}

fn single_text_bounds(probe: &LayoutProbe, expected: &str) -> iced::Rectangle {
    let mut matches = probe.texts.iter().filter(|entry| entry.text == expected);
    let found = matches
        .next()
        .unwrap_or_else(|| panic!("expected laid-out text {expected:?}"));
    assert!(
        matches.next().is_none(),
        "expected exactly one laid-out text {expected:?}"
    );
    found.bounds
}

fn icon_glyph(icon: icons::Icon) -> String {
    let probe = probe_layout(icon.into(), iced::Size::new(64.0, 64.0));
    assert_eq!(probe.texts.len(), 1, "icon must render one glyph text");
    probe
        .texts
        .into_iter()
        .next()
        .map(|entry| entry.text)
        .unwrap_or_default()
}

fn assert_header_layout_at_minimum_workspace(
    title: &str,
    model: &str,
    preset: &str,
) -> (
    f32,
    iced::Rectangle,
    iced::Rectangle,
    iced::Rectangle,
    iced::Rectangle,
) {
    let workspace_width = CONTEXT_PANEL_MIN_WINDOW_WIDTH - SIDEBAR_WIDTH - CONTEXT_PANEL_WIDTH;
    assert_eq!(workspace_width, 508.0);

    let mut tabs = SessionTabs::new();
    tabs.open("s1", "/work/hive", title);
    tabs.apply_state("s1", SessionState::Running);
    let header = session_header::view(&tabs, model, preset, true);
    let probe = probe_layout(
        header,
        iced::Size::new(workspace_width, SESSION_HEADER_HEIGHT),
    );

    // Outer column: 49 px header row + 1 px divider = 50 px.
    let root = probe
        .containers
        .first()
        .copied()
        .expect("root header container must be laid out");
    assert_eq!(root.width, workspace_width);
    assert_eq!(root.height, SESSION_HEADER_HEIGHT);
    assert!(
        probe
            .containers
            .iter()
            .any(|bounds| bounds.width == workspace_width && bounds.height == 1.0),
        "header must keep its 1 px bottom divider: {:?}",
        probe.containers
    );

    // Both 30x30 icon buttons must be laid out at distinct, fully visible positions inside the
    // header's horizontal padding (16 px on each side).
    let mut button_xs: Vec<f32> = probe
        .containers
        .iter()
        .filter(|bounds| {
            (bounds.width - session_header::HEADER_ICON_BUTTON).abs() < 0.01
                && (bounds.height - session_header::HEADER_ICON_BUTTON).abs() < 0.01
        })
        .map(|bounds| bounds.x)
        .collect();
    button_xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    button_xs.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    assert_eq!(
        button_xs.len(),
        2,
        "expected two distinct 30x30 icon buttons, got {button_xs:?} from {:?}",
        probe.containers
    );
    for bounds in probe.containers.iter().filter(|bounds| {
        (bounds.width - session_header::HEADER_ICON_BUTTON).abs() < 0.01
            && (bounds.height - session_header::HEADER_ICON_BUTTON).abs() < 0.01
    }) {
        assert!(
            bounds.x >= 0.0
                && bounds.y >= 0.0
                && bounds.x + bounds.width <= workspace_width - style_padding()
                && bounds.y + bounds.height <= SESSION_HEADER_HEIGHT - 1.0,
            "icon button must be fully visible inside the header row: {bounds:?}"
        );
    }

    // Icon glyphs themselves must not collapse to zero width or leave the header.
    let toggle_glyph = icon_glyph(icons::panel_right());
    let close_glyph = icon_glyph(icons::x());
    let toggle_bounds = single_text_bounds(&probe, &toggle_glyph);
    let close_bounds = single_text_bounds(&probe, &close_glyph);
    for (name, bounds) in [("toggle", toggle_bounds), ("close", close_bounds)] {
        assert!(
            bounds.width > 0.0 && bounds.height > 0.0,
            "{name} icon glyph collapsed: {bounds:?}"
        );
        assert!(
            bounds.x >= 0.0
                && bounds.y >= 0.0
                && bounds.x + bounds.width <= workspace_width - style_padding()
                && bounds.y + bounds.height <= SESSION_HEADER_HEIGHT - 1.0,
            "{name} icon glyph must stay inside the header row: {bounds:?}"
        );
    }
    assert!(
        (close_bounds.x - toggle_bounds.x).abs() > session_header::HEADER_ICON_BUTTON,
        "close button must sit to the right of the toggle: toggle={toggle_bounds:?}, close={close_bounds:?}"
    );

    // Title and meta stay on a single line inside the 49 px row, even when clipped horizontally.
    let title_text = session_tabs::truncate_title(title, session_header::HEADER_TITLE_MAX);
    let meta_text = session_header::meta_text(model, preset);
    let title_bounds = single_text_bounds(&probe, &title_text);
    let meta_bounds = single_text_bounds(&probe, &meta_text);
    assert!(
        title_bounds.height > 0.0 && title_bounds.height <= 24.0,
        "title must stay single-line: {title_bounds:?}"
    );
    assert!(
        meta_bounds.height > 0.0 && meta_bounds.height <= 20.0,
        "meta must stay single-line: {meta_bounds:?}"
    );
    for (name, bounds) in [("title", title_bounds), ("meta", meta_bounds)] {
        assert!(
            bounds.y >= 0.0 && bounds.y + bounds.height <= SESSION_HEADER_HEIGHT - 1.0,
            "{name} must stay inside the 49 px header row: {bounds:?}"
        );
    }
    (
        workspace_width,
        toggle_bounds,
        close_bounds,
        title_bounds,
        meta_bounds,
    )
}

fn style_padding() -> f32 {
    // `views::session_header::view` pads the header row by `style::SPACE_LG` on both sides.
    hive_ui::style::SPACE_LG
}

fn config_without_projects() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
}

fn config_with_model(model: &str, preset: &str) -> Config {
    let mut config = config_without_projects();
    config.general.default_model = model.to_owned();
    config.general.default_preset = preset.to_owned();
    config
}

fn grid_width(window_width: f32, panel_visible: bool) -> f32 {
    window_width
        - SIDEBAR_WIDTH
        - if panel_visible {
            CONTEXT_PANEL_WIDTH
        } else {
            0.0
        }
        - WORKSPACE_CHROME
}

fn grid_height(window_height: f32) -> f32 {
    window_height
        - TOOLBAR_HEIGHT
        - SESSION_HEADER_HEIGHT
        - TAB_STRIP_HEIGHT
        - STATUS_BAR_HEIGHT
        - WORKSPACE_CHROME
}

fn open_local_session(app: &mut App, project: &str) -> String {
    let _ = app.update(Message::ProjectSelected(PathBuf::from(project)));
    let _ = app.update(Message::NewSession);
    app.session_tabs()
        .active()
        .expect("new session must become active")
        .to_owned()
}

#[test]
fn session_header_renders_placeholder_or_active_title_pill_and_meta() {
    let empty = SessionTabs::new();
    let header = session_header::view(&empty, "openai/gpt-test", "planner", true);
    let texts = rendered_texts(header);
    assert_contains(&texts, i18n::session_placeholder());
    assert_not_contains(&texts, "openai/gpt-test");
    assert_not_contains(
        &texts,
        &session_header::meta_text("openai/gpt-test", "planner"),
    );
    let placeholder_nodes = render_nodes(session_header::view(
        &empty,
        "openai/gpt-test",
        "planner",
        true,
    ));

    let long_title = "a very long session title that must be truncated inside the header band";
    let mut tabs = SessionTabs::new();
    tabs.open("s1", "/work/hive", long_title);
    tabs.apply_state("s1", SessionState::Running);
    let active = session_header::view(&tabs, "openai/gpt-test", "planner", false);
    let active_nodes = render_nodes(session_header::view(
        &tabs,
        "openai/gpt-test",
        "planner",
        false,
    ));
    assert!(
        active_nodes > placeholder_nodes,
        "active header must add pill and icon controls: active={active_nodes}, placeholder={placeholder_nodes}"
    );
    let texts = rendered_texts(active);
    let expected_title = session_tabs::truncate_title(long_title, session_header::HEADER_TITLE_MAX);
    assert!(expected_title.ends_with('…'));
    assert_eq!(
        expected_title.chars().count(),
        session_header::HEADER_TITLE_MAX + 1
    );
    assert_contains(&texts, &expected_title);
    assert_contains(&texts, status_badge::label(StatusBadge::Running));
    assert_contains(
        &texts,
        &session_header::meta_text("openai/gpt-test", "planner"),
    );
    assert_not_contains(&texts, i18n::session_placeholder());

    // The header renders with both toggle states (active/inactive context panel).
    assert!(render_nodes(session_header::view(&tabs, "m", "p", true)) > 0);

    assert_eq!(session_header::HEADER_TITLE_MAX, 40);
    assert_eq!(SESSION_HEADER_HEIGHT, 50.0);
}

#[test]
fn session_header_controls_stay_visible_at_minimum_workspace_width() {
    // Reproduces the 1100 px window: 280 px sidebar + 312 px panel + 508 px workspace.
    // Original 23-char title plus a model/preset meta line.
    assert_header_layout_at_minimum_workspace(
        "Fix login redirect loop",
        "deepseek-v4.1-flash",
        "planner",
    );

    // Worst case: a full 40-char title plus a long meta line must still keep both icon buttons.
    let long_title = "Fix login redirect loop on 508 workspace";
    assert_eq!(long_title.chars().count(), session_header::HEADER_TITLE_MAX);
    let (workspace_width, _toggle, _close, _title, _meta) =
        assert_header_layout_at_minimum_workspace(
            long_title,
            "openai/gpt-5.4-codex-preview-super-long-model-name",
            "planner-with-a-very-long-preset-name",
        );
    assert_eq!(workspace_width, 508.0);
}

#[test]
fn session_header_meta_uses_not_set_and_omits_empty_preset() {
    assert_eq!(session_header::meta_text("", ""), i18n::context_not_set());
    assert_eq!(
        session_header::meta_text("  ", "planner"),
        format!(
            "{} · {} planner",
            i18n::context_not_set(),
            i18n::session_header_meta_preset()
        )
    );
    assert_eq!(
        session_header::meta_text("openai/gpt-test", ""),
        "openai/gpt-test"
    );
    assert_eq!(
        session_header::meta_text("openai/gpt-test", "planner"),
        format!(
            "openai/gpt-test · {} planner",
            i18n::session_header_meta_preset()
        )
    );
}

#[test]
fn context_panel_visibility_tracks_toggle_window_width_and_active_session() {
    let mut app = App::local(config_without_projects());
    assert!(app.context_panel_open());
    assert!(
        !app.context_panel_visible(),
        "panel is hidden while no session is active"
    );

    let _ = app.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert!(!app.context_panel_visible(), "still no active session");

    let id = open_local_session(&mut app, "/work/alpha");
    assert!(app.context_panel_open());
    assert!(
        app.context_panel_visible(),
        "wide window plus active session plus open preference shows the panel"
    );

    let _ = app.update(Message::ToggleContextPanel);
    assert!(!app.context_panel_open());
    assert!(!app.context_panel_visible());

    let _ = app.update(Message::ToggleContextPanel);
    assert!(app.context_panel_open());
    assert!(app.context_panel_visible());

    // Below the 1100 px threshold the panel auto-hides without resetting the preference.
    let _ = app.update(Message::WindowResized(iced::Size::new(1099.0, 900.0)));
    assert!(
        app.context_panel_open(),
        "narrow auto-hide must not reset context_panel_open"
    );
    assert!(!app.context_panel_visible());

    let _ = app.update(Message::WindowResized(iced::Size::new(1100.0, 900.0)));
    assert!(app.context_panel_open());
    assert!(
        app.context_panel_visible(),
        "1100 px is exactly the visible threshold"
    );

    // Toggling off and resizing back wide keeps the panel hidden: the preference wins.
    let _ = app.update(Message::WindowResized(iced::Size::new(900.0, 900.0)));
    let _ = app.update(Message::ToggleContextPanel);
    assert!(!app.context_panel_open());
    assert!(!app.context_panel_visible());
    let _ = app.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert!(!app.context_panel_open());
    assert!(!app.context_panel_visible());

    // Turning it back on with an active session makes it visible again.
    let _ = app.update(Message::ToggleContextPanel);
    assert!(app.context_panel_open());
    assert!(app.context_panel_visible());

    // Closing the last session hides the panel even while the preference stays open.
    let _ = app.update(Message::RequestCloseTab(id));
    assert!(app.session_tabs().active().is_none());
    assert!(app.context_panel_open());
    assert!(!app.context_panel_visible());
}

#[test]
fn grid_size_subtracts_header_always_and_panel_only_when_visible() {
    let mut app = App::local(config_without_projects());
    let header_only = console::grid_size(grid_width(1280.0, false), grid_height(800.0));
    assert_eq!(app.grid_size(), header_only);

    // No active session at a wide window: panel stays hidden, so only the header is subtracted.
    let _ = app.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert_eq!(
        app.grid_size(),
        console::grid_size(grid_width(1400.0, false), grid_height(900.0))
    );

    let mut wide = App::local(config_without_projects());
    let _ = open_local_session(&mut wide, "/work/alpha");
    let with_panel = console::grid_size(grid_width(1280.0, true), grid_height(800.0));
    assert_eq!(wide.grid_size(), with_panel);
    assert_ne!(
        with_panel, header_only,
        "visible panel must reduce the console width"
    );

    let _ = wide.update(Message::ToggleContextPanel);
    assert_eq!(
        wide.grid_size(),
        console::grid_size(grid_width(1280.0, false), grid_height(800.0))
    );
    let _ = wide.update(Message::ToggleContextPanel);

    let _ = wide.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert_eq!(
        wide.grid_size(),
        console::grid_size(grid_width(1400.0, true), grid_height(900.0))
    );

    // Narrow window hides the panel automatically; height still subtracts the session header.
    let _ = wide.update(Message::WindowResized(iced::Size::new(1099.0, 900.0)));
    assert_eq!(
        wide.grid_size(),
        console::grid_size(grid_width(1099.0, false), grid_height(900.0))
    );

    let _ = wide.update(Message::WindowResized(iced::Size::new(1100.0, 900.0)));
    assert_eq!(
        wide.grid_size(),
        console::grid_size(grid_width(1100.0, true), grid_height(900.0))
    );

    let _ = wide.update(Message::ToggleContextPanel);
    let _ = wide.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert_eq!(
        wide.grid_size(),
        console::grid_size(grid_width(1400.0, false), grid_height(900.0))
    );

    assert_eq!(SESSION_HEADER_HEIGHT, 50.0);
    assert_eq!(CONTEXT_PANEL_WIDTH, 312.0);
    assert_eq!(CONTEXT_PANEL_MIN_WINDOW_WIDTH, 1100.0);
}

#[test]
fn session_context_data_builder_matches_exact_fields() {
    let data = SessionContextData::from_fields(SessionContextFields {
        badge: StatusBadge::Error,
        model: "",
        preset: "planner",
        session_id: Some("sess-42"),
        directory: Some(Path::new("/home/user/work/hive")),
        console_connected: true,
        subscription: Some("opencode-go · deepseek-v4.1-flash".to_owned()),
        home: Some(Path::new("/home/user")),
    });
    assert_eq!(data.badge, StatusBadge::Error);
    assert_eq!(data.status_label, status_badge::label(StatusBadge::Error));
    assert_eq!(data.model, i18n::context_not_set());
    assert_eq!(data.preset, "planner");
    assert_eq!(data.session_id.as_deref(), Some("sess-42"));
    assert_eq!(data.directory.as_deref(), Some("~/work/hive"));
    assert!(data.console_connected);
    assert_eq!(
        data.subscription.as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );

    let bare = SessionContextData::from_fields(SessionContextFields {
        badge: StatusBadge::Idle,
        model: "  ",
        preset: "",
        session_id: None,
        directory: Some(Path::new("/home/user")),
        console_connected: false,
        subscription: None,
        home: Some(Path::new("/home/user")),
    });
    assert_eq!(bare.status_label, status_badge::label(StatusBadge::Idle));
    assert_eq!(bare.model, i18n::context_not_set());
    assert_eq!(bare.preset, i18n::context_not_set());
    assert_eq!(bare.session_id, None);
    assert_eq!(bare.directory.as_deref(), Some("~"));
    assert!(!bare.console_connected);
    assert_eq!(bare.subscription, None);

    assert_eq!(
        shorten_home(Path::new("/home/user2/work"), Some(Path::new("/home/user"))),
        "/home/user2/work"
    );
    assert_eq!(
        shorten_home(Path::new("/opt/data"), Some(Path::new("/home/user"))),
        "/opt/data"
    );
    assert_eq!(shorten_home(Path::new("/opt/data"), None), "/opt/data");

    // Action rows carry localized labels and the expected messages.
    let labels: Vec<&str> = ContextAction::ALL
        .iter()
        .map(|action| action.label())
        .collect();
    assert_eq!(
        labels,
        vec![
            i18n::context_action_new_session(),
            i18n::context_action_terminal(),
            i18n::context_action_history(),
            i18n::context_action_close_session(),
        ]
    );
    assert!(matches!(
        ContextAction::NewSession.message(Some("s")),
        Some(Message::NewSession)
    ));
    assert!(matches!(
        ContextAction::OpenTerminal.message(None),
        Some(Message::OpenTerminal)
    ));
    assert!(matches!(
        ContextAction::History.message(Some("s")),
        Some(Message::OpenHistory)
    ));
    match ContextAction::CloseSession.message(Some("sess-9")) {
        Some(Message::RequestCloseTab(id)) => assert_eq!(id, "sess-9"),
        other => panic!("unexpected close message: {other:?}"),
    }
    assert!(ContextAction::CloseSession.message(None).is_none());
}

#[test]
fn session_context_data_from_app_reflects_real_state() {
    let mut config = config_with_model("openai/gpt-test", "planner");
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    assert!(SessionContextData::from_app(&app).is_none());

    let project = "/work/hive-context-test";
    let id = open_local_session(&mut app, project);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let expected_directory = shorten_home(Path::new(project), home.as_deref());

    let data = SessionContextData::from_app(&app).expect("active session yields context data");
    assert_eq!(data.badge, StatusBadge::Created);
    assert_eq!(data.status_label, status_badge::label(StatusBadge::Created));
    assert_eq!(data.model, "openai/gpt-test");
    assert_eq!(data.preset, "planner");
    assert_eq!(data.session_id.as_deref(), Some(id.as_str()));
    assert_eq!(data.directory.as_deref(), Some(expected_directory.as_str()));
    assert!(!data.console_connected);
    assert_eq!(data.subscription, None);

    let _ = app.update(Message::SessionStateChanged {
        session_id: id.clone(),
        state: SessionState::Running,
    });
    let data = SessionContextData::from_app(&app).expect("active session yields context data");
    assert_eq!(data.badge, StatusBadge::Running);
    assert_eq!(data.status_label, status_badge::label(StatusBadge::Running));
}

fn copy_subs_fixtures(dir: &Path) {
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), dir.join(name)).expect("copy subs fixture");
    }
}

#[test]
fn context_panel_renders_real_state_and_disappears_when_hidden() {
    let agent_dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(agent_dir.path());

    let mut config = config_with_model("openai/gpt-test", "planner");
    config.general.project_roots = Vec::new();
    config.pi.agent_dir = agent_dir.path().display().to_string();
    let mut app = App::local(config);

    // Load subscription state from the local fixtures, then return to the workspace.
    let _ = app.update(Message::OpenSubs);
    let _ = app.update(Message::OpenWorkspace);

    let project = "/work/hive-context-test";
    let id = open_local_session(&mut app, project);
    let _ = app.update(Message::SessionStateChanged {
        session_id: id.clone(),
        state: SessionState::Running,
    });

    let data = SessionContextData::from_app(&app).expect("context data");
    assert_eq!(data.badge, StatusBadge::Running);
    assert_eq!(data.model, "openai/gpt-test");
    assert_eq!(data.preset, "planner");
    assert_eq!(data.session_id.as_deref(), Some(id.as_str()));
    assert_eq!(data.directory.as_deref(), Some(project));
    assert!(!data.console_connected);
    assert_eq!(
        data.subscription.as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );

    // Pure panel render: every row label/value and action label comes from real state.
    let panel_texts = rendered_texts(session_context::view(data.clone()));
    assert_contains(&panel_texts, &i18n::context_session_title().to_uppercase());
    assert_contains(&panel_texts, i18n::context_status_label());
    assert_contains(&panel_texts, &data.status_label);
    assert_contains(&panel_texts, i18n::context_model_label());
    assert_contains(&panel_texts, &data.model);
    assert_contains(&panel_texts, i18n::context_preset_label());
    assert_contains(&panel_texts, &data.preset);
    assert_contains(&panel_texts, i18n::context_session_id_label());
    assert_contains(&panel_texts, &id);
    assert_contains(&panel_texts, i18n::context_directory_label());
    assert_contains(&panel_texts, project);
    assert_contains(&panel_texts, i18n::context_console_label());
    assert_contains(&panel_texts, i18n::context_console_disconnected());
    assert_not_contains(&panel_texts, i18n::context_console_connected());
    assert_contains(&panel_texts, i18n::context_subscription_label());
    assert_contains(&panel_texts, "opencode-go · deepseek-v4.1-flash");
    assert_contains(&panel_texts, &i18n::context_actions_title().to_uppercase());
    for action in ContextAction::ALL {
        assert_contains(&panel_texts, action.label());
    }

    // Full app view at 1280 px shows the panel and the session header beside it.
    let nodes_with_panel = render_nodes(app.view());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::context_session_title().to_uppercase());
    assert_contains(&texts, i18n::context_status_label());
    assert_contains(&texts, &data.status_label);
    assert_contains(
        &texts,
        &session_header::meta_text("openai/gpt-test", "planner"),
    );
    assert_contains(&texts, &id);
    assert_contains(&texts, i18n::context_subscription_label());
    assert_contains(&texts, "opencode-go · deepseek-v4.1-flash");

    // Toggling the panel off removes it from the rendered tree; the header stays.
    let _ = app.update(Message::ToggleContextPanel);
    assert!(!app.context_panel_visible());
    let nodes_without_panel = render_nodes(app.view());
    assert!(
        nodes_without_panel < nodes_with_panel,
        "hiding the panel must remove nodes: hidden={nodes_without_panel}, shown={nodes_with_panel}"
    );
    let texts = rendered_texts(app.view());
    assert_not_contains(&texts, &i18n::context_session_title().to_uppercase());
    assert_not_contains(&texts, &i18n::context_actions_title().to_uppercase());
    assert_not_contains(&texts, i18n::context_status_label());
    assert_not_contains(&texts, i18n::context_directory_label());
    assert_not_contains(&texts, i18n::context_console_label());
    assert_not_contains(&texts, i18n::context_subscription_label());
    assert_contains(
        &texts,
        &session_header::meta_text("openai/gpt-test", "planner"),
    );
    assert_contains(&texts, &data.status_label);

    // Turning it back on at a narrow width keeps it hidden until the window is wide again.
    let _ = app.update(Message::ToggleContextPanel);
    assert!(app.context_panel_open());
    let _ = app.update(Message::WindowResized(iced::Size::new(1099.0, 900.0)));
    assert!(app.context_panel_open());
    assert!(!app.context_panel_visible());
    let texts = rendered_texts(app.view());
    assert_not_contains(&texts, &i18n::context_session_title().to_uppercase());
    assert_not_contains(&texts, i18n::context_status_label());

    let _ = app.update(Message::WindowResized(iced::Size::new(1400.0, 900.0)));
    assert!(app.context_panel_visible());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::context_session_title().to_uppercase());
    assert_contains(&texts, i18n::context_status_label());
}
