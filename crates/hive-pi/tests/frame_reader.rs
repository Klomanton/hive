use std::io::{BufReader, Read};

use hive_pi::FrameReader;

/// Reader that hands out the stream one byte at a time, forcing the framer to buffer partial
/// lines.
struct OneByteReader {
    data: Vec<u8>,
    pos: usize,
}

impl OneByteReader {
    fn new(data: &[u8]) -> Self {
        Self {
            data: data.to_vec(),
            pos: 0,
        }
    }
}

impl Read for OneByteReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.data.len() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.data[self.pos];
        self.pos += 1;
        Ok(1)
    }
}

/// Spec §5 / pi `rpc.md`: records are split only on `\n`, CRLF is tolerated, partial reads are
/// buffered and Unicode line separators inside JSON strings are not boundaries (T3). Red skeleton.
#[test]
#[ignore = "blocked by T3"]
fn reads_partial_lines_and_tolerates_crlf() {
    let line_separator = '\u{2028}';
    let data = format!(
        "{{\"type\":\"agent_start\"}}\r\n\
         {{\"type\":\"message_start\",\"message\":{{\"content\":\"a{line_separator}b\"}}}}\n\
         {{\"type\":\"agent_settled\",\"aborted\":false}}"
    );
    let reader = BufReader::with_capacity(1, OneByteReader::new(data.as_bytes()));
    let mut frames = FrameReader::new(reader);

    let first = frames.read_frame().expect("first frame").expect("a frame");
    assert_eq!(first, "{\"type\":\"agent_start\"}");

    let second = frames.read_frame().expect("second frame").expect("a frame");
    assert_eq!(
        second,
        format!(
            "{{\"type\":\"message_start\",\"message\":{{\"content\":\"a{line_separator}b\"}}}}"
        )
    );

    // The final record has no trailing newline and is emitted at EOF.
    let third = frames.read_frame().expect("third frame").expect("a frame");
    assert_eq!(third, "{\"type\":\"agent_settled\",\"aborted\":false}");
    assert_eq!(frames.read_frame().expect("eof"), None);
}
