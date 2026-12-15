//! English UI strings for v1 (spec §12).
//!
//! Russian is added in v1.7 together with a language switch; every user-facing string lives here
//! as a constant so that later translation only touches this module.

/// Application name shown in the window title.
pub const APP_TITLE: &str = "hive";

/// Left panel header.
pub const PROJECTS_TITLE: &str = "Projects";

/// Button that starts adding a project.
pub const ADD_PROJECT: &str = "Add project";

/// Button that confirms adding a project.
pub const SAVE: &str = "Save";

/// Button that cancels adding a project or closes the active dialog.
pub const CANCEL: &str = "Cancel";

/// Button that removes a project from the list.
pub const REMOVE_PROJECT: &str = "Remove";

/// Placeholder for the project path input.
pub const PROJECT_PATH_PLACEHOLDER: &str = "~/work/project";

/// Suffix shown next to a project whose directory is missing.
pub const PROJECT_MISSING: &str = "missing";

/// Shortcut hint in the project palette/header.
pub const PROJECT_PALETTE: &str = "Project palette (Ctrl+P)";

/// Button that creates a new session for the selected project.
pub const NEW_SESSION: &str = "New session (Ctrl+N)";

/// Button that closes the active session tab.
pub const CLOSE_TAB: &str = "Close tab (Ctrl+W)";

/// Button that sends the prompt in the composer.
pub const SEND_PROMPT: &str = "Send (Ctrl+Enter)";

/// Button that stops the running agent.
pub const STOP: &str = "Stop (Ctrl+.)";

/// Button toggling between light and dark themes.
pub const TOGGLE_THEME: &str = "Toggle theme";

/// Center pane placeholder until a session is opened.
pub const SESSION_PLACEHOLDER: &str = "No session selected";

/// Center pane placeholder when a session is running a placeholder shell.
pub const SESSION_PENDING: &str = "Session view is coming in the next milestone.";

/// Empty state: no projects discovered in configured roots.
pub const EMPTY_NO_PROJECTS: &str = "No projects yet. Add a project folder to get started.";

/// Empty state: a project has no sessions.
pub const EMPTY_NO_SESSIONS: &str = "Select a project and start a new session.";

/// Empty state: pi binary was not found.
pub const EMPTY_NO_PI: &str = "pi was not found. Install pi or check the binary path in settings.";

/// Empty state: no tracker modules are enabled.
pub const EMPTY_NO_MODULES: &str = "No tracker modules are enabled.";
