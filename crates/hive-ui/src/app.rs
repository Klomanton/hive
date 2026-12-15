//! Iced application state and update logic for the hive GUI (T8).
//!
//! The app is intentionally split into small modules: [`crate::theme`] owns theming,
//! [`crate::views`] renders the layout and [`crate::projects`] owns the project list. Later tasks
//! add chat/session-tab/history fields and modules to [`App`] (T9–T11).

use std::collections::BTreeMap;
use std::path::PathBuf;

use hive_core::{Config, Paths, SessionState};
use hive_pi::Event;
use iced::widget::{button, column, container, pane_grid, row, text};
use iced::{Alignment, Element, Length, Subscription, Task, Theme};

use crate::chat::ChatModel;
use crate::headless::{shortcut_for, Action, KeyCombo};
use crate::i18n;
use crate::projects::ProjectList;
use crate::sessions::SessionTabs;
use crate::theme::{self, Appearance};
use crate::views;

/// Content of one center pane.
#[derive(Debug, Clone)]
pub struct PaneContent {
    pub project: Option<PathBuf>,
    pub title: String,
    pub chat: ChatModel,
    pub input: String,
}

/// Messages handled by the GUI.
#[derive(Debug, Clone)]
pub enum Message {
    Keyboard(iced::keyboard::Event),
    BeginAddProject,
    ProjectInputChanged(String),
    SubmitProject,
    CancelAddProject,
    ProjectSelected(PathBuf),
    RemoveProject(PathBuf),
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
    SessionEvent {
        session_id: String,
        event: Event,
    },
}

/// Top-level GUI state.
pub struct App {
    config: Config,
    projects: ProjectList,
    selected_project: Option<PathBuf>,
    panes: pane_grid::State<PaneContent>,
    active_pane: pane_grid::Pane,
    project_input: Option<String>,
    appearance: Appearance,
    session_tabs: SessionTabs,
    session_panes: BTreeMap<String, PaneContent>,
    next_session_seq: u64,
    pending_close: Option<String>,
}

impl App {
    /// Boots the application from `~/.config/hive/config.toml` when present, falling back to the
    /// default configuration on any read or parse error.
    pub fn new() -> Self {
        let config = load_config();
        let projects = ProjectList::scan(&config);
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
        });
        Self {
            config,
            projects,
            selected_project,
            panes,
            active_pane,
            project_input: None,
            appearance: theme::current_appearance(),
            session_tabs: SessionTabs::new(),
            session_panes: BTreeMap::new(),
            next_session_seq: 0,
            pending_close: None,
        }
    }

    /// Loaded configuration.
    pub fn config(&self) -> &Config {
        &self.config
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

    /// Handles one message, mutating state in place.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Keyboard(event) => {
                if let Some(action) = shortcut_from_event(&event) {
                    self.handle_shortcut(action);
                }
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
                        self.selected_project = Some(path);
                        self.sync_placeholder_pane();
                    }
                }
            }
            Message::CancelAddProject => {
                self.project_input = None;
            }
            Message::ProjectSelected(path) => {
                self.selected_project = Some(path);
                self.project_input = None;
                self.sync_placeholder_pane();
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
            }
            Message::ToggleTheme => {
                self.appearance = self.appearance.toggled();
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
                self.submit_prompt();
            }
            Message::SteerPrompt => {
                self.submit_prompt();
            }
            Message::Stop => {
                if let Some(pane) = self.active_pane_mut() {
                    pane.chat.request_stop();
                }
            }
            Message::ModelSelected(model) => {
                if let Some(pane) = self.active_pane_mut() {
                    pane.chat.set_model(&model);
                }
            }
            Message::ThinkingLevelSelected(level) => {
                if let Some(pane) = self.active_pane_mut() {
                    pane.chat.set_thinking_level(&level);
                }
            }
            Message::LinkClicked(_) => {}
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
                self.session_tabs.apply_state(&session_id, state);
            }
            Message::SessionEvent { session_id, event } => {
                self.apply_session_event(&session_id, &event);
            }
        }
        Task::none()
    }

    /// Renders the complete application view tree.
    pub fn view(&self) -> Element<'_, Message> {
        let sidebar = views::projects::view(
            &self.projects,
            self.selected_project.as_deref(),
            self.project_input.as_deref(),
        );
        let workspace = self.workspace_view();
        let layout = row![sidebar, workspace].height(Length::Fill);
        container(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(8)
            .into()
    }

    /// Returns the active Iced theme.
    pub fn theme(&self) -> Theme {
        theme::theme(self.appearance)
    }

    /// Window title.
    pub fn title(&self) -> String {
        i18n::APP_TITLE.to_owned()
    }

    /// Subscribes to the keyboard events that drive v1 navigation shortcuts.
    pub fn subscription(&self) -> Subscription<Message> {
        iced::keyboard::listen().map(Message::Keyboard)
    }

    fn workspace_view(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let grid = pane_grid(&self.panes, |_pane, content, _is_maximized| {
            let body = views::chat::view(&content.chat, &content.input, &theme);
            let title_bar = pane_grid::TitleBar::new(text(&content.title).size(14));
            pane_grid::Content::new(body).title_bar(title_bar)
        })
        .spacing(4)
        .on_drag(Message::PaneDragged)
        .on_resize(8, Message::PaneResized);

        let mut workspace = column![
            views::session_tabs::view(&self.session_tabs),
            views::session_tabs::counts_view(self.session_tabs.counts()),
        ]
        .spacing(4);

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
                self.project_input = Some(String::new());
            }
            Action::SendPrompt => {
                self.submit_prompt();
            }
            Action::Stop => {
                if let Some(pane) = self.active_pane_mut() {
                    pane.chat.request_stop();
                }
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
                self.project_input = None;
                self.pending_close = None;
            }
        }
    }

    fn active_pane_mut(&mut self) -> Option<&mut PaneContent> {
        let pane = self.active_pane;
        self.panes.get_mut(pane)
    }

    fn submit_prompt(&mut self) {
        if let Some(pane) = self.active_pane_mut() {
            let text = pane.input.trim().to_owned();
            if text.is_empty() {
                return;
            }
            pane.chat.apply_event(&Event::MessageEnd {
                message: serde_json::json!({ "role": "user", "content": text }),
            });
            pane.input.clear();
        }
    }

    fn open_new_session(&mut self) {
        self.stash_active_session();
        self.next_session_seq += 1;
        let id = format!("session-{}", self.next_session_seq);
        let project_path = self.selected_project.clone().unwrap_or_default();
        let title = format!("{} {}", i18n::SESSION_DEFAULT_TITLE, self.next_session_seq);
        self.session_tabs
            .open(id.clone(), project_path.clone(), title.clone());

        let mut chat = ChatModel::new();
        chat.set_model(&self.config.general.default_model);
        chat.set_thinking_level(&self.config.general.default_thinking);
        let content = PaneContent {
            project: Some(project_path),
            title,
            chat,
            input: String::new(),
        };
        self.session_panes.insert(id, content.clone());
        self.set_active_pane_content(content);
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
        if matches!(tab.state, SessionState::Running | SessionState::Compacting) {
            self.pending_close = Some(id);
        } else {
            self.pending_close = None;
            self.close_tab_now(&id);
        }
    }

    fn close_tab_now(&mut self, id: &str) {
        if self.session_tabs.active() == Some(id) {
            self.session_panes.remove(id);
            self.session_tabs.close(id);
            self.load_active_session();
            return;
        }
        self.session_panes.remove(id);
        self.session_tabs.close(id);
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

    fn apply_session_event(&mut self, session_id: &str, event: &Event) {
        let Some(current) = self
            .session_tabs
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .map(|tab| tab.state)
        else {
            return;
        };
        let next = hive_pi::state_transition(current, event);
        self.session_tabs.apply_state(session_id, next);
        if self.session_tabs.active() == Some(session_id) {
            if let Some(pane) = self.active_pane_mut() {
                pane.chat.apply_event(event);
            }
        } else if let Some(pane) = self.session_panes.get_mut(session_id) {
            pane.chat.apply_event(event);
        }
    }

    fn sync_placeholder_pane(&mut self) {
        let title = pane_title(self.selected_project.as_ref());
        for (_, pane) in self.panes.iter_mut() {
            pane.project.clone_from(&self.selected_project);
            pane.title.clone_from(&title);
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

fn load_config() -> Config {
    let Ok(paths) = Paths::from_env() else {
        return Config::default();
    };
    if !paths.config_file.is_file() {
        return Config::default();
    }
    Config::load(&paths.config_file).unwrap_or_default()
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
