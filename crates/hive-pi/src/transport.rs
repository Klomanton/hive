//! JSONL transport for pi stdin/stdout, see spec §5 and pi `rpc.md`.
//!
//! Framing is strict: records are split only on `\n`; a carriage return before it is tolerated.
//! Unicode line separators inside JSON strings are not record boundaries. T3 implements the
//! reader and writer.

use std::io::BufRead;

use crate::PiError;

/// Reads newline-delimited records from a byte stream, buffering partial lines.
#[derive(Debug)]
pub struct FrameReader<R> {
    #[allow(dead_code, reason = "read by the T3 implementation")]
    inner: R,
    buffer: Vec<u8>,
}

impl<R: BufRead> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
        }
    }

    /// Returns the next record without the trailing `\n` / `\r\n`, or `None` at end of stream.
    ///
    /// Expected behaviour: a record split across several `read` calls is buffered until its `\n`
    /// arrives; a trailing incomplete record is returned at EOF only if it is valid JSON.
    pub fn read_frame(&mut self) -> Result<Option<String>, PiError> {
        todo!("T3: buffered JSONL framing with \\n-only splits and CRLF tolerance")
    }

    /// Bytes buffered but not yet emitted (partial line), for diagnostics.
    pub fn buffered(&self) -> &[u8] {
        &self.buffer
    }
}
