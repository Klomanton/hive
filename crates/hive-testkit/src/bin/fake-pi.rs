//! fake-pi: a stand-in for `pi --mode rpc`, driven by a JSON scenario.
//!
//! Reads JSONL commands from stdin, writes responses and session events to stdout. The scenario
//! file is selected with `--scenario <path>` or `FAKE_PI_SCENARIO`.

use std::io::{self, BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hive_testkit::{Scenario, Step};
use serde_json::{json, Map, Value};

/// Serializes writes from the command loop and the scenario player thread.
static STDOUT_LOCK: Mutex<()> = Mutex::new(());

fn main() {
    let code = run();
    std::process::exit(code);
}

fn run() -> i32 {
    if let Some(ms) = hold_ms_from_args() {
        std::thread::sleep(Duration::from_millis(ms));
        return 0;
    }
    let Some(scenario_path) = scenario_from_args() else {
        eprintln!("fake-pi: scenario is required (--scenario <path> or FAKE_PI_SCENARIO)");
        return 2;
    };
    let scenario = match Scenario::load(&scenario_path) {
        Ok(scenario) => scenario,
        Err(err) => {
            eprintln!("fake-pi: {err}");
            return 2;
        }
    };

    let session_file = std::env::var("FAKE_PI_SESSION_FILE")
        .unwrap_or_else(|_| "/tmp/fake-pi-session.jsonl".to_owned());
    let session_id =
        std::env::var("FAKE_PI_SESSION_ID").unwrap_or_else(|_| "fake-session-id".to_owned());

    let (responses_tx, responses_rx) = mpsc::channel::<Value>();
    let responses_rx = Arc::new(Mutex::new(responses_rx));
    let stdin = io::stdin();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let command: Value = match serde_json::from_str(&line) {
            Ok(command) => command,
            Err(err) => {
                write_record(&json!({
                    "type": "response",
                    "command": "parse",
                    "success": false,
                    "error": format!("Failed to parse command: {err}"),
                }));
                continue;
            }
        };
        handle_command(
            command,
            &scenario,
            &session_file,
            &session_id,
            &responses_tx,
            &responses_rx,
        );
    }
    0
}

fn handle_command(
    command: Value,
    scenario: &Scenario,
    session_file: &str,
    session_id: &str,
    responses_tx: &mpsc::Sender<Value>,
    responses_rx: &Arc<Mutex<Receiver<Value>>>,
) {
    let id = command.get("id").and_then(Value::as_str).map(str::to_owned);
    let command_type = command
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    match command_type.as_str() {
        "get_state" => write_response(
            id,
            "get_state",
            Some(state_data(scenario, session_file, session_id)),
        ),
        "get_messages" => write_response(
            id,
            "get_messages",
            Some(json!({ "messages": scenario.messages })),
        ),
        "get_session_stats" => write_response(
            id,
            "get_session_stats",
            Some(stats_data(scenario, session_file, session_id)),
        ),
        "prompt" => {
            write_response(id, "prompt", Some(json!({ "disposition": "started" })));
            if scenario.detached_hold_ms > 0 {
                spawn_detached_holder(scenario.detached_hold_ms);
            }
            let steps = scenario.prompt.clone();
            let responses = Arc::clone(responses_rx);
            std::thread::spawn(move || play_steps(&steps, &responses));
        }
        "steer" => write_response(id, "steer", Some(json!({ "disposition": "queued" }))),
        "follow_up" => write_response(id, "follow_up", Some(json!({ "disposition": "queued" }))),
        "abort" => write_response(id, "abort", None),
        "set_model" => {
            let provider = command
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("fake-provider");
            let model_id = command
                .get("modelId")
                .and_then(Value::as_str)
                .unwrap_or("fake-model");
            write_response(id, "set_model", Some(model_object(provider, model_id)));
        }
        "get_available_models" => write_response(
            id,
            "get_available_models",
            Some(json!({ "models": scenario.models })),
        ),
        "set_thinking_level" => write_response(id, "set_thinking_level", None),
        "set_session_name" => write_response(id, "set_session_name", None),
        "new_session" => write_response(id, "new_session", Some(json!({ "cancelled": false }))),
        "extension_ui_response" => {
            // The scenario player waits for this record; it has no command response.
            let _ = responses_tx.send(command);
        }
        other => {
            write_record(&json!({
                "id": id,
                "type": "response",
                "command": other,
                "success": false,
                "error": format!("fake-pi: unknown command `{other}`"),
            }));
        }
    }
}

fn play_steps(steps: &[Step], responses: &Arc<Mutex<Receiver<Value>>>) {
    for step in steps {
        match step {
            Step::Event { delay_ms, event } => {
                if *delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(*delay_ms));
                }
                write_record(event);
            }
            Step::UiRequest { request } => write_record(request),
            Step::WaitResponse { timeout_ms } => {
                let receiver = responses.lock().expect("fake-pi receiver lock");
                match receiver.recv_timeout(Duration::from_millis(*timeout_ms)) {
                    Ok(_response) => {}
                    Err(_) => eprintln!("fake-pi: timeout waiting for extension_ui_response"),
                }
            }
            Step::Exit { code } => std::process::exit(*code),
        }
    }
}

fn state_data(scenario: &Scenario, session_file: &str, session_id: &str) -> Value {
    let mut data = scenario.state.clone();
    let defaults = [
        ("isStreaming", json!(false)),
        ("isCompacting", json!(false)),
        ("steeringMode", json!("all")),
        ("followUpMode", json!("one-at-a-time")),
        ("autoCompactionEnabled", json!(true)),
        ("messageCount", json!(scenario.messages.len())),
        ("pendingMessageCount", json!(0)),
        ("sessionFile", json!(session_file)),
        ("sessionId", json!(session_id)),
    ];
    for (key, value) in defaults {
        data.entry(key.to_owned()).or_insert(value);
    }
    Value::Object(data)
}

fn model_object(provider: &str, model_id: &str) -> Value {
    json!({
        "id": model_id,
        "name": model_id,
        "api": "fake-api",
        "provider": provider,
        "baseUrl": "http://127.0.0.1:0/v1",
        "reasoning": false,
        "input": ["text"],
        "contextWindow": 131072,
        "maxTokens": 32768,
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
    })
}

fn stats_data(scenario: &Scenario, session_file: &str, session_id: &str) -> Value {
    let mut data = scenario.stats.clone();
    data.entry("sessionFile".to_owned())
        .or_insert(json!(session_file));
    data.entry("sessionId".to_owned())
        .or_insert(json!(session_id));
    Value::Object(data)
}

fn write_response(id: Option<String>, command: &str, data: Option<Value>) {
    let mut response = Map::new();
    if let Some(id) = id {
        response.insert("id".to_owned(), Value::String(id));
    }
    response.insert("type".to_owned(), json!("response"));
    response.insert("command".to_owned(), json!(command));
    response.insert("success".to_owned(), json!(true));
    if let Some(data) = data {
        response.insert("data".to_owned(), data);
    }
    write_record(&Value::Object(response));
}

fn write_record(record: &Value) {
    let line = match serde_json::to_string(record) {
        Ok(line) => line,
        Err(err) => {
            eprintln!("fake-pi: cannot serialize record: {err}");
            return;
        }
    };
    let _guard = STDOUT_LOCK.lock();
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    if stdout.write_all(line.as_bytes()).is_err() || stdout.write_all(b"\n").is_err() {
        return;
    }
    let _ = stdout.flush();
}

/// Spawns a helper in its own process group that inherits stdout/stderr and sleeps briefly.
///
/// It survives a `kill(-pi_pid, SIGKILL)` of fake-pi's process group, keeping the daemon's
/// stdout/stderr pipes open so the old process exit is observed later.
fn spawn_detached_holder(ms: u64) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let _ = Command::new(exe)
        .arg("--hold-ms")
        .arg(ms.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .process_group(0)
        .spawn();
}

fn hold_ms_from_args() -> Option<u64> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--hold-ms" {
            return args.next().and_then(|value| value.parse().ok());
        }
    }
    None
}

fn scenario_from_args() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scenario" => return args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("fake-pi: pi --mode rpc stand-in\nusage: fake-pi --scenario <path>");
                std::process::exit(0);
            }
            _ => {}
        }
    }
    std::env::var_os("FAKE_PI_SCENARIO").map(PathBuf::from)
}
