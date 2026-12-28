//! fake-console: a deterministic stand-in for interactive `pi` running inside a PTY.
//!
//! Prints an ANSI banner, optionally records argv/cwd/TERM/COLORTERM/PI_PROGRAM_STATUS to
//! `FAKE_CONSOLE_ARGV_FILE`, and serves a tiny line protocol: `echo:<line>`, `exit`, `fail`,
//! `size`, `status:<state>[:<text>]`, anything else echoed back.
//! `status:<state>` emits an OSC 7501 program status sequence (`ESC ] 7501;... ST`, no newline
//! and no echo) and `status:<state>:<text>` adds a base64 `msg=` field.
//! `--exit-code <n>` / `FAKE_CONSOLE_EXIT_CODE` exit immediately; `FAKE_CONSOLE_HOLD_MS` keeps
//! the process alive (and still processing lines) until the hold elapses or it is killed.

use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::json;

const CONSOLE_BANNER: &str = "FAKE-CONSOLE READY";

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    record_argv(&args);
    print_banner();

    if let Some(code) = exit_code(&args) {
        return code;
    }
    let hold_ms = std::env::var("FAKE_CONSOLE_HOLD_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok());
    let started = Instant::now();

    let (sender, receiver) = mpsc::channel::<Option<String>>();
    thread::spawn(move || {
        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if sender.send(Some(line)).is_err() {
                return;
            }
        }
        let _ = sender.send(None);
    });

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
            Ok(Some(line)) => {
                let line = line.trim_end_matches(['\r', '\n']).to_owned();
                if line == "exit" {
                    return 0;
                }
                if line == "fail" {
                    return 3;
                }
                if line == "size" {
                    let (cols, rows) = terminal_size();
                    write_raw(&format!("size:{cols}x{rows}\r\n"));
                    continue;
                }
                if let Some(rest) = line.strip_prefix("status:") {
                    let (state, text) = match rest.split_once(':') {
                        Some((state, text)) => (state, Some(text)),
                        None => (rest, None),
                    };
                    let mut payload = format!("state={state}:app=pi");
                    if let Some(text) = text {
                        let encoded =
                            base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
                        payload.push_str(&format!(":msg={encoded}"));
                    }
                    write_raw(&format!("\x1b]7501;{payload}\x1b\\"));
                    continue;
                }
                write_raw(&format!("\x1b[33mecho:{line}\x1b[0m\r\n"));
            }
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => return 0,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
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
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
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
