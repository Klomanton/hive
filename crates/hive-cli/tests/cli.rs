use std::process::Command;

#[test]
fn future_subcommands_exit_with_code_two() {
    for command in ["status", "up", "down", "doctor"] {
        let output = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
            .arg(command)
            .output()
            .expect("run hive-cli");
        assert_eq!(output.status.code(), Some(2), "command {command}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("not implemented"), "command {command}");
    }
}

#[test]
fn version_and_help_exit_with_zero() {
    let version = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("--version")
        .output()
        .expect("run hive-cli");
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));

    let help = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("--help")
        .output()
        .expect("run hive-cli");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("usage: hive-cli"));
}

#[test]
fn unknown_command_exits_with_code_two() {
    let output = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("nope")
        .output()
        .expect("run hive-cli");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown command"));
}
