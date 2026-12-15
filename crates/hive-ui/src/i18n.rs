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

/// Empty state: no projects discovered in configured roots.
pub const EMPTY_NO_PROJECTS: &str = "No projects yet. Add a project folder to get started.";

/// Empty state: a project has no sessions.
pub const EMPTY_NO_SESSIONS: &str = "Select a project and start a new session.";

/// Empty state: pi binary was not found.
pub const EMPTY_NO_PI: &str = "pi was not found. Install pi or check the binary path in settings.";

/// Empty state: no tracker modules are enabled.
pub const EMPTY_NO_MODULES: &str = "No tracker modules are enabled.";

/// Placeholder in the chat composer input.
pub const COMPOSER_PLACEHOLDER: &str = "Type a prompt…";

/// Button that sends the prompt as a steering message.
pub const STEER_PROMPT: &str = "Steer";

/// Button label while an abort has been requested.
pub const STOPPING: &str = "Stopping…";

/// Indicator shown while context compaction is running.
pub const COMPACTING: &str = "Compacting context…";

/// Empty chat timeline hint.
pub const CHAT_EMPTY: &str = "Start the conversation with a prompt.";

/// Label for the model selector.
pub const MODEL_LABEL: &str = "Model";

/// Placeholder for the model selector.
pub const MODEL_PLACEHOLDER: &str = "Select model";

/// Label for the thinking level selector.
pub const THINKING_LABEL: &str = "Thinking";

/// Placeholder for the thinking level selector.
pub const THINKING_PLACEHOLDER: &str = "Select thinking level";

/// Role label for user messages.
pub const ROLE_USER: &str = "You";

/// Role label for assistant messages.
pub const ROLE_ASSISTANT: &str = "Assistant";

/// Tool card state while the call is running.
pub const TOOL_RUNNING: &str = "running";

/// Tool card state after an error result.
pub const TOOL_ERROR: &str = "error";

/// Tool card state after a successful result.
pub const TOOL_DONE: &str = "done";

/// Queue summary prefix for steering messages.
pub const QUEUE_STEER: &str = "steer";

/// Queue summary prefix for follow-up messages.
pub const QUEUE_FOLLOW_UP: &str = "follow-up";

/// Default title prefix for newly opened session tabs.
pub const SESSION_DEFAULT_TITLE: &str = "Session";

/// Short close control on a session tab.
pub const CLOSE_TAB_BUTTON: &str = "×";

/// Confirmation prompt before closing a running session.
pub const CLOSE_CONFIRMATION: &str = "This session is running. Close it anyway?";

/// Button that confirms closing a running session.
pub const CLOSE_CONFIRM: &str = "Close anyway";

/// Status badge label: session created, not started.
pub const STATUS_CREATED: &str = "Created";

/// Status badge label: waiting for the concurrency limit.
pub const STATUS_QUEUED: &str = "Queued";

/// Status badge label: process started, RPC not answered yet.
pub const STATUS_STARTING: &str = "Starting";

/// Status badge label: process alive, no run in progress.
pub const STATUS_IDLE: &str = "Idle";

/// Status badge label: a run is in progress.
pub const STATUS_RUNNING: &str = "Running";

/// Status badge label: waiting for the user's answer.
pub const STATUS_WAITING_USER: &str = "Waiting";

/// Status badge label: context compaction in progress.
pub const STATUS_COMPACTING: &str = "Compacting";

/// Status badge label: run finished successfully.
pub const STATUS_DONE: &str = "Done";

/// Status badge label: provider error or failed run.
pub const STATUS_ERROR: &str = "Error";

/// Status badge label: stopped by the user.
pub const STATUS_STOPPED: &str = "Stopped";

/// Status badge label: process gone after daemon restart.
pub const STATUS_INTERRUPTED: &str = "Interrupted";

/// Counts summary label: running sessions.
pub const COUNTS_RUNNING: &str = "running";

/// Counts summary label: sessions waiting for the user.
pub const COUNTS_WAITING: &str = "waiting";

/// Counts summary label: sessions in error.
pub const COUNTS_ERROR: &str = "error";

/// Counts summary label: queued sessions.
pub const COUNTS_QUEUED: &str = "queued";

/// Status line shown while `hived` is not reachable and the GUI runs locally.
pub const DAEMON_UNAVAILABLE: &str = "Daemon is not running — working locally";

/// Prefix for a daemon request error shown in the status line.
pub const REQUEST_FAILED: &str = "Daemon request failed";

/// Toolbar/page title for the session history page.
pub const HISTORY_TITLE: &str = "History";

/// Toolbar button that opens the history page.
pub const HISTORY_BUTTON: &str = "History";

/// Button that returns from history to the workspace.
pub const HISTORY_BACK: &str = "Back to workspace";

/// Placeholder for the history search input.
pub const HISTORY_SEARCH_PLACEHOLDER: &str = "Search sessions";

/// Placeholder of the history project filter.
pub const HISTORY_ALL_PROJECTS: &str = "All projects";

/// Placeholder of the history state filter.
pub const HISTORY_ALL_STATES: &str = "All states";

/// Button that clears history search and filters.
pub const HISTORY_CLEAR_FILTERS: &str = "Clear filters";

/// Button that resumes/opens one history entry.
pub const HISTORY_OPEN_ENTRY: &str = "Open";

/// Label for the preset field of a history entry.
pub const HISTORY_PRESET_LABEL: &str = "Preset";

/// Empty state: no sessions match the history filters.
pub const HISTORY_EMPTY: &str = "No sessions match your filters.";

/// Status line when a history entry has no pi session file to restore.
pub const HISTORY_NO_SESSION_FILE: &str = "Session has no history file to resume";

/// Marker shown when the pi session file was deleted and history cannot be restored.
pub const HISTORY_UNAVAILABLE: &str = "History unavailable — chat continues in a new file";

/// Prefix for a session resume/parse error shown in the status line.
pub const RESUME_FAILED: &str = "Cannot resume session";

/// Toggle/line label shown next to an error status for the detailed error text.
pub const DETAILS: &str = "Details";

/// Status line when a prompt is submitted with a daemon connected but no active session.
pub const NO_ACTIVE_SESSION: &str = "No active session — create a new session first.";

/// Default title of an extension UI prompt dialog without a title.
pub const PROMPT_DIALOG_TITLE: &str = "Agent request";

/// Label of the prompt dialog queue position/count.
pub const DIALOG_QUEUE_LABEL: &str = "Dialog";

/// Notice shown on an expired prompt dialog.
pub const DIALOG_EXPIRED: &str = "This request has expired.";

/// Status line prefix when a dialog answer is rejected because it expired or is unknown.
pub const DIALOG_EXPIRED_STATUS: &str = "Request expired";

/// Button that submits the prompt dialog answer.
pub const DIALOG_SUBMIT: &str = "Submit";

/// Button that dismisses an expired prompt dialog.
pub const DIALOG_DISMISS: &str = "Dismiss";

/// Confirm dialog choice: yes.
pub const DIALOG_CONFIRM_YES: &str = "Yes";

/// Confirm dialog choice: no.
pub const DIALOG_CONFIRM_NO: &str = "No";

/// Label shown when the confirm dialog is set to yes.
pub const DIALOG_CONFIRMED_YES: &str = "Confirmed: yes";

/// Label shown when the confirm dialog is set to no.
pub const DIALOG_CONFIRMED_NO: &str = "Confirmed: no";

/// Placeholder of the single-line input dialog field.
pub const DIALOG_INPUT_PLACEHOLDER: &str = "Enter a value";

/// Placeholder of the editor dialog field.
pub const DIALOG_EDITOR_PLACEHOLDER: &str = "Enter text";

/// Notice shown when a select dialog has no options.
pub const DIALOG_NO_OPTIONS: &str = "No options available";

/// Toolbar button that opens the subscriptions page.
pub const SUBS_BUTTON: &str = "Subscriptions";

/// Toolbar/page title for the subscriptions page.
pub const SUBS_TITLE: &str = "Subscriptions";

/// Button that returns from subscriptions to the workspace.
pub const SUBS_BACK: &str = "Back to workspace";

/// Toolbar button that forces fresh provider auth checks in the background.
pub const SUBS_REFRESH: &str = "Refresh";

/// Small indicator shown while a background subscriptions request is in flight.
pub const SUBS_REFRESHING: &str = "Refreshing…";

/// Label of the active subscription row.
pub const SUBS_ACTIVE: &str = "Active";

/// Label of the fallback subscription row.
pub const SUBS_FALLBACK: &str = "Fallback";

/// Label of the last-check timestamp row.
pub const SUBS_CHECKED_AT: &str = "Last checked";

/// Placeholder shown when a subscription value, readiness or timestamp is unknown.
pub const SUBS_UNKNOWN: &str = "unknown";

/// Heading of the provider readiness list.
pub const SUBS_READINESS: &str = "Provider readiness";

/// Shown when no provider readiness entries are available.
pub const SUBS_NO_PROVIDERS: &str = "No provider readiness information";

/// Red badge text shown when the active subscription needs attention (UC-10).
pub const SUBS_ACTIVE_WARNING: &str = "Active subscription needs attention";
