//! Fast contract tests for the v1.0 demo scenario script (spec §17.1).
//!
//! The full script takes a couple of minutes when it runs the pipeline/terminal
//! cargo verification steps, so these tests pin the script contract and (when
//! the helper binaries are already built next to `hive-cli`) run a fast phases
//! 1-7 smoke with `--skip-cargo-tests`.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use hive_testkit::repo_path;

fn demo_scenario_script() -> std::path::PathBuf {
    repo_path("scripts/demo-scenario.sh")
}

#[test]
fn demo_scenario_script_exists_is_executable_and_valid_bash() {
    let script = demo_scenario_script();
    assert!(script.is_file(), "missing {}", script.display());
    let mode = std::fs::metadata(&script)
        .expect("demo-scenario.sh metadata")
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "scripts/demo-scenario.sh must be executable (mode {mode:o})"
    );

    let syntax = Command::new("bash")
        .arg("-n")
        .arg(&script)
        .output()
        .expect("run bash -n scripts/demo-scenario.sh");
    assert!(
        syntax.status.success(),
        "bash -n failed: {}",
        String::from_utf8_lossy(&syntax.stderr)
    );
}

#[test]
fn demo_scenario_help_lists_steps_options_and_manual_note() {
    let output = Command::new(demo_scenario_script())
        .arg("--help")
        .output()
        .expect("run scripts/demo-scenario.sh --help");
    assert!(
        output.status.success(),
        "--help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "usage: scripts/demo-scenario.sh",
        "install",
        "project",
        "session",
        "agent question",
        "stop",
        "history",
        "resume",
        "demo module",
        "pipeline",
        "shell",
        "status.json",
        "focus",
        "fake-pi",
        "basic_run",
        "ask_user",
        "slow_stream",
        "session_history",
        "--skip-cargo-tests",
        "HIVE_DEMO_NO_BUILD",
        "HIVE_BIN_DIR",
        "RESULT: PASS",
        "RESULT: FAIL",
        "manual check",
        "Iced window",
        "Omarchy bar",
    ] {
        assert!(
            stdout.contains(needle),
            "demo-scenario --help must mention `{needle}`:\n{stdout}"
        );
    }
}

#[test]
fn demo_scenario_rejects_unknown_option_with_code_two() {
    let output = Command::new(demo_scenario_script())
        .arg("--definitely-not-an-option")
        .output()
        .expect("run scripts/demo-scenario.sh with unknown option");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown option"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn demo_scenario_script_implements_all_phases() {
    let script =
        std::fs::read_to_string(demo_scenario_script()).expect("read scripts/demo-scenario.sh");
    for needle in [
        "set -euo pipefail",
        "mktemp -d",
        "trap cleanup EXIT",
        "HIVE_DEMO_NO_BUILD",
        "HIVE_BIN_DIR",
        "--skip-cargo-tests",
        "fake-pi",
        "basic_run",
        "ask_user",
        "slow_stream",
        "session_history",
        "projects.add",
        "sessions.create",
        "sessions.created",
        "session.message",
        "sessions.messages",
        "sessions.close",
        "session.ui_request",
        "sessions.ui_response",
        "waiting_user",
        "sessions.abort",
        "sessions.resume",
        "modules.list",
        "modules.items",
        "modules.item",
        "modules.act",
        "dry_run",
        "status.json",
        "hive-cli focus",
        "cargo test -q -p hive-pi --test pipeline_inside",
        "cargo test -q -p hive-daemon --test orchestrator",
        "cargo test -q -p hive-ui --test pipeline_view",
        "cargo test -q -p hive-term --test terminal echo_pwd_prints_project_path",
        "RESULT: PASS",
        "RESULT: FAIL",
        "manual check",
    ] {
        assert!(
            script.contains(needle),
            "scripts/demo-scenario.sh must mention `{needle}`"
        );
    }
}

#[test]
fn fast_demo_smoke_passes_when_helper_binaries_are_built() {
    let Some(bin_dir) = Path::new(env!("CARGO_BIN_EXE_hive-cli")).parent() else {
        eprintln!("skipping demo smoke: cannot locate binary directory");
        return;
    };
    for binary in ["hived", "fake-pi"] {
        if !bin_dir.join(binary).is_file() {
            eprintln!(
                "skipping demo smoke: {} is not built next to hive-cli",
                bin_dir.join(binary).display()
            );
            return;
        }
    }
    let python_ok = Command::new("python3")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !python_ok {
        eprintln!("skipping demo smoke: python3 is not available");
        return;
    }

    let output = Command::new(demo_scenario_script())
        .arg("--skip-cargo-tests")
        .env("HIVE_DEMO_NO_BUILD", "1")
        .env("HIVE_BIN_DIR", bin_dir)
        .output()
        .expect("run scripts/demo-scenario.sh smoke");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "fast demo smoke failed with {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status.code()
    );
    for needle in [
        "== Phase 1:",
        "== Phase 7:",
        "==== demo scenario summary ====",
        "failed: 0",
        "manual check",
        "RESULT: PASS",
    ] {
        assert!(
            stdout.contains(needle),
            "demo smoke summary must contain `{needle}`:\n{stdout}"
        );
    }
}
