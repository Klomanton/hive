//! hive configuration, see spec §8.3.
//!
//! Secrets are never stored in the config: any key that names a token, password, secret or key and
//! carries a value is rejected before the config is deserialized.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Config {
    #[serde(default)]
    pub general: General,
    #[serde(default)]
    pub pi: Pi,
    #[serde(default)]
    pub notifications: Notifications,
    #[serde(default)]
    pub bar: Bar,
    #[serde(default)]
    pub trackers: Trackers,
    #[serde(default)]
    pub modules: Modules,
    #[serde(default)]
    pub pipelines: Pipelines,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct General {
    pub project_roots: Vec<String>,
    pub max_concurrent_sessions: u32,
    pub default_model: String,
    pub default_thinking: String,
    pub ui_policy: UiPolicy,
}

impl Default for General {
    fn default() -> Self {
        Self {
            project_roots: vec!["~/work".to_owned()],
            max_concurrent_sessions: 3,
            default_model: "qwen-token-plan-individual/deepseek-v4.1-flash-1017".to_owned(),
            default_thinking: "high".to_owned(),
            ui_policy: UiPolicy::Ask,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiPolicy {
    #[default]
    Ask,
    AutoTrustSafe,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Pi {
    pub binary: String,
    pub agent_dir: String,
    pub extra_args: Vec<String>,
}

impl Default for Pi {
    fn default() -> Self {
        Self {
            binary: "pi".to_owned(),
            agent_dir: "~/.pi/agent".to_owned(),
            extra_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Notifications {
    pub enabled: bool,
    pub only_when_unfocused: bool,
    pub on: Vec<String>,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            only_when_unfocused: true,
            on: vec![
                "waiting_user".to_owned(),
                "done".to_owned(),
                "error".to_owned(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Bar {
    pub status_file: String,
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            status_file: "~/.local/state/hive/status.json".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Trackers {
    pub nexus: NexusTracker,
    pub trello: TrelloTracker,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct NexusTracker {
    pub cli: String,
    pub enabled: bool,
    pub week_filters: Vec<String>,
}

impl Default for NexusTracker {
    fn default() -> Self {
        Self {
            cli: "nexus".to_owned(),
            enabled: true,
            week_filters: vec![
                "week".to_owned(),
                "overdue".to_owned(),
                "favorites".to_owned(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TrelloTracker {
    pub cli: String,
    pub enabled: bool,
    pub links_file: String,
}

impl Default for TrelloTracker {
    fn default() -> Self {
        Self {
            cli: "trello".to_owned(),
            enabled: false,
            links_file: "~/.config/trello-sync/links.json".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Modules {
    pub enabled: Vec<String>,
    pub demo: DemoModuleConfig,
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            enabled: vec!["demo".to_owned()],
            demo: DemoModuleConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DemoModuleConfig {
    pub items_per_refresh: u32,
}

impl Default for DemoModuleConfig {
    fn default() -> Self {
        Self {
            items_per_refresh: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Pipelines {
    pub default_mode: PipelineMode,
    pub max_fix_rounds: u32,
    pub max_parallel_coders: u32,
}

impl Default for Pipelines {
    fn default() -> Self {
        Self {
            default_mode: PipelineMode::Inside,
            max_fix_rounds: 2,
            max_parallel_coders: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PipelineMode {
    #[default]
    Inside,
    Hive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TomlError {
    message: String,
    line: Option<usize>,
    column: Option<usize>,
}

impl TomlError {
    fn from_de(error: &toml::de::Error, source: &str) -> Self {
        let (line, column) = error
            .span()
            .map(|span| line_column(source, span.start))
            .map_or((None, None), |(line, column)| (Some(line), Some(column)));
        Self {
            message: sanitize_toml_message(error.message()),
            line,
            column,
        }
    }
}

impl std::fmt::Display for TomlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(column)) => {
                write!(f, "line {line}, column {column}: {}", self.message)
            }
            _ => f.write_str(&self.message),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid config TOML: {0}")]
    Toml(TomlError),
    #[error("secret key `{key}` must not carry a value; hive does not store secrets")]
    SecretKey { key: String },
}

fn toml_error(error: toml::de::Error, source: &str) -> ConfigError {
    ConfigError::Toml(TomlError::from_de(&error, source))
}

/// Returns 1-based line and column for a byte offset in the TOML source.
fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |index| index + 1);
    let column = source[line_start..offset].chars().count() + 1;
    (line, column)
}

/// Keeps error messages readable without echoing any quoted TOML value or key from the input.
fn sanitize_toml_message(message: &str) -> String {
    const REDACTED: &str = "<redacted>";
    let mut sanitized = String::with_capacity(message.len());
    let mut chars = message.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' && ch != '`' {
            sanitized.push(ch);
            continue;
        }
        let mut quoted = String::new();
        let mut closed = false;
        while let Some(next) = chars.next() {
            if ch == '"' && next == '\\' {
                quoted.push(next);
                if let Some(escaped) = chars.next() {
                    quoted.push(escaped);
                }
                continue;
            }
            if next == ch {
                closed = true;
                break;
            }
            quoted.push(next);
        }
        if closed {
            sanitized.push(ch);
            sanitized.push_str(REDACTED);
            sanitized.push(ch);
        } else {
            sanitized.push(ch);
        }
    }
    sanitized
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse(&text)
    }

    /// Parses and validates config text: unknown keys are ignored, secret keys are rejected.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let value: toml::Value = toml::from_str(text).map_err(|error| toml_error(error, text))?;
        reject_secrets(&value)?;
        let config: Config = toml::from_str(text).map_err(|error| toml_error(error, text))?;
        Ok(config)
    }
}

const SECRET_KEY_PARTS: [&str; 4] = ["token", "password", "secret", "key"];

fn reject_secrets(value: &toml::Value) -> Result<(), ConfigError> {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                if is_secret_key(key) && carries_value(value) {
                    return Err(ConfigError::SecretKey { key: key.clone() });
                }
                reject_secrets(value)?;
            }
        }
        toml::Value::Array(items) => {
            for item in items {
                reject_secrets(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| SECRET_KEY_PARTS.contains(&part))
}

fn carries_value(value: &toml::Value) -> bool {
    match value {
        toml::Value::String(text) => !text.is_empty(),
        toml::Value::Array(items) => !items.is_empty(),
        toml::Value::Table(table) => !table.is_empty(),
        _ => true,
    }
}
