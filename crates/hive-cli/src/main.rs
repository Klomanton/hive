//! `hive-cli`: script, bar-widget and diagnostics client of the hive daemon, see plan T7.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode, Stdio};
use std::time::{Duration, Instant};

use hive_core::Paths;
use hive_ipc::{encode_line, HelloParams, HelloResult, Request, Response, PROTOCOL_VERSION};
use serde_json::{json, Value};

const USAGE: &str = "\
hive-cli — hive command line client

usage: hive-cli <command> [options]
       hive-cli --version
       hive-cli --help

commands:
  status [--json]       show daemon status
  up                    start the daemon in the background
  down                  stop the running daemon
  projects [--json]     list projects
  sessions [--json]     list sessions
  send <id> <text...>   send a prompt to a session
  focus <id>            select a session in the GUI (writes the focus file)
  events [--since N]    follow daemon events as JSON lines
  doctor                run diagnostics (not implemented yet, plan T26)";

const SOCKET_TIMEOUT: Duration = Duration::from_secs(10);
const START_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("hive-cli {}", hive_core::VERSION);
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("hive-cli: {err}");
            return ExitCode::from(1);
        }
    };
    let result = match command {
        "status" => cmd_status(&paths, rest),
        "up" => cmd_up(&paths),
        "down" => cmd_down(&paths),
        "projects" => cmd_projects(&paths, rest),
        "sessions" => cmd_sessions(&paths, rest),
        "send" => cmd_send(&paths, rest),
        "focus" => cmd_focus(&paths, rest),
        "events" => cmd_events(&paths, rest),
        "doctor" => {
            eprintln!("hive-cli: `doctor` is not implemented yet (plan T26)");
            return ExitCode::from(2);
        }
        other => {
            eprintln!("hive-cli: unknown command `{other}`");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("hive-cli: {err}");
            ExitCode::from(1)
        }
    }
}

// -- commands -------------------------------------------------------------------------------

fn cmd_status(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let as_json = args.iter().any(|arg| arg == "--json");
    let socket = paths.socket_file.display().to_string();
    match connect_and_hello(paths) {
        Ok((hello, mut client)) => {
            let snapshot = client.request("state.snapshot", json!({}))?;
            let sessions = snapshot
                .get("sessions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut by_state: BTreeMap<String, u64> = BTreeMap::new();
            for session in &sessions {
                let state = session
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_owned();
                *by_state.entry(state).or_insert(0) += 1;
            }
            let running = by_state.get("running").copied().unwrap_or(0);
            let waiting = by_state.get("waiting_user").copied().unwrap_or(0);
            let projects = snapshot
                .get("projects")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            let status = json!({
                "daemon": {
                    "running": true,
                    "version": hello.daemon_version,
                    "protocol": hello.protocol,
                    "socket": socket,
                },
                "sessions": {
                    "total": sessions.len(),
                    "running": running,
                    "waiting": waiting,
                    "by_state": by_state,
                },
                "projects": projects,
            });
            if as_json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!(
                    "daemon: running (version {}, protocol {})",
                    hello.daemon_version, hello.protocol
                );
                println!("socket: {socket}");
                println!("projects: {projects}");
                println!(
                    "sessions: total {}, running {running}, waiting {waiting}",
                    sessions.len()
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(CliError::NotRunning) => {
            let status = json!({
                "daemon": {"running": false, "socket": socket},
                "sessions": {"total": 0, "running": 0, "waiting": 0, "by_state": {}},
                "projects": 0,
            });
            if as_json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!("daemon: not running (socket {socket})");
            }
            Ok(ExitCode::from(1))
        }
        Err(err) => Err(err),
    }
}

fn cmd_up(paths: &Paths) -> Result<ExitCode, CliError> {
    if connect_and_hello(paths).is_ok() {
        println!("hive daemon is already running");
        return Ok(ExitCode::SUCCESS);
    }
    let binary = hived_binary()?;
    let mut child = ProcessCommand::new(&binary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| CliError::Other(format!("cannot start {}: {err}", binary.display())))?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if connect_and_hello(paths).is_ok() {
            println!("hive daemon started ({})", paths.socket_file.display());
            return Ok(ExitCode::SUCCESS);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(CliError::Other(format!("hived exited early with {status}")));
        }
        if Instant::now() >= deadline {
            return Err(CliError::Other(
                "timed out waiting for the daemon socket".to_owned(),
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn cmd_down(paths: &Paths) -> Result<ExitCode, CliError> {
    let Ok((_hello, mut client)) = connect_and_hello(paths) else {
        println!("hive daemon is not running");
        return Ok(ExitCode::SUCCESS);
    };
    client.request("daemon.shutdown", json!({}))?;
    let deadline = Instant::now() + STOP_TIMEOUT;
    while paths.socket_file.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if paths.socket_file.exists() {
        return Err(CliError::Other(
            "daemon did not remove its socket in time".to_owned(),
        ));
    }
    println!("hive daemon stopped");
    Ok(ExitCode::SUCCESS)
}

fn cmd_projects(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let as_json = args.iter().any(|arg| arg == "--json");
    let (_, mut client) = connect_and_hello(paths)?;
    let projects = client.request("projects.list", json!({}))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&projects)?);
    } else if let Some(items) = projects.as_array() {
        for project in items {
            println!(
                "{}\t{}",
                project.get("path").and_then(Value::as_str).unwrap_or(""),
                project.get("name").and_then(Value::as_str).unwrap_or("")
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_sessions(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let as_json = args.iter().any(|arg| arg == "--json");
    let (_, mut client) = connect_and_hello(paths)?;
    let sessions = client.request("sessions.list", json!({}))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&sessions)?);
    } else if let Some(items) = sessions.as_array() {
        for session in items {
            println!(
                "{}\t{}\t{}\t{}",
                session.get("id").and_then(Value::as_str).unwrap_or(""),
                session.get("state").and_then(Value::as_str).unwrap_or(""),
                session
                    .get("project_path")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                session.get("title").and_then(Value::as_str).unwrap_or(""),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_send(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    if args.len() < 2 {
        eprintln!("hive-cli: usage: hive-cli send <session-id> <text...>");
        return Ok(ExitCode::from(2));
    }
    let session_id = args[0].clone();
    let text = args[1..].join(" ");
    let (_, mut client) = connect_and_hello(paths)?;
    client.request(
        "sessions.prompt",
        json!({"session_id": session_id, "text": text}),
    )?;
    println!("sent to {session_id}");
    Ok(ExitCode::SUCCESS)
}

fn cmd_focus(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let Some(session_id) = args.first() else {
        eprintln!("hive-cli: usage: hive-cli focus <session-id>");
        return Ok(ExitCode::from(2));
    };
    let (_, mut client) = connect_and_hello(paths)?;
    let sessions = client.request("sessions.list", json!({}))?;
    let exists = sessions
        .as_array()
        .map(|items| {
            items.iter().any(|session| {
                session.get("id").and_then(Value::as_str) == Some(session_id.as_str())
            })
        })
        .unwrap_or(false);
    if !exists {
        return Err(CliError::Other(format!("session `{session_id}` not found")));
    }
    std::fs::create_dir_all(&paths.state_dir)?;
    let focus_file = paths.state_dir.join("focus");
    std::fs::write(&focus_file, format!("{session_id}\n"))?;
    println!("focused {session_id}");
    Ok(ExitCode::SUCCESS)
}

fn cmd_events(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let mut since: Option<u64> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--follow" | "-f" => {}
            "--since" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| CliError::Usage("--since needs a sequence number".to_owned()))?;
                since = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| CliError::Usage("invalid --since value".to_owned()))?,
                );
            }
            other => {
                return Err(CliError::Usage(format!("unknown option `{other}`")));
            }
        }
        index += 1;
    }
    let mut client = Client::connect(&paths.socket_file)?;
    client.hello()?;
    let params = match since {
        Some(seq) => json!({"since": seq}),
        None => json!({}),
    };
    client.request("events.subscribe", params)?;
    let mut line = String::new();
    loop {
        line.clear();
        let read = client.reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        println!("{trimmed}");
        let _ = std::io::stdout().flush();
    }
    Ok(ExitCode::SUCCESS)
}

fn hived_binary() -> Result<PathBuf, CliError> {
    if let Some(path) = std::env::var_os("HIVE_HIVED_BIN") {
        return Ok(PathBuf::from(path));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("hived");
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }
    Ok(PathBuf::from("hived"))
}

// -- blocking IPC client --------------------------------------------------------------------

struct Client {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl Client {
    fn connect(path: &Path) -> Result<Self, CliError> {
        let stream = UnixStream::connect(path).map_err(|err| {
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) {
                CliError::NotRunning
            } else {
                CliError::Io(err)
            }
        })?;
        stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        let reader = BufReader::new(stream.try_clone()?);
        Ok(Self {
            stream,
            reader,
            next_id: 0,
        })
    }

    fn hello(&mut self) -> Result<HelloResult, CliError> {
        let params = HelloParams {
            client: "hive-cli".to_owned(),
            version: hive_core::VERSION.to_owned(),
            protocol: PROTOCOL_VERSION,
        };
        let result = self.request("hello", serde_json::to_value(params)?)?;
        Ok(serde_json::from_value(result)?)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, CliError> {
        self.next_id += 1;
        let id = format!("cli-{}", self.next_id);
        let request = Request::new(id.clone(), method, params);
        let line = encode_line(&request).map_err(|err| CliError::Ipc(err.to_string()))?;
        self.stream.write_all(line.as_bytes())?;
        self.stream.flush()?;

        let mut line = String::new();
        loop {
            line.clear();
            let read = self.reader.read_line(&mut line)?;
            if read == 0 {
                return Err(CliError::NotRunning);
            }
            let value: Value = match serde_json::from_str(line.trim_end_matches(['\r', '\n'])) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if value.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                continue; // an event pushed on the subscription stream
            }
            let response: Response = serde_json::from_value(value)?;
            if let Some(error) = response.error {
                return Err(CliError::Ipc(error.to_string()));
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }
}

fn connect_and_hello(paths: &Paths) -> Result<(HelloResult, Client), CliError> {
    let mut client = Client::connect(&paths.socket_file)?;
    let hello = client.hello()?;
    Ok((hello, client))
}

#[derive(Debug)]
enum CliError {
    NotRunning,
    Io(std::io::Error),
    Json(serde_json::Error),
    Ipc(String),
    Usage(String),
    Other(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunning => f.write_str("hive daemon is not running"),
            Self::Io(err) => write!(f, "io error: {err}"),
            Self::Json(err) => write!(f, "invalid JSON: {err}"),
            Self::Ipc(err) => write!(f, "daemon error: {err}"),
            Self::Usage(err) => write!(f, "{err}"),
            Self::Other(err) => f.write_str(err),
        }
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for CliError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}
