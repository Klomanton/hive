//! Shell terminal tabs (T21; spec §3 UC-9, §12).
//!
//! Terminal tabs are independent from agent sessions: opening, activating or
//! closing a tab never touches `SessionTabs`, `ProjectSessions` or daemon
//! session state.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::i18n;

pub use hive_term::TerminalError;

/// Identifier of an open terminal tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalTabId(u64);

/// Terminal pane owned by a tab.
///
/// Wraps [`hive_term::TerminalPane`], which runs the shell in the project
/// directory and owns the PTY process group. Dropping the pane closes it and
/// kills the whole shell session.
pub struct TerminalPane {
    inner: hive_term::TerminalPane,
}

impl fmt::Debug for TerminalPane {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalPane")
            .field("pid", &self.inner.pid())
            .field("alive", &self.inner.is_alive())
            .finish()
    }
}

impl TerminalPane {
    /// Spawns a shell in `cwd`, using `shell` or the default login shell.
    pub fn spawn(cwd: &Path, shell: Option<&str>) -> Result<Self, TerminalError> {
        hive_term::TerminalPane::spawn(cwd, shell).map(|inner| Self { inner })
    }

    /// Returns the shell process id.
    pub fn pid(&self) -> u32 {
        self.inner.pid()
    }

    /// Writes raw bytes to the PTY input.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), TerminalError> {
        self.inner.write(bytes)
    }

    /// Sends one line to the shell, appending a newline.
    pub fn send_line(&mut self, line: &str) -> Result<(), TerminalError> {
        self.inner.send_line(line)
    }

    /// Reads PTY output until `needle` appears or `timeout` expires.
    pub fn wait_for_output(
        &mut self,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, TerminalError> {
        self.inner.wait_for_output(needle, timeout)
    }

    /// Returns the current terminal screen text.
    pub fn screen_text(&self) -> String {
        self.inner.screen_text()
    }

    /// Resizes the terminal to `cols` by `rows` cells.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        self.inner.resize(cols, rows)
    }

    /// Kills the PTY and all child processes in the shell's process group.
    pub fn close(&mut self) -> Result<(), TerminalError> {
        self.inner.close()
    }

    /// Reports whether the shell process is still alive.
    pub fn is_alive(&self) -> bool {
        self.inner.is_alive()
    }
}

/// One open terminal tab, independent from agent session tabs.
#[derive(Debug)]
pub struct TerminalTab {
    pub id: TerminalTabId,
    pub project_path: PathBuf,
    pub title: String,
    /// Pane state, `None` when the shell could not be spawned.
    pub pane: Option<TerminalPane>,
}

/// Open terminal tabs and the active selection.
#[derive(Debug)]
pub struct TerminalTabs {
    tabs: Vec<TerminalTab>,
    active: Option<TerminalTabId>,
    next_id: u64,
}

impl Default for TerminalTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalTabs {
    /// Creates an empty terminal tab strip.
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            next_id: 0,
        }
    }

    /// Opens a terminal tab for `project_path` and makes it active.
    ///
    /// Each call returns a fresh tab id, even for the same project. The shell
    /// is spawned in the project directory; if spawning fails the tab is still
    /// created with `pane: None`.
    pub fn open(&mut self, project_path: &Path, title: &str) -> TerminalTabId {
        self.next_id = self.next_id.wrapping_add(1);
        if self.next_id == 0 {
            self.next_id = 1;
        }
        let id = TerminalTabId(self.next_id);
        let pane = TerminalPane::spawn(project_path, None).ok();
        self.tabs.push(TerminalTab {
            id,
            project_path: project_path.to_path_buf(),
            title: title.to_owned(),
            pane,
        });
        self.active = Some(id);
        id
    }

    /// Closes a tab, killing its pane; returns whether the tab existed.
    pub fn close(&mut self, id: TerminalTabId) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        let was_active = self.active == Some(id);
        self.tabs.remove(index);
        if was_active {
            if self.tabs.is_empty() {
                self.active = None;
            } else {
                let next = index.min(self.tabs.len() - 1);
                self.active = Some(self.tabs[next].id);
            }
        }
        true
    }

    /// Open terminal tabs in display order.
    pub fn tabs(&self) -> &[TerminalTab] {
        &self.tabs
    }

    /// Active terminal tab id, if any.
    pub fn active(&self) -> Option<TerminalTabId> {
        self.active
    }

    /// Switches the active tab; unknown ids are ignored.
    pub fn activate(&mut self, id: TerminalTabId) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            self.active = Some(id);
        }
    }

    /// Number of open terminal tabs.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Active tab, if any.
    pub fn active_tab(&self) -> Option<&TerminalTab> {
        let active = self.active?;
        self.tabs.iter().find(|tab| tab.id == active)
    }

    /// Mutable access to the active tab, if any.
    pub fn active_tab_mut(&mut self) -> Option<&mut TerminalTab> {
        let active = self.active?;
        self.tabs.iter_mut().find(|tab| tab.id == active)
    }

    /// Pane of the active tab, if the tab exists and its shell spawned.
    pub fn active_pane(&self) -> Option<&TerminalPane> {
        self.active_tab()?.pane.as_ref()
    }

    /// Mutable access to the active tab's pane, if any.
    pub fn active_pane_mut(&mut self) -> Option<&mut TerminalPane> {
        self.active_tab_mut()?.pane.as_mut()
    }

    /// Current screen text of the active tab's pane, if any.
    pub fn active_screen_text(&self) -> Option<String> {
        self.active_pane().map(TerminalPane::screen_text)
    }

    /// Sends one line to the active tab's pane; `Closed` when there is no pane.
    pub fn send_line_to_active(&mut self, line: &str) -> Result<(), TerminalError> {
        match self.active_pane_mut() {
            Some(pane) => pane.send_line(line),
            None => Err(TerminalError::Closed),
        }
    }

    /// Single-line English empty-state text when no tab is open; empty string
    /// while at least one tab exists.
    pub fn empty_text(&self) -> &'static str {
        if self.tabs.is_empty() {
            i18n::terminal_empty()
        } else {
            ""
        }
    }
}
