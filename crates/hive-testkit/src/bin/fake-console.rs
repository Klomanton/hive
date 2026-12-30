//! fake-console: a deterministic stand-in for interactive `pi` running inside a PTY.
//!
//! Prints an ANSI banner, optionally records argv/cwd/TERM/COLORTERM/PI_PROGRAM_STATUS to
//! `FAKE_CONSOLE_ARGV_FILE`, and serves a tiny line protocol: `echo:<line>`, `exit`, `fail`,
//! `size`, `status:<state>[:<text>]`, `alt:on`, `alt:off`, `mouse:on`, `mouse:off`, `raw:on`,
//! `raw:off`, `spam:<n>`, anything else echoed back.
//! `status:<state>` emits an OSC 7501 program status sequence (`ESC ] 7501;... ST`, no newline
//! and no echo) and `status:<state>:<text>` adds a base64 `msg=` field.
//! `alt:on` writes `ESC [ ?1049h` (switch to the alternate screen, clearing it) and `alt:off`
//! writes `ESC [ ?1049l` (return to the primary screen).
//! `mouse:on` writes `ESC [ ?1000h ESC [ ?1002h ESC [ ?1004h ESC [ ?1006h` (xterm mouse
//! reporting, SGR encoding; `?1002h` is button-motion tracking, `?1003h` would be any-event
//! tracking); `mouse:off` writes the matching `l` resets in reverse order.
//! `raw:on` switches stdin to non-canonical byte mode and echoes every read chunk immediately as
//! one `raw:<lowercase hex>\r\n` line without parsing it as a line protocol command, so mouse
//! reports without a trailing newline still come back; `raw:off` restores the terminal mode and
//! the normal line protocol.
//! `spam:<n>` writes `n` lines `spam-<index:04> <64 filler chars>\r\n` in large (256 KiB)
//! chunks, putting more than 512 KiB on the wire so the daemon output ring is evicted.
//! `--exit-code <n>` / `FAKE_CONSOLE_EXIT_CODE` exit immediately; `FAKE_CONSOLE_HOLD_MS` keeps
//! the process alive (and still processing lines) until the hold elapses or it is killed.
//!
//! Print mode: when any argument before the first `--` is `--print` or `-p`, it acts as a
//! one-shot stand-in for `pi --print` (for example daemon title generation). It prints
//! `FAKE_CONSOLE_TITLE` (or `Fake generated title` when unset) followed by a newline and exits 0,
//! without printing the banner or entering the line loop; `FAKE_CONSOLE_TITLE_FAIL=1` instead
//! exits 1 with no stdout. `FAKE_CONSOLE_TITLE_DELAY_MS` sleeps that many milliseconds before
//! printing or failing. Argv is still recorded first, so `FAKE_CONSOLE_ARGV_FILE` captures the
//! print-mode arguments.

use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::json;

const CONSOLE_BANNER: &str = "FAKE-CONSOLE READY";
const ALT_ON: &str = "\x1b[?1049h";
const ALT_OFF: &str = "\x1b[?1049l";
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1004h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1004l\x1b[?1002l\x1b[?1000l";

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    record_argv(&args);
    let print_mode = args
        .iter()
        .skip(1)
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| arg == "--print" || arg == "-p");
    if print_mode {
        return run_print_mode();
    }
    print_banner();

    if let Some(code) = exit_code(&args) {
        return code;
    }
    let hold_ms = std::env::var("FAKE_CONSOLE_HOLD_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok());
    let started = Instant::now();
    let mut terminal = TerminalMode::new();

    let (sender, receiver) = mpsc::channel::<Option<Vec<u8>>>();
    thread::spawn(move || {
        let stdin = io::stdin();
        let mut stdin = stdin.lock();
        let mut buffer = [0u8; 4096];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if sender.send(Some(buffer[..read].to_vec())).is_err() {
                        return;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = sender.send(None);
    });

    let mut raw_mode = false;
    let mut line_buffer: Vec<u8> = Vec::new();
    loop {
        let wait = match hold_ms {
            Some(hold_ms) => {
                let elapsed = started.elapsed();
                let hold = Duration::from_millis(hold_ms);
                if elapsed >= hold {
                    return 0;
                }
                (hold - elapsed).min(Duration::from_millis(25))
            }
            None => Duration::from_secs(3600),
        };
        match receiver.recv_timeout(wait) {
            Ok(Some(chunk)) => {
                if let Some(code) =
                    handle_input(chunk, &mut raw_mode, &mut line_buffer, &mut terminal)
                {
                    return code;
                }
            }
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => return 0,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn run_print_mode() -> i32 {
    if let Some(delay_ms) = std::env::var("FAKE_CONSOLE_TITLE_DELAY_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
    {
        thread::sleep(Duration::from_millis(delay_ms));
    }
    if std::env::var("FAKE_CONSOLE_TITLE_FAIL").as_deref() == Ok("1") {
        return 1;
    }
    let title =
        std::env::var("FAKE_CONSOLE_TITLE").unwrap_or_else(|_| "Fake generated title".to_owned());
    write_raw(&format!("{title}\n"));
    0
}

enum LineOutcome {
    Continue,
    Exit(i32),
}

fn handle_input(
    chunk: Vec<u8>,
    raw_mode: &mut bool,
    line_buffer: &mut Vec<u8>,
    terminal: &mut TerminalMode,
) -> Option<i32> {
    let mut pending = chunk;
    loop {
        if *raw_mode {
            if pending.is_empty() {
                return None;
            }
            let trimmed = trim_line_endings(&pending);
            if trimmed == b"raw:off" {
                *raw_mode = false;
                terminal.set_raw(false);
                return None;
            }
            if trimmed == b"raw:on" {
                return None;
            }
            write_raw(&format!("raw:{}\r\n", lowercase_hex(&pending)));
            return None;
        }
        line_buffer.extend_from_slice(&pending);
        while let Some(position) = line_buffer.iter().position(|byte| *byte == b'\n') {
            let mut line: Vec<u8> = line_buffer.drain(..=position).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            match handle_line(&line, raw_mode, terminal) {
                LineOutcome::Continue => {}
                LineOutcome::Exit(code) => return Some(code),
            }
        }
        if *raw_mode && !line_buffer.is_empty() {
            pending = std::mem::take(line_buffer);
            continue;
        }
        return None;
    }
}

fn handle_line(line: &str, raw_mode: &mut bool, terminal: &mut TerminalMode) -> LineOutcome {
    let line = line.trim_end_matches(['\r', '\n']).to_owned();
    match line.as_str() {
        "exit" => return LineOutcome::Exit(0),
        "fail" => return LineOutcome::Exit(3),
        "size" => {
            let (cols, rows) = terminal_size();
            write_raw(&format!("size:{cols}x{rows}\r\n"));
            return LineOutcome::Continue;
        }
        "alt:on" => {
            write_raw(ALT_ON);
            return LineOutcome::Continue;
        }
        "alt:off" => {
            write_raw(ALT_OFF);
            return LineOutcome::Continue;
        }
        "mouse:on" => {
            write_raw(MOUSE_ON);
            return LineOutcome::Continue;
        }
        "mouse:off" => {
            write_raw(MOUSE_OFF);
            return LineOutcome::Continue;
        }
        "raw:on" => {
            *raw_mode = true;
            terminal.set_raw(true);
            return LineOutcome::Continue;
        }
        "raw:off" => {
            *raw_mode = false;
            terminal.set_raw(false);
            return LineOutcome::Continue;
        }
        _ => {}
    }
    if let Some(rest) = line.strip_prefix("spam:") {
        if let Ok(count) = rest.parse::<usize>() {
            write_spam(count);
            return LineOutcome::Continue;
        }
    }
    if let Some(rest) = line.strip_prefix("status:") {
        let (state, text) = match rest.split_once(':') {
            Some((state, text)) => (state, Some(text)),
            None => (rest, None),
        };
        let mut payload = format!("state={state}:app=pi");
        if let Some(text) = text {
            let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
            payload.push_str(&format!(":msg={encoded}"));
        }
        write_raw(&format!("\x1b]7501;{payload}\x1b\\"));
        return LineOutcome::Continue;
    }
    write_raw(&format!("\x1b[33mecho:{line}\x1b[0m\r\n"));
    LineOutcome::Continue
}

fn trim_line_endings(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &bytes[..end]
}

fn lowercase_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

struct TerminalMode {
    original: Option<libc::termios>,
}

impl TerminalMode {
    fn new() -> Self {
        let mut termios = std::mem::MaybeUninit::<libc::termios>::uninit();
        let ok = unsafe { libc::tcgetattr(libc::STDIN_FILENO, termios.as_mut_ptr()) } == 0;
        let original = if ok {
            Some(unsafe { termios.assume_init() })
        } else {
            None
        };
        Self { original }
    }

    fn set_raw(&mut self, raw: bool) {
        let Some(original) = self.original else {
            return;
        };
        let mut termios = original;
        if raw {
            termios.c_lflag &= !(libc::ICANON | libc::ECHO);
            termios.c_cc[libc::VMIN] = 1;
            termios.c_cc[libc::VTIME] = 0;
        }
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &termios);
        }
    }
}

fn record_argv(args: &[String]) {
    let Ok(path) = std::env::var("FAKE_CONSOLE_ARGV_FILE") else {
        return;
    };
    let cwd = std::env::current_dir()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let record = json!({
        "argv": args,
        "cwd": cwd,
        "term": std::env::var("TERM").ok(),
        "colorterm": std::env::var("COLORTERM").ok(),
        "program_status": std::env::var("PI_PROGRAM_STATUS").ok(),
    });
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    if let Ok(line) = serde_json::to_string(&record) {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

fn print_banner() {
    write_raw(&format!(
        "\x1b[?25h\x1b[1;32m{CONSOLE_BANNER}\x1b[0m \x1b[36mfake> \x1b[0m\r\n"
    ));
}

fn write_raw(text: &str) {
    write_bytes(text.as_bytes());
}

fn write_bytes(bytes: &[u8]) {
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    let _ = stdout.write_all(bytes);
    let _ = stdout.flush();
}

const SPAM_FILLER: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

fn write_spam(count: usize) {
    let mut output = Vec::with_capacity(count * (SPAM_FILLER.len() + 12));
    for index in 0..count {
        output.extend_from_slice(format!("spam-{index:04} {SPAM_FILLER}\r\n").as_bytes());
    }
    for chunk in output.chunks(256 * 1024) {
        write_bytes(chunk);
    }
}

fn exit_code(args: &[String]) -> Option<i32> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--exit-code" {
            if let Some(value) = iter.next() {
                if let Ok(code) = value.parse::<i32>() {
                    return Some(code);
                }
            }
        }
    }
    std::env::var("FAKE_CONSOLE_EXIT_CODE")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
}

fn terminal_size() -> (u16, u16) {
    let mut winsize = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let rc = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut winsize) };
    if rc == 0 {
        (winsize.ws_col, winsize.ws_row)
    } else {
        (0, 0)
    }
}
