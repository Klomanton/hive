//! Parser for pi's Program Status Protocol (OSC 7501) emitted on the console PTY.
//!
//! pi reports its internal state to a supporting terminal as
//! `ESC ] 7501 ; state=<state>[:app=pi][:msg=<base64 utf8>] ST` where `ST` is `ESC \` (BEL is
//! also accepted). The parser is incremental so a sequence split across arbitrary PTY read
//! chunks is still recognized, and ignores unrelated OSC sequences, support queries and
//! unknown/clear states.

/// State reported by pi through OSC 7501.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PiProgramStatus {
    Working,
    Blocked,
    Done,
    Error,
    Idle,
}

impl PiProgramStatus {
    /// Parses a `state=...` token; `clear` and unknown tokens return `None`.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "working" => Some(Self::Working),
            "blocked" => Some(Self::Blocked),
            "done" => Some(Self::Done),
            "error" => Some(Self::Error),
            "idle" => Some(Self::Idle),
            _ => None,
        }
    }
}

/// One decoded OSC 7501 status report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStatusReport {
    pub status: PiProgramStatus,
    pub message: Option<String>,
}

/// Maximum payload bytes buffered for one OSC 7501 sequence before it is dropped as oversize.
const MAX_SEQUENCE_BYTES: usize = 4096;
/// OSC command introducer body (after `ESC ]`).
const OSC_PREFIX: &[u8] = b"7501;";
const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ScanState {
    #[default]
    Ground,
    Escape,
    Prefix,
    Payload,
    PayloadEscape,
    Foreign,
    ForeignEscape,
    Oversize,
    OversizeEscape,
}

/// Incremental byte scanner for pi's OSC 7501 program status sequences.
#[derive(Debug, Default)]
pub struct ProgramStatusParser {
    state: ScanState,
    prefix_matched: usize,
    payload: Vec<u8>,
}

impl ProgramStatusParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds raw PTY output bytes and returns all complete status reports found in order.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<ProgramStatusReport> {
        let mut reports = Vec::new();
        for &byte in chunk {
            self.consume(byte, &mut reports);
        }
        reports
    }

    fn consume(&mut self, byte: u8, reports: &mut Vec<ProgramStatusReport>) {
        match self.state {
            ScanState::Ground => {
                if byte == ESC {
                    self.state = ScanState::Escape;
                }
            }
            ScanState::Escape => match byte {
                b']' => {
                    self.state = ScanState::Prefix;
                    self.prefix_matched = 0;
                }
                ESC => {}
                _ => self.state = ScanState::Ground,
            },
            ScanState::Prefix => {
                if byte == OSC_PREFIX[self.prefix_matched] {
                    self.prefix_matched += 1;
                    if self.prefix_matched == OSC_PREFIX.len() {
                        self.payload.clear();
                        self.state = ScanState::Payload;
                    }
                } else {
                    self.prefix_matched = 0;
                    self.state = ScanState::Foreign;
                    self.consume_foreign_byte(byte);
                }
            }
            ScanState::Payload => match byte {
                BEL => self.finish_payload(reports),
                ESC => self.state = ScanState::PayloadEscape,
                _ => self.append_payload(byte),
            },
            ScanState::PayloadEscape => match byte {
                // ESC followed by a backslash is the ST terminator.
                b'\\' => self.finish_payload(reports),
                // A stray ESC cannot be followed by BEL: abort the current sequence cleanly
                // instead of emitting a stale payload.
                BEL => self.reset(),
                // `ESC ]` starts a new OSC; drop the malformed sequence and parse the new one.
                b']' => {
                    self.payload.clear();
                    self.state = ScanState::Prefix;
                    self.prefix_matched = 0;
                }
                // A new ESC begins another escape sequence; abort the current one.
                ESC => {
                    self.reset();
                    self.state = ScanState::Escape;
                }
                // A stray ESC not followed by ST or BEL aborts the current sequence; the
                // following byte is ordinary ground-state garbage.
                _ => self.reset(),
            },
            ScanState::Foreign => self.consume_foreign_byte(byte),
            ScanState::ForeignEscape => match byte {
                b'\\' => self.state = ScanState::Ground,
                b']' => {
                    self.state = ScanState::Prefix;
                    self.prefix_matched = 0;
                }
                BEL => self.state = ScanState::Ground,
                ESC => {}
                _ => self.state = ScanState::Foreign,
            },
            ScanState::Oversize => match byte {
                BEL => self.reset(),
                ESC => self.state = ScanState::OversizeEscape,
                _ => {}
            },
            ScanState::OversizeEscape => match byte {
                b'\\' => self.reset(),
                b']' => {
                    self.payload.clear();
                    self.state = ScanState::Prefix;
                    self.prefix_matched = 0;
                }
                BEL => self.reset(),
                ESC => {}
                _ => self.state = ScanState::Oversize,
            },
        }
    }

    fn consume_foreign_byte(&mut self, byte: u8) {
        match byte {
            BEL => self.state = ScanState::Ground,
            ESC => self.state = ScanState::ForeignEscape,
            _ => self.state = ScanState::Foreign,
        }
    }

    fn append_payload(&mut self, byte: u8) {
        if self.payload.len() >= MAX_SEQUENCE_BYTES {
            self.payload.clear();
            self.state = ScanState::Oversize;
        } else {
            self.payload.push(byte);
        }
    }

    fn finish_payload(&mut self, reports: &mut Vec<ProgramStatusReport>) {
        let payload = std::mem::take(&mut self.payload);
        self.reset();
        if payload.first() == Some(&b'?') {
            return;
        }
        if let Some(report) = parse_report(&payload) {
            reports.push(report);
        }
    }

    fn reset(&mut self) {
        self.state = ScanState::Ground;
        self.prefix_matched = 0;
        self.payload.clear();
    }
}

fn parse_report(payload: &[u8]) -> Option<ProgramStatusReport> {
    let text = String::from_utf8_lossy(payload);
    let mut state_token: Option<&str> = None;
    let mut msg_token: Option<&str> = None;
    for part in text.split(':') {
        if let Some((key, value)) = part.split_once('=') {
            match key {
                "state" => state_token = Some(value),
                "msg" => msg_token = Some(value),
                _ => {}
            }
        }
    }
    let status = PiProgramStatus::parse(state_token?)?;
    let message = msg_token.and_then(decode_message);
    Some(ProgramStatusReport { status, message })
}

fn decode_message(token: &str) -> Option<String> {
    if token.is_empty() {
        return None;
    }
    let bytes = hive_ipc::decode_bytes(token).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(text: &str) -> String {
        hive_ipc::encode_bytes(text.as_bytes())
    }

    fn osc(payload: &str) -> Vec<u8> {
        let mut bytes = b"\x1b]7501;".to_vec();
        bytes.extend_from_slice(payload.as_bytes());
        bytes.extend_from_slice(b"\x1b\\");
        bytes
    }

    fn report(status: PiProgramStatus, message: Option<&str>) -> ProgramStatusReport {
        ProgramStatusReport {
            status,
            message: message.map(str::to_owned),
        }
    }

    #[test]
    fn parses_all_five_states() {
        for (token, expected) in [
            ("working", PiProgramStatus::Working),
            ("blocked", PiProgramStatus::Blocked),
            ("done", PiProgramStatus::Done),
            ("error", PiProgramStatus::Error),
            ("idle", PiProgramStatus::Idle),
        ] {
            assert_eq!(PiProgramStatus::parse(token), Some(expected));
        }
        assert_eq!(PiProgramStatus::parse("clear"), None);
        assert_eq!(PiProgramStatus::parse("unknown"), None);
        assert_eq!(PiProgramStatus::parse(""), None);
    }

    #[test]
    fn parses_each_state_with_st_terminator() {
        for (token, expected) in [
            ("working", PiProgramStatus::Working),
            ("blocked", PiProgramStatus::Blocked),
            ("done", PiProgramStatus::Done),
            ("error", PiProgramStatus::Error),
            ("idle", PiProgramStatus::Idle),
        ] {
            let payload = format!("state={token}:app=pi");
            let mut parser = ProgramStatusParser::new();
            assert_eq!(
                parser.feed(&osc(&payload)),
                vec![report(expected, None)],
                "token {token}"
            );
        }
    }

    #[test]
    fn parses_bel_terminator() {
        let mut bytes = b"\x1b]7501;state=blocked:app=pi".to_vec();
        bytes.push(BEL);
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Blocked, None)]
        );
    }

    #[test]
    fn split_at_every_boundary_including_inside_7501() {
        let bytes = osc("state=error:app=pi:msg=Ym9vbQ==");
        for split in 0..=bytes.len() {
            let mut parser = ProgramStatusParser::new();
            let mut reports = parser.feed(&bytes[..split]);
            reports.extend(parser.feed(&bytes[split..]));
            assert_eq!(
                reports,
                vec![report(PiProgramStatus::Error, Some("boom"))],
                "split at {split}"
            );
        }
    }

    #[test]
    fn split_inside_st_terminator() {
        let bytes = b"\x1b]7501;state=done\x1b\\";
        let split = bytes.len() - 1;
        let mut parser = ProgramStatusParser::new();
        assert!(parser.feed(&bytes[..split]).is_empty());
        assert_eq!(
            parser.feed(&bytes[split..]),
            vec![report(PiProgramStatus::Done, None)]
        );
        assert_eq!(parser.feed(b""), Vec::new());
    }

    #[test]
    fn multiple_sequences_in_one_chunk() {
        let mut bytes = osc("state=done:app=pi");
        bytes.extend_from_slice(&osc("state=working"));
        bytes.extend_from_slice(b"\x1b]7501;state=blocked:app=pi\x07");
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![
                report(PiProgramStatus::Done, None),
                report(PiProgramStatus::Working, None),
                report(PiProgramStatus::Blocked, None),
            ]
        );
    }

    #[test]
    fn foreign_osc_does_not_swallow_following_status() {
        let mut bytes = b"\x1b]0;window title\x07".to_vec();
        bytes.extend_from_slice(&osc("state=idle"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Idle, None)]
        );

        let mut bytes = b"\x1b]2;st title\x1b\\".to_vec();
        bytes.extend_from_slice(&osc("state=done"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Done, None)]
        );
    }

    #[test]
    fn ignores_support_query_clear_and_unknown_states() {
        let mut bytes = b"\x1b]7501;? \x1b\\".to_vec();
        bytes.extend_from_slice(&b"\x1b]7501;?\x07"[..]);
        bytes.extend_from_slice(&osc("state=clear:app=pi"));
        bytes.extend_from_slice(&osc("state=bogus:app=pi"));
        bytes.extend_from_slice(&osc("app=pi"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(parser.feed(&bytes), Vec::new());
    }

    #[test]
    fn decodes_and_trims_message() {
        let payload = format!("state=error:app=pi:msg={}", encode("  boom  "));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&osc(&payload)),
            vec![report(PiProgramStatus::Error, Some("boom"))]
        );
    }

    #[test]
    fn invalid_or_empty_message_is_none() {
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&osc("state=error:msg=")),
            vec![report(PiProgramStatus::Error, None)]
        );
        assert_eq!(
            parser.feed(&osc("state=error:msg=***notbase64***")),
            vec![report(PiProgramStatus::Error, None)]
        );
        assert_eq!(
            parser.feed(&osc(&format!("state=error:msg={}", encode("   ")))),
            vec![report(PiProgramStatus::Error, None)]
        );
    }

    #[test]
    fn invalid_utf8_message_is_decoded_lossily() {
        let decoded = hive_ipc::encode_bytes(&[0xff, b'a']);
        let payload = format!("state=error:msg={decoded}");
        let mut parser = ProgramStatusParser::new();
        let reports = parser.feed(&osc(&payload));
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].status, PiProgramStatus::Error);
        assert_eq!(reports[0].message.as_deref(), Some("\u{fffd}a"));
    }

    #[test]
    fn oversize_sequence_is_dropped_and_parser_recovers() {
        let mut bytes = b"\x1b]7501;state=working:".to_vec();
        bytes.extend(std::iter::repeat_n(b'a', MAX_SEQUENCE_BYTES + 100));
        bytes.extend_from_slice(b"\x1b\\");
        bytes.extend_from_slice(&osc("state=idle"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Idle, None)]
        );

        // Also recover when the oversized sequence is split across chunks.
        let mut parser = ProgramStatusParser::new();
        let chunk_size = 777;
        let mut reports = Vec::new();
        for chunk in bytes.chunks(chunk_size) {
            reports.extend(parser.feed(chunk));
        }
        assert_eq!(reports, vec![report(PiProgramStatus::Idle, None)]);
    }

    #[test]
    fn stray_esc_inside_payload_recovers_and_does_not_swallow_following_sequence() {
        let mut bytes = b"\x1b]7501;state=working\x1bX".to_vec();
        bytes.extend_from_slice(&osc("state=done"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Done, None)]
        );

        // The same malformed input split at every possible chunk boundary.
        for split in 0..=bytes.len() {
            let mut parser = ProgramStatusParser::new();
            let mut reports = parser.feed(&bytes[..split]);
            reports.extend(parser.feed(&bytes[split..]));
            assert_eq!(
                reports,
                vec![report(PiProgramStatus::Done, None)],
                "split at {split}"
            );
        }
    }

    #[test]
    fn stray_esc_before_new_osc_does_not_swallow_following_sequence() {
        let mut bytes = b"\x1b]7501;state=working\x1b".to_vec();
        bytes.extend_from_slice(&osc("state=done"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Done, None)]
        );
    }

    #[test]
    fn stray_esc_and_bel_aborts_sequence_without_stale_report() {
        // A completed report before the malformed sequence is kept; the aborted sequence itself
        // must emit nothing, and parsing continues with the next valid sequence.
        let mut bytes = osc("state=blocked");
        bytes.extend_from_slice(b"\x1b]7501;state=working\x1b\x07");
        bytes.extend_from_slice(&osc("state=idle"));
        let mut parser = ProgramStatusParser::new();
        assert_eq!(
            parser.feed(&bytes),
            vec![
                report(PiProgramStatus::Blocked, None),
                report(PiProgramStatus::Idle, None),
            ]
        );

        // Feeding one byte at a time yields the same result.
        let mut parser = ProgramStatusParser::new();
        let mut reports = Vec::new();
        for byte in bytes {
            reports.extend(parser.feed(&[byte]));
        }
        assert_eq!(
            reports,
            vec![
                report(PiProgramStatus::Blocked, None),
                report(PiProgramStatus::Idle, None),
            ]
        );
    }

    #[test]
    fn handles_garbage_and_arbitrary_bytes_without_panicking() {
        let mut parser = ProgramStatusParser::new();
        let mut garbage = Vec::new();
        for byte in 0u8..=255 {
            garbage.push(byte);
        }
        let mut bytes = garbage.clone();
        bytes.extend_from_slice(&osc("state=blocked:msg=Ym9vbQ=="));
        bytes.extend_from_slice(&garbage);
        assert_eq!(
            parser.feed(&bytes),
            vec![report(PiProgramStatus::Blocked, Some("boom"))]
        );
        // Feeding one byte at a time yields the same result.
        let mut parser = ProgramStatusParser::new();
        let mut reports = Vec::new();
        for byte in bytes {
            reports.extend(parser.feed(&[byte]));
        }
        assert_eq!(
            reports,
            vec![report(PiProgramStatus::Blocked, Some("boom"))]
        );
    }
}
