use std::process::Command;

#[test]
fn hived_reports_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_hived"))
        .arg("--version")
        .output()
        .expect("run hived");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("hived"));
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn hived_reports_not_implemented_with_code_two() {
    let output = Command::new(env!("CARGO_BIN_EXE_hived"))
        .output()
        .expect("run hived");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not implemented"));
}
