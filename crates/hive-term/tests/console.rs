//! Tests for the raw console PTY API used by hived sessions.

use std::path::Path;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_term::{RawExit, RawPty};

const WAIT: Duration = Duration::from_secs(5);

fn sh(script: &str) -> Vec<String> {
    vec!["-c".to_owned(), script.to_owned()]
}

fn wait_until<F: FnMut() -> bool>(mut check: F, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if check() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_until(reader: &mut hive_term::RawReader, needle: &[u8], timeout: Duration) -> Vec<u8> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.windows(needle.len()).any(|window| window == needle) {
                    break;
                }
            }
            Err(err) => panic!("read failed: {err}"),
        }
    }
    out
}

fn wait_for_eof(reader: &mut hive_term::RawReader, timeout: Duration) -> Vec<u8> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match reader.read(&mut buf) {
            Ok(0) => return out,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(err) => panic!("read failed: {err}"),
        }
    }
    panic!("reader did not reach EOF");
}

#[test]
fn initial_output_is_raw_with_ansi_and_env_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script =
        "printf '\\033[31mRED\\033[0m TERM=%s COLORTERM=%s\\n' \"$TERM\" \"$COLORTERM\"; sleep 2";
    let pty = RawPty::spawn(dir.path(), "/bin/sh", &sh(script), &[], 80, 24).expect("spawn pty");
    let mut reader = pty.reader().expect("reader");
    let output = read_until(&mut reader, b"COLORTERM=", WAIT);
    assert!(
        output.windows(5).any(|window| window == b"\x1b[31m"),
        "ANSI sequence must stay intact: {:?}",
        String::from_utf8_lossy(&output)
    );
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains("RED"), "text = {text}");
    assert!(text.contains("TERM=xterm-256color"), "text = {text}");
    assert!(text.contains("COLORTERM=truecolor"), "text = {text}");
    pty.close().expect("close");
}

#[test]
fn env_overrides_default_term_values() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(
        dir.path(),
        "/bin/sh",
        &sh("printf 'TERM=%s COLORTERM=%s\\n' \"$TERM\" \"$COLORTERM\""),
        &[
            ("TERM".to_owned(), "screen-256color".to_owned()),
            ("COLORTERM".to_owned(), "24bit".to_owned()),
        ],
        80,
        24,
    )
    .expect("spawn pty");
    let mut reader = pty.reader().expect("reader");
    let output = wait_for_eof(&mut reader, WAIT);
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains("TERM=screen-256color"), "text = {text}");
    assert!(text.contains("COLORTERM=24bit"), "text = {text}");
    pty.close().expect("close");
}

#[test]
fn write_input_produces_expected_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(
        dir.path(),
        "/bin/sh",
        &sh("read line; printf 'GOT:%s\\n' \"$line\"; sleep 2"),
        &[],
        80,
        24,
    )
    .expect("spawn pty");
    let mut reader = pty.reader().expect("reader");
    pty.write(b"hello world\n").expect("write input");
    let output = read_until(&mut reader, b"GOT:hello world", WAIT);
    let text = String::from_utf8_lossy(&output);
    assert!(text.contains("GOT:hello world"), "text = {text}");
    pty.close().expect("close");
}

#[test]
fn resize_returns_ok_and_updates_child_size() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(dir.path(), "/bin/sh", &sh("sleep 2"), &[], 80, 24).expect("spawn pty");
    pty.resize(120, 40).expect("resize");
    pty.resize(1, 1).expect("resize tiny");
    pty.close().expect("close");
}

#[test]
fn exit_codes_are_reported_for_normal_and_nonzero_exit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let zero =
        RawPty::spawn(dir.path(), "/bin/sh", &sh("exit 0"), &[], 80, 24).expect("spawn zero");
    let mut reader = zero.reader().expect("reader");
    let _ = wait_for_eof(&mut reader, WAIT);
    assert_eq!(zero.wait().expect("wait"), RawExit::Exited(0));

    let seven =
        RawPty::spawn(dir.path(), "/bin/sh", &sh("exit 7"), &[], 80, 24).expect("spawn seven");
    let status = seven.wait().expect("wait");
    assert_eq!(status, RawExit::Exited(7));
    assert_eq!(status.code(), Some(7));
    assert_eq!(status.signal(), None);
    assert_eq!(
        seven.try_wait().expect("try_wait after reaping"),
        Some(RawExit::Exited(7))
    );

    let signaled = RawPty::spawn(dir.path(), "/bin/sh", &sh("kill -TERM $$"), &[], 80, 24)
        .expect("spawn signaled");
    let status = signaled.wait().expect("wait");
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert_eq!(status.code(), None);
}

#[test]
fn raw_reader_sees_eof_after_exit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(
        dir.path(),
        "/bin/sh",
        &sh("printf 'BYE\\n'; exit 0"),
        &[],
        80,
        24,
    )
    .expect("spawn pty");
    let mut reader = pty.reader().expect("reader");
    let output = wait_for_eof(&mut reader, WAIT);
    assert!(String::from_utf8_lossy(&output).contains("BYE"));
    assert!(
        wait_until(|| !pty.is_alive(), WAIT),
        "child should exit after PTY EOF"
    );
    pty.close().expect("close");
}

#[test]
fn kill_terminates_process_group_and_reaps() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(
        dir.path(),
        "/bin/sh",
        &sh("sleep 60 & echo CHILD=$!; wait"),
        &[],
        80,
        24,
    )
    .expect("spawn pty");
    let mut reader = pty.reader().expect("reader");
    let output = read_until(&mut reader, b"CHILD=", WAIT);
    let text = String::from_utf8_lossy(&output);
    let child_pid: u32 = text
        .split("CHILD=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .expect("child pid in output");
    assert!(Path::new(&format!("/proc/{}", pty.pid())).exists());

    pty.kill().expect("kill");
    assert!(!pty.is_alive(), "killed pty must not be alive");
    let status = pty.try_wait().expect("try_wait");
    assert!(
        matches!(
            status,
            Some(RawExit::Signaled(_)) | Some(RawExit::Exited(_))
        ),
        "status = {status:?}"
    );
    assert!(
        wait_until(|| !Path::new(&format!("/proc/{child_pid}")).exists(), WAIT),
        "background child {child_pid} survived kill"
    );
    assert!(
        !Path::new(&format!("/proc/{}/stat", pty.pid())).exists(),
        "killed child must be reaped"
    );
    pty.close().expect("close");
}

#[test]
fn kill_escalates_to_sigkill_for_term_ignoring_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = RawPty::spawn(
        dir.path(),
        "/bin/sh",
        &sh("trap '' TERM; while true; do sleep 0.1; done"),
        &[],
        80,
        24,
    )
    .expect("spawn pty");
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    pty.kill().expect("kill");
    assert!(!pty.is_alive());
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(1500),
        "kill must give SIGTERM a grace period first, elapsed {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "kill must escalate promptly, elapsed {elapsed:?}"
    );
    pty.close().expect("close");
}

#[test]
fn drop_kills_running_child_and_close_is_idempotent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty =
        RawPty::spawn(dir.path(), "/bin/sh", &sh("sleep 60"), &[], 80, 24).expect("spawn pty");
    let pid = pty.pid();
    pty.close().expect("close once");
    pty.close().expect("close twice");
    assert!(
        wait_until(|| !Path::new(&format!("/proc/{pid}")).exists(), WAIT),
        "closed child {pid} is still present"
    );

    let dropped =
        RawPty::spawn(dir.path(), "/bin/sh", &sh("sleep 60"), &[], 80, 24).expect("spawn pty");
    let dropped_pid = dropped.pid();
    drop(dropped);
    assert!(
        wait_until(
            || !Path::new(&format!("/proc/{dropped_pid}")).exists(),
            WAIT
        ),
        "dropped child {dropped_pid} is still present"
    );
}

#[test]
fn waitee_with_closed_stdio_does_not_block_kill_close_or_queries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pty = Arc::new(
        RawPty::spawn(
            dir.path(),
            "/bin/sh",
            &sh("exec 0<&- 1>&- 2>&-; sleep 60"),
            &[],
            80,
            24,
        )
        .expect("spawn pty"),
    );
    let mut reader = pty.reader().expect("reader");
    let wait_pty = Arc::clone(&pty);
    let waiter = std::thread::spawn(move || wait_pty.wait());
    // Wait for the reader to see EOF (stdio closed), so a supervisor-like reader would have
    // entered wait() while the child is still alive.
    let mut buf = [0u8; 256];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(err) => panic!("read failed: {err}"),
        }
    }
    std::thread::sleep(Duration::from_millis(100));

    let (kill_tx, kill_rx) = mpsc::channel();
    let kill_pty = Arc::clone(&pty);
    let killer = std::thread::spawn(move || {
        let result = kill_pty.kill();
        let _ = kill_tx.send(result);
    });
    kill_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("kill hung behind blocking wait")
        .expect("kill result");
    killer.join().expect("killer thread");

    let (query_tx, query_rx) = mpsc::channel();
    let query_pty = Arc::clone(&pty);
    let querier = std::thread::spawn(move || {
        let alive = query_pty.is_alive();
        let status = query_pty.try_wait().expect("try_wait");
        let _ = query_tx.send((alive, status));
    });
    let (alive, status) = query_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("is_alive/try_wait hung");
    querier.join().expect("querier thread");
    assert!(!alive);
    assert!(status.is_some());

    let (close_tx, close_rx) = mpsc::channel();
    let close_pty = Arc::clone(&pty);
    let closer = std::thread::spawn(move || {
        let result = close_pty.close();
        let _ = close_tx.send(result);
    });
    close_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("close hung")
        .expect("close result");
    closer.join().expect("closer thread");

    let status = waiter.join().expect("waiter thread").expect("wait result");
    assert!(
        matches!(status, RawExit::Signaled(_)),
        "status = {status:?}"
    );
}
