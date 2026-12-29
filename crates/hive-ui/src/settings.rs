//! Settings window view model: interface language, theme preset, default model, default preset and
//! the concurrent session limit.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::{Config, Language, Paths, ThemePreset};
use serde_json::Value;

use crate::i18n;

const MODELS_FILE: &str = "models-store.json";
const PRESETS_FILE: &str = "presets.json";
const DEFAULT_AGENT_DIR: &str = "~/.pi/agent";

/// Sorts options case-insensitively by full string with the original string as a deterministic
/// tiebreak, then removes exact duplicates.
fn sort_dedup(options: &mut Vec<String>) {
    options.sort_by_cached_key(|option| (option.to_lowercase(), option.clone()));
    options.dedup();
}

/// Parses model options from the contents of pi's `models-store.json`.
///
/// The file is expected to map provider names to objects with a `models` array of entries
/// carrying a string `id` and an optional `provider` override. Malformed JSON or unexpected shapes
/// yield an empty list; entries with non-string or empty ids/providers are skipped. Options are
/// formatted as `"{provider}/{id}"` and sorted case-insensitively by the full string.
pub fn parse_model_options(text: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(providers) = root.as_object() else {
        return Vec::new();
    };
    let mut options = Vec::new();
    for (provider_key, entry) in providers {
        let Some(models) = entry.get("models").and_then(Value::as_array) else {
            continue;
        };
        for model in models {
            let Some(id) = model
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            let provider = model
                .get("provider")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|provider| !provider.is_empty())
                .unwrap_or_else(|| provider_key.trim());
            if provider.is_empty() {
                continue;
            }
            options.push(format!("{provider}/{id}"));
        }
    }
    sort_dedup(&mut options);
    options
}

/// Parses preset names from the contents of pi's `presets.json`.
///
/// Preset names are the top-level object keys; values are ignored. Malformed JSON or a non-object
/// root yields an empty list. Names are sorted case-insensitively with a deterministic tiebreak.
pub fn parse_preset_options(text: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(presets) = root.as_object() else {
        return Vec::new();
    };
    let mut options: Vec<String> = presets
        .keys()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    sort_dedup(&mut options);
    options
}

/// Loads and parses model options from `<agent_dir>/models-store.json`.
///
/// A missing, unreadable or malformed file yields an empty list.
pub fn load_model_options(agent_dir: &Path) -> Vec<String> {
    fs::read_to_string(agent_dir.join(MODELS_FILE))
        .map(|text| parse_model_options(&text))
        .unwrap_or_default()
}

/// Loads and parses preset names from `<agent_dir>/presets.json`.
///
/// A missing, unreadable or malformed file yields an empty list.
pub fn load_preset_options(agent_dir: &Path) -> Vec<String> {
    fs::read_to_string(agent_dir.join(PRESETS_FILE))
        .map(|text| parse_preset_options(&text))
        .unwrap_or_default()
}

/// Expands the configured pi agent dir, falling back to `~/.pi/agent` when it is empty.
fn agent_dir(config: &Config) -> PathBuf {
    let configured = config.pi.agent_dir.trim();
    if configured.is_empty() {
        Paths::expand_tilde(DEFAULT_AGENT_DIR)
    } else {
        Paths::expand_tilde(configured)
    }
}

/// Adds the current configured value to `options` (keeping the list sorted) so the picker can
/// always display it even when it is absent from pi's catalog.
fn include_current(mut options: Vec<String>, current: &str) -> Vec<String> {
    let current = current.trim();
    if current.is_empty() || options.iter().any(|option| option == current) {
        return options;
    }
    options.push(current.to_owned());
    sort_dedup(&mut options);
    options
}

/// Editable draft of the `[general]` settings exposed by the Settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraft {
    language: Language,
    theme_preset: ThemePreset,
    default_model: String,
    default_preset: String,
    max_concurrent_sessions: String,
    model_options: Vec<String>,
    preset_options: Vec<String>,
    error: Option<String>,
}

impl SettingsDraft {
    /// Builds a draft prefilled from the current configuration and pi's model/preset catalogs.
    ///
    /// The current default model and preset are always included in the option lists, sorted into
    /// place when absent from the catalog. Preset options start with the empty string ("no
    /// preset").
    pub fn from_config(config: &Config) -> Self {
        let agent_dir = agent_dir(config);
        let model_options = include_current(
            load_model_options(&agent_dir),
            &config.general.default_model,
        );
        let mut preset_options = include_current(
            load_preset_options(&agent_dir),
            &config.general.default_preset,
        );
        preset_options.insert(0, String::new());
        Self {
            language: config.general.language,
            theme_preset: config.general.theme_preset,
            default_model: config.general.default_model.clone(),
            default_preset: config.general.default_preset.clone(),
            max_concurrent_sessions: config.general.max_concurrent_sessions.to_string(),
            model_options,
            preset_options,
            error: None,
        }
    }

    /// Interface language currently selected in the draft.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Theme preset currently selected in the draft.
    pub fn theme_preset(&self) -> ThemePreset {
        self.theme_preset
    }

    /// Default model currently selected in the draft.
    pub fn default_model(&self) -> &str {
        &self.default_model
    }

    /// Default preset currently selected in the draft.
    pub fn default_preset(&self) -> &str {
        &self.default_preset
    }

    /// Concurrent session limit currently entered in the draft.
    pub fn max_concurrent_sessions(&self) -> &str {
        &self.max_concurrent_sessions
    }

    /// Model options offered by the dropdown.
    pub fn model_options(&self) -> &[String] {
        &self.model_options
    }

    /// Preset options offered by the dropdown, with `""` (no preset) first.
    pub fn preset_options(&self) -> &[String] {
        &self.preset_options
    }

    /// Most recent validation or save error, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Selects the interface language and clears any stale error.
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
        self.error = None;
    }

    /// Selects the theme preset and clears any stale error.
    pub fn set_theme_preset(&mut self, theme_preset: ThemePreset) {
        self.theme_preset = theme_preset;
        self.error = None;
    }

    /// Replaces the default model and clears any stale error.
    pub fn set_default_model(&mut self, value: String) {
        self.default_model = value;
        self.error = None;
    }

    /// Replaces the default preset and clears any stale error.
    pub fn set_default_preset(&mut self, value: String) {
        self.default_preset = value;
        self.error = None;
    }

    /// Replaces the concurrent session limit text and clears any stale error.
    pub fn set_max_concurrent_sessions(&mut self, value: String) {
        self.max_concurrent_sessions = value;
        self.error = None;
    }

    /// Records an error shown inside the dialog (e.g. a failed config write).
    pub fn set_error(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
    }

    /// Trims the model and preset; rejects an empty model with a localized error, then rejects a
    /// concurrent session limit that is not a whole number of at least 1.
    pub fn validate(&mut self) -> bool {
        self.default_model = self.default_model.trim().to_owned();
        if self.default_model.is_empty() {
            self.error = Some(i18n::settings_model_required().to_owned());
            return false;
        }
        self.default_preset = self.default_preset.trim().to_owned();
        self.max_concurrent_sessions = self.max_concurrent_sessions.trim().to_owned();
        if !matches!(
            self.max_concurrent_sessions.parse::<u32>(),
            Ok(value) if value >= 1
        ) {
            self.error = Some(i18n::settings_concurrency_invalid().to_owned());
            return false;
        }
        self.error = None;
        true
    }

    /// Writes the trimmed settings into `config.general`.
    pub fn apply(&self, config: &mut Config) {
        config.general.language = self.language;
        config.general.theme_preset = self.theme_preset;
        config.general.default_model = self.default_model.trim().to_owned();
        config.general.default_preset = self.default_preset.trim().to_owned();
        if let Ok(value) = self.max_concurrent_sessions.trim().parse::<u32>() {
            if value >= 1 {
                config.general.max_concurrent_sessions = value;
            }
        }
    }
}
