//! Wire records and JSONL framing, see spec §6.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ErrorCode, IpcError};
use crate::methods::METHOD_HELLO;

/// Protocol version implemented by this build.
pub const PROTOCOL_VERSION: u32 = 1;

/// Major part of the protocol; minor revisions of `1.x` stay compatible with each other.
pub const PROTOCOL_MAJOR: u32 = 1;

/// A client request: `{"id":"<uuid>","method":"<name>","params":{...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

impl Request {
    pub fn new(id: impl Into<String>, method: impl Into<String>, params: Value) -> Self {
        Self {
            id: id.into(),
            method: method.into(),
            params,
        }
    }

    pub fn hello(id: impl Into<String>, params: HelloParams) -> Self {
        Self::new(
            id,
            METHOD_HELLO,
            serde_json::to_value(params).unwrap_or(Value::Null),
        )
    }
}

/// A daemon response: `{"id":...,"result":{...}}` or `{"id":...,"error":{...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<IpcError>,
}

impl Response {
    pub fn ok(id: impl Into<String>, result: Value) -> Self {
        Self {
            id: id.into(),
            result: Some(result),
            error: None,
        }
    }

    pub fn ok_empty(id: impl Into<String>) -> Self {
        Self::ok(id, Value::Object(serde_json::Map::new()))
    }

    pub fn error(id: impl Into<String>, error: IpcError) -> Self {
        Self {
            id: id.into(),
            result: None,
            error: Some(error),
        }
    }

    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}

/// Parameters of the first request on a connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloParams {
    pub client: String,
    pub version: String,
    pub protocol: u32,
}

/// Answer to `hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloResult {
    pub protocol: u32,
    pub daemon_version: String,
}

impl HelloResult {
    pub fn current() -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            daemon_version: crate::DAEMON_VERSION.to_owned(),
        }
    }
}

/// Serializes one record and terminates it with `\n`.
pub fn encode_line<T: Serialize + ?Sized>(value: &T) -> Result<String, IpcError> {
    let mut line = serde_json::to_string(value).map_err(|err| {
        IpcError::new(ErrorCode::Internal, format!("cannot encode record: {err}"))
    })?;
    line.push('\n');
    Ok(line)
}

/// Parses one JSONL record. A trailing `\n` and an optional preceding `\r` are tolerated;
/// only `\n` is treated as a record separator.
pub fn decode_line<T: DeserializeOwned>(line: &str) -> Result<T, IpcError> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    serde_json::from_str(line)
        .map_err(|err| IpcError::invalid_request(format!("cannot decode record: {err}")))
}

/// Refuses a peer that speaks another protocol major version.
pub fn check_protocol(remote: u32) -> Result<(), IpcError> {
    if remote_major(remote) == PROTOCOL_MAJOR {
        Ok(())
    } else {
        Err(IpcError::version_mismatch(format!(
            "protocol {remote} is not compatible with local protocol {PROTOCOL_VERSION}"
        )))
    }
}

fn remote_major(version: u32) -> u32 {
    if version >= 100 {
        version / 100
    } else {
        version
    }
}
