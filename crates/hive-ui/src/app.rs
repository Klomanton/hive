//! Iced application state and update logic for the hive GUI (T8).
//!
//! The app is intentionally split into small modules: [`crate::theme`] owns theming,
//! [`crate::views`] renders the layout, [`crate::console`] owns the terminal emulator view-model
//! and [`crate::projects`] owns the project list. Sessions, history and shell terminal tabs live
//! in their own modules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hive_core::subs::{load_from_agent_dir, QuotaLog, SubsStatus};
use hive_core::{Config, Language, Paths, SessionState, SessionSummary, ThemePreset};
use hive_mod_api::{ActionResult, Filter, Item, ItemDetail, ModuleError};
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Subscription, Task, Theme};
use serde_json::{json, Value};

use crate::action_dialog::{ActionDialog, ActionDialogState};
use crate::client::{ClientError, ClientEvent, DaemonClient, EventSubscription, InputPump, Wake};
use crate::clipboard::{self, Clipboard, ClipboardContent, ClipboardError};
use crate::command_palette::{Command, CommandPalette, PaletteItem};
use crate::console::{self, ConsolePane};
use crate::folder_picker::FolderPicker;
use crate::headless::{pi_binary_available, shortcut_for, Action, KeyCombo};
use crate::history::HistoryView;
use crate::i18n;
use crate::modules::{ModuleTab, ModuleTabState};
use crate::projects::{ProjectEntry, ProjectList};
use crate::select::{SearchSelect, SelectKind, SelectOption};
use crate::sessions::{ProjectSessions, SessionTabs};
use crate::settings::SettingsDraft;
use crate::style;
use crate::subs::SubsView;
use crate::terminal::{TerminalTabId, TerminalTabs};
use crate::theme::{Appearance, ThemeState};
use crate::ui_state::{self, UiState};
use crate::updater::{self, InstallPhase, UpdateCheckResult, UpdateInstallEvent, UpdateState};
use crate::views;

/// Minimum delay between daemon reconnection attempts from the UI tick.
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// Sleep interval of the UI tick thread.
const TICK_INTERVAL: Duration = Duration::from_millis(50);
/// Minimum interval between delivered UI ticks (30 fps cap for daemon event bursts).
///
/// The first tick after an idle period is delivered immediately; notifications that arrive
/// while the interval has not elapsed yet are coalesced into one following tick.
const MIN_TICK_INTERVAL: Duration = Duration::from_millis(33);
/// Spacing between reconnect polls from the tick thread.
///
/// Slightly wider than [`CONNECT_RETRY_INTERVAL`]: the throttling gate in `try_connect` stamps
/// `last_connect_attempt` only after the tick is delivered, so polling at exactly the gate
/// interval would be rejected every other time and stretch reconnects to about two seconds.
const RECONNECT_POLL_INTERVAL: Duration = Duration::new(1, 50_000_000);
/// Width of the left projects sidebar in logical pixels.
///
/// Rendered breakdown: `views::projects` fixes the panel container width to exactly this value
/// and keeps all of its own padding inside that fixed width.
pub const SIDEBAR_WIDTH: f32 = 280.0;
/// Height of the topbar and its divider.
///
/// Rendered breakdown: 45 px topbar content (`TOOLBAR_HEIGHT - 1.0` in `views::topbar`) + 1 px
/// divider = 46 px.
pub const TOOLBAR_HEIGHT: f32 = 46.0;
/// Height of the session header above the workspace tab strip and its divider.
///
/// Rendered breakdown: 49 px header row (`SESSION_HEADER_HEIGHT - 1.0` centered in
/// `views::session_header`) + 1 px bottom divider = 50 px.
pub const SESSION_HEADER_HEIGHT: f32 = 50.0;
/// Width of the right-hand session context panel including its left divider.
///
/// Rendered breakdown: 1 px vertical divider (`style::divider` strip) + 311 px panel content
/// (`CONTEXT_PANEL_WIDTH - 1.0`) = 312 px; the panel reserves exactly this width when visible.
pub const CONTEXT_PANEL_WIDTH: f32 = 312.0;
/// Minimum window width at which the session context panel stays visible.
///
/// Rendered breakdown: 280 px sidebar (`SIDEBAR_WIDTH`) + 312 px context panel
/// (`CONTEXT_PANEL_WIDTH`) + 508 px workspace = 1100 px. A 508 px workspace is the minimum
/// usable one: the session header keeps room for the two 30 px icon buttons and a clipped
/// title/meta column inside its 16 px side padding, and the console still gets a usable grid.
/// At narrower widths the panel auto-hides without resetting the user's `context_panel_open`
/// preference, leaving the whole workspace width to the console.
pub const CONTEXT_PANEL_MIN_WINDOW_WIDTH: f32 = 1100.0;
/// Height of the session tab strip and its divider.
///
/// Rendered breakdown: 28 px scrollable tab row (`views::session_tabs`) + 8 px vertical
/// container padding (`[4.0, 8.0]`) + 1 px divider = 37 px.
pub const TAB_STRIP_HEIGHT: f32 = 37.0;
/// Height of the bottom status bar including its divider.
///
/// Rendered breakdown: 1 px divider + 27 px bar (`STATUS_BAR_HEIGHT - 1.0` centered in
/// `views::status_bar`) = 28 px.
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
/// Horizontal/vertical chrome around the workspace console in logical pixels.
///
/// The base layout column, the workspace container and the console canvas all render with
/// zero padding and zero spacing, so the terminal fills the remaining window area edge to
/// edge and there is no extra chrome to subtract beyond the frame bars above.
pub const WORKSPACE_CHROME: f32 = 0.0;

/// Content of one session workspace pane.
#[derive(Debug)]
pub struct PaneContent {
    pub project: Option<PathBuf>,
    pub title: String,
    pub session_id: Option<String>,
    pub console: Option<ConsolePane>,
}

/// Top-level page shown in the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPage {
    Workspace,
    History,
    Subs,
    Modules,
    Terminal,
}

/// Messages handled by the GUI.
#[derive(Debug, Clone)]
pub enum Message {
    Keyboard(iced::keyboard::Event),
    WindowFocusChanged(bool),
    WindowResized(iced::Size),
    BeginAddProject,
    CancelAddProject,
    FolderPickerPathChanged(String),
    FolderPickerPathSubmitted,
    FolderPickerNavigate(PathBuf),
    FolderPickerUp,
    FolderPickerConfirm,
    ProjectSelected(PathBuf),
    RemoveProject(PathBuf),
    SidebarSearchChanged(String),
    OpenProjectPalette,
    CloseProjectPalette,
    PaletteFilterChanged(String),
    PaletteProjectSelected(PathBuf),
    PaletteSubmit,
    OpenCommandPalette,
    CloseCommandPalette,
    CommandPaletteQueryChanged(String),
    CommandPaletteMoveUp,
    CommandPaletteMoveDown,
    CommandPaletteSubmit,
    CommandPaletteItemSelected(usize),
    ToggleShortcuts,
    ToggleDetails,
    ToggleTheme,
    ToggleContextPanel,
    LinkClicked(String),
    ActivateTab(String),
    RequestCloseTab(String),
    ConfirmCloseTab,
    CancelCloseTab,
    SessionStateChanged {
        session_id: String,
        state: SessionState,
    },
    NewSession,
    OpenWorkspace,
    OpenHistory,
    CloseHistory,
    OpenSubs,
    CloseSubs,
    RefreshSubs,
    OpenModules,
    CloseModules,
    RefreshModules,
    OpenTerminal,
    CloseTerminal,
    OpenSettings,
    CloseSettings,
    SettingsLanguageChanged(Language),
    SettingsThemePresetChanged(String),
    SettingsModelChanged(String),
    SettingsPresetChanged(String),
    SettingsConcurrencyChanged(String),
    SettingsSave,
    CheckUpdates,
    OpenUpdateDialog,
    CloseUpdateDialog,
    InstallUpdate,
    RestartApp,
    OpenSelect(SelectKind),
    SelectQueryChanged(String),
    SelectFirstMatch,
    SelectChosen(String),
    CloseSelect,
    TerminalOpenTab,
    TerminalActivateTab(TerminalTabId),
    TerminalCloseTab(TerminalTabId),
    TerminalInputChanged(String),
    TerminalSubmit,
    SelectModuleTab(String),
    ModuleQueryChanged(String),
    ModuleStateFilterChanged(String),
    ModuleLabelFilterChanged(String),
    ClearModuleFilters,
    OpenModuleItem {
        module: String,
        item: String,
    },
    RunModuleAgent {
        module: String,
        item: String,
    },
    ModuleActionSelected {
        module: String,
        item: String,
        action: String,
    },
    ActionDialogTextChanged {
        field: String,
        value: String,
    },
    ActionDialogSelect {
        field: String,
        index: usize,
    },
    ActionDialogPreview,
    ActionDialogConfirm,
    ActionDialogCancel,
    ActionDialogClose,
    HistorySearchChanged(String),
    HistoryProjectFilterChanged(Option<String>),
    HistoryStateFilterChanged(Option<SessionState>),
    ClearHistoryFilters,
    OpenHistoryEntry(String),
    ConsoleScroll(i32),
    ConsoleMouseWheel {
        col: u16,
        row: u16,
        up: bool,
    },
    ConsoleSelectionStart {
        row: u16,
        col: u16,
    },
    ConsoleSelectionUpdate {
        row: u16,
        col: u16,
    },
    ConsoleSelectionEnd,
    ConsoleCopied(Result<(), ClipboardError>),
    Tick,
}

/// Active connection to `hived` with its background event subscription and input pump.
struct DaemonConnection {
    client: DaemonClient,
    subscription: EventSubscription,
    input: InputPump,
}

/// Destination fixed when a clipboard paste is triggered, before the background read starts.
///
/// The result of the read is applied only if this target is still the active destination when
/// the result arrives in `tick()`; switching page, session or terminal tab meanwhile drops it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PasteTarget {
    /// Console of a specific agent session on the Workspace page.
    Console { session_id: String },
    /// Input field of a specific shell tab on the Terminal page.
    Terminal { tab_id: TerminalTabId },
}

/// Result of one background clipboard read together with the target captured at key press.
struct ClipboardReadResult {
    target: PasteTarget,
    result: Result<ClipboardContent, ClipboardError>,
}

/// Result of one background `subs.status` request; `request_id` discards stale responses.
struct SubsFetchResult {
    request_id: u64,
    result: Result<(SubsStatus, QuotaLog), ClientError>,
}

/// Result of one background module request; request ids discard stale responses.
enum ModuleFetchResult {
    List {
        request_id: u64,
        refresh: bool,
        result: Result<Value, ClientError>,
    },
    Items {
        request_id: u64,
        module: String,
        result: Result<Value, ClientError>,
    },
    Detail {
        request_id: u64,
        module: String,
        item: String,
        result: Result<Value, ClientError>,
    },
    Act {
        request_id: u64,
        dry_run: bool,
        result: Result<Value, ClientError>,
    },
}

#[derive(serde::Deserialize)]
struct ModuleListEntry {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default = "default_module_enabled")]
    enabled: bool,
}

fn default_module_enabled() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct ModuleItemsResponse {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    stale: bool,
    #[serde(default)]
    error: Option<String>,
}

/// Target module/item of the currently open action confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActionDialogContext {
    module: String,
    item: String,
}

/// Top-level GUI state.
pub struct App {
    config: Config,
    config_file: Option<PathBuf>,
    projects: ProjectList,
    selected_project: Option<PathBuf>,
    folder_picker: Option<FolderPicker>,
    settings: Option<SettingsDraft>,
    select: Option<SearchSelect>,
    update_api_base: String,
    update_state: UpdateState,
    update_dialog_open: bool,
    update_request_id: u64,
    update_tx: Sender<UpdateCheckResult>,
    update_rx: Receiver<UpdateCheckResult>,
    update_prefix: Option<PathBuf>,
    update_reload_manager: bool,
    update_result: Option<hive_update::CheckResult>,
    install_request_id: u64,
    install_tx: Sender<UpdateInstallEvent>,
    install_rx: Receiver<UpdateInstallEvent>,
    clipboard: Clipboard,
    clipboard_tx: Sender<ClipboardReadResult>,
    clipboard_rx: Receiver<ClipboardReadResult>,
    theme: ThemeState,
    session_tabs: SessionTabs,
    project_sessions: ProjectSessions,
    session_panes: BTreeMap<String, PaneContent>,
    next_session_seq: u64,
    pending_close: Option<String>,
    socket: Option<PathBuf>,
    focus_file: Option<PathBuf>,
    ui_state_file: Option<PathBuf>,
    pending_ui_state: Option<UiState>,
    suppress_ui_state_persist: bool,
    focused: bool,
    last_connect_attempt: Option<Instant>,
    daemon: Option<DaemonConnection>,
    window_size: iced::Size,
    status: Option<String>,
    error_details: Option<String>,
    details_open: bool,
    palette_open: bool,
    palette_filter: String,
    command_palette: Option<CommandPalette>,
    shortcuts_open: bool,
    sidebar_filter: String,
    context_panel_open: bool,
    pi_available: bool,
    page: AppPage,
    history: HistoryView,
    subs: SubsView,
    subs_refreshing: bool,
    subs_request_id: u64,
    subs_tx: Sender<SubsFetchResult>,
    subs_rx: Receiver<SubsFetchResult>,
    modules: Vec<ModuleTab>,
    active_module: Option<String>,
    module_detail: Option<ItemDetail>,
    module_detail_target: Option<(String, String)>,
    module_list_request_id: u64,
    module_item_request_id: u64,
    module_item_requests: BTreeMap<String, u64>,
    module_detail_request_id: u64,
    module_fetch_tx: Sender<ModuleFetchResult>,
    module_fetch_rx: Receiver<ModuleFetchResult>,
    action_dialog: Option<ActionDialog>,
    action_dialog_context: Option<ActionDialogContext>,
    action_dialog_request_id: u64,
    action_dialog_pending: bool,
    terminal_tabs: TerminalTabs,
    terminal_input: String,
    known_sessions: BTreeMap<String, SessionSummary>,
    tick_wake: Arc<Wake>,
    tick_poll: Arc<AtomicBool>,
    /// Session id of the active console shared with the daemon event reader thread.
    ///
    /// `session.output` of any other session is dropped in that thread without queueing or
    /// waking the UI; see [`crate::client::DaemonClient::subscribe_with_wake_and_active`].
    active_console_id: Arc<Mutex<Option<String>>>,
}

/// Parses a stored or submitted theme preset value; unknown values fall back to `Calm`.
fn parse_theme_preset(value: &str) -> ThemePreset {
    match value.trim().to_ascii_lowercase().as_str() {
        "neon" => ThemePreset::Neon,
        _ => ThemePreset::Calm,
    }
}

impl App {
    /// Boots the application from `~/.config/hive/config.toml` when present, falling back to the
    /// default configuration on any read or parse error. Connects to `hived` when it is running
    /// and falls back to local-only mode otherwise.
    pub fn new() -> Self {
        let paths = Paths::from_env().ok();
        let config = load_config(paths.as_ref());
        let theme_preset = config.general.theme_preset;
        let focus_file = paths
            .as_ref()
            .map(|paths| paths.state_dir.join("focus.json"));
        let ui_state_file = paths
            .as_ref()
            .map(|paths| ui_state::path_in_state_dir(&paths.state_dir));
        let config_file = paths.as_ref().map(|paths| paths.config_file.clone());
        let socket = paths.map(|paths| paths.socket_file);
        let mut app = Self::with_optional_socket_and_theme(
            socket,
            focus_file,
            ui_state_file,
            config,
            ThemeState::local_with_preset(theme_preset),
            config_file,
        );
        if let Some(prefix) = hive_update::user_prefix() {
            app.update_prefix = Some(prefix);
            app.update_reload_manager = true;
        }
        app.start_update_check();
        app
    }

    /// Creates the app for a specific daemon socket and configuration (used by tests).
    ///
    /// Uses the built-in theme without reading `$HOME` and never loads the real user config.
    pub fn with_socket(socket: PathBuf, config: Config) -> Self {
        let theme_preset = config.general.theme_preset;
        let paths = Paths::from_env().ok();
        let focus_file = paths
            .as_ref()
            .map(|paths| paths.state_dir.join("focus.json"));
        let ui_state_file = paths
            .as_ref()
            .map(|paths| ui_state::path_in_state_dir(&paths.state_dir));
        Self::with_optional_socket_and_theme(
            Some(socket),
            focus_file,
            ui_state_file,
            config,
            ThemeState::local_with_preset(theme_preset),
            None,
        )
    }

    /// Creates a purely local app that persists settings to `config_file` (used by tests): no
    /// daemon connection and no `$HOME` reads, but Settings saves are written to the given file.
    pub fn with_config_file(config: Config, config_file: PathBuf) -> Self {
        let theme_preset = config.general.theme_preset;
        Self::build(
            None,
            None,
            None,
            config,
            ThemeState::local_with_preset(theme_preset),
            Some(config_file),
        )
    }

    /// Creates a purely local app: no config/theme file reads, no daemon connection and no
    /// filesystem writes.
    pub fn local(config: Config) -> Self {
        let theme_preset = config.general.theme_preset;
        Self::build(
            None,
            None,
            None,
            config,
            ThemeState::local_with_preset(theme_preset),
            None,
        )
    }

    /// Overrides the update API base (tests point this at a local mock server).
    pub fn with_update_api_base(mut self, base: impl Into<String>) -> Self {
        self.update_api_base = base.into();
        self
    }

    /// Overrides the prefix updates are installed into (tests point this at a temp dir).
    pub fn with_update_prefix(mut self, prefix: impl Into<PathBuf>) -> Self {
        self.update_prefix = Some(prefix.into());
        self.update_reload_manager = false;
        self
    }

    /// Overrides the clipboard reader used by paste (tests inject a fake `wl-paste`).
    pub fn with_clipboard(mut self, clipboard: Clipboard) -> Self {
        self.clipboard = clipboard;
        self
    }

    fn with_optional_socket_and_theme(
        socket: Option<PathBuf>,
        focus_file: Option<PathBuf>,
        ui_state_file: Option<PathBuf>,
        config: Config,
        theme: ThemeState,
        config_file: Option<PathBuf>,
    ) -> Self {
        let mut app = Self::build(
            socket,
            focus_file,
            ui_state_file,
            config,
            theme,
            config_file,
        );
        app.try_connect();
        app
    }

    fn build(
        socket: Option<PathBuf>,
        focus_file: Option<PathBuf>,
        ui_state_file: Option<PathBuf>,
        config: Config,
        theme: ThemeState,
        config_file: Option<PathBuf>,
    ) -> Self {
        let pending_ui_state = ui_state_file.as_deref().and_then(ui_state::load);
        i18n::set_language(config.general.language);
        let projects = ProjectList::scan(&config);
        let pi_available = pi_binary_available(&config.pi.binary);
        let selected_project = projects.entries().first().map(|entry| entry.path.clone());
        let (subs_tx, subs_rx) = mpsc::channel();
        let (module_fetch_tx, module_fetch_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let (install_tx, install_rx) = mpsc::channel();
        let (clipboard_tx, clipboard_rx) = mpsc::channel();
        let tick_wake = Arc::new(Wake::new());
        let tick_poll = Arc::new(AtomicBool::new(socket.is_some()));
        let active_console_id = Arc::new(Mutex::new(None));
        Self {
            config,
            config_file,
            projects,
            selected_project,
            folder_picker: None,
            settings: None,
            select: None,
            update_api_base: updater::default_api_base(),
            update_state: UpdateState::Idle,
            update_dialog_open: false,
            update_request_id: 0,
            update_tx,
            update_rx,
            update_prefix: None,
            update_reload_manager: false,
            update_result: None,
            install_request_id: 0,
            install_tx,
            install_rx,
            clipboard: Clipboard::from_env(),
            clipboard_tx,
            clipboard_rx,
            theme,
            session_tabs: SessionTabs::new(),
            project_sessions: ProjectSessions::new(),
            session_panes: BTreeMap::new(),
            next_session_seq: 0,
            pending_close: None,
            socket,
            focus_file,
            ui_state_file,
            pending_ui_state,
            suppress_ui_state_persist: false,
            focused: false,
            last_connect_attempt: None,
            daemon: None,
            window_size: iced::Size::new(1280.0, 800.0),
            status: None,
            error_details: None,
            details_open: false,
            palette_open: false,
            palette_filter: String::new(),
            command_palette: None,
            shortcuts_open: false,
            sidebar_filter: String::new(),
            context_panel_open: true,
            pi_available,
            page: AppPage::Workspace,
            history: HistoryView::default(),
            subs: SubsView::from_status(&SubsStatus::default(), &QuotaLog::default(), 0),
            subs_refreshing: false,
            subs_request_id: 0,
            subs_tx,
            subs_rx,
            modules: Vec::new(),
            active_module: None,
            module_detail: None,
            module_detail_target: None,
            module_list_request_id: 0,
            module_item_request_id: 0,
            module_item_requests: BTreeMap::new(),
            module_detail_request_id: 0,
            module_fetch_tx,
            module_fetch_rx,
            action_dialog: None,
            action_dialog_context: None,
            action_dialog_request_id: 0,
            action_dialog_pending: false,
            terminal_tabs: TerminalTabs::new(),
            terminal_input: String::new(),
            known_sessions: BTreeMap::new(),
            tick_wake,
            tick_poll,
            active_console_id,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// One-line status shown for daemon availability and request errors.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Detailed error text kept alongside the human-readable status line (spec §12).
    pub fn error_details(&self) -> Option<&str> {
        self.error_details.as_deref()
    }

    /// Whether the error details toggle is expanded.
    pub fn details_open(&self) -> bool {
        self.details_open
    }

    /// Whether the configured pi binary resolves to an executable path.
    pub fn pi_available(&self) -> bool {
        self.pi_available
    }

    /// Whether the Ctrl+P project palette overlay is open.
    pub fn project_palette_open(&self) -> bool {
        self.palette_open
    }

    /// Whether the Ctrl+K command palette overlay is open.
    pub fn command_palette_open(&self) -> bool {
        self.command_palette.is_some()
    }

    /// Currently open command palette state, if any.
    pub fn command_palette(&self) -> Option<&CommandPalette> {
        self.command_palette.as_ref()
    }

    /// Whether the Ctrl+/ keyboard shortcuts help overlay is open.
    pub fn shortcuts_open(&self) -> bool {
        self.shortcuts_open
    }

    /// Whether the "Add project" folder picker overlay is open.
    pub fn folder_picker_open(&self) -> bool {
        self.folder_picker.is_some()
    }

    /// Currently open "Add project" folder picker, if any.
    pub fn folder_picker(&self) -> Option<&FolderPicker> {
        self.folder_picker.as_ref()
    }

    /// Whether the Settings overlay is open.
    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    /// Currently open Settings draft, if any.
    pub fn settings(&self) -> Option<&SettingsDraft> {
        self.settings.as_ref()
    }

    /// Currently open searchable select overlay, if any.
    pub fn select(&self) -> Option<&SearchSelect> {
        self.select.as_ref()
    }

    /// Current state of the background update check.
    pub fn update_state(&self) -> &UpdateState {
        &self.update_state
    }

    /// Whether the update-available dialog is open.
    pub fn update_dialog_open(&self) -> bool {
        self.update_dialog_open
    }

    /// Whether the GUI currently has a live connection to `hived`.
    pub fn daemon_connected(&self) -> bool {
        self.daemon.is_some()
    }

    /// Current sidebar project/session search filter text.
    pub fn sidebar_filter(&self) -> &str {
        &self.sidebar_filter
    }

    /// Whether the user preference for the right-hand session context panel is open.
    pub fn context_panel_open(&self) -> bool {
        self.context_panel_open
    }

    /// Whether the session context panel is actually rendered right now: the user preference is
    /// open, the window is at least [`CONTEXT_PANEL_MIN_WINDOW_WIDTH`] wide and a session is
    /// active.
    pub fn context_panel_visible(&self) -> bool {
        self.context_panel_open
            && self.window_size.width >= CONTEXT_PANEL_MIN_WINDOW_WIDTH
            && self.session_tabs.active().is_some()
    }

    /// Currently visible top-level page.
    pub fn page(&self) -> AppPage {
        self.page
    }

    /// History page view model (filters, search and loaded entries).
    pub fn history(&self) -> &HistoryView {
        &self.history
    }

    /// Subscriptions page view model (active/fallback, badges and red indicator).
    pub fn subs_view(&self) -> &SubsView {
        &self.subs
    }

    /// Whether a background `subs.status` request is currently in flight.
    pub fn subs_refreshing(&self) -> bool {
        self.subs_refreshing
    }

    /// Source-module tabs loaded from `modules.list` and `modules.items`.
    pub fn module_tabs(&self) -> &[ModuleTab] {
        &self.modules
    }

    /// Alias for [`App::module_tabs`].
    pub fn modules(&self) -> &[ModuleTab] {
        &self.modules
    }

    /// Identifier of the currently selected module tab, if any.
    pub fn active_module_id(&self) -> Option<&str> {
        self.active_module.as_deref()
    }

    /// Currently selected module tab, if any.
    pub fn active_module(&self) -> Option<&ModuleTab> {
        self.active_module
            .as_deref()
            .and_then(|id| self.modules.iter().find(|tab| tab.module_id == id))
    }

    /// Detail of the selected module item, if loaded.
    pub fn module_detail(&self) -> Option<&ItemDetail> {
        self.module_detail.as_ref()
    }

    /// Module/item pair the current detail belongs to.
    pub fn module_detail_target(&self) -> Option<(&str, &str)> {
        self.module_detail_target
            .as_ref()
            .map(|(module, item)| (module.as_str(), item.as_str()))
    }

    /// Open action confirmation dialog, if any.
    pub fn action_dialog(&self) -> Option<&ActionDialog> {
        self.action_dialog.as_ref()
    }

    /// Module/item pair targeted by the open action dialog, if any.
    pub fn action_dialog_context(&self) -> Option<(&str, &str)> {
        self.action_dialog_context
            .as_ref()
            .map(|context| (context.module.as_str(), context.item.as_str()))
    }

    /// True while a dry-run or confirmed action request is in flight.
    pub fn action_dialog_pending(&self) -> bool {
        self.action_dialog_pending
    }

    /// Shared wake handle notified by background threads when the UI tick is needed.
    ///
    /// Exposed so headless tests can observe whether a hidden session's output scheduled a
    /// tick without running an iced event loop.
    pub fn tick_wake_handle(&self) -> Arc<Wake> {
        Arc::clone(&self.tick_wake)
    }

    /// Currently active session console, if attached or created.
    pub fn active_console(&self) -> Option<&ConsolePane> {
        self.session_tabs
            .active()
            .and_then(|id| self.session_console(id))
    }

    /// Console of any open session, whether active or stashed.
    pub fn session_console(&self, session_id: &str) -> Option<&ConsolePane> {
        self.session_panes
            .get(session_id)
            .and_then(|pane| pane.console.as_ref())
    }

    fn session_console_mut(&mut self, session_id: &str) -> Option<&mut ConsolePane> {
        self.session_panes
            .get_mut(session_id)
            .and_then(|pane| pane.console.as_mut())
    }

    /// Active console, provided it is attached and its session is alive.
    fn active_live_console_mut(&mut self) -> Option<&mut ConsolePane> {
        let session_id = self.session_tabs.active()?.to_owned();
        let console = self.session_console_mut(&session_id)?;
        (console.attached && console.alive).then_some(console)
    }

    /// Clears mouse selections on all open consoles. Called whenever a modal overlay opens so a
    /// selection cannot stay highlighted (or be copied by a late release) behind the scrim.
    fn clear_console_selections(&mut self) {
        for pane in self.session_panes.values_mut() {
            if let Some(console) = pane.console.as_mut() {
                console.clear_selection();
            }
        }
    }

    /// Moves the active console history by `delta` lines (positive scrolls up into history).
    ///
    /// Scrolling changes which cells the screen shows, so any active selection is cleared.
    fn scroll_active_console(&mut self, delta: i32) {
        let Some(session_id) = self.session_tabs.active().map(str::to_owned) else {
            return;
        };
        let Some(console) = self.session_console_mut(&session_id) else {
            return;
        };
        if !console.attached {
            return;
        }
        match delta.cmp(&0) {
            std::cmp::Ordering::Greater => {
                console.clear_selection();
                console.scroll_up(delta.unsigned_abs() as usize);
            }
            std::cmp::Ordering::Less => {
                console.clear_selection();
                console.scroll_down(delta.unsigned_abs() as usize);
            }
            std::cmp::Ordering::Equal => {}
        }
    }

    /// Forwards a mouse wheel event to the active console's PTY when the child application has
    /// mouse reporting enabled. Local scrollback is left untouched; any selection is cleared
    /// because the child owns the wheel.
    fn forward_console_wheel(&mut self, col: u16, row: u16, up: bool) {
        let Some(session_id) = self.session_tabs.active().map(str::to_owned) else {
            return;
        };
        let Some(console) = self.session_console_mut(&session_id) else {
            return;
        };
        if !console.attached || !console.alive {
            return;
        }
        let Some(bytes) = console::encode_mouse_wheel(console.screen(), col, row, up) else {
            return;
        };
        console.clear_selection();
        if let Some(conn) = self.daemon.as_ref() {
            let _ = conn.input.enqueue(session_id, bytes);
        }
    }

    /// Title of the active session pane, or the selected project placeholder title.
    pub fn active_pane_title(&self) -> Option<&str> {
        if let Some(pane) = self
            .session_tabs
            .active()
            .and_then(|id| self.session_panes.get(id))
        {
            return Some(pane.title.as_str());
        }
        None
    }

    /// Currently selected project path as the workspace pane project.
    pub fn active_project(&self) -> Option<&std::path::Path> {
        self.session_tabs
            .active()
            .and_then(|id| self.session_panes.get(id))
            .and_then(|pane| pane.project.as_deref())
            .or(self.selected_project.as_deref())
    }

    /// Loaded project list.
    pub fn projects(&self) -> &ProjectList {
        &self.projects
    }

    /// Sidebar session groups keyed by project.
    pub fn project_sessions(&self) -> &ProjectSessions {
        &self.project_sessions
    }

    /// Currently selected project path.
    pub fn selected_project(&self) -> Option<&std::path::Path> {
        self.selected_project.as_deref()
    }

    /// Open session tabs and the active selection.
    pub fn session_tabs(&self) -> &SessionTabs {
        &self.session_tabs
    }

    /// Open terminal tabs and the active selection.
    pub fn terminal_tabs(&self) -> &TerminalTabs {
        &self.terminal_tabs
    }

    /// Console grid size (columns, rows) for the current window and frame layout.
    pub fn grid_size(&self) -> (u16, u16) {
        self.current_grid_size()
    }

    /// Current input of the terminal command field.
    pub fn terminal_input(&self) -> &str {
        &self.terminal_input
    }

    /// Handles one message, mutating state in place.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Keyboard(event) => {
                return self.handle_keyboard(event);
            }
            Message::WindowFocusChanged(focused) => {
                self.focused = focused;
                self.write_focus();
            }
            Message::WindowResized(size) => {
                self.handle_window_resized(size);
            }
            Message::BeginAddProject => {
                let start =
                    FolderPicker::default_start_dir(&self.config, self.selected_project.as_deref());
                self.close_all_overlays();
                self.folder_picker = Some(FolderPicker::open(start));
            }
            Message::CancelAddProject => {
                self.folder_picker = None;
            }
            Message::FolderPickerPathChanged(value) => {
                if let Some(picker) = &mut self.folder_picker {
                    picker.set_path_input(value);
                }
            }
            Message::FolderPickerPathSubmitted => {
                if let Some(picker) = &mut self.folder_picker {
                    picker.submit_path_input();
                }
            }
            Message::FolderPickerNavigate(path) => {
                if let Some(picker) = &mut self.folder_picker {
                    picker.navigate(&path);
                }
            }
            Message::FolderPickerUp => {
                if let Some(picker) = &mut self.folder_picker {
                    picker.up();
                }
            }
            Message::FolderPickerConfirm => {
                if let Some(picker) = self.folder_picker.take() {
                    let path = picker.current_dir().to_path_buf();
                    self.projects.add(path.clone());
                    self.selected_project = Some(path.clone());
                    self.add_project_to_daemon(&path);
                }
            }
            Message::ProjectSelected(path) => {
                self.select_project(path);
            }
            Message::OpenProjectPalette => {
                self.open_project_palette();
            }
            Message::CloseProjectPalette => {
                self.close_project_palette();
            }
            Message::PaletteFilterChanged(value) => {
                self.palette_filter = value;
            }
            Message::PaletteProjectSelected(path) => {
                self.select_project(path);
                self.close_project_palette();
            }
            Message::PaletteSubmit => {
                self.submit_project_palette();
            }
            Message::OpenCommandPalette => {
                return self.open_command_palette();
            }
            Message::CloseCommandPalette => {
                self.command_palette = None;
            }
            Message::CommandPaletteQueryChanged(value) => {
                if let Some(palette) = self.command_palette.as_mut() {
                    palette.set_query(value);
                }
            }
            Message::CommandPaletteMoveUp => {
                self.command_palette_move_up();
            }
            Message::CommandPaletteMoveDown => {
                self.command_palette_move_down();
            }
            Message::CommandPaletteSubmit => {
                self.submit_command_palette();
            }
            Message::CommandPaletteItemSelected(index) => {
                self.select_command_palette_item(index);
            }
            Message::ToggleShortcuts => {
                self.toggle_shortcuts();
            }
            Message::ToggleDetails => {
                if self.error_details.is_some() {
                    self.details_open = !self.details_open;
                }
            }
            Message::RemoveProject(path) => {
                self.remove_project(path);
            }
            Message::SidebarSearchChanged(value) => {
                self.sidebar_filter = value;
            }
            Message::ToggleTheme => {
                self.toggle_theme();
            }
            Message::ToggleContextPanel => {
                self.context_panel_open = !self.context_panel_open;
                self.sync_console_size();
            }
            Message::LinkClicked(url) => {
                self.handle_link(&url);
            }
            Message::ActivateTab(id) => {
                self.activate_tab(&id);
            }
            Message::RequestCloseTab(id) => {
                self.request_close_tab(id);
            }
            Message::ConfirmCloseTab => {
                if let Some(id) = self.pending_close.take() {
                    self.close_tab_now(&id);
                }
            }
            Message::CancelCloseTab => {
                self.pending_close = None;
            }
            Message::SessionStateChanged { session_id, state } => {
                self.apply_session_state(&session_id, state);
            }
            Message::NewSession => {
                self.open_new_session();
            }
            Message::OpenWorkspace => {
                self.page = AppPage::Workspace;
            }
            Message::OpenHistory => {
                self.open_history();
            }
            Message::CloseHistory => {
                self.close_history();
            }
            Message::OpenSubs => {
                self.open_subs();
            }
            Message::CloseSubs => {
                self.close_subs();
            }
            Message::RefreshSubs => {
                self.refresh_subs();
            }
            Message::OpenModules => {
                self.open_modules();
            }
            Message::CloseModules => {
                self.close_modules();
            }
            Message::RefreshModules => {
                self.refresh_modules();
            }
            Message::OpenTerminal => {
                self.open_terminal();
            }
            Message::CloseTerminal => {
                self.close_terminal();
            }
            Message::TerminalOpenTab => {
                self.open_terminal_tab();
            }
            Message::TerminalActivateTab(id) => {
                self.terminal_tabs.activate(id);
            }
            Message::TerminalCloseTab(id) => {
                self.terminal_tabs.close(id);
                if self.terminal_tabs.tab_count() == 0 {
                    self.terminal_input.clear();
                }
            }
            Message::TerminalInputChanged(value) => {
                self.terminal_input = value;
            }
            Message::TerminalSubmit => {
                self.submit_terminal_input();
            }
            Message::OpenSettings => {
                if !(self.update_dialog_open && self.install_in_progress()) {
                    self.open_settings();
                }
            }
            Message::CloseSettings => {
                self.settings = None;
            }
            Message::SettingsLanguageChanged(language) => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_language(language);
                }
            }
            Message::SettingsThemePresetChanged(value) => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_theme_preset(parse_theme_preset(&value));
                }
            }
            Message::SettingsModelChanged(value) => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_default_model(value);
                }
            }
            Message::SettingsPresetChanged(value) => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_default_preset(value);
                }
            }
            Message::SettingsConcurrencyChanged(value) => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_max_concurrent_sessions(value);
                }
            }
            Message::SettingsSave => {
                self.save_settings();
            }
            Message::CheckUpdates => {
                self.start_update_check();
            }
            Message::OpenUpdateDialog => {
                self.open_update_dialog();
            }
            Message::CloseUpdateDialog => {
                if !self.install_in_progress() {
                    self.update_dialog_open = false;
                }
            }
            Message::InstallUpdate => {
                self.install_update();
            }
            Message::RestartApp => {
                self.restart_app();
            }
            Message::OpenSelect(kind) => {
                self.open_select(kind);
                return iced::widget::operation::focus(views::select::search_input_id());
            }
            Message::SelectQueryChanged(query) => {
                if let Some(select) = self.select.as_mut() {
                    select.set_query(query);
                }
            }
            Message::SelectFirstMatch => {
                self.select_first_match();
            }
            Message::SelectChosen(value) => {
                self.select_chosen(&value);
            }
            Message::CloseSelect => {
                self.select = None;
            }
            Message::SelectModuleTab(id) => {
                self.select_module_tab(&id);
            }
            Message::ModuleQueryChanged(value) => {
                if let Some(tab) = self.active_module_tab_mut() {
                    tab.query = non_empty_filter(value);
                }
            }
            Message::ModuleStateFilterChanged(value) => {
                if let Some(tab) = self.active_module_tab_mut() {
                    tab.state_filter = non_empty_filter(value);
                }
            }
            Message::ModuleLabelFilterChanged(value) => {
                if let Some(tab) = self.active_module_tab_mut() {
                    tab.label_filter = non_empty_filter(value);
                }
            }
            Message::ClearModuleFilters => {
                if let Some(tab) = self.active_module_tab_mut() {
                    tab.query = None;
                    tab.state_filter = None;
                    tab.label_filter = None;
                }
            }
            Message::OpenModuleItem { module, item } => {
                self.open_module_item(&module, &item);
            }
            Message::RunModuleAgent { module, item } => {
                self.run_module_agent(&module, &item);
            }
            Message::ModuleActionSelected {
                module,
                item,
                action,
            } => {
                self.select_module_action(&module, &item, &action);
            }
            Message::ActionDialogTextChanged { field, value } => {
                if let Some(dialog) = self.action_dialog.as_mut() {
                    let _ = dialog.set_text(&field, value);
                }
            }
            Message::ActionDialogSelect { field, index } => {
                if let Some(dialog) = self.action_dialog.as_mut() {
                    let _ = dialog.select(&field, index);
                }
            }
            Message::ActionDialogPreview => {
                self.preview_action_dialog();
            }
            Message::ActionDialogConfirm => {
                self.confirm_action_dialog();
            }
            Message::ActionDialogCancel => {
                self.cancel_action_dialog();
            }
            Message::ActionDialogClose => {
                self.close_action_dialog();
            }
            Message::HistorySearchChanged(query) => {
                self.history.search(&query);
            }
            Message::HistoryProjectFilterChanged(project) => {
                self.history.filter_by_project(project.as_deref());
            }
            Message::HistoryStateFilterChanged(state) => {
                self.history.filter_by_state(state);
            }
            Message::ClearHistoryFilters => {
                self.history.search("");
                self.history.filter_by_project(None);
                self.history.filter_by_state(None);
            }
            Message::OpenHistoryEntry(id) => {
                self.open_history_entry(&id);
            }
            Message::ConsoleScroll(delta) => {
                // A modal scrim must swallow pointer input: the hidden console behind an open
                // overlay must not scroll its history either.
                if !self.overlay_open() {
                    self.scroll_active_console(delta);
                }
            }
            Message::ConsoleMouseWheel { col, row, up } => {
                // A modal scrim must swallow pointer input: never forward a wheel report to the
                // console behind an open overlay.
                if !self.overlay_open() {
                    self.forward_console_wheel(col, row, up);
                }
            }
            Message::ConsoleSelectionStart { row, col } => {
                if !self.overlay_open() {
                    if let Some(console) = self.active_live_console_mut() {
                        console.begin_selection(row, col);
                    }
                }
            }
            Message::ConsoleSelectionUpdate { row, col } => {
                if !self.overlay_open() {
                    if let Some(console) = self.active_live_console_mut() {
                        console.update_selection(row, col);
                    }
                }
            }
            Message::ConsoleSelectionEnd => {
                if self.overlay_open() {
                    return Task::none();
                }
                let Some(console) = self.active_live_console_mut() else {
                    return Task::none();
                };
                // The drag is over: live output may clear the selection again.
                console.end_selection();
                // A single click (anchor == focus) leaves no highlight behind.
                if console
                    .selection()
                    .is_some_and(|selection| selection.anchor == selection.focus)
                {
                    console.clear_selection();
                    return Task::none();
                }
                // Keep a non-empty highlight painted after a copy; only its text is read here.
                let Some(text) = console.selection_text() else {
                    return Task::none();
                };
                let clipboard = self.clipboard.clone();
                return Task::perform(
                    async move { clipboard.write_text(&text) },
                    Message::ConsoleCopied,
                );
            }
            Message::ConsoleCopied(result) => {
                if let Err(err) = result {
                    let status = match err {
                        ClipboardError::Unavailable => i18n::clipboard_write_unavailable(),
                        ClipboardError::Timeout => i18n::clipboard_write_timeout(),
                        ClipboardError::Failed => i18n::clipboard_write_failed(),
                    };
                    self.set_plain_status(status.to_owned());
                }
            }
            Message::Tick => {
                self.tick();
            }
        }
        Task::none()
    }

    /// Renders the complete application view tree.
    pub fn view(&self) -> Element<'_, Message> {
        let topbar = views::topbar::view(
            self.page,
            self.appearance() == Appearance::Light,
            self.update_state.available_latest(),
        );

        let body: Element<'_, Message> = match self.page {
            AppPage::Workspace => {
                let sidebar = views::projects::view_full(
                    &self.projects,
                    self.selected_project.as_deref(),
                    Some(&self.project_sessions),
                    self.session_tabs.active(),
                    &self.sidebar_filter,
                );
                let workspace = container(self.workspace_view())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(0)
                    .style(|theme: &Theme| container::Style {
                        background: Some(style::tokens(theme).bg.into()),
                        ..container::Style::default()
                    });
                let mut layout = row![sidebar, workspace].height(Length::Fill).spacing(0);
                if self.context_panel_visible() {
                    if let Some(context) =
                        views::session_context::SessionContextData::from_app(self)
                    {
                        layout = layout.push(views::session_context::view(context));
                    }
                }
                layout.into()
            }
            AppPage::History => views::history::view_with_details(
                &self.history,
                self.status.as_deref(),
                self.error_details.as_deref(),
                self.details_open,
            ),
            AppPage::Subs => views::subs::view_with_status_and_refresh(
                &self.subs,
                self.status.as_deref(),
                self.error_details.as_deref(),
                self.details_open,
                self.subs_refreshing,
            ),
            AppPage::Modules => views::modules::view_tabs(
                &self.modules,
                self.active_module.as_deref(),
                self.status.as_deref(),
                self.error_details.as_deref(),
                self.details_open,
                self.module_detail.as_ref(),
            ),
            AppPage::Terminal => views::terminal::view_with_status(
                &self.terminal_tabs,
                &self.terminal_input,
                self.status.as_deref(),
                self.error_details.as_deref(),
                self.details_open,
            ),
        };

        let base: Element<'_, Message> = {
            let mut layout = column![topbar].spacing(0);
            if !self.pi_available {
                layout = layout.push(
                    container(
                        text(i18n::empty_no_pi())
                            .size(style::TEXT_CAPTION)
                            .style(style::text_muted),
                    )
                    .padding(6)
                    .width(Length::Fill)
                    .style(style::card),
                );
            }
            layout = layout.push(body);
            layout = layout.push(views::status_bar::view(self.daemon_connected()));
            container(layout)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|theme: &Theme| container::Style {
                    background: Some(style::tokens(theme).bg.into()),
                    ..container::Style::default()
                })
                .into()
        };

        let mut root: Element<'_, Message> = if self.palette_open {
            let overlay = views::palette::view(
                &self.projects,
                self.selected_project.as_deref(),
                &self.palette_filter,
            );
            iced::widget::stack![base, overlay].into()
        } else {
            base
        };

        if self.shortcuts_open {
            root = iced::widget::stack![root, views::shortcuts::view()].into();
        }

        if let Some(palette) = &self.command_palette {
            root = iced::widget::stack![
                root,
                views::command_palette::view_with_viewport(palette, self.window_size.height)
            ]
            .into();
        }

        if let Some(picker) = &self.folder_picker {
            root = iced::widget::stack![root, views::folder_picker::view(picker)].into();
        }

        if let Some(dialog) = self.action_dialog.as_ref() {
            let overlay = views::action_dialog::view(dialog);
            root = iced::widget::stack![root, overlay].into();
        }

        if self.update_dialog_open
            && matches!(
                self.update_state,
                UpdateState::Available { .. }
                    | UpdateState::Installing { .. }
                    | UpdateState::Installed { .. }
                    | UpdateState::InstallFailed { .. }
            )
        {
            root =
                iced::widget::stack![root, views::update_dialog::view(&self.update_state)].into();
        }

        if let Some(settings) = self.settings.as_ref() {
            let overlay = views::settings::view(settings, &self.update_state);
            root = iced::widget::stack![root, overlay].into();
        }

        if let Some(select) = &self.select {
            root = iced::widget::stack![root, views::select::view(select)].into();
        }
        root
    }

    /// Returns the cached active Iced theme without touching the filesystem.
    pub fn theme(&self) -> Theme {
        self.theme.theme()
    }

    /// Current light or dark appearance.
    pub fn appearance(&self) -> Appearance {
        self.theme.appearance()
    }

    /// Window title.
    pub fn title(&self) -> String {
        i18n::app_title().to_owned()
    }

    /// Subscribes to keyboard shortcuts, window focus/resize changes and periodic event draining.
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch(vec![
            iced::keyboard::listen().map(Message::Keyboard),
            iced::event::listen_with(|event, _status, _window| match event {
                iced::Event::Window(iced::window::Event::Focused) => {
                    Some(Message::WindowFocusChanged(true))
                }
                iced::Event::Window(iced::window::Event::Unfocused) => {
                    Some(Message::WindowFocusChanged(false))
                }
                iced::Event::Window(iced::window::Event::Resized(size)) => {
                    Some(Message::WindowResized(size))
                }
                _ => None,
            }),
            Subscription::run_with(
                TickKey {
                    wake: self.tick_wake.clone(),
                    poll: self.tick_poll.clone(),
                },
                tick_stream,
            ),
        ])
    }

    fn workspace_view(&self) -> Element<'_, Message> {
        let header = views::session_header::view(
            &self.session_tabs,
            &self.config.general.default_model,
            &self.config.general.default_preset,
            self.context_panel_open,
        );
        let mut workspace = column![header, views::session_tabs::view(&self.session_tabs)]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill);

        if let Some(status) = &self.status {
            workspace = workspace.push(
                container(views::status::view(
                    status,
                    self.error_details.as_deref(),
                    self.details_open,
                ))
                .width(Length::Fill)
                .padding([2, 6]),
            );
        }

        if let Some(id) = &self.pending_close {
            let title = self
                .session_tabs
                .tabs()
                .iter()
                .find(|tab| &tab.id == id)
                .map(|tab| tab.title.as_str())
                .unwrap_or(i18n::close_confirmation());
            let prompt = row![
                text(format!("{}: {title}", i18n::close_confirmation()))
                    .size(style::TEXT_SECONDARY),
                button(text(i18n::close_confirm()).size(style::TEXT_BODY))
                    .on_press(Message::ConfirmCloseTab)
                    .padding([3, 8])
                    .style(style::primary_button),
                button(text(i18n::cancel()).size(style::TEXT_BODY))
                    .on_press(Message::CancelCloseTab)
                    .padding([3, 8])
                    .style(style::ghost_button),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            workspace = workspace.push(
                container(prompt)
                    .width(Length::Fill)
                    .padding([4, 6])
                    .style(style::card),
            );
        }

        let body: Element<'_, Message> = if let Some(console) = self.active_console() {
            views::console::view(console)
        } else if self.session_tabs.active().is_some() {
            views::console::disconnected()
        } else {
            views::console::placeholder()
        };
        workspace
            .push(container(body).width(Length::Fill).height(Length::Fill))
            .into()
    }

    fn handle_shortcut(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::NewSession => {
                self.open_new_session();
            }
            Action::ProjectPalette => {
                self.open_project_palette();
            }
            Action::CommandPalette => {
                return self.open_command_palette();
            }
            Action::ShortcutsHelp => {
                self.toggle_shortcuts();
            }
            Action::NextTab => {
                self.activate_next_tab();
            }
            Action::CloseTab => {
                if let Some(id) = self.session_tabs.active().map(str::to_owned) {
                    self.request_close_tab(id);
                }
            }
            Action::CloseDialog => {
                if self.close_topmost_overlay() {
                    return Task::none();
                }
                if matches!(
                    self.page,
                    AppPage::History | AppPage::Subs | AppPage::Modules | AppPage::Terminal
                ) {
                    self.page = AppPage::Workspace;
                }
                self.folder_picker = None;
                self.settings = None;
                if !self.install_in_progress() {
                    self.update_dialog_open = false;
                }
                self.pending_close = None;
                self.close_project_palette();
            }
        }
        Task::none()
    }

    /// Whether any modal/dialog overlay (palettes, shortcuts help, dialogs) is open.
    pub fn overlay_open(&self) -> bool {
        self.palette_open
            || self.command_palette.is_some()
            || self.shortcuts_open
            || self.action_dialog.is_some()
            || self.folder_picker.is_some()
            || self.settings.is_some()
            || self.update_dialog_open
            || self.select.is_some()
            || self.pending_close.is_some()
    }

    fn handle_keyboard(&mut self, event: iced::keyboard::Event) -> Task<Message> {
        if !self.overlay_open()
            && matches!(self.page, AppPage::Workspace | AppPage::Terminal)
            && paste_shortcut(&event)
        {
            let repeat = matches!(
                &event,
                iced::keyboard::Event::KeyPressed { repeat: true, .. }
            );
            if !repeat {
                self.start_clipboard_paste();
            }
            return Task::none();
        }
        if let Some(action) = raw_shortcut(&event) {
            let repeat = matches!(
                &event,
                iced::keyboard::Event::KeyPressed { repeat: true, .. }
            );
            if repeat {
                return Task::none();
            }
            if action != Action::CloseDialog || self.overlay_open() {
                return self.handle_shortcut(action);
            }
        }
        if self.command_palette.is_some() {
            if let iced::keyboard::Event::KeyPressed { key, .. } = &event {
                use iced::keyboard::key::Named;
                match key.as_ref() {
                    iced::keyboard::Key::Named(Named::ArrowUp) => {
                        self.command_palette_move_up();
                        return Task::none();
                    }
                    iced::keyboard::Key::Named(Named::ArrowDown) => {
                        self.command_palette_move_down();
                        return Task::none();
                    }
                    iced::keyboard::Key::Named(Named::Enter) => {
                        self.submit_command_palette();
                        return Task::none();
                    }
                    _ => {}
                }
            }
        }
        if self.handle_console_scroll_key(&event) {
            return Task::none();
        }
        self.forward_console_key(&event);
        Task::none()
    }

    /// Applies Shift+navigation scrollback keys to the active console without sending them to
    /// the PTY. Returns `true` when the event was consumed for scrolling.
    fn handle_console_scroll_key(&mut self, event: &iced::keyboard::Event) -> bool {
        if self.page != AppPage::Workspace || self.overlay_open() {
            return false;
        }
        let Some(action) = console_scroll_key(event) else {
            return false;
        };
        let Some(session_id) = self.session_tabs.active().map(str::to_owned) else {
            return false;
        };
        let Some(console) = self.session_console_mut(&session_id) else {
            return false;
        };
        if !console.attached || !console.alive {
            return false;
        }
        console.clear_selection();
        match action {
            ConsoleScrollKey::PageUp => console.scroll_page_up(),
            ConsoleScrollKey::PageDown => console.scroll_page_down(),
            ConsoleScrollKey::Top => console.scroll_to_top(),
            ConsoleScrollKey::Bottom => console.scroll_to_bottom(),
        }
        true
    }

    fn forward_console_key(&mut self, event: &iced::keyboard::Event) {
        if self.page != AppPage::Workspace || self.overlay_open() {
            return;
        }
        let Some(session_id) = self.session_tabs.active().map(str::to_owned) else {
            return;
        };
        let Some(console) = self.session_console(&session_id) else {
            return;
        };
        if !console.attached || !console.alive {
            return;
        }
        let modifiers = match event {
            iced::keyboard::Event::KeyPressed { modifiers, .. } => *modifiers,
            _ => return,
        };
        let Some(bytes) = console::encode_key(event, modifiers) else {
            return;
        };
        // Any keyboard input returns the viewport to the live screen and drops the selection.
        if let Some(console) = self.session_console_mut(&session_id) {
            console.scroll_to_bottom();
            console.clear_selection();
        }
        if let Some(conn) = self.daemon.as_ref() {
            let _ = conn.input.enqueue(session_id, bytes);
        }
    }

    /// Captures the current paste destination (Workspace console or Terminal tab), or `None`
    /// when that destination is not ready to receive a paste.
    fn clipboard_paste_target(&self) -> Option<PasteTarget> {
        match self.page {
            AppPage::Workspace => {
                let session_id = self.session_tabs.active()?.to_owned();
                let ready = self
                    .session_console(&session_id)
                    .is_some_and(|console| console.attached && console.alive);
                ready.then_some(PasteTarget::Console { session_id })
            }
            AppPage::Terminal => {
                let tab_id = self.terminal_tabs.active()?;
                Some(PasteTarget::Terminal { tab_id })
            }
            _ => None,
        }
    }

    /// Starts reading the clipboard in a background thread; the result is drained in `tick`.
    fn start_clipboard_paste(&mut self) {
        let Some(target) = self.clipboard_paste_target() else {
            return;
        };
        let clipboard = self.clipboard.clone();
        let sender = self.clipboard_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-clipboard".to_owned())
            .spawn(move || {
                let result = clipboard.read();
                let _ = sender.send(ClipboardReadResult { target, result });
                wake.notify();
            });
        if spawned.is_err() {
            self.set_plain_status(i18n::clipboard_failed().to_owned());
        }
    }

    fn drain_clipboard_results(&mut self) {
        loop {
            match self.clipboard_rx.try_recv() {
                Ok(ClipboardReadResult {
                    target,
                    result: Ok(content),
                }) => self.apply_clipboard_content(&target, content),
                Ok(ClipboardReadResult {
                    result: Err(err), ..
                }) => {
                    let status = match err {
                        ClipboardError::Unavailable => i18n::clipboard_unavailable(),
                        ClipboardError::Timeout => i18n::clipboard_timeout(),
                        ClipboardError::Failed => i18n::clipboard_failed(),
                    };
                    self.set_plain_status(status.to_owned());
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn apply_clipboard_content(&mut self, target: &PasteTarget, content: ClipboardContent) {
        match target {
            PasteTarget::Console { session_id } => {
                self.paste_into_console(session_id, content);
            }
            PasteTarget::Terminal { tab_id } => {
                if self.page != AppPage::Terminal || self.terminal_tabs.active() != Some(*tab_id) {
                    return;
                }
                // Text is pasted into the iced text_input by the widget itself; only images
                // need an app-level payload (their saved file path).
                if let ClipboardContent::Image(path) = content {
                    let payload = format!("{} ", path.display());
                    if !self.terminal_input.is_empty() && !self.terminal_input.ends_with(' ') {
                        self.terminal_input.push(' ');
                    }
                    self.terminal_input.push_str(&payload);
                }
            }
        }
    }

    fn paste_into_console(&mut self, session_id: &str, content: ClipboardContent) {
        if self.page != AppPage::Workspace || self.session_tabs.active() != Some(session_id) {
            return;
        }
        let Some(console) = self.session_console(session_id) else {
            return;
        };
        if !console.attached || !console.alive {
            return;
        }
        let Some(text) = content.payload_text() else {
            return;
        };
        let bracketed = console.screen().bracketed_paste();
        let bytes = clipboard::paste_bytes(&text, bracketed);
        if let Some(console) = self.session_console_mut(session_id) {
            console.scroll_to_bottom();
            console.clear_selection();
        }
        if let Some(conn) = self.daemon.as_ref() {
            let _ = conn.input.enqueue(session_id.to_owned(), bytes);
        }
    }

    fn current_grid_size(&self) -> (u16, u16) {
        let panel_width = if self.context_panel_visible() {
            CONTEXT_PANEL_WIDTH
        } else {
            0.0
        };
        let available_width =
            (self.window_size.width - SIDEBAR_WIDTH - panel_width - WORKSPACE_CHROME).max(0.0);
        let available_height = (self.window_size.height
            - TOOLBAR_HEIGHT
            - SESSION_HEADER_HEIGHT
            - TAB_STRIP_HEIGHT
            - STATUS_BAR_HEIGHT
            - WORKSPACE_CHROME)
            .max(0.0);
        console::grid_size(available_width, available_height)
    }

    fn handle_window_resized(&mut self, size: iced::Size) {
        self.window_size = size;
        self.sync_console_size();
    }

    /// Resizes every attached console to the current grid size and tells the daemon about live
    /// panes (shared by window resize and context-panel toggling).
    fn sync_console_size(&mut self) {
        let (cols, rows) = self.current_grid_size();
        let mut resized = Vec::new();
        for (id, pane) in self.session_panes.iter_mut() {
            if let Some(console) = pane.console.as_mut() {
                if console.attached && (console.cols != cols || console.rows != rows) {
                    console.resize(cols, rows);
                    if console.alive {
                        resized.push(id.clone());
                    }
                }
            }
        }
        for id in resized {
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.sessions_resize(&id, cols, rows),
                None => return,
            };
            if let Err(err) = result {
                // A session that exits between the alive check and the resize request is not an
                // error worth surfacing in the status bar.
                if !is_not_live_error(&err) {
                    self.record_error(&err);
                }
            }
        }
    }

    /// Publishes the active session id to the event reader filter.
    fn sync_active_console_handle(&self) {
        let active = self.session_tabs.active().map(str::to_owned);
        *self
            .active_console_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = active;
    }

    /// Detaches consoles of every inactive session (including all when no tab is active).
    ///
    /// Inactive consoles must not keep consuming live output; returning to the tab re-attaches
    /// through `ensure_console_attached`, which replays the daemon's 512 KiB `sessions.terminal`
    /// ring, so no missed output is lost.
    fn detach_inactive_consoles(&mut self) {
        let active = self.session_tabs.active().map(str::to_owned);
        for (id, pane) in self.session_panes.iter_mut() {
            if active.as_deref() != Some(id.as_str()) {
                if let Some(console) = pane.console.as_mut() {
                    console.detach();
                }
            }
        }
    }

    /// Applies a tab switch in the required order:
    ///
    /// 1. publish the new active session id to the event reader filter, so output with
    ///    `seq > snapshot.seq` arriving while the snapshot request is in flight is queued
    ///    rather than dropped as hidden;
    /// 2. detach inactive consoles, so revisiting them fetches a fresh `sessions.terminal`
    ///    snapshot (replay ring) instead of relying on a stale parser;
    /// 3. only then request the snapshot in `ensure_console_attached`.
    ///
    /// Reversing steps 1 and 3 would lose output produced between the snapshot and the
    /// install of the active filter.
    fn sync_active_tab_before_snapshot(&mut self) {
        self.sync_active_console_handle();
        self.detach_inactive_consoles();
    }

    fn ensure_active_console_attached(&mut self) {
        self.sync_active_tab_before_snapshot();
        if let Some(id) = self.session_tabs.active().map(str::to_owned) {
            self.ensure_console_attached(&id);
        }
    }

    fn ensure_console_attached(&mut self, session_id: &str) {
        if self.daemon.is_none() {
            return;
        }
        if self
            .session_console(session_id)
            .is_some_and(|console| console.attached)
        {
            return;
        }
        let (cols, rows) = self.current_grid_size();
        let snapshot = match self.daemon.as_mut() {
            Some(conn) => conn
                .client
                .sessions_terminal(session_id, Some(cols), Some(rows)),
            None => return,
        };
        match snapshot {
            Ok(snapshot) => {
                let state = snapshot
                    .state
                    .parse::<SessionState>()
                    .unwrap_or(SessionState::Running);
                let last_error = self
                    .known_sessions
                    .get(session_id)
                    .and_then(|summary| summary.last_error.clone());
                let Some(pane) = self.session_panes.get_mut(session_id) else {
                    return;
                };
                let console = pane.console.get_or_insert_with(|| {
                    let mut console = ConsolePane::new(snapshot.cols, snapshot.rows);
                    console.session_id = session_id.to_owned();
                    console
                });
                console.session_id = session_id.to_owned();
                console.attach_replay(snapshot.seq, &snapshot.data, snapshot.cols, snapshot.rows);
                // Re-attachment replaces the screen (also on connect/resync triggered from
                // `tick`), so any stale selection must go with the old contents.
                console.clear_selection();
                console.alive = snapshot.alive;
                console.state = state;
                console.set_last_error(last_error);
            }
            Err(err) => self.record_error(&err),
        }
    }

    fn detach_all_consoles(&mut self) {
        for pane in self.session_panes.values_mut() {
            if let Some(console) = pane.console.as_mut() {
                console.detach();
            }
        }
    }

    fn open_select(&mut self, kind: SelectKind) {
        let select = match kind {
            SelectKind::SettingsLanguage => {
                let Some(draft) = self.settings.as_ref() else {
                    return;
                };
                let selected = match draft.language() {
                    Language::En => "en",
                    Language::Ru => "ru",
                };
                SearchSelect::new(
                    kind,
                    i18n::settings_language_label(),
                    i18n::select_search_placeholder(),
                    vec![
                        SelectOption {
                            value: "en".to_owned(),
                            label: i18n::language_english().to_owned(),
                        },
                        SelectOption {
                            value: "ru".to_owned(),
                            label: i18n::language_russian().to_owned(),
                        },
                    ],
                    Some(selected.to_owned()),
                    i18n::select_no_matches(),
                )
            }
            SelectKind::SettingsThemePreset => {
                let Some(draft) = self.settings.as_ref() else {
                    return;
                };
                let selected = match draft.theme_preset() {
                    ThemePreset::Calm => "calm",
                    ThemePreset::Neon => "neon",
                };
                SearchSelect::new(
                    kind,
                    i18n::settings_theme_label(),
                    i18n::select_search_placeholder(),
                    vec![
                        SelectOption {
                            value: "calm".to_owned(),
                            label: i18n::theme_calm().to_owned(),
                        },
                        SelectOption {
                            value: "neon".to_owned(),
                            label: i18n::theme_orca_neon().to_owned(),
                        },
                    ],
                    Some(selected.to_owned()),
                    i18n::select_no_matches(),
                )
            }
            SelectKind::SettingsModel => {
                let Some(draft) = self.settings.as_ref() else {
                    return;
                };
                let current = draft.default_model();
                let selected = if !current.is_empty()
                    && draft.model_options().iter().any(|option| option == current)
                {
                    Some(current.to_owned())
                } else {
                    None
                };
                let options = draft
                    .model_options()
                    .iter()
                    .map(|model| SelectOption {
                        value: model.clone(),
                        label: model.clone(),
                    })
                    .collect();
                SearchSelect::new(
                    kind,
                    i18n::settings_model_label(),
                    i18n::select_search_placeholder(),
                    options,
                    selected,
                    i18n::select_no_matches(),
                )
            }
            SelectKind::SettingsPreset => {
                let Some(draft) = self.settings.as_ref() else {
                    return;
                };
                let mut options = vec![SelectOption {
                    value: String::new(),
                    label: i18n::settings_preset_none().to_owned(),
                }];
                for preset in draft.preset_options() {
                    if preset.is_empty() {
                        continue;
                    }
                    options.push(SelectOption {
                        value: preset.clone(),
                        label: preset.clone(),
                    });
                }
                SearchSelect::new(
                    kind,
                    i18n::settings_preset_label(),
                    i18n::select_search_placeholder(),
                    options,
                    Some(draft.default_preset().to_owned()),
                    i18n::select_no_matches(),
                )
            }
            SelectKind::HistoryProject => {
                let projects: BTreeSet<String> = self
                    .history
                    .sessions()
                    .iter()
                    .map(|session| session.project_path.to_string_lossy().into_owned())
                    .collect();
                let mut options = vec![SelectOption {
                    value: String::new(),
                    label: i18n::history_all_projects().to_owned(),
                }];
                for project in projects {
                    options.push(SelectOption {
                        value: project.clone(),
                        label: project,
                    });
                }
                SearchSelect::new(
                    kind,
                    i18n::history_project_filter_title(),
                    i18n::select_search_placeholder(),
                    options,
                    Some(self.history.project_filter().unwrap_or_default().to_owned()),
                    i18n::select_no_matches(),
                )
            }
            SelectKind::HistoryState => {
                let mut options = vec![SelectOption {
                    value: String::new(),
                    label: i18n::history_all_states().to_owned(),
                }];
                for (state, label) in views::history::state_filter_options() {
                    options.push(SelectOption {
                        value: state.as_str().to_owned(),
                        label: label.to_owned(),
                    });
                }
                SearchSelect::new(
                    kind,
                    i18n::history_state_filter_title(),
                    i18n::select_search_placeholder(),
                    options,
                    Some(
                        self.history
                            .state_filter()
                            .map(|state| state.as_str().to_owned())
                            .unwrap_or_default(),
                    ),
                    i18n::select_no_matches(),
                )
            }
        };
        if matches!(
            kind,
            SelectKind::SettingsLanguage
                | SelectKind::SettingsThemePreset
                | SelectKind::SettingsModel
                | SelectKind::SettingsPreset
        ) {
            // Settings dropdowns are a child layer of the settings modal: keep the draft
            // open while replacing any other overlay (including a previous select).
            self.close_overlays_keeping_settings();
        } else {
            self.close_all_overlays();
        }
        self.select = Some(select);
    }

    fn select_first_match(&mut self) {
        let choice = self.select.as_ref().and_then(|select| {
            select
                .enter_value()
                .map(|value| (select.kind(), value.to_owned()))
        });
        let Some((kind, value)) = choice else {
            return;
        };
        self.select = None;
        self.apply_select_choice(kind, &value);
    }

    fn select_chosen(&mut self, value: &str) {
        let Some(select) = self.select.take() else {
            return;
        };
        self.apply_select_choice(select.kind(), value);
    }

    fn apply_select_choice(&mut self, kind: SelectKind, value: &str) {
        match kind {
            SelectKind::SettingsLanguage => {
                let language = if value == "ru" {
                    Language::Ru
                } else {
                    Language::En
                };
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_language(language);
                }
            }
            SelectKind::SettingsThemePreset => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_theme_preset(parse_theme_preset(value));
                }
            }
            SelectKind::SettingsModel => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_default_model(value.to_owned());
                }
            }
            SelectKind::SettingsPreset => {
                if let Some(draft) = self.settings.as_mut() {
                    draft.set_default_preset(value.to_owned());
                }
            }
            SelectKind::HistoryProject => {
                if value.is_empty() {
                    self.history.filter_by_project(None);
                } else {
                    self.history.filter_by_project(Some(value));
                }
            }
            SelectKind::HistoryState => {
                if value.is_empty() {
                    self.history.filter_by_state(None);
                } else if let Ok(state) = value.parse::<SessionState>() {
                    self.history.filter_by_state(Some(state));
                }
            }
        }
    }

    fn save_settings(&mut self) {
        let Some(draft) = self.settings.as_mut() else {
            return;
        };
        if !draft.validate() {
            return;
        }
        let mut next = self.config.clone();
        draft.apply(&mut next);
        if next.general.max_concurrent_sessions != self.config.general.max_concurrent_sessions {
            if let Some(conn) = self.daemon.as_mut() {
                if let Err(err) = conn
                    .client
                    .settings_apply(next.general.max_concurrent_sessions)
                {
                    let message = format!(
                        "{}: {}",
                        i18n::settings_apply_failed(),
                        one_line(&err.summary())
                    );
                    draft.set_error(message);
                    return;
                }
            }
        }
        if let Some(path) = self.config_file.clone() {
            if let Err(err) = Config::save(&next, &path) {
                let message = format!(
                    "{}: {}",
                    i18n::settings_write_failed(),
                    one_line(&err.to_string())
                );
                draft.set_error(message);
                return;
            }
        }
        self.config = next;
        i18n::set_language(self.config.general.language);
        self.theme.set_preset(self.config.general.theme_preset);
        self.settings = None;
    }

    /// Trimmed non-empty defaults for new sessions, taken from the live config.
    fn session_defaults(&self) -> (Option<String>, Option<String>, Option<String>) {
        let general = &self.config.general;
        (
            trimmed_non_empty(&general.default_model),
            trimmed_non_empty(&general.default_thinking),
            trimmed_non_empty(&general.default_preset),
        )
    }

    fn open_new_session(&mut self) {
        self.next_session_seq += 1;
        let seq = self.next_session_seq;
        let project_path = self.selected_project.clone().unwrap_or_default();
        let title = format!("{} {}", i18n::session_default_title(), seq);

        if self.daemon.is_some() {
            let (model, thinking, preset) = self.session_defaults();
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.sessions_create(
                    &project_path,
                    Some(&title),
                    None,
                    model.as_deref(),
                    thinking.as_deref(),
                    preset.as_deref(),
                ),
                None => return,
            };
            match result {
                Ok(summary) => {
                    let id = summary.id.as_str().to_owned();
                    self.upsert_daemon_session(summary, true, false);
                    self.ensure_console_attached(&id);
                }
                Err(err) => self.record_error(&err),
            }
            return;
        }

        let id = format!("session-{seq}");
        self.session_tabs
            .open(id.clone(), project_path.clone(), title.clone());
        self.project_sessions
            .open(id.clone(), project_path.clone(), title.clone());
        let content = PaneContent {
            project: Some(project_path),
            title,
            session_id: Some(id.clone()),
            console: None,
        };
        self.session_panes.insert(id, content);
        self.sync_active_tab_before_snapshot();
        self.write_focus();
    }

    fn open_history(&mut self) {
        let listed = self.daemon.as_mut().map(|conn| conn.client.sessions_list());
        match listed {
            Some(Ok(sessions)) => {
                for summary in &sessions {
                    self.known_sessions
                        .insert(summary.id.as_str().to_owned(), summary.clone());
                }
                self.history = HistoryView::new(sessions);
            }
            Some(Err(err)) => {
                self.record_error(&err);
                self.history = HistoryView::new(self.known_sessions.values().cloned().collect());
            }
            None => {
                if self.status.is_none() {
                    self.set_unavailable_status(None);
                }
                self.history = HistoryView::new(self.known_sessions.values().cloned().collect());
            }
        }
        self.page = AppPage::History;
    }

    fn close_history(&mut self) {
        self.page = AppPage::Workspace;
    }

    fn open_subs(&mut self) {
        self.page = AppPage::Subs;
        if self.daemon.is_some() {
            self.request_subs_status(false);
        } else {
            if self.status.is_none() {
                self.set_unavailable_status(None);
            }
            self.subs = self.local_subs_view(now_unix());
            self.subs_refreshing = false;
        }
    }

    fn refresh_subs(&mut self) {
        if self.daemon.is_some() {
            self.request_subs_status(true);
        } else {
            if self.status.is_none() {
                self.set_unavailable_status(None);
            }
            self.subs = self.local_subs_view(now_unix());
            self.subs_refreshing = false;
        }
    }

    fn request_subs_status(&mut self, refresh: bool) {
        let Some(socket) = self.socket.clone() else {
            self.subs = self.local_subs_view(now_unix());
            self.subs_refreshing = false;
            return;
        };
        self.subs_request_id += 1;
        let request_id = self.subs_request_id;
        self.subs_refreshing = true;
        let sender = self.subs_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-subs".to_owned())
            .spawn(move || {
                let result = fetch_subs_status(&socket, refresh);
                let _ = sender.send(SubsFetchResult { request_id, result });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.subs_refreshing = false;
            self.set_plain_status(format!(
                "{}: {}",
                i18n::request_failed(),
                one_line(&err.to_string())
            ));
        }
    }

    fn drain_input_errors(&mut self) {
        let mut errors = Vec::new();
        if let Some(conn) = self.daemon.as_ref() {
            while let Some(err) = conn.input.try_recv_error() {
                errors.push(err);
            }
        }
        for err in errors {
            self.record_error(&err);
        }
    }

    fn drain_subs_results(&mut self) {
        let now = now_unix();
        loop {
            let next = self.subs_rx.try_recv();
            match next {
                Ok(fetched) => {
                    if fetched.request_id != self.subs_request_id {
                        continue;
                    }
                    self.subs_refreshing = false;
                    match fetched.result {
                        Ok((status, quota)) => {
                            self.subs = SubsView::from_status(&status, &quota, now);
                            let stale_error = self.error_details.is_some()
                                || self.status.as_deref().is_some_and(|status| {
                                    status.starts_with(i18n::request_failed())
                                        || status.starts_with(i18n::daemon_unavailable())
                                });
                            if stale_error {
                                self.clear_status();
                            }
                        }
                        Err(err) => {
                            self.record_error(&err);
                            self.subs = self.local_subs_view(now);
                        }
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn close_subs(&mut self) {
        self.page = AppPage::Workspace;
    }

    fn open_modules(&mut self) {
        self.page = AppPage::Modules;
        if self.daemon.is_some() {
            self.request_modules_list(false);
        } else {
            if self.status.is_none() {
                self.set_unavailable_status(None);
            }
            self.modules.clear();
            self.active_module = None;
            self.module_detail = None;
            self.module_detail_target = None;
        }
    }

    fn close_modules(&mut self) {
        self.page = AppPage::Workspace;
    }

    fn open_terminal(&mut self) {
        self.page = AppPage::Terminal;
    }

    fn close_terminal(&mut self) {
        self.page = AppPage::Workspace;
    }

    fn open_terminal_tab(&mut self) {
        let Some(project_path) = self.selected_project.clone() else {
            self.set_plain_status(i18n::terminal_no_active_project().to_owned());
            return;
        };
        let title = project_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| i18n::terminal_title().to_owned());
        self.terminal_tabs.open(&project_path, &title);
        self.terminal_input.clear();
    }

    fn submit_terminal_input(&mut self) {
        let line = self.terminal_input.trim().to_owned();
        if line.is_empty() {
            return;
        }
        match self.terminal_tabs.send_line_to_active(&line) {
            Ok(()) => {
                self.terminal_input.clear();
            }
            Err(err) => {
                self.set_plain_status(format!(
                    "{}: {}",
                    i18n::terminal_input_failed(),
                    one_line(&err.to_string())
                ));
            }
        }
    }

    fn refresh_modules(&mut self) {
        if self.daemon.is_some() {
            self.request_modules_list(true);
        } else if self.status.is_none() {
            self.set_unavailable_status(None);
        }
    }

    fn request_modules_list(&mut self, refresh: bool) {
        let Some(socket) = self.socket.clone() else {
            return;
        };
        self.module_list_request_id += 1;
        let request_id = self.module_list_request_id;
        let sender = self.module_fetch_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-modules-list".to_owned())
            .spawn(move || {
                let result = fetch_modules_list(&socket);
                let _ = sender.send(ModuleFetchResult::List {
                    request_id,
                    refresh,
                    result,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.set_plain_status(format!(
                "{}: {}",
                i18n::request_failed(),
                one_line(&err.to_string())
            ));
        }
    }

    fn request_module_items(&mut self, module: String, refresh: bool) {
        let Some(socket) = self.socket.clone() else {
            return;
        };
        let is_disabled = self
            .modules
            .iter()
            .find(|tab| tab.module_id == module)
            .is_some_and(|tab| tab.state == ModuleTabState::Disabled);
        if is_disabled {
            return;
        }
        self.module_item_request_id += 1;
        let request_id = self.module_item_request_id;
        self.module_item_requests.insert(module.clone(), request_id);
        if let Some(tab) = self.modules.iter_mut().find(|tab| tab.module_id == module) {
            tab.state = ModuleTabState::Loading;
        }
        let sender = self.module_fetch_tx.clone();
        let wake = self.tick_wake.clone();
        let module_for_thread = module.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-module-items".to_owned())
            .spawn(move || {
                let result = fetch_module_items(&socket, &module_for_thread, refresh);
                let _ = sender.send(ModuleFetchResult::Items {
                    request_id,
                    module: module_for_thread,
                    result,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            if let Some(tab) = self.modules.iter_mut().find(|tab| tab.module_id == module) {
                tab.set_error(format!(
                    "{}: {}",
                    i18n::modules_request_spawn_failed(),
                    one_line(&err.to_string())
                ));
            }
        }
    }

    fn select_module_tab(&mut self, id: &str) {
        if !self.modules.iter().any(|tab| tab.module_id == id) {
            return;
        }
        self.active_module = Some(id.to_owned());
        if self
            .module_detail_target
            .as_ref()
            .is_some_and(|(module, _)| module != id)
        {
            self.module_detail = None;
            self.module_detail_target = None;
        }
    }

    fn active_module_tab_mut(&mut self) -> Option<&mut ModuleTab> {
        let active = self.active_module.clone()?;
        self.modules.iter_mut().find(|tab| tab.module_id == active)
    }

    fn open_module_item(&mut self, module: &str, item: &str) {
        if self.daemon.is_none() {
            if self.status.is_none() {
                self.set_unavailable_status(None);
            }
            return;
        }
        let Some(socket) = self.socket.clone() else {
            return;
        };
        self.module_detail_request_id += 1;
        let request_id = self.module_detail_request_id;
        let module_owned = module.to_owned();
        let item_owned = item.to_owned();
        self.module_detail_target = Some((module_owned.clone(), item_owned.clone()));
        self.module_detail = None;
        let sender = self.module_fetch_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-module-item".to_owned())
            .spawn(move || {
                let result = fetch_module_item(&socket, &module_owned, &item_owned);
                let _ = sender.send(ModuleFetchResult::Detail {
                    request_id,
                    module: module_owned,
                    item: item_owned,
                    result,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.set_plain_status(format!(
                "{}: {}",
                i18n::request_failed(),
                one_line(&err.to_string())
            ));
        }
    }

    fn select_module_action(&mut self, module: &str, item: &str, action: &str) {
        let from_rows = self
            .modules
            .iter()
            .find(|tab| tab.module_id == module)
            .and_then(|tab| tab.items().into_iter().find(|row| row.id == item))
            .and_then(|row| row.actions.into_iter().find(|spec| spec.id == action));
        let spec =
            from_rows.or_else(|| {
                let target_matches = self.module_detail_target.as_ref().is_some_and(
                    |(detail_module, detail_item)| detail_module == module && detail_item == item,
                );
                if !target_matches {
                    return None;
                }
                self.module_detail
                    .as_ref()
                    .filter(|detail| detail.item.id == item)
                    .and_then(|detail| {
                        detail
                            .actions
                            .iter()
                            .find(|spec| spec.id == action)
                            .cloned()
                    })
            });
        let Some(spec) = spec else {
            self.set_plain_status(i18n::action_dialog_action_not_found().to_owned());
            return;
        };
        self.close_all_overlays();
        self.action_dialog = Some(ActionDialog::from_spec(spec));
        self.action_dialog_context = Some(ActionDialogContext {
            module: module.to_owned(),
            item: item.to_owned(),
        });
        self.action_dialog_request_id += 1;
        self.action_dialog_pending = false;
        self.clear_status();
    }

    fn preview_action_dialog(&mut self) {
        if self.daemon.is_none() {
            self.set_unavailable_status(None);
            return;
        }
        let Some(socket) = self.socket.clone() else {
            self.set_unavailable_status(None);
            return;
        };
        let Some(context) = self.action_dialog_context.clone() else {
            return;
        };
        let prepared = match self.action_dialog.as_mut() {
            Some(dialog) => dialog
                .request_dry_run()
                .map(|payload| (payload, dialog.spec.id.clone())),
            None => return,
        };
        let (payload, action) = match prepared {
            Ok(prepared) => prepared,
            Err(reason) => {
                self.set_plain_status(format!(
                    "{}: {reason}",
                    i18n::action_dialog_invalid_payload()
                ));
                return;
            }
        };
        self.action_dialog_request_id += 1;
        let request_id = self.action_dialog_request_id;
        self.action_dialog_pending = true;
        let sender = self.module_fetch_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-module-act-dry-run".to_owned())
            .spawn(move || {
                let result = fetch_module_action(
                    &socket,
                    &context.module,
                    &context.item,
                    &action,
                    payload,
                    true,
                );
                let _ = sender.send(ModuleFetchResult::Act {
                    request_id,
                    dry_run: true,
                    result,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.action_dialog_pending = false;
            let reason = format!("{}: {}", i18n::request_failed(), one_line(&err.to_string()));
            self.set_error_status(reason.clone(), &err.to_string());
            if let Some(dialog) = self.action_dialog.as_mut() {
                dialog.apply_result(Err(ModuleError::Unavailable(reason)));
            }
        }
    }

    fn confirm_action_dialog(&mut self) {
        if self.daemon.is_none() {
            self.set_unavailable_status(None);
            return;
        }
        let Some(socket) = self.socket.clone() else {
            self.set_unavailable_status(None);
            return;
        };
        let Some(context) = self.action_dialog_context.clone() else {
            return;
        };
        let prepared = match self.action_dialog.as_mut() {
            Some(dialog) if dialog.state == ActionDialogState::Previewing => {
                match dialog.payload_preview() {
                    Ok(payload) => {
                        let action = dialog.spec.id.clone();
                        if dialog.confirm() == ActionDialogState::Submitting {
                            Some(Ok((payload, action)))
                        } else {
                            None
                        }
                    }
                    Err(reason) => Some(Err(reason)),
                }
            }
            Some(_) => None,
            None => return,
        };
        let (payload, action) = match prepared {
            Some(Ok(prepared)) => prepared,
            Some(Err(reason)) => {
                self.set_plain_status(format!(
                    "{}: {reason}",
                    i18n::action_dialog_invalid_payload()
                ));
                return;
            }
            None => return,
        };
        self.action_dialog_request_id += 1;
        let request_id = self.action_dialog_request_id;
        self.action_dialog_pending = true;
        let sender = self.module_fetch_tx.clone();
        let wake = self.tick_wake.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-module-act".to_owned())
            .spawn(move || {
                let result = fetch_module_action(
                    &socket,
                    &context.module,
                    &context.item,
                    &action,
                    payload,
                    false,
                );
                let _ = sender.send(ModuleFetchResult::Act {
                    request_id,
                    dry_run: false,
                    result,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.action_dialog_pending = false;
            let reason = format!("{}: {}", i18n::request_failed(), one_line(&err.to_string()));
            self.set_error_status(reason.clone(), &err.to_string());
            if let Some(dialog) = self.action_dialog.as_mut() {
                dialog.apply_result(Err(ModuleError::Unavailable(reason)));
            }
        }
    }

    fn cancel_action_dialog(&mut self) {
        self.action_dialog_request_id += 1;
        self.action_dialog_pending = false;
        if let Some(dialog) = self.action_dialog.as_mut() {
            dialog.cancel();
        }
    }

    fn close_action_dialog(&mut self) {
        self.action_dialog_request_id += 1;
        self.action_dialog_pending = false;
        self.action_dialog = None;
        self.action_dialog_context = None;
    }

    fn run_module_agent(&mut self, module_id: &str, item_id: &str) {
        let Some(tab) = self.modules.iter().find(|tab| tab.module_id == module_id) else {
            return;
        };
        let Some(prompt) = tab.run_agent_prompt(item_id) else {
            self.set_plain_status(i18n::modules_item_not_loaded().to_owned());
            return;
        };
        let item_title = match &tab.state {
            ModuleTabState::Ready(items) => items
                .iter()
                .find(|item| item.id == item_id)
                .map(|item| item.title.clone())
                .unwrap_or_else(|| item_id.to_owned()),
            _ => item_id.to_owned(),
        };
        let Some(project_path) = self.selected_project.clone() else {
            self.set_plain_status(i18n::modules_no_active_project().to_owned());
            return;
        };

        if self.daemon.is_none() {
            self.open_new_session();
            self.clear_status();
            self.page = AppPage::Workspace;
            return;
        }

        let (model, thinking, preset) = self.session_defaults();
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_create(
                &project_path,
                Some(&item_title),
                Some(&prompt),
                model.as_deref(),
                thinking.as_deref(),
                preset.as_deref(),
            ),
            None => return,
        };
        let summary = match result {
            Ok(summary) => summary,
            Err(err) => {
                self.record_error(&err);
                return;
            }
        };
        let session_id = summary.id.as_str().to_owned();
        self.upsert_daemon_session(summary, true, false);
        self.ensure_console_attached(&session_id);
        self.clear_status();
        self.page = AppPage::Workspace;
    }

    fn drain_module_results(&mut self) {
        loop {
            let next = self.module_fetch_rx.try_recv();
            match next {
                Ok(ModuleFetchResult::List {
                    request_id,
                    refresh,
                    result,
                }) => {
                    if request_id != self.module_list_request_id {
                        continue;
                    }
                    let entries = match result {
                        Ok(value) => match serde_json::from_value::<Vec<ModuleListEntry>>(value) {
                            Ok(entries) => entries,
                            Err(err) => {
                                self.set_error_status(
                                    format!(
                                        "{}: {}",
                                        i18n::request_failed(),
                                        one_line(&err.to_string())
                                    ),
                                    &err.to_string(),
                                );
                                continue;
                            }
                        },
                        Err(err) => {
                            self.record_error(&err);
                            continue;
                        }
                    };
                    let previous_active = self.active_module.clone();
                    let mut tabs = Vec::with_capacity(entries.len());
                    let mut enabled_ids = Vec::new();
                    for entry in entries {
                        let display_name = entry
                            .display_name
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| entry.id.clone());
                        let mut tab = ModuleTab::new(entry.id.clone(), display_name);
                        if entry.enabled {
                            enabled_ids.push(entry.id.clone());
                        } else {
                            tab.set_disabled();
                        }
                        tabs.push(tab);
                    }
                    self.modules = tabs;
                    self.module_detail = None;
                    self.module_detail_target = None;
                    self.module_item_requests.clear();
                    self.active_module = previous_active
                        .filter(|id| self.modules.iter().any(|tab| &tab.module_id == id))
                        .or_else(|| self.modules.first().map(|tab| tab.module_id.clone()));
                    for id in enabled_ids {
                        self.request_module_items(id, refresh);
                    }
                    if self.error_details.is_some()
                        && self
                            .status
                            .as_deref()
                            .is_some_and(|status| status.starts_with(i18n::request_failed()))
                    {
                        self.clear_status();
                    }
                }
                Ok(ModuleFetchResult::Items {
                    request_id,
                    module,
                    result,
                }) => {
                    if self.module_item_requests.get(&module) != Some(&request_id) {
                        continue;
                    }
                    let Some(tab) = self.modules.iter_mut().find(|tab| tab.module_id == module)
                    else {
                        continue;
                    };
                    match result {
                        Ok(value) => match serde_json::from_value::<ModuleItemsResponse>(value) {
                            Ok(response) => {
                                if response.stale || response.error.is_some() {
                                    let reason = response
                                        .error
                                        .filter(|reason| !reason.trim().is_empty())
                                        .unwrap_or_else(|| {
                                            i18n::modules_stale_fallback().to_owned()
                                        });
                                    tab.set_error(reason);
                                } else {
                                    tab.set_items(response.items);
                                }
                            }
                            Err(err) => {
                                tab.set_error(format!(
                                    "{}: {}",
                                    i18n::modules_invalid_items_response(),
                                    one_line(&err.to_string())
                                ));
                            }
                        },
                        Err(err) => {
                            tab.set_error(one_line(&err.summary()));
                        }
                    }
                }
                Ok(ModuleFetchResult::Detail {
                    request_id,
                    module,
                    item,
                    result,
                }) => {
                    if request_id != self.module_detail_request_id {
                        continue;
                    }
                    if self.module_detail_target.as_ref() != Some(&(module.clone(), item.clone())) {
                        continue;
                    }
                    match result {
                        Ok(value) => match serde_json::from_value::<ItemDetail>(value) {
                            Ok(detail) => {
                                if let Some(tab) =
                                    self.modules.iter_mut().find(|tab| tab.module_id == module)
                                {
                                    tab.set_item_actions(item, detail.actions.clone());
                                }
                                self.module_detail = Some(detail);
                            }
                            Err(err) => {
                                self.set_error_status(
                                    format!(
                                        "{}: {}",
                                        i18n::request_failed(),
                                        one_line(&err.to_string())
                                    ),
                                    &err.to_string(),
                                );
                            }
                        },
                        Err(err) => self.record_error(&err),
                    }
                }
                Ok(ModuleFetchResult::Act {
                    request_id,
                    dry_run,
                    result,
                }) => {
                    if request_id != self.action_dialog_request_id {
                        continue;
                    }
                    self.action_dialog_pending = false;
                    let parsed = match result {
                        Ok(value) => parse_action_outcome(value, dry_run),
                        Err(err) => {
                            self.record_error(&err);
                            Err(ModuleError::Unavailable(one_line(&err.summary())))
                        }
                    };
                    let Some(dialog) = self.action_dialog.as_mut() else {
                        continue;
                    };
                    let state = dialog.apply_result(parsed);
                    if !dry_run && matches!(state, ActionDialogState::Done(_)) {
                        if let Some(module) = self
                            .action_dialog_context
                            .as_ref()
                            .map(|context| context.module.clone())
                        {
                            self.request_module_items(module, true);
                        }
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn local_subs_view(&self, now: i64) -> SubsView {
        let agent_dir = Paths::expand_tilde(&self.config.pi.agent_dir);
        let subs = load_from_agent_dir(&agent_dir);
        let status = SubsStatus {
            active: subs.active,
            fallback: subs.fallback,
            checked_at: subs.checked_at,
            readiness: Vec::new(),
        };
        SubsView::from_status(&status, &QuotaLog::default(), now)
    }

    fn open_history_entry(&mut self, entry_id: &str) {
        let Some(entry) = self.history.open(entry_id).cloned() else {
            return;
        };
        if self.daemon.is_none() {
            if self.status.is_none() {
                self.set_unavailable_status(None);
            }
            return;
        }
        let resumed = match self.daemon.as_mut() {
            Some(conn) => conn
                .client
                .sessions_resume(Some(entry.id.as_str()), entry.pi_session_file.as_deref()),
            None => return,
        };
        let summary = match resumed {
            Ok(summary) => summary,
            Err(err) => {
                self.record_error(&err);
                return;
            }
        };
        let id = summary.id.as_str().to_owned();
        self.upsert_daemon_session(summary, true, false);
        self.ensure_console_attached(&id);
        self.clear_status();
        self.page = AppPage::Workspace;
    }

    fn add_project_to_daemon(&mut self, path: &std::path::Path) {
        if self.daemon.is_none() {
            return;
        }
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.projects_add(path),
            None => return,
        };
        if let Err(err) = result {
            self.record_error(&err);
        }
    }

    fn remove_project(&mut self, path: PathBuf) {
        if self.daemon.is_some() {
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.projects_remove(&path),
                None => return,
            };
            if let Err(err) = result {
                self.record_error(&err);
                return;
            }
        }
        let active_before = self.session_tabs.active().map(str::to_owned);
        self.projects.remove(path.clone());
        let mut tab_ids: Vec<String> = self
            .session_tabs
            .tabs()
            .iter()
            .filter(|tab| tab.project_path == path)
            .map(|tab| tab.id.clone())
            .collect();
        if let Some(active) = active_before.as_deref() {
            tab_ids.sort_by_key(|id| id == active);
        }
        for id in tab_ids {
            self.remove_tab_locally(&id);
        }
        self.known_sessions
            .retain(|_, summary| summary.project_path != path);
        if self.selected_project.as_ref() == Some(&path)
            || self
                .selected_project
                .as_ref()
                .is_some_and(|selected| !self.projects.contains(selected))
        {
            self.selected_project = self
                .projects
                .entries()
                .first()
                .map(|entry| entry.path.clone());
        }
        if self.session_tabs.active() != active_before.as_deref() {
            self.write_focus();
        }
    }

    fn try_connect(&mut self) {
        if self.daemon.is_some() {
            return;
        }
        let Some(socket) = self.socket.clone() else {
            self.set_unavailable_status(None);
            return;
        };
        if self
            .last_connect_attempt
            .is_some_and(|last| last.elapsed() < CONNECT_RETRY_INTERVAL)
        {
            return;
        }
        self.last_connect_attempt = Some(Instant::now());
        let mut client = match DaemonClient::connect(&socket) {
            Ok(client) => client,
            Err(err) => {
                self.set_unavailable_status(Some(&err.summary()));
                return;
            }
        };
        let snapshot = match client.state_snapshot() {
            Ok(snapshot) => snapshot,
            Err(err) => {
                self.set_unavailable_status(Some(&err.summary()));
                return;
            }
        };
        let (seq, sessions, projects) = match parse_snapshot(&snapshot) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.set_error_status(
                    format!("{}: {}", i18n::request_failed(), one_line(&err.to_string())),
                    &err.to_string(),
                );
                return;
            }
        };
        self.detach_all_consoles();
        self.apply_snapshot_projects(projects);
        self.apply_snapshot(sessions);
        // Publish the active tab before subscribing (and before the snapshot request in
        // ensure_active_console_attached) so live output after `seq` is accepted, not dropped.
        self.sync_active_console_handle();
        let subscription = match client.subscribe_with_wake_and_active(
            Some(seq),
            self.tick_wake.clone(),
            Arc::clone(&self.active_console_id),
        ) {
            Ok(subscription) => subscription,
            Err(err) => {
                self.set_unavailable_status(Some(&err.summary()));
                return;
            }
        };
        let input = InputPump::spawn(socket, Arc::clone(&self.tick_wake));
        self.daemon = Some(DaemonConnection {
            client,
            subscription,
            input,
        });
        self.tick_poll.store(false, Ordering::Release);
        self.clear_status();
        self.ensure_active_console_attached();
        self.write_focus();
        self.persist_ui_state();
    }

    /// Polls the daemon subscription and drains background results.
    ///
    /// Connecting, resyncing or switching tabs may re-attach the active console
    /// (`ensure_active_console_attached`); re-attachment replaces the screen and clears any
    /// active selection so it cannot point at stale cells.
    fn tick(&mut self) {
        if self.daemon.is_none() && self.socket.is_some() {
            self.try_connect();
        }
        let mut received = Vec::new();
        let mut resync = false;
        let mut connection_lost = false;
        if let Some(conn) = self.daemon.as_ref() {
            loop {
                match conn.subscription.try_recv() {
                    Ok(ClientEvent::SessionEvent { event }) => received.push(event),
                    Ok(ClientEvent::ResyncRequired) => {
                        resync = true;
                        break;
                    }
                    Ok(ClientEvent::Closed) => {
                        connection_lost = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        connection_lost = true;
                        break;
                    }
                }
            }
        }
        for event in received {
            self.handle_daemon_event(event);
        }
        if resync {
            self.resync_events();
        } else if connection_lost {
            self.drop_daemon_connection();
            self.set_unavailable_status(None);
        }
        self.drain_input_errors();
        self.drain_subs_results();
        self.drain_module_results();
        self.drain_update_results();
        self.drain_clipboard_results();
        self.tick_poll.store(
            self.daemon.is_none() && self.socket.is_some(),
            Ordering::Release,
        );
    }

    /// Refetches `state.snapshot` after a seq gap, resubscribes from its seq and re-attaches
    /// the active console via `sessions.terminal` (the replay ring covers missed output).
    fn resync_events(&mut self) {
        let snapshot = match self.daemon.as_mut() {
            Some(conn) => conn.client.state_snapshot(),
            None => return,
        };
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(err) => {
                self.handle_daemon_connection_error(&err);
                return;
            }
        };
        let (seq, sessions, projects) = match parse_snapshot(&snapshot) {
            Ok(parsed) => parsed,
            Err(err) => {
                // The reader thread has already exited, so the installed subscription is dead;
                // tear it down and keep reconnect polling enabled instead of stranding the UI.
                self.drop_daemon_connection();
                self.set_error_status(
                    format!("{}: {}", i18n::request_failed(), one_line(&err.to_string())),
                    &err.to_string(),
                );
                return;
            }
        };
        self.detach_all_consoles();
        self.apply_snapshot_projects(projects);
        self.apply_snapshot(sessions);
        self.write_focus();
        let active_console_id = Arc::clone(&self.active_console_id);
        let subscription = match self.daemon.as_mut() {
            Some(conn) => conn.client.subscribe_with_wake_and_active(
                Some(seq),
                self.tick_wake.clone(),
                active_console_id,
            ),
            None => return,
        };
        match subscription {
            Ok(subscription) => {
                if let Some(conn) = self.daemon.as_mut() {
                    conn.subscription = subscription;
                }
                self.ensure_active_console_attached();
            }
            Err(err) => self.handle_daemon_connection_error(&err),
        }
    }

    /// Drops the daemon connection and its dead subscription, detaches consoles and enables
    /// reconnect polling.
    fn drop_daemon_connection(&mut self) {
        self.daemon = None;
        self.detach_all_consoles();
        self.tick_poll.store(
            self.daemon.is_none() && self.socket.is_some(),
            Ordering::Release,
        );
    }

    fn handle_daemon_connection_error(&mut self, err: &ClientError) {
        self.drop_daemon_connection();
        match err {
            ClientError::Unavailable(_) | ClientError::Eof | ClientError::Io(_) => {
                self.set_unavailable_status(Some(&err.summary()));
            }
            _ => self.record_error(err),
        }
    }

    fn apply_snapshot_projects(&mut self, projects: ProjectList) {
        self.projects = projects;
        let selected_exists = self
            .selected_project
            .as_ref()
            .is_some_and(|selected| self.projects.contains(selected));
        if !selected_exists {
            self.selected_project = self
                .projects
                .entries()
                .first()
                .map(|entry| entry.path.clone());
        }
    }

    fn apply_snapshot(&mut self, sessions: Vec<SessionSummary>) {
        let snapshot_ids: BTreeSet<String> = sessions
            .iter()
            .map(|summary| summary.id.as_str().to_owned())
            .collect();
        let stale: Vec<String> = self
            .session_tabs
            .tabs()
            .iter()
            .filter(|tab| !snapshot_ids.contains(&tab.id))
            .map(|tab| tab.id.clone())
            .collect();
        for id in stale {
            self.remove_tab_locally(&id);
        }
        let restore_ids: BTreeSet<String> = self
            .pending_ui_state
            .as_ref()
            .map(|state| state.tabs.iter().cloned().collect())
            .unwrap_or_default();
        self.known_sessions.clear();
        self.suppress_ui_state_persist = true;
        for summary in sessions {
            let id = summary.id.as_str().to_owned();
            let open = self.session_tabs.tabs().iter().any(|tab| tab.id == id);
            let restore = restore_ids.contains(&id);
            if open || is_live_session_state(summary.state) || restore {
                self.upsert_daemon_session(summary, false, restore);
            } else {
                self.known_sessions.insert(id, summary);
            }
        }
        self.suppress_ui_state_persist = false;
        if let Some(state) = self.pending_ui_state.take() {
            self.session_tabs.reorder(&state.tabs);
            if let Some(active) = state.active.as_deref() {
                self.session_tabs.activate(active);
            }
        }
        self.sync_active_console_handle();
        self.detach_inactive_consoles();
        self.persist_ui_state();
    }

    fn upsert_daemon_session(&mut self, summary: SessionSummary, activate: bool, restore: bool) {
        let id = summary.id.as_str().to_owned();
        let active_before = self.session_tabs.active().map(str::to_owned);
        self.known_sessions.insert(id.clone(), summary.clone());
        let already_open = self.session_tabs.tabs().iter().any(|tab| tab.id == id);
        if !activate && !already_open && !restore && !is_live_session_state(summary.state) {
            return;
        }
        let previous_active = self.session_tabs.active().map(str::to_owned);
        let title = summary
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("{} {id}", i18n::session_default_title()));

        self.session_tabs
            .open(id.clone(), summary.project_path.clone(), title.clone());
        self.project_sessions
            .open(id.clone(), summary.project_path.clone(), title.clone());
        if !activate {
            if let Some(previous) = previous_active.as_deref() {
                self.session_tabs.activate(previous);
            }
        }
        // Keep the event-reader filter in sync as soon as the active tab changes; detaching and
        // snapshotting happens below (or in the caller) before any console is re-attached.
        self.sync_active_console_handle();
        self.session_tabs.apply_state(&id, summary.state);
        self.project_sessions.apply_state(&id, summary.state);

        let last_error = summary.last_error.clone();
        if let Some(pane) = self.session_panes.get_mut(&id) {
            pane.project = Some(summary.project_path.clone());
            pane.title.clone_from(&title);
            if let Some(console) = pane.console.as_mut() {
                console.set_state(summary.state);
                console.set_last_error(last_error);
            }
        } else {
            self.session_panes.insert(
                id.clone(),
                PaneContent {
                    project: Some(summary.project_path.clone()),
                    title: title.clone(),
                    session_id: Some(id.clone()),
                    console: None,
                },
            );
        }

        if activate {
            self.sync_active_tab_before_snapshot();
            self.ensure_console_attached(&id);
        } else if self.session_tabs.active() != active_before.as_deref() {
            self.sync_active_console_handle();
        }
        if self.session_tabs.active() != active_before.as_deref() {
            self.write_focus();
        }
        if !already_open || self.session_tabs.active() != active_before.as_deref() {
            self.persist_ui_state();
        }
    }

    fn handle_daemon_event(&mut self, event: hive_ipc::Event) {
        use hive_ipc::event_names;
        match event.event.as_str() {
            event_names::SESSION_OUTPUT => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(seq) = event.data.get("seq").and_then(Value::as_u64) else {
                    return;
                };
                let Some(data) = event.data.get("data").and_then(Value::as_str) else {
                    return;
                };
                let Ok(bytes) = hive_ipc::decode_bytes(data) else {
                    return;
                };
                if let Some(console) = self
                    .session_panes
                    .get_mut(id)
                    .and_then(|pane| pane.console.as_mut())
                {
                    if console.attached {
                        console.feed(seq, &bytes);
                    }
                }
            }
            event_names::SESSIONS_CREATED | event_names::SESSIONS_UPDATED => {
                let Some(session) = event.data.get("session").cloned() else {
                    return;
                };
                let Ok(summary) = serde_json::from_value::<SessionSummary>(session) else {
                    return;
                };
                let active_before = self.session_tabs.active().map(str::to_owned);
                if self.page == AppPage::History {
                    self.history.upsert(summary.clone());
                }
                self.upsert_daemon_session(summary, false, false);
                if self.session_tabs.active() != active_before.as_deref() {
                    self.ensure_active_console_attached();
                }
            }
            event_names::SESSIONS_REMOVED => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let id = id.to_owned();
                self.remove_tab_locally(&id);
            }
            event_names::SESSION_STATE => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(state) = event
                    .data
                    .get("state")
                    .and_then(Value::as_str)
                    .and_then(|state| state.parse::<SessionState>().ok())
                else {
                    return;
                };
                let id = id.to_owned();
                self.apply_session_state(&id, state);
            }
            event_names::SESSION_QUEUE => {}
            _ => {}
        }
    }

    fn apply_session_state(&mut self, session_id: &str, state: SessionState) {
        self.session_tabs.apply_state(session_id, state);
        self.project_sessions.apply_state(session_id, state);
        if let Some(console) = self
            .session_panes
            .get_mut(session_id)
            .and_then(|pane| pane.console.as_mut())
        {
            console.set_state(state);
        }
    }

    fn record_error(&mut self, err: &ClientError) {
        self.set_error_status(
            format!("{}: {}", i18n::request_failed(), one_line(&err.summary())),
            &err.details(),
        );
    }

    fn set_error_status(&mut self, status: String, details: &str) {
        self.status = Some(status);
        self.error_details = Some(one_line(details));
        self.details_open = false;
    }

    fn clear_status(&mut self) {
        self.status = None;
        self.error_details = None;
        self.details_open = false;
    }

    fn set_plain_status(&mut self, status: String) {
        self.status = Some(status);
        self.error_details = None;
        self.details_open = false;
    }

    fn set_unavailable_status(&mut self, detail: Option<&str>) {
        self.status = Some(
            match detail.map(str::trim).filter(|text| !text.is_empty()) {
                Some(detail) => format!("{} ({})", i18n::daemon_unavailable(), one_line(detail)),
                None => i18n::daemon_unavailable().to_owned(),
            },
        );
        self.error_details = detail
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(one_line);
        if self.error_details.is_none() {
            self.details_open = false;
        }
    }

    fn activate_tab(&mut self, id: &str) {
        if !self.session_tabs.tabs().iter().any(|tab| tab.id == id) {
            return;
        }
        if self.session_tabs.active() != Some(id) {
            self.session_tabs.activate(id);
            // Handle update -> detach old console -> snapshot for the new active tab.
            self.sync_active_tab_before_snapshot();
            self.write_focus();
        }
        self.ensure_console_attached(id);
        self.persist_ui_state();
    }

    fn activate_next_tab(&mut self) {
        let tabs = self.session_tabs.tabs();
        if tabs.is_empty() {
            return;
        }
        let next_id = match self
            .session_tabs
            .active()
            .and_then(|active| tabs.iter().position(|tab| tab.id == active))
        {
            Some(index) => tabs[(index + 1) % tabs.len()].id.clone(),
            None => tabs[0].id.clone(),
        };
        self.activate_tab(&next_id);
    }

    fn request_close_tab(&mut self, id: String) {
        let Some(tab) = self.session_tabs.tabs().iter().find(|tab| tab.id == id) else {
            return;
        };
        if matches!(
            tab.state,
            SessionState::Starting
                | SessionState::Idle
                | SessionState::Running
                | SessionState::WaitingUser
                | SessionState::Compacting
        ) {
            self.close_all_overlays();
            self.pending_close = Some(id);
        } else {
            self.pending_close = None;
            self.close_tab_now(&id);
        }
    }

    fn close_tab_now(&mut self, id: &str) {
        if self.daemon.is_some() {
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.sessions_close(id, true),
                None => Ok(()),
            };
            if let Err(err) = result {
                self.record_error(&err);
            }
        }
        self.remove_tab_locally(id);
    }

    fn remove_tab_locally(&mut self, id: &str) {
        let was_active = self.session_tabs.active() == Some(id);
        self.session_panes.remove(id);
        if self.pending_close.as_deref() == Some(id) {
            self.pending_close = None;
        }
        self.session_tabs.close(id);
        self.project_sessions.close(id);
        self.sync_active_console_handle();
        self.detach_inactive_consoles();
        if was_active {
            self.ensure_active_console_attached();
            self.write_focus();
        }
        self.persist_ui_state();
    }

    fn select_project(&mut self, path: PathBuf) {
        self.selected_project = Some(path);
        self.folder_picker = None;
    }

    fn open_settings(&mut self) {
        self.close_all_overlays();
        self.settings = Some(SettingsDraft::from_config(&self.config));
    }

    /// Whether a GUI-driven installation is currently in flight.
    fn install_in_progress(&self) -> bool {
        matches!(self.update_state, UpdateState::Installing { .. })
    }

    /// Opens the update dialog only while an update is available, replacing any other overlay.
    fn open_update_dialog(&mut self) {
        if !matches!(self.update_state, UpdateState::Available { .. }) {
            return;
        }
        self.close_all_overlays();
        self.update_dialog_open = true;
    }

    /// Starts a background update check; a check already in flight or an installation in
    /// progress is left untouched (a check must never clobber the install state or hide the
    /// undismissable install dialog).
    pub fn start_update_check(&mut self) {
        if matches!(self.update_state, UpdateState::Checking) || self.install_in_progress() {
            return;
        }
        self.update_request_id += 1;
        let request_id = self.update_request_id;
        self.update_state = UpdateState::Checking;
        self.update_dialog_open = false;
        let sender = self.update_tx.clone();
        let wake = self.tick_wake.clone();
        let api_base = self.update_api_base.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-update".to_owned())
            .spawn(move || {
                let result = hive_update::check_latest(hive_core::VERSION, &api_base);
                let _ = sender.send(UpdateCheckResult { request_id, result });
                wake.notify();
            });
        if spawned.is_err() {
            self.update_result = None;
            self.update_state = UpdateState::Failed;
        }
    }

    /// Downloads, verifies and installs the pending update into the user prefix.
    fn install_update(&mut self) {
        let latest = match &self.update_state {
            UpdateState::Available { latest } | UpdateState::InstallFailed { latest, .. } => {
                latest.clone()
            }
            _ => return,
        };
        let Some(result) = self.update_result.clone() else {
            return;
        };
        // Accepted: show the progress/result dialog even when the install was started from the
        // Settings overlay, so progress, failures and the Restart Hive action stay visible.
        self.clear_console_selections();
        self.update_dialog_open = true;
        let Some(prefix) = self.update_prefix.clone() else {
            self.update_state = UpdateState::InstallFailed {
                latest,
                message: i18n::update_home_missing().to_owned(),
            };
            return;
        };
        self.install_request_id += 1;
        let request_id = self.install_request_id;
        self.update_state = UpdateState::Installing {
            latest: latest.clone(),
            phase: InstallPhase::Downloading,
        };
        let sender = self.install_tx.clone();
        let wake = self.tick_wake.clone();
        let api_base = self.update_api_base.clone();
        let reload_manager = self.update_reload_manager;
        let socket = self.socket.clone();
        let thread_latest = latest.clone();
        let spawned = std::thread::Builder::new()
            .name("hive-ui-update-install".to_owned())
            .spawn(move || {
                let send_progress = |phase: InstallPhase| {
                    let _ = sender.send(UpdateInstallEvent::Progress { request_id, phase });
                    wake.notify();
                };
                send_progress(InstallPhase::Downloading);
                let outcome: Result<String, String> = (|| {
                    let staged = hive_update::stage_release(&api_base, &result)
                        .map_err(|err| err.to_string())?;
                    send_progress(InstallPhase::Installing);
                    staged
                        .install_with_layout(&prefix, hive_update::InstallLayout::User)
                        .map_err(|err| err.to_string())?;
                    if reload_manager {
                        hive_update::daemon::reload_user_manager();
                    }
                    if let Some(socket) = socket.as_deref() {
                        if hive_update::daemon::daemon_alive(socket) {
                            send_progress(InstallPhase::Restarting);
                            if let Err(err) = hive_update::daemon::restart_daemon(&prefix, socket) {
                                return Err(format!(
                                    "hive {thread_latest} is installed, but the daemon did not restart: {err}"
                                ));
                            }
                        }
                    }
                    Ok(thread_latest.clone())
                })();
                let _ = sender.send(UpdateInstallEvent::Finished {
                    request_id,
                    latest: thread_latest,
                    result: outcome,
                });
                wake.notify();
            });
        if let Err(err) = spawned {
            self.update_state = UpdateState::InstallFailed {
                latest,
                message: err.to_string(),
            };
        }
    }

    /// Spawns the installed `hive` binary detached and exits; failures set a status line.
    fn restart_app(&mut self) {
        let Some(prefix) = self.update_prefix.clone() else {
            self.set_error_status(i18n::update_home_missing().to_owned(), "");
            return;
        };
        let binary = prefix.join("bin").join("hive");
        let spawned = ProcessCommand::new(&binary)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                let details = format!("cannot start {}: {err}", binary.display());
                let message = i18n::update_restart_failed(&err.to_string());
                self.set_error_status(message, &details);
            }
        }
    }

    fn drain_update_results(&mut self) {
        while let Ok(fetched) = self.update_rx.try_recv() {
            if fetched.request_id != self.update_request_id || self.install_in_progress() {
                continue;
            }
            self.update_state = match fetched.result {
                Ok(result) if result.update_available => {
                    let latest = result.latest.clone();
                    self.update_result = Some(result);
                    UpdateState::Available { latest }
                }
                Ok(result) => {
                    self.update_result = None;
                    UpdateState::UpToDate {
                        latest: result.latest,
                    }
                }
                Err(_) => {
                    self.update_result = None;
                    UpdateState::Failed
                }
            };
            if !matches!(self.update_state, UpdateState::Available { .. }) {
                self.update_dialog_open = false;
            }
        }
        while let Ok(event) = self.install_rx.try_recv() {
            match event {
                UpdateInstallEvent::Progress { request_id, phase } => {
                    if request_id != self.install_request_id {
                        continue;
                    }
                    if let UpdateState::Installing { phase: current, .. } = &mut self.update_state {
                        *current = phase;
                    }
                }
                UpdateInstallEvent::Finished {
                    request_id,
                    latest,
                    result,
                } => {
                    if request_id != self.install_request_id {
                        continue;
                    }
                    self.update_state = match result {
                        Ok(version) => UpdateState::Installed { latest: version },
                        Err(message) => UpdateState::InstallFailed { latest, message },
                    };
                }
            }
        }
    }

    /// Closes every overlay except the settings draft (used when opening a settings dropdown
    /// select, which intentionally nests inside the settings modal). Also clears console mouse
    /// selections: every overlay opener goes through this path (directly or via
    /// [`App::close_all_overlays`]) before setting its overlay field, so opening any modal drops
    /// a selection behind its scrim.
    fn close_overlays_keeping_settings(&mut self) {
        self.clear_console_selections();
        self.close_project_palette();
        self.command_palette = None;
        self.shortcuts_open = false;
        self.folder_picker = None;
        self.select = None;
        if !self.install_in_progress() {
            self.update_dialog_open = false;
        }
        self.pending_close = None;
        if self.action_dialog.is_some() {
            self.close_action_dialog();
        }
    }

    /// Closes every overlay so that openers can enforce a single-overlay invariant: a new
    /// overlay always replaces whatever was open before it, never stacking on top.
    fn close_all_overlays(&mut self) {
        self.close_overlays_keeping_settings();
        self.settings = None;
    }

    /// Closes the visually topmost overlay, in the strict reverse of [`App::view`]'s stacking
    /// order: select, settings, update dialog, action dialog, folder picker, command palette,
    /// shortcuts, project palette. Returns `true` when an overlay was handled.
    fn close_topmost_overlay(&mut self) -> bool {
        if self.select.take().is_some() {
            return true;
        }
        if self.settings.take().is_some() {
            return true;
        }
        if self.update_dialog_open {
            if self.install_in_progress() {
                return false;
            }
            self.update_dialog_open = false;
            return true;
        }
        if self.action_dialog.is_some() {
            let terminal = self.action_dialog.as_ref().is_some_and(|dialog| {
                matches!(
                    dialog.state,
                    ActionDialogState::Cancelled
                        | ActionDialogState::Done(_)
                        | ActionDialogState::Failed(_)
                )
            });
            if terminal {
                self.close_action_dialog();
            } else {
                self.cancel_action_dialog();
            }
            return true;
        }
        if self.folder_picker.take().is_some() {
            return true;
        }
        if self.command_palette.take().is_some() {
            return true;
        }
        if self.shortcuts_open {
            self.shortcuts_open = false;
            return true;
        }
        if self.palette_open {
            self.close_project_palette();
            return true;
        }
        false
    }

    fn toggle_theme(&mut self) {
        self.theme.toggle();
    }

    fn handle_link(&mut self, url: &str) {
        if let Some(mut command) = web_link_command(url) {
            let _ = command.spawn();
        }
    }

    fn open_command_palette(&mut self) -> Task<Message> {
        let blocked = self.action_dialog.is_some()
            || self.folder_picker.is_some()
            || self.settings.is_some()
            || self.update_dialog_open
            || self.select.is_some()
            || self.pending_close.is_some()
            || self.shortcuts_open;
        if blocked {
            return Task::none();
        }
        self.close_all_overlays();
        self.command_palette = Some(CommandPalette::new(&self.projects, &self.session_tabs));
        iced::widget::operation::focus(views::command_palette::input_id())
    }

    fn command_palette_move_up(&mut self) {
        if let Some(palette) = self.command_palette.as_mut() {
            palette.move_up();
        }
    }

    fn command_palette_move_down(&mut self) {
        if let Some(palette) = self.command_palette.as_mut() {
            palette.move_down();
        }
    }

    fn submit_command_palette(&mut self) {
        let item = self
            .command_palette
            .as_ref()
            .and_then(CommandPalette::submit);
        if let Some(item) = item {
            self.run_command_palette_item(item);
        }
    }

    fn select_command_palette_item(&mut self, index: usize) {
        let item = self
            .command_palette
            .as_ref()
            .and_then(|palette| palette.item_at(index));
        if let Some(item) = item {
            self.run_command_palette_item(item);
        }
    }

    fn run_command_palette_item(&mut self, item: PaletteItem) {
        self.command_palette = None;
        match item {
            PaletteItem::Command(command) => self.run_command_palette_command(command),
            PaletteItem::Project(path) => self.select_project(path),
            PaletteItem::Session(id) => {
                self.page = AppPage::Workspace;
                self.activate_tab(&id);
            }
        }
    }

    fn run_command_palette_command(&mut self, command: Command) {
        match command {
            Command::NewSession => self.open_new_session(),
            Command::OpenHistory => self.open_history(),
            Command::OpenSubs => self.open_subs(),
            Command::OpenModules => self.open_modules(),
            Command::OpenTerminal => self.open_terminal(),
            Command::OpenSettings => self.open_settings(),
            Command::ToggleTheme => self.toggle_theme(),
            Command::ShowShortcuts => self.toggle_shortcuts(),
            Command::OpenProjectPalette => self.open_project_palette(),
        }
    }

    fn toggle_shortcuts(&mut self) {
        if self.shortcuts_open {
            self.shortcuts_open = false;
            return;
        }
        self.close_all_overlays();
        self.shortcuts_open = true;
    }

    fn open_project_palette(&mut self) {
        self.close_all_overlays();
        self.palette_open = true;
        self.palette_filter.clear();
    }

    fn close_project_palette(&mut self) {
        self.palette_open = false;
        self.palette_filter.clear();
    }

    fn submit_project_palette(&mut self) {
        let path = views::palette::matching(&self.projects, &self.palette_filter)
            .first()
            .map(|entry| entry.path.clone());
        if let Some(path) = path {
            self.select_project(path);
            self.close_project_palette();
        }
    }

    fn write_focus(&self) {
        let Some(path) = &self.focus_file else {
            return;
        };
        write_focus_file(path, self.focused, self.session_tabs.active());
    }

    fn persist_ui_state(&self) {
        let Some(path) = self.ui_state_file.as_deref() else {
            return;
        };
        if self.pending_ui_state.is_some()
            || self.daemon.is_none()
            || self.suppress_ui_state_persist
        {
            return;
        }
        let state = UiState {
            tabs: self
                .session_tabs
                .tabs()
                .iter()
                .map(|tab| tab.id.clone())
                .collect(),
            active: self.session_tabs.active().map(str::to_owned),
        };
        ui_state::save(path, &state);
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs the GUI application.
pub fn run() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title(App::title)
        .font(iced_fonts::LUCIDE_FONT_BYTES)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size(iced::Size::new(1280.0, 800.0))
        .run()
}

fn fetch_subs_status(socket: &Path, refresh: bool) -> Result<(SubsStatus, QuotaLog), ClientError> {
    let mut client = DaemonClient::connect(socket)?;
    client.subs_status(refresh)
}

fn fetch_modules_list(socket: &Path) -> Result<Value, ClientError> {
    let mut client = DaemonClient::connect(socket)?;
    client.modules_list()
}

fn fetch_module_items(socket: &Path, module: &str, refresh: bool) -> Result<Value, ClientError> {
    let mut client = DaemonClient::connect(socket)?;
    let filter: Option<Filter> = None;
    client.modules_items(module, filter, refresh)
}

fn fetch_module_item(socket: &Path, module: &str, item: &str) -> Result<Value, ClientError> {
    let mut client = DaemonClient::connect(socket)?;
    client.modules_item(module, item)
}

fn fetch_module_action(
    socket: &Path,
    module: &str,
    item: &str,
    action: &str,
    payload: Value,
    dry_run: bool,
) -> Result<Value, ClientError> {
    let mut client = DaemonClient::connect(socket)?;
    client.modules_act(module, item, action, payload, dry_run)
}

fn parse_action_outcome(outcome: Value, dry_run: bool) -> Result<ActionResult, ModuleError> {
    let status = outcome
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let queued = outcome
        .get("queued")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let error = outcome
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|reason| !reason.is_empty());
    if let Some(error) = error {
        return Err(ModuleError::Failed(error.to_owned()));
    }
    if status == "failed" {
        return Err(ModuleError::Failed(
            i18n::action_dialog_action_failed().to_owned(),
        ));
    }
    if status == "skipped" {
        return Err(ModuleError::Rejected(
            i18n::action_dialog_skipped().to_owned(),
        ));
    }
    if let Some(result) = outcome.get("result").filter(|value| !value.is_null()) {
        return serde_json::from_value::<ActionResult>(result.clone()).map_err(|err| {
            ModuleError::Failed(format!("{}: {err}", i18n::action_dialog_invalid_result()))
        });
    }
    if queued || status == "queued" {
        return Ok(ActionResult {
            message: i18n::action_dialog_queued().to_owned(),
            dry_run,
            payload_preview: None,
        });
    }
    Err(ModuleError::Failed(
        i18n::action_dialog_missing_result().to_owned(),
    ))
}

fn non_empty_filter(value: String) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn trimmed_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_live_session_state(state: SessionState) -> bool {
    matches!(
        state,
        SessionState::Starting
            | SessionState::Idle
            | SessionState::Running
            | SessionState::WaitingUser
            | SessionState::Compacting
            | SessionState::Queued
    )
}

#[derive(serde::Deserialize)]
struct SnapshotProject {
    path: PathBuf,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_project_valid")]
    valid: bool,
    #[serde(default)]
    last_used: Option<i64>,
}

fn default_project_valid() -> bool {
    true
}

fn parse_snapshot(
    snapshot: &Value,
) -> Result<(u64, Vec<SessionSummary>, ProjectList), serde_json::Error> {
    let seq = snapshot.get("seq").and_then(Value::as_u64).unwrap_or(0);
    let sessions = match snapshot.get("sessions") {
        Some(value) => serde_json::from_value::<Vec<SessionSummary>>(value.clone())?,
        None => Vec::new(),
    };
    let projects = match snapshot.get("projects") {
        Some(value) => {
            let entries: Vec<SnapshotProject> = serde_json::from_value(value.clone())?;
            ProjectList::from_entries(entries.into_iter().map(|project| {
                let name = project
                    .name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| {
                        project
                            .path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| project.path.to_string_lossy().into_owned())
                    });
                ProjectEntry {
                    path: project.path,
                    name,
                    valid: project.valid,
                    last_used_at: project.last_used,
                }
            }))
        }
        None => ProjectList::default(),
    };
    Ok((seq, sessions, projects))
}

fn load_config(paths: Option<&Paths>) -> Config {
    let Some(paths) = paths else {
        return Config::default();
    };
    if !paths.config_file.is_file() {
        return Config::default();
    }
    Config::load(&paths.config_file).unwrap_or_default()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

static FOCUS_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomically writes `state_dir/focus.json`; errors are ignored so focus reporting never
/// interrupts the UI or pollutes the status line.
fn write_focus_file(path: &Path, focused: bool, session: Option<&str>) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let payload = json!({
        "focused": focused,
        "session": session,
    });
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "focus.json".to_owned());
    let seq = FOCUS_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path =
        path.with_file_name(format!(".{}.tmp-{}-{}", file_name, std::process::id(), seq));
    if std::fs::write(&temp_path, bytes).is_err() {
        let _ = std::fs::remove_file(&temp_path);
        return;
    }
    if std::fs::rename(&temp_path, path).is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
}

fn is_not_live_error(err: &ClientError) -> bool {
    matches!(
        err,
        ClientError::Daemon(ipc)
            if ipc.code == hive_ipc::ErrorCode::InvalidRequest
                && ipc.message.contains("is not live")
    )
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone)]
struct TickKey {
    wake: Arc<Wake>,
    poll: Arc<AtomicBool>,
}

impl std::hash::Hash for TickKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.wake) as usize).hash(state);
        (Arc::as_ptr(&self.poll) as usize).hash(state);
    }
}

fn tick_stream(key: &TickKey) -> iced::futures::channel::mpsc::UnboundedReceiver<Message> {
    let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
    let wake = Arc::clone(&key.wake);
    let poll = Arc::clone(&key.poll);
    let _ = std::thread::Builder::new()
        .name("hive-ui-tick".to_owned())
        .spawn(move || {
            let mut last_poll: Option<Instant> = None;
            let mut last_tick: Option<Instant> = None;
            let mut pending = false;
            loop {
                let now = Instant::now();
                let cooldown = last_tick.and_then(|last| {
                    let elapsed = now.saturating_duration_since(last);
                    (elapsed < MIN_TICK_INTERVAL).then(|| MIN_TICK_INTERVAL - elapsed)
                });
                let poll_due = poll.load(Ordering::Acquire)
                    && last_poll.is_none_or(|last| last.elapsed() >= RECONNECT_POLL_INTERVAL);
                if (pending || poll_due) && cooldown.is_none() {
                    if poll_due {
                        last_poll = Some(now);
                    }
                    pending = false;
                    last_tick = Some(now);
                    if sender.unbounded_send(Message::Tick).is_err() {
                        break;
                    }
                    continue;
                }
                // Wait for a notification or the next check. During the cooldown a notification
                // stays pending and is coalesced into the next allowed tick.
                let timeout = match cooldown {
                    Some(remaining) => remaining.min(TICK_INTERVAL),
                    None => TICK_INTERVAL,
                };
                let timeout = if timeout.is_zero() {
                    Duration::from_millis(1)
                } else {
                    timeout
                };
                let woke = wake.wait_timeout(timeout);
                // The subscription owning the receiver may be dropped while idle; exit promptly
                // instead of waking up every tick forever.
                if sender.is_closed() {
                    break;
                }
                if woke {
                    pending = true;
                }
            }
        });
    receiver
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsoleScrollKey {
    PageUp,
    PageDown,
    Top,
    Bottom,
}

fn console_scroll_key(event: &iced::keyboard::Event) -> Option<ConsoleScrollKey> {
    let iced::keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.shift() || modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    use iced::keyboard::key::Named;
    match key.as_ref() {
        iced::keyboard::Key::Named(Named::PageUp) => Some(ConsoleScrollKey::PageUp),
        iced::keyboard::Key::Named(Named::PageDown) => Some(ConsoleScrollKey::PageDown),
        iced::keyboard::Key::Named(Named::Home) => Some(ConsoleScrollKey::Top),
        iced::keyboard::Key::Named(Named::End) => Some(ConsoleScrollKey::Bottom),
        _ => None,
    }
}

fn paste_shortcut(event: &iced::keyboard::Event) -> bool {
    let iced::keyboard::Event::KeyPressed {
        key,
        modified_key,
        physical_key,
        modifiers,
        ..
    } = event
    else {
        return false;
    };
    if !modifiers.control() || modifiers.alt() || modifiers.logo() {
        return false;
    }
    let is_v = |key: &iced::keyboard::Key| matches!(key, iced::keyboard::Key::Character(character) if character.eq_ignore_ascii_case("v"));
    let physical_v = matches!(
        physical_key,
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyV)
    );
    physical_v || is_v(key) || is_v(modified_key)
}

fn raw_shortcut(event: &iced::keyboard::Event) -> Option<Action> {
    match event {
        iced::keyboard::Event::KeyPressed { key, modifiers, .. } => {
            let key = key_name(key)?;
            shortcut_for(&KeyCombo {
                ctrl: modifiers.control(),
                key,
            })
        }
        _ => None,
    }
}

fn key_name(key: &iced::keyboard::Key) -> Option<String> {
    use iced::keyboard::key::Named;
    match key.as_ref() {
        iced::keyboard::Key::Named(Named::Tab) => Some("tab".to_owned()),
        iced::keyboard::Key::Named(Named::Escape) => Some("esc".to_owned()),
        iced::keyboard::Key::Named(Named::Enter) => Some("enter".to_owned()),
        iced::keyboard::Key::Character(character) => Some(character.to_lowercase()),
        _ => None,
    }
}

fn is_web_link(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|character| character.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = trimmed.split_once(':') else {
        return false;
    };
    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && rest.starts_with("//")
}

/// Builds the browser command for a web link, or `None` for anything that is not http(s).
///
/// The command is only constructed here; [`App::handle_link`] is the single caller that spawns
/// it, so non-web URLs never reach `xdg-open`.
fn web_link_command(url: &str) -> Option<ProcessCommand> {
    if !is_web_link(url) {
        return None;
    }
    let mut command = ProcessCommand::new("xdg-open");
    command
        .arg(url.trim())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_new_session_keeps_tab_and_has_no_console_until_daemon_attaches() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        assert_eq!(id, "session-1");
        assert_eq!(app.active_pane_title(), Some("Session 1"));
        assert!(app.active_console().is_none());
        let pane = app.session_panes.get(&id).expect("session pane");
        assert_eq!(pane.session_id.as_deref(), Some("session-1"));
        assert!(pane.console.is_none());
    }

    #[test]
    fn grid_size_accounts_for_sidebar_toolbar_session_header_and_tab_strip() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        // No active session yet: the context panel is hidden even with the preference open.
        let (cols, rows) = app.current_grid_size();
        assert_eq!(
            (cols, rows),
            console::grid_size(
                1280.0 - SIDEBAR_WIDTH - WORKSPACE_CHROME,
                800.0
                    - TOOLBAR_HEIGHT
                    - SESSION_HEADER_HEIGHT
                    - TAB_STRIP_HEIGHT
                    - STATUS_BAR_HEIGHT
                    - WORKSPACE_CHROME
            )
        );

        // With an active session at 1280 px the context panel is visible and subtracts its width.
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let (cols, rows) = app.current_grid_size();
        assert_eq!(
            (cols, rows),
            console::grid_size(
                1280.0 - SIDEBAR_WIDTH - CONTEXT_PANEL_WIDTH - WORKSPACE_CHROME,
                800.0
                    - TOOLBAR_HEIGHT
                    - SESSION_HEADER_HEIGHT
                    - TAB_STRIP_HEIGHT
                    - STATUS_BAR_HEIGHT
                    - WORKSPACE_CHROME
            )
        );
        assert_eq!(SESSION_HEADER_HEIGHT, 50.0);
        assert_eq!(CONTEXT_PANEL_WIDTH, 312.0);
        assert_eq!(CONTEXT_PANEL_MIN_WINDOW_WIDTH, 1100.0);
    }

    fn sample_action_dialog() -> ActionDialog {
        ActionDialog::from_spec(hive_mod_api::ActionSpec {
            id: "demo".to_owned(),
            label: "Demo".to_owned(),
            side_effect: hive_mod_api::SideEffect::Read,
            requires_confirmation: false,
            fields: Vec::new(),
            idempotent_per: None,
            rate_limit_per_min: None,
        })
    }

    fn stacked_app() -> App {
        let mut app = App::local(Config::default());
        app.palette_open = true;
        app.shortcuts_open = true;
        app.command_palette = Some(CommandPalette::from_entries(Vec::new()));
        app.folder_picker = Some(FolderPicker::open("/"));
        app.action_dialog = Some(sample_action_dialog());
        app.action_dialog_context = Some(ActionDialogContext {
            module: "demo".to_owned(),
            item: "item".to_owned(),
        });
        let draft = SettingsDraft::from_config(&app.config);
        app.settings = Some(draft);
        app.update_dialog_open = true;
        app.select = Some(SearchSelect::new(
            SelectKind::HistoryState,
            "State",
            "Search",
            Vec::new(),
            None,
            "No matches",
        ));
        app.pending_close = Some("session-1".to_owned());
        app
    }

    #[test]
    fn close_topmost_overlay_matches_reverse_view_stacking_order() {
        let mut app = stacked_app();

        // 1. select (topmost in view())
        assert!(app.close_topmost_overlay());
        assert!(app.select.is_none());
        assert!(app.settings.is_some());
        assert!(app.action_dialog.is_some());
        assert!(app.folder_picker.is_some());
        assert!(app.command_palette.is_some());
        assert!(app.shortcuts_open);
        assert!(app.palette_open);

        // 2. settings
        assert!(app.close_topmost_overlay());
        assert!(app.settings.is_none());
        assert!(app.update_dialog_open);
        assert!(app.action_dialog.is_some());
        assert!(app.folder_picker.is_some());

        // 3. update dialog
        assert!(app.close_topmost_overlay());
        assert!(!app.update_dialog_open);
        assert!(app.action_dialog.is_some());
        assert!(app.folder_picker.is_some());

        // 4. action dialog in editing state cancels but stays open (old semantics)
        assert!(app.close_topmost_overlay());
        assert!(app
            .action_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.state == ActionDialogState::Cancelled));
        assert!(app.folder_picker.is_some());

        // 4. terminal action dialog closes
        assert!(app.close_topmost_overlay());
        assert!(app.action_dialog.is_none());
        assert!(app.action_dialog_context.is_none());
        assert!(app.folder_picker.is_some());

        // 5. folder picker
        assert!(app.close_topmost_overlay());
        assert!(app.folder_picker.is_none());
        assert!(app.command_palette.is_some());
        assert!(app.shortcuts_open);

        // 6. command palette
        assert!(app.close_topmost_overlay());
        assert!(app.command_palette.is_none());
        assert!(app.shortcuts_open);
        assert!(app.palette_open);

        // 7. shortcuts
        assert!(app.close_topmost_overlay());
        assert!(!app.shortcuts_open);
        assert!(app.palette_open);

        // 8. project palette
        assert!(app.close_topmost_overlay());
        assert!(!app.palette_open);
        assert!(!app.close_topmost_overlay());
    }

    #[test]
    fn close_topmost_overlay_closes_terminal_action_dialog_in_one_step() {
        let mut app = App::local(Config::default());
        let mut dialog = sample_action_dialog();
        dialog.state = ActionDialogState::Done("ok".to_owned());
        app.action_dialog = Some(dialog);
        assert!(app.close_topmost_overlay());
        assert!(app.action_dialog.is_none());
    }

    #[test]
    fn close_all_overlays_clears_every_overlay_field() {
        let mut app = stacked_app();
        app.close_all_overlays();
        assert!(!app.overlay_open());
        assert!(app.pending_close.is_none());
        assert!(app.action_dialog.is_none());
        assert!(app.action_dialog_context.is_none());
        assert!(app.folder_picker.is_none());
        assert!(app.command_palette.is_none());
        assert!(!app.shortcuts_open);
        assert!(!app.palette_open);
        assert!(app.settings.is_none());
        assert!(app.select.is_none());
        assert!(!app.update_dialog_open);
    }

    #[test]
    fn only_http_and_https_links_are_supported() {
        assert!(is_web_link("https://example.com/path?q=1"));
        assert!(is_web_link("HTTP://example.com"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("file:///etc/passwd"));
        assert!(!is_web_link("mailto:user@example.com"));
        assert!(!is_web_link("https://example.com\nmalicious"));
        assert!(!is_web_link(""));
        assert!(!is_web_link("not a link"));
    }

    #[test]
    fn tick_stream_wakes_promptly_on_notify_and_stays_quiet_without_it() {
        let key = TickKey {
            wake: Arc::new(Wake::new()),
            poll: Arc::new(AtomicBool::new(false)),
        };
        let wake = Arc::clone(&key.wake);
        let mut receiver = tick_stream(&key);

        // With polling disabled and no notification no Tick may be emitted.
        std::thread::sleep(Duration::from_millis(120));
        assert!(
            receiver.try_recv().is_err(),
            "tick_stream must not emit Tick without notify or poll"
        );

        let notified = Instant::now();
        wake.notify();
        let mut delivered = None;
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if let Ok(message) = receiver.try_recv() {
                delivered = Some(message);
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let message = delivered.expect("Tick must be delivered after wake.notify()");
        assert!(
            matches!(message, Message::Tick),
            "unexpected tick message: {message:?}"
        );
        assert!(
            notified.elapsed() < Duration::from_millis(40),
            "tick must be delivered promptly after notify: {:?}",
            notified.elapsed()
        );
    }

    #[test]
    fn tick_stream_coalesces_notify_bursts_into_bounded_ticks() {
        let key = TickKey {
            wake: Arc::new(Wake::new()),
            poll: Arc::new(AtomicBool::new(false)),
        };
        let wake = Arc::clone(&key.wake);
        let mut receiver = tick_stream(&key);

        // First tick after idle is delivered immediately.
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        wake.notify();
        let mut ticks = 0usize;
        let first_deadline = Instant::now() + Duration::from_millis(40);
        while Instant::now() < first_deadline {
            if receiver.try_recv().is_ok() {
                ticks += 1;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ticks, 1, "first tick after idle must be delivered promptly");
        assert!(
            started.elapsed() < Duration::from_millis(40),
            "first tick took {:?}",
            started.elapsed()
        );

        // A burst of notifications spanning ~60 ms coalesces into ticks at most once per
        // MIN_TICK_INTERVAL instead of one tick per notify.
        let burst_start = Instant::now();
        while burst_start.elapsed() < Duration::from_millis(60) {
            wake.notify();
            std::thread::sleep(Duration::from_millis(2));
        }
        let drain_deadline = Instant::now() + Duration::from_millis(120);
        while Instant::now() < drain_deadline {
            while receiver.try_recv().is_ok() {
                ticks += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            (1..=4).contains(&ticks),
            "burst must coalesce to a bounded number of ticks, got {ticks}"
        );

        // Once the burst is over and the pending tick was drained, the stream stays quiet.
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            receiver.try_recv().is_err(),
            "tick_stream must stay quiet after the burst is drained"
        );
    }

    fn key_v_event(modifiers: iced::keyboard::Modifiers) -> iced::keyboard::Event {
        let key = iced::keyboard::Key::Character("v".into());
        iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyV),
            location: iced::keyboard::Location::Standard,
            modifiers,
            text: Some("v".into()),
            repeat: false,
        }
    }

    fn cyrillic_key_v_event(modifiers: iced::keyboard::Modifiers) -> iced::keyboard::Event {
        let key = iced::keyboard::Key::Character("м".into());
        iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyV),
            location: iced::keyboard::Location::Standard,
            modifiers,
            text: Some("м".into()),
            repeat: false,
        }
    }

    fn scrolled_console(rows: u16, offset: usize) -> ConsolePane {
        let mut console = ConsolePane::new(20, rows);
        let mut output = String::new();
        for index in 0..20 {
            output.push_str(&format!("line-{index:02}\r\n"));
        }
        console.attach_replay(1, output.as_bytes(), 20, rows);
        console.scroll_up(offset);
        assert_eq!(console.scrollback_offset(), offset);
        console
    }

    #[test]
    fn paste_shortcut_detects_ctrl_v_and_ctrl_shift_v_only() {
        use iced::keyboard::Modifiers;
        assert!(paste_shortcut(&key_v_event(Modifiers::CTRL)));
        assert!(paste_shortcut(&key_v_event(
            Modifiers::CTRL | Modifiers::SHIFT
        )));
        assert!(!paste_shortcut(&key_v_event(Modifiers::empty())));
        assert!(!paste_shortcut(&key_v_event(Modifiers::SHIFT)));
        assert!(!paste_shortcut(&key_v_event(
            Modifiers::CTRL | Modifiers::ALT
        )));
        assert!(!paste_shortcut(&key_v_event(
            Modifiers::CTRL | Modifiers::LOGO
        )));

        // Russian layout reports Key::Character("м") with physical Code::KeyV.
        assert!(paste_shortcut(&cyrillic_key_v_event(Modifiers::CTRL)));
        assert!(paste_shortcut(&cyrillic_key_v_event(
            Modifiers::CTRL | Modifiers::SHIFT
        )));
        assert!(!paste_shortcut(&cyrillic_key_v_event(Modifiers::empty())));
        assert!(!paste_shortcut(&cyrillic_key_v_event(
            Modifiers::CTRL | Modifiers::ALT
        )));
    }

    #[test]
    fn clipboard_image_on_terminal_page_appends_path_and_ignores_text() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        let project = tempfile::tempdir().expect("project tempdir");
        app.selected_project = Some(project.path().to_path_buf());
        let _ = app.update(Message::OpenTerminal);
        let _ = app.update(Message::TerminalOpenTab);
        let tab_id = app.terminal_tabs.active().expect("active terminal tab");
        let target = PasteTarget::Terminal { tab_id };
        app.terminal_input = "echo hi".to_owned();

        app.apply_clipboard_content(&target, ClipboardContent::Text("from-clipboard".to_owned()));
        assert_eq!(app.terminal_input(), "echo hi");

        app.apply_clipboard_content(
            &target,
            ClipboardContent::Image(PathBuf::from("/tmp/hive-paste-20261228-120000-1.png")),
        );
        assert_eq!(
            app.terminal_input(),
            "echo hi /tmp/hive-paste-20261228-120000-1.png "
        );

        // An existing trailing space is not duplicated.
        app.terminal_input = "echo hi ".to_owned();
        app.apply_clipboard_content(
            &target,
            ClipboardContent::Image(PathBuf::from("/tmp/hive-paste-20261228-120000-2.png")),
        );
        assert_eq!(
            app.terminal_input(),
            "echo hi /tmp/hive-paste-20261228-120000-2.png "
        );

        app.apply_clipboard_content(&target, ClipboardContent::Empty);
        assert_eq!(
            app.terminal_input(),
            "echo hi /tmp/hive-paste-20261228-120000-2.png "
        );
    }

    #[test]
    fn clipboard_errors_are_reported_via_i18n_without_contents() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        let target = PasteTarget::Console {
            session_id: "none".to_owned(),
        };
        let send = |app: &App, result: ClipboardReadResult| {
            app.clipboard_tx
                .send(result)
                .expect("send clipboard result");
        };

        send(
            &app,
            ClipboardReadResult {
                target: target.clone(),
                result: Err(ClipboardError::Unavailable),
            },
        );
        app.drain_clipboard_results();
        assert_eq!(app.status(), Some(i18n::clipboard_unavailable()));
        assert!(app.error_details().is_none());

        send(
            &app,
            ClipboardReadResult {
                target: target.clone(),
                result: Err(ClipboardError::Timeout),
            },
        );
        app.drain_clipboard_results();
        assert_eq!(app.status(), Some(i18n::clipboard_timeout()));

        send(
            &app,
            ClipboardReadResult {
                target: target.clone(),
                result: Err(ClipboardError::Failed),
            },
        );
        app.drain_clipboard_results();
        assert_eq!(app.status(), Some(i18n::clipboard_failed()));

        send(
            &app,
            ClipboardReadResult {
                target,
                result: Ok(ClipboardContent::Empty),
            },
        );
        app.drain_clipboard_results();
        assert_eq!(app.status(), Some(i18n::clipboard_failed()));
    }

    #[test]
    fn console_paste_resets_scrollback_to_live_screen() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let session_id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        app.session_panes
            .get_mut(&session_id)
            .expect("session pane")
            .console = Some(scrolled_console(5, 2));
        let target = app.clipboard_paste_target().expect("paste target");
        assert_eq!(
            target,
            PasteTarget::Console {
                session_id: session_id.clone()
            }
        );

        app.apply_clipboard_content(&target, ClipboardContent::Text("pasted text".to_owned()));
        assert_eq!(
            app.session_console(&session_id)
                .expect("console")
                .scrollback_offset(),
            0
        );
    }

    #[test]
    fn console_scroll_is_ignored_while_overlay_open() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let session_id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        app.session_panes
            .get_mut(&session_id)
            .expect("session pane")
            .console = Some(scrolled_console(5, 2));
        let offset = |app: &App| {
            app.session_console(&session_id)
                .expect("console")
                .scrollback_offset()
        };
        assert_eq!(offset(&app), 2);

        // Without an overlay the wheel scroll message moves the console history.
        let _ = app.update(Message::ConsoleScroll(1));
        assert_eq!(offset(&app), 3);

        // A modal scrim must swallow the wheel: the hidden console keeps its offset.
        app.palette_open = true;
        assert!(app.overlay_open());
        let _ = app.update(Message::ConsoleScroll(3));
        assert_eq!(
            offset(&app),
            3,
            "ConsoleScroll must not scroll the console while an overlay is open"
        );
        let _ = app.update(Message::ConsoleScroll(-3));
        assert_eq!(offset(&app), 3);

        // Closing the overlay restores wheel scrolling.
        app.palette_open = false;
        let _ = app.update(Message::ConsoleScroll(2));
        assert_eq!(offset(&app), 5);
    }

    #[test]
    fn clipboard_paste_target_is_fixed_at_press_and_drops_stale_page_or_session() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let session_id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        app.session_panes
            .get_mut(&session_id)
            .expect("session pane")
            .console = Some(scrolled_console(5, 2));
        let target = app.clipboard_paste_target().expect("paste target");

        // Navigating away while the clipboard read is in flight must not paste into the
        // newly opened page (and must not reset or feed the old console).
        let _ = app.update(Message::OpenTerminal);
        app.clipboard_tx
            .send(ClipboardReadResult {
                target,
                result: Ok(ClipboardContent::Text("late paste".to_owned())),
            })
            .expect("send clipboard result");
        app.drain_clipboard_results();
        assert_eq!(
            app.session_console(&session_id)
                .expect("console")
                .scrollback_offset(),
            2
        );
        assert_eq!(app.terminal_input(), "");

        // Switching to another session tab during the read drops the result for the old one.
        let mut app = App::local(Config::default());
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let first = app.session_tabs.active().expect("first session").to_owned();
        app.session_panes
            .get_mut(&first)
            .expect("first pane")
            .console = Some(scrolled_console(5, 2));
        let stale_target = app.clipboard_paste_target().expect("paste target");
        let _ = app.update(Message::NewSession);
        let second = app
            .session_tabs
            .active()
            .expect("second session")
            .to_owned();
        assert_ne!(first, second);
        app.session_panes
            .get_mut(&second)
            .expect("second pane")
            .console = Some(scrolled_console(5, 3));
        app.clipboard_tx
            .send(ClipboardReadResult {
                target: stale_target,
                result: Ok(ClipboardContent::Text("wrong session".to_owned())),
            })
            .expect("send clipboard result");
        app.drain_clipboard_results();
        assert_eq!(
            app.session_console(&first)
                .expect("first console")
                .scrollback_offset(),
            2
        );
        assert_eq!(
            app.session_console(&second)
                .expect("second console")
                .scrollback_offset(),
            3
        );
    }

    #[test]
    fn clipboard_paste_target_drops_detached_console_and_switched_terminal_tab() {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        let _ = app.update(Message::NewSession);
        let session_id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        app.session_panes
            .get_mut(&session_id)
            .expect("session pane")
            .console = Some(scrolled_console(5, 2));
        let target = app.clipboard_paste_target().expect("paste target");
        app.session_console_mut(&session_id)
            .expect("console")
            .detach();
        app.apply_clipboard_content(&target, ClipboardContent::Text("detached".to_owned()));
        assert_eq!(
            app.session_console(&session_id)
                .expect("console")
                .scrollback_offset(),
            2
        );

        // Terminal target is bound to the active terminal tab, not just the Terminal page.
        let mut app = App::local(Config::default());
        let project = tempfile::tempdir().expect("project tempdir");
        app.selected_project = Some(project.path().to_path_buf());
        let _ = app.update(Message::OpenTerminal);
        let _ = app.update(Message::TerminalOpenTab);
        let first_tab = app.terminal_tabs.active().expect("first tab");
        let target = app.clipboard_paste_target().expect("terminal target");
        assert_eq!(target, PasteTarget::Terminal { tab_id: first_tab });
        let _ = app.update(Message::TerminalOpenTab);
        let second_tab = app.terminal_tabs.active().expect("second tab");
        assert_ne!(first_tab, second_tab);
        app.apply_clipboard_content(
            &target,
            ClipboardContent::Image(PathBuf::from("/tmp/hive-paste-1.png")),
        );
        assert_eq!(app.terminal_input(), "");
        app.apply_clipboard_content(
            &PasteTarget::Terminal { tab_id: second_tab },
            ClipboardContent::Image(PathBuf::from("/tmp/hive-paste-1.png")),
        );
        assert_eq!(app.terminal_input(), "/tmp/hive-paste-1.png ");
    }

    #[test]
    fn non_web_link_messages_never_build_or_spawn_a_browser_command() {
        let mut app = App::local(Config::default());
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:user@example.com",
            "https://example.com\nmalicious",
            "",
            "not a link",
        ] {
            assert!(
                web_link_command(url).is_none(),
                "non-web URL must not produce an xdg-open command: {url:?}"
            );
            let _ = app.update(Message::LinkClicked(url.to_owned()));
            assert!(
                app.status().is_none(),
                "non-web URL must be ignored without a status change: {url:?}"
            );
        }
        assert!(web_link_command("https://example.com/path").is_some());
    }
}
