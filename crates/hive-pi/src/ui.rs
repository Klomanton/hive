//! Extension UI sub-protocol, see spec §5.4 and pi `rpc-extension-ui.md`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const UI_REQUEST_TYPE: &str = "extension_ui_request";
const UI_RESPONSE_TYPE: &str = "extension_ui_response";

const DIALOG_METHODS: [&str; 4] = ["select", "confirm", "input", "editor"];
const FIRE_AND_FORGET_METHODS: [&str; 4] = ["notify", "setStatus", "setTitle", "set_editor_text"];

/// A request from a pi extension: `{"type":"extension_ui_request","id":...,"method":...}`.
///
/// Unknown methods are preserved in `payload` so the parser stays forward compatible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionUiRequest {
    #[serde(rename = "type", default = "request_type")]
    pub record_type: String,
    pub id: String,
    pub method: String,
    #[serde(flatten)]
    pub payload: Map<String, Value>,
}

impl ExtensionUiRequest {
    pub fn new(id: impl Into<String>, method: impl Into<String>) -> Self {
        Self {
            record_type: request_type(),
            id: id.into(),
            method: method.into(),
            payload: Map::new(),
        }
    }

    /// Dialog methods block the extension until the client answers; the session is then
    /// `waiting_user`.
    pub fn is_blocking(&self) -> bool {
        DIALOG_METHODS.contains(&self.method.as_str())
    }

    /// Fire-and-forget methods (`notify`, `setStatus`, ...) never expect a response.
    pub fn is_fire_and_forget(&self) -> bool {
        FIRE_AND_FORGET_METHODS.contains(&self.method.as_str())
    }

    /// Dialog timeout in milliseconds, if the extension set one.
    pub fn timeout_ms(&self) -> Option<u64> {
        self.payload.get("timeout").and_then(Value::as_u64)
    }

    pub fn title(&self) -> Option<&str> {
        self.payload.get("title").and_then(Value::as_str)
    }

    pub fn message(&self) -> Option<&str> {
        self.payload.get("message").and_then(Value::as_str)
    }

    pub fn options(&self) -> Vec<&str> {
        self.payload
            .get("options")
            .and_then(Value::as_array)
            .map(|options| options.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

/// An answer to a dialog request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionUiResponse {
    #[serde(rename = "type", default = "response_type")]
    pub record_type: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

impl ExtensionUiResponse {
    pub fn value(id: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            record_type: response_type(),
            id: id.into(),
            value: Some(value.into()),
            confirmed: None,
            cancelled: None,
        }
    }

    pub fn confirmed(id: impl Into<String>, confirmed: bool) -> Self {
        Self {
            record_type: response_type(),
            id: id.into(),
            value: None,
            confirmed: Some(confirmed),
            cancelled: None,
        }
    }

    pub fn cancelled(id: impl Into<String>) -> Self {
        Self {
            record_type: response_type(),
            id: id.into(),
            value: None,
            confirmed: None,
            cancelled: Some(true),
        }
    }
}

fn request_type() -> String {
    UI_REQUEST_TYPE.to_owned()
}

fn response_type() -> String {
    UI_RESPONSE_TYPE.to_owned()
}
