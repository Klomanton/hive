//! Wave U2b tests: Ctrl+K command palette view-model and app flow, Ctrl+/ shortcuts overlay.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::Config;
use hive_ui::app::{App, AppPage, Message};
use hive_ui::command_palette::{Command, CommandPalette, Entry, PaletteItem};
use hive_ui::i18n;
use hive_ui::select::SelectKind;
use hive_ui::style;
use hive_ui::views;
use hive_ui::views::command_palette as command_palette_view;
use iced::advanced::widget::operation::Scrollable as ScrollableOperation;
use iced::advanced::widget::{Id as WidgetId, Operation, Tree};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn render_nodes(element: iced::Element<'_, Message>) -> usize {
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn config_with_root(root: &Path) -> Config {
    Config {
        general: General {
            project_roots: vec![root.display().to_string()],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn git_repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
}

fn ctrl_char(ch: &str, code: Code) -> Message {
    let key = Key::Character(ch.into());
    Message::Keyboard(KeyEvent::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    })
}

fn named_key(named: Named, code: Code) -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(named),
        modified_key: Key::Named(named),
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

fn escape() -> Message {
    named_key(Named::Escape, Code::Escape)
}

// ---------------------------------------------------------------------------
// View-model unit tests
// ---------------------------------------------------------------------------

#[test]
fn view_model_filters_case_insensitively_and_keeps_selection_valid() {
    let entries = vec![
        Entry::new(PaletteItem::Command(Command::NewSession), "New session"),
        Entry::new(PaletteItem::Command(Command::OpenHistory), "Open history"),
        Entry::new(
            PaletteItem::Project(PathBuf::from("/work/alpha")),
            "Alpha Project",
        ),
        Entry::new(PaletteItem::Session("s-1".to_owned()), "Fix Login Bug"),
    ];
    let mut palette = CommandPalette::from_entries(entries);
    assert_eq!(palette.items().len(), 4);
    assert_eq!(palette.filtered().len(), 4);
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::NewSession))
    );

    palette.set_query("HISTORY".to_owned());
    let filtered = palette.filtered();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].label, "Open history");
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::OpenHistory))
    );

    palette.set_query("login".to_owned());
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Session("s-1".to_owned()))
    );

    palette.set_query("  ALPHA ".to_owned());
    assert_eq!(filtered_len(&palette), 1);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Project(PathBuf::from("/work/alpha")))
    );

    palette.set_query("no-such-entry".to_owned());
    assert_eq!(filtered_len(&palette), 0);
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(palette.submit(), None);
    palette.move_down();
    palette.move_up();
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(palette.submit(), None);

    palette.set_query(String::new());
    assert_eq!(filtered_len(&palette), 4);
    assert_eq!(palette.selected_index(), 0);
}

fn filtered_len(palette: &CommandPalette) -> usize {
    palette.filtered().len()
}

#[test]
fn view_model_selection_wraps_and_submit_returns_selected_item() {
    let entries = vec![
        Entry::new(PaletteItem::Command(Command::NewSession), "New session"),
        Entry::new(PaletteItem::Command(Command::OpenHistory), "Open history"),
        Entry::new(PaletteItem::Command(Command::OpenSubs), "Subscriptions"),
    ];
    let mut palette = CommandPalette::from_entries(entries);
    assert_eq!(palette.selected_index(), 0);

    // Up from the first row wraps to the last.
    palette.move_up();
    assert_eq!(palette.selected_index(), 2);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::OpenSubs))
    );

    // Down from the last row wraps to the first.
    palette.move_down();
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::NewSession))
    );

    palette.move_down();
    assert_eq!(palette.selected_index(), 1);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::OpenHistory))
    );

    // Changing the query resets selection to the first filtered row.
    palette.move_down();
    assert_eq!(palette.selected_index(), 2);
    palette.set_query("history".to_owned());
    assert_eq!(palette.selected_index(), 0);
    assert_eq!(
        palette.submit(),
        Some(PaletteItem::Command(Command::OpenHistory))
    );
    // A single filtered row keeps selection on itself when moving/wrapping.
    palette.move_up();
    palette.move_down();
    assert_eq!(palette.selected_index(), 0);
}

#[test]
fn view_model_context_contains_commands_projects_and_open_sessions() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let config = config_with_root(root.path());
    let projects = hive_ui::projects::ProjectList::scan(&config);
    let mut sessions = hive_ui::sessions::SessionTabs::new();
    sessions.open("s-1", alpha.clone(), "Session One");

    let palette = CommandPalette::new(&projects, &sessions);
    assert_eq!(Command::ALL.len(), 9);
    assert!(palette
        .items()
        .iter()
        .any(|entry| entry.item == PaletteItem::Command(Command::NewSession)));
    assert!(palette
        .items()
        .iter()
        .any(|entry| entry.item == PaletteItem::Command(Command::OpenProjectPalette)));
    assert!(palette.items().iter().any(|entry| {
        entry.item == PaletteItem::Project(alpha.clone()) && entry.label == "alpha"
    }));
    assert!(palette.items().iter().any(|entry| {
        entry.item == PaletteItem::Session("s-1".to_owned()) && entry.label == "Session One"
    }));
}

// ---------------------------------------------------------------------------
// App flow tests
// ---------------------------------------------------------------------------

#[test]
fn ctrl_k_opens_palette_and_escape_closes_it() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));
    assert!(!app.command_palette_open());
    assert!(!app.overlay_open());
    let base_nodes = render_nodes(app.view());

    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(app.command_palette_open());
    assert!(app.command_palette().is_some());
    assert!(app.overlay_open());
    let overlay_nodes = render_nodes(app.view());
    assert!(
        overlay_nodes > base_nodes,
        "command palette overlay must add structure: {overlay_nodes} vs base {base_nodes}"
    );
    let direct_nodes = render_nodes(views::command_palette::view(
        app.command_palette().expect("command palette"),
    ));
    assert!(
        direct_nodes > 1,
        "command palette view must render header, input and rows, got {direct_nodes} nodes"
    );

    let _ = app.update(escape());
    assert!(!app.command_palette_open());
    assert!(!app.overlay_open());
    assert_eq!(
        render_nodes(app.view()),
        base_nodes,
        "closing the overlay restores the base view tree"
    );

    // Reopen via the explicit message and close via the explicit message.
    let _ = app.update(Message::OpenCommandPalette);
    assert!(app.command_palette_open());
    assert!(render_nodes(app.view()) > base_nodes);
    let _ = app.update(Message::CloseCommandPalette);
    assert!(!app.command_palette_open());
    assert_eq!(render_nodes(app.view()), base_nodes);
}

#[test]
fn ctrl_k_does_not_stack_overlays_but_replaces_project_palette() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));

    // Ctrl+P project palette still opens; Ctrl+K closes it and opens the command palette.
    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert!(app.project_palette_open());
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(!app.project_palette_open());
    assert!(app.command_palette_open());
    let _ = app.update(escape());
    assert!(
        !app.project_palette_open(),
        "no stale project palette remains"
    );
    assert!(!app.command_palette_open());

    // The reverse order replaces the command palette with the project palette as well.
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(app.command_palette_open());
    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert!(app.project_palette_open());
    assert!(!app.command_palette_open());
    let _ = app.update(escape());
    assert!(!app.project_palette_open());
    assert!(!app.command_palette_open());
    assert!(!app.overlay_open());

    // Settings overlay blocks Ctrl+K.
    let _ = app.update(Message::OpenSettings);
    assert!(app.settings_open());
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(!app.command_palette_open());
    assert!(app.settings_open());
    let _ = app.update(Message::CloseSettings);

    // Folder picker blocks Ctrl+K.
    let _ = app.update(Message::BeginAddProject);
    assert!(app.folder_picker_open());
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(!app.command_palette_open());
    let _ = app.update(Message::CancelAddProject);

    // Searchable select blocks Ctrl+K (selects open on top of settings).
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsLanguage));
    assert!(app.select().is_some());
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(!app.command_palette_open());
    let _ = app.update(Message::CloseSelect);
    let _ = app.update(Message::CloseSettings);
    assert!(!app.overlay_open());
}

#[test]
fn palette_query_filters_commands_projects_and_sessions() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let beta = git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));
    let base_nodes = render_nodes(app.view());
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::NewSession);

    let _ = app.update(Message::OpenCommandPalette);
    let total = app
        .command_palette()
        .map(|palette| palette.filtered().len())
        .unwrap_or(0);
    assert!(total >= Command::ALL.len() + 2);
    let all_nodes = render_nodes(views::command_palette::view(
        app.command_palette().expect("palette"),
    ));
    assert!(
        render_nodes(app.view()) > base_nodes,
        "open palette must add nodes to the app view"
    );

    // Commands: localized label filter.
    let history_label = i18n::command_open_history().to_owned();
    let _ = app.update(Message::CommandPaletteQueryChanged(history_label));
    let command_nodes = render_nodes(views::command_palette::view(
        app.command_palette().expect("palette"),
    ));
    {
        let palette = app.command_palette().expect("palette");
        let filtered = palette.filtered();
        assert_eq!(filtered.len(), 1);
        assert_eq!(
            palette.submit(),
            Some(PaletteItem::Command(Command::OpenHistory))
        );
        assert_eq!(palette.query(), i18n::command_open_history());
    }

    // Projects: case-insensitive filter.
    let _ = app.update(Message::CommandPaletteQueryChanged("BETA".to_owned()));
    let project_nodes = render_nodes(views::command_palette::view(
        app.command_palette().expect("palette"),
    ));
    {
        let palette = app.command_palette().expect("palette");
        let filtered = palette.filtered();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].item, PaletteItem::Project(beta.clone()));
        assert_eq!(palette.submit(), Some(PaletteItem::Project(beta.clone())));
    }
    let _ = app.update(Message::CommandPaletteQueryChanged("alpha".to_owned()));
    assert_eq!(
        app.command_palette().and_then(CommandPalette::submit),
        Some(PaletteItem::Project(alpha.clone()))
    );

    // Open sessions: filter by session title.
    let first_title = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == "session-1")
        .map(|tab| tab.title.clone())
        .expect("first session title");
    let _ = app.update(Message::CommandPaletteQueryChanged(first_title));
    let session_nodes = render_nodes(views::command_palette::view(
        app.command_palette().expect("palette"),
    ));
    {
        let palette = app.command_palette().expect("palette");
        let filtered = palette.filtered();
        assert_eq!(filtered.len(), 1);
        assert_eq!(
            filtered[0].item,
            PaletteItem::Session("session-1".to_owned())
        );
        assert_eq!(
            palette.submit(),
            Some(PaletteItem::Session("session-1".to_owned()))
        );
    }

    // No matches renders an empty state and submits nothing.
    let _ = app.update(Message::CommandPaletteQueryChanged(
        "zzz-no-match".to_owned(),
    ));
    let palette = app.command_palette().expect("palette");
    assert!(palette.filtered().is_empty());
    assert_eq!(palette.submit(), None);
    let empty_nodes = render_nodes(views::command_palette::view(palette));
    assert!(
        empty_nodes > 1,
        "no-matches state must still render header, input and empty card"
    );
    assert!(
        all_nodes > command_nodes
            && command_nodes > empty_nodes
            && project_nodes > empty_nodes
            && session_nodes > empty_nodes,
        "matching command/project/session rows must add nodes over the empty state \
         (all={all_nodes}, command={command_nodes}, project={project_nodes}, \
          session={session_nodes}, empty={empty_nodes})"
    );
    assert!(
        render_nodes(app.view()) > base_nodes,
        "empty-state palette overlay still adds structure"
    );
}

#[test]
fn palette_enter_runs_selected_command() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));
    assert_eq!(app.page(), AppPage::Workspace);

    let _ = app.update(Message::OpenCommandPalette);
    let history_query = i18n::command_open_history().to_owned();
    let _ = app.update(Message::CommandPaletteQueryChanged(history_query));
    let _ = app.update(Message::CommandPaletteSubmit);
    assert_eq!(app.page(), AppPage::History);
    assert!(!app.command_palette_open());

    // Reopening resets the query and selection.
    let _ = app.update(Message::OpenCommandPalette);
    {
        let palette = app.command_palette().expect("palette");
        assert_eq!(palette.query(), "");
        assert_eq!(palette.selected_index(), 0);
    }
    let _ = app.update(Message::CloseCommandPalette);

    // Keyboard Enter on the palette input also submits.
    let _ = app.update(Message::OpenCommandPalette);
    let terminal_query = i18n::command_open_terminal().to_owned();
    let _ = app.update(Message::CommandPaletteQueryChanged(terminal_query));
    let _ = app.update(named_key(Named::Enter, Code::Enter));
    assert_eq!(app.page(), AppPage::Terminal);
    assert!(!app.command_palette_open());
}

#[test]
fn palette_click_selects_item_and_runs_command() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));

    let _ = app.update(Message::OpenCommandPalette);
    let settings_query = i18n::command_open_settings().to_owned();
    let _ = app.update(Message::CommandPaletteQueryChanged(settings_query));
    let _ = app.update(Message::CommandPaletteItemSelected(0));
    assert!(app.settings_open());
    assert!(!app.command_palette_open());
    let _ = app.update(Message::CloseSettings);

    // Out-of-range click is ignored and leaves the palette open.
    let _ = app.update(Message::OpenCommandPalette);
    let _ = app.update(Message::CommandPaletteQueryChanged(
        "zzz-no-match".to_owned(),
    ));
    let _ = app.update(Message::CommandPaletteItemSelected(99));
    assert!(app.command_palette_open());
}

#[test]
fn palette_arrow_keys_move_selection_and_wrap() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));
    let _ = app.update(Message::OpenCommandPalette);
    let count = app
        .command_palette()
        .map(|palette| palette.filtered().len())
        .unwrap_or(0);
    assert!(count > 2);

    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(0)
    );
    let _ = app.update(Message::CommandPaletteMoveUp);
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(count - 1)
    );
    let _ = app.update(Message::CommandPaletteMoveDown);
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(0)
    );
    let _ = app.update(Message::CommandPaletteMoveDown);
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(1)
    );

    // Keyboard arrow keys drive the same navigation while the palette is open.
    let _ = app.update(named_key(Named::ArrowDown, Code::ArrowDown));
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(2)
    );
    let _ = app.update(named_key(Named::ArrowUp, Code::ArrowUp));
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(1)
    );

    // Typing a query resets selection to the first match.
    let _ = app.update(Message::CommandPaletteQueryChanged("history".to_owned()));
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(0)
    );
    let _ = app.update(Message::CommandPaletteMoveUp);
    assert_eq!(
        app.command_palette().map(CommandPalette::selected_index),
        Some(0)
    );
}

#[test]
fn palette_project_and_session_items_select_targets() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let beta = git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));
    assert_eq!(app.selected_project(), Some(alpha.as_path()));
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::NewSession);
    assert_eq!(app.session_tabs().active(), Some("session-2"));

    // Click a project row.
    let _ = app.update(Message::OpenCommandPalette);
    let _ = app.update(Message::CommandPaletteQueryChanged("beta".to_owned()));
    let _ = app.update(Message::CommandPaletteItemSelected(0));
    assert_eq!(app.selected_project(), Some(beta.as_path()));
    assert!(!app.command_palette_open());

    // Enter a session row (switch back to session-1).
    let first_title = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == "session-1")
        .map(|tab| tab.title.clone())
        .expect("first session title");
    let _ = app.update(Message::OpenCommandPalette);
    let _ = app.update(Message::CommandPaletteQueryChanged(first_title));
    let _ = app.update(Message::CommandPaletteSubmit);
    assert!(!app.command_palette_open());
    assert_eq!(app.page(), AppPage::Workspace);
    assert_eq!(app.session_tabs().active(), Some("session-1"));
}

#[test]
fn palette_blocks_console_forwarding_via_overlay_open() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));
    assert!(!app.overlay_open());

    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::OpenCommandPalette);
    assert!(app.overlay_open());
    assert!(app.command_palette_open());
    let _ = app.update(Message::CloseCommandPalette);
    assert!(!app.overlay_open());
}

#[test]
fn ctrl_slash_toggles_shortcuts_overlay_and_escape_closes_it() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));
    assert!(!app.shortcuts_open());
    assert!(!app.overlay_open());
    let base_nodes = render_nodes(app.view());
    let shortcuts_nodes = render_nodes(views::shortcuts::view());
    assert!(
        shortcuts_nodes > 5,
        "shortcuts overlay view must render header, shortcut rows and footer"
    );

    let _ = app.update(ctrl_char("/", Code::Slash));
    assert!(app.shortcuts_open());
    assert!(app.overlay_open());
    let overlay_nodes = render_nodes(app.view());
    assert!(
        overlay_nodes > base_nodes,
        "shortcuts overlay must add structure: {overlay_nodes} vs base {base_nodes}"
    );

    // Esc closes the shortcuts overlay.
    let _ = app.update(escape());
    assert!(!app.shortcuts_open());
    assert!(!app.overlay_open());
    assert_eq!(render_nodes(app.view()), base_nodes);

    // Ctrl+/ toggles it closed as well.
    let _ = app.update(ctrl_char("/", Code::Slash));
    assert!(app.shortcuts_open());
    let _ = app.update(ctrl_char("/", Code::Slash));
    assert!(!app.shortcuts_open());

    // ToggleShortcuts message and overlay stacking guard.
    let _ = app.update(Message::ToggleShortcuts);
    assert!(app.shortcuts_open());
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert!(!app.command_palette_open());
    assert!(app.shortcuts_open());
    let _ = app.update(Message::ToggleShortcuts);
    assert!(!app.shortcuts_open());
}

#[test]
fn command_palette_shortcut_command_opens_shortcuts_overlay() {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    let mut app = App::local(config_with_root(root.path()));
    let _ = app.update(Message::OpenCommandPalette);
    let query = i18n::command_show_shortcuts().to_owned();
    let _ = app.update(Message::CommandPaletteQueryChanged(query));
    let _ = app.update(Message::CommandPaletteSubmit);
    assert!(!app.command_palette_open());
    assert!(app.shortcuts_open());
    assert!(app.overlay_open());
}

#[test]
fn project_palette_ctrl_p_still_works() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let beta = git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));

    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert!(app.project_palette_open());
    let _ = app.update(Message::PaletteFilterChanged("bet".to_owned()));
    let _ = app.update(Message::PaletteSubmit);
    assert_eq!(app.selected_project(), Some(beta.as_path()));
    assert!(!app.project_palette_open());

    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert!(app.project_palette_open());
    let _ = app.update(Message::PaletteProjectSelected(alpha.clone()));
    assert_eq!(app.selected_project(), Some(alpha.as_path()));
    assert!(!app.project_palette_open());

    let _ = app.update(ctrl_char("p", Code::KeyP));
    let _ = app.update(escape());
    assert!(!app.project_palette_open());
}

// ---------------------------------------------------------------------------
// Headless layout tests (command palette geometry)
// ---------------------------------------------------------------------------

/// Very long session label used to prove labels never squeeze the hint chip.
const LONG_SESSION_LABEL: &str = "Fix the extremely long session title that keeps going and going \
and must be clipped before the keyboard hint chip on the right side of the row";

/// Collects container bounds (with optional widget ids), scrollable bounds and text bounds from
/// a real headless iced layout pass.
#[derive(Default)]
struct PaletteLayoutProbe {
    containers: Vec<(Option<WidgetId>, iced::Rectangle)>,
    scrollables: Vec<iced::Rectangle>,
    texts: Vec<(String, iced::Rectangle)>,
}

impl Operation for PaletteLayoutProbe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&WidgetId>, bounds: iced::Rectangle) {
        self.containers.push((id.cloned(), bounds));
    }

    fn scrollable(
        &mut self,
        _id: Option<&WidgetId>,
        bounds: iced::Rectangle,
        _content_bounds: iced::Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn ScrollableOperation,
    ) {
        self.scrollables.push(bounds);
    }

    fn text(&mut self, _id: Option<&WidgetId>, bounds: iced::Rectangle, text: &str) {
        self.texts.push((text.to_owned(), bounds));
    }
}

fn probe_palette(palette: &CommandPalette, size: iced::Size) -> PaletteLayoutProbe {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            command_palette_view::view_with_viewport(palette, size.height),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut probe = PaletteLayoutProbe::default();
    interface.operate(&renderer, &mut probe);
    probe
}

/// Lays out and rasterises the palette headlessly, returning both the layout probe and pixels.
fn render_palette(
    palette: &CommandPalette,
    size: iced::Size,
    theme: &iced::Theme,
) -> (tiny_skia::Pixmap, PaletteLayoutProbe) {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            command_palette_view::view_with_viewport(palette, size.height),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut probe = PaletteLayoutProbe::default();
    interface.operate(&renderer, &mut probe);
    interface.draw(
        &mut renderer,
        theme,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );

    let width = size.width as u32;
    let height = size.height as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(width as f32, height as f32),
            )],
            iced::Color::WHITE,
        );
    }
    (pixmap, probe)
}

/// Collects the deduplicated, top-to-bottom row rectangles laid out inside the list `scroll`.
fn laid_out_rows(probe: &PaletteLayoutProbe, scroll: iced::Rectangle) -> Vec<iced::Rectangle> {
    let row_height = command_palette_view::ROW_HEIGHT;
    let row_width = scroll.width - command_palette_view::LIST_GUTTER;
    let mut rows: Vec<iced::Rectangle> = probe
        .containers
        .iter()
        .filter_map(|(id, bounds)| {
            if id.is_none()
                && (bounds.height - row_height).abs() < 0.01
                && (bounds.width - row_width).abs() < 0.5
            {
                Some(*bounds)
            } else {
                None
            }
        })
        .collect();
    rows.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
    rows.dedup_by(|a, b| (a.y - b.y).abs() < 0.01 && (a.x - b.x).abs() < 0.01);
    rows
}

fn container_with_id(probe: &PaletteLayoutProbe, id: &WidgetId) -> iced::Rectangle {
    probe
        .containers
        .iter()
        .find(|(container_id, _)| container_id.as_ref() == Some(id))
        .map(|(_, bounds)| *bounds)
        .unwrap_or_else(|| panic!("expected laid-out container {id:?}"))
}

fn text_bounds(probe: &PaletteLayoutProbe, expected: &str) -> iced::Rectangle {
    probe
        .texts
        .iter()
        .find(|(text, _)| text == expected)
        .map(|(_, bounds)| *bounds)
        .unwrap_or_else(|| panic!("expected laid-out text {expected:?}"))
}

/// Builds a palette with all commands, projects and sessions, including very long labels and
/// all four shortcut hint chips (Ctrl+K/Ctrl+N/Ctrl+/+Ctrl+P) inside the first visible rows.
fn palette_with_hints_and_long_labels() -> (CommandPalette, Vec<(usize, &'static str)>) {
    let long_project = format!(
        "{}-{}",
        "a-project-name-that-is-far-too-long-for-one-palette-row",
        "segment".repeat(20)
    );
    let entries = vec![
        Entry {
            item: PaletteItem::Session("long-session".to_owned()),
            label: LONG_SESSION_LABEL.to_owned(),
            hint: Some("Ctrl+K".to_owned()),
        },
        Entry::command(Command::NewSession),
        Entry::command(Command::ShowShortcuts),
        Entry::command(Command::OpenProjectPalette),
        Entry::command(Command::OpenHistory),
        Entry::command(Command::OpenSubs),
        Entry::command(Command::OpenModules),
        Entry::command(Command::OpenTerminal),
        Entry::command(Command::OpenSettings),
        Entry::command(Command::ToggleTheme),
        Entry::new(
            PaletteItem::Project(PathBuf::from("/work/very-long-project")),
            long_project,
        ),
        Entry::new(PaletteItem::Project(PathBuf::from("/work/alpha")), "alpha"),
        Entry::new(PaletteItem::Session("s-1".to_owned()), "Short session one"),
        Entry::new(
            PaletteItem::Session("s-2".to_owned()),
            "Another short session",
        ),
    ];
    let hints = vec![(0, "Ctrl+K"), (1, "Ctrl+N"), (2, "Ctrl+/"), (3, "Ctrl+P")];
    (CommandPalette::from_entries(entries), hints)
}

#[test]
fn list_height_snaps_to_whole_rows() {
    let space = style::SPACE_XS;
    let padding = 2.0 * command_palette_view::LIST_PADDING;
    let row_height = command_palette_view::ROW_HEIGHT;
    let max_rows = command_palette_view::MAX_VISIBLE_ROWS;

    assert_eq!(max_rows, 8);
    assert_eq!(
        command_palette_view::list_height_for(0),
        row_height + padding
    );
    assert_eq!(
        command_palette_view::list_height_for(1),
        row_height + padding
    );
    assert_eq!(
        command_palette_view::list_height_for(3),
        3.0 * row_height + 2.0 * space + padding
    );
    assert_eq!(
        command_palette_view::list_height_for(8),
        8.0 * row_height + 7.0 * space + padding
    );
    assert_eq!(
        command_palette_view::list_height_for(20),
        command_palette_view::list_height_for(max_rows)
    );
    assert!(
        command_palette_view::list_height_for(max_rows) <= 320.0,
        "max list height must stay around 320 px"
    );
    assert!(
        command_palette_view::list_height_for(max_rows) > 300.0,
        "eight whole rows should fill the max list height"
    );
    assert!(command_palette_view::empty_list_height() >= command_palette_view::list_height_for(0));

    for count in 0..=20 {
        let height = command_palette_view::list_height_for(count);
        let visible = count.clamp(1, max_rows) as f32;
        assert!(
            (height - (visible * row_height + (visible - 1.0) * space + padding)).abs() < 0.001,
            "list height for {count} rows must snap to whole rows: {height}"
        );
        assert!(height > 0.0 && height <= 320.0);
    }
}

#[test]
fn list_height_for_viewport_snaps_to_whole_rows_and_fits_viewport() {
    let row_height = command_palette_view::ROW_HEIGHT;
    let spacing = style::SPACE_XS;
    let padding = 2.0 * command_palette_view::LIST_PADDING;
    let max_rows = command_palette_view::MAX_VISIBLE_ROWS;

    // Short windows show fewer whole rows.
    assert_eq!(
        command_palette_view::list_height_for_viewport(20, 480.0),
        7.0 * row_height + 6.0 * spacing + padding
    );
    assert_eq!(
        command_palette_view::list_height_for_viewport(20, 499.0),
        7.0 * row_height + 6.0 * spacing + padding
    );
    assert_eq!(
        command_palette_view::list_height_for_viewport(20, 400.0),
        5.0 * row_height + 4.0 * spacing + padding
    );
    assert_eq!(
        command_palette_view::list_height_for_viewport(20, 800.0),
        command_palette_view::list_height_for(20)
    );
    assert_eq!(
        command_palette_view::list_height_for_viewport(3, 800.0),
        command_palette_view::list_height_for(3)
    );
    assert_eq!(
        command_palette_view::list_height_for_viewport(0, 800.0),
        command_palette_view::list_height_for(0)
    );

    for height in 138..=1200 {
        let viewport = height as f32;
        let min_list = row_height + 2.0 * command_palette_view::LIST_PADDING;
        let scrim = ((viewport
            - command_palette_view::PANEL_CHROME_HEIGHT
            - command_palette_view::LAYOUT_MARGIN
            - min_list)
            / 2.0)
            .clamp(0.0, command_palette_view::SCRIM_PADDING);
        for count in [0usize, 1, 3, 8, 20] {
            let list_height = command_palette_view::list_height_for_viewport(count, viewport);
            let rows = ((list_height - padding + spacing) / (row_height + spacing)).round();
            assert!(
                (1.0..=max_rows as f32).contains(&rows),
                "rows {rows} out of range at height {height} for {count} items"
            );
            assert!(
                (list_height - (rows * row_height + (rows - 1.0) * spacing + padding)).abs()
                    < 0.001,
                "list height {list_height} must be exact whole rows at height {height}"
            );
            assert!(
                2.0 * scrim + command_palette_view::PANEL_CHROME_HEIGHT + list_height
                    <= viewport + 0.001,
                "panel must fit at viewport height {height} for {count} items: \
                 list={list_height}, scrim={scrim}"
            );
        }

        let base_empty = command_palette_view::empty_list_height();
        let empty_scrim = ((viewport
            - command_palette_view::PANEL_CHROME_HEIGHT
            - command_palette_view::LAYOUT_MARGIN
            - base_empty)
            / 2.0)
            .clamp(0.0, command_palette_view::SCRIM_PADDING);
        let empty = command_palette_view::empty_list_height_for_viewport(viewport);
        assert!(empty > 0.0 && empty <= base_empty + 0.001);
        assert!(
            2.0 * empty_scrim + command_palette_view::PANEL_CHROME_HEIGHT + empty
                <= viewport + 0.001,
            "empty panel must fit at viewport height {height}: list={empty}, scrim={empty_scrim}"
        );
    }
}

#[test]
fn palette_rows_and_hint_chips_stay_inside_panel_and_gutter() {
    let (palette, hints) = palette_with_hints_and_long_labels();
    let item_count = palette.filtered().len();
    assert!(item_count >= 12, "fixture must have 10+ items");
    let row_height = command_palette_view::ROW_HEIGHT;
    let row_spacing = style::SPACE_XS;
    let list_padding = command_palette_view::LIST_PADDING;
    let scrim_padding = command_palette_view::SCRIM_PADDING;
    let scrollbar_width = command_palette_view::SCROLLBAR_WIDTH;
    let gutter = command_palette_view::LIST_GUTTER;
    assert!(
        scrollbar_width > 0.0,
        "scrollbar width must be positive: {scrollbar_width}"
    );
    assert!(
        gutter > scrollbar_width,
        "LIST_GUTTER ({gutter}) must reserve more than the scrollbar width ({scrollbar_width})"
    );

    for size in [
        iced::Size::new(900.0, 700.0),
        iced::Size::new(1280.0, 800.0),
    ] {
        let probe = probe_palette(&palette, size);
        assert_eq!(
            probe.scrollables.len(),
            1,
            "palette has one scrollable list"
        );
        let scroll = probe.scrollables[0];
        let expected_height =
            command_palette_view::list_height_for_viewport(item_count, size.height);
        assert_eq!(
            expected_height,
            command_palette_view::list_height_for(item_count),
            "tall windows keep the full max-row list height"
        );
        assert!(
            (scroll.height - expected_height).abs() < 0.01,
            "list height must equal list_height_for_viewport({item_count}, {}) = {expected_height}, got {}",
            size.height,
            scroll.height
        );

        let panel = container_with_id(&probe, &WidgetId::new(command_palette_view::PANEL_ID));
        assert!(
            panel.width > 0.0 && panel.width <= 560.0,
            "panel width {panel:?}"
        );
        assert!(
            panel.x >= 0.0
                && panel.y >= 0.0
                && panel.x + panel.width <= size.width
                && panel.y + panel.height <= size.height,
            "panel must stay inside the window at {size:?}: {panel:?}"
        );

        let inner_left = panel.x + style::SPACE_MD;
        let inner_right = panel.x + panel.width - style::SPACE_MD;
        assert!(scroll.x >= inner_left - 0.5 && scroll.x + scroll.width <= inner_right + 0.5);
        let row_width = scroll.width - gutter;
        assert!(row_width > 0.0);
        // The independent constraint: everything in a row must stay left of the scrollbar,
        // using SCROLLBAR_WIDTH (not LIST_GUTTER) so a zeroed gutter fails this test.
        let gutter_edge = scroll.x + scroll.width - scrollbar_width;
        assert!(
            (panel.y - scrim_padding).abs() < 0.01,
            "tall window keeps the full scrim padding: panel={panel:?}"
        );

        // Every row (buttons are 34 px-high, row-width containers inside the list) is exactly
        // ROW_HEIGHT tall, spaced by SPACE_XS and ends before the scrollbar gutter.
        let rows = laid_out_rows(&probe, scroll);
        assert_eq!(
            rows.len(),
            item_count,
            "expected one laid-out row per palette item, got {rows:?}"
        );
        for (index, row) in rows.iter().enumerate() {
            let expected_top = scroll.y + list_padding + index as f32 * (row_height + row_spacing);
            assert!(
                (row.y - expected_top).abs() < 0.5,
                "row {index} top must sit on the row grid: expected {expected_top}, got {row:?}"
            );
            assert!(
                row.x >= scroll.x - 0.5 && row.x + row.width <= gutter_edge + 0.5,
                "row {index} must end left of the scrollbar gutter ({gutter_edge}): {row:?}"
            );
        }

        // The selected accent bar is 3 px wide, 32 px high and fully inside the first row.
        let accent = probe
            .containers
            .iter()
            .find(|(id, bounds)| {
                id.is_none()
                    && (bounds.width - 3.0).abs() < 0.01
                    && (bounds.height - (row_height - 2.0)).abs() < 0.01
                    && bounds.y >= rows[0].y - 0.5
                    && bounds.y + bounds.height <= rows[0].y + row_height + 0.5
            })
            .map(|(_, bounds)| *bounds);
        let accent = accent.unwrap_or_else(|| {
            panic!(
                "expected the 3px accent bar inside the first row: {:?}",
                rows[0]
            )
        });
        assert!(
            accent.x >= rows[0].x - 0.5
                && accent.x + accent.width <= rows[0].x + rows[0].width + 0.5
                && accent.y >= rows[0].y - 0.5
                && accent.y + accent.height <= rows[0].y + row_height + 0.5,
            "accent bar must stay inside the selected row: accent={accent:?}, row={:?}",
            rows[0]
        );

        // Hint chips: non-zero bounds, complete rendered text, vertically inside their row and
        // horizontally left of the scrollbar gutter.
        for (index, hint) in &hints {
            let chip = container_with_id(&probe, &command_palette_view::hint_chip_id(*index));
            assert!(
                chip.width > 0.0 && chip.height > 0.0,
                "hint chip {hint:?} collapsed: {chip:?}"
            );
            assert!(
                chip.x >= scroll.x - 0.5 && chip.x + chip.width <= gutter_edge + 0.5,
                "hint chip {hint:?} must stay left of the scrollbar gutter ({gutter_edge}): {chip:?}"
            );
            let row_top = scroll.y + list_padding + *index as f32 * (row_height + row_spacing);
            assert!(
                chip.y >= row_top - 0.5 && chip.y + chip.height <= row_top + row_height + 0.5,
                "hint chip {hint:?} must stay inside its row: chip={chip:?}, row_top={row_top}"
            );
            let hint_text = text_bounds(&probe, hint);
            assert!(
                hint_text.width > 0.0 && hint_text.height > 0.0,
                "hint text {hint:?} collapsed: {hint_text:?}"
            );
            assert!(
                hint_text.x >= chip.x - 0.5
                    && hint_text.x + hint_text.width <= chip.x + chip.width + 0.5,
                "hint text {hint:?} must fit inside its chip: text={hint_text:?}, chip={chip:?}"
            );
        }

        // The very long session label must be clipped before the hint chip on the same row.
        let long_label = text_bounds(&probe, LONG_SESSION_LABEL);
        let long_chip = container_with_id(&probe, &command_palette_view::hint_chip_id(0));
        assert!(
            long_label.width > 0.0 && long_label.height > 0.0,
            "long label collapsed: {long_label:?}"
        );
        assert!(
            long_label.x + long_label.width <= long_chip.x + 0.5,
            "long label must clip before the hint chip: label={long_label:?}, chip={long_chip:?}"
        );
        assert!(
            long_label.height <= 20.0,
            "long label must stay single-line (<= 20 px, well below the ~33.8 px two-line \
             height): {long_label:?}"
        );

        // All complete hints are present in the rendered text.
        for expected in ["Ctrl+K", "Ctrl+N", "Ctrl+/", "Ctrl+P"] {
            let bounds = text_bounds(&probe, expected);
            assert!(
                bounds.width > 0.0,
                "complete hint {expected:?} must be rendered"
            );
        }
    }
}

#[test]
fn palette_layout_fits_short_windows() {
    let (palette, _hints) = palette_with_hints_and_long_labels();
    let item_count = palette.filtered().len();
    assert!(item_count >= 12, "fixture must have 10+ items");
    let row_height = command_palette_view::ROW_HEIGHT;
    let spacing = style::SPACE_XS;
    let list_padding = command_palette_view::LIST_PADDING;
    let max_rows = command_palette_view::MAX_VISIBLE_ROWS;

    for size in [
        iced::Size::new(640.0, 480.0),
        iced::Size::new(637.0, 499.0),
        iced::Size::new(500.0, 400.0),
        iced::Size::new(1280.0, 800.0),
    ] {
        let probe = probe_palette(&palette, size);
        assert_eq!(
            probe.scrollables.len(),
            1,
            "palette has one scrollable list at {size:?}"
        );
        let scroll = probe.scrollables[0];
        let expected = command_palette_view::list_height_for_viewport(item_count, size.height);
        assert!(
            (scroll.height - expected).abs() < 0.01,
            "list height at {size:?} must equal list_height_for_viewport({item_count}, {}): \
             expected {expected}, got {}",
            size.height,
            scroll.height
        );

        let exact_rows = (scroll.height - 2.0 * list_padding + spacing) / (row_height + spacing);
        let rounded = exact_rows.round();
        assert!(
            (exact_rows - rounded).abs() < 0.01,
            "scrollable height at {size:?} must snap to whole rows: {} (rows={exact_rows})",
            scroll.height
        );
        let visible_rows = rounded as usize;
        assert!(
            (1..=max_rows).contains(&visible_rows),
            "visible rows at {size:?} must be 1..={max_rows}, got {visible_rows}"
        );
        assert!(
            (scroll.height
                - (visible_rows as f32 * row_height
                    + (visible_rows as f32 - 1.0) * spacing
                    + 2.0 * list_padding))
                .abs()
                < 0.01,
            "scrollable height at {size:?} must be whole rows plus top/bottom padding: {}",
            scroll.height
        );

        let panel = container_with_id(&probe, &WidgetId::new(command_palette_view::PANEL_ID));
        assert!(
            panel.x >= 0.0
                && panel.y >= 0.0
                && panel.x + panel.width <= size.width + 0.01
                && panel.y + panel.height <= size.height + 0.01,
            "panel must fit inside the window at {size:?}: panel={panel:?}"
        );

        let rows = laid_out_rows(&probe, scroll);
        assert_eq!(
            rows.len(),
            item_count,
            "expected one laid-out row per item at {size:?}, got {}",
            rows.len()
        );
        let scroll_bottom = scroll.y + scroll.height;
        let mut fully_visible = 0usize;
        for (index, row) in rows.iter().enumerate() {
            let intersects = row.y < scroll_bottom - 0.01 && row.y + row.height > scroll.y + 0.01;
            if intersects {
                assert!(
                    row.y >= scroll.y - 0.01 && row.y + row.height <= scroll_bottom + 0.01,
                    "row {index} is partially cut off at {size:?}: row={row:?}, list={scroll:?}"
                );
                fully_visible += 1;
            } else if row.y > scroll.y - 0.01 {
                assert!(
                    row.y >= scroll_bottom - 0.01,
                    "row {index} peeks into the list viewport at {size:?}: \
                     row={row:?}, list={scroll:?}"
                );
            }
        }
        assert_eq!(
            fully_visible, visible_rows,
            "every row intersecting the viewport must be whole at {size:?}"
        );
        let last_visible = &rows[visible_rows - 1];
        assert!(
            last_visible.y + last_visible.height <= scroll_bottom - list_padding + 0.01,
            "last visible row must sit above the bottom padding at {size:?}: \
             row={last_visible:?}, list={scroll:?}"
        );
        if let Some(next) = rows.get(visible_rows) {
            assert!(
                next.y >= scroll_bottom - 0.01,
                "next row must not be partially visible at {size:?}: next={next:?}, list={scroll:?}"
            );
        }
    }
}

#[test]
fn long_label_glyphs_are_clipped_to_the_label_column() {
    // Repeating glyphs keep text right up to the clip edge, so removing `.clip(true)` from the
    // label container visibly spills glyph pixels into the gap before the hint chip.
    let spill_label = "M".repeat(160);
    let entries = vec![
        Entry {
            item: PaletteItem::Session("spill".to_owned()),
            label: spill_label.clone(),
            hint: Some("Ctrl+K".to_owned()),
        },
        Entry::command(Command::NewSession),
    ];
    let palette = CommandPalette::from_entries(entries);
    let size = iced::Size::new(900.0, 700.0);
    let (pixmap, probe) = render_palette(&palette, size, &iced::Theme::Dark);

    let label = text_bounds(&probe, &spill_label);
    let clip_container = probe
        .containers
        .iter()
        .find(|(id, bounds)| {
            id.is_none()
                && (bounds.x - label.x).abs() < 0.5
                && (bounds.y - label.y).abs() < 0.5
                && (bounds.width - label.width).abs() < 0.5
                && (bounds.height - label.height).abs() < 0.5
        })
        .map(|(_, bounds)| *bounds)
        .expect("label clip container must be laid out");
    let chip = container_with_id(&probe, &command_palette_view::hint_chip_id(0));
    let clip_right = clip_container.x + clip_container.width;
    let gap_left = clip_right.ceil() as u32 + 1;
    let gap_right = chip.x.floor() as u32;
    assert!(
        gap_right > gap_left + 2,
        "expected a visible gap between the label clip edge ({clip_container:?}) \
         and the hint chip ({chip:?})"
    );

    // Reference row background: inside the selected row, just above the label glyphs.
    let ref_y = label.y.floor() as u32 - 2;
    let reference = pixmap.pixel(gap_left, ref_y).expect("reference pixel");
    let background = (reference.red(), reference.green(), reference.blue());
    let y_start = label.y.floor() as u32;
    let y_end = (label.y + label.height).ceil() as u32;
    let mut leaked = Vec::new();
    for y in y_start..y_end {
        for x in gap_left..gap_right {
            let pixel = pixmap.pixel(x, y).expect("gap pixel");
            if (pixel.red(), pixel.green(), pixel.blue()) != background {
                leaked.push((x, y, pixel.red(), pixel.green(), pixel.blue()));
            }
        }
    }
    assert!(
        leaked.is_empty(),
        "label glyph pixels leaked into the gap between clip edge ({clip_right}) and \
         hint chip ({}) at {size:?}: first leaked pixels {leaked:?} (row background {background:?})",
        chip.x
    );
}

#[test]
fn empty_palette_keeps_its_card_height() {
    let mut palette = CommandPalette::from_entries(vec![Entry::command(Command::NewSession)]);
    palette.set_query("no-such-entry-at-all".to_owned());
    assert!(palette.filtered().is_empty());

    for size in [
        iced::Size::new(640.0, 480.0),
        iced::Size::new(637.0, 499.0),
        iced::Size::new(500.0, 400.0),
        iced::Size::new(500.0, 200.0),
        iced::Size::new(1280.0, 800.0),
    ] {
        let probe = probe_palette(&palette, size);
        assert_eq!(probe.scrollables.len(), 1);
        let scroll = probe.scrollables[0];
        let expected = command_palette_view::empty_list_height_for_viewport(size.height);
        assert!(
            (scroll.height - expected).abs() < 0.01,
            "empty list at {size:?} must keep card height: expected {expected}, got {}",
            scroll.height
        );
        assert!(
            scroll.height >= command_palette_view::list_height_for(0),
            "empty list must stay at least one row tall at {size:?}: {}",
            scroll.height
        );

        let card_text = text_bounds(&probe, i18n::command_palette_no_matches());
        assert!(card_text.width > 0.0 && card_text.height > 0.0);
        assert!(
            card_text.y >= scroll.y && card_text.y + card_text.height <= scroll.y + scroll.height,
            "empty-state card text must be fully inside the list at {size:?}: \
             text={card_text:?}, list={scroll:?}"
        );
        let panel = container_with_id(&probe, &WidgetId::new(command_palette_view::PANEL_ID));
        assert!(
            panel.x >= 0.0
                && panel.y >= 0.0
                && panel.x + panel.width <= size.width + 0.01
                && panel.y + panel.height <= size.height + 0.01,
            "empty palette panel must fit the window at {size:?}: {panel:?}"
        );
    }

    // The common window heights keep the full card height.
    for height in [400.0, 480.0, 499.0, 700.0, 800.0] {
        assert_eq!(
            command_palette_view::empty_list_height_for_viewport(height),
            command_palette_view::empty_list_height(),
            "empty card must keep its full height at {height}"
        );
    }
}
