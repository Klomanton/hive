//! RED skeletons for the terminal pane (T21; spec §3 UC-9).

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use hive_term::TerminalPane;

const WAIT: Duration = Duration::from_secs(5);
const GONE_WAIT: Duration = Duration::from_secs(2);

fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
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

fn wait_until_gone(pid: u32, timeout: Duration) -> bool {
    wait_until(|| !pid_alive(pid), timeout)
}

fn spawn_in(dir: &Path) -> TerminalPane {
    TerminalPane::spawn(dir, None).expect("spawn terminal pane")
}

fn child_pids(ppid: u32) -> Vec<u32> {
    let output = Command::new("ps")
        .args(["-o", "pid=", "--ppid", &ppid.to_string()])
        .output()
        .expect("run ps to list child pids");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter_map(|token| token.parse::<u32>().ok())
        .collect()
}

/// T21 acceptance: `echo $PWD` in the pane prints the project directory. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn echo_pwd_prints_project_path() {
    let project = tempfile::tempdir().expect("tempdir");
    let project_path = project.path().to_str().expect("utf-8 temp path");
    let mut pane = spawn_in(project.path());

    pane.send_line("echo $PWD").expect("send echo $PWD");
    let output = pane
        .wait_for_output(project_path, WAIT)
        .expect("project path appears in terminal output");
    assert!(output.contains(project_path));
    assert!(pane.screen_text().contains(project_path));

    pane.close().expect("close pane");
}

/// T21 / UC-9: output markers arrive in command order. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn output_markers_arrive_in_order() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut pane = spawn_in(project.path());

    pane.send_line("echo MARKER_ONE")
        .expect("send first marker");
    let first = pane
        .wait_for_output("MARKER_ONE", WAIT)
        .expect("first marker appears");
    assert!(first.contains("MARKER_ONE"));

    pane.send_line("echo MARKER_TWO")
        .expect("send second marker");
    let second = pane
        .wait_for_output("MARKER_TWO", WAIT)
        .expect("second marker appears");
    let one = second
        .rfind("MARKER_ONE")
        .expect("accumulated output keeps the first marker");
    let two = second
        .find("MARKER_TWO")
        .expect("accumulated output contains the second marker");
    assert!(two > one, "MARKER_TWO must appear after MARKER_ONE");

    pane.close().expect("close pane");
}

/// T21: resizing before and after output succeeds. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn resize_before_and_after_output_succeeds() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut pane = spawn_in(project.path());

    pane.resize(80, 24).expect("resize before output");
    pane.send_line("echo RESIZE_READY").expect("send marker");
    pane.wait_for_output("RESIZE_READY", WAIT)
        .expect("marker appears after resize");
    pane.resize(120, 40).expect("resize after output");
    assert!(pane.is_alive());

    pane.close().expect("close pane");
}

/// T21 / UC-9: closing a tab kills the shell and its children. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn close_kills_shell_and_its_children() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut pane = spawn_in(project.path());
    let shell_pid = pane.pid();
    assert!(
        pid_alive(shell_pid),
        "shell pid {shell_pid} should be alive"
    );

    pane.send_line("sleep 60 >/dev/null 2>&1 &")
        .expect("start background child");
    let mut child_pid = None;
    let found = wait_until(
        || {
            child_pid = child_pids(shell_pid).into_iter().next();
            child_pid.is_some()
        },
        WAIT,
    );
    assert!(found, "background child process should appear");
    let child_pid = child_pid.expect("child pid");

    pane.close().expect("close pane");
    assert!(!pane.is_alive(), "closed pane should not be alive");
    assert!(
        wait_until_gone(shell_pid, GONE_WAIT),
        "shell pid {shell_pid} should be gone after close"
    );
    assert!(
        wait_until_gone(child_pid, GONE_WAIT),
        "child pid {child_pid} should be gone after close"
    );
}

/// T21: dropping a pane kills the shell within a bounded time. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn drop_kills_shell_process() {
    let project = tempfile::tempdir().expect("tempdir");
    let pane = spawn_in(project.path());
    let pid = pane.pid();
    assert!(pid_alive(pid), "shell pid {pid} should be alive");

    drop(pane);
    assert!(
        wait_until_gone(pid, GONE_WAIT),
        "shell pid {pid} should be gone after drop"
    );
}

/// T21 / UC-9: two panes are independent and closing one leaves the other alive. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn two_panes_are_independent() {
    let first_project = tempfile::tempdir().expect("tempdir");
    let second_project = tempfile::tempdir().expect("tempdir");
    let mut first = spawn_in(first_project.path());
    let mut second = spawn_in(second_project.path());

    let first_pid = first.pid();
    let second_pid = second.pid();
    assert_ne!(
        first_pid, second_pid,
        "panes should get distinct shell pids"
    );

    second
        .send_line("echo SECOND_ONLY")
        .expect("send to second");
    second
        .wait_for_output("SECOND_ONLY", WAIT)
        .expect("second marker appears");
    first.send_line("echo FIRST_ONLY").expect("send to first");
    let first_output = first
        .wait_for_output("FIRST_ONLY", WAIT)
        .expect("first marker appears");
    assert!(!first_output.contains("SECOND_ONLY"));

    first.close().expect("close first pane");
    assert!(!first.is_alive());
    assert!(wait_until_gone(first_pid, GONE_WAIT));
    assert!(
        second.is_alive(),
        "closing one pane must not kill the other"
    );
    assert!(pid_alive(second_pid));

    second.close().expect("close second pane");
}
