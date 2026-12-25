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

/// Toolbar button that opens the source-module page.
pub const MODULES_BUTTON: &str = "Sources";

/// Toolbar/page title for the source-module page.
pub const MODULES_TITLE: &str = "Sources";

/// Button that returns from the source-module page to the workspace.
pub const MODULES_BACK: &str = "Back to workspace";

/// Toolbar button that refreshes the module list and item cache.
pub const MODULES_REFRESH: &str = "Refresh";

/// Placeholder for the module item query filter (title or id).
pub const MODULES_QUERY_PLACEHOLDER: &str = "Filter by title or id";

/// Placeholder for the module item state filter.
pub const MODULES_STATE_PLACEHOLDER: &str = "Filter by state";

/// Placeholder for the module item label filter.
pub const MODULES_LABEL_PLACEHOLDER: &str = "Filter by label";

/// Button that clears all module tab filters.
pub const MODULES_CLEAR_FILTERS: &str = "Clear filters";

/// Per-item button that opens the item detail panel.
pub const MODULES_DETAILS_BUTTON: &str = "Details";

/// Per-item button that starts an agent session with the item context.
pub const MODULES_RUN_AGENT: &str = "Run agent";

/// Per-item button that opens the source system link.
pub const MODULES_OPEN_LINK: &str = "Open link";

/// Marker shown on an item belonging to a truncated group.
pub const MODULES_TRUNCATED: &str = "truncated";

/// Banner shown when the current module fetch was truncated.
pub const MODULES_TRUNCATED_BANNER: &str = "Some groups were truncated by the source limit.";

/// Empty state when the daemon reports no registered modules.
pub const MODULES_EMPTY: &str = "No tracker modules are enabled.";

/// Heading of the selected item detail panel.
pub const MODULES_DETAIL_TITLE: &str = "Item details";

/// One-line status when the run-agent action is used without an active project.
pub const MODULES_NO_ACTIVE_PROJECT: &str =
    "No active project — select a project before running an agent.";

/// One-line status after selecting an action button (execution is handled by T74).
pub const MODULES_ACTION_SELECTED: &str = "Selected module action";

/// One-line status when the run-agent action is pressed for an item no longer loaded.
pub const MODULES_ITEM_NOT_LOADED: &str = "Module item is not loaded anymore.";

/// Suffix appended to a module tab label whose last fetch failed.
pub const MODULES_TAB_ERROR_SUFFIX: &str = " !";

/// Suffix appended to a module tab label for a module disabled in configuration.
pub const MODULES_TAB_DISABLED_SUFFIX: &str = " (disabled)";

/// Suffix appended to a module tab label while its items are loading.
pub const MODULES_TAB_LOADING_SUFFIX: &str = " …";

/// Explanatory text shown inside a module tab while its items are loading.
pub const MODULES_LOADING: &str = "Loading items…";

/// Explanatory text shown inside a module tab for a disabled module.
pub const MODULES_DISABLED: &str = "Module is disabled.";

/// Prefix of the explanatory text shown inside a module tab whose fetch failed.
pub const MODULES_FAILED_PREFIX: &str = "Module failed";

/// Explanatory text shown inside a ready module tab that has no items at all.
pub const MODULES_NO_ITEMS: &str = "No items available in this module.";

/// Explanatory text shown inside a module tab when filters hide every item.
pub const MODULES_NO_MATCH: &str = "No items match the current filters.";

/// Prefix of the error shown on a module tab when the fetch thread cannot be spawned.
pub const MODULES_REQUEST_SPAWN_FAILED: &str = "Cannot start module request";

/// Prefix of the error shown on a module tab when the `modules.items` payload is malformed.
pub const MODULES_INVALID_ITEMS_RESPONSE: &str = "Invalid modules.items response";

/// Fallback error reason shown on a module tab for stale cached data without a daemon reason.
pub const MODULES_STALE_FALLBACK: &str = "stale cached data";

/// Title of an action confirmation dialog without an action label.
pub const ACTION_DIALOG_TITLE: &str = "Confirm action";

/// Heading above the action form fields.
pub const ACTION_DIALOG_FIELDS: &str = "Fields";

/// Marker appended to a required action field label.
pub const ACTION_DIALOG_REQUIRED: &str = "required";

/// Shown when an action declares no input fields.
pub const ACTION_DIALOG_NO_FIELDS: &str = "This action has no fields.";

/// Placeholder of an action text field.
pub const ACTION_DIALOG_TEXT_PLACEHOLDER: &str = "Enter text";

/// Placeholder of an action duration field.
pub const ACTION_DIALOG_DURATION_PLACEHOLDER: &str = "Duration, e.g. 45m or 1h30m";

/// Shown for a select field in read-only states when no option is selected.
pub const ACTION_DIALOG_NO_SELECTION: &str = "No option selected";

/// Shown for an empty field in read-only dialog states.
pub const ACTION_DIALOG_NO_VALUE: &str = "Not set";

/// Heading of the payload preview shown after a dry-run.
pub const ACTION_DIALOG_PAYLOAD_PREVIEW: &str = "Payload preview";

/// Error shown when the action payload preview cannot be built.
pub const ACTION_DIALOG_INVALID_PAYLOAD: &str = "Invalid payload";

/// Button that requests a dry-run preview of the action.
pub const ACTION_DIALOG_PREVIEW: &str = "Preview";

/// Button that confirms a previewed action.
pub const ACTION_DIALOG_CONFIRM: &str = "Confirm";

/// Button that cancels an action dialog without performing the action.
pub const ACTION_DIALOG_CANCEL: &str = "Cancel";

/// Button that closes a terminal action dialog.
pub const ACTION_DIALOG_CLOSE: &str = "Close";

/// Shown while the confirmed action is being submitted to the daemon.
pub const ACTION_DIALOG_SUBMITTING: &str = "Submitting…";

/// State label for a completed action.
pub const ACTION_DIALOG_DONE: &str = "Done";

/// State label for a failed action.
pub const ACTION_DIALOG_FAILED: &str = "Failed";

/// State label for a cancelled action.
pub const ACTION_DIALOG_CANCELLED: &str = "Cancelled";

/// Error when an action field id is unknown.
pub const ACTION_DIALOG_UNKNOWN_FIELD: &str = "Unknown field";

/// Error when text is entered into a non-text action field.
pub const ACTION_DIALOG_NOT_TEXT_FIELD: &str = "Field does not accept text";

/// Error when selecting an option on a non-select action field.
pub const ACTION_DIALOG_NOT_SELECT_FIELD: &str = "Field is not a select field";

/// Error when a select option index is outside the declared options.
pub const ACTION_DIALOG_OPTION_OUT_OF_RANGE: &str = "Option index is out of range";

/// Error when a required action field is empty or a selected option disappeared.
pub const ACTION_DIALOG_FIELD_REQUIRED: &str = "Field is required";

/// Error when a duration value does not use the supported minutes/hours syntax.
pub const ACTION_DIALOG_INVALID_DURATION: &str =
    "Invalid duration (use minutes like 45 or 90m, or hours like 1h30m)";

/// Error when a selected option index is not present in the field options.
pub const ACTION_DIALOG_INVALID_SELECTION: &str = "Selected option is not available";

/// Message returned when the host queued a rate-limited action.
pub const ACTION_DIALOG_QUEUED: &str = "Action queued";

/// Error reason when the host skipped a cancelled/queued action.
pub const ACTION_DIALOG_SKIPPED: &str = "Action was skipped";

/// Fallback failure reason when the host reports a failed action without details.
pub const ACTION_DIALOG_ACTION_FAILED: &str = "Action failed";

/// Error when the daemon returns a malformed action result payload.
pub const ACTION_DIALOG_INVALID_RESULT: &str = "Invalid module action result";

/// Error when the daemon reports success without a result object.
pub const ACTION_DIALOG_MISSING_RESULT: &str = "Module action returned no result";

/// Status when the selected action spec is no longer available on the item.
pub const ACTION_DIALOG_ACTION_NOT_FOUND: &str = "Selected action is not available";

/// Title of the pipeline-inside-pi stepper panel.
pub const PIPELINE_TITLE: &str = "Pipeline";

/// Heading of the reviewer verdict banner.
pub const PIPELINE_VERDICT_TITLE: &str = "Verdict";

/// Verdict banner label for `VERDICT: APPROVE`.
pub const PIPELINE_VERDICT_APPROVE: &str = "APPROVE";

/// Verdict banner label for `VERDICT: REQUEST_CHANGES`.
pub const PIPELINE_VERDICT_REQUEST_CHANGES: &str = "REQUEST_CHANGES";

/// Pipeline step status label before the step starts.
pub const PIPELINE_STEP_PENDING: &str = "pending";

/// Pipeline step status label while the subagent call is running.
pub const PIPELINE_STEP_RUNNING: &str = "running";

/// Pipeline step status label after a successful subagent call.
pub const PIPELINE_STEP_DONE: &str = "done";

/// Pipeline step status label after a failed subagent call.
pub const PIPELINE_STEP_FAILED: &str = "failed";

/// Prefix for the generic pipeline step label when neither title nor agent is present.
pub const PIPELINE_STEP_FALLBACK_PREFIX: &str = "Step";

/// Toolbar button that opens the terminal page.
pub const TERMINAL_BUTTON: &str = "Terminal";

/// Toolbar/page title for the terminal page.
pub const TERMINAL_TITLE: &str = "Terminal";

/// Button that returns from the terminal page to the workspace.
pub const TERMINAL_BACK: &str = "Back to workspace";

/// Button that opens a new terminal tab in the active project.
pub const TERMINAL_OPEN: &str = "Open terminal";

/// Button that closes a terminal tab.
pub const TERMINAL_CLOSE: &str = "Close";

/// Placeholder for the terminal command input.
pub const TERMINAL_INPUT_PLACEHOLDER: &str = "Type a command…";

/// Button that submits the terminal command input.
pub const TERMINAL_SEND: &str = "Run";

/// Empty state when no terminal tab is open.
pub const TERMINAL_EMPTY: &str = "No terminal tab is open. Open a terminal in the active project.";

/// One-line status when opening a terminal without an active project.
pub const TERMINAL_NO_ACTIVE_PROJECT: &str =
    "No active project — select a project before opening a terminal.";

/// Shown inside a terminal tab when its shell pane could not be started.
pub const TERMINAL_PANE_UNAVAILABLE: &str = "Terminal pane is not available.";

/// Prefix for an error shown when sending input to the terminal fails.
pub const TERMINAL_INPUT_FAILED: &str = "Terminal input failed";
