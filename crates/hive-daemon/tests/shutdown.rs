use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hive_ipc::{decode_line, encode_line, HelloParams, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path};
use serde_json::{json, Value};

/// T6 / A-4: SIGTERM to `hived` terminates pi children and removes the socket.
#[test]
fn sigterm_stops_pi_children_and_removes_socket() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let runtime = root.join("run");
    let data = root.join("data");
    let state = root.join("state");
    let config = root.join("config");
    for path in [&runtime, &data, &state, &config] {
        std::fs::create_dir_all(path).expect("create dir");
    }
    let scenario = scenario_path("slow_stream");
    let fake_pi = binary_path().expect("fake-pi binary");
    std::fs::write(
        config.join("config.toml"),
        format!(
            "[pi]\nbinary = \"{}\"\nextra_args = [\"--scenario\", \"{}\"]\n",
            fake_pi.display(),
            scenario.display()
        ),
    )
    .expect("write config");

    let socket = runtime.join("hived.sock");
    let mut daemon: Child = Command::new(env!("CARGO_BIN_EXE_hived"))
        .arg("--socket")
        .arg(&socket)
        .arg("--db")
        .arg(data.join("hive.db"))
        .env("HIVE_RUNTIME_DIR", &runtime)
        .env("HIVE_DATA_DIR", &data)
        .env("HIVE_STATE_DIR", &state)
        .env("HIVE_CONFIG_DIR", &config)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn hived");

    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(socket.exists(), "hived did not create the socket");

    let stream = UnixStream::connect(&socket).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut writer = stream.try_clone().expect("clone");
    let mut reader = BufReader::new(stream);

    let hello = Request::hello(
        "h1",
        HelloParams {
            client: "shutdown-test".to_owned(),
            version: "0.1.0".to_owned(),
            protocol: PROTOCOL_VERSION,
        },
    );
    send(&mut writer, &hello);
    assert!(read_response(&mut reader).is_ok());

    let create = Request::new(
        "c1",
        "sessions.create",
        json!({
            "project": root.to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "stream slowly",
        }),
    );
    send(&mut writer, &create);
    let created = read_response(&mut reader);
    assert!(created.is_ok(), "sessions.create failed: {created:?}");

    // The fake-pi process for the scenario must be alive while the run is streaming.
    wait_until(Duration::from_secs(2), || {
        !matching_processes(&scenario.to_string_lossy()).is_empty()
    });
    let scenario_text = scenario.to_string_lossy().into_owned();
    assert!(
        !matching_processes(&scenario_text).is_empty(),
        "fake-pi was not spawned"
    );

    let status = Command::new("kill")
        .arg("-TERM")
        .arg(daemon.id().to_string())
        .status()
        .expect("run kill");
    assert!(status.success(), "kill -TERM failed");

    let exit_deadline = Instant::now() + Duration::from_secs(5);
    let exit_status = loop {
        if let Some(status) = daemon.try_wait().expect("try_wait") {
            break status;
        }
        if Instant::now() >= exit_deadline {
            let _ = daemon.kill();
            panic!("hived did not exit after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(exit_status.success(), "hived exited with {exit_status}");
    assert!(!socket.exists(), "socket must be removed on SIGTERM");
    wait_until(Duration::from_secs(2), || {
        matching_processes(&scenario_text).is_empty()
    });
    assert!(
        matching_processes(&scenario_text).is_empty(),
        "pi children survived daemon shutdown"
    );
}

fn send(writer: &mut UnixStream, request: &Request) {
    let line = encode_line(request).expect("encode");
    writer.write_all(line.as_bytes()).expect("write");
    writer.flush().expect("flush");
}

fn read_response(reader: &mut BufReader<UnixStream>) -> Response {
    let mut line = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line).expect("read line");
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line.trim()).expect("json");
        if value.get("id").is_some() {
            return decode_line(&line).expect("decode response");
        }
    }
}

fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// PIDs whose command line contains `needle`, read from `/proc`.
fn matching_processes(needle: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let cmdline_path = Path::new("/proc").join(&name).join("cmdline");
        let Ok(bytes) = std::fs::read(&cmdline_path) else {
            continue;
        };
        let cmdline = String::from_utf8_lossy(&bytes).replace('\0', " ");
        if cmdline.contains(needle) {
            found.push(pid);
        }
    }
    found
}
