//! Background update-check state and defaults for the GUI.
//!
//! The actual release lookup lives in `hive-update`; this module only models the state
//! shown by the UI and keeps the small helpers used by the app and views.

/// Default GitHub API base used when `HIVE_UPDATE_API_BASE` is not set.
pub const DEFAULT_UPDATE_API_BASE: &str = "https://api.github.com";

/// Environment variable that overrides the GitHub API base (also used by `hive-cli update`).
const UPDATE_API_BASE_ENV: &str = "HIVE_UPDATE_API_BASE";

/// Phase of a GUI-driven update installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallPhase {
    Downloading,
    Installing,
    Restarting,
}

/// State of the background update check and installation shown in the topbar, settings and
/// update dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// No check has been started yet.
    Idle,
    /// A background check is in flight.
    Checking,
    /// The installed version is the latest release; carries the latest release version.
    UpToDate { latest: String },
    /// A newer release is available; carries the latest release version.
    Available { latest: String },
    /// The last check failed; failures are not shown in the status bar.
    Failed,
    /// A GUI-driven installation is in flight.
    Installing { latest: String, phase: InstallPhase },
    /// The latest release was installed into the user prefix.
    Installed { latest: String },
    /// A GUI-driven installation failed; the message is shown in the dialog.
    InstallFailed { latest: String, message: String },
}

impl UpdateState {
    /// Latest version carried by an available-update state, if any.
    pub fn available_latest(&self) -> Option<&str> {
        match self {
            Self::Available { latest } => Some(latest.as_str()),
            _ => None,
        }
    }
}

/// Reads the configured update API base, falling back to [`DEFAULT_UPDATE_API_BASE`].
pub fn default_api_base() -> String {
    match std::env::var(UPDATE_API_BASE_ENV) {
        Ok(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                DEFAULT_UPDATE_API_BASE.to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        Err(_) => DEFAULT_UPDATE_API_BASE.to_owned(),
    }
}

/// Result of one background check; `request_id` discards stale responses.
pub(crate) struct UpdateCheckResult {
    pub request_id: u64,
    pub result: Result<hive_update::CheckResult, hive_update::UpdateError>,
}

/// Progress and completion events of one background installation.
pub(crate) enum UpdateInstallEvent {
    Progress {
        request_id: u64,
        phase: InstallPhase,
    },
    Finished {
        request_id: u64,
        latest: String,
        result: Result<String, String>,
    },
}
