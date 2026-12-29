use std::fs;
use std::process::Command;

use hive_testkit::console_binary_path;

fn fake_console(args: &[&str]) -> Command {
    let binary = console_binary_path().expect("fake-console binary");
    let mut command = Command::new(binary);
    command.args(args);
    command.env_remove("FAKE_CONSOLE_TITLE");
    command.env_remove("FAKE_CONSOLE_TITLE_FAIL");
    command.env_remove("FAKE_CONSOLE_TITLE_DELAY_MS");
    command.env_remove("FAKE_CONSOLE_ARGV_FILE");
    command
}

#[test]
fn print_mode_prints_default_title_without_banner() {
    let output = fake_console(&["--print", "make a title"])
        .output()
        .expect("run fake-console");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Fake generated title\n"
    );
}

#[test]
fn print_mode_prints_configured_title_and_records_argv() {
    let argv_file = std::env::temp_dir().join(format!(
        "fake-console-print-argv-{}.jsonl",
        std::process::id()
    ));
    let _ = fs::remove_file(&argv_file);
    let output = fake_console(&[
        "--print",
        "--system-prompt",
        "sys",
        "--model",
        "m",
        "--",
        "hello",
    ])
    .env("FAKE_CONSOLE_TITLE", "Generated title")
    .env("FAKE_CONSOLE_ARGV_FILE", &argv_file)
    .output()
    .expect("run fake-console");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Generated title\n");

    let recorded = fs::read_to_string(&argv_file).expect("argv file");
    let _ = fs::remove_file(&argv_file);
    let record: serde_json::Value =
        serde_json::from_str(recorded.lines().next().expect("argv line")).expect("json");
    assert_eq!(record["argv"][1], "--print");
    assert!(record["argv"]
        .as_array()
        .unwrap()
        .iter()
        .any(|arg| arg == "--model"));
    assert_eq!(record["argv"].as_array().unwrap().last().unwrap(), "hello");
}

#[test]
fn print_mode_can_fail_without_output() {
    let output = fake_console(&["-p", "make a title"])
        .env("FAKE_CONSOLE_TITLE_FAIL", "1")
        .output()
        .expect("run fake-console");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn print_flag_after_double_dash_does_not_enter_print_mode() {
    let output = fake_console(&["--", "--print", "prompt"])
        .output()
        .expect("run fake-console");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("FAKE-CONSOLE READY"), "stdout: {stdout}");
    assert!(!stdout.contains("Fake generated title"));
}

#[test]
fn print_mode_delay_waits_before_printing() {
    let started = std::time::Instant::now();
    let output = fake_console(&["--print", "make a title"])
        .env("FAKE_CONSOLE_TITLE", "Delayed title")
        .env("FAKE_CONSOLE_TITLE_DELAY_MS", "300")
        .output()
        .expect("run fake-console");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Delayed title\n");
    assert!(started.elapsed() >= std::time::Duration::from_millis(250));
}
