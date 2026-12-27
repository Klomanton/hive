//! Headless GUI smoke support, keyboard shortcuts and empty states (T8).

use std::env;
use std::path::Path;

use iced::advanced::widget::Tree;

use crate::app::App;
use crate::i18n;

/// User actions bound to the required v1 shortcuts (spec §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewSession,
    ProjectPalette,
    CommandPalette,
    ShortcutsHelp,
    NextTab,
    CloseTab,
    CloseDialog,
}

/// A normalized key press: control modifier plus a lowercase key name
/// (`"n"`, `"p"`, `"tab"`, `"w"`, `"esc"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub key: String,
}

/// Maps a normalized key combo to one of the required v1 actions, if bound.
pub fn shortcut_for(key: &KeyCombo) -> Option<Action> {
    let name = key.key.to_ascii_lowercase();
    match (key.ctrl, name.as_str()) {
        (true, "n") => Some(Action::NewSession),
        (true, "p") => Some(Action::ProjectPalette),
        (true, "k") => Some(Action::CommandPalette),
        (true, "/") => Some(Action::ShortcutsHelp),
        (true, "tab") => Some(Action::NextTab),
        (true, "w") => Some(Action::CloseTab),
        (false, "esc") => Some(Action::CloseDialog),
        _ => None,
    }
}

/// Renders the application tree in headless Iced without a window or GPU and returns node count.
///
/// Iced 0.14 can materialize the real widget state tree without initializing a window,
/// compositor or GPU: we build the same `App::view()` element the window uses and call
/// `Tree::new(&element)`, which recursively invokes every widget's `children()` (including
/// `pane_grid` pane contents). This requires the `advanced` feature for `Tree`; no renderer
/// instance is needed, so the minimal feature set (`tiny-skia` + `wayland` + `thread-pool`) is
/// enough. We do not call `layout`/`draw` here because those would need a renderer backend; the
/// node count still verifies the genuine application widget tree.
pub fn headless_smoke_nodes() -> usize {
    let mut config = hive_core::Config::default();
    config.general.project_roots = Vec::new();
    let app = App::local(config);
    let element = app.view();
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

/// Empty-state variants from spec §12.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyState {
    NoProjects,
    NoSessions,
    NoPi,
    NoModules,
}

/// Resolves the configured pi binary without panicking.
///
/// An absolute or path-like value must point to an existing file; a bare binary name is looked up
/// in every `PATH` entry. Missing `PATH` or unreadable entries simply resolve to `false`.
pub fn pi_binary_available(binary: &str) -> bool {
    let binary = binary.trim();
    if binary.is_empty() {
        return false;
    }
    let path = Path::new(binary);
    if path.is_absolute() || binary.contains('/') {
        return path.is_file();
    }
    let Some(paths) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&paths).any(|dir| dir.join(binary).is_file())
}

impl EmptyState {
    /// Single-line English message shown for this empty state.
    pub fn text(self) -> &'static str {
        match self {
            Self::NoProjects => i18n::empty_no_projects(),
            Self::NoSessions => i18n::empty_no_sessions(),
            Self::NoPi => i18n::empty_no_pi(),
            Self::NoModules => i18n::empty_no_modules(),
        }
    }
}
