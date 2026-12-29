//! Automatic session title generation from the first pi user message.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use hive_testkit::SandboxEnv;
use serde_json::{json, Value};

const TITLE_WAIT: Duration = Duration::from_secs(8);

fn write_pi_session(env: &SandboxEnv, session_id: &str, user_text: &str) -> PathBuf {
    let dir = env
        .root()
        .join(".pi")
        .join("agent")
        .join("sessions")
        .join("2026-12-29");
    fs::create_dir_all(&dir).expect("create pi session dir");
    let path = dir.join(format!("2026-12-29T00-00-00-000Z_{session_id}.jsonl"));
    let lines = [
        json!({
            "type": "session",
            "version": 3,
            "id": "x",
            "timestamp": "2026-12-29T00:00:00.000Z",
            "cwd": "/tmp/p"
        }),
        json!({
            "type": "message",
            "id": "m1",
            "parentId": null,
            "timestamp": "2026-12-29T00:00:00.000Z",
            "message": {"role": "system", "content": "", "sections": {}}
        }),
        json!({
            "type": "message",
            "id": "m2",
            "parentId": "m1",
            "timestamp": "2026-12-29T00:00:00.000Z",
            "message": {
                "role": "user",
                "content": user_text,
                "timestamp": 1
            }
        }),
    ];
    let mut text = String::new();
    for line in lines {
        text.push_str(&serde_json::to_string(&line).expect("serialize jsonl line"));
        text.push('\n');
    }
    fs::write(&path, text).expect("write pi session file");
    path
}

fn append_pi_user_message(path: &Path, id: &str, parent_id: &str, user_text: &str) {
    let line = json!({
        "type": "message",
        "id": id,
        "parentId": parent_id,
        "timestamp": "2026-12-29T00:00:01.000Z",
        "message": {
            "role": "user",
            "content": user_text,
            "timestamp": 2
        }
    });
    let mut text = fs::read_to_string(path).expect("read pi session file");
    text.push_str(&serde_json::to_string(&line).expect("serialize extra line"));
    text.push('\n');
    fs::write(path, text).expect("append pi session line");
}

fn session_title(conn: &mut TestConn, id: &str) -> Option<String> {
    let listed = conn.call_ok("sessions.list", json!({}));
    listed
        .as_array()?
        .iter()
        .find(|session| session["id"] == id)?
        .get("title")?
        .as_str()
        .map(str::to_owned)
}

fn wait_for_title(conn: &mut TestConn, id: &str, expected: &str) -> String {
    let deadline = Instant::now() + TITLE_WAIT;
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        if let Some(summary) = listed
            .as_array()
            .and_then(|sessions| sessions.iter().find(|session| session["id"] == id))
        {
            if summary["title"].as_str() == Some(expected) {
                return expected.to_owned();
            }
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not get title `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn print_records(path: &Path) -> Vec<Value> {
    read_argv_records(path)
        .into_iter()
        .filter(|record| argv_contains_arg(record, "--print"))
        .collect()
}

fn wait_for_print_records(path: &Path, expected: usize) -> Vec<Value> {
    let deadline = Instant::now() + TITLE_WAIT;
    loop {
        let records = print_records(path);
        if records.len() >= expected {
            return records;
        }
        assert!(
            Instant::now() < deadline,
            "expected at least {expected} --print records in {}, got {records:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn sandbox_project(env: &SandboxEnv) -> PathBuf {
    let project = env.root().join("project");
    fs::create_dir_all(&project).expect("create sandbox project");
    project
}

#[test]
fn title_is_generated_from_first_user_message() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    write_config(&env, "[general]\ndefault_model = \"test/title-model\"\n");
    let argv_file = env.root().join("argv.jsonl");
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("title-generated");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Session 1"}));
    let session_file = write_pi_session(
        &runtime.env,
        &id,
        "Please fix the login bug in the auth module",
    );
    wait_for_title(&mut conn, &id, "Fake generated title");

    let records = wait_for_print_records(&argv_file, 1);
    assert_eq!(
        records.len(),
        1,
        "exactly one --print invocation: {records:?}"
    );
    let record = &records[0];
    for flag in [
        "--no-session",
        "--no-tools",
        "--no-extensions",
        "--no-skills",
        "--no-mcp",
        "--no-prompt-templates",
        "--no-context-files",
        "--system-prompt",
    ] {
        assert!(
            argv_contains_arg(record, flag),
            "missing `{flag}` in title generator argv: {record}"
        );
    }
    assert_eq!(
        arg_value(record, "--model").as_deref(),
        Some("test/title-model")
    );
    assert_eq!(
        arg_value(record, "--thinking").as_deref(),
        Some("off"),
        "--thinking must be followed by `off`: {record}"
    );
    assert!(
        arg_value(record, "--system-prompt").is_some_and(|value| !value.is_empty()),
        "--system-prompt must carry a value: {record}"
    );
    let args = record["argv"].as_array().expect("argv array");
    let separator = args
        .iter()
        .position(|arg| arg == "--")
        .expect("-- separator before the prompt");
    assert_eq!(
        separator + 2,
        args.len(),
        "the prompt must be the only positional argument after `--`: {record}"
    );
    let prompt = args[separator + 1].as_str().expect("prompt argument");
    assert!(
        prompt.contains("Please fix the login bug"),
        "prompt must contain the first user message: {prompt}"
    );
    assert_eq!(
        record["cwd"].as_str(),
        Some(project_path.as_str()),
        "generator must run in the project directory: {record}"
    );

    append_pi_user_message(
        &session_file,
        "m3",
        "m2",
        "Also add regression tests for the login fix",
    );
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(
        session_title(&mut conn, &id).as_deref(),
        Some("Fake generated title")
    );
    assert_eq!(
        print_records(&argv_file).len(),
        1,
        "second user message must not regenerate the title"
    );

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn custom_title_is_not_replaced() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    let argv_file = env.root().join("argv.jsonl");
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("title-custom");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Создать отчёт"}));
    wait_for_state(&mut conn, &id, "running");
    write_pi_session(
        &runtime.env,
        &id,
        "Please fix the login bug in the auth module",
    );
    std::thread::sleep(Duration::from_millis(1500));

    assert_eq!(
        session_title(&mut conn, &id).as_deref(),
        Some("Создать отчёт")
    );
    assert!(
        print_records(&argv_file).is_empty(),
        "custom title must not trigger title generation"
    );

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn failed_generation_falls_back_to_first_message() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let _fail = EnvGuard::set("FAKE_CONSOLE_TITLE_FAIL", "1");
    let mut conn = runtime.connect("title-fallback");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Сессия 1"}));
    let user_text =
        "Please fix the login bug in the authentication module because users cannot sign in anymore";
    assert!(user_text.chars().count() > 70);
    write_pi_session(&runtime.env, &id, user_text);

    let expected = format!("{}…", user_text.chars().take(60).collect::<String>());
    let title = wait_for_title(&mut conn, &id, &expected);
    assert!(!title.is_empty());
    assert!(title.starts_with("Please fix the login bug"));
    assert!(title.ends_with('…'));
    assert!(title.chars().count() <= 61, "title too long: {title}");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn resume_with_placeholder_title_generates_title() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("title-resume");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Session 1"}));
    wait_for_state(&mut conn, &id, "running");
    wait_for_banner(&mut conn, &id);
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");

    write_pi_session(
        &runtime.env,
        &id,
        "Please fix the login bug in the auth module",
    );
    // Resume immediately after close: the watcher dedupe handoff must be race-free.
    let resumed = conn.call_ok("sessions.resume", json!({"session_id": id}));
    assert_eq!(resumed["id"], id.as_str());
    wait_for_title(&mut conn, &id, "Fake generated title");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn rename_during_generation_is_not_overwritten() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    let argv_file = env.root().join("argv.jsonl");
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let _delay_guard = EnvGuard::set("FAKE_CONSOLE_TITLE_DELAY_MS", "1500");
    let mut conn = runtime.connect("title-rename-race");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Session 1"}));
    write_pi_session(
        &runtime.env,
        &id,
        "Please fix the login bug in the auth module",
    );
    // The generator records argv before its delay, so this proves generation is in flight.
    let records = wait_for_print_records(&argv_file, 1);
    assert_eq!(records.len(), 1, "generator must be running: {records:?}");

    conn.call_ok(
        "sessions.rename",
        json!({"session_id": id, "name": "Custom title"}),
    );
    let deadline = Instant::now() + Duration::from_millis(2300);
    loop {
        assert_eq!(
            session_title(&mut conn, &id).as_deref(),
            Some("Custom title"),
            "generated title overwrote the custom rename"
        );
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn queued_session_gets_title_when_it_starts() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    write_config(&env, "[general]\nmax_concurrent_sessions = 1\n");
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("title-queued");
    let project_path = project.to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({"name": "Session 1"}));
    wait_for_state(&mut conn, &first, "running");
    wait_for_banner(&mut conn, &first);
    let queued = create_session(&mut conn, &project_path, json!({"name": "Session 2"}));
    wait_for_state(&mut conn, &queued, "queued");

    write_pi_session(
        &runtime.env,
        &queued,
        "Please fix the login bug in the auth module",
    );
    // No watcher runs while the session is still queued.
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(
        session_title(&mut conn, &queued).as_deref(),
        Some("Session 2")
    );

    conn.call_ok(
        "sessions.close",
        json!({"session_id": first, "kill_process": true}),
    );
    wait_for_state(&mut conn, &queued, "running");
    wait_for_title(&mut conn, &queued, "Fake generated title");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": queued, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn resume_uses_explicit_legacy_session_file_for_title() {
    let env = SandboxEnv::new();
    let project = sandbox_project(&env);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("title-legacy-file");
    let project_path = project.to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"name": "Session 1"}));
    wait_for_state(&mut conn, &id, "running");
    wait_for_banner(&mut conn, &id);
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");

    // A legacy path outside <agent_dir>/sessions must be used for the title watcher too.
    let legacy_file = runtime.env.root().join("legacy-session.jsonl");
    let line = json!({
        "type": "message",
        "id": "m1",
        "parentId": null,
        "timestamp": "2026-12-29T00:00:00.000Z",
        "message": {
            "role": "user",
            "content": "Please fix the login bug in the auth module",
            "timestamp": 1
        }
    });
    fs::write(
        &legacy_file,
        format!(
            "{}\n",
            serde_json::to_string(&line).expect("serialize line")
        ),
    )
    .expect("write legacy session file");
    {
        let store = hive_store::Store::open(runtime.env.db_file()).expect("open store");
        let mut summary = store
            .session(&hive_core::SessionId::new(id.clone()))
            .expect("read session")
            .expect("session row");
        summary.pi_session_file = Some(legacy_file);
        store.update_session(&summary).expect("update session file");
    }

    conn.call_ok("sessions.resume", json!({"session_id": id}));
    wait_for_state(&mut conn, &id, "running");
    wait_for_title(&mut conn, &id, "Fake generated title");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}
