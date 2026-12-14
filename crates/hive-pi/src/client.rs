//! Synchronous JSONL client for one `pi --mode rpc` process, see spec §5.
//!
//! Commands are written to stdin with a generated `id`; the response with the same `id` resolves
//! the request. Records that arrive in between (events, UI requests, stale responses) are queued
//! and handed out by [`PiClient::read_record`] / [`PiClient::next_event`].

use std::collections::VecDeque;
use std::io::{BufReader, Write};
use std::process::{ChildStdin, ChildStdout, ExitStatus};

use serde_json::Value;

use crate::command::Command;
use crate::event::Event;
use crate::protocol::{parse_record, Record};
use crate::spawn::{spawn, PiProcess, SpawnOptions};
use crate::transport::FrameReader;
use crate::ui::ExtensionUiResponse;
use crate::PiError;

/// Client of one pi process.
#[derive(Debug)]
pub struct PiClient {
    process: PiProcess,
    stdin: Option<ChildStdin>,
    reader: FrameReader<BufReader<ChildStdout>>,
    pending: VecDeque<Record>,
    next_id: u64,
}

impl PiClient {
    /// Spawns `pi --mode rpc` and wraps its pipes.
    pub fn spawn(options: &SpawnOptions) -> Result<Self, PiError> {
        let mut process = spawn(options)?;
        let stdin = process.take_stdin().ok_or(PiError::NotRunning)?;
        let stdout = process.take_stdout().ok_or(PiError::NotRunning)?;
        Ok(Self {
            process,
            stdin: Some(stdin),
            reader: FrameReader::new(BufReader::new(stdout)),
            pending: VecDeque::new(),
            next_id: 0,
        })
    }

    /// OS pid of the pi process.
    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Writes one command with the given correlation `id`.
    pub fn send(&mut self, command: &Command, id: &str) -> Result<(), PiError> {
        let mut value = serde_json::to_value(command)?;
        let object = value
            .as_object_mut()
            .ok_or_else(|| PiError::Protocol("command is not a JSON object".to_owned()))?;
        object.insert("id".to_owned(), Value::String(id.to_owned()));
        self.write_line(&serde_json::to_string(&value)?)
    }

    /// Sends a command, waits for its response by `id` and returns the `data` payload.
    ///
    /// Any records read while waiting are queued for [`PiClient::read_record`].
    pub fn request(&mut self, command: Command) -> Result<Value, PiError> {
        self.next_id += 1;
        let id = format!("hive-{}", self.next_id);
        self.send(&command, &id)?;
        let mut seen = Vec::new();
        loop {
            match self.read_wire_record()? {
                None => {
                    self.pending.extend(seen);
                    return Err(PiError::NotRunning);
                }
                Some(Record::Response(response)) if response.id.as_deref() == Some(id.as_str()) => {
                    self.pending.extend(seen);
                    return response.into_data();
                }
                Some(record) => seen.push(record),
            }
        }
    }

    /// Answers an extension UI dialog request (`extension_ui_response`, no command response).
    pub fn respond_ui(&mut self, response: &ExtensionUiResponse) -> Result<(), PiError> {
        self.write_line(&serde_json::to_string(response)?)
    }

    /// Next record: queued ones first, then the next JSONL record from pi stdout.
    pub fn read_record(&mut self) -> Result<Option<Record>, PiError> {
        if let Some(record) = self.pending.pop_front() {
            return Ok(Some(record));
        }
        self.read_wire_record()
    }

    /// Next session event, skipping command responses and extension UI requests.
    pub fn next_event(&mut self) -> Result<Option<Event>, PiError> {
        loop {
            match self.read_record()? {
                None => return Ok(None),
                Some(Record::Event(event)) => return Ok(Some(event)),
                Some(_) => {}
            }
        }
    }

    /// Closes pi stdin (orderly shutdown request) and waits for the process.
    pub fn shutdown(mut self) -> Result<ExitStatus, PiError> {
        self.stdin.take();
        self.process.wait()
    }

    /// Terminates the pi process.
    pub fn kill(&mut self) -> Result<(), PiError> {
        self.stdin.take();
        self.process.kill()
    }

    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, PiError> {
        self.process.try_wait()
    }

    fn write_line(&mut self, line: &str) -> Result<(), PiError> {
        let stdin = self.stdin.as_mut().ok_or(PiError::NotRunning)?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }

    fn read_wire_record(&mut self) -> Result<Option<Record>, PiError> {
        match self.reader.read_frame()? {
            None => Ok(None),
            Some(line) => Ok(Some(parse_record(&line)?)),
        }
    }
}
