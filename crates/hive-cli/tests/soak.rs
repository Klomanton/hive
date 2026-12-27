//! Fast contract tests for the v1.1 soak script (T27, spec §13/§15).
//!
//! The full soak lasts 2 hours (see plan-v1.1 T27), so these tests only check the
//! script contract and, when the helper binaries are already built next to
//! `hive-cli`, run a very short 3-second smoke.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use hive_testkit::repo_path;

fn soak_script() -> std::path::PathBuf {
    repo_path("scripts/soak.sh")
}

#[test]
fn soak_script_exists_is_executable_and_valid_bash() {
    let script = soak_script();
    assert!(script.is_file(), "missing {}", script.display());
    let mode = std::fs::metadata(&script)
        .expect("soak.sh metadata")
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "scripts/soak.sh must be executable (mode {mode:o})"
    );

    let syntax = Command::new("bash")
        .arg("-n")
        .arg(&script)
        .output()
        .expect("run bash -n scripts/soak.sh");
    assert!(
        syntax.status.success(),
        "bash -n failed: {}",
        String::from_utf8_lossy(&syntax.stderr)
    );
}

#[test]
fn soak_help_lists_key_options_and_defaults() {
    let output = Command::new(soak_script())
        .arg("--help")
        .output()
        .expect("run scripts/soak.sh --help");
    assert!(
        output.status.success(),
        "--help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "--fast",
        "--seconds",
        "--sessions",
        "--scenario",
        "fake-console",
        "slow_stream",
        "basic_run",
        "7200",
        "300",
        "8 sessions",
        "300 MB",
    ] {
        assert!(
            stdout.contains(needle),
            "soak --help must mention `{needle}`:\n{stdout}"
        );
    }
}

#[test]
fn soak_script_mentions_fake_pi_memory_limit_and_fast_mode() {
    let script = std::fs::read_to_string(soak_script()).expect("read scripts/soak.sh");
    for needle in [
        "fake-console",
        "RSS",
        "300",
        "--fast",
        "--seconds",
        "--sessions",
        "--scenario",
        "sessions.create",
        "state.snapshot",
        "daemon.shutdown",
    ] {
        assert!(
            script.contains(needle),
            "scripts/soak.sh must mention `{needle}`"
        );
    }
}

#[test]
fn short_soak_smoke_passes_when_helper_binaries_are_built() {
    let Some(bin_dir) = Path::new(env!("CARGO_BIN_EXE_hive-cli")).parent() else {
        eprintln!("skipping soak smoke: cannot locate binary directory");
        return;
    };
    for binary in ["hived", "fake-console"] {
        if !bin_dir.join(binary).is_file() {
            eprintln!(
                "skipping soak smoke: {} is not built next to hive-cli",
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
        eprintln!("skipping soak smoke: python3 is not available");
        return;
    }

    let output = Command::new(soak_script())
        .args(["--seconds", "3", "--sessions", "2"])
        .env("HIVE_SOAK_NO_BUILD", "1")
        .env("HIVE_BIN_DIR", bin_dir)
        .output()
        .expect("run scripts/soak.sh smoke");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "short soak smoke failed with {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status.code()
    );
    for needle in [
        "==== soak summary ====",
        "completed runs:",
        "events observed:",
        "peak RSS:",
        "failures: 0",
        "RESULT: PASS",
    ] {
        assert!(
            stdout.contains(needle),
            "soak smoke summary must contain `{needle}`:\n{stdout}"
        );
    }
}
