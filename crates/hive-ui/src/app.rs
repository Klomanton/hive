//! Iced application state and update logic for the hive GUI (T8).
//!
//! The app is intentionally split into small modules: [`crate::theme`] owns theming,
//! [`crate::views`] renders the layout and [`crate::projects`] owns the project list. Chat,
//! session tabs and history live in their own modules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use hive_core::subs::{load_from_agent_dir, QuotaLog, SubsStatus};
use hive_core::{Config, Paths, SessionState, SessionSummary};
use hive_ipc::ErrorCode;
use hive_mod_api::{ActionResult, Filter, Item, ItemDetail, ModuleError};
use hive_pi::pipeline_inside::PipelineRun;
use hive_pi::resume::ResumeError;
use hive_pi::{Event, ExtensionUiRequest, ExtensionUiResponse};
use iced::widget::{button, column, container, pane_grid, row, text};
use iced::{Alignment, Element, Length, Subscription, Task, Theme};
use serde_json::{json, Value};

use crate::action_dialog::{ActionDialog, ActionDialogState};
use crate::chat::ChatModel;
use crate::client::{ClientError, ClientEvent, DaemonClient, EventSubscription};
use crate::headless::{pi_binary_available, shortcut_for, Action, KeyCombo};
use crate::history::HistoryView;
use crate::i18n;
use crate::modules::{ModuleTab, ModuleTabState};
use crate::pipeline::PipelineViewModel;
use crate::projects::ProjectList;
use crate::prompt_dialog::{DialogQueue, DialogState, PromptDialog, PromptDialogKind};
use crate::sessions::{ProjectSessions, SessionTabs};
use crate::subs::SubsView;
use crate::terminal::{TerminalTabId, TerminalTabs};
use crate::theme::{omarchy_colors_path, Appearance, ThemeState};
use crate::views;

/// Minimum delay between daemon reconnection attempts from the UI tick.
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Content of one center pane.
#[derive(Debug, Clone)]
pub struct PaneContent {
    pub project: Option<PathBuf>,
    pub title: String,
    pub chat: ChatModel,
    pub input: String,
    pub pipeline: PipelineRun,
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
    BeginAddProject,
    ProjectInputChanged(String),
    SubmitProject,
    CancelAddProject,
    ProjectSelected(PathBuf),
    RemoveProject(PathBuf),
    OpenProjectPalette,
    CloseProjectPalette,
    PaletteFilterChanged(String),
    PaletteProjectSelected(PathBuf),
    PaletteSubmit,
    ToggleDetails,
    ToggleTheme,
    PaneDragged(pane_grid::DragEvent),
    PaneResized(pane_grid::ResizeEvent),
    ComposerChanged(String),
    SendPrompt,
    SteerPrompt,
    Stop,
    ModelSelected(String),
    ThinkingLevelSelected(String),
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
    DialogTextChanged(String),
    DialogSelectOption(usize),
    DialogToggleConfirm,
    DialogConfirmSelected(bool),
    DialogSubmit,
    DialogCancel,
    Tick,
}

/// Active connection to `hived` with its background event subscription.
struct DaemonConnection {
    client: DaemonClient,
    subscription: EventSubscription,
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
    projects: ProjectList,
    selected_project: Option<PathBuf>,
    panes: pane_grid::State<PaneContent>,
    active_pane: pane_grid::Pane,
    project_input: Option<String>,
    theme: ThemeState,
    session_tabs: SessionTabs,
    project_sessions: ProjectSessions,
    session_panes: BTreeMap<String, PaneContent>,
    messages_loaded: BTreeSet<String>,
    next_session_seq: u64,
    pending_close: Option<String>,
    socket: Option<PathBuf>,
    focus_file: Option<PathBuf>,
    focused: bool,
    last_connect_attempt: Option<Instant>,
    daemon: Option<DaemonConnection>,
    status: Option<String>,
    error_details: Option<String>,
    details_open: bool,
    palette_open: bool,
    palette_filter: String,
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
    extension_statuses: BTreeMap<String, String>,
    known_sessions: BTreeMap<String, SessionSummary>,
    dialogs: BTreeMap<String, DialogQueue>,
    dialog_deadlines: BTreeMap<(String, String), Instant>,
}

impl App {
    /// Boots the application from `~/.config/hive/config.toml` when present, falling back to the
    /// default configuration on any read or parse error. Connects to `hived` when it is running
    /// and falls back to local-only mode otherwise.
    pub fn new() -> Self {
        let paths = Paths::from_env().ok();
        let config = load_config(paths.as_ref());
        let focus_file = paths
            .as_ref()
            .map(|paths| paths.state_dir.join("focus.json"));
        let socket = paths.map(|paths| paths.socket_file);
        let theme = match omarchy_colors_path() {
            Some(path) => ThemeState::load_from(&path),
            None => ThemeState::local(),
        };
        Self::with_optional_socket_and_theme(socket, focus_file, config, theme)
    }

    /// Creates the app for a specific daemon socket and configuration (used by tests).
    ///
    /// Uses the built-in theme without reading `$HOME` and never loads the real user config.
    pub fn with_socket(socket: PathBuf, config: Config) -> Self {
        let focus_file = Paths::from_env()
            .ok()
            .map(|paths| paths.state_dir.join("focus.json"));
        Self::with_optional_socket_and_theme(Some(socket), focus_file, config, ThemeState::local())
    }

    /// Creates a purely local app: no config/theme file reads, no daemon connection and no
    /// filesystem writes.
    pub fn local(config: Config) -> Self {
        Self::build(None, None, config, ThemeState::local())
    }

    fn with_optional_socket_and_theme(
        socket: Option<PathBuf>,
        focus_file: Option<PathBuf>,
        config: Config,
        theme: ThemeState,
    ) -> Self {
        let mut app = Self::build(socket, focus_file, config, theme);
        app.try_connect();
        app
    }

    fn build(
        socket: Option<PathBuf>,
        focus_file: Option<PathBuf>,
        config: Config,
        theme: ThemeState,
    ) -> Self {
        let projects = ProjectList::scan(&config);
        let pi_available = pi_binary_available(&config.pi.binary);
        let selected_project = projects.entries().first().map(|entry| entry.path.clone());
        let title = pane_title(selected_project.as_ref());
        let mut chat = ChatModel::new();
        chat.set_model(&config.general.default_model);
        chat.set_thinking_level(&config.general.default_thinking);
        let (panes, active_pane) = pane_grid::State::new(PaneContent {
            project: selected_project.clone(),
            title,
            chat,
            input: String::new(),
            pipeline: PipelineRun::new(),
        });
        let (subs_tx, subs_rx) = mpsc::channel();
        let (module_fetch_tx, module_fetch_rx) = mpsc::channel();
        Self {
            config,
            projects,
            selected_project,
            panes,
            active_pane,
            project_input: None,
            theme,
            session_tabs: SessionTabs::new(),
            project_sessions: ProjectSessions::new(),
            session_panes: BTreeMap::new(),
            messages_loaded: BTreeSet::new(),
            next_session_seq: 0,
            pending_close: None,
            socket,
            focus_file,
            focused: false,
            last_connect_attempt: None,
            daemon: None,
            status: None,
            error_details: None,
            details_open: false,
            palette_open: false,
            palette_filter: String::new(),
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
            extension_statuses: BTreeMap::new(),
            known_sessions: BTreeMap::new(),
            dialogs: BTreeMap::new(),
            dialog_deadlines: BTreeMap::new(),
        }
    }

    /// Loaded configuration.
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

    /// Input of the active pane.
    pub fn active_input(&self) -> Option<&str> {
        self.panes
            .get(self.active_pane)
            .map(|pane| pane.input.as_str())
    }

    /// Chat model shown in the active pane.
    pub fn active_chat(&self) -> Option<&ChatModel> {
        self.panes.get(self.active_pane).map(|pane| &pane.chat)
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

    /// Per-session status marker set by a fire-and-forget `setStatus` request.
    pub fn session_extension_status(&self, session_id: &str) -> Option<&str> {
        self.extension_statuses.get(session_id).map(String::as_str)
    }

    /// Title of the active center pane (session title or project placeholder).
    pub fn active_pane_title(&self) -> Option<&str> {
        self.panes
            .get(self.active_pane)
            .map(|pane| pane.title.as_str())
    }

    /// Chat model of an open session, whether active or stashed.
    pub fn session_chat(&self, session_id: &str) -> Option<&ChatModel> {
        if self.session_tabs.active() == Some(session_id) {
            self.panes.get(self.active_pane).map(|pane| &pane.chat)
        } else {
            self.session_panes.get(session_id).map(|pane| &pane.chat)
        }
    }

    /// Loaded project list.
    pub fn projects(&self) -> &ProjectList {
        &self.projects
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

    /// Current input of the terminal command field.
    pub fn terminal_input(&self) -> &str {
        &self.terminal_input
    }

    /// Head prompt dialog displayed as an overlay, if any is pending.
    pub fn pending_dialog(&self) -> Option<&PromptDialog> {
        self.visible_dialog().map(|(dialog, _)| dialog)
    }

    /// Number of dialogs queued for the session that owns the visible dialog.
    pub fn pending_dialog_count(&self) -> usize {
        self.visible_dialog().map(|(_, total)| total).unwrap_or(0)
    }

    /// Front dialog queued for a specific session.
    pub fn session_dialog(&self, session_id: &str) -> Option<&PromptDialog> {
        self.dialogs.get(session_id).and_then(|queue| queue.front())
    }

    /// Handles one message, mutating state in place.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Keyboard(event) => {
                if let Some(action) = shortcut_from_event(&event) {
                    self.handle_shortcut(action);
                }
            }
            Message::WindowFocusChanged(focused) => {
                self.focused = focused;
                self.write_focus();
            }
            Message::BeginAddProject => {
                self.project_input = Some(String::new());
            }
            Message::ProjectInputChanged(value) => {
                self.project_input = Some(value);
            }
            Message::SubmitProject => {
                if let Some(input) = self.project_input.take() {
                    let path = input.trim();
                    if !path.is_empty() {
                        let path = PathBuf::from(path);
                        self.projects.add(path.clone());
                        self.selected_project = Some(path.clone());
                        self.sync_placeholder_pane();
                        self.add_project_to_daemon(&path);
                    }
                }
            }
            Message::CancelAddProject => {
                self.project_input = None;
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
            Message::ToggleDetails => {
                if self.error_details.is_some() {
                    self.details_open = !self.details_open;
                }
            }
            Message::RemoveProject(path) => {
                self.projects.remove(path.clone());
                if self.selected_project.as_ref() == Some(&path) {
                    self.selected_project = self
                        .projects
                        .entries()
                        .first()
                        .map(|entry| entry.path.clone());
                }
                self.sync_placeholder_pane();
                self.remove_project_from_daemon(&path);
            }
            Message::ToggleTheme => {
                self.theme.toggle();
            }
            Message::PaneDragged(_) => {}
            Message::PaneResized(event) => {
                self.panes.resize(event.split, event.ratio);
            }
            Message::ComposerChanged(value) => {
                if let Some(pane) = self.active_pane_mut() {
                    pane.input = value;
                }
            }
            Message::SendPrompt => {
                self.submit_prompt(false);
            }
            Message::SteerPrompt => {
                self.submit_prompt(true);
            }
            Message::Stop => {
                self.stop_active_session();
            }
            Message::ModelSelected(model) => {
                self.select_model(model);
            }
            Message::ThinkingLevelSelected(level) => {
                self.select_thinking_level(level);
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
            Message::DialogTextChanged(value) => {
                if let Some((session_id, request_id)) = self.visible_dialog_context() {
                    if let Some(dialog) = self.dialog_mut(&session_id, &request_id) {
                        match &mut dialog.kind {
                            PromptDialogKind::Input { text, .. }
                            | PromptDialogKind::Editor { text } => *text = value,
                            _ => {}
                        }
                    }
                }
            }
            Message::DialogSelectOption(index) => {
                if let Some((session_id, request_id)) = self.visible_dialog_context() {
                    if let Some(dialog) = self.dialog_mut(&session_id, &request_id) {
                        if let PromptDialogKind::Select { options, selected } = &mut dialog.kind {
                            if index < options.len() {
                                *selected = Some(index);
                            }
                        }
                    }
                }
            }
            Message::DialogToggleConfirm => {
                if let Some((session_id, request_id)) = self.visible_dialog_context() {
                    if let Some(dialog) = self.dialog_mut(&session_id, &request_id) {
                        if let PromptDialogKind::Confirm { confirmed } = &mut dialog.kind {
                            *confirmed = !*confirmed;
                        }
                    }
                }
            }
            Message::DialogConfirmSelected(value) => {
                if let Some((session_id, request_id)) = self.visible_dialog_context() {
                    if let Some(dialog) = self.dialog_mut(&session_id, &request_id) {
                        if let PromptDialogKind::Confirm { confirmed } = &mut dialog.kind {
                            *confirmed = value;
                        }
                    }
                }
            }
            Message::DialogSubmit => {
                self.submit_dialog();
            }
            Message::DialogCancel => {
                self.cancel_dialog();
            }
            Message::Tick => {
                self.tick();
            }
        }
        Task::none()
    }

    /// Renders the complete application view tree.
    pub fn view(&self) -> Element<'_, Message> {
        let toolbar = match self.page {
            AppPage::Workspace => {
                let mut close_tab = button(text(i18n::CLOSE_TAB)).style(button::secondary);
                if let Some(id) = self.session_tabs.active() {
                    close_tab = close_tab.on_press(Message::RequestCloseTab(id.to_owned()));
                }
                row![
                    button(text(i18n::NEW_SESSION))
                        .on_press(Message::NewSession)
                        .style(button::primary),
                    button(text(i18n::PROJECT_PALETTE))
                        .on_press(Message::OpenProjectPalette)
                        .style(button::secondary),
                    close_tab,
                    iced::widget::Space::new().width(Length::Fill),
                    button(text(i18n::HISTORY_BUTTON))
                        .on_press(Message::OpenHistory)
                        .style(button::secondary),
                    button(text(i18n::SUBS_BUTTON))
                        .on_press(Message::OpenSubs)
                        .style(button::secondary),
                    button(text(i18n::MODULES_BUTTON))
                        .on_press(Message::OpenModules)
                        .style(button::secondary),
                    button(text(i18n::TERMINAL_BUTTON))
                        .on_press(Message::OpenTerminal)
                        .style(button::secondary),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
            }
            AppPage::History => row![button(text(i18n::HISTORY_BACK))
                .on_press(Message::CloseHistory)
                .style(button::secondary)]
            .spacing(8),
            AppPage::Subs => row![
                button(text(i18n::SUBS_BACK))
                    .on_press(Message::CloseSubs)
                    .style(button::secondary),
                button(text(i18n::SUBS_REFRESH))
                    .on_press(Message::RefreshSubs)
                    .style(button::secondary),
            ]
            .spacing(8),
            AppPage::Modules => row![
                button(text(i18n::MODULES_BACK))
                    .on_press(Message::CloseModules)
                    .style(button::secondary),
                button(text(i18n::MODULES_REFRESH))
                    .on_press(Message::RefreshModules)
                    .style(button::secondary),
            ]
            .spacing(8),
            AppPage::Terminal => row![
                button(text(i18n::TERMINAL_BACK))
                    .on_press(Message::CloseTerminal)
                    .style(button::secondary),
                button(text(i18n::TERMINAL_OPEN))
                    .on_press(Message::TerminalOpenTab)
                    .style(button::secondary),
            ]
            .spacing(8),
        };

        let body: Element<'_, Message> = match self.page {
            AppPage::Workspace => {
                let sidebar = views::projects::view_with_sessions_and_statuses(
                    &self.projects,
                    self.selected_project.as_deref(),
                    self.project_input.as_deref(),
                    Some(&self.project_sessions),
                    self.session_tabs.active(),
                    Some(&self.extension_statuses),
                );
                let workspace = self.workspace_view();
                row![sidebar, workspace].height(Length::Fill).into()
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
            let mut layout = column![toolbar].spacing(8);
            if !self.pi_available {
                layout = layout.push(
                    container(text(i18n::EMPTY_NO_PI).size(12))
                        .padding(6)
                        .width(Length::Fill)
                        .style(container::rounded_box),
                );
            }
            layout = layout.push(body);
            container(layout)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(8)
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

        if let Some((dialog, total)) = self.visible_dialog() {
            let overlay = views::prompt_dialog::view(dialog, 1, total);
            root = iced::widget::stack![root, overlay].into();
        }
        if let Some(dialog) = self.action_dialog.as_ref() {
            let overlay = views::action_dialog::view(dialog);
            root = iced::widget::stack![root, overlay].into();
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
        i18n::APP_TITLE.to_owned()
    }

    /// Subscribes to keyboard shortcuts, window focus changes and periodic daemon event draining.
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
                _ => None,
            }),
            Subscription::run_with(Duration::from_millis(50), tick_stream),
        ])
    }

    fn workspace_view(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let grid = pane_grid(&self.panes, |_pane, content, _is_maximized| {
            let body = views::chat::view(&content.chat, &content.input, &theme);
            let body = if !content.pipeline.steps.is_empty() || content.pipeline.verdict.is_some() {
                let pipeline = PipelineViewModel::from_run(&content.pipeline);
                column![views::pipeline::view(&pipeline), body]
                    .spacing(4)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else {
                body
            };
            let title_bar = pane_grid::TitleBar::new(text(&content.title).size(14));
            pane_grid::Content::new(body).title_bar(title_bar)
        })
        .spacing(4)
        .on_drag(Message::PaneDragged)
        .on_resize(8, Message::PaneResized);

        let mut workspace = column![
            views::session_tabs::view_with_statuses(
                &self.session_tabs,
                Some(&self.extension_statuses)
            ),
            views::session_tabs::counts_view(self.session_tabs.counts()),
        ]
        .spacing(4);

        if let Some(status) = &self.status {
            workspace = workspace.push(views::status::view(
                status,
                self.error_details.as_deref(),
                self.details_open,
            ));
        }

        if let Some(id) = &self.pending_close {
            let title = self
                .session_tabs
                .tabs()
                .iter()
                .find(|tab| &tab.id == id)
                .map(|tab| tab.title.as_str())
                .unwrap_or(i18n::CLOSE_CONFIRMATION);
            let prompt = row![
                text(format!("{}: {title}", i18n::CLOSE_CONFIRMATION)).size(12),
                button(text(i18n::CLOSE_CONFIRM)).on_press(Message::ConfirmCloseTab),
                button(text(i18n::CANCEL)).on_press(Message::CancelCloseTab),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            workspace = workspace.push(container(prompt).padding(4).style(container::rounded_box));
        }

        let grid = container(grid)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(4)
            .style(container::bordered_box);
        workspace
            .push(grid)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn handle_shortcut(&mut self, action: Action) {
        match action {
            Action::NewSession => {
                self.open_new_session();
            }
            Action::ProjectPalette => {
                self.open_project_palette();
            }
            Action::SendPrompt => {
                self.submit_prompt(false);
            }
            Action::Stop => {
                self.stop_active_session();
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
                if self.visible_dialog_context().is_some() {
                    self.cancel_dialog();
                    return;
                }
                if let Some(terminal) = self.action_dialog.as_ref().map(|dialog| {
                    matches!(
                        dialog.state,
                        ActionDialogState::Cancelled
                            | ActionDialogState::Done(_)
                            | ActionDialogState::Failed(_)
                    )
                }) {
                    if terminal {
                        self.close_action_dialog();
                    } else {
                        self.cancel_action_dialog();
                    }
                    return;
                }
                if matches!(
                    self.page,
                    AppPage::History | AppPage::Subs | AppPage::Modules | AppPage::Terminal
                ) {
                    self.page = AppPage::Workspace;
                }
                self.project_input = None;
                self.pending_close = None;
                self.close_project_palette();
            }
        }
    }

    fn active_pane_mut(&mut self) -> Option<&mut PaneContent> {
        let pane = self.active_pane;
        self.panes.get_mut(pane)
    }

    fn submit_prompt(&mut self, steer: bool) {
        let active_id = self.session_tabs.active().map(str::to_owned);
        let text = match self.active_pane_mut() {
            Some(pane) => {
                let text = pane.input.trim().to_owned();
                if text.is_empty() {
                    return;
                }
                text
            }
            None => return,
        };

        if self.daemon.is_some() {
            let Some(session_id) = active_id else {
                self.set_plain_status(i18n::NO_ACTIVE_SESSION.to_owned());
                return;
            };
            let result = match self.daemon.as_mut() {
                Some(conn) if steer => conn.client.sessions_steer(&session_id, &text),
                Some(conn) => conn.client.sessions_prompt(&session_id, &text),
                None => Ok(()),
            };
            match result {
                Ok(()) => {
                    if let Some(pane) = self.active_pane_mut() {
                        pane.input.clear();
                    }
                }
                Err(err) => self.record_error(&err),
            }
            return;
        }

        if let Some(pane) = self.active_pane_mut() {
            pane.chat.apply_event(&Event::MessageEnd {
                message: json!({ "role": "user", "content": text }),
            });
            pane.input.clear();
        }
    }

    fn stop_active_session(&mut self) {
        let active_id = self.session_tabs.active().map(str::to_owned);
        if let Some(pane) = self.active_pane_mut() {
            pane.chat.request_stop();
        }
        if self.daemon.is_none() {
            return;
        }
        let Some(session_id) = active_id else {
            return;
        };
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_abort(&session_id),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.record_error(&err);
        }
    }

    fn select_model(&mut self, model: String) {
        if let Some(pane) = self.active_pane_mut() {
            pane.chat.set_model(&model);
        }
        let active_id = self.session_tabs.active().map(str::to_owned);
        if self.daemon.is_none() {
            return;
        }
        let Some(session_id) = active_id else {
            return;
        };
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_set_model(&session_id, &model),
            None => return,
        };
        if let Err(err) = result {
            self.record_error(&err);
        }
    }

    fn select_thinking_level(&mut self, level: String) {
        if let Some(pane) = self.active_pane_mut() {
            pane.chat.set_thinking_level(&level);
        }
        let active_id = self.session_tabs.active().map(str::to_owned);
        if self.daemon.is_none() {
            return;
        }
        let Some(session_id) = active_id else {
            return;
        };
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_set_thinking(&session_id, &level),
            None => return,
        };
        if let Err(err) = result {
            self.record_error(&err);
        }
    }

    fn open_new_session(&mut self) {
        self.stash_active_session();
        self.next_session_seq += 1;
        let seq = self.next_session_seq;
        let project_path = self.selected_project.clone().unwrap_or_default();
        let title = format!("{} {}", i18n::SESSION_DEFAULT_TITLE, seq);

        if self.daemon.is_some() {
            let model = self.config.general.default_model.clone();
            let thinking = self.config.general.default_thinking.clone();
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.sessions_create(
                    &project_path,
                    Some(&title),
                    Some(&model),
                    Some(&thinking),
                    None,
                ),
                None => return,
            };
            match result {
                Ok(summary) => self.upsert_daemon_session(summary, true),
                Err(err) => self.record_error(&err),
            }
            return;
        }

        let id = format!("session-{seq}");
        self.session_tabs
            .open(id.clone(), project_path.clone(), title.clone());
        self.project_sessions
            .open(id.clone(), project_path.clone(), title.clone());

        let mut chat = ChatModel::new();
        chat.set_model(&self.config.general.default_model);
        chat.set_thinking_level(&self.config.general.default_thinking);
        let content = PaneContent {
            project: Some(project_path),
            title,
            chat,
            input: String::new(),
            pipeline: PipelineRun::new(),
        };
        self.session_panes.insert(id, content.clone());
        self.set_active_pane_content(content);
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
        let spawned = std::thread::Builder::new()
            .name("hive-ui-subs".to_owned())
            .spawn(move || {
                let result = fetch_subs_status(&socket, refresh);
                let _ = sender.send(SubsFetchResult { request_id, result });
            });
        if let Err(err) = spawned {
            self.subs_refreshing = false;
            self.set_plain_status(format!(
                "{}: {}",
                i18n::REQUEST_FAILED,
                one_line(&err.to_string())
            ));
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
                                    status.starts_with(i18n::REQUEST_FAILED)
                                        || status.starts_with(i18n::DAEMON_UNAVAILABLE)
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
            self.set_plain_status(i18n::TERMINAL_NO_ACTIVE_PROJECT.to_owned());
            return;
        };
        let title = project_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| i18n::TERMINAL_TITLE.to_owned());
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
                    i18n::TERMINAL_INPUT_FAILED,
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
        let spawned = std::thread::Builder::new()
            .name("hive-ui-modules-list".to_owned())
            .spawn(move || {
                let result = fetch_modules_list(&socket);
                let _ = sender.send(ModuleFetchResult::List {
                    request_id,
                    refresh,
                    result,
                });
            });
        if let Err(err) = spawned {
            self.set_plain_status(format!(
                "{}: {}",
                i18n::REQUEST_FAILED,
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
            });
        if let Err(err) = spawned {
            if let Some(tab) = self.modules.iter_mut().find(|tab| tab.module_id == module) {
                tab.set_error(format!(
                    "{}: {}",
                    i18n::MODULES_REQUEST_SPAWN_FAILED,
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
            });
        if let Err(err) = spawned {
            self.set_plain_status(format!(
                "{}: {}",
                i18n::REQUEST_FAILED,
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
            self.set_plain_status(i18n::ACTION_DIALOG_ACTION_NOT_FOUND.to_owned());
            return;
        };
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
                self.set_plain_status(format!("{}: {reason}", i18n::ACTION_DIALOG_INVALID_PAYLOAD));
                return;
            }
        };
        self.action_dialog_request_id += 1;
        let request_id = self.action_dialog_request_id;
        self.action_dialog_pending = true;
        let sender = self.module_fetch_tx.clone();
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
            });
        if let Err(err) = spawned {
            self.action_dialog_pending = false;
            let reason = format!("{}: {}", i18n::REQUEST_FAILED, one_line(&err.to_string()));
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
                self.set_plain_status(format!("{}: {reason}", i18n::ACTION_DIALOG_INVALID_PAYLOAD));
                return;
            }
            None => return,
        };
        self.action_dialog_request_id += 1;
        let request_id = self.action_dialog_request_id;
        self.action_dialog_pending = true;
        let sender = self.module_fetch_tx.clone();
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
            });
        if let Err(err) = spawned {
            self.action_dialog_pending = false;
            let reason = format!("{}: {}", i18n::REQUEST_FAILED, one_line(&err.to_string()));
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
            self.set_plain_status(i18n::MODULES_ITEM_NOT_LOADED.to_owned());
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
            self.set_plain_status(i18n::MODULES_NO_ACTIVE_PROJECT.to_owned());
            return;
        };

        if self.daemon.is_none() {
            self.open_new_session();
            if let Some(pane) = self.active_pane_mut() {
                pane.chat.apply_event(&Event::MessageEnd {
                    message: json!({ "role": "user", "content": prompt }),
                });
            }
            self.clear_status();
            self.page = AppPage::Workspace;
            return;
        }

        let model = self.config.general.default_model.clone();
        let thinking = self.config.general.default_thinking.clone();
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_create(
                &project_path,
                Some(&item_title),
                Some(&model),
                Some(&thinking),
                None,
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
        self.upsert_daemon_session(summary, true);
        let prompted = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_prompt(&session_id, &prompt),
            None => Ok(()),
        };
        match prompted {
            Ok(()) => {
                self.clear_status();
                self.page = AppPage::Workspace;
            }
            Err(err) => self.record_error(&err),
        }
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
                                        i18n::REQUEST_FAILED,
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
                            .is_some_and(|status| status.starts_with(i18n::REQUEST_FAILED))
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
                                        .unwrap_or_else(|| i18n::MODULES_STALE_FALLBACK.to_owned());
                                    tab.set_error(reason);
                                } else {
                                    tab.set_items(response.items);
                                }
                            }
                            Err(err) => {
                                tab.set_error(format!(
                                    "{}: {}",
                                    i18n::MODULES_INVALID_ITEMS_RESPONSE,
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
                                        i18n::REQUEST_FAILED,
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
        let Some(file) = summary
            .pi_session_file
            .clone()
            .or_else(|| entry.pi_session_file.clone())
        else {
            self.set_plain_status(i18n::HISTORY_NO_SESSION_FILE.to_owned());
            return;
        };
        let restored = match hive_pi::resume::parse_session_file(&file) {
            Ok(restored) => Some(restored),
            Err(ResumeError::Unavailable(_)) => None,
            Err(err) => {
                self.set_plain_status(format!(
                    "{}: {}",
                    i18n::RESUME_FAILED,
                    one_line(&err.to_string())
                ));
                return;
            }
        };
        let real_id = summary.id.as_str().to_owned();
        self.messages_loaded.insert(real_id.clone());
        self.upsert_daemon_session(summary, true);
        let restored_messages = restored
            .as_ref()
            .map(|restored| restored.messages.as_slice())
            .unwrap_or(&[]);
        if let Some(pane) = self.session_panes.get_mut(&real_id) {
            pane.chat.load_history(restored_messages);
        }
        if self.session_tabs.active() == Some(real_id.as_str()) {
            self.load_active_session();
        }
        if restored.is_some() {
            self.clear_status();
        } else {
            self.set_plain_status(i18n::HISTORY_UNAVAILABLE.to_owned());
        }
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

    fn remove_project_from_daemon(&mut self, path: &std::path::Path) {
        if self.daemon.is_none() {
            return;
        }
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.projects_remove(path),
            None => return,
        };
        if let Err(err) = result {
            self.record_error(&err);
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
        let (seq, sessions) = match parse_snapshot(&snapshot) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.set_error_status(
                    format!("{}: {}", i18n::REQUEST_FAILED, one_line(&err.to_string())),
                    &err.to_string(),
                );
                return;
            }
        };
        let subscription = match client.subscribe(Some(seq)) {
            Ok(subscription) => subscription,
            Err(err) => {
                self.set_unavailable_status(Some(&err.summary()));
                return;
            }
        };
        // A connect or reconnect reloads non-empty session history from `sessions.messages`
        // before any queued subscription events are applied on the next tick. The subscription
        // resumes after the snapshot seq; `ChatModel` dedupes any message that is both in the
        // fetched history and replayed from the retained ring (`seq > snapshot seq`).
        self.messages_loaded.clear();
        self.daemon = Some(DaemonConnection {
            client,
            subscription,
        });
        self.clear_status();
        self.apply_snapshot(sessions);
        self.write_focus();
    }

    fn tick(&mut self) {
        if self.daemon.is_none() {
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
            self.daemon = None;
            self.set_unavailable_status(None);
        }
        self.expire_dialogs();
        self.drain_subs_results();
        self.drain_module_results();
    }

    /// Refetches `state.snapshot` after a seq gap and resumes the subscription from its seq.
    ///
    /// The live connection is kept. Snapshot sessions reload history from `sessions.messages`
    /// before the new subscription replays events after the snapshot seq, picking up messages
    /// that dropped out of the ring; an empty history response preserves displayed messages.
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
        let (seq, sessions) = match parse_snapshot(&snapshot) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.set_error_status(
                    format!("{}: {}", i18n::REQUEST_FAILED, one_line(&err.to_string())),
                    &err.to_string(),
                );
                return;
            }
        };
        self.messages_loaded.clear();
        self.apply_snapshot(sessions);
        self.write_focus();
        let subscription = match self.daemon.as_mut() {
            Some(conn) => conn.client.subscribe(Some(seq)),
            None => return,
        };
        match subscription {
            Ok(subscription) => {
                if let Some(conn) = self.daemon.as_mut() {
                    conn.subscription = subscription;
                }
            }
            Err(err) => self.handle_daemon_connection_error(&err),
        }
    }

    fn handle_daemon_connection_error(&mut self, err: &ClientError) {
        self.daemon = None;
        match err {
            ClientError::Unavailable(_) | ClientError::Eof | ClientError::Io(_) => {
                self.set_unavailable_status(Some(&err.summary()));
            }
            _ => self.record_error(err),
        }
    }

    fn apply_snapshot(&mut self, sessions: Vec<SessionSummary>) {
        let snapshot_ids: std::collections::BTreeSet<String> = sessions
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
        self.known_sessions.clear();
        for summary in sessions {
            self.upsert_daemon_session(summary, false);
        }
    }

    fn upsert_daemon_session(&mut self, summary: SessionSummary, activate: bool) {
        let id = summary.id.as_str().to_owned();
        let active_before = self.session_tabs.active().map(str::to_owned);
        self.known_sessions.insert(id.clone(), summary.clone());
        let previous_active = self.session_tabs.active().map(str::to_owned);
        let title = summary
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("{} {id}", i18n::SESSION_DEFAULT_TITLE));

        self.session_tabs
            .open(id.clone(), summary.project_path.clone(), title.clone());
        self.project_sessions
            .open(id.clone(), summary.project_path.clone(), title.clone());
        if !activate {
            if let Some(previous) = previous_active.as_deref() {
                self.session_tabs.activate(previous);
            }
        }
        self.session_tabs.apply_state(&id, summary.state);
        self.project_sessions.apply_state(&id, summary.state);

        if !self.session_panes.contains_key(&id) {
            let mut chat = ChatModel::new();
            chat.set_model(
                summary
                    .model
                    .as_deref()
                    .unwrap_or(&self.config.general.default_model),
            );
            chat.set_thinking_level(
                summary
                    .thinking
                    .as_deref()
                    .unwrap_or(&self.config.general.default_thinking),
            );
            self.session_panes.insert(
                id.clone(),
                PaneContent {
                    project: Some(summary.project_path.clone()),
                    title: title.clone(),
                    chat,
                    input: String::new(),
                    pipeline: PipelineRun::new(),
                },
            );
        } else if let Some(pane) = self.session_panes.get_mut(&id) {
            pane.project = Some(summary.project_path.clone());
            pane.title.clone_from(&title);
        }
        if let Some(pane) = self.session_panes.get_mut(&id) {
            pane.chat.apply_session_state(summary.state);
        }
        self.apply_chat_state(&id, summary.state);
        self.load_session_messages(&id);

        let became_active = self.session_tabs.active() == Some(id.as_str())
            && previous_active.as_deref() != Some(id.as_str());
        if became_active {
            self.load_active_session();
        }
        if self.session_tabs.active() != active_before.as_deref() {
            self.write_focus();
        }
    }

    fn handle_daemon_event(&mut self, event: hive_ipc::Event) {
        use hive_ipc::event_names;
        match event.event.as_str() {
            event_names::SESSIONS_CREATED | event_names::SESSIONS_UPDATED => {
                let Some(session) = event.data.get("session").cloned() else {
                    return;
                };
                let Ok(summary) = serde_json::from_value::<SessionSummary>(session) else {
                    return;
                };
                self.upsert_daemon_session(summary, false);
            }
            event_names::SESSIONS_REMOVED => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                self.remove_tab_locally(id);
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
            event_names::SESSION_MESSAGE => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(message) = event.data.get("message").cloned() else {
                    return;
                };
                self.apply_chat_event(id, &Event::MessageEnd { message });
            }
            event_names::SESSION_DELTA => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(delta) = event.data.get("delta").and_then(Value::as_str) else {
                    return;
                };
                let pi_event = Event::MessageUpdate {
                    assistant_message_event: json!({ "type": "text_delta", "delta": delta }),
                    usage: json!({}),
                };
                self.apply_chat_event(id, &pi_event);
            }
            event_names::SESSION_TOOL => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(tool_call_id) = event
                    .data
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    return;
                };
                let Some(tool_name) = event
                    .data
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    return;
                };
                let pi_event = match event.data.get("phase").and_then(Value::as_str) {
                    Some("start") => Event::ToolExecutionStart {
                        tool_call_id,
                        tool_name,
                        args: event.data.get("args").cloned().unwrap_or(Value::Null),
                    },
                    Some("end") => Event::ToolExecutionEnd {
                        tool_call_id,
                        tool_name,
                        result: event.data.get("result").cloned().unwrap_or(Value::Null),
                        is_error: event
                            .data
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        duration_ms: None,
                    },
                    _ => return,
                };
                self.apply_chat_event(id, &pi_event);
            }
            event_names::SESSION_UI_REQUEST => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(request_value) = event.data.get("request").cloned() else {
                    return;
                };
                let Ok(request) = serde_json::from_value::<ExtensionUiRequest>(request_value)
                else {
                    return;
                };
                if request.is_fire_and_forget() {
                    self.handle_fire_and_forget(id, &request);
                    return;
                }
                let session_id = id.to_owned();
                let request_id = request.id.clone();
                let timeout_ms = request.timeout_ms();
                let dialog = PromptDialog::from_request(&request);
                self.dialogs
                    .entry(session_id.clone())
                    .or_default()
                    .push(dialog);
                if let Some(timeout_ms) = timeout_ms {
                    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
                    self.dialog_deadlines
                        .insert((session_id, request_id), deadline);
                }
            }
            event_names::SESSION_QUEUE => {
                let Some(id) = event.data.get("session_id").and_then(Value::as_str) else {
                    return;
                };
                let steering = event
                    .data
                    .get("steering")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let follow_up = event
                    .data
                    .get("follow_up")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let pi_event = Event::QueueUpdate {
                    steering: vec![Value::Null; steering],
                    follow_up: vec![Value::Null; follow_up],
                };
                self.apply_chat_event(id, &pi_event);
            }
            _ => {}
        }
    }

    /// Displays one fire-and-forget extension UI request without sending any
    /// `sessions.ui_response` (spec §5.4).
    fn handle_fire_and_forget(&mut self, session_id: &str, request: &ExtensionUiRequest) {
        match request.method.as_str() {
            "notify" => {
                if let Some(message) = payload_text(request, &["message", "text"]) {
                    let line = one_line(&message);
                    if !line.is_empty() {
                        self.set_plain_status(line);
                    }
                }
            }
            "setStatus" => {
                let marker = payload_text(request, &["statusText", "status", "text"])
                    .map(|text| one_line(&text))
                    .filter(|text| !text.is_empty());
                match marker {
                    Some(marker) => {
                        self.extension_statuses
                            .insert(session_id.to_owned(), marker);
                    }
                    None => {
                        self.extension_statuses.remove(session_id);
                    }
                }
            }
            "setTitle" => {
                if let Some(title) = payload_text(request, &["title", "text"]) {
                    let title = one_line(&title);
                    if !title.is_empty() {
                        self.set_session_title(session_id, &title);
                    }
                }
            }
            "set_editor_text" => {
                if let Some(text) = payload_text(request, &["text", "value"]) {
                    if self.session_tabs.active() == Some(session_id) {
                        if let Some(pane) = self.active_pane_mut() {
                            pane.input = text;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn set_session_title(&mut self, session_id: &str, title: &str) {
        let active_before = self.session_tabs.active().map(str::to_owned);
        let tab_project = self
            .session_tabs
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .map(|tab| tab.project_path.clone());
        if let Some(project_path) = tab_project {
            self.session_tabs
                .open(session_id, project_path.clone(), title.to_owned());
            if let Some(previous) = active_before.as_deref() {
                self.session_tabs.activate(previous);
            }
            self.project_sessions
                .open(session_id, project_path, title.to_owned());
        }
        if let Some(summary) = self.known_sessions.get_mut(session_id) {
            summary.title = Some(title.to_owned());
        }
        if let Some(pane) = self.session_panes.get_mut(session_id) {
            pane.title = title.to_owned();
        }
        if self.session_tabs.active() == Some(session_id) {
            if let Some(pane) = self.active_pane_mut() {
                pane.title = title.to_owned();
            }
        }
    }

    fn apply_chat_event(&mut self, session_id: &str, event: &Event) {
        if self.session_tabs.active() == Some(session_id) {
            if let Some(pane) = self.active_pane_mut() {
                pane.chat.apply_event(event);
                pane.pipeline.apply_event(event);
            }
        } else if let Some(pane) = self.session_panes.get_mut(session_id) {
            pane.chat.apply_event(event);
            pane.pipeline.apply_event(event);
        }
    }

    fn apply_session_state(&mut self, session_id: &str, state: SessionState) {
        self.session_tabs.apply_state(session_id, state);
        self.project_sessions.apply_state(session_id, state);
        self.apply_chat_state(session_id, state);
    }

    fn apply_chat_state(&mut self, session_id: &str, state: SessionState) {
        if self.session_tabs.active() == Some(session_id) {
            if let Some(pane) = self.active_pane_mut() {
                pane.chat.apply_session_state(state);
            }
        } else if let Some(pane) = self.session_panes.get_mut(session_id) {
            pane.chat.apply_session_state(state);
        }
    }

    fn record_error(&mut self, err: &ClientError) {
        self.set_error_status(
            format!("{}: {}", i18n::REQUEST_FAILED, one_line(&err.summary())),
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
                Some(detail) => format!("{} ({})", i18n::DAEMON_UNAVAILABLE, one_line(detail)),
                None => i18n::DAEMON_UNAVAILABLE.to_owned(),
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
        if self.session_tabs.active() == Some(id) {
            return;
        }
        if !self.session_tabs.tabs().iter().any(|tab| tab.id == id) {
            return;
        }
        self.stash_active_session();
        self.session_tabs.activate(id);
        self.load_active_session();
        self.load_session_messages(id);
        self.write_focus();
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
                | SessionState::Running
                | SessionState::WaitingUser
                | SessionState::Compacting
        ) {
            self.pending_close = Some(id);
        } else {
            self.pending_close = None;
            self.close_tab_now(&id);
        }
    }

    fn close_tab_now(&mut self, id: &str) {
        if self.daemon.is_some() {
            let result = match self.daemon.as_mut() {
                Some(conn) => conn.client.sessions_close(id, false),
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
        self.messages_loaded.remove(id);
        self.extension_statuses.remove(id);
        self.dialogs.remove(id);
        self.dialog_deadlines
            .retain(|(session_id, _), _| session_id != id);
        self.session_tabs.close(id);
        self.project_sessions.close(id);
        if was_active {
            self.load_active_session();
            self.write_focus();
        }
    }

    fn stash_active_session(&mut self) {
        if let Some(id) = self.session_tabs.active().map(str::to_owned) {
            if let Some(pane) = self.panes.get(self.active_pane) {
                self.session_panes.insert(id, pane.clone());
            }
        }
    }

    fn load_active_session(&mut self) {
        let Some(id) = self.session_tabs.active().map(str::to_owned) else {
            self.sync_placeholder_pane();
            return;
        };
        let content = if let Some(content) = self.session_panes.get(&id).cloned() {
            content
        } else {
            let Some(tab) = self
                .session_tabs
                .tabs()
                .iter()
                .find(|tab| tab.id == id)
                .cloned()
            else {
                return;
            };
            let mut chat = ChatModel::new();
            chat.set_model(&self.config.general.default_model);
            chat.set_thinking_level(&self.config.general.default_thinking);
            let content = PaneContent {
                project: Some(tab.project_path),
                title: tab.title,
                chat,
                input: String::new(),
                pipeline: PipelineRun::new(),
            };
            self.session_panes.insert(id, content.clone());
            content
        };
        self.set_active_pane_content(content);
    }

    fn set_active_pane_content(&mut self, content: PaneContent) {
        if let Some(pane) = self.active_pane_mut() {
            *pane = content;
        }
    }

    fn select_project(&mut self, path: PathBuf) {
        self.selected_project = Some(path);
        self.project_input = None;
        self.sync_placeholder_pane();
    }

    fn open_project_palette(&mut self) {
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

    fn load_session_messages(&mut self, id: &str) {
        if self.messages_loaded.contains(id) || self.daemon.is_none() {
            return;
        }
        let result = match self.daemon.as_mut() {
            Some(conn) => conn.client.sessions_messages(id),
            None => return,
        };
        let Ok(value) = result else {
            return;
        };
        let messages = match value {
            Value::Array(items) => items,
            other => other
                .get("messages")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        };
        self.messages_loaded.insert(id.to_owned());
        // `sessions.messages` returns an empty list for sessions without a live pi process.
        // Never replace already displayed chat (especially on reconnect/resync) with it.
        if messages.is_empty() {
            return;
        }
        let chat = match self.session_panes.get_mut(id) {
            Some(pane) => {
                pane.chat.load_history(&messages);
                pane.chat.clone()
            }
            None => return,
        };
        if self.session_tabs.active() == Some(id) {
            if let Some(active) = self.active_pane_mut() {
                active.chat = chat;
            }
        }
    }

    fn visible_dialog(&self) -> Option<(&PromptDialog, usize)> {
        if let Some(active) = self.session_tabs.active() {
            if let Some(queue) = self.dialogs.get(active) {
                if let Some(dialog) = queue.front() {
                    return Some((dialog, queue.len()));
                }
            }
        }
        self.dialogs
            .iter()
            .find_map(|(_, queue)| queue.front().map(|dialog| (dialog, queue.len())))
    }

    fn visible_dialog_context(&self) -> Option<(String, String)> {
        if let Some(active) = self.session_tabs.active() {
            if let Some(queue) = self.dialogs.get(active) {
                if let Some(dialog) = queue.front() {
                    return Some((active.to_owned(), dialog.id.clone()));
                }
            }
        }
        self.dialogs.iter().find_map(|(session_id, queue)| {
            queue
                .front()
                .map(|dialog| (session_id.clone(), dialog.id.clone()))
        })
    }

    fn dialog_mut(&mut self, session_id: &str, request_id: &str) -> Option<&mut PromptDialog> {
        self.dialogs
            .get_mut(session_id)
            .and_then(|queue| queue.get_mut(request_id))
    }

    fn remove_dialog(&mut self, session_id: &str, request_id: &str) {
        let mut empty = false;
        if let Some(queue) = self.dialogs.get_mut(session_id) {
            queue.remove(request_id);
            empty = queue.is_empty();
        }
        if empty {
            self.dialogs.remove(session_id);
        }
        self.dialog_deadlines
            .remove(&(session_id.to_owned(), request_id.to_owned()));
    }

    fn mark_dialog_expired(&mut self, session_id: &str, request_id: &str) {
        if let Some(dialog) = self.dialog_mut(session_id, request_id) {
            dialog.mark_expired();
        }
        self.dialog_deadlines
            .remove(&(session_id.to_owned(), request_id.to_owned()));
    }

    fn expire_dialogs(&mut self) {
        let now = Instant::now();
        let expired: Vec<(String, String)> = self
            .dialog_deadlines
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for (session_id, request_id) in expired {
            self.mark_dialog_expired(&session_id, &request_id);
        }
    }

    fn submit_dialog(&mut self) {
        let Some((session_id, request_id)) = self.visible_dialog_context() else {
            return;
        };
        let dialog = match self
            .dialogs
            .get(&session_id)
            .and_then(|queue| queue.front())
        {
            Some(dialog) if dialog.id == request_id => dialog.clone(),
            _ => return,
        };
        if dialog.state == DialogState::Expired {
            return;
        }
        if self.daemon.is_none() {
            self.remove_dialog(&session_id, &request_id);
            return;
        }
        let answer = answer_value(&dialog.submit());
        let result = match self.daemon.as_mut() {
            Some(conn) => conn
                .client
                .sessions_ui_response(&session_id, &request_id, answer),
            None => Ok(()),
        };
        self.finish_dialog_response(&session_id, &request_id, result);
    }

    fn cancel_dialog(&mut self) {
        let Some((session_id, request_id)) = self.visible_dialog_context() else {
            return;
        };
        let dialog = match self
            .dialogs
            .get(&session_id)
            .and_then(|queue| queue.front())
        {
            Some(dialog) if dialog.id == request_id => dialog.clone(),
            _ => return,
        };
        if dialog.state == DialogState::Expired || self.daemon.is_none() {
            self.remove_dialog(&session_id, &request_id);
            return;
        }
        let answer = answer_value(&dialog.cancel());
        let result = match self.daemon.as_mut() {
            Some(conn) => conn
                .client
                .sessions_ui_response(&session_id, &request_id, answer),
            None => Ok(()),
        };
        self.finish_dialog_response(&session_id, &request_id, result);
    }

    fn finish_dialog_response(
        &mut self,
        session_id: &str,
        request_id: &str,
        result: Result<(), ClientError>,
    ) {
        match result {
            Ok(()) => self.remove_dialog(session_id, request_id),
            Err(err) if dialog_answer_gone(&err) => {
                self.mark_dialog_expired(session_id, request_id);
                self.set_error_status(
                    format!(
                        "{}: {}",
                        i18n::DIALOG_EXPIRED_STATUS,
                        one_line(&err.summary())
                    ),
                    &err.details(),
                );
            }
            Err(err) => self.record_error(&err),
        }
    }

    fn handle_link(&mut self, url: &str) {
        if !is_web_link(url) {
            return;
        }
        let _ = std::process::Command::new("xdg-open")
            .arg(url.trim())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    fn write_focus(&self) {
        let Some(path) = &self.focus_file else {
            return;
        };
        write_focus_file(path, self.focused, self.session_tabs.active());
    }

    fn sync_placeholder_pane(&mut self) {
        // The pane grid shows the active session while any tab is open; only the placeholder
        // (no active tab) follows project selection and resets when the last tab closes.
        if self.session_tabs.active().is_some() {
            return;
        }
        let title = pane_title(self.selected_project.as_ref());
        let project = self.selected_project.clone();
        let mut chat = ChatModel::new();
        chat.set_model(&self.config.general.default_model);
        chat.set_thinking_level(&self.config.general.default_thinking);
        if let Some(pane) = self.active_pane_mut() {
            pane.project = project;
            pane.title = title;
            pane.chat = chat;
            pane.input.clear();
        }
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
            i18n::ACTION_DIALOG_ACTION_FAILED.to_owned(),
        ));
    }
    if status == "skipped" {
        return Err(ModuleError::Rejected(
            i18n::ACTION_DIALOG_SKIPPED.to_owned(),
        ));
    }
    if let Some(result) = outcome.get("result").filter(|value| !value.is_null()) {
        return serde_json::from_value::<ActionResult>(result.clone()).map_err(|err| {
            ModuleError::Failed(format!("{}: {err}", i18n::ACTION_DIALOG_INVALID_RESULT))
        });
    }
    if queued || status == "queued" {
        return Ok(ActionResult {
            message: i18n::ACTION_DIALOG_QUEUED.to_owned(),
            dry_run,
            payload_preview: None,
        });
    }
    Err(ModuleError::Failed(
        i18n::ACTION_DIALOG_MISSING_RESULT.to_owned(),
    ))
}

fn non_empty_filter(value: String) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn payload_text(request: &ExtensionUiRequest, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        request
            .payload
            .get(*key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

fn parse_snapshot(snapshot: &Value) -> Result<(u64, Vec<SessionSummary>), serde_json::Error> {
    let seq = snapshot.get("seq").and_then(Value::as_u64).unwrap_or(0);
    let sessions = match snapshot.get("sessions") {
        Some(value) => serde_json::from_value::<Vec<SessionSummary>>(value.clone())?,
        None => Vec::new(),
    };
    Ok((seq, sessions))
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

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn answer_value(response: &ExtensionUiResponse) -> Value {
    if let Some(confirmed) = response.confirmed {
        json!({ "confirmed": confirmed })
    } else if response.cancelled == Some(true) {
        json!({ "cancelled": true })
    } else {
        json!({ "value": response.value.clone().unwrap_or_default() })
    }
}

fn dialog_answer_gone(err: &ClientError) -> bool {
    match err {
        ClientError::Daemon(error) => {
            if matches!(
                error.code,
                ErrorCode::NotFound
                    | ErrorCode::Conflict
                    | ErrorCode::InvalidRequest
                    | ErrorCode::Timeout
            ) {
                return true;
            }
            let message = error.message.to_ascii_lowercase();
            message.contains("unknown")
                || message.contains("expired")
                || message.contains("not found")
                || message.contains("not running")
                || message.contains("no pending")
                || message.contains("already")
        }
        _ => false,
    }
}

/// Periodic tick stream for draining daemon events (50–100 ms).
///
/// `iced::time::every` requires the `tokio` or `smol` backend, while the GUI uses the
/// `thread-pool` feature; a tiny timer thread feeding a futures channel provides the same
/// subscription without changing crate features.
fn tick_stream(interval: &Duration) -> iced::futures::channel::mpsc::UnboundedReceiver<Message> {
    let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
    let interval = *interval;
    let _ = std::thread::Builder::new()
        .name("hive-ui-tick".to_owned())
        .spawn(move || loop {
            std::thread::sleep(interval);
            if sender.unbounded_send(Message::Tick).is_err() {
                break;
            }
        });
    receiver
}

fn pane_title(project: Option<&PathBuf>) -> String {
    project
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| i18n::SESSION_PLACEHOLDER.to_owned())
}

fn shortcut_from_event(event: &iced::keyboard::Event) -> Option<Action> {
    match event {
        iced::keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat,
            ..
        } => {
            if *repeat {
                return None;
            }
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

#[cfg(test)]
mod tests {
    use super::is_web_link;

    #[test]
    fn placeholder_pane_is_not_clobbered_while_session_active_and_resets_after_last_close() {
        use super::*;

        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        app.selected_project = Some(PathBuf::from("/work/alpha"));
        app.sync_placeholder_pane();

        let _ = app.update(Message::NewSession);
        let id = app
            .session_tabs
            .active()
            .expect("active session")
            .to_owned();
        let _ = app.update(Message::ComposerChanged("keep me".to_owned()));
        let _ = app.update(Message::SendPrompt);
        assert_eq!(app.active_input(), Some(""));
        assert_eq!(app.active_chat().expect("chat").messages().len(), 1);

        let pane = app.panes.get(app.active_pane).expect("pane");
        let session_title = pane.title.clone();
        let session_project = pane.project.clone();

        app.select_project(PathBuf::from("/work/beta"));
        let pane = app.panes.get(app.active_pane).expect("pane");
        assert_eq!(pane.title, session_title);
        assert_eq!(pane.project, session_project);
        assert_eq!(app.active_chat().expect("chat").messages().len(), 1);

        let _ = app.update(Message::RequestCloseTab(id));
        assert!(app.session_tabs().active().is_none());
        let pane = app.panes.get(app.active_pane).expect("pane");
        assert_eq!(pane.project, Some(PathBuf::from("/work/beta")));
        assert_eq!(pane.title, "beta");
        assert!(pane.chat.messages().is_empty());
        assert!(pane.input.is_empty());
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
}
