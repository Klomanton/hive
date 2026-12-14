//! JSONL transport for pi stdin/stdout, see spec §5 and pi `rpc.md`.
//!
//! Framing is strict: records are split only on `\n`; a carriage return before it is tolerated.
//! Unicode line separators inside JSON strings are not record boundaries.

use std::io::BufRead;

use crate::PiError;

/// Reads newline-delimited records from a byte stream, buffering partial lines.
#[derive(Debug)]
pub struct FrameReader<R> {
    inner: R,
    buffer: Vec<u8>,
    eof: bool,
}

impl<R: BufRead> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            eof: false,
        }
    }

    /// Returns the next record without the trailing `\n` / `\r\n`, or `None` at end of stream.
    ///
    /// A record split across several `read` calls is buffered until its `\n` arrives; a trailing
    /// incomplete record is returned at EOF only if it is valid JSON.
    pub fn read_frame(&mut self) -> Result<Option<String>, PiError> {
        loop {
            if let Some(pos) = self.buffer.iter().position(|&byte| byte == b'\n') {
                let mut line: Vec<u8> = self.buffer.drain(..=pos).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(decode_utf8(line)?));
            }
            if self.eof {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                let mut line = std::mem::take(&mut self.buffer);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                let text = decode_utf8(line)?;
                if text.trim().is_empty() {
                    return Ok(None);
                }
                // A dangling partial record is only a record if it is complete JSON.
                if serde_json::from_str::<serde_json::Value>(&text).is_err() {
                    return Err(PiError::Protocol(
                        "incomplete trailing record at EOF".to_owned(),
                    ));
                }
                return Ok(Some(text));
            }

            let mut chunk = [0_u8; 4096];
            let read = self.inner.read(&mut chunk)?;
            if read == 0 {
                self.eof = true;
            } else {
                self.buffer.extend_from_slice(&chunk[..read]);
            }
        }
    }

    /// Bytes buffered but not yet emitted (partial line), for diagnostics.
    pub fn buffered(&self) -> &[u8] {
        &self.buffer
    }
}

fn decode_utf8(bytes: Vec<u8>) -> Result<String, PiError> {
    String::from_utf8(bytes)
        .map_err(|err| PiError::Protocol(format!("record is not valid UTF-8: {err}")))
}
