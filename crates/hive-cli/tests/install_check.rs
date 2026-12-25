//! Fast contract tests for the v1.0 install acceptance script (T24).
//!
//! The full script builds the Arch package and starts a staged daemon, which is
//! too slow for unit tests; these tests pin its interface and key checks.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use hive_testkit::repo_path;

fn install_check_script() -> std::path::PathBuf {
    repo_path("scripts/install-check.sh")
}

#[test]
fn install_check_script_exists_is_executable_and_valid_bash() {
    let script = install_check_script();
    assert!(script.is_file(), "missing {}", script.display());
    let mode = std::fs::metadata(&script)
        .expect("install-check.sh metadata")
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "scripts/install-check.sh must be executable (mode {mode:o})"
    );

    let syntax = Command::new("bash")
        .arg("-n")
        .arg(&script)
        .output()
        .expect("run bash -n scripts/install-check.sh");
    assert!(
        syntax.status.success(),
        "bash -n failed: {}",
        String::from_utf8_lossy(&syntax.stderr)
    );
}

#[test]
fn install_check_help_lists_steps_tools_and_environment() {
    let output = Command::new(install_check_script())
        .arg("--help")
        .output()
        .expect("run scripts/install-check.sh --help");
    assert!(
        output.status.success(),
        "--help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "usage: scripts/install-check.sh",
        "makepkg -f --nodeps --noconfirm",
        "bsdtar",
        "desktop-file-validate",
        "systemd-analyze",
        "hive-cli --version",
        "hive-cli up",
        "hive-cli doctor --json",
        "hive-cli status --json",
        "hive-cli down",
        "HIVE_INSTALL_CHECK_SKIP_PACKAGE",
        "HIVE_INSTALL_CHECK_PKG",
        "RESULT: PASS",
        "RESULT: FAIL",
        "SKIP",
    ] {
        assert!(
            stdout.contains(needle),
            "install-check --help must mention `{needle}`:\n{stdout}"
        );
    }
}

#[test]
fn install_check_rejects_unknown_option_with_code_two() {
    let output = Command::new(install_check_script())
        .arg("--definitely-not-an-option")
        .output()
        .expect("run scripts/install-check.sh with unknown option");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown option"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn install_check_script_implements_layout_sandbox_and_optional_skips() {
    let script =
        std::fs::read_to_string(install_check_script()).expect("read scripts/install-check.sh");
    for needle in [
        "set -euo pipefail",
        "mktemp -d",
        "trap cleanup EXIT",
        "HIVE_INSTALL_CHECK_SKIP_PACKAGE",
        "HIVE_INSTALL_CHECK_PKG",
        "makepkg -f --nodeps --noconfirm",
        "usr/bin/hive",
        "usr/bin/hived",
        "usr/bin/hive-cli",
        "usr/lib/systemd/user/hived.service",
        "usr/share/applications/hive.desktop",
        "usr/share/icons/hicolor/scalable/apps/hive.svg",
        "usr/share/licenses/hive/LICENSE",
        "desktop-file-validate",
        "systemd-analyze",
        "bsdtar",
        "tar --zstd -xf",
        "desktop-file-validate not installed",
        "systemd-analyze not installed",
        "HIVE_CONFIG_DIR",
        "HIVE_DATA_DIR",
        "HIVE_STATE_DIR",
        "HIVE_RUNTIME_DIR",
        "HIVE_HIVED_BIN",
        "hive-cli up",
        "hive-cli down",
        "doctor --json",
        "status --json",
        "0600",
        "RESULT: PASS",
        "RESULT: FAIL",
    ] {
        assert!(
            script.contains(needle),
            "scripts/install-check.sh must mention `{needle}`"
        );
    }
}
