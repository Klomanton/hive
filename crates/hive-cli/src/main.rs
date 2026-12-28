//! `hive-cli`: script, bar-widget and diagnostics client of the hive daemon, see plan T7.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use hive_core::subs::load_from_agent_dir;
use hive_core::{Config, ConfigError, Paths};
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
  doctor [--json]       run diagnostics
  update [--check] [--json] [--prefix <dir>]  check for and install updates";

const SOCKET_TIMEOUT: Duration = Duration::from_secs(10);
const START_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const PI_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PI_PROBE_POLL: Duration = Duration::from_millis(20);
const PI_PROBE_JOIN_GRACE: Duration = Duration::from_millis(200);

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
    let result = if command == "update" && requests_apply_staged(rest) {
        // Internal install-only mode used by the sudo fallback: it must not depend on the
        // user's HOME/XDG environment, which sudo usually resets.
        cmd_update(None, rest)
    } else {
        let paths = match Paths::from_env() {
            Ok(paths) => paths,
            Err(err) => {
                eprintln!("hive-cli: {err}");
                return ExitCode::from(1);
            }
        };
        match command {
            "status" => cmd_status(&paths, rest),
            "up" => cmd_up(&paths),
            "down" => cmd_down(&paths),
            "projects" => cmd_projects(&paths, rest),
            "sessions" => cmd_sessions(&paths, rest),
            "send" => cmd_send(&paths, rest),
            "focus" => cmd_focus(&paths, rest),
            "events" => cmd_events(&paths, rest),
            "doctor" => cmd_doctor(&paths, rest),
            "update" => cmd_update(Some(&paths), rest),
            other => {
                eprintln!("hive-cli: unknown command `{other}`");
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    };
    match result {
        Ok(code) => code,
        Err(CliError::Usage(err)) => {
            eprintln!("hive-cli: {err}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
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
    stop_daemon_with(&mut client, paths)?;
    println!("hive daemon stopped");
    Ok(ExitCode::SUCCESS)
}

fn stop_daemon_with(client: &mut Client, paths: &Paths) -> Result<(), CliError> {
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
    Ok(())
}

fn stop_daemon(paths: &Paths) -> Result<(), CliError> {
    let (_hello, mut client) = connect_and_hello(paths)?;
    stop_daemon_with(&mut client, paths)
}

fn requests_apply_staged(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg == "--apply-staged" || arg.starts_with("--apply-staged="))
}

fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions and does not touch memory.
    unsafe { libc::geteuid() == 0 }
}

fn cmd_update(paths: Option<&Paths>, args: &[String]) -> Result<ExitCode, CliError> {
    let mut check_only = false;
    let mut as_json = false;
    let mut prefix = PathBuf::from("/usr");
    let mut apply_staged: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--check" => check_only = true,
            "--json" => as_json = true,
            "--prefix" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| CliError::Usage("--prefix needs a directory".to_owned()))?;
                prefix = PathBuf::from(value);
            }
            other if other.starts_with("--prefix=") => {
                let value = &other["--prefix=".len()..];
                if value.is_empty() {
                    return Err(CliError::Usage("--prefix needs a directory".to_owned()));
                }
                prefix = PathBuf::from(value);
            }
            "--apply-staged" => {
                index += 1;
                let value = args.get(index).ok_or_else(|| {
                    CliError::Usage("--apply-staged needs a directory".to_owned())
                })?;
                apply_staged = Some(PathBuf::from(value));
            }
            other if other.starts_with("--apply-staged=") => {
                let value = &other["--apply-staged=".len()..];
                if value.is_empty() {
                    return Err(CliError::Usage(
                        "--apply-staged needs a directory".to_owned(),
                    ));
                }
                apply_staged = Some(PathBuf::from(value));
            }
            other => {
                return Err(CliError::Usage(format!("unknown option `{other}`")));
            }
        }
        index += 1;
    }

    if let Some(staged) = apply_staged {
        if check_only || as_json {
            return Err(CliError::Usage(
                "--apply-staged cannot be combined with --check or --json".to_owned(),
            ));
        }
        return install_staged(&staged, &prefix);
    }
    if as_json && !check_only {
        return Err(CliError::Usage("--json requires --check".to_owned()));
    }

    let api_base = std::env::var("HIVE_UPDATE_API_BASE")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_owned());
    let result = hive_update::check_latest(hive_core::VERSION, &api_base)
        .map_err(|err| CliError::Other(format!("update check failed: {err}")))?;
    if check_only {
        if as_json {
            let value = json!({
                "current": result.current,
                "latest": result.latest,
                "update_available": result.update_available,
                "asset": result.asset_name,
            });
            println!("{}", serde_json::to_string(&value)?);
        } else if result.update_available {
            println!(
                "current {}, latest {}: update available",
                result.current, result.latest
            );
        } else {
            println!(
                "current {} is up to date (latest {})",
                result.current, result.latest
            );
        }
        return Ok(ExitCode::SUCCESS);
    }
    if !result.update_available {
        println!("hive {} is up to date", result.current);
        return Ok(ExitCode::SUCCESS);
    }
    let paths = paths
        .ok_or_else(|| CliError::Other("cannot determine daemon paths for update".to_owned()))?;

    let was_running = connect_and_hello(paths).is_ok();
    let staged = hive_update::stage_release(&api_base, &result)
        .map_err(|err| CliError::Other(format!("update failed: {err}")))?;
    match staged.install(&prefix) {
        Ok(_) => {}
        Err(hive_update::UpdateError::PermissionDenied { .. }) if !is_root() => {
            run_sudo_install(staged.root(), &prefix)?;
        }
        Err(err) => return Err(CliError::Other(format!("update failed: {err}"))),
    }
    println!(
        "updated hive {} -> {} in {}",
        result.current,
        result.latest,
        prefix.display()
    );
    if is_root() && (std::env::var_os("SUDO_USER").is_some() || !was_running) {
        println!(
            "hive-cli: run `hive-cli update` as your user to restart the daemon automatically; restart your user daemon with: hive-cli down && hive-cli up"
        );
        return Ok(ExitCode::SUCCESS);
    }
    if !was_running {
        println!("hive daemon is not running; start it with `hive-cli up`");
        return Ok(ExitCode::SUCCESS);
    }
    let restart = stop_daemon(paths).and_then(|_| start_updated_daemon(&prefix, paths));
    if let Err(err) = restart {
        eprintln!("hive-cli: binaries updated, but the daemon did not restart: {err}");
        return Ok(ExitCode::from(1));
    }
    println!("hive daemon restarted");
    Ok(ExitCode::SUCCESS)
}

fn install_staged(staged: &Path, prefix: &Path) -> Result<ExitCode, CliError> {
    let metadata = std::fs::symlink_metadata(staged).map_err(|err| {
        CliError::Other(format!(
            "staged directory {} is not accessible: {err}",
            staged.display()
        ))
    })?;
    if !metadata.file_type().is_dir() {
        return Err(CliError::Other(format!(
            "staged path {} is not a regular directory",
            staged.display()
        )));
    }
    hive_update::install(staged, prefix)
        .map_err(|err| CliError::Other(format!("update failed: {err}")))?;
    println!("hive files installed into {}", prefix.display());
    Ok(ExitCode::SUCCESS)
}

fn run_sudo_install(staged: &Path, prefix: &Path) -> Result<(), CliError> {
    let executable = std::env::current_exe().map_err(|err| {
        CliError::Other(format!(
            "cannot locate the current hive-cli executable for sudo: {err}"
        ))
    })?;
    let status = ProcessCommand::new("sudo")
        .arg("--")
        .arg(&executable)
        .arg("update")
        .arg("--apply-staged")
        .arg(staged)
        .arg("--prefix")
        .arg(prefix)
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(CliError::Other(format!(
            "sudo could not install files into {} ({status}); existing files were not changed",
            prefix.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(CliError::Other(format!(
            "sudo is not available in PATH; install files into {} with root privileges (for example `sudo hive-cli update` as root)",
            prefix.display()
        ))),
        Err(err) => Err(CliError::Other(format!("cannot run sudo: {err}"))),
    }
}

fn start_updated_daemon(prefix: &Path, paths: &Paths) -> Result<(), CliError> {
    let binary = prefix.join("bin").join("hived");
    let mut child = ProcessCommand::new(&binary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|err| CliError::Other(format!("cannot start {}: {err}", binary.display())))?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if connect_and_hello(paths).is_ok() {
            return Ok(());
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

// -- doctor ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl CheckStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

#[derive(Debug)]
struct Check {
    name: &'static str,
    status: CheckStatus,
    detail: String,
}

impl Check {
    fn new(name: &'static str, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            name,
            status,
            detail: detail.into(),
        }
    }
}

fn cmd_doctor(paths: &Paths, args: &[String]) -> Result<ExitCode, CliError> {
    let as_json = args.iter().any(|arg| arg == "--json");
    let checks = run_checks(paths);
    let mut ok = 0usize;
    let mut warn = 0usize;
    let mut fail = 0usize;
    for check in &checks {
        match check.status {
            CheckStatus::Ok => ok += 1,
            CheckStatus::Warn => warn += 1,
            CheckStatus::Fail => fail += 1,
        }
    }
    let healthy = fail == 0;
    if as_json {
        let value = json!({
            "ok": healthy,
            "checks": checks
                .iter()
                .map(|check| json!({
                    "name": check.name,
                    "status": check.status.as_str(),
                    "detail": check.detail,
                }))
                .collect::<Vec<_>>(),
            "summary": {"ok": ok, "warn": warn, "fail": fail},
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        for check in &checks {
            println!(
                "[{}] {}: {}",
                check.status.as_str(),
                check.name,
                check.detail
            );
        }
        println!("summary: {ok} ok, {warn} warn, {fail} fail");
    }
    Ok(if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn run_checks(paths: &Paths) -> Vec<Check> {
    let (config_check, config) = check_config(paths);
    vec![
        check_version(paths),
        check_paths(paths),
        config_check,
        check_socket(paths),
        check_database(paths),
        check_pi(&config),
        check_subs(&config),
        check_modules(&config),
        check_trackers(&config),
    ]
}

fn check_version(paths: &Paths) -> Check {
    let local = format!("hive-cli {}", hive_core::VERSION);
    match connect_and_hello(paths) {
        Ok((hello, _client)) => {
            let detail = format!(
                "{local}; daemon {} (protocol {})",
                hello.daemon_version, hello.protocol
            );
            match hive_ipc::check_protocol(hello.protocol) {
                Ok(()) => Check::new("version", CheckStatus::Ok, detail),
                Err(err) => Check::new("version", CheckStatus::Fail, format!("{detail}: {err}")),
            }
        }
        Err(CliError::NotRunning) => Check::new(
            "version",
            CheckStatus::Ok,
            format!("{local}; daemon not running"),
        ),
        Err(CliError::Ipc(message))
            if message.contains("version_mismatch") || message.contains("protocol") =>
        {
            Check::new(
                "version",
                CheckStatus::Fail,
                format!("{local}; daemon hello failed: {message}"),
            )
        }
        Err(err) => Check::new(
            "version",
            CheckStatus::Warn,
            format!("{local}; daemon not reachable: {err}"),
        ),
    }
}

enum DirState {
    Writable,
    MissingCreatable(PathBuf),
    MissingUncreatable(PathBuf),
    Problem(String),
}

fn check_paths(paths: &Paths) -> Check {
    let dirs = [
        ("config", &paths.config_dir),
        ("data", &paths.data_dir),
        ("state", &paths.state_dir),
        ("runtime", &paths.runtime_dir),
    ];
    let mut status = CheckStatus::Ok;
    let mut parts = Vec::with_capacity(dirs.len());
    for (label, dir) in dirs {
        match inspect_dir(dir) {
            DirState::Writable => {
                parts.push(format!("{label}={} (exists, writable)", dir.display()));
            }
            DirState::MissingCreatable(ancestor) => {
                parts.push(format!(
                    "{label}={} (missing, {} writable)",
                    dir.display(),
                    ancestor.display()
                ));
            }
            DirState::MissingUncreatable(ancestor) => {
                status = CheckStatus::Fail;
                parts.push(format!(
                    "{label}={} (missing, {} not writable)",
                    dir.display(),
                    ancestor.display()
                ));
            }
            DirState::Problem(reason) => {
                status = CheckStatus::Fail;
                parts.push(format!("{label}={} ({reason})", dir.display()));
            }
        }
    }
    Check::new("paths", status, parts.join("; "))
}

fn inspect_dir(dir: &Path) -> DirState {
    match std::fs::metadata(dir) {
        Ok(metadata) => {
            if !metadata.is_dir() {
                return DirState::Problem("not a directory".to_owned());
            }
            if metadata.permissions().mode() & 0o222 == 0 {
                DirState::Problem("not writable".to_owned())
            } else {
                DirState::Writable
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let ancestor = nearest_existing_ancestor(dir);
            match std::fs::metadata(&ancestor) {
                Ok(metadata) if metadata.is_dir() && metadata.permissions().mode() & 0o222 != 0 => {
                    DirState::MissingCreatable(ancestor)
                }
                _ => DirState::MissingUncreatable(ancestor),
            }
        }
        Err(err) => DirState::Problem(format!("cannot inspect: {err}")),
    }
}

fn nearest_existing_ancestor(dir: &Path) -> PathBuf {
    let mut current = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    loop {
        if current.exists() {
            return current;
        }
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => current = parent.to_path_buf(),
            _ => return PathBuf::from("."),
        }
    }
}

fn check_config(paths: &Paths) -> (Check, Config) {
    let path = &paths.config_file;
    match Config::load(path) {
        Ok(config) => {
            let detail = format!(
                "{}: max_concurrent_sessions={}, default_model={}",
                path.display(),
                config.general.max_concurrent_sessions,
                config.general.default_model
            );
            (Check::new("config", CheckStatus::Ok, detail), config)
        }
        Err(ConfigError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            let config = Config::default();
            let detail = format!(
                "defaults: max_concurrent_sessions={}, default_model={} (no config file at {})",
                config.general.max_concurrent_sessions,
                config.general.default_model,
                path.display()
            );
            (Check::new("config", CheckStatus::Ok, detail), config)
        }
        Err(err) => {
            let config = Config::default();
            (
                Check::new(
                    "config",
                    CheckStatus::Fail,
                    format!("{}: {err}", path.display()),
                ),
                config,
            )
        }
    }
}

fn check_socket(paths: &Paths) -> Check {
    let socket = &paths.socket_file;
    let metadata = match std::fs::symlink_metadata(socket) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Check::new(
                "socket",
                CheckStatus::Ok,
                format!("daemon not running ({} does not exist)", socket.display()),
            );
        }
        Err(err) => {
            return Check::new(
                "socket",
                CheckStatus::Fail,
                format!("cannot inspect {}: {err}", socket.display()),
            );
        }
    };
    let mode = metadata.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Check::new(
            "socket",
            CheckStatus::Fail,
            format!(
                "{}: permissions {mode:04o}, expected 0600",
                socket.display()
            ),
        );
    }
    match connect_and_hello(paths) {
        Ok(_) => Check::new(
            "socket",
            CheckStatus::Ok,
            format!("daemon listening at {} (mode 0600)", socket.display()),
        ),
        Err(CliError::NotRunning) => Check::new(
            "socket",
            CheckStatus::Warn,
            format!("stale socket at {} (no daemon answering)", socket.display()),
        ),
        Err(err) => Check::new(
            "socket",
            CheckStatus::Warn,
            format!(
                "socket {} exists but daemon hello failed: {err}",
                socket.display()
            ),
        ),
    }
}

fn check_database(paths: &Paths) -> Check {
    let db = &paths.db_file;
    if !db.exists() {
        return Check::new(
            "database",
            CheckStatus::Ok,
            format!(
                "no database at {} yet (will be created on first start)",
                db.display()
            ),
        );
    }
    // Strictly read-only: doctor must never configure WAL, run migrations or touch a live DB.
    let store = match hive_store::Store::open_read_only(db) {
        Ok(store) => store,
        Err(err) => {
            return Check::new(
                "database",
                CheckStatus::Fail,
                format!("cannot open {} read-only: {err}", db.display()),
            );
        }
    };
    let version = match store.user_version() {
        Ok(version) => version,
        Err(err) => {
            return Check::new(
                "database",
                CheckStatus::Fail,
                format!("cannot read schema version of {}: {err}", db.display()),
            );
        }
    };
    if version == 0 {
        return Check::new(
            "database",
            CheckStatus::Fail,
            format!("{}: schema version is 0 (not initialized)", db.display()),
        );
    }
    if version > hive_store::SCHEMA_VERSION {
        return Check::new(
            "database",
            CheckStatus::Fail,
            format!(
                "{}: schema version {version} is newer than this build supports ({})",
                db.display(),
                hive_store::SCHEMA_VERSION
            ),
        );
    }
    let mode = match store.journal_mode() {
        Ok(mode) => mode,
        Err(err) => {
            return Check::new(
                "database",
                CheckStatus::Fail,
                format!("cannot read journal mode of {}: {err}", db.display()),
            );
        }
    };
    if !mode.eq_ignore_ascii_case("wal") {
        return Check::new(
            "database",
            CheckStatus::Fail,
            format!("{}: journal mode `{mode}`, expected `wal`", db.display()),
        );
    }
    let integrity = match store.integrity_check() {
        Ok(integrity) => integrity,
        Err(err) => {
            return Check::new(
                "database",
                CheckStatus::Fail,
                format!("integrity check of {} failed: {err}", db.display()),
            );
        }
    };
    if !integrity.eq_ignore_ascii_case("ok") {
        return Check::new(
            "database",
            CheckStatus::Fail,
            format!("{}: integrity check failed: {integrity}", db.display()),
        );
    }
    if version < hive_store::SCHEMA_VERSION {
        // Older schemas migrate automatically (additively) on the next daemon start.
        return Check::new(
            "database",
            CheckStatus::Ok,
            format!(
                "{}: schema v{version} (older than v{}; will be migrated on next daemon start), journal_mode={mode}, integrity=ok",
                db.display(),
                hive_store::SCHEMA_VERSION
            ),
        );
    }
    Check::new(
        "database",
        CheckStatus::Ok,
        format!(
            "{}: schema v{version}, journal_mode={mode}, integrity=ok",
            db.display()
        ),
    )
}

fn check_pi(config: &Config) -> Check {
    let binary_name = config.pi.binary.trim();
    let agent_dir = Paths::expand_tilde(config.pi.agent_dir.as_str());
    let agent_exists = agent_dir.is_dir();
    let agent_detail = if agent_exists {
        format!("agent dir {} exists", agent_dir.display())
    } else {
        format!(
            "agent dir {} missing (sessions still create, provider may error)",
            agent_dir.display()
        )
    };
    let Some(binary) = resolve_binary(binary_name) else {
        return Check::new(
            "pi",
            CheckStatus::Fail,
            format!("pi binary `{binary_name}` not found in PATH; {agent_detail}"),
        );
    };
    match probe_pi_version(&binary) {
        Ok(version) => Check::new(
            "pi",
            if agent_exists {
                CheckStatus::Ok
            } else {
                CheckStatus::Warn
            },
            format!("{version} ({}); {agent_detail}", binary.display()),
        ),
        Err(err) => Check::new(
            "pi",
            CheckStatus::Warn,
            format!("found {} but {err}; {agent_detail}", binary.display()),
        ),
    }
}

fn check_subs(config: &Config) -> Check {
    let agent_dir = Paths::expand_tilde(config.pi.agent_dir.as_str());
    let subs = load_from_agent_dir(&agent_dir);
    let format_sub =
        |sub: &hive_core::subs::Subscription| format!("{} {}", sub.provider, sub.model);
    match (&subs.active, &subs.fallback) {
        (Some(active), Some(fallback)) => Check::new(
            "subs",
            CheckStatus::Ok,
            format!(
                "active {}; fallback {}",
                format_sub(active),
                format_sub(fallback)
            ),
        ),
        (Some(active), None) => Check::new(
            "subs",
            CheckStatus::Ok,
            format!("active {}; no fallback configured", format_sub(active)),
        ),
        (None, Some(fallback)) => Check::new(
            "subs",
            CheckStatus::Warn,
            format!(
                "no active subscription in {}; fallback {}",
                agent_dir.display(),
                format_sub(fallback)
            ),
        ),
        (None, None) => Check::new(
            "subs",
            CheckStatus::Warn,
            format!("no pipeline-model-cache.json in {}", agent_dir.display()),
        ),
    }
}

fn check_modules(config: &Config) -> Check {
    let enabled = &config.modules.enabled;
    if enabled.is_empty() {
        return Check::new("modules", CheckStatus::Warn, "no modules enabled");
    }
    Check::new(
        "modules",
        CheckStatus::Ok,
        format!("enabled: {}", enabled.join(", ")),
    )
}

fn check_trackers(config: &Config) -> Check {
    let entries = [
        (
            "nexus",
            config.trackers.nexus.enabled,
            config.trackers.nexus.cli.as_str(),
        ),
        (
            "trello",
            config.trackers.trello.enabled,
            config.trackers.trello.cli.as_str(),
        ),
    ];
    let mut status = CheckStatus::Ok;
    let mut parts = Vec::with_capacity(entries.len());
    for (name, enabled, cli) in entries {
        if !enabled {
            parts.push(format!("{name}: disabled"));
            continue;
        }
        let cli = cli.trim();
        if cli.is_empty() {
            status = CheckStatus::Warn;
            parts.push(format!("{name}: no CLI configured"));
            continue;
        }
        match resolve_binary(cli) {
            Some(path) => parts.push(format!("{name}: {cli} ({})", path.display())),
            None => {
                status = CheckStatus::Warn;
                parts.push(format!("{name}: `{cli}` not found in PATH"));
            }
        }
    }
    Check::new("trackers", status, parts.join("; "))
}

fn resolve_binary(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let path = Paths::expand_tilde(name);
        return is_executable(&path).then_some(path);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
}

fn probe_pi_version(binary: &Path) -> Result<String, String> {
    let mut command = ProcessCommand::new(binary);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|err| format!("cannot run {}: {err}", binary.display()))?;
    let pid = child.id();
    let stdout_reader = spawn_reader(child.stdout.take());
    let stderr_reader = spawn_reader(child.stderr.take());
    let deadline = Instant::now() + PI_PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // Wrapper scripts can leave background children holding the pipes open.
                kill_process_group(pid);
                break Some(status);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_process_group(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(PI_PROBE_POLL);
            }
            Err(err) => {
                kill_process_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "cannot wait for {} --version: {err}",
                    binary.display()
                ));
            }
        }
    };
    // Reader threads may still be blocked if a grandchild escaped the process group; bound the
    // wait per stream instead of joining forever.
    let stdout = join_reader(stdout_reader);
    let stderr = join_reader(stderr_reader);
    let Some(status) = status else {
        return Err(format!(
            "{} --version timed out after {}s",
            binary.display(),
            PI_PROBE_TIMEOUT.as_secs()
        ));
    };
    if !status.success() {
        let stderr = stderr.trim();
        return Err(if stderr.is_empty() {
            format!("{} --version exited with {status}", binary.display())
        } else {
            format!(
                "{} --version exited with {status}: {stderr}",
                binary.display()
            )
        });
    }
    match stdout.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => Ok(line.to_owned()),
        None => Err(format!("{} --version printed nothing", binary.display())),
    }
}

fn kill_process_group(pid: u32) {
    // SAFETY: `kill` with a negative pid targets the child's own process group; ESRCH is normal
    // once every group member has exited.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

fn spawn_reader<R: Read + Send + 'static>(pipe: Option<R>) -> Option<mpsc::Receiver<String>> {
    let mut pipe = pipe?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = pipe.read_to_string(&mut text);
        let _ = sender.send(text);
    });
    Some(receiver)
}

fn join_reader(reader: Option<mpsc::Receiver<String>>) -> String {
    let Some(reader) = reader else {
        return String::new();
    };
    reader.recv_timeout(PI_PROBE_JOIN_GRACE).unwrap_or_default()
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
