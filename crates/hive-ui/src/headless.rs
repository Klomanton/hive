//! Headless GUI smoke support, keyboard shortcuts and empty states (T8).

/// User actions bound to the required v1 shortcuts (spec §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewSession,
    ProjectPalette,
    NextTab,
    CloseTab,
    CloseDialog,
    SendPrompt,
    Stop,
}

/// A normalized key press: control modifier plus a lowercase key name
/// (`"n"`, `"p"`, `"tab"`, `"w"`, `"esc"`, `"enter"`, `"."`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub key: String,
}

/// Maps a normalized key combo to one of the required v1 actions, if bound.
pub fn shortcut_for(_key: &KeyCombo) -> Option<Action> {
    todo!("T8: map Ctrl+N/P/Tab/W, Esc, Ctrl+Enter and Ctrl+. to actions")
}

/// Renders the application tree in headless Iced without a window or GPU and returns node count.
pub fn headless_smoke_nodes() -> usize {
    todo!("T8: headless Iced smoke test requires adding iced to hive-ui")
}

/// Empty-state variants from spec §12.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyState {
    NoProjects,
    NoSessions,
    NoPi,
    NoModules,
}

impl EmptyState {
    /// Single-line English message shown for this empty state.
    pub fn text(self) -> &'static str {
        todo!("T8: provide the English empty-state texts")
    }
}
