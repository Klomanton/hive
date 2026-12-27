//! Command palette view model (Ctrl+K): commands, projects and open sessions with
//! case-insensitive filtering and keyboard selection. Contains no Iced types.

use std::path::PathBuf;

use crate::i18n;
use crate::projects::ProjectList;
use crate::sessions::SessionTabs;

/// Built-in palette commands available from any page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    NewSession,
    OpenHistory,
    OpenSubs,
    OpenModules,
    OpenTerminal,
    OpenSettings,
    ToggleTheme,
    ShowShortcuts,
    OpenProjectPalette,
}

impl Command {
    /// All commands in display order.
    pub const ALL: [Command; 9] = [
        Command::NewSession,
        Command::OpenHistory,
        Command::OpenSubs,
        Command::OpenModules,
        Command::OpenTerminal,
        Command::OpenSettings,
        Command::ToggleTheme,
        Command::ShowShortcuts,
        Command::OpenProjectPalette,
    ];

    /// Localized label shown in the palette.
    pub fn label(self) -> &'static str {
        match self {
            Command::NewSession => i18n::command_new_session(),
            Command::OpenHistory => i18n::command_open_history(),
            Command::OpenSubs => i18n::command_open_subs(),
            Command::OpenModules => i18n::command_open_modules(),
            Command::OpenTerminal => i18n::command_open_terminal(),
            Command::OpenSettings => i18n::command_open_settings(),
            Command::ToggleTheme => i18n::command_toggle_theme(),
            Command::ShowShortcuts => i18n::command_show_shortcuts(),
            Command::OpenProjectPalette => i18n::command_open_project_palette(),
        }
    }

    /// Keyboard shortcut hint shown on the right side of the command row, if any.
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            Command::NewSession => Some("Ctrl+N"),
            Command::ShowShortcuts => Some("Ctrl+/"),
            Command::OpenProjectPalette => Some("Ctrl+P"),
            Command::OpenHistory
            | Command::OpenSubs
            | Command::OpenModules
            | Command::OpenTerminal
            | Command::OpenSettings
            | Command::ToggleTheme => None,
        }
    }
}

/// Kind of selectable palette entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteItem {
    Command(Command),
    Project(PathBuf),
    Session(String),
}

/// Short alias for [`PaletteItem`].
pub type Item = PaletteItem;

/// One palette row: its action target, display label and optional shortcut hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub item: PaletteItem,
    pub label: String,
    pub hint: Option<String>,
}

impl Entry {
    /// Creates an entry with no hint.
    pub fn new(item: PaletteItem, label: impl Into<String>) -> Self {
        Self {
            item,
            label: label.into(),
            hint: None,
        }
    }

    /// Creates an entry for a built-in command using its localized label and shortcut hint.
    pub fn command(command: Command) -> Self {
        Self {
            item: PaletteItem::Command(command),
            label: command.label().to_owned(),
            hint: command.shortcut().map(str::to_owned),
        }
    }
}

/// Builds the palette entries from the current app context: built-in commands, projects and
/// open session tabs.
pub fn build_entries(projects: &ProjectList, sessions: &SessionTabs) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Command::ALL.into_iter().map(Entry::command).collect();
    for project in projects.entries() {
        let label = if project.valid {
            project.name.clone()
        } else {
            format!("{} ({})", project.name, i18n::project_missing())
        };
        entries.push(Entry::new(
            PaletteItem::Project(project.path.clone()),
            label,
        ));
    }
    for tab in sessions.tabs() {
        entries.push(Entry::new(
            PaletteItem::Session(tab.id.clone()),
            tab.title.clone(),
        ));
    }
    entries
}

/// State of the opened command palette overlay.
#[derive(Debug, Clone, Default)]
pub struct CommandPalette {
    query: String,
    items: Vec<Entry>,
    selected: usize,
}

impl CommandPalette {
    /// Builds a palette from the current projects and open sessions.
    pub fn new(projects: &ProjectList, sessions: &SessionTabs) -> Self {
        Self::from_entries(build_entries(projects, sessions))
    }

    /// Builds a palette from explicit entries (used by tests and custom contexts).
    pub fn from_entries(items: Vec<Entry>) -> Self {
        Self {
            query: String::new(),
            items,
            selected: 0,
        }
    }

    /// Current filter query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// All entries in display order before filtering.
    pub fn items(&self) -> &[Entry] {
        &self.items
    }

    /// Replaces the filter query and resets selection to the first match.
    pub fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
    }

    /// Entries whose label contains the query (case-insensitive, trimmed).
    pub fn filtered(&self) -> Vec<&Entry> {
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return self.items.iter().collect();
        }
        self.items
            .iter()
            .filter(|entry| entry.label.to_lowercase().contains(&query))
            .collect()
    }

    /// Index of the selected row within [`filtered`](Self::filtered), clamped to valid range.
    pub fn selected_index(&self) -> usize {
        let len = self.filtered().len();
        if len == 0 {
            0
        } else {
            self.selected.min(len - 1)
        }
    }

    /// Moves selection up one row, wrapping from the first row to the last.
    pub fn move_up(&mut self) {
        let len = self.filtered().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected.min(len - 1);
        self.selected = if current == 0 { len - 1 } else { current - 1 };
    }

    /// Moves selection down one row, wrapping from the last row to the first.
    pub fn move_down(&mut self) {
        let len = self.filtered().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected.min(len - 1);
        self.selected = (current + 1) % len;
    }

    /// Item at `index` within the filtered list, used by mouse clicks.
    pub fn item_at(&self, index: usize) -> Option<PaletteItem> {
        self.filtered().get(index).map(|entry| entry.item.clone())
    }

    /// Item of the currently selected row.
    pub fn selected_item(&self) -> Option<PaletteItem> {
        self.item_at(self.selected_index())
    }

    /// Item committed by Enter: the currently selected filtered row, if any.
    pub fn submit(&self) -> Option<PaletteItem> {
        self.selected_item()
    }
}
