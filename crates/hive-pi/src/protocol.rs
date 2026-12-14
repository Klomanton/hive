//! Parsing of pi stdout records and command responses.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::event::Event;
use crate::ui::ExtensionUiRequest;
use crate::PiError;

/// A command response: `{"id":...,"type":"response","command":...,"success":...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", default = "response_type")]
    pub record_type: String,
    pub command: String,
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PiResponse {
    pub fn ok(id: Option<String>, command: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            id,
            record_type: response_type(),
            command: command.into(),
            success: true,
            data,
            error: None,
        }
    }

    pub fn failed(
        id: Option<String>,
        command: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        Self {
            id,
            record_type: response_type(),
            command: command.into(),
            success: false,
            data: None,
            error: Some(error.into()),
        }
    }

    /// Data of a successful response, or a typed error otherwise.
    pub fn into_data(self) -> Result<Value, PiError> {
        if self.success {
            Ok(self.data.unwrap_or(Value::Null))
        } else {
            Err(PiError::CommandFailed(
                self.error
                    .unwrap_or_else(|| format!("`{}` failed", self.command)),
            ))
        }
    }
}

/// One decoded stdout record.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Response(PiResponse),
    Event(Event),
    UiRequest(ExtensionUiRequest),
}

/// Decodes a stdout line into a response, an extension UI request or a session event.
pub fn parse_record(line: &str) -> Result<Record, PiError> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let value: Value = serde_json::from_str(line)?;
    let record_type = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| PiError::Protocol("record without a `type` field".to_owned()))?;
    match record_type {
        "response" => Ok(Record::Response(serde_json::from_value(value)?)),
        "extension_ui_request" => Ok(Record::UiRequest(serde_json::from_value(value)?)),
        _ => Ok(Record::Event(serde_json::from_value(value)?)),
    }
}

fn response_type() -> String {
    "response".to_owned()
}
